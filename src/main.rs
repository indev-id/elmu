mod ai;
mod api;
mod auth;
mod brand;
mod chat;
mod config;
mod crypto;
mod docs;
mod embed;
mod error;
mod files;
mod housekeeping;
mod limits;
mod llm;
mod mail;
mod mcp;
mod search;
mod sources;
mod sso;
mod web;

use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{path::Path, process::ExitCode, sync::Arc, time::Duration};

pub struct AppState {
    pub db: PgPool,
    pub db_options: sqlx::postgres::PgConnectOptions,
    pub vault: crypto::Vault,
    pub http: reqwest::Client,
    pub public_url: String,
    /// Printed in the log on first start. Whoever has it may create the first admin.
    pub setup_code: String,
    pub throttle: auth::Throttle,
    pub busy: api::chats::Busy,
    /// Lookups from the last few minutes.
    pub lookups: sources::Cache,
    /// Set while shutting down, so no new answer starts.
    pub closing: std::sync::atomic::AtomicBool,
    /// Changes each person's open pages hear about at once, such as an answer starting or finishing.
    pub news: tokio::sync::broadcast::Sender<(uuid::Uuid, serde_json::Value)>,
    /// Visitors of chat widgets on other websites.
    pub visitors: embed::Visitors,
}
pub type App = Arc<AppState>;

#[global_allocator]
static MEMORY: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

fn main() -> ExitCode {
    // Reads one document in a process of its own. It starts before anything else is loaded.
    if std::env::args().nth(1).as_deref() == Some(files::APART) { return files::apart(); }
    run()
}

#[tokio::main]
async fn run() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("ELMU_LOG").unwrap_or_else(|_| "elmu=info,warn,sqlx::postgres::notice=off".into()))
        .with_target(false).init();
    let done = match std::env::args().nth(1).as_deref() {
        None | Some("serve") => serve().await,
        Some("init") => init(),
        Some("health") => health().await,
        Some("reset-link") => reset_link(std::env::args().nth(2)).await,
        Some("version") => { println!("elmu {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        Some(other) => Err(format!("unknown command “{other}”; use serve, init, health, reset-link or version")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { tracing::error!("{e}"); ExitCode::FAILURE }
    }
}

/// Creates the database password used between the containers, once.
fn init() -> Result<(), String> {
    let path = std::env::var("ELMU_DATABASE_PASSWORD_FILE").map_err(|_| "ELMU_DATABASE_PASSWORD_FILE is not set")?;
    crypto::read_or_create(Path::new(&path), crypto::token).map(|_| ())
}

async fn health() -> Result<(), String> {
    let listen = std::env::var("ELMU_LISTEN").unwrap_or_else(|_| "127.0.0.1:3568".into());
    let port = listen.rsplit(':').next().unwrap_or("3568");
    let r = reqwest::Client::builder().timeout(Duration::from_secs(3)).build().map_err(|e| e.to_string())?
        .get(format!("http://127.0.0.1:{port}/api/health")).send().await.map_err(|e| e.to_string())?;
    if r.status().is_success() { Ok(()) } else { Err(format!("unhealthy: {}", r.status())) }
}

/// For someone locked out, the only admin included: prints a one-time link to choose a new password.
/// Run it where Elmu runs: docker compose exec elmu elmu reset-link you@example.com
async fn reset_link(email: Option<String>) -> Result<(), String> {
    let email = email.ok_or("usage: elmu reset-link you@example.com")?.trim().to_lowercase();
    let cfg = config::Config::from_env()?;
    let db = PgPoolOptions::new().max_connections(1).acquire_timeout(Duration::from_secs(10))
        .connect_with(cfg.db).await.map_err(|e| format!("cannot reach Elmu's database: {e}"))?;
    let found: Option<(uuid::Uuid, bool)> = sqlx::query_as("select id, disabled from users where email = $1").bind(&email).fetch_optional(&db).await.map_err(|e| e.to_string())?;
    let (id, off) = found.ok_or_else(|| format!("nobody signs in as {email}"))?;
    if off { return Err(format!("{email} is turned off. An admin can turn it on under People and access.")); }
    let link = api::people::make_reset(&db, &cfg.public_url, id, None).await.map_err(|e| e.1)?;
    auth::audit(&db, None, "password.reset_link_from_console", serde_json::json!({ "person": id })).await;
    println!("\n  Open this link within a day to choose a new password for {email}:\n\n  {link}\n");
    Ok(())
}

/// The code that lets someone create the first admin. Random unless `ELMU_SETUP_CODE` gives one, for setups
/// that are scripted, such as the browser tests. A given code must be long enough not to be guessed.
fn setup_code() -> Result<String, String> {
    match std::env::var("ELMU_SETUP_CODE").ok().filter(|c| !c.trim().is_empty()) {
        Some(c) if c.trim().len() >= 16 => Ok(c.trim().to_string()),
        Some(_) => Err("ELMU_SETUP_CODE must be at least 16 characters".into()),
        None => Ok(crypto::token()[..16].to_string()),
    }
}

async fn serve() -> Result<(), String> {
    let cfg = config::Config::from_env()?;
    let vault = crypto::Vault::load(cfg.secret_key.as_deref(), &cfg.data_dir)?;
    sources::files::set_dir(cfg.data_dir.clone());
    sources::files::tidy();
    let db = PgPoolOptions::new().max_connections(10).acquire_timeout(Duration::from_secs(20))
        .connect_with(cfg.db.clone()).await.map_err(|e| format!("cannot reach Elmu's database: {e}"))?;
    sqlx::migrate!().run(&db).await.map_err(|e| format!("database migration: {e}"))?;
    api::chats::recover(&db).await.map_err(|e| format!("recovering answers: {}", e.1))?;
    api::saved::recover(&db).await.map_err(|e| format!("recovering schedules: {}", e.1))?;
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build().map_err(|e| e.to_string())?;

    let app: App = Arc::new(AppState {
        db, db_options: cfg.db, vault, http, public_url: cfg.public_url,
        setup_code: setup_code()?, throttle: Default::default(), busy: Default::default(), lookups: Default::default(), closing: Default::default(), news: tokio::sync::broadcast::channel(512).0, visitors: Default::default(),
    });
    if !api::setup::has_admin(&app.db).await.map_err(|e| e.1)? {
        println!("\n  Elmu is ready to set up. Open this link:\n\n  {}/setup#{}\n", app.public_url, app.setup_code);
    }
    let listener = tokio::net::TcpListener::bind(&cfg.listen).await.map_err(|e| format!("{}: {e}", cfg.listen))?;
    tracing::info!("listening on {}", cfg.listen);
    let closing = app.clone();
    limits::load(&app).await.map_err(|e| format!("reading settings: {}", e.1))?;
    brand::load(&app).await.map_err(|e| format!("reading settings: {}", e.1))?;
    housekeeping::start(app.clone());
    // When a file source's copy loads again in the background, its tables follow.
    let following = app.clone();
    sources::files::on_loaded(move |key| {
        let app = following.clone();
        tokio::spawn(async move { if let Err(e) = api::sources::follow(&app, &key).await { tracing::warn!("files: tables could not follow a new copy: {}", e.1); } });
    });
    axum::serve(listener, web::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(async move {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
        tracing::info!("shutting down; letting running answers finish");
        api::chats::wind_down(&closing, Duration::from_secs(60)).await;
    }).await.map_err(|e| e.to_string())
}
