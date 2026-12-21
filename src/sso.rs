//! Company sign-in through OpenID Connect, for Google, Microsoft Entra ID, Okta, Keycloak and any other
//! provider that speaks it. The person signs in at the provider; Elmu checks what the provider signed and
//! finds or admits them by the provider's id for them, then by email.
use crate::{App, api::people, auth::{self, Admin}, crypto, error::{AppError, Result}};
use axum::{Json, extract::{Query, State}, http::{HeaderMap, HeaderValue, header}, response::{AppendHeaders, IntoResponse, Redirect, Response}};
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

/// What an admin set up. The client secret is kept sealed with Elmu's secret key.
#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub issuer: String,
    pub client_id: String,
    secret: String,
    pub label: String,
    /// People with an email at these domains may join without an invite.
    #[serde(default)] pub domains: Vec<String>,
    /// The role they join with: member or viewer.
    pub role: String,
    /// Passwords then work for admins only, who keep a way in if the provider is down.
    #[serde(default)] pub admin_passwords_only: bool,
}

pub async fn settings(app: &App) -> Result<Option<Settings>> {
    let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'sso'").fetch_optional(&app.db).await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

/// What the sign-in page needs to know, for everyone.
pub async fn public(app: &App) -> Result<Value> {
    Ok(settings(app).await?.map_or(Value::Null, |s| json!({ "label": s.label, "admin_passwords_only": s.admin_passwords_only })))
}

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
struct Pending { state: String, nonce: String, verifier: String, next: Option<String>, issuer: String, at: i64 }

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
    let Ok(Some(s)) = settings(&app).await else { return back(&app, "off") };
    let p = match provider(&app, &s.issuer, false).await {
        Ok((p, _)) => p,
        Err(e) => { tracing::warn!("company sign-in: {e}"); return back(&app, "unreachable") }
    };
    let (state, nonce, verifier) = (crypto::token(), crypto::token(), crypto::token());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let Ok(to) = reqwest::Url::parse_with_params(&p.authorization_endpoint, [
        ("response_type", "code"), ("client_id", &s.client_id), ("redirect_uri", &redirect_uri(&app)), ("scope", "openid email profile"),
        ("state", &state), ("nonce", &nonce), ("code_challenge", &challenge), ("code_challenge_method", "S256"),
    ]) else { tracing::warn!("company sign-in: the provider's sign-in address is not a URL"); return back(&app, "unreachable") };
    let pending = Pending { state, nonce, verifier, next: q.next.filter(|n| safe_next(n)), issuer: s.issuer, at: now() };
    let sealed = URL_SAFE_NO_PAD.encode(app.vault.seal(COOKIE, &serde_json::to_string(&pending).expect("plain fields")));
    (AppendHeaders([(header::SET_COOKIE, cookie(&app, &sealed, LOGIN_SECONDS))]), Redirect::to(to.as_str())).into_response()
}

// Coming back: check what the provider says, then let the person in.

#[derive(Deserialize)]
pub struct Back { code: Option<String>, state: Option<String>, error: Option<String> }

pub async fn callback(State(app): State<App>, headers: HeaderMap, Query(q): Query<Back>) -> Response {
    match finish(&app, &headers, q).await {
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

async fn finish(app: &App, headers: &HeaderMap, q: Back) -> std::result::Result<(auth::SetCookie, String), &'static str> {
    let p = pending(app, headers).ok_or("expired")?;
    if q.error.is_some() { return Err("denied"); }
    let (Some(code), Some(state)) = (q.code, q.state) else { return Err("failed") };
    if !crypto::same(state.as_bytes(), p.state.as_bytes()) { return Err("expired"); }
    let s = settings(app).await.ok().flatten().filter(|s| s.issuer == p.issuer).ok_or("off")?;
    let who = identify(app, &s, &p, &code).await.map_err(|e| { tracing::warn!("company sign-in: {e}"); "failed" })?;
    let id = admit(app, &s, &who).await?;
    auth::audit(&app.db, Some(id), "login.sso", json!({})).await;
    let session = auth::start_session(app, id).await.map_err(|_| "failed")?;
    Ok((session, p.next.unwrap_or_else(|| "/".into())))
}

/// Who signed in, as the provider vouches for them.
struct Who { subject: String, email: String, name: Option<String> }

#[derive(Deserialize)]
struct Claims {
    sub: String,
    nonce: Option<String>,
    azp: Option<String>,
    email: Option<String>,
    email_verified: Option<Value>,
    name: Option<String>,
    preferred_username: Option<String>,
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

async fn identify(app: &App, s: &Settings, p: &Pending, code: &str) -> std::result::Result<Who, String> {
    let (provider_, keys) = provider(app, &s.issuer, false).await?;
    let secret = app.vault.open("sso", &STANDARD.decode(&s.secret).map_err(|e| e.to_string())?)?;
    let redirect = redirect_uri(app);
    let mut form = vec![("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &redirect), ("code_verifier", &p.verifier)];
    let methods = &provider_.token_endpoint_auth_methods_supported;
    let req = app.http.post(&provider_.token_endpoint).timeout(Duration::from_secs(15)).header(header::ACCEPT, "application/json");
    let req = if methods.iter().any(|m| m == "client_secret_post") {
        form.extend([("client_id", s.client_id.as_str()), ("client_secret", secret.as_str())]);
        req.form(&form)
    } else {
        req.basic_auth(form_encode(&s.client_id), Some(form_encode(&secret))).form(&form)
    };
    let res = req.send().await.map_err(|e| format!("the provider's token address: {e}"))?;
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
    let email = email.or(c.preferred_username.filter(|u| auth::clean_email(u).is_ok())).ok_or("the provider sent no email address; is the email scope allowed?")?;
    Ok(Who { subject: format!("{} {}", provider_.issuer, c.sub), email, name })
}

/// Finds the person by the provider's id for them, then by email; takes up an invite; or admits them by
/// their email's domain. Anyone else is turned away.
async fn admit(app: &App, s: &Settings, who: &Who) -> std::result::Result<Uuid, &'static str> {
    let fail = |e: sqlx::Error| { tracing::error!("company sign-in: {e}"); "failed" };
    let email = auth::clean_email(&who.email).map_err(|_| "no-email")?;
    let name = who.name.as_deref().and_then(|n| auth::clean_name(n).ok());
    let mut tx = app.db.begin().await.map_err(fail)?;
    let mut found: Option<(Uuid, bool)> = sqlx::query_as("select id, disabled from users where sso_subject = $1").bind(&who.subject).fetch_optional(&mut *tx).await.map_err(fail)?;
    if found.is_none() {
        let by_email: Option<(Uuid, bool, Option<String>)> = sqlx::query_as("select id, disabled, sso_subject from users where email = $1").bind(&email).fetch_optional(&mut *tx).await.map_err(fail)?;
        if let Some((id, off, linked)) = by_email {
            // Another account at the same provider already holds this email here.
            let issuer = who.subject.rsplit_once(' ').map_or("", |(i, _)| i);
            if linked.is_some_and(|l| l.rsplit_once(' ').is_some_and(|(i, _)| i == issuer)) { return Err("taken"); }
            sqlx::query("update users set sso_subject = $2 where id = $1").bind(id).bind(&who.subject).execute(&mut *tx).await.map_err(fail)?;
            found = Some((id, off));
        }
    }
    if let Some((id, off)) = found {
        if off { return Err("turned-off"); }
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
            (s.role.clone(), vec![], None, "person.joined")
        }
    };
    let name = name.or(invite_name).unwrap_or_else(|| people::name_from_email(&email));
    sqlx::query("insert into users (id, email, name, role, sso_subject) values ($1, $2, $3, $4, $5)")
        .bind(id).bind(&email).bind(&name).bind(&role).bind(&who.subject).execute(&mut *tx).await.map_err(fail)?;
    sqlx::query("insert into source_grants (source_id, user_id) select s.id, $1 from sources s where s.id = any($2)").bind(id).bind(&sources).execute(&mut *tx).await.map_err(fail)?;
    tx.commit().await.map_err(fail)?;
    auth::audit(&app.db, Some(id), action, json!({ "through": "company sign-in", "role": role })).await;
    Ok(id)
}

// Setting it up.

pub async fn get(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    let s = settings(&app).await?;
    Ok(Json(json!({ "redirect": redirect_uri(&app), "settings": s.map(|s| json!({
        "issuer": s.issuer, "client_id": s.client_id, "label": s.label, "domains": s.domains, "role": s.role, "admin_passwords_only": s.admin_passwords_only })) })))
}

#[derive(Deserialize)]
pub struct Change { issuer: String, client_id: String, #[serde(default)] secret: String, label: String, #[serde(default)] domains: String, role: String, #[serde(default)] admin_passwords_only: bool }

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

pub async fn set(State(app): State<App>, Admin(me): Admin, Json(b): Json<Change>) -> Result<Json<Value>> {
    let issuer = b.issuer.trim().trim_end_matches('/').to_string();
    if !(issuer.starts_with("https://") || issuer.starts_with("http://")) || reqwest::Url::parse(&issuer).is_err() {
        return Err(AppError::bad("Enter the issuer as a web address, such as https://accounts.google.com."));
    }
    let client_id = b.client_id.trim();
    if client_id.is_empty() || client_id.len() > 400 { return Err(AppError::bad("Enter the client ID the provider gave you.")); }
    let label = b.label.trim();
    if label.is_empty() || label.chars().count() > 40 { return Err(AppError::bad("Enter a name for the button of up to 40 characters, such as Google.")); }
    if !matches!(b.role.as_str(), "member" | "viewer") { return Err(AppError::bad("New people join as a member or a viewer.")); }
    let domains = parse_domains(&b.domains)?;
    let old = settings(&app).await?;
    let secret = match (b.secret.trim(), &old) {
        ("", Some(o)) => o.secret.clone(),
        ("", None) => return Err(AppError::bad("Enter the client secret the provider gave you.")),
        (s, _) if s.len() > 2000 => return Err(AppError::bad("That client secret is too long.")),
        (s, _) => STANDARD.encode(app.vault.seal("sso", s)),
    };
    // Checked now, so a mistake shows here and not when someone tries to sign in.
    let p = discover(&app, &issuer).await.map_err(AppError::bad)?;
    if keyset(get_json(&app, &p.jwks_uri).await.map_err(AppError::bad)?).keys.is_empty() {
        return Err(AppError::bad(format!("{} lists no signing keys Elmu can use.", p.jwks_uri)));
    }
    let s = Settings { issuer: p.issuer.clone(), client_id: client_id.into(), secret, label: label.into(), domains, role: b.role, admin_passwords_only: b.admin_passwords_only };
    let v = serde_json::to_value(&s).map_err(AppError::internal)?;
    sqlx::query("insert into settings (key, value) values ('sso', $1) on conflict (key) do update set value = excluded.value").bind(&v).execute(&app.db).await?;
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    auth::audit(&app.db, Some(me.id), "sso.changed", json!({ "issuer": s.issuer, "domains": s.domains, "role": s.role, "admin_passwords_only": s.admin_passwords_only })).await;
    Ok(Json(json!({ "issuer": s.issuer })))
}

pub async fn remove(State(app): State<App>, Admin(me): Admin) -> Result<Json<Value>> {
    sqlx::query("delete from settings where key = 'sso'").execute(&app.db).await?;
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    auth::audit(&app.db, Some(me.id), "sso.removed", json!({})).await;
    Ok(Json(json!({})))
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
}
