//! Company sign-in through OpenID Connect, for Google, Microsoft Entra ID, Okta, Keycloak and any other
//! provider that speaks it. The person signs in at the provider; Elmu checks what the provider signed and
//! finds or admits them by the provider's id for them, then by email.
use crate::{App, api::people, auth::{self, Admin}, crypto, error::{AppError, Result}};
use axum::{Json, extract::{Path, Query, State}, http::{HeaderMap, HeaderValue, header}, response::{AppendHeaders, IntoResponse, Redirect, Response}};
use base64::{Engine, engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, jwk::JwkSet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::{LazyLock, Mutex}, time::{Duration, Instant}};
use uuid::Uuid;

/// Holds what the sign-in started with, sealed, until the provider sends the person back.
const COOKIE: &str = "elmu_sso";
const LOGIN_SECONDS: i64 = 600;
pub const CALLBACK: &str = "/auth/sso/callback";
/// How long the provider's addresses and signing keys are reused before they are fetched again.
const FRESH: Duration = Duration::from_secs(3600);

/// The providers Elmu knows how to set up. Other is any OpenID Connect provider.
const KINDS: [&str; 4] = ["google", "microsoft", "okta", "other"];

fn known_kind(kind: &str) -> Result<&'static str> {
    KINDS.into_iter().find(|k| *k == kind).ok_or_else(|| AppError::not_found("Elmu does not know that provider."))
}

/// A provider an admin set up. The client secret is kept sealed with Elmu's secret key.
#[derive(Clone, sqlx::FromRow)]
pub struct Settings {
    pub kind: String,
    pub issuer: String,
    pub client_id: String,
    secret: String,
    pub label: String,
    /// People with an email at these domains may join without an invite.
    pub domains: Vec<String>,
    /// The role they join with: member or viewer.
    pub role: String,
    /// Whether people sign in with it now. At most one is.
    pub active: bool,
}

const COLUMNS: &str = "kind, issuer, client_id, secret, label, domains, role, active";

/// The provider people sign in with now, if any.
pub async fn active(app: &App) -> Result<Option<Settings>> {
    Ok(sqlx::query_as(&format!("select {COLUMNS} from sign_in_providers where active")).fetch_optional(&app.db).await?)
}

async fn configured(app: &App, kind: &str) -> Result<Option<Settings>> {
    Ok(sqlx::query_as(&format!("select {COLUMNS} from sign_in_providers where kind = $1")).bind(kind).fetch_optional(&app.db).await?)
}

const ADMINS_ONLY: &str = "coalesce((select (value->>'admin_passwords_only')::boolean from settings where key = 'sign_in'), false)";

async fn admins_only(app: &App) -> Result<bool> {
    Ok(sqlx::query_scalar(&format!("select {ADMINS_ONLY}")).fetch_one(&app.db).await?)
}

/// The name of the button everyone else must use, when passwords are for admins only.
pub async fn passwords_for_admins_only(app: &App) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(&format!("select label from sign_in_providers where active and {ADMINS_ONLY}")).fetch_optional(&app.db).await?)
}

/// What the sign-in page needs to know, for everyone.
pub async fn public(app: &App) -> Result<Value> {
    let row: Option<(String, String, bool)> = sqlx::query_as(&format!("select label, kind, {ADMINS_ONLY} from sign_in_providers where active")).fetch_optional(&app.db).await?;
    Ok(row.map_or(Value::Null, |(label, kind, only)| json!({ "label": label, "provider": kind, "admin_passwords_only": only })))
}

/// The app Elmu is at the provider: what it signs in with. The secret is in the clear here, so never stored like this.
struct Client { issuer: String, client_id: String, secret: String }

fn redirect_uri(app: &App) -> String { format!("{}{CALLBACK}", app.public_url) }

// The provider: where to send people, where to trade the code, and the keys it signs with.

#[derive(Clone, Deserialize)]
struct Provider {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    userinfo_endpoint: Option<String>,
    #[serde(default)] token_endpoint_auth_methods_supported: Vec<String>,
}

type Known = (String, Instant, Provider, JwkSet);

/// Keeps the keys this library understands, so one unusual key, such as one for encryption, does not stop sign-in.
fn keyset(v: Value) -> JwkSet {
    JwkSet { keys: v["keys"].as_array().into_iter().flatten().filter_map(|k| serde_json::from_value(k.clone()).ok()).collect() }
}
static KNOWN: LazyLock<Mutex<Option<Known>>> = LazyLock::new(|| Mutex::new(None));

async fn get_json<T: serde::de::DeserializeOwned>(app: &App, url: &str) -> std::result::Result<T, String> {
    let res = app.http.get(url).timeout(Duration::from_secs(10)).send().await.map_err(|e| format!("Elmu could not reach {url}: {e}"))?;
    if !res.status().is_success() { return Err(format!("{url} answered {}.", res.status())); }
    res.json().await.map_err(|_| format!("{url} did not answer with what an OpenID Connect provider sends."))
}

async fn discover(app: &App, issuer: &str) -> std::result::Result<Provider, String> {
    let p: Provider = get_json(app, &format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'))).await?;
    if p.issuer.trim_end_matches('/') != issuer.trim_end_matches('/') {
        return Err(format!("The provider calls itself {}, so use that as the issuer.", p.issuer));
    }
    Ok(p)
}

/// The provider and its keys, from the last hour unless `reload`, which a key it has not seen asks for.
async fn provider(app: &App, issuer: &str, reload: bool) -> std::result::Result<(Provider, JwkSet), String> {
    if !reload {
        let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((i, at, p, keys)) = known.as_ref() && i == issuer && at.elapsed() < FRESH { return Ok((p.clone(), keys.clone())); }
    }
    let p = discover(app, issuer).await?;
    let keys = keyset(get_json(app, &p.jwks_uri).await?);
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((issuer.into(), Instant::now(), p.clone(), keys.clone()));
    Ok((p, keys))
}

// Starting: off to the provider.

#[derive(Serialize, Deserialize)]
struct Pending { state: String, nonce: String, verifier: String, next: Option<String>, issuer: String, #[serde(default)] kind: String, at: i64, #[serde(default)] trial: Option<Trial> }

/// An admin trying settings before saving them. The cookie is sealed, so the secret can ride along.
#[derive(Serialize, Deserialize)]
struct Trial { client_id: String, secret: String, domains: Vec<String>, role: String }

fn cookie(app: &App, value: &str, age: i64) -> HeaderValue {
    let secure = if app.public_url.starts_with("https://") { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{COOKIE}={value}; Path=/auth/sso; HttpOnly; SameSite=Lax; Max-Age={age}{secure}")).expect("the cookie only has safe characters")
}
fn now() -> i64 { chrono::Utc::now().timestamp() }

/// Only a page of Elmu's own, so the sign-in cannot be used to send someone elsewhere.
fn safe_next(next: &str) -> bool {
    next.starts_with('/') && !next.starts_with("//") && !next.starts_with("/\\") && next.len() < 2000 && !next.chars().any(|c| c.is_control() || c == '\\')
}

/// Back to the sign-in page, with a word that says what went wrong.
fn back(app: &App, why: &str) -> Response {
    (AppendHeaders([(header::SET_COOKIE, cookie(app, "", 0))]), Redirect::to(&format!("/?sso={why}"))).into_response()
}

#[derive(Deserialize)]
pub struct Start { next: Option<String> }

pub async fn start(State(app): State<App>, Query(q): Query<Start>) -> Response {
    let Ok(Some(s)) = active(&app).await else { return back(&app, "off") };
    let p = match provider(&app, &s.issuer, false).await {
        Ok((p, _)) => p,
        Err(e) => { tracing::warn!("company sign-in: {e}"); return back(&app, "unreachable") }
    };
    match away(&app, &p, &s.kind, &s.issuer, &s.client_id, q.next.filter(|n| safe_next(n)), None) {
        Some((to, sealed)) => (AppendHeaders([(header::SET_COOKIE, sealed)]), Redirect::to(&to)).into_response(),
        None => { tracing::warn!("company sign-in: the provider's sign-in address is not a URL"); back(&app, "unreachable") }
    }
}

/// The provider's sign-in address for a new sign-in, and the cookie that remembers it.
fn away(app: &App, p: &Provider, kind: &str, issuer: &str, client_id: &str, next: Option<String>, trial: Option<Trial>) -> Option<(String, HeaderValue)> {
    let (state, nonce, verifier) = (crypto::token(), crypto::token(), crypto::token());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let to = reqwest::Url::parse_with_params(&p.authorization_endpoint, [
        ("response_type", "code"), ("client_id", client_id), ("redirect_uri", &redirect_uri(app)), ("scope", "openid email profile"),
        ("state", &state), ("nonce", &nonce), ("code_challenge", &challenge), ("code_challenge_method", "S256"),
    ]).ok()?;
    let pending = Pending { state, nonce, verifier, next, issuer: issuer.into(), kind: kind.into(), at: now(), trial };
    let sealed = URL_SAFE_NO_PAD.encode(app.vault.seal(COOKIE, &serde_json::to_string(&pending).expect("plain fields")));
    Some((to.into(), cookie(app, &sealed, LOGIN_SECONDS)))
}

// Coming back: check what the provider says, then let the person in.

#[derive(Deserialize)]
pub struct Back { code: Option<String>, state: Option<String>, error: Option<String> }

pub async fn callback(State(app): State<App>, headers: HeaderMap, Query(q): Query<Back>) -> Response {
    let p = pending(&app, &headers);
    if let Some(p) = p.as_ref().filter(|p| p.trial.is_some()) { return tried(&app, p, q).await; }
    match finish(&app, p, q).await {
        Ok(([session], next)) => (AppendHeaders([(header::SET_COOKIE, cookie(&app, "", 0)), session]), Redirect::to(&next)).into_response(),
        Err(why) => back(&app, why),
    }
}

fn pending(app: &App, headers: &HeaderMap) -> Option<Pending> {
    let raw = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))?;
    let text = app.vault.open(COOKIE, &URL_SAFE_NO_PAD.decode(raw).ok()?).ok()?;
    serde_json::from_str::<Pending>(&text).ok().filter(|p| (0..=LOGIN_SECONDS).contains(&(now() - p.at)))
}

async fn finish(app: &App, p: Option<Pending>, q: Back) -> std::result::Result<(auth::SetCookie, String), &'static str> {
    let p = p.ok_or("expired")?;
    if q.error.is_some() { return Err("denied"); }
    let (Some(code), Some(state)) = (q.code, q.state) else { return Err("failed") };
    if !crypto::same(state.as_bytes(), p.state.as_bytes()) { return Err("expired"); }
    let s = active(app).await.ok().flatten().filter(|s| s.issuer == p.issuer && s.kind == p.kind).ok_or("off")?;
    let c = open(app, &s).map_err(|e| { tracing::error!("company sign-in: the saved secret: {e}"); "failed" })?;
    let who = identify(app, &c, &p, &code).await.map_err(|e| { tracing::warn!("company sign-in: {e}"); "failed" })?;
    let id = admit(app, &s, &who).await?;
    auth::audit(&app.db, Some(id), "login.sso", json!({})).await;
    let session = auth::start_session(app, id).await.map_err(|_| "failed")?;
    Ok((session, p.next.unwrap_or_else(|| "/".into())))
}

/// Who signed in, as the provider vouches for them.
struct Who { subject: String, email: String, name: Option<String>,
    /// Whether the provider speaks for the address now, and did not only check it once, long ago.
    current: bool }

/// Anyone can make a personal Google account with a company's address while they can read its mail, and keep it
/// after they leave. Google marks accounts the company itself runs with `hd`; only those, and Gmail's own
/// addresses, say who has the address today.
fn speaks_for(kind: &str, email: &str, hd: Option<&str>) -> bool {
    kind != "google" || hd.is_some_and(|h| !h.is_empty()) || ["@gmail.com", "@googlemail.com"].iter().any(|d| email.to_lowercase().ends_with(d))
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    nonce: Option<String>,
    azp: Option<String>,
    email: Option<String>,
    email_verified: Option<Value>,
    name: Option<String>,
    preferred_username: Option<String>,
    hd: Option<String>,
}

#[derive(Debug, PartialEq)]
enum Bad { NoKey, Other(String) }

/// Checks the signature, who issued it, who it is for, that it is current, and that it answers this sign-in.
fn check_id_token(token: &str, issuer: &str, client_id: &str, nonce: &str, keys: &JwkSet) -> std::result::Result<Claims, Bad> {
    use Algorithm::*;
    let head = jsonwebtoken::decode_header(token).map_err(|e| Bad::Other(format!("the ID token: {e}")))?;
    // Never "none", and never a shared secret.
    if !matches!(head.alg, RS256 | RS384 | RS512 | PS256 | PS384 | PS512 | ES256 | ES384 | EdDSA) {
        return Err(Bad::Other(format!("the ID token is signed with {:?}, which Elmu does not accept", head.alg)));
    }
    let jwk = match &head.kid { Some(kid) => keys.find(kid), None if keys.keys.len() == 1 => keys.keys.first(), None => None }.ok_or(Bad::NoKey)?;
    let key = DecodingKey::from_jwk(jwk).map_err(|e| Bad::Other(format!("the provider's key: {e}")))?;
    let mut v = Validation::new(head.alg);
    v.set_issuer(&[issuer]);
    v.set_audience(&[client_id]);
    v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    v.leeway = 60;
    let c = jsonwebtoken::decode::<Claims>(token, &key, &v).map_err(|e| Bad::Other(format!("the ID token: {e}")))?.claims;
    if c.nonce.as_deref() != Some(nonce) { return Err(Bad::Other("the ID token does not answer this sign-in".into())); }
    if c.azp.as_deref().is_some_and(|a| a != client_id) { return Err(Bad::Other("the ID token was made for another app".into())); }
    Ok(c)
}

/// A provider that says the email is not verified is not trusted with it.
fn unverified(v: Option<&Value>) -> bool { matches!(v, Some(Value::Bool(false))) || v.and_then(Value::as_str) == Some("false") }

/// Encodes a client id or secret for HTTP basic authentication, as OAuth asks.
fn form_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn open(app: &App, s: &Settings) -> std::result::Result<Client, String> {
    let secret = app.vault.open("sso", &STANDARD.decode(&s.secret).map_err(|e| e.to_string())?)?;
    Ok(Client { issuer: s.issuer.clone(), client_id: s.client_id.clone(), secret })
}

/// Trades a code at the provider's token address, signing in as Elmu the way the provider asks.
async fn trade(app: &App, p: &Provider, c: &Client, code: &str, verifier: &str) -> std::result::Result<reqwest::Response, String> {
    let redirect = redirect_uri(app);
    let mut form = vec![("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &redirect), ("code_verifier", verifier)];
    let req = app.http.post(&p.token_endpoint).timeout(Duration::from_secs(15)).header(header::ACCEPT, "application/json");
    let req = if p.token_endpoint_auth_methods_supported.iter().any(|m| m == "client_secret_post") {
        form.extend([("client_id", c.client_id.as_str()), ("client_secret", c.secret.as_str())]);
        req.form(&form)
    } else {
        req.basic_auth(form_encode(&c.client_id), Some(form_encode(&c.secret))).form(&form)
    };
    req.send().await.map_err(|e| format!("the provider's token address: {e}"))
}

async fn identify(app: &App, s: &Client, p: &Pending, code: &str) -> std::result::Result<Who, String> {
    let (provider_, keys) = provider(app, &s.issuer, false).await?;
    let res = trade(app, &provider_, s, code, &p.verifier).await?;
    if !res.status().is_success() {
        let status = res.status();
        let body: String = res.text().await.unwrap_or_default().chars().take(300).collect();
        return Err(format!("the provider's token address answered {status}: {body}"));
    }
    #[derive(Deserialize)]
    struct Tokens { id_token: Option<String>, access_token: Option<String> }
    let t: Tokens = res.json().await.map_err(|e| format!("the provider's tokens: {e}"))?;
    let token = t.id_token.ok_or("the provider sent no ID token; is the openid scope allowed?")?;
    let c = match check_id_token(&token, &provider_.issuer, &s.client_id, &p.nonce, &keys) {
        // The provider may have started signing with a new key since its keys were fetched.
        Err(Bad::NoKey) => {
            let (_, keys) = provider(app, &s.issuer, true).await?;
            check_id_token(&token, &provider_.issuer, &s.client_id, &p.nonce, &keys)
        }
        other => other,
    }.map_err(|b| match b { Bad::NoKey => "the ID token is signed with a key the provider does not list".into(), Bad::Other(e) => e })?;

    let (mut email, mut verified, mut name) = (c.email, c.email_verified, c.name);
    // Some providers keep the email for the userinfo address.
    if email.is_none() && let (Some(url), Some(access)) = (&provider_.userinfo_endpoint, &t.access_token) {
        let info: Value = app.http.get(url).bearer_auth(access).timeout(Duration::from_secs(10)).send().await
            .map_err(|e| format!("the provider's userinfo address: {e}"))?.json().await.map_err(|e| format!("the provider's userinfo: {e}"))?;
        if info["sub"].as_str() != Some(c.sub.as_str()) { return Err("the userinfo is about someone else".into()); }
        email = info["email"].as_str().map(Into::into);
        verified = info.get("email_verified").cloned();
        name = name.or_else(|| info["name"].as_str().map(Into::into));
    }
    if unverified(verified.as_ref()) { return Err("the provider says this email is not verified".into()); }
    // Microsoft Entra ID often sends the work address only as the user name, which the organisation assigns.
    // Elsewhere people may choose their own user name, so there it says nothing.
    let email = email.or(c.preferred_username.filter(|u| p.kind == "microsoft" && auth::clean_email(u).is_ok())).ok_or("the provider sent no email address; is the email scope allowed?")?;
    let current = speaks_for(&p.kind, &email, c.hd.as_deref());
    Ok(Who { subject: format!("{} {}", provider_.issuer, c.sub), email, name, current })
}

/// The issuer part of a subject, "issuer id".
fn issuer_of(subject: &str) -> &str { subject.rsplit_once(' ').map_or("", |(i, _)| i) }

/// Finds the person by the provider's id for them, then by email; takes up an invite; or admits them by
/// their email's domain. Anyone else is turned away. Each person is linked to at most one account per provider.
async fn admit(app: &App, s: &Settings, who: &Who) -> std::result::Result<Uuid, &'static str> {
    let fail = |e: sqlx::Error| { tracing::error!("company sign-in: {e}"); "failed" };
    let email = auth::clean_email(&who.email).map_err(|_| "no-email")?;
    let name = who.name.as_deref().and_then(|n| auth::clean_name(n).ok());
    let mut tx = app.db.begin().await.map_err(fail)?;
    let mut found: Option<(Uuid, bool)> = sqlx::query_as("select u.id, u.disabled from sign_in_links l join users u on u.id = l.user_id where l.subject = $1")
        .bind(&who.subject).fetch_optional(&mut *tx).await.map_err(fail)?;
    if found.is_none() {
        if !who.current { return Err("personal"); }
        let by_email: Option<(Uuid, bool)> = sqlx::query_as("select id, disabled from users where email = $1").bind(&email).fetch_optional(&mut *tx).await.map_err(fail)?;
        if let Some((id, off)) = by_email {
            // Another account at the same provider already holds this email here.
            let linked: Option<String> = sqlx::query_scalar("select subject from sign_in_links where user_id = $1 and kind = $2").bind(id).bind(&s.kind).fetch_optional(&mut *tx).await.map_err(fail)?;
            if linked.is_some_and(|l| issuer_of(&l) == issuer_of(&who.subject)) { return Err("taken"); }
            link(&mut tx, id, &s.kind, who, &email).await.map_err(fail)?;
            found = Some((id, off));
        }
    }
    if let Some((id, off)) = found {
        if off { return Err("turned-off"); }
        sqlx::query("update sign_in_links set last_used_at = now(), email = $2 where subject = $1").bind(&who.subject).bind(&email).execute(&mut *tx).await.map_err(fail)?;
        tx.commit().await.map_err(fail)?;
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let invited: Option<(String, Vec<Uuid>, String)> = sqlx::query_as(
        "update invites set accepted_at = now() where email = $1 and accepted_at is null and expires_at > now() returning role, source_ids, name")
        .bind(&email).fetch_optional(&mut *tx).await.map_err(fail)?;
    let (role, sources, invite_name, action) = match invited {
        Some((role, sources, n)) => (role, sources, Some(n).filter(|n| !n.is_empty()), "invite.accepted"),
        None => {
            let domain = email.rsplit_once('@').map_or("", |(_, d)| d);
            if !s.domains.iter().any(|d| d == domain) { return Err("not-invited"); }
            // An invite that ran out would otherwise stay listed for someone who is already here.
            sqlx::query("delete from invites where email = $1 and accepted_at is null").bind(&email).execute(&mut *tx).await.map_err(fail)?;
            (s.role.clone(), vec![], None, "person.joined")
        }
    };
    let name = name.or(invite_name).unwrap_or_else(|| people::name_from_email(&email));
    sqlx::query("insert into users (id, email, name, role) values ($1, $2, $3, $4)")
        .bind(id).bind(&email).bind(&name).bind(&role).execute(&mut *tx).await.map_err(fail)?;
    link(&mut tx, id, &s.kind, who, &email).await.map_err(fail)?;
    sqlx::query("update sign_in_links set last_used_at = now() where subject = $1").bind(&who.subject).execute(&mut *tx).await.map_err(fail)?;
    sqlx::query("insert into source_grants (source_id, user_id) select s.id, $1 from sources s where s.id = any($2)").bind(id).bind(&sources).execute(&mut *tx).await.map_err(fail)?;
    tx.commit().await.map_err(fail)?;
    auth::audit(&app.db, Some(id), action, json!({ "through": "company sign-in", "provider": s.kind, "role": role })).await;
    Ok(id)
}

/// Links the person to this account at the provider, in place of an account they had at an earlier set-up of it.
async fn link(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: Uuid, kind: &str, who: &Who, email: &str) -> std::result::Result<(), sqlx::Error> {
    sqlx::query("insert into sign_in_links (user_id, kind, subject, email) values ($1, $2, $3, $4)
                 on conflict (user_id, kind) do update set subject = excluded.subject, email = excluded.email, created_at = now(), last_used_at = null")
        .bind(id).bind(kind).bind(&who.subject).bind(email).execute(&mut **tx).await?;
    Ok(())
}

// Setting it up.

/// Every provider set up, which one is in use, and how many people have signed in through each.
pub async fn get(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    let all: Vec<Settings> = sqlx::query_as(&format!("select {COLUMNS} from sign_in_providers order by kind")).fetch_all(&app.db).await?;
    let counts: Vec<(String, i64)> = sqlx::query_as("select kind, count(*) from sign_in_links group by kind").fetch_all(&app.db).await?;
    let people = |k: &str| counts.iter().find(|(c, _)| c == k).map_or(0, |(_, n)| *n);
    Ok(Json(json!({ "redirect": redirect_uri(&app), "admin_passwords_only": admins_only(&app).await?,
        "people": KINDS.iter().map(|k| (k.to_string(), json!(people(k)))).collect::<serde_json::Map<_, _>>(),
        "providers": all.iter().map(|s| json!({ "kind": s.kind, "issuer": s.issuer, "client_id": s.client_id, "label": s.label,
            "domains": s.domains, "role": s.role, "active": s.active })).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
pub struct Change { issuer: String, client_id: String, #[serde(default)] secret: String, label: String,
    #[serde(default)] domains: String, role: String, #[serde(default)] activate: bool }

fn clean_issuer(issuer: &str) -> Result<String> {
    let issuer = issuer.trim().trim_end_matches('/').to_string();
    match reqwest::Url::parse(&issuer) {
        Ok(u) if u.scheme() == "https" => Ok(issuer),
        // Without encryption, anyone on the way could swap the provider's keys and sign in as anybody.
        Ok(u) if u.scheme() == "http" && u.host_str().is_some_and(nearby) => Ok(issuer),
        Ok(u) if u.scheme() == "http" => Err(AppError::bad("Use the issuer’s https address. Plain http only works for a server on your own network.")),
        _ => Err(AppError::bad("Enter the issuer as a web address, such as https://accounts.google.com.")),
    }
}

/// A name or address that only exists on this computer or the network it is on.
fn nearby(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_loopback() || a.is_private() || a.is_link_local(),
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
        Err(_) => !host.contains('.') || [".localhost", ".local", ".internal", ".lan", ".home.arpa", ".test"].iter().any(|e| host.ends_with(e)),
    }
}

/// Whether a saved secret belongs to this client. It is only ever sent to the provider it was entered for.
fn same_client(s: &Settings, issuer: &str, client_id: &str) -> bool { s.client_id == client_id && s.issuer.trim_end_matches('/') == issuer.trim_end_matches('/') }

fn clean_client_id(id: &str) -> Result<&str> {
    let id = id.trim();
    if id.is_empty() || id.len() > 400 { return Err(AppError::bad("Enter the client ID the provider gave you.")); }
    Ok(id)
}

/// "example.com, @other.org" becomes ["example.com", "other.org"].
fn parse_domains(s: &str) -> Result<Vec<String>> {
    let mut out: Vec<String> = s.split([',', ';', ' ', '\n']).map(|d| d.trim().trim_start_matches('@').to_lowercase()).filter(|d| !d.is_empty()).collect();
    out.sort();
    out.dedup();
    if let Some(bad) = out.iter().find(|d| !d.contains('.') || d.starts_with('.') || d.ends_with('.') || !d.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-')) {
        return Err(AppError::bad(format!("“{bad}” is not an email domain. Write it like example.com.")));
    }
    if out.len() > 20 { return Err(AppError::bad("List up to 20 domains.")); }
    Ok(out)
}

/// Saves one provider's settings, and puts it in use if asked.
pub async fn set(State(app): State<App>, Admin(me): Admin, Path(kind): Path<String>, Json(b): Json<Change>) -> Result<Json<Value>> {
    let kind = known_kind(&kind)?;
    let issuer = clean_issuer(&b.issuer)?;
    let client_id = clean_client_id(&b.client_id)?;
    let label = b.label.trim();
    if label.is_empty() || label.chars().count() > 40 { return Err(AppError::bad("Enter a name for the button of up to 40 characters, such as Google.")); }
    if !matches!(b.role.as_str(), "member" | "viewer") { return Err(AppError::bad("New people join as a member or a viewer.")); }
    let domains = parse_domains(&b.domains)?;
    let old = configured(&app, kind).await?;
    let secret = match (b.secret.trim(), &old) {
        ("", Some(o)) if same_client(o, &issuer, client_id) => o.secret.clone(),
        ("", _) => return Err(AppError::bad("Enter the client secret the provider gave you.")),
        (s, _) if s.len() > 2000 => return Err(AppError::bad("That client secret is too long.")),
        (s, _) => STANDARD.encode(app.vault.seal("sso", s)),
    };
    // Checked now, so a mistake shows here and not when someone tries to sign in.
    let p = discover(&app, &issuer).await.map_err(AppError::bad)?;
    if keyset(get_json(&app, &p.jwks_uri).await.map_err(AppError::bad)?).keys.is_empty() {
        return Err(AppError::bad(format!("{} lists no signing keys Elmu can use.", p.jwks_uri)));
    }
    let mut tx = app.db.begin().await?;
    if b.activate { sqlx::query("update sign_in_providers set active = false where active and kind <> $1").bind(kind).execute(&mut *tx).await?; }
    sqlx::query("insert into sign_in_providers (kind, issuer, client_id, secret, label, domains, role, active) values ($1, $2, $3, $4, $5, $6, $7, $8)
                 on conflict (kind) do update set issuer = excluded.issuer, client_id = excluded.client_id, secret = excluded.secret, label = excluded.label,
                   domains = excluded.domains, role = excluded.role, active = excluded.active or sign_in_providers.active, updated_at = now()")
        .bind(kind).bind(&p.issuer).bind(client_id).bind(&secret).bind(label).bind(&domains).bind(&b.role).bind(b.activate).execute(&mut *tx).await?;
    tx.commit().await?;
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    auth::audit(&app.db, Some(me.id), "sso.changed", json!({ "provider": kind, "issuer": p.issuer, "domains": domains, "role": b.role, "activated": b.activate })).await;
    Ok(Json(json!({ "issuer": p.issuer })))
}

/// Forgets one provider's settings. People who signed in with it keep their accounts.
pub async fn remove(State(app): State<App>, Admin(me): Admin, Path(kind): Path<String>) -> Result<Json<Value>> {
    let kind = known_kind(&kind)?;
    let n = sqlx::query("delete from sign_in_providers where kind = $1").bind(kind).execute(&app.db).await?.rows_affected();
    if n == 0 { return Err(AppError::not_found("That provider is not set up.")); }
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    auth::audit(&app.db, Some(me.id), "sso.removed", json!({ "provider": kind })).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Use { kind: Option<String> }

/// Puts one provider in use in place of any other, or, with none, turns company sign-in off.
pub async fn switch(State(app): State<App>, Admin(me): Admin, Json(b): Json<Use>) -> Result<Json<Value>> {
    let kind = b.kind.as_deref().map(known_kind).transpose()?;
    if let Some(k) = kind && configured(&app, k).await?.is_none() { return Err(AppError::bad("Set that provider up first.")); }
    // Two steps, as the index allowing one in use is checked row by row.
    let mut tx = app.db.begin().await?;
    sqlx::query("update sign_in_providers set active = false where active").execute(&mut *tx).await?;
    if let Some(k) = kind { sqlx::query("update sign_in_providers set active = true where kind = $1").bind(k).execute(&mut *tx).await?; }
    tx.commit().await?;
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    auth::audit(&app.db, Some(me.id), "sso.switched", json!({ "provider": kind })).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Passwords { admin_passwords_only: bool }

/// Whether passwords work for admins only while company sign-in is on.
pub async fn passwords(State(app): State<App>, Admin(me): Admin, Json(b): Json<Passwords>) -> Result<Json<Value>> {
    sqlx::query("insert into settings (key, value) values ('sign_in', $1) on conflict (key) do update set value = excluded.value")
        .bind(json!({ "admin_passwords_only": b.admin_passwords_only })).execute(&app.db).await?;
    auth::audit(&app.db, Some(me.id), "sso.passwords", json!({ "admin_passwords_only": b.admin_passwords_only })).await;
    Ok(Json(json!({})))
}

// Trying it out, before or after saving.

/// Settings an admin is filling in. An empty secret means the saved one, for the same client at the same provider.
#[derive(Deserialize)]
pub struct Draft { kind: String, issuer: String, client_id: String, #[serde(default)] secret: String, #[serde(default)] domains: String, #[serde(default)] role: String }

async fn client_of(app: &App, d: &Draft) -> Result<Client> {
    let issuer = clean_issuer(&d.issuer)?;
    let client_id = clean_client_id(&d.client_id)?.to_string();
    let secret = match d.secret.trim() {
        "" => match configured(app, known_kind(&d.kind)?).await? {
            Some(s) if same_client(&s, &issuer, &client_id) => open(app, &s).map_err(AppError::internal)?.secret,
            _ => return Err(AppError::bad("Enter the client secret the provider gave you.")),
        },
        s if s.len() > 2000 => return Err(AppError::bad("That client secret is too long.")),
        s => s.to_string(),
    };
    Ok(Client { issuer, client_id, secret })
}

/// What a made-up code says about the client: a provider that knows the client refuses the code, and one
/// that does not refuses the client.
fn judge(status: reqwest::StatusCode, body: &Value) -> (Option<bool>, String) {
    let said = body["error_description"].as_str().filter(|d| !d.trim().is_empty()).map(|d| format!(" It said: “{}”", d.chars().take(300).collect::<String>().trim())).unwrap_or_default();
    match body["error"].as_str().unwrap_or("") {
        "invalid_grant" => (Some(true), "The provider accepted the client ID and secret.".into()),
        "invalid_client" | "unauthorized_client" => (Some(false), format!("The provider did not accept the client ID and secret.{said}")),
        _ if status == reqwest::StatusCode::UNAUTHORIZED => (Some(false), format!("The provider did not accept the client ID and secret.{said}")),
        _ => (None, format!("The provider did not say whether the client ID and secret are right.{said} Try signing in to be sure.")),
    }
}

/// Checks the issuer, its keys, and the client ID and secret, without anyone signing in.
pub async fn check(State(app): State<App>, _: Admin, Json(d): Json<Draft>) -> Result<Json<Value>> {
    let c = client_of(&app, &d).await?;
    let step = |name: &str, ok: Option<bool>, say: String| json!({ "step": name, "ok": ok, "say": say });
    let p = match discover(&app, &c.issuer).await {
        Ok(p) => p,
        Err(e) => return Ok(Json(json!({ "steps": [step("issuer", Some(false), e)] }))),
    };
    let mut steps = vec![step("issuer", Some(true), format!("Found the provider at {}.", p.issuer))];
    match get_json::<Value>(&app, &p.jwks_uri).await.map(keyset) {
        Ok(k) if !k.keys.is_empty() => steps.push(step("keys", Some(true), format!("It signs with {} key{} Elmu can check.", k.keys.len(), if k.keys.len() == 1 { "" } else { "s" }))),
        Ok(_) => { steps.push(step("keys", Some(false), format!("{} lists no signing keys Elmu can use.", p.jwks_uri))); return Ok(Json(json!({ "steps": steps }))) }
        Err(e) => { steps.push(step("keys", Some(false), e)); return Ok(Json(json!({ "steps": steps }))) }
    }
    let (ok, say) = match trade(&app, &p, &c, &format!("elmu-check-{}", crypto::token()), &crypto::token()).await {
        Ok(res) => { let status = res.status(); judge(status, &res.json::<Value>().await.unwrap_or(Value::Null)) }
        Err(e) => (Some(false), e),
    };
    steps.push(step("client", ok, say));
    Ok(Json(json!({ "steps": steps })))
}

/// Starts a sign-in that only reports back: it signs no one in.
pub async fn test(State(app): State<App>, _: Admin, Json(d): Json<Draft>) -> Result<Response> {
    let c = client_of(&app, &d).await?;
    let p = discover(&app, &c.issuer).await.map_err(AppError::bad)?;
    let trial = Trial { client_id: c.client_id.clone(), secret: c.secret, domains: parse_domains(&d.domains)?, role: if d.role == "viewer" { "viewer" } else { "member" }.into() };
    let (to, sealed) = away(&app, &p, known_kind(&d.kind)?, &p.issuer, &c.client_id, None, Some(trial)).ok_or_else(|| AppError::bad("The provider's sign-in address is not a web address."))?;
    Ok((AppendHeaders([(header::SET_COOKIE, sealed)]), Json(json!({ "url": to }))).into_response())
}

/// What would happen to this person on a real sign-in. Reads only.
async fn outcome(app: &App, kind: &str, t: &Trial, who: &Who) -> std::result::Result<String, sqlx::Error> {
    let Ok(email) = auth::clean_email(&who.email) else { return Ok(format!("Elmu cannot use the email it sent, {}, so they would be turned away.", who.email)) };
    let mine: Option<(String, bool)> = sqlx::query_as("select u.name, u.disabled from sign_in_links l join users u on u.id = l.user_id where l.subject = $1")
        .bind(&who.subject).fetch_optional(&app.db).await?;
    let by_email: Option<(String, bool, Option<String>)> = sqlx::query_as(
        "select u.name, u.disabled, (select subject from sign_in_links l where l.user_id = u.id and l.kind = $2) from users u where u.email = $1")
        .bind(&email).bind(kind).fetch_optional(&app.db).await?;
    let account = match (mine, by_email) {
        (Some((n, off)), _) => Some((n, off)),
        (None, _) if !who.current => return Ok("This is a personal Google account that uses a company address, so Google cannot say who has that address today. They would be turned away. Use an account from your Google Workspace.".into()),
        (None, Some((_, _, Some(l)))) if issuer_of(&l) == issuer_of(&who.subject) =>
            return Ok("Another account at this provider already uses this email here, so they would be turned away.".into()),
        (None, Some((n, off, _))) => Some((n, off)),
        _ => None,
    };
    if let Some((name, off)) = account {
        return Ok(if off { format!("{name}’s account here is turned off, so they would be turned away.") } else { format!("They would sign in to their account here, {name}.") });
    }
    let invited: Option<String> = sqlx::query_scalar("select role from invites where email = $1 and accepted_at is null and expires_at > now()").bind(&email).fetch_optional(&app.db).await?;
    let domain = email.rsplit_once('@').map_or("", |(_, d)| d);
    Ok(match invited {
        Some(role) => format!("They have an invite, so they would join as a {role}."),
        None if t.domains.iter().any(|d| d == domain) => format!("Their email is at {domain}, so they would join as a {}.", t.role),
        None => format!("They have no account or invite here, so they would be turned away. Invite them, or let people at {domain} join."),
    })
}

async fn tried(app: &App, p: &Pending, q: Back) -> Response {
    let t = p.trial.as_ref().expect("only trials come here");
    let result = async {
        if let Some(e) = q.error { return Err(format!("The provider sent you back without signing in ({e}). That happens when you cancel there, or when this app may not be used by your account.")); }
        let (Some(code), Some(state)) = (q.code, q.state) else { return Err("The provider sent you back without a sign-in code.".into()) };
        if !crypto::same(state.as_bytes(), p.state.as_bytes()) { return Err("This answer belongs to another try. Start again.".into()); }
        let c = Client { issuer: p.issuer.clone(), client_id: t.client_id.clone(), secret: t.secret.clone() };
        let who = identify(app, &c, p, &code).await.map_err(|e| format!("Elmu could not finish the sign-in: {e}."))?;
        let then = outcome(app, &p.kind, t, &who).await.map_err(|e| { tracing::error!("company sign-in, trying: {e}"); "Elmu could not read its own database.".to_string() })?;
        Ok((who.email, then))
    }.await;
    trial_page(app, result)
}

fn escape(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

/// The page the trial ends on. It tells the Settings page what happened, then closes.
fn trial_page(app: &App, result: std::result::Result<(String, String), String>) -> Response {
    let (title, body, data) = match &result {
        Ok((email, then)) => ("Company sign-in works", format!("<p>The provider signed in <b>{}</b>, and Elmu checked everything it sent.</p><p>{}</p>", escape(email), escape(then)),
            json!({ "ok": true, "email": email, "then": then })),
        Err(e) => ("Company sign-in did not work", format!("<p>{}</p>", escape(e)), json!({ "ok": false, "error": e })),
    };
    let nonce = crypto::token();
    let data = serde_json::to_string(&data).expect("plain fields").replace('<', "\\u003c");
    let html = format!(r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>{title}</title>
<body style="font: 15px/1.55 system-ui, sans-serif; max-width: 460px; margin: 56px auto; padding: 0 20px; color: #1d1530">
<h1 style="font-size: 20px; margin-bottom: 8px">{title}</h1>{body}
<p style="color: #6b6480">No one was signed in to Elmu. You can close this window, or go back to <a href="/settings/sign-in">sign-in settings</a>.</p>
<script nonce="{nonce}">
const result = {data};
try {{ new BroadcastChannel('elmu-sso-test').postMessage(result) }} catch {{}}
if (window.opener) {{ try {{ window.opener.postMessage({{ elmuSsoTest: result }}, location.origin) }} catch {{}} setTimeout(() => window.close(), 300) }}
</script>"#);
    let csp = format!("default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'");
    ([(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8")), (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
      (header::CONTENT_SECURITY_POLICY, HeaderValue::from_str(&csp).expect("safe characters")), (header::SET_COOKIE, cookie(app, "", 0))], html).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jsonwebtoken::{EncodingKey, Header};

    // A throwaway Ed25519 key, made for these tests only.
    const PRIVATE: &str = "-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEIBCQRTuaiwHPHLDEjaorL0wTOzu1qGYx54gjRFiwlAnG\n-----END PRIVATE KEY-----\n";
    const PUBLIC_X: &str = "U7NEylICAEwdTA43-Qk4HfNzc2zEUv7zrq5ZAMMp4H8";
    const ISS: &str = "https://login.example.com";

    fn keys() -> JwkSet { serde_json::from_value(json!({ "keys": [{ "kty": "OKP", "crv": "Ed25519", "x": PUBLIC_X, "kid": "k1", "alg": "EdDSA", "use": "sig" }] })).unwrap() }
    fn sign(claims: Value, kid: &str) -> String {
        let mut h = Header::new(Algorithm::EdDSA);
        h.kid = Some(kid.into());
        jsonwebtoken::encode(&h, &claims, &EncodingKey::from_ed_pem(PRIVATE.as_bytes()).unwrap()).unwrap()
    }
    fn claims() -> Value { json!({ "iss": ISS, "aud": "elmu", "sub": "123", "exp": now() + 300, "iat": now(), "nonce": "n1", "email": "ayu@lumen.example" }) }
    fn with(k: &str, v: Value) -> Value { let mut c = claims(); c[k] = v; c }

    #[test]
    fn a_good_id_token_passes() {
        let c = check_id_token(&sign(claims(), "k1"), ISS, "elmu", "n1", &keys()).unwrap();
        assert_eq!((c.sub.as_str(), c.email.as_deref()), ("123", Some("ayu@lumen.example")));
    }

    #[test]
    fn a_bad_id_token_fails() {
        let k = keys();
        let check = |t: &str| check_id_token(t, ISS, "elmu", "n1", &k);
        assert!(check(&sign(with("nonce", json!("other")), "k1")).is_err(), "nonce");
        assert!(check(&sign(json!({ "iss": ISS, "aud": "elmu", "sub": "1", "exp": now() + 300 }), "k1")).is_err(), "no nonce");
        assert!(check(&sign(with("aud", json!("someone-else")), "k1")).is_err(), "audience");
        assert!(check(&sign(with("iss", json!("https://evil.example")), "k1")).is_err(), "issuer");
        assert!(check(&sign(with("exp", json!(now() - 600)), "k1")).is_err(), "expired");
        assert!(check(&sign(with("azp", json!("someone-else")), "k1")).is_err(), "authorised party");
        assert_eq!(check(&sign(claims(), "k2")).err(), Some(Bad::NoKey));
        // Signed with a shared secret instead of the provider's key.
        let hs = jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims(), &EncodingKey::from_secret(b"guess")).unwrap();
        assert!(check(&hs).is_err(), "HS256");
        // A changed payload no longer matches the signature.
        let good = sign(claims(), "k1");
        let parts: Vec<&str> = good.split('.').collect();
        let forged = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&with("email", json!("boss@lumen.example"))).unwrap());
        assert!(check(&format!("{}.{forged}.{}", parts[0], parts[2])).is_err(), "forged");
    }

    #[test]
    fn only_own_pages_come_next() {
        for ok in ["/", "/oauth/authorize?client_id=a&state=b", "/chat/1"] { assert!(safe_next(ok), "{ok}"); }
        for bad in ["https://evil.example", "//evil.example", "/\\evil.example", "evil", "/a\nb"] { assert!(!safe_next(bad), "{bad}"); }
    }

    #[test]
    fn domains_and_verification() {
        assert_eq!(parse_domains(" @Lumen.Example, other.org;lumen.example ").unwrap(), ["lumen.example", "other.org"]);
        assert!(parse_domains("localhost").is_err());
        assert!(parse_domains("a b@c.com").is_err());
        assert!(unverified(Some(&json!(false))) && unverified(Some(&json!("false"))));
        assert!(!unverified(None) && !unverified(Some(&json!(true))));
        assert_eq!(form_encode("a+b/c=d~"), "a%2Bb%2Fc%3Dd~");
        let set = keyset(json!({ "keys": [{ "kty": "unknown" }, { "kty": "OKP", "crv": "Ed25519", "x": PUBLIC_X, "kid": "k1" }] }));
        assert_eq!(set.keys.len(), 1);
    }

    #[test]
    fn a_personal_google_account_does_not_speak_for_a_company() {
        assert!(!speaks_for("google", "ann@acme.com", None) && !speaks_for("google", "ann@acme.com", Some("")));
        assert!(speaks_for("google", "ann@acme.com", Some("acme.com")) && speaks_for("google", "Ann@Gmail.com", None));
        assert!(!speaks_for("google", "ann@notgmail.com", None));
        assert!(speaks_for("okta", "ann@acme.com", None));
    }

    #[test]
    fn a_saved_secret_stays_with_its_provider() {
        let s = Settings { kind: "other".into(), issuer: "https://a.example/".into(), client_id: "elmu".into(), secret: String::new(), label: String::new(), domains: vec![], role: "member".into(), active: false };
        assert!(same_client(&s, "https://a.example", "elmu"));
        assert!(!same_client(&s, "https://evil.example", "elmu") && !same_client(&s, "https://a.example", "other"));
    }

    #[test]
    fn plain_http_only_nearby() {
        for ok in ["https://login.example.com", "http://localhost:9100", "http://sso:9100", "http://10.0.0.4/realms/x", "http://keycloak.internal", "http://[::1]:8080"] { assert!(clean_issuer(ok).is_ok(), "{ok}"); }
        for bad in ["http://login.example.com", "http://8.8.8.8", "ftp://sso", "login.example.com", ""] { assert!(clean_issuer(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn a_made_up_code_tells_whether_the_client_is_known() {
        use reqwest::StatusCode as S;
        assert_eq!(judge(S::BAD_REQUEST, &json!({ "error": "invalid_grant" })).0, Some(true));
        let (ok, say) = judge(S::UNAUTHORIZED, &json!({ "error": "invalid_client", "error_description": "Unauthorized" }));
        assert_eq!((ok, say.as_str()), (Some(false), "The provider did not accept the client ID and secret. It said: “Unauthorized”"));
        // Keycloak says unauthorized_client for a wrong secret.
        assert_eq!(judge(S::UNAUTHORIZED, &json!({ "error": "unauthorized_client" })).0, Some(false));
        assert_eq!(judge(S::UNAUTHORIZED, &json!({})).0, Some(false));
        assert_eq!(judge(S::BAD_REQUEST, &json!({ "error": "invalid_request" })).0, None);
    }

    #[test]
    fn only_known_providers_are_set_up() {
        assert_eq!(known_kind("google").ok(), Some("google"));
        assert_eq!(known_kind("other").ok(), Some("other"));
        assert!(known_kind("evil").is_err());
        assert_eq!(issuer_of("https://accounts.google.com 1234"), "https://accounts.google.com");
    }
}
