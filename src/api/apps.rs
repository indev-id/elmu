//! AI apps, such as Claude, that people connect to Elmu over MCP. An app registers itself (RFC 7591),
//! the person approves it with the sources it may read (OAuth 2.1 with PKCE), and every call it makes
//! checks that person's access again, so a removed grant or a paused source applies at once.
use crate::{App, auth::{Admin, User, audit}, crypto, error::{AppError, Result}};
use axum::{Form, Json, extract::{Path, State}, http::{HeaderMap, HeaderValue, StatusCode, header}, response::{IntoResponse, Response}};
use base64::{Engine as _, engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use uuid::Uuid;

const CODE_MINUTES: i32 = 5;
const ACCESS_SECONDS: i32 = 3600;
const REFRESH_DAYS: i32 = 60;
const SCOPE: &str = "elmu";
/// Apps that registered but nobody approved; past this many in a day, new ones wait.
const FRESH_CLIENTS: i64 = 500;
/// Apps one address may add in an hour.
const REGISTRATIONS: u32 = 30;

pub fn resource(app: &App) -> String { format!("{}/mcp", app.public_url) }

// ---- Discovery -------------------------------------------------------------------------------

pub async fn protected_resource(State(app): State<App>) -> Json<Value> {
    Json(json!({ "resource": resource(&app), "authorization_servers": [app.public_url], "scopes_supported": [SCOPE],
        "bearer_methods_supported": ["header"], "resource_name": crate::brand::name() }))
}

pub async fn auth_server(State(app): State<App>) -> Json<Value> {
    let b = &app.public_url;
    let auth = ["none", "client_secret_post", "client_secret_basic"];
    Json(json!({
        "issuer": b,
        "authorization_endpoint": format!("{b}/oauth/authorize"),
        "token_endpoint": format!("{b}/oauth/token"),
        "registration_endpoint": format!("{b}/oauth/register"),
        "revocation_endpoint": format!("{b}/oauth/revoke"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": auth,
        "revocation_endpoint_auth_methods_supported": auth,
        "scopes_supported": [SCOPE],
        "authorization_response_iss_parameter_supported": true,
    }))
}

/// An OAuth error, in the shape apps expect.
pub struct OAuthError(StatusCode, &'static str, String);
impl OAuthError {
    fn bad(code: &'static str, m: impl Into<String>) -> Self { Self(StatusCode::BAD_REQUEST, code, m.into()) }
}
impl From<AppError> for OAuthError {
    fn from(e: AppError) -> Self { Self(e.0, if e.0.is_server_error() { "server_error" } else { "invalid_request" }, e.1) }
}
impl From<sqlx::Error> for OAuthError { fn from(e: sqlx::Error) -> Self { AppError::from(e).into() } }
impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        let mut r = (self.0, Json(json!({ "error": self.1, "error_description": self.2 }))).into_response();
        r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        r
    }
}
type OResult<T> = std::result::Result<T, OAuthError>;

// ---- Registration ----------------------------------------------------------------------------

/// Where an app may be sent back to: any https address, http on this computer only, or an app's own
/// scheme such as cursor://. Never a scheme that runs code in the browser.
fn redirect_ok(u: &str) -> bool {
    if u.len() > 2000 || u.chars().any(|c| c.is_whitespace() || c.is_control()) { return false; }
    let Ok(url) = Url::parse(u) else { return false };
    if url.fragment().is_some() { return false; }
    match url.scheme() {
        "https" => url.host_str().is_some_and(|h| !h.is_empty()),
        "http" => loopback(&url),
        "javascript" | "data" | "file" | "vbscript" | "blob" | "about" | "ftp" | "ws" | "wss" | "chrome" | "view-source" => false,
        s => s.contains('.') || url.host_str().is_some() || s.len() >= 3,
    }
}
fn loopback(u: &Url) -> bool { matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) }

/// The address an app sent must be one it registered. Apps on this computer may use any port (RFC 8252).
fn same_redirect(registered: &str, sent: &str) -> bool {
    if registered == sent { return true; }
    let (Ok(a), Ok(b)) = (Url::parse(registered), Url::parse(sent)) else { return false };
    a.scheme() == "http" && b.scheme() == "http" && loopback(&a) && a.host_str() == b.host_str() && a.path() == b.path() && a.query() == b.query()
}

#[derive(Deserialize)]
pub struct Registration {
    #[serde(default)] client_name: String,
    #[serde(default)] redirect_uris: Vec<String>,
    #[serde(default)] token_endpoint_auth_method: Option<String>,
    #[serde(default)] client_uri: String,
}

pub async fn register(State(app): State<App>, crate::embed::ClientIp(ip): crate::embed::ClientIp, Json(b): Json<Registration>) -> OResult<(StatusCode, Json<Value>)> {
    // Anyone may register an app, so one address cannot use up the places for everyone.
    if !app.visitors.allow(&format!("register:{ip}"), REGISTRATIONS, std::time::Duration::from_secs(3600)) { return Err(OAuthError(StatusCode::TOO_MANY_REQUESTS, "temporarily_unavailable", "Too many apps were added from here. Try again in an hour.".into())); }
    if b.redirect_uris.is_empty() || b.redirect_uris.len() > 10 { return Err(OAuthError::bad("invalid_redirect_uri", "Send one to ten redirect_uris.")); }
    if let Some(bad) = b.redirect_uris.iter().find(|u| !redirect_ok(u)) {
        return Err(OAuthError::bad("invalid_redirect_uri", format!("{bad} cannot be used: use https, http on localhost, or the app's own scheme.")));
    }
    sqlx::query("delete from oauth_clients c where created_at < now() - interval '1 day'
                 and not exists (select 1 from app_connections a where a.client_id = c.id) and not exists (select 1 from oauth_codes o where o.client_id = c.id)")
        .execute(&app.db).await?;
    let fresh: i64 = sqlx::query_scalar("select count(*) from oauth_clients c where not exists (select 1 from app_connections a where a.client_id = c.id)").fetch_one(&app.db).await?;
    if fresh >= FRESH_CLIENTS { return Err(OAuthError(StatusCode::TOO_MANY_REQUESTS, "temporarily_unavailable", "Too many apps are waiting to be approved. Try again tomorrow.".into())); }
    let name: String = b.client_name.chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().to_string();
    let name = if name.is_empty() { "An AI app".to_string() } else { name };
    let uri = if b.client_uri.len() <= 200 && Url::parse(&b.client_uri).is_ok_and(|u| u.scheme() == "https") { b.client_uri } else { String::new() };
    let method = match b.token_endpoint_auth_method.as_deref() {
        None | Some("none") => "none",
        Some("client_secret_post") => "client_secret_post",
        Some("client_secret_basic") => "client_secret_basic",
        Some(other) => return Err(OAuthError::bad("invalid_client_metadata", format!("Elmu does not support {other}."))),
    };
    let id = format!("app_{}", &crypto::token()[..24]);
    let secret = (method != "none").then(crypto::token);
    sqlx::query("insert into oauth_clients (id, secret_hash, name, uri, redirect_uris) values ($1, $2, $3, $4, $5)")
        .bind(&id).bind(secret.as_deref().map(crypto::digest)).bind(&name).bind(&uri).bind(&b.redirect_uris).execute(&app.db).await?;
    let mut out = json!({ "client_id": id, "client_id_issued_at": chrono::Utc::now().timestamp(), "client_name": name, "redirect_uris": b.redirect_uris,
        "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": method, "scope": SCOPE });
    if !uri.is_empty() { out["client_uri"] = uri.into(); }
    if let Some(s) = secret { out["client_secret"] = s.into(); out["client_secret_expires_at"] = 0.into(); }
    Ok((StatusCode::CREATED, Json(out)))
}

// ---- Approval, from Elmu's own page -----------------------------------------------------------

struct Client { id: String, secret_hash: Option<Vec<u8>>, name: String, uri: String, redirect_uris: Vec<String> }
async fn client(app: &App, id: &str) -> Result<Option<Client>> {
    let row: Option<(String, Option<Vec<u8>>, String, String, Vec<String>)> =
        sqlx::query_as("select id, secret_hash, name, uri, redirect_uris from oauth_clients where id = $1").bind(id).fetch_optional(&app.db).await?;
    Ok(row.map(|(id, secret_hash, name, uri, redirect_uris)| Client { id, secret_hash, name, uri, redirect_uris }))
}

/// The page the app opens, as the app sent it.
#[derive(Deserialize)]
pub struct Request {
    #[serde(default)] client_id: String,
    #[serde(default)] redirect_uri: Option<String>,
    #[serde(default)] response_type: String,
    #[serde(default)] code_challenge: String,
    #[serde(default)] code_challenge_method: String,
    #[serde(default)] state: Option<String>,
    #[serde(default)] sources: Vec<Uuid>,
}

/// Who the app goes back to, for people to check: a web address, or "an app on this computer".
fn host_of(redirect: &str) -> String {
    match Url::parse(redirect) {
        Ok(u) if loopback(&u) => "localhost".into(),
        Ok(u) if matches!(u.scheme(), "https" | "http") => u.host_str().unwrap_or("").trim_start_matches("www.").into(),
        Ok(u) => format!("{}://", u.scheme()),
        Err(_) => String::new(),
    }
}

/// Checks an approval request. Errors here are shown on Elmu's page, never sent to an address not yet checked.
async fn checked(app: &App, r: &Request) -> Result<(Client, String)> {
    let c = client(app, &r.client_id).await?.ok_or_else(|| AppError::bad("Elmu does not know this app. Start connecting again from the app."))?;
    let redirect = match &r.redirect_uri {
        Some(sent) => c.redirect_uris.iter().find(|reg| same_redirect(reg, sent)).map(|_| sent.clone()),
        None if c.redirect_uris.len() == 1 => c.redirect_uris.first().cloned(),
        None => None,
    }.ok_or_else(|| AppError::bad("This app asked to be sent back to an address it never registered, so Elmu stopped here."))?;
    if r.response_type != "code" { return Err(AppError::bad("This app asked for a kind of sign-in Elmu does not offer.")); }
    if r.code_challenge.len() < 43 || r.code_challenge.len() > 128 || r.code_challenge_method != "S256" {
        return Err(AppError::bad("This app did not protect its sign-in with PKCE (S256), which Elmu requires."));
    }
    Ok((c, redirect))
}

fn back(app: &App, redirect: &str, pairs: &[(&str, &str)], state: &Option<String>) -> String {
    let mut u = Url::parse(redirect).expect("checked at registration");
    {
        let mut q = u.query_pairs_mut();
        for (k, v) in pairs { q.append_pair(k, v); }
        if let Some(s) = state { q.append_pair("state", s); }
        q.append_pair("iss", &app.public_url);
    }
    u.to_string()
}

/// Sources this person may hand to an app: live ones they can ask about, with something shared in them.
async fn usable(app: &App, u: &User) -> Result<Vec<Value>> {
    let rows: Vec<(Uuid, String, String, String, String, String)> = sqlx::query_as(
        "select s.id, s.kind, s.brand, s.name, s.description, s.logo from sources s where s.active
           and ($1 or exists (select 1 from source_grants g where g.source_id = s.id and g.user_id = $2))
           and exists (select 1 from source_tables t where t.source_id = s.id and t.allowed) order by s.created_at")
        .bind(u.role == "admin").bind(u.id).fetch_all(&app.db).await?;
    Ok(rows.into_iter().map(|(id, kind, brand, name, description, logo)| json!({ "id": id, "kind": kind, "brand": brand, "name": name, "description": description, "logo": logo })).collect())
}

pub async fn allowed(app: &App) -> Result<bool> {
    let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'apps_allowed'").fetch_optional(&app.db).await?;
    Ok(v.and_then(|v| v.as_bool()).unwrap_or(true))
}

fn may_connect(u: &User) -> Result<()> {
    if u.role == "viewer" { Err(AppError::forbidden("Viewers open shared chats only, so they cannot connect AI apps. Ask an admin to make you a member.")) } else { Ok(()) }
}

pub async fn open(State(app): State<App>, u: User, Json(r): Json<Request>) -> Result<Json<Value>> {
    let (c, redirect) = checked(&app, &r).await?;
    let chosen: Option<Vec<Uuid>> = sqlx::query_scalar("select source_ids from app_connections where user_id = $1 and client_id = $2")
        .bind(u.id).bind(&c.id).fetch_optional(&app.db).await?;
    let blocked = if !allowed(&app).await? { Some("An admin has turned off connecting AI apps in this workspace.") }
        else if u.role == "viewer" { Some("Viewers open shared chats only, so they cannot connect AI apps. Ask an admin to make you a member.") } else { None };
    Ok(Json(json!({ "app": { "name": c.name, "uri": c.uri, "host": host_of(&redirect) }, "sources": usable(&app, &u).await?,
        "chosen": chosen.unwrap_or_default(), "blocked": blocked })))
}

pub async fn approve(State(app): State<App>, u: User, Json(r): Json<Request>) -> Result<Json<Value>> {
    let (c, redirect) = checked(&app, &r).await?;
    may_connect(&u)?;
    if !allowed(&app).await? { return Err(AppError::forbidden("An admin has turned off connecting AI apps in this workspace.")); }
    if r.sources.is_empty() { return Err(AppError::bad("Choose at least one source.")); }
    let ok: Vec<Uuid> = usable(&app, &u).await?.iter().filter_map(|s| s["id"].as_str()?.parse().ok()).collect();
    if r.sources.iter().any(|s| !ok.contains(s)) { return Err(AppError::bad("One of those sources is no longer yours to share. Reload the page.")); }
    let code = crypto::token();
    sqlx::query("delete from oauth_codes where expires_at < now()").execute(&app.db).await?;
    sqlx::query("insert into oauth_codes (hash, client_id, user_id, source_ids, redirect_uri, challenge, expires_at) values ($1, $2, $3, $4, $5, $6, now() + make_interval(mins => $7))")
        .bind(crypto::digest(&code)).bind(&c.id).bind(u.id).bind(&r.sources).bind(&redirect).bind(&r.code_challenge).bind(CODE_MINUTES).execute(&app.db).await?;
    audit(&app.db, Some(u.id), "app.approved", json!({ "app": c.name, "client": c.id, "sources": r.sources })).await;
    Ok(Json(json!({ "redirect": back(&app, &redirect, &[("code", &code)], &r.state) })))
}

pub async fn deny(State(app): State<App>, u: User, Json(r): Json<Request>) -> Result<Json<Value>> {
    let (c, redirect) = checked(&app, &r).await?;
    audit(&app.db, Some(u.id), "app.denied", json!({ "app": c.name, "client": c.id })).await;
    Ok(Json(json!({ "redirect": back(&app, &redirect, &[("error", "access_denied"), ("error_description", "The person did not allow access.")], &r.state) })))
}

// ---- Tokens ----------------------------------------------------------------------------------

/// The app's id and secret, from the form or from a Basic header.
fn client_auth(headers: &HeaderMap, form: &HashMap<String, String>) -> (Option<String>, Option<String>) {
    let basic = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Basic "))
        .and_then(|b| STANDARD.decode(b.trim()).ok()).and_then(|b| String::from_utf8(b).ok())
        .and_then(|s| s.split_once(':').map(|(a, b)| (decode(a), decode(b))));
    match basic {
        Some((id, secret)) => (Some(id), Some(secret)),
        None => (form.get("client_id").cloned(), form.get("client_secret").cloned()),
    }
}
fn decode(s: &str) -> String { url_decode(s).unwrap_or_else(|| s.into()) }
fn url_decode(s: &str) -> Option<String> {
    let mut out = vec![];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => { out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).ok()?, 16).ok()?); i += 3; }
            b'+' => { out.push(b' '); i += 1; }
            c => { out.push(c); i += 1; }
        }
    }
    String::from_utf8(out).ok()
}

async fn authenticate(app: &App, headers: &HeaderMap, form: &HashMap<String, String>) -> OResult<Client> {
    let (id, secret) = client_auth(headers, form);
    let unknown = || OAuthError(StatusCode::UNAUTHORIZED, "invalid_client", "Elmu does not know this app.".into());
    let c = client(app, id.as_deref().unwrap_or("")).await?.ok_or_else(unknown)?;
    if let Some(hash) = &c.secret_hash {
        let given = secret.ok_or_else(unknown)?;
        if !crypto::same(hash, &crypto::digest(&given)) { return Err(unknown()); }
    }
    Ok(c)
}

fn pkce_ok(verifier: &str, challenge: &str) -> bool {
    (43..=128).contains(&verifier.len()) && verifier.chars().all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c))
        && crypto::same(URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())).as_bytes(), challenge.as_bytes())
}

async fn issue(app: &App, connection: Uuid) -> OResult<Json<Value>> {
    let (access, refresh) = (format!("elmu_at_{}", crypto::token()), format!("elmu_rt_{}", crypto::token()));
    sqlx::query("delete from oauth_tokens where expires_at < now()").execute(&app.db).await?;
    sqlx::query("insert into oauth_tokens (hash, connection_id, kind, expires_at) values
                 ($1, $3, 'access', now() + make_interval(secs => $4)), ($2, $3, 'refresh', now() + make_interval(days => $5))")
        .bind(crypto::digest(&access)).bind(crypto::digest(&refresh)).bind(connection).bind(ACCESS_SECONDS as f64).bind(REFRESH_DAYS).execute(&app.db).await?;
    Ok(Json(json!({ "access_token": access, "token_type": "Bearer", "expires_in": ACCESS_SECONDS, "refresh_token": refresh, "scope": SCOPE })))
}

pub async fn token(State(app): State<App>, headers: HeaderMap, Form(form): Form<HashMap<String, String>>) -> Response {
    let r = token_inner(&app, &headers, &form).await;
    let mut res = r.into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

async fn token_inner(app: &App, headers: &HeaderMap, form: &HashMap<String, String>) -> OResult<Json<Value>> {
    let c = authenticate(app, headers, form).await?;
    let grant = || OAuthError::bad("invalid_grant", "That code or token is not valid any more. Connect again.");
    match form.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let code = form.get("code").ok_or_else(grant)?;
            // Deleting it as it is read means a code works once.
            let row: Option<(String, Uuid, Vec<Uuid>, String, String)> = sqlx::query_as(
                "delete from oauth_codes where hash = $1 and expires_at > now() returning client_id, user_id, source_ids, redirect_uri, challenge")
                .bind(crypto::digest(code)).fetch_optional(&app.db).await?;
            let (client_id, user, sources, redirect, challenge) = row.ok_or_else(grant)?;
            if client_id != c.id { return Err(grant()); }
            if form.get("redirect_uri").is_some_and(|r| *r != redirect) { return Err(grant()); }
            if !pkce_ok(form.get("code_verifier").map(String::as_str).unwrap_or(""), &challenge) {
                return Err(OAuthError::bad("invalid_grant", "The PKCE code verifier does not match."));
            }
            let id: Uuid = sqlx::query_scalar("insert into app_connections (user_id, client_id, source_ids) values ($1, $2, $3)
                    on conflict (user_id, client_id) do update set source_ids = excluded.source_ids returning id")
                .bind(user).bind(&c.id).bind(&sources).fetch_one(&app.db).await?;
            audit(&app.db, Some(user), "app.connected", json!({ "app": c.name, "connection": id, "sources": sources })).await;
            issue(app, id).await
        }
        Some("refresh_token") => {
            let t = form.get("refresh_token").ok_or_else(grant)?;
            let row: Option<(Uuid, String)> = sqlx::query_as(
                "delete from oauth_tokens t using app_connections a where t.hash = $1 and t.kind = 'refresh' and t.expires_at > now()
                   and a.id = t.connection_id returning a.id, a.client_id").bind(crypto::digest(t)).fetch_optional(&app.db).await?;
            let (id, client_id) = row.ok_or_else(grant)?;
            if client_id != c.id { return Err(grant()); }
            issue(app, id).await
        }
        _ => Err(OAuthError::bad("unsupported_grant_type", "Use authorization_code or refresh_token.")),
    }
}

pub async fn revoke(State(app): State<App>, headers: HeaderMap, Form(form): Form<HashMap<String, String>>) -> Response {
    let r: OResult<()> = async {
        let c = authenticate(&app, &headers, &form).await?;
        let Some(t) = form.get("token") else { return Ok(()) };
        // Ending the refresh token ends the whole connection's tokens, as RFC 7009 asks.
        let gone: Option<(Uuid, String)> = sqlx::query_as("delete from oauth_tokens t using app_connections a where t.hash = $1 and a.id = t.connection_id and a.client_id = $2 returning a.id, t.kind")
            .bind(crypto::digest(t)).bind(&c.id).fetch_optional(&app.db).await?;
        if let Some((id, kind)) = gone && kind == "refresh" { sqlx::query("delete from oauth_tokens where connection_id = $1").bind(id).execute(&app.db).await?; }
        Ok(())
    }.await;
    match r { Ok(()) => StatusCode::OK.into_response(), Err(e) => e.into_response() }
}

/// The person and connection behind an app's token.
pub struct Caller { pub user: User, pub connection: Uuid, pub source_ids: Vec<Uuid>, pub app: String }

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim)
}

pub async fn caller(app: &App, token: &str) -> Result<Option<Caller>> {
    type Row = (Uuid, String, String, String, bool, Uuid, Vec<Uuid>, String, Option<chrono::DateTime<chrono::Utc>>);
    let row: Option<Row> = sqlx::query_as(
        "select u.id, u.email, u.name, u.role, u.choose_password, a.id, a.source_ids, k.name, a.last_used_at from oauth_tokens t
           join app_connections a on a.id = t.connection_id join users u on u.id = a.user_id join oauth_clients k on k.id = a.client_id
          where t.hash = $1 and t.kind = 'access' and t.expires_at > now() and not u.disabled")
        .bind(crypto::digest(token)).fetch_optional(&app.db).await?;
    let Some((id, email, name, role, choose_password, connection, source_ids, app_name, last)) = row else { return Ok(None) };
    if last.is_none_or(|l| chrono::Utc::now() - l > chrono::Duration::minutes(1)) {
        sqlx::query("update app_connections set last_used_at = now() where id = $1").bind(connection).execute(&app.db).await?;
    }
    Ok(Some(Caller { user: User { id, email, name, role, choose_password, password: true }, connection, source_ids, app: app_name }))
}

// ---- The Developers page -----------------------------------------------------------------------

pub async fn list(State(app): State<App>, u: User) -> Result<Json<Value>> {
    let admin = u.role == "admin";
    type Row = (Uuid, String, String, Vec<String>, Vec<Uuid>, chrono::DateTime<chrono::Utc>, Option<chrono::DateTime<chrono::Utc>>, Uuid, String, String);
    let rows: Vec<Row> = sqlx::query_as(
        "select a.id, k.name, k.uri, k.redirect_uris, a.source_ids, a.created_at, a.last_used_at, u.id, u.name, u.email
           from app_connections a join oauth_clients k on k.id = a.client_id join users u on u.id = a.user_id
          where a.user_id = $1 or $2 order by coalesce(a.last_used_at, a.created_at) desc")
        .bind(u.id).bind(admin).fetch_all(&app.db).await?;
    let all: Vec<Value> = rows.into_iter().map(|(id, name, uri, redirects, sources, created_at, last_used_at, pid, pname, pemail)| json!({
        "id": id, "app": name, "uri": uri, "host": redirects.first().map(|r| host_of(r)).unwrap_or_default(), "sources": sources,
        "created_at": created_at, "last_used_at": last_used_at, "mine": pid == u.id, "person": { "id": pid, "name": pname, "email": pemail } })).collect();
    Ok(Json(json!({ "url": resource(&app), "allowed": allowed(&app).await?, "may_connect": u.role != "viewer", "connections": all, "sources": usable(&app, &u).await? })))
}

#[derive(Deserialize)]
pub struct Change { sources: Vec<Uuid> }
pub async fn change(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<Change>) -> Result<Json<Value>> {
    may_connect(&u)?;
    if b.sources.is_empty() { return Err(AppError::bad("Choose at least one source, or disconnect the app.")); }
    let ok: Vec<Uuid> = usable(&app, &u).await?.iter().filter_map(|s| s["id"].as_str()?.parse().ok()).collect();
    if b.sources.iter().any(|s| !ok.contains(s)) { return Err(AppError::bad("One of those sources is no longer yours to share. Reload the page.")); }
    let n = sqlx::query("update app_connections set source_ids = $1 where id = $2 and user_id = $3").bind(&b.sources).bind(id).bind(u.id).execute(&app.db).await?.rows_affected();
    if n == 0 { return Err(AppError::not_found("That connection does not exist.")); }
    audit(&app.db, Some(u.id), "app.sources_changed", json!({ "connection": id, "sources": b.sources })).await;
    Ok(Json(json!({})))
}

pub async fn disconnect(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let gone: Option<Uuid> = sqlx::query_scalar("delete from app_connections where id = $1 and (user_id = $2 or $3) returning user_id")
        .bind(id).bind(u.id).bind(u.role == "admin").fetch_optional(&app.db).await?;
    let owner = gone.ok_or_else(|| AppError::not_found("That connection does not exist."))?;
    audit(&app.db, Some(u.id), "app.disconnected", json!({ "connection": id, "person": owner })).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Allow { allowed: bool }
pub async fn set_allowed(State(app): State<App>, Admin(u): Admin, Json(b): Json<Allow>) -> Result<Json<Value>> {
    sqlx::query("insert into settings (key, value) values ('apps_allowed', $1) on conflict (key) do update set value = excluded.value").bind(Value::from(b.allowed)).execute(&app.db).await?;
    audit(&app.db, Some(u.id), "apps.allowed", json!({ "allowed": b.allowed })).await;
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_return_addresses() {
        for ok in ["https://claude.ai/api/mcp/auth_callback", "http://localhost:33418/callback", "http://127.0.0.1:9/cb", "cursor://anysphere.cursor-retrieval/oauth/callback", "vscode://x/cb"] {
            assert!(redirect_ok(ok), "{ok}");
        }
        for bad in ["http://evil.example/cb", "javascript:alert(1)", "data:text/html,x", "https://a.example/cb#x", "file:///etc/passwd", "not a url", "https://a.example/ cb"] {
            assert!(!redirect_ok(bad), "{bad}");
        }
    }

    #[test]
    fn apps_on_this_computer_may_change_port() {
        assert!(same_redirect("http://localhost:1/cb", "http://localhost:5555/cb"));
        assert!(!same_redirect("http://localhost:1/cb", "http://localhost:5555/other"));
        assert!(!same_redirect("https://claude.ai/cb", "https://claude.ai/cb2"));
        assert!(!same_redirect("http://localhost:1/cb", "http://127.0.0.1:1/cb"));
    }

    #[test]
    fn pkce_follows_rfc_7636() {
        // The example from RFC 7636, appendix B.
        assert!(pkce_ok("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk", "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
        assert!(!pkce_ok("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXX", "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
        assert!(!pkce_ok("short", "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
    }

    #[test]
    fn hosts_for_people() {
        assert_eq!(host_of("https://www.claude.ai/cb"), "claude.ai");
        assert_eq!(host_of("http://127.0.0.1:8/cb"), "localhost");
        assert_eq!(host_of("cursor://a/b"), "cursor://");
        assert_eq!(url_decode("a%3Ab+c").as_deref(), Some("a:b c"));
    }
}
