use sqlx::postgres::PgConnectOptions;
use std::{env, path::PathBuf, str::FromStr};

pub struct Config {
    pub listen: String,
    pub public_url: String,
    pub data_dir: PathBuf,
    pub secret_key: Option<String>,
    pub db: PgConnectOptions,
}

fn var(k: &str) -> Option<String> { env::var(k).ok().filter(|v| !v.trim().is_empty()) }

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let mut db = PgConnectOptions::from_str(&var("ELMU_DATABASE_URL").ok_or("ELMU_DATABASE_URL is not set")?)
            .map_err(|e| format!("ELMU_DATABASE_URL: {e}"))?;
        if let Some(f) = var("ELMU_DATABASE_PASSWORD_FILE") {
            db = db.password(std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?.trim());
        }
        Ok(Self {
            listen: var("ELMU_LISTEN").unwrap_or_else(|| "127.0.0.1:3568".into()),
            public_url: var("ELMU_PUBLIC_URL").unwrap_or_else(|| "http://localhost:3568".into()).trim_end_matches('/').into(),
            data_dir: var("ELMU_DATA_DIR").unwrap_or_else(|| "data".into()).into(),
            secret_key: var("ELMU_SECRET_KEY"),
            db,
        })
    }
}
