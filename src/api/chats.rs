use super::{engines, projects};
use crate::{App, auth::User, chat::{Answer, Part, Source, replay}, error::{AppError, Result}, llm::{Image, Msg, Usage}, sources::{Kind, Table, Target, rules::Rule}};
use axum::{Json, extract::{Path, State}, http::HeaderName, response::{IntoResponse, sse::{Event, KeepAlive, Sse}}};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, types::Json as Db};
use futures_util::{Stream, StreamExt};
use std::{collections::HashMap, convert::Infallible, sync::{Arc, Mutex}};
use tokio::sync::{Notify, broadcast, mpsc, watch};
use uuid::Uuid;

const MAX_QUESTION: usize = 8_000;
const PAST_MESSAGES: i64 = 20;
const PAST_BYTES: usize = 120_000;
const AT_ONCE: usize = 3;
const MAX_FILES: usize = 6;
/// Older images are named instead of sent again, so a long chat does not keep paying for them.
const PAST_IMAGES: usize = 3;
const PAST_IMAGE_BYTES: i64 = 10 * 1024 * 1024;
/// What an image counts for when deciding how much history fits.
const IMAGE_BYTES: usize = 6_000;

/// Which chats are being answered now, and for whom.
#[derive(Default)]
pub struct Busy(pub Mutex<HashMap<Uuid, Arc<Running>>>);
pub const STOPPED: &str = "You stopped this answer.";
pub const TOO_MANY: &str = "You already have three answers running. Wait for one to finish.";
pub const INTERRUPTED: &str = "This answer was interrupted before it finished.";
/// How often an answer's progress is saved, at most.
const KEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// Answers cut off by a restart or crash are kept as interrupted answers, with what they had done.
pub async fn recover(db: &sqlx::PgPool) -> Result<()> {
    let drafts: Vec<(Uuid, Db<Vec<Part>>)> = sqlx::query_as("delete from answer_drafts returning chat_id, parts").fetch_all(db).await?;
    for (chat, mut parts) in drafts {
        crate::chat::settle(&mut parts.0, "Interrupted.");
        let clean = serde_json::to_string(&parts.0).map_err(AppError::internal)?.replace("\\u0000", "");
        sqlx::query("insert into messages (chat_id, role, parts, error) values ($1, 'assistant', $2::jsonb, $3)").bind(chat).bind(clean).bind(INTERRUPTED).execute(db).await?;
    }
    Ok(())
}

/// Says no to new answers while Elmu is shutting down, then waits for the running ones to finish.
pub async fn wind_down(app: &App, longest: std::time::Duration) {
    app.closing.store(true, std::sync::atomic::Ordering::SeqCst);
    let until = std::time::Instant::now() + longest;
    loop {
        // A scheduled question still has its email to send after its answer is done.
        let left = app.busy.0.lock().unwrap_or_else(|e| e.into_inner()).len().max(super::saved::at_work());
        if left == 0 || std::time::Instant::now() >= until {
            if left > 0 { tracing::warn!("shutting down with {left} answers still running; they are kept as interrupted"); }
            // Open pages are let go, so the server does not wait on them; they connect again once it is back.
            let _ = app.news.send((Uuid::nil(), json!({ "bye": true })));
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// An answer being written. It runs on the server whether or not a page is watching, so closing the tab or
/// losing the connection does not lose it. It keeps what it has sent so far, so a page that opens later, or
/// connects again, catches up from the start.
pub struct Running { user: Uuid, log: Mutex<Vec<Value>>, tx: broadcast::Sender<Value>, stop: Notify }
impl Running {
    fn push(&self, v: Value) {
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.push(v.clone());
        let _ = self.tx.send(v);
    }
    /// Everything so far, then each event as it comes, ending with the one that says it is done.
    pub fn follow(&self) -> impl Stream<Item = Value> + use<> {
        let (past, rx) = { let log = self.log.lock().unwrap_or_else(|e| e.into_inner()); (log.clone(), self.tx.subscribe()) };
        let done = past.iter().any(|v| v.get("done").is_some());
        futures_util::stream::iter(past).chain(futures_util::stream::unfold((rx, done), |(mut rx, done)| async move {
            if done { return None; }
            // A page that falls far behind is let go; it connects again and catches up from the log.
            let v = rx.recv().await.ok()?;
            let d = v.get("done").is_some();
            Some((v, (rx, d)))
        }))
    }
}
pub fn events(s: impl Stream<Item = Value> + Send + 'static) -> impl IntoResponse {
    let s = s.map(|v| Ok::<_, Infallible>(Event::default().data(v.to_string())));
    // Stops nginx from holding the answer back until it is complete.
    ([(HeaderName::from_static("x-accel-buffering"), "no")], Sse::new(s).keep_alive(KeepAlive::default()))
}

/// Tells a person's open pages that their chats changed, so the side menu updates without asking again and again.
pub fn tell(app: &App, user: Uuid, v: Value) { let _ = app.news.send((user, v)); }

/// One stream per open page, carrying only that person's news.
pub async fn news(State(app): State<App>, u: User) -> impl IntoResponse {
    let rx = app.news.subscribe();
    let s = futures_util::stream::unfold((rx, false), move |(mut rx, over)| async move {
        if over { return None; }
        loop {
            match rx.recv().await {
                Ok((who, v)) if who == u.id => return Some((v, (rx, false))),
                Ok((who, v)) if who.is_nil() => return Some((v, (rx, true))),
                Ok(_) => continue,
                // Missed some: say so, and the page reloads its list.
                Err(broadcast::error::RecvError::Lagged(_)) => return Some((json!({ "chats": true }), (rx, false))),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    events(s)
}

/// What kind of trouble an answer ran into, so the page can say what to do about it.
pub fn kind_of(e: &str) -> &'static str {
    let has = |w: &[&str]| w.iter().any(|w| e.contains(w));
    if e == STOPPED { "stopped" }
    else if has(&["limiting requests", "stopped answering", "connection to the AI dropped", "answered with error 5", "reach", "timed out", "busy", "overloaded"]) { "busy" }
    else if has(&["refused that key", "does not have that model", "No AI model is set up", "credit"]) { "setup" }
    else if has(&["more steps than", "too long", "cut off"]) { "limit" }
    else if has(&["declined"]) { "refused" }
    else if has(&["interrupted"]) { "interrupted" }
    else { "other" }
}

struct Turn(App, Uuid);
impl Turn {
    /// A question asked the moment the one before it was stopped may arrive while that answer is still being
    /// put away, so it waits a few seconds for the chat to be free.
    async fn take(app: &App, chat: Uuid, user: Uuid) -> Result<(Self, Arc<Running>)> {
        for _ in 0..50 {
            {
                let mut m = app.busy.0.lock().unwrap_or_else(|e| e.into_inner());
                if !m.contains_key(&chat) {
                    if m.values().filter(|r| r.user == user).count() >= AT_ONCE { return Err(AppError::bad(TOO_MANY)); }
                    let run = Arc::new(Running { user, log: Mutex::new(vec![]), tx: broadcast::channel(4096).0, stop: Notify::new() });
                    m.insert(chat, run.clone());
                    return Ok((Self(app.clone(), chat), run));
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        Err(AppError::bad("Elmu is still answering in this chat."))
    }
}
impl Drop for Turn { fn drop(&mut self) { self.0.busy.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.1); } }

#[derive(Serialize, FromRow)]
pub struct Summary { id: Uuid, title: String, project_id: Option<Uuid>, updated_at: DateTime<Utc>, state: String, unread: bool }
pub async fn list(State(app): State<App>, u: User) -> Result<Json<Value>> {
    let mut chats: Vec<Summary> = sqlx::query_as("select id, title, project_id, updated_at,
        case when (select role = 'assistant' and error is null from messages where chat_id = chats.id order by id desc limit 1) then 'done' else 'stopped' end state,
        coalesce((select created_at > chats.read_at from messages where chat_id = chats.id order by id desc limit 1), false) unread from chats where user_id = $1 order by position desc limit 500").bind(u.id).fetch_all(&app.db).await?;
    {
        let busy = app.busy.0.lock().unwrap_or_else(|e| e.into_inner());
        for c in &mut chats { if busy.contains_key(&c.id) { c.state = "busy".into(); } }
    }
    // Admins see how many reported answers wait for them.
    let reports: Option<i64> = if u.role == "admin" { Some(sqlx::query_scalar("select count(*) from answer_reports where state = 'open'").fetch_one(&app.db).await?) } else { None };
    Ok(Json(json!({ "projects": projects::all(&app.db, u.id).await?, "chats": chats, "reports": reports })))
}

#[derive(FromRow)]
pub struct Message { role: String, parts: Db<Vec<Part>>, error: Option<String> }
/// Messages as people see them, without query text.
pub fn shown(ms: &[Message]) -> Vec<Value> { ms.iter().map(|m| json!({ "role": m.role, "parts": crate::chat::shown_saved(&m.parts.0), "error": m.error, "kind": m.error.as_deref().map(kind_of) })).collect() }
fn gone() -> AppError { AppError::not_found("That chat does not exist.") }

/// Every row of one saved lookup, newest first if a number was used twice. `upto` limits it to a shared part of the chat.
pub async fn rows_of(app: &App, chat: Uuid, query: &str, upto: Option<i64>) -> Result<Json<Value>> {
    let part: Option<Db<Part>> = sqlx::query_scalar("select p from messages m, jsonb_array_elements(m.parts) p
        where m.chat_id = $1 and p->>'type' = 'query' and p->>'id' = $2 and m.id <= coalesce($3, m.id) order by m.id desc limit 1")
        .bind(chat).bind(query).bind(upto).fetch_optional(&app.db).await?;
    match part.map(|p| p.0) {
        Some(Part::Query { columns, rows, truncated, error: None, .. }) => Ok(Json(json!({ "columns": columns, "rows": rows, "truncated": truncated }))),
        _ => Err(AppError::not_found("That result is gone.")),
    }
}
pub async fn results(State(app): State<App>, u: User, Path((id, query)): Path<(Uuid, String)>) -> Result<Json<Value>> {
    let mine: bool = sqlx::query_scalar("select exists (select 1 from chats where id = $1 and user_id = $2)").bind(id).bind(u.id).fetch_one(&app.db).await?;
    if !mine { return Err(gone()); }
    rows_of(&app, id, &query, None).await
}

/// Chats are private to their owner, admins included.
pub async fn one(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    // Looked at before the messages: an answer that finishes in between is then followed and found complete, not taken for one cut off.
    let running = app.busy.0.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&id);
    // Opening a chat counts as reading its answers.
    let (title, sources): (String, Vec<Uuid>) = sqlx::query_as("update chats set read_at = now() where id = $1 and user_id = $2 returning title, source_ids").bind(id).bind(u.id).fetch_optional(&app.db).await?.ok_or_else(gone)?;
    let messages: Vec<Message> = sqlx::query_as("select role, parts, error from messages where chat_id = $1 order by id").bind(id).fetch_all(&app.db).await?;
    // What only the owner sees beside each answer: whether they reported it, what came of that, and whether it is saved.
    type Mark = (i64, Option<String>, Option<String>, Option<Uuid>);
    let marks: Vec<Mark> = sqlx::query_as("select m.id, r.state, r.reply, s.id from messages m left join answer_reports r on r.message_id = m.id
            left join saved_questions s on s.message_id = m.id where m.chat_id = $1 order by m.id").bind(id).fetch_all(&app.db).await?;
    let mut messages = shown(&messages);
    for (m, (id, state, reply, saved)) in messages.iter_mut().zip(marks) {
        m["id"] = json!(id);
        if let Some(s) = state { m["report"] = json!({ "state": s, "reply": reply }); }
        if saved.is_some() { m["saved"] = json!(saved); }
    }
    Ok(Json(json!({ "id": id, "title": title, "sources": sources, "messages": messages, "running": running })))
}

/// Follows an answer that is still being written, from its start: after a reload, or from another tab.
pub async fn live(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    let run = app.busy.0.lock().unwrap_or_else(|e| e.into_inner()).get(&id).filter(|r| r.user == u.id).cloned();
    let run = run.ok_or_else(|| AppError::not_found("This answer is already finished."))?;
    Ok(events(run.follow()))
}

/// Stops an answer. Closing the page does not, so this is the only way.
pub async fn stop(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let run = app.busy.0.lock().unwrap_or_else(|e| e.into_inner()).get(&id).filter(|r| r.user == u.id).cloned();
    if let Some(r) = run { r.stop.notify_one(); }
    Ok(Json(json!({})))
}

/// Marks an answer as seen when it finished while the person was looking at it.
pub async fn read(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    sqlx::query("update chats set read_at = now() where id = $1 and user_id = $2").bind(id).bind(u.id).execute(&app.db).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Rename { title: String }
pub async fn rename(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<Rename>) -> Result<Json<Value>> {
    let t = title(&b.title);
    if t.is_empty() { return Err(AppError::bad("Enter a title.")); }
    let n = sqlx::query("update chats set title = $3 where id = $1 and user_id = $2").bind(id).bind(u.id).bind(t).execute(&app.db).await?.rows_affected();
    if n == 0 { Err(gone()) } else { Ok(Json(json!({}))) }
}
pub async fn remove(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let n = sqlx::query("delete from chats where id = $1 and user_id = $2").bind(id).bind(u.id).execute(&app.db).await?.rows_affected();
    if n == 0 { return Err(gone()); }
    // Nobody will read an answer that is still being written there.
    let run = app.busy.0.lock().unwrap_or_else(|e| e.into_inner()).get(&id).filter(|r| r.user == u.id).cloned();
    if let Some(r) = run { r.stop.notify_one(); }
    Ok(Json(json!({})))
}

/// Starts a new chat that carries on from a full copy of this one. The original stays as it is.
pub async fn copy(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    if app.busy.0.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&id) { return Err(AppError::bad("Elmu is still answering in this chat. Copy it when the answer is done.")); }
    let new = Uuid::new_v4();
    let mut tx = app.db.begin().await?;
    let old: String = sqlx::query_scalar("select title from chats where id = $1 and user_id = $2 for share").bind(id).bind(u.id).fetch_optional(&mut *tx).await?.ok_or_else(gone)?;
    sqlx::query("insert into chats (id, user_id, title, source_ids, project_id) select $1, user_id, $3, source_ids, project_id from chats where id = $2").bind(new).bind(id).bind(title(&format!("Copy of {old}"))).execute(&mut *tx).await?;
    sqlx::query("insert into messages (chat_id, role, parts, error, created_at) select $1, role, parts, error, created_at from messages where chat_id = $2 order by id").bind(new).bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": new })))
}

#[derive(Deserialize)]
pub struct Move { before: Option<Uuid>, project: Option<Uuid> }
/// Files a chat under a project, or under none, right above another chat or last.
pub async fn reorder(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<Move>) -> Result<Json<Value>> {
    let mut tx = app.db.begin().await?;
    projects::check(&mut tx, u.id, b.project).await?;
    let (ids, places): (Vec<Uuid>, Vec<i64>) = sqlx::query_as::<_, (Uuid, i64)>("select id, position from chats where user_id = $1 order by position desc for update").bind(u.id).fetch_all(&mut *tx).await?.into_iter().unzip();
    let ids = moved(ids, id, b.before).ok_or_else(gone)?;
    // The same set of positions is dealt out again, so other people's chats are never involved.
    sqlx::query("update chats c set position = v.place from unnest($1::uuid[], $2::bigint[]) v(id, place) where c.id = v.id and c.position <> v.place").bind(&ids).bind(&places).execute(&mut *tx).await?;
    sqlx::query("update chats set project_id = $2 where id = $1").bind(id).bind(b.project).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({})))
}
fn moved(mut ids: Vec<Uuid>, id: Uuid, before: Option<Uuid>) -> Option<Vec<Uuid>> {
    if before == Some(id) { return ids.contains(&id).then_some(ids); }
    ids.remove(ids.iter().position(|x| *x == id)?);
    let at = match before { Some(b) => ids.iter().position(|x| *x == b)?, None => ids.len() };
    ids.insert(at, id);
    Some(ids)
}

/// The question as a one-line name: Markdown marks, list numbers and code fences are left out.
pub fn title(s: &str) -> String {
    let plain: Vec<&str> = s.lines().filter(|l| !l.trim_start().starts_with("```")).map(|l| {
        let l = l.trim_start();
        let digits = l.len() - l.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if (1..=4).contains(&digits) && l[digits..].starts_with(['.', ')']) && l[digits + 1..].starts_with(' ') { l[digits + 1..].trim_start() }
        else if let Some(r) = l.strip_prefix(['-', '*', '+', '•']).filter(|r| r.starts_with(' ')) { r.trim_start() } else { l }
    }).collect();
    let line = plain.join(" ").replace("**", "").replace('`', "").split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 70 { line } else { line.chars().take(69).collect::<String>() + "…" }
}

#[derive(Deserialize)]
pub struct Ask { pub chat: Option<Uuid>, pub project: Option<Uuid>, #[serde(default)] pub text: String, pub sources: Vec<Uuid>, #[serde(default)] pub files: Vec<Uuid>,
    /// Answers the last question again, in place of the answer that failed or was stopped.
    #[serde(default)] pub again: bool }

/// One attached file, as stored.
#[derive(FromRow)]
struct Stored { id: Uuid, name: String, mime: String, size: i32, kind: String, data: Option<Vec<u8>>, text: Option<String> }
impl Stored {
    fn part(&self) -> Part { Part::File { id: self.id, name: self.name.clone(), mime: self.mime.clone(), size: self.size.into(), kind: self.kind.clone() } }
}

fn clone_stored(f: &Stored) -> Stored { Stored { id: f.id, name: f.name.clone(), mime: f.mime.clone(), size: f.size, kind: f.kind.clone(), data: f.data.clone(), text: f.text.clone() } }

/// The question as the model reads it: documents inline as text, images beside it.
fn question(text: &str, files: &[Stored], images: bool) -> Msg {
    let mut t = String::new();
    for f in files {
        match (&f.text, &f.data) {
            (Some(body), _) => t += &format!("<file name=\"{}\">\n{}\n</file>\n\n", f.name.replace(['"', '<', '>'], "'"), body.replace("</file", "</ file")),
            (None, data) if !images || data.is_none() => t += &format!("[The person shared an image earlier: {}]\n\n", f.name),
            _ => {}
        }
    }
    t += text;
    let pics: Vec<Image> = if images { files.iter().filter_map(|f| Some(Image { mime: f.mime.clone(), data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, f.data.as_ref()?) })).collect() } else { vec![] };
    if pics.is_empty() { Msg::User(t) } else { Msg::UserImages { text: t, images: pics } }
}

/// Streams the answer as it is made. Closing the connection does not stop the work.
pub async fn ask(State(app): State<App>, u: User, Json(b): Json<Ask>) -> Result<impl IntoResponse> {
    let (_, run) = begin(&app, &u, b, None).await?;
    Ok(events(run.follow()))
}

/// A saved question being asked again: the name of its chat, and what the AI is told beside the question.
/// Each run starts afresh, so earlier runs in the same chat are not sent along.
pub struct Rerun { pub title: String, pub hint: String }

/// Starts an answer, which goes on by itself, and returns its chat and a way to follow it.
pub async fn begin(app: &App, u: &User, b: Ask, saved: Option<Rerun>) -> Result<(Uuid, Arc<Running>)> {
    let (app, u) = (app.clone(), u.clone());
    if u.role == "viewer" { return Err(AppError::forbidden("Viewers cannot ask questions. Ask an admin to make you a member.")); }
    let text = b.text.trim().to_string();
    if b.again && b.chat.is_none() { return Err(AppError::bad("There is no answer to try again.")); }
    if !b.again && text.is_empty() && b.files.is_empty() { return Err(AppError::bad("Type a question first.")); }
    if b.files.len() > MAX_FILES { return Err(AppError::bad("Attach up to six files to one question.")); }
    if text.len() > MAX_QUESTION { return Err(AppError::bad("That question is too long.")); }
    if app.closing.load(std::sync::atomic::Ordering::SeqCst) { return Err(AppError::bad("Elmu is restarting. Ask again in a minute.")); }
    let engine = engines::open(&app, None).await?.ok_or_else(|| AppError::bad("No AI model is set up yet. An admin can add one under AI engine."))?;
    let sources = open_sources(&app, &u, &b.sources).await?;
    if sources.is_empty() { return Err(AppError::bad("Choose at least one source to ask about.")); }
    let mut rules = super::airules::section(&super::airules::load(&app).await?);
    rules += &super::reports::section(&app, &sources).await?;
    let web = crate::search::mode(&app, engine.provider.kind).await?;
    let about = super::setup::workspace(&app).await?.map(|w| format!("{}. {}", w["name"].as_str().unwrap_or(""), w["about"].as_str().unwrap_or(""))).unwrap_or_default();

    let id = b.chat.unwrap_or_else(Uuid::new_v4);
    let (turn, run) = Turn::take(&app, id, u.id).await?;
    let ids: Vec<Uuid> = sources.iter().map(|s| s.id).collect();
    if b.chat.is_some() {
        let n = sqlx::query("update chats set source_ids = $3, updated_at = now() where id = $1 and user_id = $2").bind(id).bind(u.id).bind(&ids).execute(&app.db).await?.rows_affected();
        if n == 0 { return Err(gone()); }
    } else {
        let mut tx = app.db.begin().await?;
        projects::check(&mut tx, u.id, b.project).await?;
        let named = if let Some(s) = &saved { s.title.clone() } else if text.is_empty() { "Question about an attached file".to_string() } else { text.clone() };
        sqlx::query("insert into chats (id, user_id, title, source_ids, project_id) values ($1, $2, $3, $4, $5)").bind(id).bind(u.id).bind(title(&named)).bind(&ids).bind(b.project).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    if b.again {
        // Only the latest answer can be tried again, and only one that did not finish.
        let last: Option<(i64, String, Option<String>)> = sqlx::query_as("select id, role, error from messages where chat_id = $1 order by id desc limit 1").bind(id).fetch_optional(&app.db).await?;
        match last {
            Some((m, role, Some(_))) if role == "assistant" => { sqlx::query("delete from messages where id = $1").bind(m).execute(&app.db).await?; }
            Some((_, role, _)) if role == "user" => {}
            _ => return Err(AppError::bad("There is no answer to try again.")),
        }
    }
    // A saved question is asked afresh, so the earlier answers in its chat are not read at all.
    let queries = queries_in(&app, id).await?;
    let mut msgs = match &saved { Some(s) => vec![Msg::User(format!("{text}{}", s.hint))], None => history(&app, id, &sources).await? };
    if !b.again {
        // Files are claimed by this chat; one already used elsewhere, or someone else's, is refused.
        let files: Vec<Stored> = sqlx::query_as("update uploads set chat_id = $2 where id = any($1) and user_id = $3 and (chat_id is null or chat_id = $2)
                returning id, name, mime, size, kind, data, text").bind(&b.files).bind(id).bind(u.id).fetch_all(&app.db).await?;
        if files.len() != b.files.len() {
            // A chat made just for this question would stay behind empty.
            if b.chat.is_none() { sqlx::query("delete from chats where id = $1").bind(id).execute(&app.db).await?; }
            return Err(AppError::bad("One of the attached files is gone. Attach it again."));
        }
        let files: Vec<Stored> = b.files.iter().filter_map(|i| files.iter().position(|f| f.id == *i)).map(|i| clone_stored(&files[i])).collect();
        if saved.is_none() { msgs.push(question(&text, &files, true)); }
        let mut said: Vec<Part> = files.iter().map(Stored::part).collect();
        if !text.is_empty() { said.push(Part::Text { text }); }
        save(&app, id, "user", &said, None).await?;
    }

    tell(&app, u.id, json!({ "chats": true, "chat": id, "state": "busy" }));
    let (out, mut rx) = mpsc::unbounded_channel::<Value>();
    let log = run.clone();
    tokio::spawn(async move { while let Some(v) = rx.recv().await { log.push(v); } });
    let _ = out.send(json!({ "chat": id }));
    let follower = run.clone();
    // Progress is saved as it goes, so a restart or crash does not lose what was found.
    sqlx::query("insert into answer_drafts (chat_id) values ($1) on conflict (chat_id) do update set parts = '[]', updated_at = now()").bind(id).execute(&app.db).await?;
    let (keep, mut heard) = watch::channel(Vec::<Part>::new());
    let db = app.db.clone();
    let (over, mut ended) = tokio::sync::oneshot::channel::<()>();
    let keeper = tokio::spawn(async move {
        let mut last = false;
        while heard.changed().await.is_ok() {
            let parts = heard.borrow_and_update().clone();
            if let Ok(clean) = serde_json::to_string(&parts) {
                let r = sqlx::query("update answer_drafts set parts = $2::jsonb, updated_at = now() where chat_id = $1").bind(id).bind(clean.replace("\\u0000", "")).execute(&db).await;
                if let Err(e) = r { tracing::warn!("saving progress: {e}"); }
            }
            if last { break; }
            // Once the answer is done there is nothing to wait for.
            tokio::select! { _ = tokio::time::sleep(KEEP_EVERY) => {}, _ = &mut ended => last = true }
        }
    });
    tokio::spawn(async move {
        let (mut parts, mut usage) = (vec![], Usage::default());
        let answer = Answer { app: &app, user: Some(u.id), engine: &engine, sources: &sources, rules: &rules, about: &about, next_query: queries, out: &out, keep: Some(&keep), web: web.as_ref(), visitor: None };
        let end = tokio::select! {
            r = answer.run(msgs, &mut parts, &mut usage) => r.err().map(|e| e.1),
            _ = run.stop.notified() => Some(STOPPED.into()),
        };
        // The last progress is written before the answer is, so the draft cannot outlive it.
        drop(answer);
        drop(keep);
        let _ = over.send(());
        let _ = keeper.await;
        crate::chat::settle(&mut parts, "Stopped.");
        let saved = save(&app, id, "assistant", &parts, end.as_deref()).await;
        if saved.is_ok() && let Err(e) = sqlx::query("delete from answer_drafts where chat_id = $1").bind(id).execute(&app.db).await { tracing::warn!("draft: {e}"); }
        let used = sqlx::query("insert into usage_events (user_id, kind, model, input_tokens, cached_tokens, output_tokens) values ($1, $2, $3, $4, $5, $6)")
            .bind(u.id).bind(engine.provider.kind.as_str()).bind(&engine.model).bind(usage.input).bind(usage.cached).bind(usage.output).execute(&app.db).await;
        if let Err(e) = used { tracing::error!("usage: {e}"); }
        let message = saved.as_ref().ok().copied();
        let error = end.or_else(|| saved.err().map(|_| "The answer could not be saved.".into()));
        // Free the chat first, so whoever hears it is done can ask again at once.
        drop(turn);
        let kind = error.as_deref().map(kind_of);
        tell(&app, u.id, json!({ "chats": true, "chat": id, "state": if error.is_some() { "stopped" } else { "done" } }));
        let _ = out.send(json!({ "done": true, "error": error, "kind": kind, "message": message }));
    });
    Ok((id, follower))
}

async fn save(app: &App, chat: Uuid, role: &str, parts: &[Part], error: Option<&str>) -> Result<i64> {
    // Postgres cannot store a zero byte in JSON text.
    let clean = serde_json::to_string(parts).map_err(AppError::internal)?.replace("\\u0000", "");
    Ok(sqlx::query_scalar("insert into messages (chat_id, role, parts, error) values ($1, $2, $3::jsonb, $4) returning id").bind(chat).bind(role).bind(clean).bind(error).fetch_one(&app.db).await?)
}

/// How many lookups the chat has had, so the next one gets its own number.
async fn queries_in(app: &App, chat: Uuid) -> Result<usize> {
    let n: i64 = sqlx::query_scalar("select count(*) from messages m, jsonb_array_elements(m.parts) p where m.chat_id = $1 and p->>'type' = 'query'").bind(chat).fetch_one(&app.db).await?;
    Ok(n as usize)
}

/// Earlier messages for the model, newest kept first when there is too much.
async fn history(app: &App, chat: Uuid, sources: &[Source]) -> Result<Vec<Msg>> {
    let rows: Vec<(i64, String, Db<Vec<Part>>, Option<String>)> = sqlx::query_as("select id, role, parts, error from messages where chat_id = $1 order by id desc limit $2").bind(chat).bind(PAST_MESSAGES).fetch_all(&app.db).await?;
    let ids: Vec<Uuid> = rows.iter().flat_map(|(_, _, p, _)| p.0.iter().filter_map(|p| match p { Part::File { id, .. } => Some(*id), _ => None })).collect();
    // The images of the last few messages that had any are sent again, up to a total size that providers take. Only those are read.
    let (mut pictures, mut heavy): (Vec<Uuid>, i64) = (vec![], 0);
    let shared = rows.iter().map(|(_, _, p, _)| p.0.iter().filter_map(|p| match p { Part::File { id, size, kind, .. } if kind == "image" => Some((*id, *size)), _ => None }).collect::<Vec<_>>()).filter(|l| !l.is_empty());
    for l in shared.take(PAST_IMAGES) {
        heavy += l.iter().map(|x| x.1).sum::<i64>();
        if heavy > PAST_IMAGE_BYTES { break; }
        pictures.extend(l.iter().map(|x| x.0));
    }
    let stored: Vec<Stored> = if ids.is_empty() { vec![] } else {
        sqlx::query_as("select id, name, mime, size, kind, case when id = any($3) then data end data, text from uploads where id = any($1) and chat_id = $2").bind(&ids).bind(chat).bind(&pictures).fetch_all(&app.db).await?
    };
    let (mut groups, mut size) = (vec![], 0);
    // Newest first, so an answer is seen before the question it answered.
    let mut unfinished = false;
    for (no, role, parts, error) in rows {
        let g = if role == "user" {
            let files: Vec<Stored> = parts.0.iter().filter_map(|p| match p { Part::File { id, .. } => stored.iter().find(|s| s.id == *id).map(clone_stored), _ => None }).collect();
            let mut text = parts.0.iter().filter_map(|p| match p { Part::Text { text } => Some(text.as_str()), _ => None }).collect::<Vec<_>>().join("\n");
            // A question that was stopped or failed is not picked up again by itself in a later answer.
            if std::mem::take(&mut unfinished) { text.push_str("\n\n(This question was stopped before it was answered. Leave it unless the person asks it again.)"); }
            let with = files.iter().any(|f| f.data.is_some());
            vec![question(&text, &files, with)]
        } else { unfinished = error.is_some(); replay(&parts.0, sources, no) };
        size += g.iter().map(|m| match m {
            Msg::User(t) => t.len(),
            Msg::UserImages { text, images } => text.len() + images.len() * IMAGE_BYTES,
            Msg::Assistant { text, calls, .. } => text.len() + calls.iter().map(|c| c.args.as_ref().map_or(0, |a| a.to_string().len())).sum::<usize>(),
            Msg::Results(r) => r.iter().map(|r| r.content.len()).sum(),
        }).sum::<usize>();
        // The last exchange always goes along, however long it is.
        if size > PAST_BYTES && groups.len() >= 2 { break; }
        groups.push(g);
    }
    let mut msgs: Vec<Msg> = groups.into_iter().rev().flatten().collect();
    // A conversation has to open with the person.
    while msgs.first().is_some_and(|m| !matches!(m, Msg::User(_) | Msg::UserImages { .. })) { msgs.remove(0); }
    Ok(msgs)
}

/// Checks access again for every question, so a removed grant works at once.
pub async fn open_sources(app: &App, u: &User, wanted: &[Uuid]) -> Result<Vec<Source>> {
    type Row = (Uuid, String, String, Db<Target>, Vec<u8>, String, Db<Vec<Rule>>);
    let rows: Vec<Row> = sqlx::query_as("select id, kind, name, config, secret, description, rules from sources s where id = any($1) and s.active
            and ($2 or exists (select 1 from source_grants g where g.source_id = s.id and g.user_id = $3)) order by created_at")
        .bind(wanted).bind(u.role == "admin").bind(u.id).fetch_all(&app.db).await?;
    let mut out: Vec<Source> = vec![];
    for (id, kind, name, target, secret, description, rules) in rows {
        let mut tables: Vec<Table> = super::sources::tables(app, id, false).await?.into_iter().map(|(_, t)| t).collect();
        let (files, documents) = if kind == "files" { crate::docs::counts(app, id).await? } else { (0, 0) };
        // A file source with only documents in it has no tables, and is still worth asking.
        if tables.is_empty() && files == 0 { continue; }
        crate::sources::rules::Applied::new(&rules.0).mask_tables(&mut tables);
        let label = if out.iter().any(|s| s.label == name) { format!("{name} ({})", out.len() + 1) } else { name };
        let password = app.vault.open(&format!("source:{id}"), &secret).map_err(AppError::internal)?;
        out.push(Source { id, label, kind: Kind::parse(&kind)?, target: target.0, password, tables, description, rules: rules.0, files, documents });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn troubles_are_told_apart() {
        assert_eq!(kind_of(STOPPED), "stopped");
        assert_eq!(kind_of("The provider is limiting requests, or the account has no credit left."), "busy");
        assert_eq!(kind_of("The provider refused that key. Check that it is complete and still active."), "setup");
        assert_eq!(kind_of("This took more steps than Elmu allows. Try a narrower question."), "limit");
        assert_eq!(kind_of("The AI declined to answer that. Try asking it another way."), "refused");
        assert_eq!(kind_of("Something else"), "other");
    }

    #[tokio::test]
    async fn a_page_that_joins_late_catches_up() {
        let run = Arc::new(Running { user: Uuid::nil(), log: Mutex::new(vec![]), tx: broadcast::channel(16).0, stop: Notify::new() });
        run.push(json!({ "chat": 1 }));
        run.push(json!({ "i": 0, "text": "Hel" }));
        let late = run.follow();
        run.push(json!({ "i": 0, "text": "lo" }));
        run.push(json!({ "done": true }));
        let got: Vec<Value> = late.collect().await;
        assert_eq!(got.len(), 4);
        assert_eq!(got[3], json!({ "done": true }));
        // One that joins after the end still gets the whole answer, and the stream ends.
        assert_eq!(run.follow().collect::<Vec<_>>().await.len(), 4);
    }

    #[test]
    fn titles_leave_out_markdown() {
        assert_eq!(title("Compare **revenue** by `store`:\n1. last month\n2) this year\n- with refunds\n```\nselect 1\n```"), "Compare revenue by store: last month this year with refunds select 1");
        assert_eq!(title("1.5 million rows"), "1.5 million rows");
    }

    #[test]
    fn moves_a_chat() {
        let [a, b, c, other] = [1, 2, 3, 4].map(Uuid::from_u128);
        let all = vec![a, b, c];
        assert_eq!(moved(all.clone(), c, Some(a)), Some(vec![c, a, b]));
        assert_eq!(moved(all.clone(), a, Some(c)), Some(vec![b, a, c]));
        assert_eq!(moved(all.clone(), a, None), Some(vec![b, c, a]));
        assert_eq!(moved(all.clone(), b, Some(b)), Some(all.clone()));
        // Chats that are not theirs are never found, whichever side they are on.
        assert_eq!(moved(all.clone(), other, Some(a)), None);
        assert_eq!(moved(all.clone(), other, Some(other)), None);
        assert_eq!(moved(all, a, Some(other)), None);
    }
}
