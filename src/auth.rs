//! Sessions, the signed-in user and sign-in throttling.
use crate::{App, crypto, error::{AppError, Result}};
use axum::{extract::FromRequestParts, http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts}};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use std::{collections::HashMap, sync::Mutex, time::{Duration, Instant}};
use uuid::Uuid;

const COOKIE: &str = "elmu_session";
const SESSION_DAYS: i32 = 14;

#[derive(Clone, Serialize, FromRow)]
pub struct User { pub id: Uuid, pub email: String, pub name: String, pub role: String, pub choose_password: bool,
    /// False for someone who only signs in through the company's identity provider.
    pub password: bool }
/// Extractor that refuses anyone who is not an admin.
pub struct Admin(pub User);

pub fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers.get_all(header::COOKIE).iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

impl FromRequestParts<App> for User {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        signed_in(app, &parts.headers).await?.ok_or_else(|| AppError(StatusCode::UNAUTHORIZED, "Please sign in.".into()))
    }
}

/// The person signed in, if anyone is, for pages that also open without signing in.
pub async fn signed_in(app: &App, headers: &HeaderMap) -> Result<Option<User>> {
    let Some(token) = session_token(headers) else { return Ok(None) };
    Ok(sqlx::query_as("select u.id, u.email, u.name, u.role, u.choose_password, u.password_hash is not null as password from sessions s join users u on u.id = s.user_id
                       where s.token_hash = $1 and s.expires_at > now() and not u.disabled")
        .bind(crypto::digest(token)).fetch_optional(&app.db).await?)
}

impl FromRequestParts<App> for Admin {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let u = User::from_request_parts(parts, app).await?;
        if u.role == "admin" { Ok(Self(u)) } else { Err(AppError::forbidden("Only an admin can do that.")) }
    }
}

/// The raw session cookie, for signing out.
pub struct SessionToken(pub Option<String>);
impl FromRequestParts<App> for SessionToken {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &App) -> Result<Self> { Ok(Self(session_token(&parts.headers).map(Into::into))) }
}

fn cookie(app: &App, value: &str, age: i32) -> HeaderValue {
    let secure = if app.public_url.starts_with("https://") { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{secure}"))
        .expect("the cookie only has safe characters")
}

pub type SetCookie = [(header::HeaderName, HeaderValue); 1];

pub async fn start_session(app: &App, user: Uuid) -> Result<SetCookie> {
    let token = crypto::token();
    sqlx::query("delete from sessions where expires_at < now()").execute(&app.db).await?;
    sqlx::query("insert into sessions (token_hash, user_id, expires_at) values ($1, $2, now() + make_interval(days => $3))")
        .bind(crypto::digest(&token)).bind(user).bind(SESSION_DAYS).execute(&app.db).await?;
    sqlx::query("update users set last_login_at = now() where id = $1").bind(user).execute(&app.db).await?;
    Ok([(header::SET_COOKIE, cookie(app, &token, SESSION_DAYS * 86400))])
}

pub async fn end_session(app: &App, token: Option<String>) -> Result<SetCookie> {
    if let Some(t) = token {
        sqlx::query("delete from sessions where token_hash = $1").bind(crypto::digest(&t)).execute(&app.db).await?;
    }
    Ok([(header::SET_COOKIE, cookie(app, "", 0))])
}

pub async fn audit(db: &PgPool, user: Option<Uuid>, action: &str, detail: serde_json::Value) {
    let done = sqlx::query("insert into audit_log (user_id, action, detail) values ($1, $2, $3)")
        .bind(user).bind(action).bind(detail).execute(db).await;
    if let Err(e) = done { tracing::error!("audit log: {e}"); }
}

pub fn clean_email(s: &str) -> Result<String> {
    let e = s.trim().to_lowercase();
    let ok = e.len() <= 254 && !e.contains(|c: char| c.is_whitespace() || c.is_control())
        && e.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.contains('@') && b.len() > 2 && b.contains('.'));
    if ok { Ok(e) } else { Err(AppError::bad(format!("“{}” is not an email address.", s.trim()))) }
}
pub fn clean_name(s: &str) -> Result<String> {
    let n = s.trim();
    if n.is_empty() || n.chars().count() > 80 { return Err(AppError::bad("Enter a name of up to 80 characters.")); }
    Ok(n.into())
}
pub fn check_password(p: &str) -> Result<()> {
    if p.chars().count() < 12 { return Err(AppError::bad("Use at least 12 characters for the password.")); }
    if p.len() > 512 { return Err(AppError::bad("That password is too long.")); }
    Ok(())
}

/// After a run of failures, a key accepts one try every ten seconds. It is never locked outright. Signing in
/// counts tries by account and address together, so a stranger elsewhere cannot use up the owner's.
#[derive(Default)]
pub struct Throttle(Mutex<Tries>);
#[derive(Default)]
struct Tries { by_key: HashMap<String, (u32, Instant)>, tidy_at: usize }
impl Tries {
    /// Forgets old keys, but only once there are twice as many as last time, so a flood of new keys stays cheap.
    fn tidy(&mut self, now: Instant) {
        if self.by_key.len() < self.tidy_at.max(1024) { return; }
        self.by_key.retain(|_, (_, at)| now - *at < Throttle::FORGET);
        self.tidy_at = self.by_key.len() * 2;
    }
}
impl Throttle {
    const FREE: u32 = 8;
    const WAIT: Duration = Duration::from_secs(10);
    const FORGET: Duration = Duration::from_secs(900);
    const SPELL: Duration = Duration::from_secs(600);
    /// Counts the try up front, so parallel guesses cannot slip through together.
    pub fn attempt(&self, key: &str) -> Result<()> {
        let now = Instant::now();
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.tidy(now);
        let (n, at) = m.by_key.entry(key.into()).or_insert((0, now));
        if now - *at >= Self::FORGET { *n = 0; }
        if *n >= Self::FREE && now - *at < Self::WAIT {
            return Err(AppError(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Wait ten seconds and try again.".into()));
        }
        (*n, *at) = (*n + 1, now);
        Ok(())
    }
    /// At most `most` tries in ten minutes, however many addresses they come from.
    pub fn within(&self, key: &str, most: u32) -> Result<()> {
        let now = Instant::now();
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        m.tidy(now);
        let (n, since) = m.by_key.entry(key.into()).or_insert((0, now));
        if now - *since >= Self::SPELL { (*n, *since) = (0, now); }
        if *n >= most { return Err(AppError(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Wait ten minutes and try again.".into())); }
        *n += 1;
        Ok(())
    }
    /// Forgets the tries of a key, and of every `key|…` under it.
    pub fn clear(&self, key: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).by_key.retain(|k, _| k.strip_prefix(key).is_none_or(|rest| !rest.is_empty() && !rest.starts_with('|')));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn throttle_slows_then_clears() {
        let t = Throttle::default();
        for _ in 0..8 { t.attempt("a").unwrap(); }
        assert!(t.attempt("a").is_err());
        assert!(t.attempt("b").is_ok());
        t.clear("a");
        assert!(t.attempt("a").is_ok());
    }
    #[test]
    fn a_stranger_does_not_use_up_the_owners_tries() {
        let t = Throttle::default();
        for _ in 0..20 { let _ = t.attempt("boss@a.co|1.1.1.1"); }
        assert!(t.attempt("boss@a.co|1.1.1.1").is_err() && t.attempt("boss@a.co|2.2.2.2").is_ok());
        for _ in 0..5 { t.within("boss@a.co|*", 5).unwrap(); }
        assert!(t.within("boss@a.co|*", 5).is_err());
        t.attempt("boss@a.com|1.1.1.1").unwrap();
        t.clear("boss@a.co");
        assert!(t.within("boss@a.co|*", 5).is_ok() && t.attempt("boss@a.co|1.1.1.1").is_ok());
        assert!(t.0.lock().unwrap().by_key.contains_key("boss@a.com|1.1.1.1"), "another person's stay");
    }
    #[test]
    fn emails() {
        assert_eq!(clean_email(" Dewi@Lumen.Example ").unwrap(), "dewi@lumen.example");
        for bad in ["", "a", "a@", "@b.co", "a b@c.co", "a@b@c.co", "a@bco"] { assert!(clean_email(bad).is_err(), "{bad}"); }
    }
}
