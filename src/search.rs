//! Web search for the AI. An admin turns it on and picks how it searches: with the AI provider's own search,
//! which Anthropic runs on its side, or with a search service that Elmu calls itself (Brave, Tavily or a
//! SearXNG server). With a service, the AI can also read a page that a search found or that the question links
//! to. Pages are fetched only from public addresses, so a link can never reach into the network Elmu runs in.
use crate::{App, ai::Kind as AiKind, api::engines, auth::{Admin, audit}, error::{AppError, Result}, llm};
use axum::{Json, extract::State};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use regex::Regex;
use reqwest::{Client, Url, header::LOCATION, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{net::IpAddr, sync::LazyLock, time::Duration};

/// Most results kept from one search.
const HITS: usize = 8;
/// Most of a page's text handed to the AI.
const PAGE_CHARS: usize = 15_000;
/// Most of a page downloaded before it is cut.
const PAGE_BYTES: usize = 2 << 20;
const MOST_SITES: usize = 64;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Via { #[default] Provider, Brave, Tavily, Searxng }

impl Via {
    fn name(self) -> &'static str {
        match self { Self::Provider => "the AI provider", Self::Brave => "Brave Search", Self::Tavily => "Tavily", Self::Searxng => "SearXNG" }
    }
}

/// Which sites the AI may use.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sites { #[default] Any, Only, Except }

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Settings {
    #[serde(default)] pub on: bool,
    #[serde(default)] pub via: Via,
    /// A SearXNG server's address.
    #[serde(default)] pub url: String,
    /// The service's API key, sealed and in base64.
    #[serde(default, skip_serializing_if = "Option::is_none")] key: Option<String>,
    #[serde(default)] pub sites: Sites,
    #[serde(default)] pub domains: Vec<String>,
}

/// A page the AI found or read, as people see it in the answer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Found { pub title: String, pub url: String }

/// One search result, with the words the AI reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit { pub title: String, pub url: String, pub snippet: String }

/// The provider searches on its side, within these sites.
#[derive(Clone, Debug)]
pub struct Native { pub sites: Sites, pub domains: Vec<String>, /** Whether the AI may also open pages, not only search. */ pub fetch: bool }

/// A search service Elmu calls itself.
#[derive(Clone)]
pub struct Service { via: Via, url: String, key: String, pub sites: Sites, pub domains: Vec<String> }

#[derive(Clone)]
pub enum Mode { Native(Native), Service(Service) }

pub async fn load(app: &App) -> Result<Settings> {
    let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'web_search'").fetch_optional(&app.db).await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
}

/// How the AI searches with this provider, or `None` when it cannot.
pub async fn mode(app: &App, ai: AiKind) -> Result<Option<Mode>> {
    let s = load(app).await?;
    Ok(match (s.on, s.via) {
        (false, _) => None,
        (true, Via::Provider) => (ai == AiKind::Anthropic).then(|| Mode::Native(Native { sites: s.sites, domains: s.domains, fetch: true })),
        (true, _) => Some(Mode::Service(service(app, &s)?)),
    })
}

fn service(app: &App, s: &Settings) -> Result<Service> {
    let key = match &s.key {
        Some(k) => app.vault.open("web_search", &B64.decode(k).map_err(AppError::internal)?).map_err(AppError::internal)?,
        None => String::new(),
    };
    Ok(Service { via: s.via, url: s.url.clone(), key, sites: s.sites, domains: s.domains.clone() })
}

/// The settings as the AI engine page shows them, without the key.
pub async fn shown(app: &App) -> Result<Value> {
    let s = load(app).await?;
    let native = engines::open(app, None).await?.is_some_and(|e| e.provider.kind == AiKind::Anthropic);
    Ok(json!({ "on": s.on, "via": s.via, "url": s.url, "has_key": s.key.is_some(), "sites": s.sites, "domains": s.domains, "native": native }))
}

#[derive(Deserialize)]
pub struct Change { on: bool, via: Via, #[serde(default)] url: String, #[serde(default)] key: Option<String>, #[serde(default)] sites: Sites, #[serde(default)] domains: Vec<String> }

/// Saves the settings. A service is tried with a real search first, so a broken one is never saved.
pub async fn set(State(app): State<App>, Admin(u): Admin, Json(b): Json<Change>) -> Result<Json<Value>> {
    let old = load(&app).await?;
    let domains = clean_domains(&b.domains).map_err(AppError::bad)?;
    if b.sites != Sites::Any && domains.is_empty() { return Err(AppError::bad("Add at least one site, or choose Any site.")); }
    let mut next = Settings { on: b.on, via: b.via, url: String::new(), key: None, sites: b.sites, domains };
    match b.via {
        Via::Provider => {}
        Via::Searxng => next.url = clean_url(&b.url).map_err(AppError::bad)?,
        Via::Brave | Via::Tavily => {
            next.key = match b.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                Some(k) => Some(B64.encode(app.vault.seal("web_search", k))),
                None if old.via == b.via => old.key.clone(),
                None => None,
            };
            if next.on && next.key.is_none() { return Err(AppError::bad(format!("Paste the API key for {}.", b.via.name()))); }
        }
    }
    if next.on {
        if b.via == Via::Provider {
            let engine = engines::open(&app, None).await?.filter(|e| e.provider.kind == AiKind::Anthropic)
                .ok_or_else(|| AppError::bad("Your primary AI can't search the web by itself. Choose a search service instead."))?;
            // An Anthropic account can have web search switched off by its own admin, so try it once now.
            let native = Native { sites: next.sites, domains: next.domains.clone(), fetch: true };
            let ask = [llm::Msg::User("Reply with the single word: ready".into())];
            let r = llm::Request { model: &engine.model, system: "This is a connection test.", messages: &ask, web: Some(&native), ..Default::default() };
            let tried = tokio::time::timeout(Duration::from_secs(120), llm::stream(&app.http, &engine.provider, &r, |_| {})).await;
            match tried {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => return Err(AppError::bad(format!("Anthropic turned down web search: {} An admin of your Anthropic account may need to allow web search in the Claude Console.", e.1.trim_end_matches('.').to_string() + "."))),
                Err(_) => return Err(AppError::bad("The test of web search took too long. Try again.")),
            }
        } else {
            let svc = service(&app, &next)?;
            search(&app.http, &svc, "weather today").await.map_err(|e| AppError::bad(format!("Elmu could not search with {}: {e}", b.via.name())))?;
        }
    }
    sqlx::query("insert into settings (key, value) values ('web_search', $1) on conflict (key) do update set value = excluded.value")
        .bind(serde_json::to_value(&next).map_err(AppError::internal)?).execute(&app.db).await?;
    audit(&app.db, Some(u.id), "web_search.changed", json!({ "on": next.on, "via": next.via, "url": next.url, "sites": next.sites, "domains": next.domains })).await;
    Ok(Json(shown(&app).await?))
}

/// Plain host names, such as `example.com`. Each also covers its subdomains.
fn clean_domains(list: &[String]) -> std::result::Result<Vec<String>, String> {
    let mut out: Vec<String> = vec![];
    for d in list.iter().flat_map(|d| d.split([',', ' ', '\n'])) {
        let d = d.trim().to_lowercase();
        let d = d.trim_start_matches("https://").trim_start_matches("http://");
        let d = d.split('/').next().unwrap_or("").trim_start_matches("www.").trim_end_matches('.');
        if d.is_empty() { continue; }
        let ok = d.contains('.') && d.len() <= 253 && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && d.parse::<IpAddr>().is_err();
        if !ok { return Err(format!("“{d}” is not a site name. Write sites like example.com.")); }
        if !out.iter().any(|o| o == d) { out.push(d.into()); }
    }
    if out.len() > MOST_SITES { return Err(format!("List up to {MOST_SITES} sites.")); }
    Ok(out)
}

fn clean_url(u: &str) -> std::result::Result<String, String> {
    let u = u.trim().trim_end_matches('/');
    let p = Url::parse(u).map_err(|_| "Enter the SearXNG server's address, such as http://searxng:8080.".to_string())?;
    if !matches!(p.scheme(), "http" | "https") || p.host_str().is_none() { return Err("The SearXNG address must start with http:// or https://.".into()); }
    Ok(u.into())
}

/// Whether the admin allows this address.
pub fn allowed(sites: Sites, domains: &[String], url: &str) -> bool {
    let Some(host) = Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_end_matches('.').to_lowercase())) else { return false };
    let listed = domains.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")));
    match sites { Sites::Any => true, Sites::Only => listed, Sites::Except => !listed }
}

/// Searches with the service and returns up to eight results on sites the admin allows.
pub async fn search(http: &Client, svc: &Service, query: &str) -> std::result::Result<Vec<Hit>, String> {
    let query: String = query.trim().chars().take(400).collect();
    if query.is_empty() { return Err("there was nothing to search for".into()); }
    let narrowed = match svc.sites {
        Sites::Only if svc.via != Via::Tavily => format!("{query} ({})", svc.domains.iter().map(|d| format!("site:{d}")).collect::<Vec<_>>().join(" OR ")),
        _ => query.clone(),
    };
    let (only, except) = match svc.sites { Sites::Only => (svc.domains.clone(), vec![]), Sites::Except => (vec![], svc.domains.clone()), Sites::Any => (vec![], vec![]) };
    let q = match svc.via {
        Via::Brave => http.get("https://api.search.brave.com/res/v1/web/search").query(&[("q", narrowed.as_str()), ("count", "10")])
            .header("x-subscription-token", &svc.key).header("accept", "application/json"),
        Via::Tavily => http.post("https://api.tavily.com/search").bearer_auth(&svc.key)
            .json(&json!({ "query": narrowed, "max_results": HITS, "include_domains": only, "exclude_domains": except })),
        Via::Searxng => http.get(format!("{}/search", svc.url)).query(&[("q", narrowed.as_str()), ("format", "json")]),
        Via::Provider => return Err("the AI provider searches by itself".into()),
    };
    let res = q.timeout(Duration::from_secs(20)).send().await.map_err(|_| "the search service did not answer".to_string())?;
    let code = res.status().as_u16();
    match code {
        200..=299 => {}
        401 => return Err("the API key was not accepted".into()),
        403 if svc.via == Via::Searxng => return Err("the server does not give results as JSON; add json under search.formats in its settings".into()),
        403 => return Err("the API key was not accepted".into()),
        429 | 432 | 433 => return Err("it is busy, or this key has used up its searches".into()),
        _ => return Err(format!("it answered with an error ({code})")),
    }
    let v: Value = res.json().await.map_err(|_| "its answer could not be read".to_string())?;
    Ok(hits(svc.via, &v).into_iter().filter(|h| allowed(svc.sites, &svc.domains, &h.url)).take(HITS).collect())
}

fn hits(via: Via, v: &Value) -> Vec<Hit> {
    let (list, words) = match via { Via::Brave => (&v["web"]["results"], "description"), _ => (&v["results"], "content") };
    list.as_array().into_iter().flatten().filter_map(|r| {
        let url = r["url"].as_str()?.trim();
        if !(url.starts_with("https://") || url.starts_with("http://")) { return None; }
        let snippet = plain(&strip_tags(r[words].as_str().unwrap_or("")));
        Some(Hit { title: cut(&plain(&strip_tags(r["title"].as_str().unwrap_or(url))), 200), url: url.into(), snippet: cut(&snippet, 400) })
    }).collect()
}

/// A page's text, with its title.
#[derive(Debug)]
pub struct Page { pub url: String, pub title: String, pub text: String }

/// Reads a page from the public internet. Every hop of a redirect is checked again.
pub async fn read_page(url: &str, sites: Sites, domains: &[String]) -> std::result::Result<Page, String> {
    let mut u = Url::parse(url.trim()).map_err(|_| "That is not a web address.".to_string())?;
    for _ in 0..4 {
        if !matches!(u.scheme(), "http" | "https") { return Err("Only http and https pages can be read.".into()); }
        if !u.username().is_empty() || u.password().is_some() { return Err("Addresses with a user name or password cannot be read.".into()); }
        let host = u.host_str().ok_or("That address has no site in it.")?.trim_matches(['[', ']']).to_string();
        if !allowed(sites, domains, u.as_str()) { return Err("The admin has not allowed that site.".into()); }
        let port = u.port_or_known_default().unwrap_or(443);
        if port != 80 && port != 443 { return Err("Only pages on the usual web ports can be read.".into()); }
        let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), port)).await.map_err(|_| "That site could not be found.".to_string())?.collect();
        let Some(addr) = addrs.first().copied() else { return Err("That site could not be found.".into()) };
        if addrs.iter().any(|a| !public(a.ip())) { return Err("That address is not on the public internet, so Elmu will not read it.".into()); }
        // The checked address is used for the request itself, so the name cannot point elsewhere in between.
        let client = Client::builder().redirect(Policy::none()).timeout(Duration::from_secs(20)).resolve(&host, addr)
            .user_agent("Mozilla/5.0 (compatible; Elmu; self-hosted)").build().map_err(|_| "Elmu could not open that page.".to_string())?;
        let mut res = client.get(u.clone()).header("accept", "text/html, text/plain;q=0.9, */*;q=0.1").send().await.map_err(|_| "The page did not answer.".to_string())?;
        if res.status().is_redirection() {
            let to = res.headers().get(LOCATION).and_then(|l| l.to_str().ok()).ok_or("The page redirected without saying where.")?;
            u = u.join(to).map_err(|_| "The page redirected to an address that is not valid.".to_string())?;
            continue;
        }
        if !res.status().is_success() { return Err(format!("The page answered with an error ({}).", res.status().as_u16())); }
        let kind = res.headers().get("content-type").and_then(|c| c.to_str().ok()).unwrap_or("text/html").to_lowercase();
        let html = kind.contains("html");
        if !html && !kind.starts_with("text/plain") { return Err("That page is not text Elmu can read, such as a file or a picture.".into()); }
        let mut body: Vec<u8> = vec![];
        while let Some(chunk) = res.chunk().await.map_err(|_| "The page stopped part way.".to_string())? {
            body.extend_from_slice(&chunk);
            if body.len() > PAGE_BYTES { body.truncate(PAGE_BYTES); break; }
        }
        let raw = String::from_utf8_lossy(&body);
        let (title, text) = if html { html_text(&raw) } else { (String::new(), raw.trim().to_string()) };
        return Ok(Page { url: u.to_string(), title: if title.is_empty() { host } else { cut(&title, 200) }, text: cut(&text, PAGE_CHARS) });
    }
    Err("That page redirected too many times.".into())
}

/// Whether an address is on the public internet, not in a private, local or reserved range.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_broadcast() || v.is_documentation() || v.is_unspecified() || v.is_multicast()
                || o[0] == 0 || (o[0] == 100 && (o[1] & 0xc0) == 64) || (o[0] == 192 && o[1] == 0 && o[2] == 0) || (o[0] == 198 && (o[1] & 0xfe) == 18) || o[0] >= 240)
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() { return public(IpAddr::V4(m)); }
            let s = v.segments();
            !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8) || (s[0] == 0x64 && s[1] == 0xff9b) || s[0] == 0x2002 || (s[0] == 0x2001 && s[1] == 0))
        }
    }
}

static DROP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<!--.*?-->|<head\b.*?</head\s*>|<script\b.*?</script\s*>|<style\b.*?</style\s*>|<noscript\b.*?</noscript\s*>|<svg\b.*?</svg\s*>|<template\b.*?</template\s*>|<nav\b.*?</nav\s*>|<footer\b.*?</footer\s*>").unwrap());
static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<(br|p|li|tr|h[1-6]|/p|/div|/li|/tr|/h[1-6]|/section|/article|/table|/ul|/ol|/blockquote)\b[^>]*>").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title\s*>").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[a-zA-Z]{2,8});").unwrap());

/// A web page's title and readable text.
fn html_text(html: &str) -> (String, String) {
    let title = TITLE.captures(html).map(|c| plain(&decode(&c[1]))).unwrap_or_default();
    let body = DROP.replace_all(html, " ");
    let body = BREAK.replace_all(&body, "\n");
    let body = decode(&TAG.replace_all(&body, " "));
    let mut text = String::new();
    for line in body.lines().map(plain).filter(|l| !l.is_empty()) { text.push_str(&line); text.push('\n'); }
    (title, text.trim_end().to_string())
}

fn strip_tags(s: &str) -> String { decode(&TAG.replace_all(s, "")) }

fn decode(s: &str) -> String {
    ENTITY.replace_all(s, |c: &regex::Captures| {
        let e = &c[1];
        let n = if let Some(h) = e.strip_prefix("#x").or_else(|| e.strip_prefix("#X")) { u32::from_str_radix(h, 16).ok() } else if let Some(d) = e.strip_prefix('#') { d.parse().ok() } else { None };
        if let Some(ch) = n.and_then(char::from_u32) { return ch.to_string(); }
        match e { "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", "nbsp" => " ", "ndash" => "–", "mdash" => "—", "hellip" => "…", "rsquo" => "’", "lsquo" => "‘", "rdquo" => "”", "ldquo" => "“", _ => return c[0].to_string() }.into()
    }).into_owned()
}

/// One line with single spaces.
fn plain(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

fn cut(s: &str, most: usize) -> String {
    if s.chars().count() <= most { return s.into(); }
    let mut t: String = s.chars().take(most).collect();
    t.push('…');
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_can_be_read() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.9", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:10.0.0.1", "64:ff9b::a00:1"] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "1.1.1.1", "2606:4700:4700::1111"] { assert!(public(ip.parse().unwrap()), "{ip}"); }
    }

    #[tokio::test]
    async fn private_and_odd_addresses_are_refused_before_any_request() {
        for u in ["http://127.0.0.1/", "http://localhost/admin", "http://[::1]/", "http://10.0.0.5/x", "file:///etc/passwd", "http://user:pw@example.com/", "http://example.com:8080/"] {
            assert!(read_page(u, Sites::Any, &[]).await.is_err(), "{u}");
        }
        assert_eq!(read_page("https://example.com/", Sites::Only, &["docs.rs".into()]).await.unwrap_err(), "The admin has not allowed that site.");
    }

    #[test]
    fn sites_cover_their_subdomains() {
        let d = vec!["example.com".to_string()];
        assert!(allowed(Sites::Only, &d, "https://news.example.com/a"));
        assert!(allowed(Sites::Only, &d, "https://example.com"));
        assert!(!allowed(Sites::Only, &d, "https://badexample.com"));
        assert!(!allowed(Sites::Except, &d, "https://www.example.com/x"));
        assert!(allowed(Sites::Any, &d, "https://other.org"));
        assert!(!allowed(Sites::Any, &d, "not a url"));
    }

    #[test]
    fn site_names_are_tidied() {
        assert_eq!(clean_domains(&["https://www.Example.com/path, docs.rs".into(), "example.com".into()]).unwrap(), vec!["example.com", "docs.rs"]);
        assert!(clean_domains(&["localhost".into()]).is_err());
        assert!(clean_domains(&["10.0.0.1".into()]).is_err());
    }

    #[test]
    fn pages_become_plain_text() {
        let (t, text) = html_text("<html><head><title>Rates &amp; fees</title><style>p{}</style></head><body><nav>Menu</nav><h1>Today</h1><p>USD&nbsp;is <b>16,200</b> IDR.</p><script>alert(1)</script><p>Updated &#8212; daily</p></body></html>");
        assert_eq!(t, "Rates & fees");
        assert_eq!(text, "Today\nUSD is 16,200 IDR.\nUpdated — daily");
    }

    #[test]
    fn each_service_answer_is_read() {
        let brave = json!({ "web": { "results": [{ "title": "A <strong>rate</strong>", "url": "https://a.com/x", "description": "The <strong>USD</strong> rate" }, { "title": "bad", "url": "ftp://x" }] } });
        assert_eq!(hits(Via::Brave, &brave), vec![Hit { title: "A rate".into(), url: "https://a.com/x".into(), snippet: "The USD rate".into() }]);
        let searx = json!({ "results": [{ "title": "B", "url": "https://b.org", "content": "words" }] });
        assert_eq!(hits(Via::Searxng, &searx)[0].snippet, "words");
        assert_eq!(hits(Via::Tavily, &searx)[0].title, "B");
    }
}
