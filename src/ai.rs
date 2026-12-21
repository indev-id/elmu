//! One small interface over the AI providers: list models, send a message, retry when it can help.
use crate::error::{AppError, Result};
use reqwest::{Client, RequestBuilder, Response, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Anthropic, Openai, Ollama, Compatible }

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self { Self::Anthropic => "anthropic", Self::Openai => "openai", Self::Ollama => "ollama", Self::Compatible => "compatible" }
    }
    pub fn parse(s: &str) -> Result<Self> {
        serde_json::from_value(s.into()).map_err(|_| AppError::internal(format!("unknown AI kind {s}")))
    }
}

pub const TRIES: u32 = 3;
const ANTHROPIC_VERSION: &str = "2026-10-21";
const ANTHROPIC_DEFAULT: &str = "claude-opus-5-5";

#[derive(Clone)]
pub struct Provider { pub kind: Kind, pub base_url: String, pub key: Option<String> }

#[derive(Serialize)]
pub struct Models { pub models: Vec<String>, pub suggested: Option<String> }

impl Provider {
    pub fn new(kind: Kind, base_url: Option<&str>, key: Option<&str>) -> Result<Self> {
        let key = key.map(str::trim).filter(|k| !k.is_empty()).map(String::from);
        let base = match kind {
            Kind::Anthropic => "https://api.anthropic.com".into(),
            Kind::Openai => "https://api.openai.com/v1".into(),
            _ => {
                let given = base_url.unwrap_or("").trim().trim_end_matches('/');
                let url = Url::parse(given).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none());
                if url.is_none() { return Err(AppError::bad("Enter the full server address, such as http://localhost:11434.")); }
                given.to_string()
            }
        };
        if key.is_none() && matches!(kind, Kind::Anthropic | Kind::Openai) { return Err(AppError::bad("Paste an API key first.")); }
        if key.as_ref().is_some_and(|k| !k.bytes().all(|b| b.is_ascii_graphic())) {
            return Err(AppError::bad("That key has characters a key never has. Copy it again."));
        }
        Ok(Self { kind, base_url: base, key })
    }

    pub fn auth(&self, r: RequestBuilder) -> RequestBuilder {
        match (&self.key, self.kind) {
            (Some(k), Kind::Anthropic) => r.header("x-api-key", k).header("anthropic-version", ANTHROPIC_VERSION),
            (Some(k), _) => r.bearer_auth(k),
            (None, _) => r,
        }
    }

    pub async fn models(&self, http: &Client) -> Result<Models> {
        let (path, list, id) = match self.kind {
            Kind::Anthropic => ("/v1/models?limit=1000", "data", "id"),
            Kind::Ollama => ("/api/tags", "models", "name"),
            _ => ("/models", "data", "id"),
        };
        let body = self.send(|| self.auth(http.get(format!("{}{path}", self.base_url)))).await?;
        let mut models: Vec<String> = body[list].as_array().into_iter().flatten()
            .filter_map(|m| m[id].as_str()).map(String::from).collect();
        // Leaves out models that cannot chat, unless that would leave nothing.
        if self.kind != Kind::Anthropic && models.iter().any(|m| can_chat(m)) { models.retain(|m| can_chat(m)); }
        // Anthropic lists the newest first; the others have no useful order.
        if self.kind != Kind::Anthropic { models.sort(); }
        if models.is_empty() {
            return Err(AppError::bad(if self.kind == Kind::Ollama { "Ollama answered but has no models yet. Run “ollama pull” with a model name, then try again." }
                else { "The server answered but listed no models." }));
        }
        let suggested = models.iter().find(|m| self.kind == Kind::Anthropic && *m == ANTHROPIC_DEFAULT).or(models.first()).cloned();
        Ok(Models { models, suggested })
    }

    async fn send(&self, make: impl Fn() -> RequestBuilder) -> Result<Value> {
        self.open(make).await?.json().await.map_err(|_| AppError::bad("The server answered, but not in a form Elmu understands."))
    }

    /// Returns the first successful response. Retries only what a retry can fix: dropped
    /// connections, rate limits and server errors.
    pub async fn open(&self, make: impl Fn() -> RequestBuilder) -> std::result::Result<Response, Refusal> {
        let mut attempt = 1;
        loop {
            let (err, code, wait) = match make().send().await {
                Ok(r) if r.status().is_success() => return Ok(r),
                Ok(r) => {
                    let status = r.status();
                    let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
                    let detail = r.json::<Value>().await.ok().and_then(|b| detail(&b)).unwrap_or_default();
                    let err = explain(status, &detail);
                    if status != StatusCode::TOO_MANY_REQUESTS && !status.is_server_error() { return Err(Refusal(status.as_u16(), err)); }
                    (err, status.as_u16(), wait)
                }
                Err(e) => {
                    tracing::warn!("AI provider: {}", e.without_url());
                    (AppError::bad(format!("Elmu could not reach {}. Check the address and that the server is running.", self.base_url)), 0, None)
                }
            };
            if attempt == TRIES || wait.is_some_and(|w| w > 10) { return Err(Refusal(code, err)); }
            pause(attempt, wait).await;
            attempt += 1;
        }
    }
}

/// The provider's status code, or 0 when it could not be reached, with what to tell the person.
pub struct Refusal(pub u16, pub AppError);
impl From<Refusal> for AppError { fn from(r: Refusal) -> Self { r.1 } }

/// Waits longer after each try, with some randomness so many requests do not retry together.
pub async fn pause(attempt: u32, asked: Option<u64>) {
    let backoff = Duration::from_millis(400 * 2u64.pow(attempt - 1) + rand::random_range(0..200));
    tokio::time::sleep(asked.map_or(backoff, Duration::from_secs)).await;
}

fn can_chat(id: &str) -> bool {
    !["embedding", "whisper", "tts", "dall-e", "moderation", "image", "audio", "realtime", "transcribe", "sora", "davinci", "babbage"].iter().any(|w| id.contains(w))
}

pub fn detail(b: &Value) -> Option<String> {
    // Google wraps its errors in a list.
    let b = b.get(0).unwrap_or(b);
    let s = b["error"]["message"].as_str().or(b["error"].as_str())?;
    Some(s.chars().take(200).collect())
}

fn explain(status: StatusCode, detail: &str) -> AppError {
    AppError::bad(match status.as_u16() {
        // Providers may repeat part of the key in these, so their text is left out.
        401 | 403 => "The provider refused that key. Check that it is complete and still active.".into(),
        404 => "The provider does not have that model or address.".into(),
        429 => "The provider is limiting requests, or the account has no credit left.".into(),
        s if detail.is_empty() => format!("The provider answered with error {s}."),
        s => format!("The provider answered with error {s}: {detail}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_and_keys_are_checked() {
        assert!(Provider::new(Kind::Ollama, Some("http://localhost:11434/"), None).is_ok_and(|p| p.base_url == "http://localhost:11434"));
        for bad in ["", "localhost", "file:///etc/passwd", "http://user:pw@host"] { assert!(Provider::new(Kind::Ollama, Some(bad), None).is_err(), "{bad}"); }
        assert!(Provider::new(Kind::Anthropic, None, Some(" ")).is_err());
        assert!(Provider::new(Kind::Openai, None, Some("a\nb")).is_err());
        // A hosted provider's address cannot be swapped to send its key elsewhere.
        assert_eq!(Provider::new(Kind::Openai, Some("http://evil.example"), Some("k")).unwrap().base_url, "https://api.openai.com/v1");
    }
}
