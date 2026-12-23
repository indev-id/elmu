//! The name, logo and colour an admin gives this copy, under Settings. They are written into the page itself,
//! so the sign-in page shows them from its first paint. Elmu's copyright line is not part of this and always stays.
use crate::{App, auth::{self, Admin}, crypto, error::{AppError, Result}};
use axum::{Json, extract::State, http::{StatusCode, header}, response::{IntoResponse, Response}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{LazyLock, RwLock};

const ELMU: &str = "Elmu";
const NAME_MAX: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brand {
    /// Shown in place of "Elmu". Empty: Elmu.
    pub name: String,
    /// A data: URL of a PNG, JPEG or WebP image. Empty: Elmu's logo, or the name's first letter with another name.
    pub logo: String,
    /// The logo already spells the name, so the name is not written beside it.
    pub wordmark: bool,
    /// Buttons and links, as #rrggbb. Empty: Elmu's violet.
    pub color: String,
}

impl Brand {
    fn clean(self) -> Result<Self> {
        let name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.chars().count() > NAME_MAX { return Err(AppError::bad(format!("Keep the name to {NAME_MAX} characters."))); }
        if name.chars().any(char::is_control) { return Err(AppError::bad("The name has a character that cannot be shown.")); }
        let color = self.color.trim().to_ascii_lowercase();
        let hex = color.strip_prefix('#').is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        if !color.is_empty() && !hex { return Err(AppError::bad("Write the colour as # and six digits, such as #0f766e.")); }
        let logo = crate::api::sources::clean_logo(&self.logo)?;
        Ok(Brand { name: if name == ELMU { String::new() } else { name }, wordmark: self.wordmark && !logo.is_empty(), logo, color })
    }

    /// The logo's address changes with the logo, so browsers may keep each one.
    fn logo_url(&self) -> String {
        if self.logo.is_empty() { return String::new(); }
        format!("/brand/logo?v={}", crypto::digest(&self.logo).iter().take(6).map(|b| format!("{b:02x}")).collect::<String>())
    }

    /// The web app's page with this brand in it, or nothing when it is Elmu's own.
    fn page(&self, html: &str) -> Option<String> {
        if *self == Brand::default() { return None; }
        let name = if self.name.is_empty() { ELMU } else { &self.name };
        let look = json!({ "name": name, "logo": self.logo_url(), "wordmark": self.wordmark, "color": self.color }).to_string();
        Some(html.replacen("<title>Elmu</title>", &format!("<title>{}</title><meta name=\"brand\" content=\"{}\">", escape(name), escape(&look)), 1))
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

static NOW: LazyLock<RwLock<Brand>> = LazyLock::new(Default::default);
fn now() -> Brand { NOW.read().unwrap_or_else(|e| e.into_inner()).clone() }
fn put(b: Brand) { *NOW.write().unwrap_or_else(|e| e.into_inner()) = b; }

/// What the system is called here.
pub fn name() -> String { let n = now().name; if n.is_empty() { ELMU.into() } else { n } }
pub fn page(html: &str) -> Option<String> { now().page(html) }

/// What an admin saved, if anything. Called once at start.
pub async fn load(app: &App) -> Result<()> {
    let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'brand'").fetch_optional(&app.db).await?;
    if let Some(b) = v.and_then(|v| serde_json::from_value::<Brand>(v).ok()).and_then(|b| b.clean().ok()) { put(b); }
    Ok(())
}

pub async fn get(State(_): State<App>, _: Admin) -> Json<Brand> { Json(now()) }

pub async fn set(State(app): State<App>, Admin(u): Admin, Json(b): Json<Brand>) -> Result<Json<Brand>> {
    let b = b.clean()?;
    let v = serde_json::to_value(&b).map_err(AppError::internal)?;
    sqlx::query("insert into settings (key, value) values ('brand', $1) on conflict (key) do update set value = excluded.value").bind(v).execute(&app.db).await?;
    // The picture itself does not belong in the activity log.
    auth::audit(&app.db, Some(u.id), "brand.changed", json!({ "name": b.name, "color": b.color, "logo": !b.logo.is_empty() })).await;
    put(b.clone());
    Ok(Json(b))
}

/// Back to Elmu's own name, logo and colour.
pub async fn reset(State(app): State<App>, Admin(u): Admin) -> Result<Json<Brand>> {
    sqlx::query("delete from settings where key = 'brand'").execute(&app.db).await?;
    auth::audit(&app.db, Some(u.id), "brand.reset", json!({})).await;
    put(Brand::default());
    Ok(Json(Brand::default()))
}

/// The logo as a picture. Public, as the sign-in page shows it.
pub async fn logo() -> Response {
    let b = now();
    let found = b.logo.split_once(',').and_then(|(head, data)| {
        let kind = head.strip_prefix("data:")?.strip_suffix(";base64")?.to_string();
        Some((kind, base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).ok()?))
    });
    match found {
        Some((kind, bytes)) => ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "public, max-age=31536000, immutable".into())], bytes).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PAGE: &str = "<head><title>Elmu</title></head>";

    #[test]
    fn elmus_own_brand_leaves_the_page_as_built() {
        assert_eq!(Brand::default().page(PAGE), None);
        let same = Brand { name: "  Elmu ".into(), wordmark: true, ..Default::default() }.clean().unwrap();
        assert_eq!(same, Brand::default());
    }

    #[test]
    fn a_name_cannot_break_out_of_the_page() {
        let b = Brand { name: "\"><script>x</script> & 'Co'".into(), ..Default::default() }.clean().unwrap();
        let html = b.page(PAGE).unwrap();
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("<title>&quot;&gt;&lt;script&gt;x&lt;/script&gt; &amp; &#39;Co&#39;</title>"), "{html}");
        assert_eq!(html.matches("<meta").count(), 1);
    }

    #[test]
    fn values_are_checked() {
        let with = |name: &str, color: &str, logo: &str| Brand { name: name.into(), color: color.into(), logo: logo.into(), ..Default::default() }.clean();
        assert_eq!(with(" Ask \n Trailhead ", "#0F766E", "").unwrap(), Brand { name: "Ask Trailhead".into(), color: "#0f766e".into(), ..Default::default() });
        for bad in ["red", "#12", "#12345g", "#1234567", "0f766e", "#0f766e;}"] { assert!(with("", bad, "").is_err(), "{bad}"); }
        assert!(with(&"n".repeat(41), "", "").is_err());
        assert!(with("a\u{0}b", "", "").is_err());
        assert!(with("", "", "data:image/svg+xml;base64,PHN2Zz4=").is_err(), "no SVG, it can carry script");
    }

    #[test]
    fn the_logo_address_follows_the_logo() {
        let png = |s: &str| Brand { logo: format!("data:image/png;base64,{s}"), ..Default::default() }.logo_url();
        assert!(png("iVBORw0KGgo=").starts_with("/brand/logo?v="));
        assert_ne!(png("iVBORw0KGgo="), png("iVBORw0KGgp="));
        assert_eq!(Brand::default().logo_url(), "");
    }
}
