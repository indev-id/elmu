//! Setting up chat widgets: how they look, what they know, where they may appear and who may use them.
use crate::{App, auth::Admin, embed::{self, Limits, Look, Tone, clean_origins, plain}, error::{AppError, Result}, files::{self, Upload}};
use axum::{Json, body::Bytes, extract::{Path, Query, State}, http::HeaderMap};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::types::Json as Db;
use uuid::Uuid;

/// Documents a widget may hold: up to 50, of 100,000 characters each and 400,000 in all.
const MAX_DOCS: i64 = 50;
const DOC_CHARS: usize = 100_000;
const ALL_DOCS: i64 = 400_000;

pub async fn list(State(app): State<App>, Admin(_): Admin) -> Result<Json<Value>> {
    type Row = (Uuid, String, String, bool, Db<Look>, Vec<String>, String, i32, i64, i64, i64);
    let rows: Vec<Row> = sqlx::query_as("select e.id, e.key, e.name, e.active, e.look, e.origins, e.access, coalesce(array_length(e.source_ids, 1), 0),
            (select count(*) from embed_docs d where d.embed_id = e.id and d.active),
            (select count(*) from embed_chats c where c.embed_id = e.id and c.updated_at > now() - interval '30 days'),
            (select count(*) from embed_messages m join embed_chats c on c.id = m.chat_id where c.embed_id = e.id and c.updated_at > now() - interval '1 day' and m.role = 'user' and m.created_at > now() - interval '1 day')
            from embeds e order by e.created_at").fetch_all(&app.db).await?;
    Ok(Json(json!(rows.into_iter().map(|(id, key, name, active, look, origins, access, sources, docs, chats, today)| json!({
        "id": id, "key": key, "name": name, "active": active, "origins": origins, "access": access, "sources": sources, "docs": docs, "chats": chats, "today": today,
        "look": { "color": look.0.color, "title": look.0.title, "logo": look.0.logo, "shape": look.0.shape },
    })).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct New { name: String }

pub async fn create(State(app): State<App>, Admin(u): Admin, Json(b): Json<New>) -> Result<Json<Value>> {
    let name = plain(&b.name, 60, false);
    if name.is_empty() { return Err(AppError::bad("Give the widget a name, such as Help centre.")); }
    let n: i64 = sqlx::query_scalar("select count(*) from embeds").fetch_one(&app.db).await?;
    if n >= 50 { return Err(AppError::bad("A workspace can have up to 50 chat widgets.")); }
    let id = Uuid::new_v4();
    let look = Look::default();
    sqlx::query("insert into embeds (id, key, name, look, tone, limits, created_by) values ($1, $2, $3, $4, $5, $6, $7)")
        .bind(id).bind(embed::new_key()).bind(&name).bind(Db(&look)).bind(Db(Tone::default())).bind(Db(Limits::default())).bind(u.id).execute(&app.db).await?;
    embed::audit(&app, Some(u.id), "embed.created", json!({ "embed": id, "name": name })).await;
    one_json(&app, id).await.map(Json)
}

async fn one_json(app: &App, id: Uuid) -> Result<Value> {
    type Row = (String, String, bool, Db<Look>, String, Db<Tone>, Vec<Uuid>, bool, bool, bool, String, bool, Vec<String>, Db<Limits>);
    let row: Option<Row> = sqlx::query_as("select key, name, active, look, purpose, tone, source_ids, web, uploads, records, access, secret is not null, origins, limits from embeds where id = $1")
        .bind(id).fetch_optional(&app.db).await?;
    let (key, name, active, look, purpose, tone, source_ids, web, uploads, records, access, has_secret, origins, limits) = row.ok_or_else(|| AppError::not_found("That chat widget is gone."))?;
    type Doc = (Uuid, String, String, Option<String>, bool, i32, chrono::DateTime<chrono::Utc>);
    let docs: Vec<Doc> = sqlx::query_as("select id, title, kind, file_name, active, length(body), updated_at from embed_docs where embed_id = $1 order by created_at").bind(id).fetch_all(&app.db).await?;
    let search = crate::search::shown(app).await?;
    Ok(json!({
        "id": id, "key": key, "name": name, "active": active, "look": look.0, "purpose": purpose, "tone": tone.0, "source_ids": source_ids,
        "web": web, "uploads": uploads, "records": records, "access": access, "has_secret": has_secret, "origins": origins, "limits": limits.0,
        "web_ready": search["on"], "url": app.public_url,
        "docs": docs.into_iter().map(|(id, title, kind, file_name, active, size, updated)| json!({ "id": id, "title": title, "kind": kind, "file_name": file_name, "active": active, "size": size, "updated_at": updated })).collect::<Vec<_>>(),
    }))
}

pub async fn one(State(app): State<App>, Admin(_): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> { one_json(&app, id).await.map(Json) }

#[derive(Deserialize)]
pub struct Change {
    name: String, active: bool, look: Look, #[serde(default)] purpose: String, #[serde(default)] tone: Tone, #[serde(default)] source_ids: Vec<Uuid>,
    #[serde(default)] web: bool, #[serde(default)] uploads: bool, #[serde(default)] records: bool, access: String, #[serde(default)] origins: Vec<String>, #[serde(default)] limits: Limits,
}

pub async fn update(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>, Json(b): Json<Change>) -> Result<Json<Value>> {
    let name = plain(&b.name, 60, false);
    if name.is_empty() { return Err(AppError::bad("Give the widget a name.")); }
    let look = b.look.clean()?;
    let tone = b.tone.clean()?;
    let origins = clean_origins(&b.origins)?;
    if !matches!(b.access.as_str(), "public" | "verified") { return Err(AppError::bad("Choose who can use the chat.")); }
    if b.active && origins.is_empty() { return Err(AppError::bad("Add at least one website the chat may appear on before turning it on.")); }
    let mut ids = b.source_ids.clone();
    ids.sort();
    ids.dedup();
    let known: i64 = sqlx::query_scalar("select count(*) from sources where id = any($1)").bind(&ids).fetch_one(&app.db).await?;
    if known != ids.len() as i64 { return Err(AppError::bad("One of those sources is gone. Reload the page.")); }
    let was: Option<(bool, Option<Vec<u8>>, String, Vec<String>)> = sqlx::query_as("select active, secret, access, origins from embeds where id = $1").bind(id).fetch_optional(&app.db).await?;
    let (was_on, secret, was_access, was_origins) = was.ok_or_else(|| AppError::not_found("That chat widget is gone."))?;
    // Checking visitors needs a secret; one is made the first time it is needed.
    let secret = match (b.access.as_str(), secret) { ("verified", None) => Some(embed::seal_secret(&app, id, &crate::crypto::token())), (_, s) => s };
    sqlx::query("update embeds set name = $2, active = $3, look = $4, purpose = $5, tone = $6, source_ids = $7, web = $8, uploads = $9, records = $10, access = $11, origins = $12, limits = $13, secret = $14, updated_at = now() where id = $1")
        .bind(id).bind(&name).bind(b.active).bind(Db(&look)).bind(plain(&b.purpose, 2000, true)).bind(Db(&tone)).bind(&ids).bind(b.web).bind(b.uploads).bind(b.records)
        .bind(&b.access).bind(&origins).bind(Db(b.limits.clean())).bind(secret).execute(&app.db).await?;
    // Chats already open end when the widget is turned off, or when who or where may use it narrows.
    if (was_on && !b.active) || was_access != b.access || was_origins.iter().any(|o| !origins.contains(o)) { app.visitors.end(id); }
    embed::audit(&app, Some(u.id), "embed.changed", json!({ "embed": id, "active": b.active, "access": b.access, "origins": origins, "sources": ids })).await;
    one_json(&app, id).await.map(Json)
}

#[derive(Deserialize)]
pub struct Remove { name: String }

pub async fn remove(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>, Json(b): Json<Remove>) -> Result<Json<Value>> {
    let name: Option<String> = sqlx::query_scalar("select name from embeds where id = $1").bind(id).fetch_optional(&app.db).await?;
    let name = name.ok_or_else(|| AppError::not_found("That chat widget is gone."))?;
    if b.name.trim() != name { return Err(AppError::bad("Type the widget's name exactly to remove it.")); }
    sqlx::query("delete from embeds where id = $1").bind(id).execute(&app.db).await?;
    app.visitors.end(id);
    embed::audit(&app, Some(u.id), "embed.removed", json!({ "embed": id, "name": name })).await;
    Ok(Json(json!({ "ok": true })))
}

/// Shows the secret that signs visitor tokens. Only admins see it, and each look is recorded.
pub async fn secret(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let sealed: Option<Option<Vec<u8>>> = sqlx::query_scalar("select secret from embeds where id = $1").bind(id).fetch_optional(&app.db).await?;
    let sealed = sealed.ok_or_else(|| AppError::not_found("That chat widget is gone."))?.ok_or_else(|| AppError::bad("This widget has no secret yet. Choose signed-in visitors first."))?;
    embed::audit(&app, Some(u.id), "embed.secret_shown", json!({ "embed": id })).await;
    Ok(Json(json!({ "secret": embed::open_secret(&app, id, &sealed)? })))
}

/// Makes a new secret. Tokens signed with the old one stop working at once.
pub async fn new_secret(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let secret = crate::crypto::token();
    let n = sqlx::query("update embeds set secret = $2, updated_at = now() where id = $1").bind(id).bind(embed::seal_secret(&app, id, &secret)).execute(&app.db).await?.rows_affected();
    if n == 0 { return Err(AppError::not_found("That chat widget is gone.")); }
    app.visitors.end(id);
    embed::audit(&app, Some(u.id), "embed.secret_changed", json!({ "embed": id })).await;
    Ok(Json(json!({ "secret": secret })))
}

#[derive(Deserialize)]
pub struct DocIn { #[serde(default)] title: Option<String>, #[serde(default)] body: Option<String>, #[serde(default)] active: Option<bool> }

/// Room for one more document of `size` characters.
async fn room(app: &App, embed: Uuid, size: usize, replacing: Option<Uuid>) -> Result<()> {
    let there: bool = sqlx::query_scalar("select exists (select 1 from embeds where id = $1)").bind(embed).fetch_one(&app.db).await?;
    if !there { return Err(AppError::not_found("That chat widget is gone.")); }
    let (n, total): (i64, i64) = sqlx::query_as("select count(*), coalesce(sum(length(body)), 0) from embed_docs where embed_id = $1 and id is distinct from $2").bind(embed).bind(replacing).fetch_one(&app.db).await?;
    if replacing.is_none() && n >= MAX_DOCS { return Err(AppError::bad("A widget can hold up to 50 documents.")); }
    if size > DOC_CHARS { return Err(AppError::bad("A document can be up to 100,000 characters. Split it into parts.")); }
    if total + size as i64 > ALL_DOCS { return Err(AppError::bad("That is more than the 400,000 characters a widget can hold. Remove or shorten a document.")); }
    Ok(())
}
fn body_text(s: &str) -> String { s.replace('\0', "").replace("\r\n", "\n").chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect::<String>().trim().to_string() }

pub async fn add_doc(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>, Json(b): Json<DocIn>) -> Result<Json<Value>> {
    let title = plain(b.title.as_deref().unwrap_or(""), 120, false);
    let body = body_text(b.body.as_deref().unwrap_or(""));
    if title.is_empty() { return Err(AppError::bad("Give the document a title.")); }
    if body.is_empty() { return Err(AppError::bad("Write something in the document first.")); }
    room(&app, id, body.chars().count(), None).await?;
    let doc: Uuid = sqlx::query_scalar("insert into embed_docs (embed_id, title, kind, body) values ($1, $2, 'written', $3) returning id").bind(id).bind(&title).bind(&body).fetch_one(&app.db).await?;
    embed::audit(&app, Some(u.id), "embed.doc_added", json!({ "embed": id, "doc": doc, "title": title })).await;
    one_json(&app, id).await.map(Json)
}

/// Reads a PDF, Word, PowerPoint, Excel or text file into a document.
pub async fn add_file(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>, headers: HeaderMap, body: Bytes) -> Result<Json<Value>> {
    let exists: Option<Uuid> = sqlx::query_scalar("select id from embeds where id = $1").bind(id).fetch_optional(&app.db).await?;
    exists.ok_or_else(|| AppError::not_found("That chat widget is gone."))?;
    let raw = headers.get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or("document");
    let name = plain(&urldecode(raw), 160, false);
    let read = { let (n, b) = (name.clone(), body.clone()); tokio::task::spawn_blocking(move || files::read(&n, &b)).await.map_err(AppError::internal)? };
    let text = match read.map_err(AppError::bad)? {
        Upload::Document { text, .. } => body_text(&text),
        Upload::Image { .. } => return Err(AppError::bad("Add documents, such as PDF, Word or text files. Images cannot be read into knowledge.")),
    };
    let text: String = text.chars().take(DOC_CHARS).collect();
    room(&app, id, text.chars().count(), None).await?;
    let title = name.rsplit_once('.').map(|(t, _)| t.to_string()).unwrap_or_else(|| name.clone());
    let doc: Uuid = sqlx::query_scalar("insert into embed_docs (embed_id, title, kind, file_name, body) values ($1, $2, 'file', $3, $4) returning id")
        .bind(id).bind(plain(&title, 120, false)).bind(&name).bind(&text).fetch_one(&app.db).await?;
    embed::audit(&app, Some(u.id), "embed.doc_added", json!({ "embed": id, "doc": doc, "file": name })).await;
    one_json(&app, id).await.map(Json)
}

pub async fn doc(State(app): State<App>, Admin(_): Admin, Path((id, doc)): Path<(Uuid, Uuid)>) -> Result<Json<Value>> {
    let row: Option<(String, String, Option<String>, String, bool)> = sqlx::query_as("select title, kind, file_name, body, active from embed_docs where id = $1 and embed_id = $2").bind(doc).bind(id).fetch_optional(&app.db).await?;
    let (title, kind, file_name, body, active) = row.ok_or_else(|| AppError::not_found("That document is gone."))?;
    Ok(Json(json!({ "id": doc, "title": title, "kind": kind, "file_name": file_name, "body": body, "active": active })))
}

pub async fn change_doc(State(app): State<App>, Admin(u): Admin, Path((id, doc)): Path<(Uuid, Uuid)>, Json(b): Json<DocIn>) -> Result<Json<Value>> {
    let title = b.title.as_deref().map(|t| plain(t, 120, false));
    if title.as_deref() == Some("") { return Err(AppError::bad("Give the document a title.")); }
    let body = b.body.as_deref().map(body_text);
    if body.as_deref() == Some("") { return Err(AppError::bad("A document cannot be empty. Remove it instead.")); }
    if let Some(t) = &body { room(&app, id, t.chars().count(), Some(doc)).await?; }
    let n = sqlx::query("update embed_docs set title = coalesce($3, title), body = coalesce($4, body), active = coalesce($5, active), updated_at = now() where id = $1 and embed_id = $2")
        .bind(doc).bind(id).bind(title).bind(body).bind(b.active).execute(&app.db).await?.rows_affected();
    if n == 0 { return Err(AppError::not_found("That document is gone.")); }
    embed::audit(&app, Some(u.id), "embed.doc_changed", json!({ "embed": id, "doc": doc })).await;
    one_json(&app, id).await.map(Json)
}

pub async fn remove_doc(State(app): State<App>, Admin(u): Admin, Path((id, doc)): Path<(Uuid, Uuid)>) -> Result<Json<Value>> {
    sqlx::query("delete from embed_docs where id = $1 and embed_id = $2").bind(doc).bind(id).execute(&app.db).await?;
    embed::audit(&app, Some(u.id), "embed.doc_removed", json!({ "embed": id, "doc": doc })).await;
    one_json(&app, id).await.map(Json)
}

#[derive(Deserialize)]
pub struct Page { #[serde(default)] before: Option<chrono::DateTime<chrono::Utc>> }

/// Recent conversations, newest first, so admins can see what visitors ask.
pub async fn chats(State(app): State<App>, Admin(_): Admin, Path(id): Path<Uuid>, Query(p): Query<Page>) -> Result<Json<Value>> {
    type Row = (Uuid, String, Option<String>, Option<String>, chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>, i64, bool);
    let rows: Vec<Row> = sqlx::query_as("select c.id, c.title, c.person, c.person_name, c.created_at, c.updated_at,
            (select count(*) from embed_messages m where m.chat_id = c.id and m.role = 'user'),
            exists (select 1 from embed_messages m where m.chat_id = c.id and m.error is not null and m.error <> 'You stopped this answer.')
            from embed_chats c where c.embed_id = $1 and ($2::timestamptz is null or c.updated_at < $2) order by c.updated_at desc limit 50").bind(id).bind(p.before).fetch_all(&app.db).await?;
    Ok(Json(json!(rows.into_iter().map(|(id, title, person, name, created, updated, questions, trouble)| json!({
        "id": id, "title": title, "verified": person.as_deref().is_some_and(|p| !p.starts_with("preview:")), "preview": person.as_deref().is_some_and(|p| p.starts_with("preview:")),
        "name": name, "created_at": created, "updated_at": updated, "questions": questions, "trouble": trouble,
    })).collect::<Vec<_>>())))
}

pub async fn chat(State(app): State<App>, Admin(_): Admin, Path((id, chat)): Path<(Uuid, Uuid)>) -> Result<Json<Value>> {
    let ok: Option<Uuid> = sqlx::query_scalar("select id from embed_chats where id = $1 and embed_id = $2").bind(chat).bind(id).fetch_optional(&app.db).await?;
    ok.ok_or_else(|| AppError::not_found("That conversation is gone."))?;
    Ok(Json(json!({ "messages": embed::public::messages(&app, chat).await? })))
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) { out.push(v); i += 3; }
        else { out.push(b[i]); i += 1; }
    }
    String::from_utf8_lossy(&out).into_owned()
}
