//! Chat widgets on other websites: their settings, the visitors who use them, and the guard rails that
//! keep a public assistant from being misused.
//!
//! A widget is a small page of Elmu's own, shown in a frame on the host site. The browser only draws that
//! frame on the sites the admin allowed (frame-ancestors), the frame tells Elmu where it sits, and every
//! visitor gets a short-lived session with limits on how much they may ask.
use crate::{App, auth, crypto, error::{AppError, Result}};
use axum::{extract::FromRequestParts, http::{StatusCode, request::Parts}};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{collections::{HashMap, HashSet}, net::SocketAddr, sync::{Arc, Mutex}, time::{Duration, Instant}};
use uuid::Uuid;

pub mod public;

/// How the widget looks on the host site.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Look {
    pub color: String,
    /// rounded, soft or square corners.
    pub shape: String,
    /// right or left bottom corner.
    pub position: String,
    /// light, dark or auto, which follows the visitor's device.
    pub theme: String,
    pub title: String,
    pub subtitle: String,
    pub greeting: String,
    pub placeholder: String,
    /// Questions a visitor can start with in one click.
    pub starters: Vec<String>,
    /// icon, or label for a button with words.
    pub launcher: String,
    pub label: String,
    /// A small PNG, JPEG or WebP, as a data: URL.
    pub logo: String,
    pub branding: bool,
}
impl Default for Look {
    fn default() -> Self {
        Self { color: "#4f1787".into(), shape: "rounded".into(), position: "right".into(), theme: "light".into(),
            title: "Ask us".into(), subtitle: "An AI assistant that answers in seconds".into(), greeting: "Hi! How can I help you today?".into(),
            placeholder: "Ask a question…".into(), starters: vec![], launcher: "icon".into(), label: "Ask us".into(), logo: String::new(), branding: true }
    }
}

fn one_of(v: &str, all: &[&str], what: &str) -> Result<String> {
    if all.contains(&v) { Ok(v.into()) } else { Err(AppError::bad(format!("Choose a {what}: {}.", all.join(", ")))) }
}
/// Text shown to visitors: one line unless `lines`, no control characters, at most `n` characters.
pub fn plain(s: &str, n: usize, lines: bool) -> String {
    s.chars().filter(|c| !c.is_control() || (lines && *c == '\n')).take(n).collect::<String>().trim().to_string()
}

impl Look {
    pub fn clean(self) -> Result<Self> {
        let color = self.color.trim().to_lowercase();
        if !(color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())) {
            return Err(AppError::bad("Give the colour as a hex code, such as #5b2bd9."));
        }
        if self.starters.len() > 4 { return Err(AppError::bad("Give up to four starting questions.")); }
        let title = plain(&self.title, 40, false);
        if title.is_empty() { return Err(AppError::bad("Give the widget a title, such as Ask us.")); }
        Ok(Self {
            color, title,
            shape: one_of(&self.shape, &["rounded", "soft", "square"], "shape")?,
            position: one_of(&self.position, &["right", "left"], "position")?,
            theme: one_of(&self.theme, &["light", "dark", "auto"], "theme")?,
            launcher: one_of(&self.launcher, &["icon", "label"], "button style")?,
            subtitle: plain(&self.subtitle, 80, false),
            greeting: plain(&self.greeting, 600, true),
            placeholder: plain(&self.placeholder, 60, false),
            label: plain(&self.label, 24, false),
            starters: self.starters.iter().map(|s| plain(s, 80, false)).filter(|s| !s.is_empty()).collect(),
            logo: crate::api::sources::clean_logo(&self.logo)?,
            branding: self.branding,
        })
    }
}

/// How the assistant sounds: a style, and anything the admin wants to add.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Tone { pub style: String, pub notes: String }
impl Default for Tone { fn default() -> Self { Self { style: "friendly".into(), notes: String::new() } } }
impl Tone {
    pub fn clean(self) -> Result<Self> {
        Ok(Self { style: one_of(&self.style, &["friendly", "professional", "concise", "playful"], "tone")?, notes: plain(&self.notes, 600, true) })
    }
    pub fn describe(&self) -> String {
        let style = match self.style.as_str() {
            "professional" => "Polite, calm and professional. Clear and precise, with no slang or emoji.",
            "concise" => "Brief and direct. Answer in as few words as will do, without small talk.",
            "playful" => "Light and upbeat, with a little personality. Still clear and accurate, with at most one emoji.",
            _ => "Warm and friendly, like a helpful person at the front desk. Plain words, no jargon.",
        };
        if self.notes.trim().is_empty() { style.into() } else { format!("{style}\n{}", self.notes.trim()) }
    }
}

/// How much one visitor, and the widget as a whole, may ask.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Limits { pub per_visitor_hour: u32, pub per_day: u32, pub max_chars: u32 }
impl Default for Limits { fn default() -> Self { Self { per_visitor_hour: 20, per_day: 500, max_chars: 1000 } } }
impl Limits {
    pub fn clean(self) -> Self {
        Self { per_visitor_hour: self.per_visitor_hour.clamp(1, 200), per_day: self.per_day.clamp(1, 100_000), max_chars: self.max_chars.clamp(100, 4000) }
    }
}

/// A site the widget may appear on, written the way browsers name origins: https://example.com,
/// or https://*.example.com for every subdomain. Plain http only for a computer of one's own while testing.
pub fn clean_origin(raw: &str) -> std::result::Result<String, String> {
    let s = raw.trim().trim_end_matches('/').to_lowercase();
    if s.is_empty() { return Err("Give a website address.".into()); }
    let (scheme, rest) = if let Some(r) = s.strip_prefix("https://") { ("https", r) } else if let Some(r) = s.strip_prefix("http://") { ("http", r) } else { ("https", s.as_str()) };
    if rest.contains(['/', '?', '#', '@', ' ', '\\']) { return Err(format!("“{}” should be only the site's address, such as https://example.com, without a page.", raw.trim())); }
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) && p.len() <= 5 => (h, format!(":{p}")),
        Some(_) => return Err(format!("“{}” has a port that is not a number.", raw.trim())),
        None => (rest, String::new()),
    };
    let bare = host.strip_prefix("*.").unwrap_or(host);
    let ok = !bare.is_empty() && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && !bare.starts_with(['.', '-']) && !bare.ends_with(['.', '-']) && !bare.contains("..") && !bare.contains('*');
    if !ok { return Err(format!("“{}” is not a website address.", raw.trim())); }
    let local = bare == "localhost" || bare == "127.0.0.1" || bare.ends_with(".localhost") || bare.ends_with(".test");
    if !bare.contains('.') && !local { return Err(format!("“{}” is not a full website address.", raw.trim())); }
    if host.starts_with("*.") && (bare.split('.').count() < 2 || shared_suffix(bare)) { return Err(format!("“{}” covers other people's sites too. Name your own, such as *.example.com.", raw.trim())); }
    if scheme == "http" && !local { return Err(format!("Use https:// for {}. Plain http works only for localhost while testing.", raw.trim())); }
    Ok(format!("{scheme}://{host}{port}"))
}

/// Endings under which anyone can have a site of their own, such as co.uk or vercel.app. A wildcard
/// over one of them would let strangers' sites show the widget.
fn shared_suffix(host: &str) -> bool {
    const HOSTED: &[&str] = &["vercel.app", "netlify.app", "github.io", "gitlab.io", "pages.dev", "workers.dev", "herokuapp.com", "web.app", "firebaseapp.com",
        "azurewebsites.net", "azurestaticapps.net", "cloudfront.net", "amplifyapp.com", "onrender.com", "fly.dev", "railway.app", "glitch.me", "replit.app", "repl.co",
        "blogspot.com", "wordpress.com", "wpengine.com", "myshopify.com", "wixsite.com", "squarespace.com", "webflow.io", "framer.app", "framer.website", "carrd.co",
        "ngrok.io", "ngrok-free.app", "trycloudflare.com", "s3.amazonaws.com", "appspot.com", "cloudfunctions.net", "run.app", "surge.sh", "neocities.org", "notion.site"];
    const SECOND: &[&str] = &["co", "com", "net", "org", "ac", "gov", "edu", "or", "ne", "go", "web", "my", "biz", "sch", "mil", "nom", "ltd", "plc", "gob", "gen", "info"];
    if HOSTED.contains(&host) { return true; }
    let labels: Vec<&str> = host.split('.').collect();
    // Country endings with a shared second level, such as co.uk, com.au or co.id.
    labels.len() == 2 && labels[1].len() == 2 && SECOND.contains(&labels[0])
}

pub fn clean_origins(list: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    for o in list.iter().filter(|o| !o.trim().is_empty()) {
        let c = clean_origin(o).map_err(AppError::bad)?;
        if !out.contains(&c) { out.push(c); }
    }
    if out.len() > 20 { return Err(AppError::bad("Allow up to 20 sites.")); }
    Ok(out)
}

/// Whether a page at `origin` may show the widget. A wildcard covers subdomains, not the site itself.
pub fn origin_allowed(allowed: &[String], origin: &str) -> bool {
    let origin = origin.trim().trim_end_matches('/').to_lowercase();
    allowed.iter().any(|a| {
        if *a == origin { return true; }
        let Some((scheme, rest)) = a.split_once("://*.") else { return false };
        let Some((os, ohost)) = origin.split_once("://") else { return false };
        // The port, if any, must match too, so it is part of the suffix.
        os == scheme && ohost.len() > rest.len() + 1 && ohost.ends_with(&format!(".{rest}"))
    })
}

/// Who a verified visitor is, as the host site vouched for them.
#[derive(Debug, PartialEq)]
pub struct Person { pub id: String, pub name: Option<String> }

/// Checks a token the host site signed for a visitor: a JWT with HS256, an id in `sub` and an expiry in `exp`.
/// Only HS256 is accepted, so a token cannot choose a weaker way to be checked.
pub fn verify_visitor(token: &str, secret: &str, now: i64) -> std::result::Result<Person, &'static str> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    let [h, p, sig] = parts.as_slice() else { return Err("The visitor token is not a JWT.") };
    let decode = |s: &str| URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).map_err(|_| "The visitor token is not valid base64url.");
    let header: serde_json::Value = serde_json::from_slice(&decode(h)?).map_err(|_| "The visitor token's header is not JSON.")?;
    if header["alg"] != "HS256" { return Err("The visitor token must be signed with HS256."); }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| "The secret is not usable.")?;
    mac.update(format!("{h}.{p}").as_bytes());
    mac.verify_slice(&decode(sig)?).map_err(|_| "The visitor token's signature does not match this widget's secret.")?;
    let claims: serde_json::Value = serde_json::from_slice(&decode(p)?).map_err(|_| "The visitor token's claims are not JSON.")?;
    let exp = claims["exp"].as_i64().ok_or("The visitor token needs an expiry (exp).")?;
    if exp <= now { return Err("The visitor token has expired. Make a new one for each page view."); }
    // A token is made for each page view, so a short life is enough, and a copied one is soon useless.
    if exp > now + 86400 { return Err("The visitor token must expire within a day. An hour is plenty."); }
    let id = match &claims["sub"] { serde_json::Value::String(s) => s.trim().to_string(), serde_json::Value::Number(n) => n.to_string(), _ => String::new() };
    if id.is_empty() || id.len() > 200 { return Err("The visitor token needs the visitor's id in sub."); }
    let name = claims["name"].as_str().map(|n| plain(n, 80, false)).filter(|n| !n.is_empty());
    Ok(Person { id, name })
}

/// One visitor's time with a widget. Kept in memory: after a restart the widget simply starts a new one.
#[derive(Clone)]
pub struct Session { pub embed: Uuid, pub visitor: Vec<u8>, pub person: Option<String>, pub name: Option<String>, pub preview: bool, pub ip: String, until: Instant }

const SESSION_HOURS: u64 = 12;
const MAX_SESSIONS: usize = 200_000;

/// Visitors' sessions, how often each one asked, and who is waiting for an answer.
#[derive(Default)]
pub struct Visitors {
    sessions: Mutex<HashMap<Vec<u8>, Session>>,
    hits: Mutex<HashMap<String, Vec<Instant>>>,
    busy: Arc<Mutex<HashSet<Vec<u8>>>>,
    swept: Mutex<Option<Instant>>,
}
/// The longest window a limit counts over.
const LONGEST: Duration = Duration::from_secs(86400);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

impl Visitors {
    pub fn open(&self, embed: Uuid, visitor: Vec<u8>, person: Option<Person>, preview: bool, ip: &str) -> String {
        self.sweep();
        let token = crypto::token();
        let now = Instant::now();
        let mut s = lock(&self.sessions);
        // Full of live sessions: the one closest to its end goes.
        if s.len() >= MAX_SESSIONS && let Some(k) = s.iter().min_by_key(|(_, v)| v.until).map(|(k, _)| k.clone()) { s.remove(&k); }
        let (person, name) = person.map(|p| (Some(p.id), p.name)).unwrap_or_default();
        s.insert(crypto::digest(&token), Session { embed, visitor, person, name, preview, ip: ip.into(), until: now + Duration::from_secs(SESSION_HOURS * 3600) });
        token
    }
    pub fn get(&self, token: &str) -> Option<Session> {
        let mut s = lock(&self.sessions);
        let key = crypto::digest(token);
        match s.get(&key) {
            Some(v) if v.until > Instant::now() => Some(v.clone()),
            Some(_) => { s.remove(&key); None }
            None => None,
        }
    }
    /// A session the widget kept from earlier on this page, if it is still good for this widget and visitor.
    pub fn reuse(&self, token: &str, embed: Uuid, visitor: &[u8], person: &Option<Person>) -> bool {
        self.get(token).is_some_and(|s| s.embed == embed && s.visitor == visitor && s.person == person.as_ref().map(|p| p.id.clone()) && !s.preview)
    }
    /// Drops ended sessions and old counts, at most once a minute.
    fn sweep(&self) {
        let now = Instant::now();
        {
            let mut last = lock(&self.swept);
            if last.is_some_and(|t| now - t < Duration::from_secs(60)) { return; }
            *last = Some(now);
        }
        lock(&self.sessions).retain(|_, v| v.until > now);
        lock(&self.hits).retain(|_, v| v.last().is_some_and(|t| now - *t < LONGEST));
    }

    /// Ends every session of a widget, such as when it is turned off or removed.
    pub fn end(&self, embed: Uuid) { lock(&self.sessions).retain(|_, v| v.embed != embed); }

    /// Counts one try against `key`, refused once `most` were made within `window`.
    pub fn allow(&self, key: &str, most: u32, window: Duration) -> bool {
        self.sweep();
        let now = Instant::now();
        let mut h = lock(&self.hits);
        let list = h.entry(key.into()).or_default();
        list.retain(|t| now - *t < window);
        if list.len() as u32 >= most { return false; }
        list.push(now);
        true
    }

    /// Lets one answer run per visitor; the guard frees them when it ends.
    pub fn start(&self, visitor: &[u8]) -> Option<Busy> {
        let mut b = lock(&self.busy);
        if !b.insert(visitor.to_vec()) { return None; }
        Some(Busy(self.busy.clone(), visitor.to_vec()))
    }
}
/// Held while a visitor's answer runs; it can outlive the request that started it.
pub struct Busy(Arc<Mutex<HashSet<Vec<u8>>>>, Vec<u8>);
impl Drop for Busy { fn drop(&mut self) { lock(&self.0).remove(&self.1); } }

/// Where a request came from. Behind a reverse proxy set ELMU_TRUST_PROXY=1, so the address the proxy
/// saw is used; otherwise a visitor could claim any address in a header.
pub struct ClientIp(pub String);

/// Whether ELMU_TRUST_PROXY says Elmu runs behind a reverse proxy.
pub fn behind_proxy() -> bool {
    static TRUST: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("ELMU_TRUST_PROXY").is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes")));
    *TRUST
}

impl FromRequestParts<App> for ClientIp {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &App) -> Result<Self> {
        let forwarded = behind_proxy().then(|| parts.headers.get_all("x-forwarded-for").iter().next_back().and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit(',').next()).map(|v| v.trim().to_string())).flatten();
        let peer = parts.extensions.get::<axum::extract::ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_string());
        let ip = forwarded.filter(|v| !v.is_empty()).or(peer).unwrap_or_else(|| "unknown".into());
        Ok(Self(network(&ip)))
    }
}

/// An address as limits count it. One IPv6 connection usually has a whole /64 to pick from, so that is one visitor.
fn network(ip: &str) -> String {
    match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) if v6.to_ipv4_mapped().is_none() => { let s = v6.segments(); format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3]) }
        Ok(std::net::IpAddr::V6(v6)) => v6.to_ipv4_mapped().map(|v| v.to_string()).unwrap_or_default(),
        _ => ip.to_string(),
    }
}

pub fn too_many(m: &str) -> AppError { AppError(StatusCode::TOO_MANY_REQUESTS, m.into()) }

/// A new widget's public id.
pub fn new_key() -> String { format!("w_{}", &crypto::token()[..20]) }

/// The secret a host site signs visitor tokens with.
pub fn open_secret(app: &App, id: Uuid, sealed: &[u8]) -> Result<String> { app.vault.open(&format!("embed:{id}"), sealed).map_err(AppError::internal) }
pub fn seal_secret(app: &App, id: Uuid, secret: &str) -> Vec<u8> { app.vault.seal(&format!("embed:{id}"), secret) }

pub async fn audit(app: &App, user: Option<Uuid>, action: &str, detail: serde_json::Value) { auth::audit(&app.db, user, action, detail).await }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wildcards_over_shared_endings_are_refused() {
        for o in ["*.co.uk", "*.vercel.app", "*.github.io", "*.com.au"] { assert!(clean_origin(o).is_err(), "{o}"); }
        for o in ["*.shop.co.uk", "*.myapp.vercel.app", "*.example.com"] { assert!(clean_origin(o).is_ok(), "{o}"); }
    }
    #[test]
    fn ipv6_counts_by_its_network() {
        assert_eq!(network("2001:db8:1:2:aaaa::1"), network("2001:db8:1:2:bbbb::9"));
        assert_ne!(network("2001:db8:1:2::1"), network("2001:db8:1:3::1"));
        assert_eq!(network("::ffff:10.0.0.7"), "10.0.0.7");
        assert_eq!(network("10.0.0.7"), "10.0.0.7");
    }

    #[test]
    fn sites_are_written_the_way_browsers_name_them() {
        assert_eq!(clean_origin("Example.com/").unwrap(), "https://example.com");
        assert_eq!(clean_origin("https://shop.example.com:8443").unwrap(), "https://shop.example.com:8443");
        assert_eq!(clean_origin("*.example.com").unwrap(), "https://*.example.com");
        assert_eq!(clean_origin("http://localhost:5173").unwrap(), "http://localhost:5173");
        for bad in ["http://example.com", "https://example.com/help", "example", "*.com", "https://ex ample.com", "https://*.*.example.com", "https://user@example.com", "javascript:alert(1)"] {
            assert!(clean_origin(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_allowed_sites_match() {
        let allowed = vec!["https://example.com".to_string(), "https://*.shop.io".to_string()];
        assert!(origin_allowed(&allowed, "https://example.com"));
        assert!(origin_allowed(&allowed, "https://eu.shop.io"));
        assert!(!origin_allowed(&allowed, "https://shop.io"), "a wildcard covers subdomains only");
        assert!(!origin_allowed(&allowed, "https://evilshop.io"));
        assert!(!origin_allowed(&allowed, "https://example.com.evil.net"));
        assert!(!origin_allowed(&allowed, "http://example.com"));
        assert!(!origin_allowed(&allowed, "https://eu.shop.io:444"));
    }

    fn sign(header: &str, claims: &str, secret: &str) -> String {
        let (h, p) = (URL_SAFE_NO_PAD.encode(header), URL_SAFE_NO_PAD.encode(claims));
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{h}.{p}").as_bytes());
        format!("{h}.{p}.{}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
    }

    #[test]
    fn visitor_tokens_must_be_signed_current_and_hs256() {
        let now = 1_800_000_000;
        let good = sign(r#"{"alg":"HS256","typ":"JWT"}"#, &format!(r#"{{"sub":"cust_42","name":"Ayu","exp":{}}}"#, now + 600), "s3cret");
        assert_eq!(verify_visitor(&good, "s3cret", now), Ok(Person { id: "cust_42".into(), name: Some("Ayu".into()) }));
        assert!(verify_visitor(&good, "other", now).is_err(), "wrong secret");
        assert!(verify_visitor(&good, "s3cret", now + 601).is_err(), "expired");
        let none = format!("{}.{}.", URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#), URL_SAFE_NO_PAD.encode(format!(r#"{{"sub":"x","exp":{}}}"#, now + 60)));
        assert!(verify_visitor(&none, "s3cret", now).is_err(), "alg none is refused");
        let long = sign(r#"{"alg":"HS256"}"#, &format!(r#"{{"sub":"x","exp":{}}}"#, now + 30 * 86400), "s3cret");
        assert!(verify_visitor(&long, "s3cret", now).is_err(), "tokens must be short-lived");
        let no_sub = sign(r#"{"alg":"HS256"}"#, &format!(r#"{{"exp":{}}}"#, now + 60), "s3cret");
        assert!(verify_visitor(&no_sub, "s3cret", now).is_err());
        let number = sign(r#"{"alg":"HS256"}"#, &format!(r#"{{"sub":42,"exp":{}}}"#, now + 60), "s3cret");
        assert_eq!(verify_visitor(&number, "s3cret", now).unwrap().id, "42");
    }

    #[test]
    fn limits_count_within_their_window() {
        let v = Visitors::default();
        for _ in 0..3 { assert!(v.allow("a", 3, Duration::from_secs(60))); }
        assert!(!v.allow("a", 3, Duration::from_secs(60)));
        assert!(v.allow("b", 3, Duration::from_secs(60)));
        let busy = v.start(b"x").unwrap();
        assert!(v.start(b"x").is_none(), "one answer at a time");
        drop(busy);
        assert!(v.start(b"x").is_some());
    }

    #[test]
    fn looks_are_checked() {
        assert!(Look::default().clean().is_ok());
        assert!(Look { color: "red".into(), ..Look::default() }.clean().is_err());
        assert!(Look { shape: "blob".into(), ..Look::default() }.clean().is_err());
        assert!(Look { title: " ".into(), ..Look::default() }.clean().is_err());
        assert!(Look { logo: "data:image/svg+xml;base64,PHN2Zz4=".into(), ..Look::default() }.clean().is_err(), "no SVG, it can carry script");
        let l = Look { greeting: "Hi\u{7}\nthere".into(), title: "x".repeat(99), ..Look::default() }.clean().unwrap();
        assert_eq!(l.greeting, "Hi\nthere");
        assert_eq!(l.title.chars().count(), 40);
    }
}
