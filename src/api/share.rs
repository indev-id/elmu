//! Sharing a chat, read-only: with anyone who has the link, with anyone who has the link and its password,
//! or only with chosen people in the workspace. A share shows the chat as it was when it was shared;
//! later messages stay private until the owner updates the link.
use crate::{App, api::chats::{Message, shown}, auth::{self, User}, crypto, error::{AppError, Result}};
use axum::{Json, extract::{Path, State}, http::{HeaderMap, HeaderValue, StatusCode, header}, response::IntoResponse};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

const MODES: [&str; 3] = ["public", "password", "members"];
const SHARE_PASSWORD: usize = 8;
const UNLOCK_COOKIE: &str = "elmu_share";
const UNLOCK_DAYS: i32 = 7;

fn gone() -> AppError { AppError::not_found("That chat does not exist.") }
fn dead_link() -> AppError { AppError::not_found("This link does not work. It may have been turned off.") }

#[derive(Serialize, FromRow)]
pub struct Person { id: Uuid, name: String, email: String }

/// How the chat is shared, for its owner.
async fn describe(db: &PgPool, chat: Uuid) -> Result<Value> {
    let row: Option<(String, String, DateTime<Utc>, bool)> = sqlx::query_as(
        "select token, mode, updated_at, coalesce((select max(id) from messages where chat_id = $1) > upto, false) from chat_shares where chat_id = $1")
        .bind(chat).fetch_optional(db).await?;
    let Some((token, mode, updated_at, newer)) = row else { return Ok(json!({ "share": null })) };
    let members: Vec<Person> = sqlx::query_as("select u.id, u.name, u.email from chat_share_members m join users u on u.id = m.user_id where m.chat_id = $1 order by lower(u.name)")
        .bind(chat).fetch_all(db).await?;
    Ok(json!({ "share": { "token": token, "mode": mode, "updated_at": updated_at, "newer": newer, "members": members } }))
}
async fn own(db: &PgPool, u: &User, chat: Uuid) -> Result<()> {
    let mine: bool = sqlx::query_scalar("select exists (select 1 from chats where id = $1 and user_id = $2)").bind(chat).bind(u.id).fetch_one(db).await?;
    if mine { Ok(()) } else { Err(gone()) }
}

pub async fn get(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    own(&app.db, &u, id).await?;
    Ok(Json(describe(&app.db, id).await?))
}

#[derive(Deserialize)]
pub struct ShareChange { mode: String, #[serde(default)] password: Option<String>, #[serde(default)] members: Option<Vec<Uuid>>, #[serde(default)] refresh: bool }

/// Starts sharing or changes how. The link stays the same; `refresh` brings newer messages into it.
pub async fn put(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<ShareChange>) -> Result<Json<Value>> {
    if !MODES.contains(&b.mode.as_str()) { return Err(AppError::bad("Choose how to share the chat.")); }
    if app.busy.0.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&id) { return Err(AppError::bad("Elmu is still answering. Share the chat when the answer is done.")); }
    let mut tx = app.db.begin().await?;
    let found: Option<Uuid> = sqlx::query_scalar("select id from chats where id = $1 and user_id = $2 for update").bind(id).bind(u.id).fetch_optional(&mut *tx).await?;
    found.ok_or_else(gone)?;
    let last: Option<i64> = sqlx::query_scalar("select max(id) from messages where chat_id = $1").bind(id).fetch_one(&mut *tx).await?;
    let last = last.ok_or_else(|| AppError::bad("There is nothing in this chat to share yet."))?;
    let before: Option<(String, Option<String>, i64)> = sqlx::query_as("select token, password_hash, upto from chat_shares where chat_id = $1").bind(id).fetch_optional(&mut *tx).await?;
    let hash = match (b.mode.as_str(), b.password.as_deref().map(str::trim).filter(|p| !p.is_empty()), before.as_ref().and_then(|x| x.1.clone())) {
        ("password", Some(p), _) if p.chars().count() < SHARE_PASSWORD => return Err(AppError::bad(format!("Use a password of at least {SHARE_PASSWORD} characters."))),
        ("password", Some(p), _) => Some(crypto::hash_password(p.into()).await.map_err(AppError::internal)?),
        ("password", None, Some(old)) => Some(old),
        ("password", None, None) => return Err(AppError::bad("Choose a password for the link.")),
        _ => None,
    };
    let token = before.as_ref().map_or_else(crypto::token, |x| x.0.clone());
    let upto = match &before { Some((_, _, upto)) if !b.refresh => *upto, _ => last };
    sqlx::query("insert into chat_shares (chat_id, token, mode, password_hash, upto) values ($1, $2, $3, $4, $5)
                 on conflict (chat_id) do update set mode = $3, password_hash = $4, upto = $5, updated_at = now()")
        .bind(id).bind(&token).bind(&b.mode).bind(&hash).bind(upto).execute(&mut *tx).await?;
    sqlx::query("delete from chat_share_members where chat_id = $1").bind(id).execute(&mut *tx).await?;
    if b.mode == "members" {
        // Only active people in the workspace, never the owner, who can always see their own chat.
        sqlx::query("insert into chat_share_members (chat_id, user_id) select $1, id from users where id = any($2) and id <> $3 and not disabled")
            .bind(id).bind(b.members.unwrap_or_default()).bind(u.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    auth::audit(&app.db, Some(u.id), "chat.share", json!({ "chat": id, "mode": b.mode })).await;
    Ok(Json(describe(&app.db, id).await?))
}

pub async fn delete(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    own(&app.db, &u, id).await?;
    sqlx::query("delete from chat_shares where chat_id = $1").bind(id).execute(&app.db).await?;
    auth::audit(&app.db, Some(u.id), "chat.unshare", json!({ "chat": id })).await;
    Ok(Json(json!({ "share": null })))
}

/// The people a chat can be shared with: everyone active in the workspace but the person asking.
pub async fn people(State(app): State<App>, u: User) -> Result<Json<Vec<Person>>> {
    Ok(Json(sqlx::query_as("select id, name, email from users where not disabled and id <> $1 order by lower(name)").bind(u.id).fetch_all(&app.db).await?))
}

/// Chats others shared with this person by name.
pub async fn with_me(State(app): State<App>, u: User) -> Result<Json<Value>> {
    let rows: Vec<(String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "select s.token, c.title, o.name, s.updated_at from chat_share_members m join chat_shares s on s.chat_id = m.chat_id and s.mode = 'members'
         join chats c on c.id = s.chat_id join users o on o.id = c.user_id where m.user_id = $1 and not o.disabled order by s.updated_at desc limit 200")
        .bind(u.id).fetch_all(&app.db).await?;
    Ok(Json(json!(rows.into_iter().map(|(token, title, owner, at)| json!({ "token": token, "title": title, "owner": owner, "updated_at": at })).collect::<Vec<_>>())))
}

// ---- Opening a shared link

#[derive(FromRow)]
struct Shared { chat_id: Uuid, mode: String, password_hash: Option<String>, upto: i64, title: String, owner_id: Uuid, owner: String, updated_at: DateTime<Utc> }
enum Access { Open(Shared), Locked(&'static str) }

fn unlock_value(token: &str, hash: &str) -> String {
    // Bound to the password: changing it locks out everyone who opened the old one.
    hex(&crypto::digest(&format!("elmu-share-unlock:{token}:{hash}")))
}
fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn unlocked(headers: &HeaderMap, want: &str) -> bool {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().strip_prefix(UNLOCK_COOKIE)?.strip_prefix('='))
        .any(|v| crypto::same(v.as_bytes(), want.as_bytes()))
}

async fn open(app: &App, headers: &HeaderMap, token: &str) -> Result<Access> {
    if token.len() > 64 { return Err(dead_link()); }
    let s: Shared = sqlx::query_as(
        "select s.chat_id, s.mode, s.password_hash, s.upto, c.title, c.user_id owner_id, o.name owner, s.updated_at
         from chat_shares s join chats c on c.id = s.chat_id join users o on o.id = c.user_id where s.token = $1 and not o.disabled")
        .bind(token).fetch_optional(&app.db).await?.ok_or_else(dead_link)?;
    let me = auth::signed_in(app, headers).await?;
    if me.as_ref().is_some_and(|u| u.id == s.owner_id) { return Ok(Access::Open(s)); }
    match s.mode.as_str() {
        "public" => Ok(Access::Open(s)),
        "password" => {
            let ok = s.password_hash.as_deref().is_some_and(|h| unlocked(headers, &unlock_value(token, h)));
            Ok(if ok { Access::Open(s) } else { Access::Locked("password") })
        }
        _ => {
            let Some(me) = me else { return Ok(Access::Locked("signin")) };
            let member: bool = sqlx::query_scalar("select exists (select 1 from chat_share_members where chat_id = $1 and user_id = $2)").bind(s.chat_id).bind(me.id).fetch_one(&app.db).await?;
            Ok(if member { Access::Open(s) } else { Access::Locked("not_member") })
        }
    }
}

pub async fn view(State(app): State<App>, headers: HeaderMap, Path(token): Path<String>) -> Result<Json<Value>> {
    let s = match open(&app, &headers, &token).await? { Access::Open(s) => s, Access::Locked(why) => return Ok(Json(json!({ "locked": why }))) };
    let messages: Vec<Message> = sqlx::query_as("select role, parts, error from messages where chat_id = $1 and id <= $2 order by id").bind(s.chat_id).bind(s.upto).fetch_all(&app.db).await?;
    let mine = auth::signed_in(&app, &headers).await?.is_some_and(|u| u.id == s.owner_id);
    Ok(Json(json!({ "title": s.title, "owner": s.owner, "shared_at": s.updated_at, "mine": mine, "chat": if mine { Some(s.chat_id) } else { None }, "messages": shown(&messages) })))
}

#[derive(Deserialize)]
pub struct Unlock { password: String }
pub async fn unlock(State(app): State<App>, Path(token): Path<String>, Json(b): Json<Unlock>) -> Result<impl IntoResponse> {
    if token.len() > 64 { return Err(dead_link()); }
    let key = format!("share:{token}");
    app.throttle.attempt(&key)?;
    let hash: Option<Option<String>> = sqlx::query_scalar("select s.password_hash from chat_shares s join chats c on c.id = s.chat_id join users o on o.id = c.user_id
        where s.token = $1 and s.mode = 'password' and not o.disabled").bind(&token).fetch_optional(&app.db).await?;
    let hash = hash.flatten();
    if !crypto::verify_password(b.password, hash.clone()).await { return Err(AppError(StatusCode::UNAUTHORIZED, "That password is not right.".into())); }
    let hash = hash.ok_or_else(dead_link)?;
    app.throttle.clear(&key);
    let secure = if app.public_url.starts_with("https://") { "; Secure" } else { "" };
    // Scoped to this link, so it is sent nowhere else.
    let cookie = format!("{UNLOCK_COOKIE}={}; Path=/api/share/{token}; HttpOnly; SameSite=Strict; Max-Age={}{secure}", unlock_value(&token, &hash), UNLOCK_DAYS * 86400);
    Ok(([(header::SET_COOKIE, HeaderValue::from_str(&cookie).map_err(AppError::internal)?)], Json(json!({}))))
}

/// Every row of a lookup in the shared part of the chat.
pub async fn results(State(app): State<App>, headers: HeaderMap, Path((token, query)): Path<(String, String)>) -> Result<Json<Value>> {
    let Access::Open(s) = open(&app, &headers, &token).await? else { return Err(AppError::not_found("That result is gone.")) };
    crate::api::chats::rows_of(&app, s.chat_id, &query, Some(s.upto)).await
}

/// A picture the owner attached to a shared question. Only pictures in the shared part of the chat are served.
pub async fn file(State(app): State<App>, headers: HeaderMap, Path((token, fid)): Path<(String, Uuid)>) -> Result<impl IntoResponse> {
    let Access::Open(s) = open(&app, &headers, &token).await? else { return Err(AppError::not_found("That file is gone.")) };
    let (mime, data): (String, Vec<u8>) = sqlx::query_as(
        "select u.mime, u.data from uploads u where u.id = $1 and u.user_id = $2 and u.kind = 'image' and u.data is not null
         and exists (select 1 from messages m where m.chat_id = $3 and m.id <= $4 and m.parts @> jsonb_build_array(jsonb_build_object('type', 'file', 'id', $1::text)))")
        .bind(fid).bind(s.owner_id).bind(s.chat_id).bind(s.upto).fetch_optional(&app.db).await?.ok_or_else(|| AppError::not_found("That file is gone."))?;
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).map_err(AppError::internal)?);
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("inline"));
    Ok((h, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unlocking_is_tied_to_the_link_and_its_password() {
        let a = unlock_value("tok", "$argon2id$one");
        assert_ne!(a, unlock_value("tok", "$argon2id$two"));
        assert_ne!(a, unlock_value("other", "$argon2id$one"));
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_str(&format!("x=1; {UNLOCK_COOKIE}={a}")).unwrap());
        assert!(unlocked(&h, &a));
        assert!(!unlocked(&h, &unlock_value("tok", "$argon2id$two")));
    }
}
