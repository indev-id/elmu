//! Limits an admin changes under Settings: how long history is kept, and how much file sources may use.
//! Each starts from its environment variable, or Elmu's own default, until an admin saves another value.
use crate::{App, auth::{self, Admin}, error::{AppError, Result}};
use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{LazyLock, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    /// Days the activity log and chat-widget conversations are kept.
    pub activity_days: u32,
    /// Days usage records are kept.
    pub usage_days: u32,
    /// The most data one file source may keep, in GB.
    pub files_max_gb: u32,
    /// How long a question on files may take, in seconds.
    pub files_query_seconds: u32,
    /// How much memory one question or load on files may use, in GB.
    pub files_memory_gb: u32,
    /// The most one question may read in BigQuery, in GB, as Google charges by it.
    #[serde(default = "bigquery_gb")]
    pub bigquery_max_gb: u32,
}
fn bigquery_gb() -> u32 { Limits::BUILT_IN.bigquery_max_gb }

/// The lowest and highest value of each, the same for the environment and for Settings.
const RANGES: [(&str, u32, u32); 6] = [
    ("activity_days", 7, 3_650), ("usage_days", 7, 3_650), ("files_max_gb", 1, 10_000), ("files_query_seconds", 10, 3_600), ("files_memory_gb", 1, 1_024), ("bigquery_max_gb", 1, 100_000),
];

impl Limits {
    const BUILT_IN: Limits = Limits { activity_days: 180, usage_days: 400, files_max_gb: 20, files_query_seconds: 120, files_memory_gb: 2, bigquery_max_gb: 50 };

    /// Elmu's defaults, with any environment variable in their place.
    pub fn from_env() -> Self { Self::from_vars(|k| std::env::var(k).ok()) }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Self {
        let b = Self::BUILT_IN;
        let num = |k: &str, d: u32, (lo, hi): (u32, u32)| var(k).and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| *n > 0).map_or(d, |n| n.clamp(lo, hi));
        Limits {
            activity_days: num("ELMU_KEEP_ACTIVITY_DAYS", b.activity_days, range("activity_days")),
            usage_days: num("ELMU_KEEP_USAGE_DAYS", b.usage_days, range("usage_days")),
            files_max_gb: num("ELMU_FILES_MAX_GB", b.files_max_gb, range("files_max_gb")),
            files_query_seconds: num("ELMU_FILES_QUERY_SECONDS", b.files_query_seconds, range("files_query_seconds")),
            files_memory_gb: var("ELMU_FILES_MEMORY").and_then(|v| gigabytes(&v)).map_or(b.files_memory_gb, |n| n.clamp(1, 1_024)),
            bigquery_max_gb: num("ELMU_BIGQUERY_MAX_GB", b.bigquery_max_gb, range("bigquery_max_gb")),
        }
    }

    /// Every value within its range, or a message that says which is not.
    fn check(&self) -> std::result::Result<(), String> {
        let v = serde_json::to_value(self).map_err(|e| e.to_string())?;
        for (k, lo, hi) in RANGES {
            let n = v[k].as_u64().unwrap_or(0);
            if n < lo as u64 || n > hi as u64 { return Err(format!("{} must be from {lo} to {hi}.", label(k))); }
        }
        Ok(())
    }
}

fn range(k: &str) -> (u32, u32) { RANGES.iter().find(|r| r.0 == k).map_or((1, u32::MAX), |r| (r.1, r.2)) }

fn label(k: &str) -> &'static str {
    match k {
        "activity_days" => "Activity history", "usage_days" => "Usage history", "files_max_gb" => "Storage for each file source",
        "files_query_seconds" => "Time for a question on files", "bigquery_max_gb" => "Data read for a BigQuery question", _ => "Memory for a question on files",
    }
}

/// "2GB", "2 g", "2" or "512MB", as DuckDB takes them, in whole GB: at least 1.
fn gigabytes(s: &str) -> Option<u32> {
    let s = s.trim().to_ascii_lowercase();
    let at = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let n: f64 = s[..at].parse().ok()?;
    let gb = match s[at..].trim().trim_end_matches("ib").trim_end_matches('b') {
        "" | "g" => n, "m" => n / 1024.0, "t" => n * 1024.0, "k" => n / 1024.0 / 1024.0, _ => return None,
    };
    (gb > 0.0).then(|| (gb.round() as u32).max(1))
}

static DEFAULTS: LazyLock<Limits> = LazyLock::new(Limits::from_env);
static NOW: LazyLock<RwLock<Limits>> = LazyLock::new(|| RwLock::new(*DEFAULTS));

/// The limits in force.
pub fn now() -> Limits { *NOW.read().unwrap_or_else(|e| e.into_inner()) }

/// What an admin saved, if anything. Called once at start.
pub async fn load(app: &App) -> Result<()> {
    if let Some(saved) = saved(app).await? { *NOW.write().unwrap_or_else(|e| e.into_inner()) = saved; }
    Ok(())
}

async fn saved(app: &App) -> Result<Option<Limits>> {
    let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'limits'").fetch_optional(&app.db).await?;
    // A saved value that no longer reads, after a change to this file, falls back to the defaults.
    Ok(v.and_then(|v| serde_json::from_value::<Limits>(v).ok()).filter(|l| l.check().is_ok()))
}

fn view(saved: bool) -> Value { json!({ "limits": now(), "defaults": *DEFAULTS, "saved": saved }) }

pub async fn get(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    Ok(Json(view(saved(&app).await?.is_some())))
}

pub async fn set(State(app): State<App>, Admin(u): Admin, Json(b): Json<Limits>) -> Result<Json<Value>> {
    b.check().map_err(AppError::bad)?;
    let v = serde_json::to_value(b).map_err(AppError::internal)?;
    sqlx::query("insert into settings (key, value) values ('limits', $1) on conflict (key) do update set value = excluded.value").bind(&v).execute(&app.db).await?;
    *NOW.write().unwrap_or_else(|e| e.into_inner()) = b;
    auth::audit(&app.db, Some(u.id), "limits.changed", v).await;
    Ok(Json(view(true)))
}

/// Back to the environment's values, or Elmu's own.
pub async fn reset(State(app): State<App>, Admin(u): Admin) -> Result<Json<Value>> {
    sqlx::query("delete from settings where key = 'limits'").execute(&app.db).await?;
    *NOW.write().unwrap_or_else(|e| e.into_inner()) = *DEFAULTS;
    auth::audit(&app.db, Some(u.id), "limits.reset", json!({})).await;
    Ok(Json(view(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_values_replace_the_defaults_within_range() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| p.1.to_string());
        assert_eq!(Limits::from_vars(env(&[])), Limits::BUILT_IN);
        let l = Limits::from_vars(env(&[("ELMU_KEEP_ACTIVITY_DAYS", "30"), ("ELMU_FILES_MAX_GB", " 50 "), ("ELMU_FILES_MEMORY", "4GB"), ("ELMU_FILES_QUERY_SECONDS", "5")]));
        assert_eq!((l.activity_days, l.files_max_gb, l.files_memory_gb, l.files_query_seconds), (30, 50, 4, 10));
        // Not a number, or zero: the default.
        let l = Limits::from_vars(env(&[("ELMU_KEEP_USAGE_DAYS", "forever"), ("ELMU_FILES_MAX_GB", "0")]));
        assert_eq!((l.usage_days, l.files_max_gb), (400, 20));
    }

    #[test]
    fn memory_reads_like_duckdb() {
        for (s, gb) in [("2GB", Some(2)), ("2 gb", Some(2)), ("3", Some(3)), ("1.5GiB", Some(2)), ("512MB", Some(1)), ("4096MB", Some(4)), ("1TB", Some(1024)), ("lots", None), ("0GB", None), ("2PB", None)] {
            assert_eq!(gigabytes(s), gb, "{s}");
        }
    }

    #[test]
    fn values_out_of_range_are_refused_by_name() {
        assert!(Limits::BUILT_IN.check().is_ok());
        let e = Limits { files_query_seconds: 5, ..Limits::BUILT_IN }.check().unwrap_err();
        assert_eq!(e, "Time for a question on files must be from 10 to 3600.");
        assert!(Limits { activity_days: 4_000, ..Limits::BUILT_IN }.check().unwrap_err().starts_with("Activity history"));
    }
}
