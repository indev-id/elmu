//! What the widget itself calls. Nothing here uses Elmu's sign-in cookie, except an admin's preview:
//! a visitor proves only that they hold a session the widget started for them.
use super::{ClientIp, Limits, Look, Person, clean_origin, origin_allowed, plain, too_many, verify_visitor};
use crate::{App, api::{airules, chats::{self, STOPPED, kind_of}, engines, setup}, auth, chat::{self, Answer, Doc, Part, Source, Visitor, replay}, crypto,
    error::{AppError, Result}, files::{self, Upload}, llm::{Image, Msg, Usage}, sources::{Kind, Table, Target, rules::Rule}};
use axum::{Json, body::Bytes, extract::{Path, State}, http::{HeaderMap, StatusCode}, response::IntoResponse};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::types::Json as Db;
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

/// A visitor's file: images up to 5 MB, and the first 30,000 characters of a document.
const VISITOR_FILE: usize = 5 * 1024 * 1024;
const VISITOR_TEXT: usize = 30_000;
const MAX_FILES: usize = 2;
/// A conversation this long is closed; the visitor starts a new one.
const MAX_QUESTIONS: i64 = 40;
const PAST_MESSAGES: i64 = 16;
/// How much of a file from earlier in a conversation goes with each new question.
const EARLIER_TEXT: usize = 3_000;
const HOUR: Duration = Duration::from_secs(3600);
/// How long the log stays quiet about the same trouble with a widget.
const QUIET: Duration = Duration::from_secs(600);

/// A widget as the public side needs it.
pub struct Widget {
    pub id: Uuid, #[allow(dead_code)] pub name: String, pub active: bool, pub look: Look, pub purpose: String, pub tone: super::Tone,
    pub source_ids: Vec<Uuid>, pub web: bool, pub uploads: bool, pub records: bool, pub access: String,
    pub secret: Option<Vec<u8>>, pub origins: Vec<String>, pub limits: Limits,
}

type Row = (Uuid, String, bool, Db<Look>, String, Db<super::Tone>, Vec<Uuid>, bool, bool, bool, String, Option<Vec<u8>>, Vec<String>, Db<Limits>);
pub async fn load(app: &App, key: &str) -> Result<Option<Widget>> {
    if key.len() > 40 { return Ok(None); }
    let row: Option<Row> = sqlx::query_as("select id, name, active, look, purpose, tone, source_ids, web, uploads, records, access, secret, origins, limits from embeds where key = $1")
        .bind(key).fetch_optional(&app.db).await?;
    Ok(row.map(|(id, name, active, look, purpose, tone, source_ids, web, uploads, records, access, secret, origins, limits)| Widget {
        id, name, active, look: look.0, purpose, tone: tone.0, source_ids, web, uploads, records, access, secret, origins, limits: limits.0,
    }))
}

/// The scheme, host and port of an address.
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    Some(format!("{}://{}", scheme.to_lowercase(), host.to_lowercase()))
}

/// The policy for the widget's own page: like every other page, but it may sit in a frame on the allowed sites.
pub fn frame_policy(origins: &[String]) -> String {
    // Each site was checked when it was saved, so it holds no spaces or semicolons.
    let sites: Vec<&str> = origins.iter().map(String::as_str).filter(|o| clean_origin(o).as_deref() == Ok(*o)).collect();
    format!("default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data: blob:; \
        connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'self' {}", sites.join(" "))
}

#[derive(Deserialize)]
pub struct Start {
    /// A random id the widget keeps in the visitor's browser, so a conversation survives a page change.
    visitor: String,
    /// Where the frame sits, as the browser reports it: the parent page first.
    #[serde(default)] ancestors: Vec<String>,
    /// A token the host site signed to say who the visitor is.
    #[serde(default)] identity: Option<String>,
    #[serde(default)] preview: bool,
    /// The session this page started earlier, kept in the browser tab, so moving between pages does not start a new one.
    #[serde(default)] session: Option<String>,
}

pub async fn start(State(app): State<App>, Path(key): Path<String>, ClientIp(ip): ClientIp, headers: HeaderMap, Json(b): Json<Start>) -> Result<Json<Value>> {
    let w = load(&app, &key).await?.ok_or_else(|| AppError::not_found("This chat is not available."))?;
    let preview = if b.preview {
        let u = auth::signed_in(&app, &headers).await?.filter(|u| u.role == "admin").ok_or_else(|| AppError::forbidden("Only an admin can preview this chat."))?;
        // A preview only runs inside Elmu itself.
        if b.ancestors.first().is_some_and(|a| origin_of(a) != origin_of(&app.public_url)) { return Err(AppError::forbidden("A preview only opens inside Elmu.")); }
        Some(u)
    } else { None };
    if preview.is_none() {
        if !w.active { return Err(AppError::forbidden("This chat is turned off.")); }
        if w.origins.is_empty() { return Err(AppError::forbidden("This chat has no allowed websites yet.")); }
        // Browsers that report where the frame sits are checked here too; all of them refuse to draw it elsewhere.
        if let Some(parent) = b.ancestors.first() && !origin_allowed(&w.origins, parent) {
            // Said once in a while, so a busy page elsewhere does not fill the log.
            if app.visitors.allow(&format!("tell-refused:{}", w.id), 1, QUIET) { super::audit(&app, None, "embed.refused", json!({ "embed": w.id, "site": plain(parent, 200, false) })).await; }
            return Err(AppError::forbidden("This chat is not allowed on this website."));
        }
    }
    let v = b.visitor.trim();
    if v.len() < 16 || v.len() > 100 || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { return Err(AppError::bad("The widget sent an id it should not have.")); }
    let unauthorised = |m: &str| AppError(StatusCode::UNAUTHORIZED, m.into());
    let person = if let Some(u) = &preview {
        Some(Person { id: format!("preview:{}", u.id), name: Some(format!("{} (preview)", u.name)) })
    } else {
        let token = b.identity.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let secret = match &w.secret { Some(s) => Some(super::open_secret(&app, w.id, s)?), None => None };
        match (w.access.as_str(), token, secret) {
            ("verified", None, _) => return Err(unauthorised("This chat is for signed-in visitors, and the website did not say who you are.")),
            ("verified", Some(_), None) => return Err(unauthorised("This chat has no secret to check visitors with.")),
            ("verified", Some(t), Some(s)) => Some(verify_visitor(t, &s, chrono::Utc::now().timestamp()).map_err(unauthorised)?),
            // A public widget may still be told who the visitor is; a token that does not check out is ignored.
            (_, Some(t), Some(s)) => verify_visitor(t, &s, chrono::Utc::now().timestamp()).ok(),
            _ => None,
        }
    };
    let visitor = match &person { Some(p) => crypto::digest(&format!("person:{}:{}", w.id, p.id)), None => crypto::digest(&format!("visitor:{}:{v}", w.id)) };
    let name = person.as_ref().and_then(|p| p.name.clone());
    let kept = b.session.as_deref().filter(|t| preview.is_none() && app.visitors.reuse(t, w.id, &visitor, &person));
    let session = match kept {
        Some(t) => t.to_string(),
        None => {
            // New sessions are limited per address: per widget, and across all of them.
            let ten = Duration::from_secs(600);
            if !app.visitors.allow(&format!("start:{}:{ip}", w.id), 60, ten) || !app.visitors.allow(&format!("start-all:{ip}"), 300, ten) {
                return Err(too_many("Too many new chats from here. Wait a few minutes."));
            }
            app.visitors.open(w.id, visitor.clone(), person, preview.is_some(), &ip)
        }
    };
    // The visitor's latest conversation from the last week, so it carries on across pages.
    let last: Option<Uuid> = sqlx::query_scalar("select id from embed_chats where embed_id = $1 and visitor = $2 and updated_at > now() - interval '7 days' order by updated_at desc limit 1")
        .bind(w.id).bind(&visitor).fetch_optional(&app.db).await?;
    let chat = match last { Some(id) => Some(json!({ "id": id, "messages": messages(&app, id).await? })), None => None };
    Ok(Json(json!({ "session": session, "look": w.look, "uploads": w.uploads, "name": name, "chat": chat, "max_chars": w.limits.max_chars, "preview": preview.is_some() })))
}

/// A conversation's messages as the visitor sees them.
pub async fn messages(app: &App, chat: Uuid) -> Result<Vec<Value>> {
    let rows: Vec<(String, Db<Vec<Part>>, Option<String>)> = sqlx::query_as("select role, parts, error from embed_messages where chat_id = $1 order by id").bind(chat).fetch_all(&app.db).await?;
    Ok(rows.into_iter().map(|(role, parts, error)| json!({ "role": role, "parts": chat::for_visitor_saved(&parts.0), "error": error.map(|e| visitor_error(&e)) })).collect())
}

/// What a visitor is told when an answer does not work. They are not the admin, so setup problems stay vague.
fn visitor_error(e: &str) -> String {
    if e == chat::WITHDRAWN { return e.into(); }
    match kind_of(e) {
        "stopped" => "Stopped.".into(),
        "limit" => "That was more than the assistant can take in one go. Try a shorter question, or ask one thing at a time.".into(),
        "refused" => "Sorry, the assistant can't help with that. Try asking another way.".into(),
        "interrupted" => "The answer was cut off. Please try again.".into(),
        _ => "Sorry, the assistant is not available right now. Please try again in a little while.".into(),
    }
}

fn session(app: &App, headers: &HeaderMap, w: Uuid) -> Result<super::Session> {
    let token = headers.get("x-elmu-session").and_then(|v| v.to_str().ok()).unwrap_or("");
    app.visitors.get(token).filter(|s| s.embed == w).ok_or_else(|| AppError(StatusCode::UNAUTHORIZED, "This chat session has ended. Reload the page to start again.".into()))
}

/// Letters, digits, punctuation and line breaks; no control characters or invisible marks that could hide text.
fn clean_question(s: &str) -> String {
    s.chars().filter(|c| (!c.is_control() || *c == '\n') && !matches!(*c as u32, 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0xFEFF | 0xE0000..=0xE007F)).collect::<String>().trim().to_string()
}

#[derive(Deserialize)]
pub struct Ask { #[serde(default)] chat: Option<Uuid>, #[serde(default)] text: String, #[serde(default)] files: Vec<Uuid> }

pub async fn ask(State(app): State<App>, Path(key): Path<String>, ClientIp(ip): ClientIp, headers: HeaderMap, Json(b): Json<Ask>) -> Result<impl IntoResponse> {
    let w = load(&app, &key).await?.ok_or_else(|| AppError::not_found("This chat is not available."))?;
    let s = session(&app, &headers, w.id)?;
    if !w.active && !s.preview { return Err(AppError::forbidden("This chat is turned off.")); }
    let text = clean_question(&b.text);
    if text.is_empty() && b.files.is_empty() { return Err(AppError::bad("Type a question first.")); }
    if text.chars().count() > w.limits.max_chars as usize { return Err(AppError::bad(format!("Keep your question under {} characters.", w.limits.max_chars))); }
    if b.files.len() > MAX_FILES { return Err(AppError::bad("Attach up to two files to one question.")); }
    if app.closing.load(std::sync::atomic::Ordering::SeqCst) { return Err(AppError::bad("The assistant is restarting. Ask again in a minute.")); }
    if !b.files.is_empty() {
        if !w.uploads && !s.preview { return Err(AppError::bad("This chat does not take files.")); }
        let mine: i64 = sqlx::query_scalar("select count(*) from embed_files where id = any($1) and embed_id = $2 and visitor = $3 and (chat_id is null or chat_id = $4)")
            .bind(&b.files).bind(w.id).bind(&s.visitor).bind(b.chat).fetch_one(&app.db).await?;
        if mine != b.files.len() as i64 { return Err(AppError::bad("One of the files is gone. Attach it again.")); }
    }
    let busy = app.visitors.start(&s.visitor).ok_or_else(|| AppError::bad("Wait for the answer before asking again."))?;
    // Limits: per widget each day, per visitor, and per address (so a fresh visitor id does not reset them).
    let today: i64 = sqlx::query_scalar("select count(*) from embed_messages m join embed_chats c on c.id = m.chat_id
            where c.embed_id = $1 and c.updated_at > now() - interval '1 day' and m.role = 'user' and m.created_at > now() - interval '1 day'")
        .bind(w.id).fetch_one(&app.db).await?;
    if today >= w.limits.per_day as i64 && !s.preview {
        if app.visitors.allow(&format!("tell-limit:{}", w.id), 1, QUIET) { super::audit(&app, None, "embed.daily_limit", json!({ "embed": w.id, "limit": w.limits.per_day })).await; }
        return Err(too_many("The assistant has answered as many questions as it can today. Please try again tomorrow."));
    }
    let hourly = if s.preview { w.limits.per_visitor_hour.saturating_mul(5) } else { w.limits.per_visitor_hour };
    let slow = "You've asked a lot in a short time. Please wait a while and try again.";
    if !app.visitors.allow(&format!("ask:{}:{}", w.id, hex(&s.visitor)), hourly, HOUR) { return Err(too_many(slow)); }
    if !s.preview && !app.visitors.allow(&format!("ask-ip:{}:{ip}", w.id), w.limits.per_visitor_hour.saturating_mul(3), HOUR) { return Err(too_many(slow)); }
    let engine = engines::open(&app, None).await?.ok_or_else(|| AppError::bad("Sorry, the assistant is not available right now."))?;
    let mut sources = open_sources(&app, &w.source_ids).await?;
    // A widget that may only share totals does not read documents out to visitors.
    if !w.records {
        for s in &mut sources { s.files = 0; s.documents = 0; }
        sources.retain(|s| !s.tables.is_empty());
    }
    let docs: Vec<(String, String)> = sqlx::query_as("select title, body from embed_docs where embed_id = $1 and active order by created_at").bind(w.id).fetch_all(&app.db).await?;
    let rules = airules::section(&airules::load(&app).await?);
    let web = if w.web { crate::search::mode(&app, engine.provider.kind).await? } else { None };
    // Visitors may search, but the AI does not open pages for them.
    let web = web.map(|m| match m { crate::search::Mode::Native(mut n) => { n.fetch = false; crate::search::Mode::Native(n) } other => other });
    let workspace = setup::workspace(&app).await?;
    let org = workspace.as_ref().and_then(|v| v["name"].as_str()).unwrap_or("").to_string();
    let about = workspace.as_ref().and_then(|v| v["about"].as_str()).unwrap_or("").to_string();

    let chat = match b.chat {
        Some(id) => {
            let n: Option<i64> = sqlx::query_scalar("select (select count(*) from embed_messages m where m.chat_id = c.id and m.role = 'user') from embed_chats c where c.id = $1 and c.embed_id = $2 and c.visitor = $3")
                .bind(id).bind(w.id).bind(&s.visitor).fetch_optional(&app.db).await?;
            match n {
                None => return Err(AppError::not_found("That conversation is gone. Start a new one.")),
                Some(n) if n >= MAX_QUESTIONS => return Err(AppError::bad("This conversation is long. Start a new one to keep going.")),
                _ => id,
            }
        }
        None => {
            let title = if text.is_empty() { "A file".to_string() } else { text.chars().take(80).collect() };
            sqlx::query_scalar("insert into embed_chats (embed_id, visitor, person, person_name, title) values ($1, $2, $3, $4, $5) returning id")
                .bind(w.id).bind(&s.visitor).bind(&s.person).bind(&s.name).bind(title).fetch_one(&app.db).await?
        }
    };
    let (mut msgs, queries) = history(&app, chat, &sources).await?;
    let files: Vec<VFile> = if b.files.is_empty() { vec![] } else {
        let got: Vec<VFile> = sqlx::query_as("update embed_files set chat_id = $2 where id = any($1) and embed_id = $3 and visitor = $4 and (chat_id is null or chat_id = $2) returning id, name, mime, size, kind, data, body")
            .bind(&b.files).bind(chat).bind(w.id).bind(&s.visitor).fetch_all(&app.db).await?;
        if got.len() != b.files.len() { return Err(AppError::bad("One of the files is gone. Attach it again.")); }
        got
    };
    msgs.push(question(&text, &files, true));
    let mut said: Vec<Part> = files.iter().map(|f| Part::File { id: f.id, name: f.name.clone(), mime: f.mime.clone(), size: f.size.into(), kind: f.kind.clone() }).collect();
    if !text.is_empty() { said.push(Part::Text { text: text.clone() }); }
    save(&app, chat, "user", &said, None).await?;
    sqlx::query("update embed_chats set updated_at = now() where id = $1").bind(chat).execute(&app.db).await?;

    let visitor = Visitor {
        embed: w.id, name: w.look.title.clone(), org, purpose: w.purpose.clone(), tone: w.tone.describe(),
        docs: docs.into_iter().map(|(title, body)| Doc { title, body }).collect(), records: w.records, person: s.name.clone(),
        // The same each time, so a provider that remembers the start of the instructions can.
        canary: format!("elmu-{}", app.vault.marker(&format!("widget:{}", w.id))),
    };
    let (out, rx) = mpsc::unbounded_channel::<Value>();
    let _ = out.send(json!({ "chat": chat }));
    let embed = w.id;
    tokio::spawn(async move {
        let _busy = busy;
        let (mut parts, mut usage) = (vec![], Usage::default());
        let answer = Answer { app: &app, user: None, engine: &engine, sources: &sources, rules: &rules, about: &about, next_query: queries, out: &out, keep: None, web: web.as_ref(), visitor: Some(&visitor) };
        // A visitor who closes the page stops the answer, so nobody pays for words no one reads.
        let end = tokio::select! {
            r = answer.run(msgs, &mut parts, &mut usage) => r.err().map(|e| e.1),
            _ = out.closed() => Some(STOPPED.into()),
        };
        drop(answer);
        chat::settle(&mut parts, "Stopped.");
        let saved = save(&app, chat, "assistant", &parts, end.as_deref()).await;
        let _ = sqlx::query("update embed_chats set updated_at = now() where id = $1").bind(chat).execute(&app.db).await;
        let used = sqlx::query("insert into usage_events (user_id, embed_id, kind, model, input_tokens, cached_tokens, output_tokens) values (null, $1, $2, $3, $4, $5, $6)")
            .bind(embed).bind(engine.provider.kind.as_str()).bind(&engine.model).bind(usage.input).bind(usage.cached).bind(usage.output).execute(&app.db).await;
        if let Err(e) = used { tracing::error!("usage: {e}"); }
        let error = end.or_else(|| saved.err().map(|_| "The answer could not be saved.".into()));
        if let Some(e) = &error && !matches!(kind_of(e), "stopped" | "refused" | "limit") { tracing::warn!("widget answer: {e}"); }
        let _ = out.send(json!({ "done": true, "error": error.as_deref().map(visitor_error) }));
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) });
    Ok(chats::events(stream))
}

/// A file a visitor attached.
#[derive(sqlx::FromRow)]
struct VFile { id: Uuid, name: String, mime: String, size: i32, kind: String, data: Option<Vec<u8>>, body: Option<String> }

fn question(text: &str, files: &[VFile], images: bool) -> Msg {
    let mut t = String::new();
    for f in files {
        match (&f.body, &f.data) {
            (Some(body), _) => t += &format!("<file name=\"{}\">\n{}\n</file>\n\n", f.name.replace(['"', '<', '>'], "'"), body.replace("</file", "</ file")),
            (None, Some(_)) if !images => t += &format!("[The visitor shared an image earlier: {}]\n\n", f.name),
            _ => {}
        }
    }
    t += text;
    let pics: Vec<Image> = if images { files.iter().filter_map(|f| Some(Image { mime: f.mime.clone(), data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, f.data.as_ref()?) })).collect() } else { vec![] };
    if pics.is_empty() { Msg::User(t) } else { Msg::UserImages { text: t, images: pics } }
}

async fn save(app: &App, chat: Uuid, role: &str, parts: &[Part], error: Option<&str>) -> Result<()> {
    let clean = serde_json::to_string(parts).map_err(AppError::internal)?.replace("\\u0000", "");
    sqlx::query("insert into embed_messages (chat_id, role, parts, error) values ($1, $2, $3::jsonb, $4)").bind(chat).bind(role).bind(clean).bind(error).execute(&app.db).await?;
    Ok(())
}

/// Earlier messages for the model, and how many lookups the conversation has had.
async fn history(app: &App, chat: Uuid, sources: &[Source]) -> Result<(Vec<Msg>, usize)> {
    let queries: i64 = sqlx::query_scalar("select count(*) from embed_messages m, jsonb_array_elements(m.parts) p where m.chat_id = $1 and p->>'type' = 'query'").bind(chat).fetch_one(&app.db).await?;
    let rows: Vec<(i64, String, Db<Vec<Part>>, Option<String>)> = sqlx::query_as("select id, role, parts, error from embed_messages where chat_id = $1 order by id desc limit $2").bind(chat).bind(PAST_MESSAGES).fetch_all(&app.db).await?;
    let ids: Vec<Uuid> = rows.iter().flat_map(|(_, _, p, _)| p.0.iter().filter_map(|p| match p { Part::File { id, .. } => Some(*id), _ => None })).collect();
    let stored: Vec<VFile> = if ids.is_empty() { vec![] } else {
        sqlx::query_as("select id, name, mime, size, kind, null::bytea as data, body from embed_files where id = any($1) and chat_id = $2").bind(&ids).bind(chat).fetch_all(&app.db).await?
    };
    let mut groups = vec![];
    for (no, role, parts, error) in rows {
        groups.push(if role == "user" {
            // Earlier files come back as their start only, so each question does not carry them whole again.
            let files: Vec<VFile> = parts.0.iter().filter_map(|p| match p { Part::File { id, .. } => stored.iter().find(|s| s.id == *id).map(|f| VFile { id: f.id, name: f.name.clone(), mime: f.mime.clone(), size: f.size, kind: f.kind.clone(), data: None,
                body: f.body.as_ref().map(|b| if b.chars().count() > EARLIER_TEXT { format!("{}\n[… the rest of this file was read earlier in the conversation]", b.chars().take(EARLIER_TEXT).collect::<String>()) } else { b.clone() }) }), _ => None }).collect();
            let text = parts.0.iter().filter_map(|p| match p { Part::Text { text } => Some(text.as_str()), _ => None }).collect::<Vec<_>>().join("\n");
            vec![question(&text, &files, false)]
        } else if error.is_some() { vec![Msg::Assistant { text: "(No answer was given.)".into(), calls: vec![], raw: None }] } else { replay(&parts.0, sources, no) });
    }
    let mut msgs: Vec<Msg> = groups.into_iter().rev().flatten().collect();
    while msgs.first().is_some_and(|m| !matches!(m, Msg::User(_) | Msg::UserImages { .. })) { msgs.remove(0); }
    Ok((msgs, queries as usize))
}

/// The sources a widget shares, if they are still switched on.
pub async fn open_sources(app: &App, ids: &[Uuid]) -> Result<Vec<Source>> {
    type R = (Uuid, String, String, Db<Target>, Vec<u8>, String, Db<Vec<Rule>>);
    let rows: Vec<R> = sqlx::query_as("select id, kind, name, config, secret, description, rules from sources where id = any($1) and active order by created_at").bind(ids).fetch_all(&app.db).await?;
    let mut out: Vec<Source> = vec![];
    for (id, kind, name, target, secret, description, rules) in rows {
        let mut tables: Vec<Table> = crate::api::sources::tables(app, id, false).await?.into_iter().map(|(_, t)| t).collect();
        let (files, documents) = if kind == "files" { crate::docs::counts(app, id).await? } else { (0, 0) };
        // A file source with only documents in it has no tables, and is still worth asking.
        if tables.is_empty() && files == 0 { continue; }
        crate::sources::rules::Applied::new(&rules.0).mask_tables(&mut tables);
        let label = format!("Data {}", out.len() + 1);
        let _ = name;
        let password = app.vault.open(&format!("source:{id}"), &secret).map_err(AppError::internal)?;
        out.push(Source { id, label, kind: Kind::parse(&kind)?, target: target.0, password, tables, description, rules: rules.0, files, documents });
    }
    Ok(out)
}

pub async fn upload(State(app): State<App>, Path(key): Path<String>, headers: HeaderMap, body: Bytes) -> Result<Json<Value>> {
    let w = load(&app, &key).await?.ok_or_else(|| AppError::not_found("This chat is not available."))?;
    let s = session(&app, &headers, w.id)?;
    if !w.active && !s.preview { return Err(AppError::forbidden("This chat is turned off.")); }
    if !w.uploads && !s.preview { return Err(AppError::forbidden("This chat does not take files.")); }
    let lots = "That is a lot of files. Please wait a while.";
    if !app.visitors.allow(&format!("file:{}:{}", w.id, hex(&s.visitor)), 10, HOUR) || (!s.preview && !app.visitors.allow(&format!("file-ip:{}:{}", w.id, s.ip), 30, HOUR)) { return Err(too_many(lots)); }
    if !s.preview && !app.visitors.allow(&format!("file-day:{}", w.id), 1000, Duration::from_secs(86400)) { return Err(too_many(lots)); }
    if body.len() > VISITOR_FILE { return Err(AppError::bad("Files can be up to 5 MB.")); }
    let raw = headers.get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or("file");
    let name = plain(&percent_decode(raw), 120, false);
    let name = if name.is_empty() { "file".to_string() } else { name };
    let read = files::read(&name, &body).await;
    let id = Uuid::new_v4();
    let size = body.len() as i32;
    let out = match read.map_err(AppError::bad)? {
        Upload::Image { mime } => {
            sqlx::query("insert into embed_files (id, embed_id, visitor, name, mime, size, kind, data) values ($1, $2, $3, $4, $5, $6, 'image', $7)")
                .bind(id).bind(w.id).bind(&s.visitor).bind(&name).bind(mime).bind(size).bind(body.as_ref()).execute(&app.db).await?;
            json!({ "id": id, "name": name, "kind": "image", "size": size, "mime": mime })
        }
        Upload::Document { text, .. } => {
            let text: String = text.replace('\0', "").chars().take(VISITOR_TEXT).collect();
            sqlx::query("insert into embed_files (id, embed_id, visitor, name, mime, size, kind, body) values ($1, $2, $3, $4, 'text/plain', $5, 'document', $6)")
                .bind(id).bind(w.id).bind(&s.visitor).bind(&name).bind(size).bind(&text).execute(&app.db).await?;
            json!({ "id": id, "name": name, "kind": "document", "size": size, "mime": "text/plain" })
        }
    };
    Ok(Json(out))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) { out.push(v); i += 3; }
        else { out.push(b[i]); i += 1; }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_characters_are_taken_out_of_questions() {
        assert_eq!(clean_question(" Hi\u{200B} there\u{202E}\u{7}\nok \u{E0041}"), "Hi there\nok");
    }
    #[test]
    fn the_frame_policy_names_only_checked_sites() {
        let p = frame_policy(&["https://example.com".into(), "https://x.com; script-src *".into()]);
        assert!(p.ends_with("frame-ancestors 'self' https://example.com"));
        assert_eq!(origin_of("https://Elmu.Example.com:8443/embed/w_1?x"), Some("https://elmu.example.com:8443".into()));
    }
    #[test]
    fn file_names_are_decoded() { assert_eq!(percent_decode("price%20list.pdf"), "price list.pdf"); assert_eq!(percent_decode("100%"), "100%"); }
}
