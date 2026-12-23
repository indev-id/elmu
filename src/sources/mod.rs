//! Sources Elmu reads: SQL databases, MongoDB, and files in S3-style storage. It only ever reads them,
//! and every query passes through a gate first: [`guard`] for SQL, [`mongo::rewrite`] for MongoDB.
mod bigquery;
mod duck;
pub mod files;
pub mod guard;
#[cfg(test)]
mod bench_tests;
#[cfg(test)]
mod live_tests;
pub mod mongo;
mod mysql;
pub mod pii;
mod postgres;
pub mod rules;
pub mod sample;
mod sqlserver;

pub use guard::MASK;

use crate::error::{AppError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::{Arc, Mutex}, time::{Duration, Instant}};
use uuid::Uuid;

pub const MAX_ROWS: usize = 5_000;
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const QUERY_SECONDS: u64 = 30;
/// Longest notes, in characters.
pub const TABLE_NOTE: usize = 600;
pub const COLUMN_NOTE: usize = 300;

/// `Files` are CSV, JSON and Excel files in S3 or storage that speaks its API. Elmu copies them into a
/// private DuckDB file and queries the copy.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Postgres, Mysql, Sqlserver, Bigquery, Mongodb, Files }
impl Kind {
    pub fn as_str(self) -> &'static str { match self { Self::Postgres => "postgres", Self::Mysql => "mysql", Self::Sqlserver => "sqlserver", Self::Bigquery => "bigquery", Self::Mongodb => "mongodb", Self::Files => "files" } }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "postgres" => Ok(Self::Postgres), "mysql" => Ok(Self::Mysql), "sqlserver" => Ok(Self::Sqlserver), "bigquery" => Ok(Self::Bigquery), "mongodb" => Ok(Self::Mongodb), "files" => Ok(Self::Files),
            _ => Err(AppError::internal(format!("unknown source kind {s}"))),
        }
    }
    /// Collections of documents: notes go on the collection, and fields are not set one by one.
    pub fn documents(self) -> bool { self == Self::Mongodb }
    /// Tables are named on their own, without a schema in front.
    pub fn bare_names(self) -> bool { matches!(self, Self::Mongodb | Self::Files) }
}

#[derive(Clone, Copy, Default, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tls { #[default] Prefer, Require, Verify }

/// Where a source is. For BigQuery, `database` is the dataset, with its project in front when that is not the
/// key's own, and `user` the service account; its password is the whole key file. For files, `database` is the bucket and `user` the access key ID.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    #[serde(default)]
    pub tls: Tls,
    /// MongoDB: find the servers through DNS, as `mongodb+srv://` does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub srv: bool,
    /// MongoDB: the database the user was created in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auth_db: String,
    /// Files: the storage region, and the folder to read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    /// Files: folders inside `prefix` to read. Empty means all of them. `exclude` wins over `include`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

impl Target {
    pub fn clean(mut self, kind: Kind) -> Result<Self> {
        if kind == Kind::Bigquery { self.host = bigquery::HOST.into(); self.port = 443; self.tls = Tls::Verify; }
        let (db, user) = match kind { Kind::Files => ("bucket", "access key ID"), Kind::Bigquery => ("dataset", "service account"), _ => ("database", "user") };
        for (what, v) in [("host", &mut self.host), (db, &mut self.database), (user, &mut self.user)] {
            *v = v.trim().to_string();
            if v.is_empty() || v.len() > 255 || v.chars().any(char::is_control) { return Err(AppError::bad(format!("Enter the {what}."))); }
        }
        if kind == Kind::Bigquery && !bigquery::is_dataset(&self.database) { return Err(AppError::bad("Write the dataset as it is in BigQuery, such as sales or my-project.sales.")); }
        // A path here would mean a local socket on Elmu's own machine.
        if self.host.contains(['/', '\\', '@', '?', '#']) || self.host.contains("://") { return Err(AppError::bad("Enter the host name only, without a path.")); }
        let plain = |s: &str, max: usize| s.len() <= max && !s.chars().any(char::is_control);
        self.auth_db = self.auth_db.trim().to_string();
        self.region = self.region.trim().to_lowercase();
        self.prefix = self.prefix.trim().trim_start_matches('/').to_string();
        if !plain(&self.auth_db, 64) || !plain(&self.prefix, 512) { return Err(AppError::bad("That folder or database name is too long.")); }
        if !self.region.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || self.region.len() > 40 { return Err(AppError::bad("Enter the region as it is written, such as us-east-1.")); }
        match kind {
            Kind::Mongodb if self.auth_db.is_empty() => self.auth_db = "admin".into(),
            Kind::Files if self.region.is_empty() => self.region = "us-east-1".into(),
            _ => {}
        }
        if kind != Kind::Mongodb { self.srv = false; self.auth_db.clear(); }
        if kind != Kind::Files { self.region.clear(); self.prefix.clear(); }
        self.include = clean_folders(&self.include)?;
        self.exclude = clean_folders(&self.exclude)?;
        if kind != Kind::Files { self.include.clear(); self.exclude.clear(); }
        if self.port == 0 && !self.srv { return Err(AppError::bad("Enter the port.")); }
        Ok(self)
    }

    /// One line for people: where this source is.
    pub fn place(&self, kind: Kind) -> String {
        match kind {
            Kind::Files => format!("{}/{}", self.database, self.prefix),
            Kind::Bigquery => self.database.clone(),
            _ if self.srv => format!("{}/{}", self.host, self.database),
            _ => format!("{}:{}/{}", self.host, self.port, self.database),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome { Pass, Warn, Fail }

#[derive(Debug, Serialize, Deserialize)]
pub struct Check { pub outcome: Outcome, pub title: String, pub detail: String }
impl Check {
    fn new(outcome: Outcome, title: &str, detail: impl Into<String>) -> Self { Self { outcome, title: title.into(), detail: detail.into() } }
}

/// `note` says what the column means, for the model. It starts as the database's own comment.
#[derive(Clone, Debug, Serialize, Deserialize)]
/// `range` is the first and last day in a date column of a file table, so questions about other dates can
/// be told the data does not reach them.
pub struct Column {
    pub name: String,
    #[serde(rename = "type")] pub kind: String,
    pub masked: bool,
    #[serde(default)] pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub range: Option<(String, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Table { pub schema: String, pub name: String, pub approx_rows: Option<i64>, pub columns: Vec<Column>, #[serde(default)] pub note: String }

/// Folders inside a file source, written as paths such as `contracts/2024`: no leading or trailing slash.
pub fn clean_folders(list: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    for f in list {
        let f = f.trim().trim_matches('/').to_string();
        if f.is_empty() { continue; }
        if f.len() > 200 || f.chars().any(char::is_control) || f.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
            return Err(AppError::bad(format!("“{f}” is not a folder Elmu can use. Write it like contracts/2024.")));
        }
        if !out.contains(&f) { out.push(f); }
    }
    if out.len() > 30 { return Err(AppError::bad("Name up to 30 folders.")); }
    Ok(out)
}

/// Plain text of a set length: no control characters but line breaks, no space around it.
pub fn clean_note(s: &str, max: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    s.trim().chars().take(max).collect::<String>().trim_end().to_string()
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub checks: Vec<Check>, pub tables: Vec<Table>,
    /// Files: how many documents Elmu will read for searching.
    #[serde(skip_serializing_if = "Option::is_none")] pub documents: Option<usize>,
    /// Files: what each table's files have in common, by table name. It stays the same when a table's name
    /// changes, so its settings can follow it.
    #[serde(skip)] pub origins: HashMap<String, String>,
}
impl Inspection {
    pub fn can_write(&self) -> bool { self.checks.iter().any(|c| c.outcome == Outcome::Fail) }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Rows { pub columns: Vec<String>, pub rows: Vec<Vec<Value>>, pub truncated: bool }

/// Roughly how much memory a value takes, what is nested in it included.
pub fn weight(v: &Value) -> usize {
    16 + match v { Value::String(s) => s.len(), Value::Array(a) => a.iter().map(weight).sum(), Value::Object(o) => o.iter().map(|(k, v)| k.len() + weight(v)).sum(), _ => 0 }
}

/// Collects rows until a cap is reached.
struct Collector { out: Rows, bytes: usize, max_rows: usize }
impl Collector {
    fn new(max_rows: usize) -> Self { Self { out: Rows::default(), bytes: 0, max_rows: max_rows.min(MAX_ROWS) } }
    /// Returns false once no more rows are wanted.
    fn push(&mut self, row: Vec<Value>) -> bool {
        self.bytes += row.iter().map(weight).sum::<usize>();
        if self.out.rows.len() >= self.max_rows || self.bytes > MAX_BYTES { self.out.truncated = true; return false; }
        self.out.rows.push(row);
        true
    }
}

async fn timed<T>(secs: u64, what: &str, f: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(Duration::from_secs(secs), f).await
        .unwrap_or_else(|_| Err(AppError::bad(format!("{what} took longer than {secs} seconds, so Elmu stopped it."))))
}

/// Connects, proves the login cannot change data, and lists what it can read.
pub async fn inspect(kind: Kind, t: &Target, password: &str) -> Result<Inspection> {
    // Files are downloaded the first time, which takes longer.
    let (secs, what) = match kind { Kind::Files => (files::LOAD_SECONDS, "Reading the files"), _ => (QUERY_SECONDS, "Checking the database") };
    timed(secs, what, async {
        let mut i = match kind {
            Kind::Postgres => postgres::inspect(t, password).await?,
            Kind::Mysql => mysql::inspect(t, password).await?,
            Kind::Sqlserver => Box::pin(sqlserver::inspect(t, password)).await?,
            Kind::Bigquery => bigquery::inspect(t, password).await?,
            Kind::Mongodb => mongo::inspect(t, password).await?,
            Kind::Files => files::inspect(t, password).await?,
        };
        tidy(kind, &mut i);
        Ok(i)
    }).await
}

/// The tables a file source loaded last, without checking its files again.
pub async fn loaded_files(t: &Target, password: &str) -> Result<Inspection> {
    let mut i = files::loaded(t, password).await?;
    tidy(Kind::Files, &mut i);
    Ok(i)
}

/// Odd names could confuse quoting, so such tables and columns are left out. Columns that look personal start masked.
fn tidy(kind: Kind, i: &mut Inspection) {
    // SQL Server also quotes with brackets, which the guard refuses in a name.
    let plain = |s: &str| !s.is_empty() && !s.contains(['"', '`', '\'', '\\', '\0', '\n']) && !(matches!(kind, Kind::Sqlserver | Kind::Bigquery) && s.contains(['[', ']']));
    for t in &mut i.tables {
        t.columns.retain(|c| plain(&c.name));
        t.note = clean_note(&t.note, TABLE_NOTE);
        for c in &mut t.columns { c.masked = c.masked || pii::looks_personal(&c.name); c.note = clean_note(&c.note, COLUMN_NOTE); }
    }
    i.tables.retain(|t| plain(&t.schema) && plain(&t.name) && !t.columns.is_empty());
}

/// Results from the last few minutes. Asking the same thing again, as when an answer is tried again or a
/// follow-up repeats a lookup, is then quick and does not load the database twice. The key covers the
/// source's address, its tables and what is masked, so a change to any of them is a miss. Privacy rules are
/// applied after this, so they always hold.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<[u8; 32], (Instant, Arc<Rows>, usize)>>);
pub const CACHE_FOR: Duration = Duration::from_secs(300);
const CACHE_ENTRIES: usize = 300;
const CACHE_BYTES: usize = 64 * 1024 * 1024;

/// Like `query`, and says whether the result came from the cache.
#[allow(clippy::too_many_arguments)]
pub async fn query_cached(cache: &Cache, id: Uuid, kind: Kind, t: &Target, password: &str, allowed: &[Table], text: &str, max_rows: usize) -> Result<(Rows, bool)> {
    let key: [u8; 32] = Sha256::new().chain_update(id.as_bytes())
        .chain_update(serde_json::to_vec(&(kind, t, allowed, text.trim(), max_rows)).unwrap_or_default()).finalize().into();
    let lock = || cache.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, r, _)) = lock().get(&key) && at.elapsed() < CACHE_FOR { return Ok(((**r).clone(), true)); }
    let r = query(kind, t, password, allowed, text, max_rows).await?;
    let size = r.rows.iter().flatten().map(weight).sum::<usize>();
    let mut m = lock();
    m.retain(|_, (at, ..)| at.elapsed() < CACHE_FOR);
    while (m.len() >= CACHE_ENTRIES || m.values().map(|x| x.2).sum::<usize>() + size > CACHE_BYTES) && let Some(k) = m.iter().min_by_key(|(_, (at, ..))| *at).map(|(k, _)| *k) { m.remove(&k); }
    m.insert(key, (Instant::now(), Arc::new(r.clone()), size));
    Ok((r, false))
}

/// Connections kept open between lookups, so each one does not pay for a new login and TLS handshake.
/// Keyed by the login, so a changed address or password never gets an old connection. A few are kept per
/// login, each for a few idle minutes and at most half an hour in all.
pub struct Idle<C>(Mutex<HashMap<[u8; 32], Vec<(C, Instant, Instant)>>>);
const IDLE: Duration = Duration::from_secs(240);
const LIFE: Duration = Duration::from_secs(1800);
const KEEP: usize = 2;
impl<C> Default for Idle<C> { fn default() -> Self { Self(Mutex::new(HashMap::new())) } }
impl<C> Idle<C> {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<[u8; 32], Vec<(C, Instant, Instant)>>> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
    /// A kept connection and when it was opened; ones idle or old for too long are closed on the way.
    pub fn take(&self, key: &[u8; 32]) -> Option<(C, Instant)> {
        let mut m = self.map();
        let list = m.get_mut(key)?;
        while let Some((c, born, used)) = list.pop() { if used.elapsed() < IDLE && born.elapsed() < LIFE { return Some((c, born)); } }
        None
    }
    pub fn give(&self, key: [u8; 32], c: C, born: Instant) {
        if born.elapsed() >= LIFE { return; }
        let mut m = self.map();
        let list = m.entry(key).or_default();
        if list.len() < KEEP { list.push((c, born, Instant::now())); }
    }
    #[cfg(test)]
    pub fn count(&self, key: &[u8; 32]) -> usize { self.map().get(key).map_or(0, Vec::len) }
    /// Closes connections nobody has used for a while.
    pub fn sweep(&self) {
        let mut m = self.map();
        for list in m.values_mut() { list.retain(|(_, born, used)| used.elapsed() < IDLE && born.elapsed() < LIFE); }
        m.retain(|_, l| !l.is_empty());
    }
}
/// Names a login without keeping its password.
pub fn login_key(t: &Target, password: &str) -> [u8; 32] {
    Sha256::new().chain_update(serde_json::to_vec(t).unwrap_or_default()).chain_update([0]).chain_update(password.as_bytes()).finalize().into()
}
/// Closes idle connections to every kind of source.
pub fn sweep() { postgres::sweep(); mysql::sweep(); sqlserver::sweep(); mongo::sweep(); }

/// How many lookups may run on one source at the same time. More wait their turn, so a busy team, or a
/// connected app, cannot crowd someone's database.
const PER_SOURCE: usize = 4;
static GATES: std::sync::LazyLock<Mutex<HashMap<[u8; 32], Arc<tokio::sync::Semaphore>>>> = std::sync::LazyLock::new(Default::default);

/// Runs one question's query. The text is never sent as given: [`guard::rewrite`] or [`mongo::rewrite`] builds a new one from it.
pub async fn query(kind: Kind, t: &Target, password: &str, allowed: &[Table], text: &str, max_rows: usize) -> Result<Rows> {
    let gate = GATES.lock().unwrap_or_else(|e| e.into_inner()).entry(login_key(t, password)).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(PER_SOURCE))).clone();
    // Files are Elmu's own copy and get longer, their wait for a turn included.
    if kind == Kind::Files {
        let secs = duck::query_seconds();
        let until = Instant::now() + Duration::from_secs(secs);
        let _turn = tokio::time::timeout_at(until.into(), gate.acquire_owned()).await
            .map_err(|_| AppError::bad(format!("Other questions kept these files busy for {secs} seconds, so this one was stopped. Try again in a moment.")))?
            .map_err(AppError::internal)?;
        // Files may need fetching first, the first time. DuckDB has no rights of its own to lean on, so every
        // table in the copy is named to the check.
        return timed(files::LOAD_SECONDS.max(secs) + 5, "The query", files::query(t, password, allowed, text, max_rows, until)).await;
    }
    let _turn = timed(QUERY_SECONDS, "Waiting for other lookups on this source", async { gate.acquire_owned().await.map_err(AppError::internal) }).await?;
    if kind == Kind::Mongodb {
        let plan = mongo::rewrite(text, allowed).map_err(AppError::bad)?;
        return timed(QUERY_SECONDS + 5, "The query", mongo::query(t, password, plan, max_rows)).await;
    }
    let safe = guard::rewrite_among(kind, text, allowed, &[]).map_err(AppError::bad)?;
    timed(QUERY_SECONDS + 5, "The query", async {
        match kind {
            Kind::Postgres => postgres::query(t, password, safe, max_rows).await,
            Kind::Mysql => mysql::query(t, password, safe, max_rows).await,
            Kind::Sqlserver => Box::pin(sqlserver::query(t, password, safe, max_rows)).await,
            Kind::Bigquery => bigquery::query(t, password, safe, max_rows).await,
            Kind::Files | Kind::Mongodb => unreachable!("handled above"),
        }
    }).await
}

/// The query behind a preview: the first rows of one table.
pub fn first_rows(kind: Kind, t: &Table, n: usize) -> String {
    match kind {
        Kind::Mongodb => serde_json::json!({ "collection": t.name, "pipeline": [{ "$limit": n }] }).to_string(),
        Kind::Sqlserver => guard::select_all(kind, t).replacen("SELECT", &format!("SELECT TOP {n}"), 1),
        _ => format!("{} LIMIT {n}", guard::select_all(kind, t)),
    }
}

/// Turns a driver error into something a person can act on, without echoing secrets.
fn connect_error(e: sqlx::Error, t: &Target) -> AppError {
    tracing::warn!("source connection: {e}");
    let at = format!("{}:{}", t.host, t.port);
    AppError::bad(match &e {
        sqlx::Error::Database(d) => match d.code().as_deref() {
            Some("28P01" | "28000") => "The database refused that user and password.".into(),
            Some("3D000" | "42000") => format!("There is no database called “{}”, or this user may not open it.", t.database),
            _ if d.message().contains("Access denied for user") => "The database refused that user and password.".into(),
            _ => format!("The database answered: {}", d.message()),
        },
        sqlx::Error::Tls(_) => "The encrypted connection failed. The server may not offer TLS, or its certificate could not be verified.".into(),
        sqlx::Error::Io(_) => format!("Nothing answered at {at}. Check the host, the port and the firewall."),
        _ => format!("Elmu could not connect to {at}."),
    })
}

fn query_error(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::Database(d) if matches!(d.code().as_deref(), Some("57014")) || (d.message().contains("maximum statement execution time") || d.message().contains("max_statement_time")) =>
            AppError::bad(format!("The query took longer than {QUERY_SECONDS} seconds, so it was stopped.")),
        sqlx::Error::Database(d) => AppError::bad(format!("The database could not run that: {}", d.message())),
        _ => { tracing::warn!("source query: {e}"); AppError::bad("The database connection dropped while reading.") }
    }
}
