//! Routes, security headers and the built-in web app.
use crate::{App, brand, api::{self, apps}, sso, embed::{origin_allowed, public::{frame_policy, load, origin_of}}, error::AppError, mcp};
use axum::{Router, body::Body, extract::DefaultBodyLimit, extract::{Path, Request, State}, http::{HeaderName, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next}, response::{IntoResponse, Response}, routing::{get, post}};
use rust_embed::RustEmbed;
use tower_http::{compression::CompressionLayer, cors::{Any, CorsLayer}, limit::RequestBodyLimitLayer, set_header::SetResponseHeaderLayer};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data: blob:; \
    connect-src 'self'; manifest-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// The largest file a question can carry, with room for the request around it.
const UPLOAD: usize = crate::files::MAX_DOCUMENT + 64 * 1024;
const VISITOR_UPLOAD: usize = 5 * 1024 * 1024 + 64 * 1024;

pub fn router(app: App) -> Router {
    let fixed = |n: &'static str, v: &'static str|
        SetResponseHeaderLayer::overriding(HeaderName::from_static(n), HeaderValue::from_static(v));
    Router::new()
        .route("/api/health", get(health))
        .nest("/api/files/new", api::upload_routes().layer(middleware::from_fn(guard_api))
            .layer(DefaultBodyLimit::max(UPLOAD)).layer(RequestBodyLimitLayer::new(UPLOAD)))
        .nest("/api/upload/doc", api::doc_upload_routes().layer(middleware::from_fn(guard_api))
            .layer(DefaultBodyLimit::max(UPLOAD)).layer(RequestBodyLimitLayer::new(UPLOAD)))
        .nest("/api/upload/w", api::visitor_upload_routes().layer(middleware::from_fn(guard_api))
            .layer(DefaultBodyLimit::max(VISITOR_UPLOAD)).layer(RequestBodyLimitLayer::new(VISITOR_UPLOAD)))
        .route("/embed/{key}", get(widget_page))
        .route("/brand/logo", get(brand::logo))
        // Company sign-in: the browser goes to the provider and comes back here.
        .route("/auth/sso", get(sso::start))
        .route(sso::CALLBACK, get(sso::callback))
        .merge(for_apps())
        .nest("/api", api::routes().layer(middleware::from_fn(guard_api)).layer(RequestBodyLimitLayer::new(2 * 1024 * 1024)))
        .fallback(asset)
        .layer(CompressionLayer::new())
        // The chat widget's page sets its own, which lets it sit in a frame on the allowed sites.
        .layer(SetResponseHeaderLayer::if_not_present(HeaderName::from_static("content-security-policy"), HeaderValue::from_static(CSP)))
        .layer(fixed("x-content-type-options", "nosniff"))
        .layer(fixed("referrer-policy", "no-referrer"))
        // A self-hosted workspace, and shared links above all, has nothing for search engines.
        .layer(fixed("x-robots-tag", "noindex, nofollow"))
        .layer(fixed("cross-origin-opener-policy", "same-origin"))
        .layer(fixed("permissions-policy", "camera=(), microphone=(), geolocation=()"))
        .with_state(app)
}

/// What AI apps call: discovery, OAuth and MCP itself. They sign in with a bearer token, never a cookie,
/// so any site may call them; that is what lets browser-based MCP clients work.
fn for_apps() -> Router<App> {
    let cors = CorsLayer::new().allow_origin(Any).allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, HeaderName::from_static("mcp-protocol-version"), HeaderName::from_static("mcp-session-id"), HeaderName::from_static("last-event-id")])
        .expose_headers([header::WWW_AUTHENTICATE, HeaderName::from_static("mcp-session-id")]);
    Router::new()
        .route("/.well-known/oauth-protected-resource", get(apps::protected_resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(apps::protected_resource))
        .route("/.well-known/oauth-authorization-server", get(apps::auth_server))
        .route("/.well-known/oauth-authorization-server/mcp", get(apps::auth_server))
        .route("/.well-known/openid-configuration", get(apps::auth_server))
        .route("/oauth/register", post(apps::register))
        .route("/oauth/token", post(apps::token))
        .route("/oauth/revoke", post(apps::revoke))
        .route("/mcp", post(mcp::post).get(mcp::other).delete(mcp::other))
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
        .layer(cors)
}

/// The chat widget, drawn in a frame on another website. The browser refuses to draw it on any site the
/// admin did not allow; a page that says where it came from is checked here as well.
async fn widget_page(State(app): State<App>, Path(key): Path<String>, headers: axum::http::HeaderMap) -> Response {
    let gone = || (StatusCode::NOT_FOUND, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "This chat is not available.").into_response();
    let Ok(Some(w)) = load(&app, &key).await else { return gone() };
    let own = origin_of(&app.public_url);
    if let Some(from) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()).and_then(origin_of)
        && Some(&from) != own.as_ref() && !origin_allowed(&w.origins, &from) {
        return (StatusCode::FORBIDDEN, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "This chat is not allowed on this website.").into_response();
    }
    let Some(page) = Assets::get("embed.html") else { return gone() };
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()), (header::CACHE_CONTROL, "no-store".to_string()), (HeaderName::from_static("content-security-policy"), frame_policy(&w.origins))],
        Body::from(page.data)).into_response()
}

async fn health(State(app): State<App>) -> Result<&'static str, AppError> {
    sqlx::query("select 1").execute(&app.db).await?;
    Ok("ok")
}

/// Browsers cannot add a custom header across sites without our consent, which we never give.
/// Requiring one on every change stops other sites from acting with a visitor's cookie.
async fn guard_api(req: Request, next: Next) -> Response {
    if req.method() != Method::GET && !req.headers().contains_key("x-elmu") {
        return AppError::forbidden("The x-elmu header is missing.").into_response();
    }
    let mut res = next.run(req).await;
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

async fn asset(method: Method, uri: Uri, headers: axum::http::HeaderMap) -> Response {
    if method != Method::GET && method != Method::HEAD { return StatusCode::METHOD_NOT_ALLOWED.into_response(); }
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") { return AppError::not_found("No such endpoint.").into_response(); }
    let (file, name) = match Assets::get(path) {
        Some(f) if !path.is_empty() => (f, path),
        // A missing file is a 404; anything else is a page the web app draws.
        _ if path.contains('.') => return StatusCode::NOT_FOUND.into_response(),
        _ => match Assets::get("index.html") {
            Some(f) => (f, "index.html"),
            None => return (StatusCode::NOT_FOUND, "The web app is not built in.").into_response(),
        },
    };
    let kind = match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8", "js" => "text/javascript", "css" => "text/css", "svg" => "image/svg+xml",
        "woff2" => "font/woff2", "json" | "webmanifest" => "application/json", "png" => "image/png", _ => "application/octet-stream",
    };
    // With a brand of its own, the page is made here rather than sent as built.
    if name == "index.html" && let Some(html) = std::str::from_utf8(&file.data).ok().and_then(brand::page) {
        return ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-cache")], html).into_response();
    }
    let cache = if name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    // The build compresses each file ahead of time; the smallest one the browser accepts is sent as it is.
    let accepts = |e: &str| headers.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(',')).any(|v| v.split(';').next().is_some_and(|t| t.trim() == e));
    for (enc, ext) in [("br", "br"), ("gzip", "gz")] {
        if accepts(enc) && let Some(z) = Assets::get(&format!("{name}.{ext}")) {
            return ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache), (header::CONTENT_ENCODING, enc), (header::VARY, "accept-encoding")], Body::from(z.data)).into_response();
        }
    }
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache), (header::VARY, "accept-encoding")], Body::from(file.data)).into_response()
}
