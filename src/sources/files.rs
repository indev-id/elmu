//! Files in Amazon S3, or in storage that speaks its API (Cloudflare R2, Google Cloud Storage, MinIO and others).
//!
//! Elmu only lists and downloads. It keeps a copy of the data files (CSV, TSV, Parquet, JSON and Excel) in
//! its data folder, fetching only the files that changed, and loads them into DuckDB: see `duck`. Only the
//! tables whose files changed are loaded again. Questions are answered from that copy. Files that hold the
//! same kind of rows, such as one export per month or a folder split by `year=2024`, become one table.
//! Loading runs in the background: a question never waits more than a few seconds for it.
//! Documents, such as PDF and Word files, are read separately for searching: see `docs`.
use super::{Check, Column, Inspection, Outcome::{Pass, Warn}, Rows, Table, Target, Tls, duck::{self, Format}, guard};
use crate::error::{AppError, Result};
use futures_util::StreamExt;
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};
use serde::Serialize;
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock}, time::{Duration, Instant, SystemTime}};
use tokio::sync::{OwnedMutexGuard, oneshot};
use tokio::io::AsyncWriteExt;

/// Longest time a question or a check takes, including any wait for the files to load.
pub const LOAD_SECONDS: u64 = 180;
/// How long a question waits for a first load before saying it is still going on.
const FIRST_WAIT: Duration = Duration::from_secs(20);
/// How long checking a source waits for its files to load.
const CHECK_WAIT: Duration = Duration::from_secs(150);
const MAX_FILES: usize = 10_000;
/// Spreadsheets and JSON are read into memory, so they stay small. DuckDB streams CSV and Parquet.
const MAX_FILE: u64 = 100 * 1024 * 1024;
const MAX_STREAMED: u64 = 20 * 1024 * 1024 * 1024;
/// The most data one source may keep, in GB: `ELMU_FILES_MAX_GB`, 20 unless set.
fn max_total() -> u64 { std::env::var("ELMU_FILES_MAX_GB").ok().and_then(|g| g.trim().parse::<u64>().ok()).filter(|g| *g > 0).unwrap_or(20) * 1024 * 1024 * 1024 }
/// Changing this loads every copy again.
const ENGINE: &str = "duckdb-3";
/// Most files listed in one source. Data files past `MAX_FILES` are left out of the copy.
pub const MAX_LISTED: usize = 50_000;
/// Most files named in the list of what was left out.
const MAX_SKIPPED_NAMES: usize = 100;
const MAX_ROWS: usize = 2_000_000;
const MAX_COLUMNS: usize = 300;
/// How long a copy is used before Elmu checks whether the files changed.
const FRESH: Duration = Duration::from_secs(300);
const KINDS: &[&str] = &["csv", "tsv", "parquet", "json", "jsonl", "ndjson", "xlsx", "xlsm", "xls"];
/// Files read as text for searching.
const DOCUMENTS: &[&str] = &["pdf", "docx", "pptx", "txt", "md", "markdown", "html", "htm", "text", "rst", "log"];

/// What Elmu does with a file: loads it as a table, reads it as a document, or only lists it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort { Data, Document, Other }
impl Sort {
    pub fn of(key: &str) -> Self {
        let ext = key.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_lowercase()).unwrap_or_default();
        if KINDS.contains(&ext.as_str()) { Sort::Data } else if DOCUMENTS.contains(&ext.as_str()) { Sort::Document } else { Sort::Other }
    }
    pub fn as_str(self) -> &'static str { match self { Sort::Data => "data", Sort::Document => "document", Sort::Other => "other" } }
}

/// Whether a file, by its path inside the source's folder, is in the folders the admin chose.
pub fn wanted(t: &Target, rel: &str) -> bool {
    let under = |f: &String| rel == f || rel.starts_with(&format!("{f}/"));
    (t.include.is_empty() || t.include.iter().any(under)) && !t.exclude.iter().any(under)
}

static DIR: OnceLock<PathBuf> = OnceLock::new();
/// One load at a time per copy, and when each copy was last checked.
static LOCKS: OnceLock<Mutex<HashMap<String, (Arc<tokio::sync::Mutex<()>>, Option<Instant>)>>> = OnceLock::new();

/// Where copies are kept. Called once at start.
pub fn set_dir(dir: PathBuf) { let _ = DIR.set(dir.join("files")); }

fn lock(key: &str) -> (Arc<tokio::sync::Mutex<()>>, Option<Instant>) {
    let mut m = LOCKS.get_or_init(Default::default).lock().expect("lock map");
    m.entry(key.into()).or_insert_with(|| (Default::default(), None)).clone()
}
fn mark_checked(key: &str) {
    if let Some(e) = LOCKS.get_or_init(Default::default).lock().expect("lock map").get_mut(key) { e.1 = Some(Instant::now()); }
}

/// A copy belongs to one bucket, folder and key, so two sources with different rights never share one.
fn copy_key(t: &Target, secret: &str) -> String {
    let h = Sha256::digest(format!("{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}", t.host, t.port, t.database, t.prefix, t.user, secret, t.include.join("\n"), t.exclude.join("\n")));
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}
/// Which copy a source uses. Two sources share one only when they read the same files with the same key.
pub fn key(t: &Target, secret: &str) -> String { copy_key(t, secret) }

/// Where a copy is kept.
fn copy_paths(key: &str) -> Result<duck::Copy> {
    let dir = DIR.get().ok_or_else(|| AppError::internal("file copies have no folder"))?;
    std::fs::create_dir_all(dir).map_err(AppError::internal)?;
    // When it was last used, so copies nobody uses any more can be removed.
    let _ = std::fs::write(dir.join(format!("{key}.used")), b"");
    Ok(duck::Copy::at(dir, key))
}

/// How loading a copy is going: listing, downloading changed files, or loading tables.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Loading {
    pub state: &'static str,
    pub done: usize,
    pub total: usize,
    pub started: Option<chrono::DateTime<chrono::Utc>>,
    /// Why the last load stopped, when it did not finish.
    pub error: Option<String>,
}

static STATUS: OnceLock<Mutex<HashMap<String, Loading>>> = OnceLock::new();
fn set_status(key: &str, f: impl FnOnce(&mut Loading)) {
    let mut m = STATUS.get_or_init(Default::default).lock().expect("status map");
    let s = m.entry(key.into()).or_insert_with(|| Loading { state: "idle", ..Default::default() });
    f(s);
}
fn get_status(key: &str) -> Loading {
    STATUS.get_or_init(Default::default).lock().expect("status map").get(key).cloned().unwrap_or(Loading { state: "idle", ..Default::default() })
}
/// The progress in words, as in "downloading 34 of 120 files".
fn progress(l: &Loading) -> String {
    match l.state {
        "downloading" => format!("downloading {} of {} changed files", l.done, l.total),
        "loading" if l.total > 0 => format!("loading the tables, {} of {} data files done", l.done, l.total),
        "loading" => "loading the tables".into(),
        _ => "listing the files".into(),
    }
}

/// Told the copy's key each time a load changed the tables, so the source's list of tables can follow.
static LOADED: OnceLock<Box<dyn Fn(String) + Send + Sync>> = OnceLock::new();
pub fn on_loaded(f: impl Fn(String) + Send + Sync + 'static) { let _ = LOADED.set(Box::new(f)); }

/// What the source page shows about a source's data files.
#[derive(Debug, Serialize)]
pub struct DataStatus {
    #[serde(flatten)] pub loading: Loading,
    pub loaded_at: Option<chrono::DateTime<chrono::Utc>>,
    pub tables: usize,
    pub files: usize,
    pub skipped: Vec<String>,
}

pub async fn status(t: &Target, secret: &str) -> Result<DataStatus> {
    let key = copy_key(t, secret);
    let copy = copy_paths(&key)?;
    let m = read(&copy).await;
    Ok(DataStatus {
        loading: get_status(&key),
        loaded_at: m.as_ref().and_then(|m| m.loaded_at),
        tables: m.as_ref().map_or(0, |m| m.tables().count()),
        files: m.as_ref().map_or(0, |m| m.files()),
        skipped: m.map(|m| m.skipped).unwrap_or_default(),
    })
}

/// Starts checking the files in the background, unless that is already going on.
pub fn reload(t: &Target, secret: &str) {
    let (gate, _) = lock(&copy_key(t, secret));
    if let Ok(held) = gate.try_lock_owned() { let _ = start(t, secret, held); }
}

/// The tables as last loaded, without checking the files.
pub async fn loaded(t: &Target, secret: &str) -> Result<Inspection> {
    let copy = copy_paths(&copy_key(t, secret))?;
    let m = read(&copy).await.ok_or_else(|| AppError::bad("The files have not been loaded yet."))?;
    let (tables, origins) = described(t, &m);
    Ok(Inspection { checks: vec![], tables, documents: Some(m.documents), origins })
}

async fn read(copy: &duck::Copy) -> Option<duck::Manifest> {
    let c = copy.clone();
    tokio::task::spawn_blocking(move || c.read()).await.ok().flatten()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Object { pub key: String, pub size: u64, pub etag: String, pub modified: Option<chrono::DateTime<chrono::Utc>> }

pub struct Store<'a> { http: reqwest::Client, t: &'a Target, secret: &'a str }

impl<'a> Store<'a> {
    pub fn new(t: &'a Target, secret: &'a str) -> Result<Self> {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(120))
            .danger_accept_invalid_certs(t.tls == Tls::Require).redirect(reqwest::redirect::Policy::none())
            .build().map_err(AppError::internal)?;
        Ok(Self { http, t, secret })
    }

    fn https(&self) -> bool { self.t.tls != Tls::Prefer }

    /// Amazon's own buckets are addressed by name in the host; other stores take the bucket in the path.
    /// An empty key means the bucket itself.
    fn host_and_path(&self, key: &str) -> (String, String) {
        let t = self.t;
        let default = if self.https() { 443 } else { 80 };
        let port = if t.port == default || t.port == 0 { String::new() } else { format!(":{}", t.port) };
        let path = key.split('/').map(encode).collect::<Vec<_>>().join("/");
        if t.host.ends_with("amazonaws.com") && !t.database.contains('.') {
            (format!("{}.{}{port}", t.database, t.host), format!("/{path}"))
        } else if key.is_empty() {
            (format!("{}{port}", t.host), format!("/{}", encode(&t.database)))
        } else {
            (format!("{}{port}", t.host), format!("/{}/{path}", encode(&t.database)))
        }
    }

    /// Signs a GET with AWS Signature Version 4.
    async fn get(&self, key: &str, query: &[(&str, &str)]) -> Result<reqwest::Response> { self.get_within(key, query, None).await }

    /// The same, with its own time limit, for downloads of large files.
    async fn get_within(&self, key: &str, query: &[(&str, &str)], limit: Option<Duration>) -> Result<reqwest::Response> {
        let (host, path) = self.host_and_path(key);
        let mut q: Vec<(String, String)> = query.iter().map(|(k, v)| (encode(k), encode(v))).collect();
        q.sort();
        let qs = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
        let now = chrono::Utc::now();
        let (stamp, day) = (now.format("%Y%m%dT%H%M%SZ").to_string(), now.format("%Y%m%d").to_string());
        let empty = hex(&Sha256::digest(b""));
        let canonical = format!("GET\n{path}\n{qs}\nhost:{host}\nx-amz-content-sha256:{empty}\nx-amz-date:{stamp}\n\nhost;x-amz-content-sha256;x-amz-date\n{empty}");
        let scope = format!("{day}/{}/s3/aws4_request", self.t.region);
        let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hex(&Sha256::digest(canonical.as_bytes())));
        let mut k = hmac(format!("AWS4{}", self.secret).as_bytes(), day.as_bytes());
        for part in [self.t.region.as_bytes(), b"s3", b"aws4_request"] { k = hmac(&k, part); }
        let sig = hex(&hmac(&k, to_sign.as_bytes()));
        let auth = format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature={sig}", self.t.user);
        let url = format!("{}://{host}{path}{}{qs}", if self.https() { "https" } else { "http" }, if qs.is_empty() { "" } else { "?" });
        let mut req = self.http.get(url).header("x-amz-date", &stamp).header("x-amz-content-sha256", &empty).header("authorization", auth);
        if let Some(l) = limit { req = req.timeout(l); }
        let r = req.send().await.map_err(|e| self.send_error(e))?;
        if r.status().is_success() { return Ok(r); }
        let status = r.status();
        let body = r.text().await.unwrap_or_default();
        Err(self.refused(status, &body))
    }

    fn send_error(&self, e: reqwest::Error) -> AppError {
        tracing::warn!("storage: {e}");
        AppError::bad(if e.is_timeout() { "The storage took too long to answer.".to_string() }
            else { format!("Nothing answered at {}:{}. Check the endpoint, the port and HTTPS.", self.t.host, self.t.port) })
    }

    fn refused(&self, status: reqwest::StatusCode, body: &str) -> AppError {
        let code = tag(body, "Code").unwrap_or_default();
        tracing::warn!("storage refused: {status} {code}");
        AppError::bad(match code.as_str() {
            "InvalidAccessKeyId" | "SignatureDoesNotMatch" | "InvalidToken" | "ExpiredToken" => "The storage refused that access key and secret.".into(),
            "AccessDenied" | "AllAccessDisabled" => "That key may not list or read this bucket.".into(),
            "NoSuchBucket" => format!("There is no bucket called “{}”.", self.t.database),
            "AuthorizationHeaderMalformed" | "IllegalLocationConstraintException" | "PermanentRedirect" => "The bucket is in another region. Check the region.".into(),
            _ if status.is_redirection() => "The bucket is in another region or at another endpoint. Check both.".into(),
            _ => format!("The storage answered with error {}{}.", status.as_u16(), if code.is_empty() { String::new() } else { format!(" ({code})") }),
        })
    }

    pub async fn list(&self) -> Result<Vec<Object>> {
        let mut out = vec![];
        let mut token = String::new();
        loop {
            let mut q = vec![("list-type", "2"), ("prefix", self.t.prefix.as_str()), ("max-keys", "1000")];
            if !token.is_empty() { q.push(("continuation-token", token.as_str())); }
            let body = self.get("", &q).await?.text().await.map_err(|e| self.send_error(e))?;
            for c in tags(&body, "Contents") {
                let (Some(key), Some(size)) = (tag(c, "Key"), tag(c, "Size").and_then(|s| s.parse().ok())) else { continue };
                let modified = tag(c, "LastModified").and_then(|m| chrono::DateTime::parse_from_rfc3339(&m).ok()).map(|m| m.with_timezone(&chrono::Utc));
                out.push(Object { key, size, etag: tag(c, "ETag").unwrap_or_default().trim_matches('"').to_string(), modified });
            }
            match (tag(&body, "IsTruncated").as_deref(), tag(&body, "NextContinuationToken")) {
                (Some("true"), Some(next)) if out.len() < MAX_LISTED => token = next,
                _ => break,
            }
        }
        Ok(out)
    }

    /// Downloads a file to disk as it arrives, so a large one never sits in memory.
    async fn download_to(&self, o: &Object, dest: &Path) -> Result<()> {
        let mut r = self.get_within(&o.key, &[], Some(Duration::from_secs(3_600))).await?;
        let disk = |e: std::io::Error| { tracing::error!("files: saving {}: {e}", dest.display()); AppError::bad(format!("Elmu could not save it in its data folder: {e}")) };
        if let Some(d) = dest.parent() { tokio::fs::create_dir_all(d).await.map_err(disk)?; }
        // Each file has its own part file, as several download into one folder at once.
        let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let part = dest.with_file_name(format!(".elmu-{name}.part"));
        let mut f = tokio::fs::File::create(&part).await.map_err(disk)?;
        while let Some(chunk) = r.chunk().await.map_err(|e| self.send_error(e))? { f.write_all(&chunk).await.map_err(disk)?; }
        f.flush().await.map_err(disk)?;
        drop(f);
        tokio::fs::rename(&part, dest).await.map_err(disk)
    }

    /// Downloads a file, stopping if it turns out larger than `max` bytes.
    pub async fn download_up_to(&self, o: &Object, max: u64) -> Result<Vec<u8>> {
        let mut r = self.get(&o.key, &[]).await?;
        let mut out = Vec::with_capacity(o.size.min(max) as usize);
        while let Some(chunk) = r.chunk().await.map_err(|e| self.send_error(e))? {
            out.extend_from_slice(&chunk);
            if out.len() as u64 > max { return Err(AppError::bad(format!("It is larger than {} MB.", max / (1024 * 1024)))); }
        }
        Ok(out)
    }
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}
fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
/// Percent-encodes everything but the unreserved characters, as the signature needs.
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The text of the first element with this name. Enough XML for S3's answers.
fn tag(xml: &str, name: &str) -> Option<String> {
    let start = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let end = start + xml[start..].find(&format!("</{name}>"))?;
    Some(unescape(&xml[start..end]))
}
fn tags<'x>(xml: &'x str, name: &str) -> Vec<&'x str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let mut out = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        out.push(&after[..j]);
        rest = &after[j + close.len()..];
    }
    out
}
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// A name SQL can use without quotes: lower case, letters, digits and underscores.
pub(super) fn plain_name(s: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() { out.push(c) } else if !out.ends_with('_') { out.push('_') }
    }
    let out = out.trim_matches('_').chars().take(60).collect::<String>();
    if out.is_empty() { fallback.into() } else if out.starts_with(|c: char| c.is_ascii_digit()) { format!("t_{out}") } else { out }
}
pub(super) fn unique(name: String, taken: &mut Vec<String>) -> String {
    let mut n = name.clone();
    let mut i = 2;
    // Names DuckDB keeps for itself, and Elmu's own, are never given to a table.
    while taken.contains(&n) || ["sqlite_", "_elmu", "duckdb_", "pg_", "pragma_", "information_schema"].iter().any(|p| n.starts_with(p)) { n = format!("{name}_{i}"); i += 1; }
    taken.push(n.clone());
    n
}

/// One table read from a spreadsheet or JSON file, before it goes into DuckDB.
pub(super) struct Sheet { pub name: String, pub source: String, pub headers: Vec<String>, pub rows: Vec<Vec<Cell>> }
#[derive(Clone)]
pub(super) enum Cell { Null, Int(i64), Real(f64), Text(String) }

/// The type a column gets: whole numbers, numbers, or text when any value is text.
pub(super) fn column_kind<'c>(cells: impl Iterator<Item = &'c Cell>) -> &'static str {
    let (mut int, mut real, mut any) = (true, true, false);
    for c in cells {
        match c { Cell::Null => continue, Cell::Int(_) => {}, Cell::Real(_) => int = false, Cell::Text(_) => { int = false; real = false } }
        any = true;
    }
    if !any { "text" } else if int { "integer" } else if real { "real" } else { "text" }
}

/// Reads the files DuckDB does not read itself.
pub(super) fn read_sheets(bytes: &[u8], format: Format, name: String, rel: &str) -> std::result::Result<Vec<Sheet>, String> {
    match format {
        Format::Json => read_json(bytes, false, name, rel.into()).map(|s| vec![s]),
        Format::Lines => read_json(bytes, true, name, rel.into()).map(|s| vec![s]),
        Format::Excel => read_excel(bytes, &name, rel),
        Format::Csv | Format::Tsv => read_delimited(bytes, format == Format::Tsv, name, rel.into()).map(|s| vec![s]),
        Format::Parquet => Err("Parquet is read by DuckDB".into()),
    }
}

fn cell_from_text(s: &str) -> Cell {
    let s = s.trim();
    if s.is_empty() { return Cell::Null; }
    // Leading zeros mean a code, such as a zip code, so it stays text.
    let code = s.len() > 1 && s.trim_start_matches('-').starts_with('0') && !s.trim_start_matches('-').starts_with("0.");
    if code { return Cell::Text(s.to_string()); }
    if let Ok(n) = s.parse::<i64>() { return Cell::Int(n); }
    match s.parse::<f64>() {
        Ok(f) if f.is_finite() && s.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) => Cell::Real(f),
        _ => Cell::Text(s.to_string()),
    }
}

fn cell_from_json(v: &Value) -> Cell {
    match v {
        Value::Null => Cell::Null,
        Value::Bool(b) => Cell::Text(b.to_string()),
        Value::Number(n) => n.as_i64().map(Cell::Int).or_else(|| n.as_f64().map(Cell::Real)).unwrap_or(Cell::Null),
        Value::String(s) => Cell::Text(s.clone()),
        other => Cell::Text(other.to_string()),
    }
}

fn read_delimited(bytes: &[u8], tab: bool, name: String, source: String) -> std::result::Result<Sheet, String> {
    let mut r = csv::ReaderBuilder::new().delimiter(if tab { b'\t' } else { b',' }).flexible(true).from_reader(bytes);
    let headers: Vec<String> = r.headers().map_err(|e| e.to_string())?.iter().map(|h| h.trim_start_matches('\u{feff}').to_string()).collect();
    let mut rows = vec![];
    for rec in r.records() {
        let rec = rec.map_err(|e| e.to_string())?;
        rows.push((0..headers.len()).map(|i| rec.get(i).map_or(Cell::Null, cell_from_text)).collect());
        if rows.len() >= MAX_ROWS { break; }
    }
    Ok(Sheet { name, source, headers, rows })
}

fn read_json(bytes: &[u8], lines: bool, name: String, source: String) -> std::result::Result<Sheet, String> {
    let items: Vec<Value> = if lines {
        bytes.split(|b| *b == b'\n').filter(|l| !l.iter().all(u8::is_ascii_whitespace)).take(MAX_ROWS)
            .map(|l| serde_json::from_slice(l).map_err(|e| e.to_string())).collect::<std::result::Result<_, _>>()?
    } else {
        match serde_json::from_slice::<Value>(bytes).map_err(|e| e.to_string())? {
            Value::Array(a) => a,
            // An object holding one list, such as {"data": [...]}, is read as that list.
            Value::Object(m) => match m.values().find(|v| v.is_array()) { Some(Value::Array(a)) => a.clone(), _ => vec![Value::Object(m)] },
            _ => return Err("it is not a list of records".into()),
        }
    };
    let mut headers: Vec<String> = vec![];
    for it in &items { if let Value::Object(m) = it { for k in m.keys() { if !headers.contains(k) && headers.len() < MAX_COLUMNS { headers.push(k.clone()); } } } }
    if headers.is_empty() { headers.push("value".into()); }
    let rows = items.iter().take(MAX_ROWS).map(|it| match it {
        Value::Object(m) => headers.iter().map(|h| m.get(h).map_or(Cell::Null, cell_from_json)).collect(),
        v => { let mut r = vec![Cell::Null; headers.len()]; r[0] = cell_from_json(v); r }
    }).collect();
    Ok(Sheet { name, source, headers, rows })
}

fn read_excel(bytes: &[u8], name: &str, source: &str) -> std::result::Result<Vec<Sheet>, String> {
    use calamine::{Data, DataType, Reader, open_workbook_auto_from_rs};
    let mut wb = open_workbook_auto_from_rs(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let names = wb.sheet_names().to_vec();
    let mut out = vec![];
    for sheet in names.iter().take(20) {
        let Ok(range) = wb.worksheet_range(sheet) else { continue };
        let mut it = range.rows();
        let Some(head) = it.next() else { continue };
        let headers: Vec<String> = head.iter().map(|c| c.to_string()).collect();
        let rows: Vec<Vec<Cell>> = it.take(MAX_ROWS).map(|r| (0..headers.len()).map(|i| match r.get(i) {
            None | Some(Data::Empty) | Some(Data::Error(_)) => Cell::Null,
            Some(Data::Int(n)) => Cell::Int(*n),
            Some(Data::Float(f)) if f.fract() == 0.0 && f.abs() < 9e15 => Cell::Int(*f as i64),
            Some(Data::Float(f)) => Cell::Real(*f),
            Some(Data::Bool(b)) => Cell::Text(b.to_string()),
            Some(d @ Data::DateTime(_)) => d.as_datetime().map_or(Cell::Null, |t| Cell::Text(t.format("%Y-%m-%d %H:%M:%S").to_string().trim_end_matches(" 00:00:00").to_string())),
            Some(d) => cell_from_text(&d.to_string()),
        }).collect()).collect();
        let table = if names.len() == 1 { name.to_string() } else { format!("{name}_{}", plain_name(sheet, "sheet")) };
        out.push(Sheet { name: table, source: format!("{source}, sheet {sheet}"), headers, rows });
    }
    Ok(out)
}

/// A file's path inside the source's folder.
pub fn relative(t: &Target, key: &str) -> String { key.strip_prefix(&t.prefix).unwrap_or(key).trim_start_matches('/').to_string() }

/// Loads in the background, holding the copy's lock until done. The receiver hears how it ended.
fn start(t: &Target, secret: &str, held: OwnedMutexGuard<()>) -> oneshot::Receiver<Result<()>> {
    let (tx, rx) = oneshot::channel();
    let (t, secret) = (t.clone(), secret.to_string());
    tokio::spawn(async move {
        let key = copy_key(&t, &secret);
        set_status(&key, |s| *s = Loading { state: "listing", started: Some(chrono::Utc::now()), ..Default::default() });
        let r = load(&t, &secret).await;
        set_status(&key, |s| { s.state = "idle"; s.error = r.as_ref().err().map(|e| e.1.clone()); });
        drop(held);
        if let Err(e) = &r { tracing::warn!("files: could not bring a copy up to date: {}", e.1); }
        if matches!(r, Ok(true)) && let Some(f) = LOADED.get() { f(key) }
        let _ = tx.send(r.map(|_| ()));
    });
    rx
}

/// A copy ready to read, and whether a load was still going on when Elmu stopped waiting for it.
struct Ready { copy: duck::Copy, manifest: Option<duck::Manifest>, loading: bool }

/// Gets a copy to read. A copy that exists is used straight away: when it may be out of date, it is brought
/// up to date in the background, so a question never waits for a large load. With no copy yet, a question
/// waits a little for the first load and then says it is still going on. `force` checks the files now and
/// waits longer, as checking a source does; a load it stops waiting for carries on.
async fn ready(t: &Target, secret: &str, force: bool) -> Result<Ready> {
    let key = copy_key(t, secret);
    let copy = copy_paths(&key)?;
    let (gate, checked) = lock(&key);
    let have = read(&copy).await;
    if !force && let Some(m) = have {
        if !checked.is_some_and(|c| c.elapsed() < FRESH) && let Ok(held) = gate.clone().try_lock_owned() { let _ = start(t, secret, held); }
        return Ok(Ready { copy, manifest: Some(m), loading: false });
    }
    let wait = if force { CHECK_WAIT } else { FIRST_WAIT };
    let until = tokio::time::Instant::now() + wait;
    // A check waits for a load already going on to end, then starts its own, so the files are listed now.
    let rx = if force {
        tokio::time::timeout_at(until, gate.clone().lock_owned()).await.ok().map(|held| start(t, secret, held))
    } else {
        gate.clone().try_lock_owned().ok().map(|held| start(t, secret, held))
    };
    let ended: Option<Result<()>> = match rx {
        Some(rx) => tokio::time::timeout_at(until, rx).await.ok().map(|r| r.unwrap_or_else(|_| Err(AppError::internal("the load stopped")))),
        None => tokio::time::timeout_at(until, gate.lock()).await.ok().map(|_| Ok(())),
    };
    if let Some(Err(e)) = ended { return Err(e); }
    let loading = ended.is_none();
    let manifest = read(&copy).await;
    if manifest.is_none() && !force {
        let s = get_status(&key);
        return Err(AppError::bad(if loading {
            format!("Elmu is still loading this source's files for the first time ({}). Try again in a few minutes.", progress(&s))
        } else {
            s.error.unwrap_or_else(|| "The files could not be loaded.".into())
        }));
    }
    Ok(Ready { copy, manifest, loading })
}

/// Brings the copy up to date. Call it holding the source's lock. Says whether the tables changed.
async fn load(t: &Target, secret: &str) -> Result<bool> {
    let key = copy_key(t, secret);
    let copy = copy_paths(&key)?;
    let mirror = copy.mirror.clone();
    let store = Store::new(t, secret)?;
    let listed = store.list().await?;
    let mut skipped_files = vec![];
    let mut skip = |s: String| if skipped_files.len() < MAX_SKIPPED_NAMES { skipped_files.push(s) };
    let mut picked = vec![];
    let mut total = 0;
    let mut documents = 0;
    let mut others = vec![];
    let mut other_count = 0;
    let limit = max_total();
    for o in listed {
        if o.key.ends_with('/') { continue; }
        let rel = relative(t, &o.key);
        if !wanted(t, &rel) { continue; }
        match Sort::of(&o.key) {
            Sort::Data => {}
            Sort::Document => { documents += 1; continue }
            Sort::Other => { other_count += 1; if others.len() < 10 { others.push(rel) } continue }
        }
        let format = Format::of(&rel).unwrap_or(Format::Csv);
        let max = if format.native() { MAX_STREAMED } else { MAX_FILE };
        if !duck::safe_path(&rel) { skip(format!("{rel} (its name has characters such as * ? [ that cannot be read)")); continue; }
        if o.size > max { skip(format!("{rel} (over {} MB)", max / (1024 * 1024))); continue; }
        if picked.len() >= MAX_FILES || total + o.size > limit { skip(format!("{rel} (over the limit of {MAX_FILES} files or {} GB)", limit / (1024 * 1024 * 1024))); continue; }
        total += o.size;
        picked.push((rel, o));
    }
    let signature = hex(&Sha256::digest(format!("{ENGINE}\n{}", picked.iter().map(|(_, o)| format!("{}\0{}\0{}\n", o.key, o.etag, o.size)).collect::<String>()).as_bytes()));
    // A copy made before Elmu worked out the tables' dates goes on, keeping every table, to add them.
    if let Some(mut m) = read(&copy).await && m.signature == signature && m.complete(&copy) && !m.needs_ranges() {
        // Only documents or other files changed: the tables stay as they are.
        if (m.documents, &m.others, m.other_count) != (documents, &others, other_count) {
            (m.documents, m.others, m.other_count) = (documents, others, other_count);
            let c = copy.clone();
            tokio::task::spawn_blocking(move || duck::write(&c, &m)).await.map_err(AppError::internal)??;
        }
        mark_checked(&key);
        return Ok(false);
    }

    // Fetch only what changed since the last time.
    // Named for its version: a new name fetches every file again, as when an older copy may be wrong.
    let list_path = mirror.join(".elmu-files-2.json");
    let had: HashMap<String, String> = std::fs::read(&list_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let stamp = |o: &Object| format!("{}\0{}", o.etag, o.size);
    let mut have: HashMap<String, String> = HashMap::new();
    let changed = picked.iter().filter(|(rel, o)| had.get(rel) != Some(&stamp(o)) || !mirror.join(rel).metadata().is_ok_and(|m| m.len() == o.size)).count();
    set_status(&key, |s| { s.state = "downloading"; s.done = 0; s.total = changed; });
    // The downloads are listed first, so the stream holds plain futures and can run on any thread.
    let jobs: Vec<_> = picked.iter().map(|(rel, o)| fetch(&store, rel, o, mirror.join(rel), had.get(rel) == Some(&stamp(o)))).collect();
    let mut stream = futures_util::stream::iter(jobs).buffer_unordered(4);
    let mut ready = vec![];
    let mut failed = false;
    let mut got = 0;
    while let Some((rel, r, fetched)) = stream.next().await {
        if fetched { got += 1; set_status(&key, |s| s.done = got.min(changed)); }
        match r {
            Ok(()) => { if let Some((_, o)) = picked.iter().find(|(r, _)| *r == rel) { have.insert(rel.clone(), stamp(o)); } ready.push(rel) }
            Err(e) => { failed = true; skip(format!("{rel} ({e})")) }
        }
    }
    drop(stream);
    // A copy missing files that could not be fetched is tried again at the next check.
    let signature = if failed { format!("{signature}-incomplete") } else { signature };
    let gone: Vec<PathBuf> = had.keys().filter(|r| !have.contains_key(*r)).map(|r| mirror.join(r)).collect();
    std::fs::create_dir_all(&mirror).map_err(AppError::internal)?;
    std::fs::write(&list_path, serde_json::to_vec(&have).unwrap_or_default()).map_err(AppError::internal)?;

    set_status(&key, |s| { s.state = "loading"; s.done = 0; s.total = 0; });
    ready.sort();
    let groups = duck::groups(&ready);
    let base = duck::Manifest { signature, skipped: skipped_files, documents, others, other_count, ..Default::default() };
    let k = key.clone();
    let built = tokio::task::spawn_blocking(move || duck::build(&copy, &groups, &have, base, &|done, total| set_status(&k, |s| { s.done = done; s.total = total; })))
        .await.map_err(AppError::internal).and_then(|r| r);
    // Files gone from the storage are deleted only now: Parquet files are read where they are, so questions
    // may read them until the new list of tables is in place.
    for p in gone { let _ = std::fs::remove_file(p); }
    built?;
    mark_checked(&key);
    Ok(true)
}

/// Downloads one file to the mirror, unless the copy there is already this version of it.
/// Also says whether it was downloaded.
async fn fetch(store: &Store<'_>, rel: &str, o: &Object, dest: PathBuf, same: bool) -> (String, std::result::Result<(), String>, bool) {
    if same && dest.metadata().is_ok_and(|m| m.len() == o.size) { return (rel.to_string(), Ok(()), false); }
    (rel.to_string(), store.download_to(o, &dest).await.map_err(|e| e.1), true)
}

/// The tables in a copy, and where each came from.
fn described(t: &Target, m: &duck::Manifest) -> (Vec<Table>, HashMap<String, String>) {
    let mut tables = vec![];
    let mut origins = HashMap::new();
    for l in m.tables() {
        let columns = l.columns.iter().map(|(n, kind)| {
            // The heading as written in the file is the first note, when it differs from the name.
            let note = l.headers.iter().find(|(x, _)| x == n).map(|(_, h)| h.clone()).filter(|h| !h.is_empty() && h != n).unwrap_or_default();
            let range = l.ranges.iter().flatten().find(|r| r.0 == *n).map(|r| (r.1.clone(), r.2.clone()));
            Column { name: n.clone(), kind: kind.clone(), masked: false, note, range }
        }).collect();
        origins.insert(l.name.clone(), l.origin.clone());
        tables.push(Table { schema: t.database.clone(), name: l.name.clone(), approx_rows: Some(l.rows), columns, note: l.source.clone() });
    }
    tables.sort_by(|a, b| a.name.cmp(&b.name));
    (tables, origins)
}

pub async fn inspect(t: &Target, secret: &str) -> Result<Inspection> {
    let r = ready(t, secret, true).await?;
    let key = copy_key(t, secret);
    let m = r.manifest.unwrap_or_default();
    let (tables, origins) = described(t, &m);
    let (skipped, documents) = (m.skipped.clone(), m.documents);
    let mut checks = vec![
        Check::new(Pass, "Elmu only reads files", "It lists and downloads them, and never uploads, changes or deletes anything"),
        Check::new(Warn, "Use a key that can only read", "Storage keys cannot be checked for write rights. Give Elmu one limited to reading this bucket."),
    ];
    checks.push(match t.tls {
        Tls::Verify => Check::new(Pass, "Traffic is encrypted", "HTTPS, certificate verified"),
        Tls::Require => Check::new(Pass, "Traffic is encrypted", "HTTPS, certificate not verified"),
        Tls::Prefer => Check::new(Warn, "Traffic is not encrypted", "Plain HTTP. Fine on a private network; avoid it across the internet"),
    });
    checks.push(Check::new(Pass, "Questions use a private copy",
        "Elmu keeps a copy of the data files and loads them into its own database, with no way to reach files or the internet from a question. Changed files are fetched again, checked every 5 minutes"));
    if r.loading {
        checks.push(Check::new(Warn, "Still loading the files", format!("Elmu is {}. It carries on in the background; new tables are added, not shared, when it is done.", progress(&get_status(&key)))));
    }
    if documents > 0 {
        checks.push(Check::new(Pass, &format!("{documents} {} to search", if documents == 1 { "document" } else { "documents" }),
            "PDF, Word, PowerPoint and text files are read in the background, with personal details hidden, so the AI can find what's in them"));
    }
    if !skipped.is_empty() {
        let n = skipped.len();
        let shown = skipped.iter().take(4).cloned().collect::<Vec<_>>().join("; ");
        checks.push(Check::new(Warn, &format!("{n} {} left out", if n == 1 { "file was" } else { "files were" }), format!("{shown}{}", if n > 4 { "; and more" } else { "" })));
    }
    if m.other_count > 0 {
        let n = m.other_count;
        let shown = m.others.iter().take(4).cloned().collect::<Vec<_>>().join("; ");
        checks.push(Check::new(Pass, &format!("{n} other {} listed, not read", if n == 1 { "file is" } else { "files are" }),
            format!("Such as {shown}{}. The AI can tell they are there, but not what is in them", if n > 4 { "; and more" } else { "" })));
    }
    Ok(Inspection { checks, tables, documents: Some(documents), origins })
}

/// Runs a question on the copy. The check sees every table in the copy, so a name a query makes up can
/// never be one of them.
pub async fn query(t: &Target, secret: &str, allowed: &[Table], text: &str, max: usize, until: std::time::Instant) -> Result<Rows> {
    let r = ready(t, secret, false).await?;
    let waiting = r.manifest.as_ref().map_or(0, |m| m.waiting);
    let (copy, allowed, text) = (r.copy, allowed.to_vec(), text.to_string());
    let got = tokio::task::spawn_blocking(move || duck::query(&copy, |names| guard::rewrite_among(super::Kind::Files, &text, &allowed, names).map_err(AppError::bad), max, until))
        .await.map_err(AppError::internal)?;
    // During a first load, the tables ready so far answer; one still loading is not missing.
    match got {
        Err(e) if waiting > 0 && e.1.contains("does not exist") => Err(AppError::bad(format!(
            "Elmu is still loading this source's files for the first time ({}), and a table this question needs is not ready yet. Tables already loaded can be asked about now; try again in a few minutes for the rest.",
            progress(&get_status(&copy_key(t, secret)))))),
        r => r,
    }
}

/// Removes copies no source has used for a while. Their files are fetched again when needed.
pub fn tidy() {
    let Some(dir) = DIR.get() else { return };
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let old = |p: &Path| p.metadata().and_then(|m| m.modified()).ok().and_then(|m| SystemTime::now().duration_since(m).ok()).is_some_and(|d| d > Duration::from_secs(7 * 86_400));
    for e in list.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        // Copies made before this layout, and loads that stopped halfway.
        if name.ends_with(".sqlite") || name.ends_with(".duckdb") || name.ends_with(".duckdb.wal") || (name.contains(".new") && old(&p)) { let _ = std::fs::remove_file(&p); continue; }
        if let Some(key) = name.strip_suffix(".used") && old(&p) {
            let copy = duck::Copy::at(dir, key);
            duck::close(&copy);
            let _ = std::fs::remove_file(&copy.list);
            let _ = std::fs::remove_dir_all(&copy.parts);
            let _ = std::fs::remove_dir_all(&copy.mirror);
            let _ = std::fs::remove_dir_all(copy.parts.with_extension("tmp"));
            let _ = std::fs::remove_file(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_amazon() {
        // The example from Amazon's Signature Version 4 documentation.
        let k = [b"20130524".as_slice(), b"us-east-1", b"s3", b"aws4_request"].iter()
            .fold(b"AWS4wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_vec(), |k, p| hmac(&k, p));
        let to_sign = "AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n7344ae5b7ee6c3e7e6b0fe0640412a37625d1fbfff95c48bbb2dc43964946972";
        assert_eq!(hex(&hmac(&k, to_sign.as_bytes())), "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41");
        assert_eq!(encode("a b/ü~"), "a%20b%2F%C3%BC~");
    }

    #[test]
    fn reads_listings() {
        let xml = "<ListBucketResult><IsTruncated>true</IsTruncated><Contents><Key>a/b &amp; c.csv</Key><Size>12</Size><ETag>&quot;x&quot;</ETag></Contents><Contents><Key>d.json</Key><Size>3</Size></Contents><NextContinuationToken>t1</NextContinuationToken></ListBucketResult>";
        assert_eq!(tags(xml, "Contents").len(), 2);
        assert_eq!(tag(tags(xml, "Contents")[0], "Key").unwrap(), "a/b & c.csv");
        assert_eq!(tag(xml, "NextContinuationToken").unwrap(), "t1");
    }

    #[test]
    fn names_and_types() {
        assert_eq!(plain_name("Sales/2024 Orders (EU)", "x"), "sales_2024_orders_eu");
        assert_eq!(plain_name("2024", "x"), "t_2024");
        assert_eq!(plain_name("***", "column_3"), "column_3");
        assert!(matches!(cell_from_text("00123"), Cell::Text(_)));
        assert!(matches!(cell_from_text("123"), Cell::Int(123)));
        assert!(matches!(cell_from_text("0.5"), Cell::Real(_)));
        assert!(matches!(cell_from_text("12.5"), Cell::Real(_)));
        assert!(matches!(cell_from_text("2024-01-02"), Cell::Text(_)));
        let s = read_delimited(b"\xef\xbb\xbfOrder ID,Total\n1,2.5\n2,\n", false, "o".into(), "o.csv".into()).unwrap();
        assert_eq!(s.headers, ["Order ID", "Total"]);
        assert_eq!(column_kind(s.rows.iter().map(|r| &r[1])), "real");
        let j = read_json(br#"{"data": [{"a": 1, "b": {"c": 2}}, {"a": 2.5}]}"#, false, "j".into(), "j.json".into()).unwrap();
        assert_eq!(j.headers, ["a", "b"]);
        assert_eq!(column_kind(j.rows.iter().map(|r| &r[0])), "real");
    }

    #[test]
    fn reads_every_sheet() {
        let s = read_excel(include_bytes!("testdata/sheet.xlsx"), "book", "book.xlsx").unwrap();
        assert_eq!(s.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["book_sales", "book_store_list"]);
        assert_eq!(s[0].headers, ["Day", "Units", "Price"]);
        assert!(matches!(&s[0].rows[0][0], Cell::Text(d) if d == "2025-01-01"), "{:?}", s[0].rows[0].iter().map(|c| match c { Cell::Text(t) => t.clone(), _ => "?".into() }).collect::<Vec<_>>());
        assert!(matches!(s[0].rows[0][1], Cell::Int(3)) && matches!(s[0].rows[0][2], Cell::Real(_)));
        assert!(matches!(&s[1].rows[0][1], Cell::Text(z) if z == "01234"));
    }
}
