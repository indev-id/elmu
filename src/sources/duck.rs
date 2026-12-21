//! Data files run on DuckDB, built into Elmu.
//!
//! Elmu keeps a copy of a source's data files on disk, the mirror, and downloads only the files that
//! changed. It loads them into one DuckDB database per source. Questions read that database with files,
//! the network and extensions turned off, so a query sees the loaded tables and nothing else.

use super::files::{Cell, Sheet, column_kind, plain_name, read_sheets, unique};
use super::{Collector, Rows};
use crate::error::{AppError, Result};
use duckdb::{Config, Connection, appender_params_from_iter, types::{TimeUnit, Value as D}};
use serde_json::Value;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, HashMap}, path::{Path, PathBuf}, sync::mpsc, time::{Duration, Instant}};

/// The column that names the file each row came from, in a table made from several files.
pub const FILE_COLUMN: &str = "source_file";
const MAX_COLUMNS: usize = 300;
const THREADS: i64 = 4;

/// How much memory one query or load may use before DuckDB writes to disk or stops.
fn memory() -> String { std::env::var("ELMU_FILES_MEMORY").ok().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "2GB".into()) }

/// How long a question on files may take, its wait for a turn included: `ELMU_FILES_QUERY_SECONDS`, 120 unless
/// set. Longer than for databases, as the copy is Elmu's own: a long question slows no one's database, and
/// several large ones at once share the machine instead of failing.
pub fn query_seconds() -> u64 {
    std::env::var("ELMU_FILES_QUERY_SECONDS").ok().and_then(|s| s.trim().parse::<u64>().ok()).filter(|s| *s > 0).unwrap_or(120).clamp(10, 3_600)
}
fn too_long() -> AppError { AppError::bad(format!("The question took longer than {} seconds, so it was stopped.", query_seconds())) }

/// How a file is read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Format { Csv, Tsv, Parquet, Json, Lines, Excel }

impl Format {
    pub fn of(rel: &str) -> Option<Format> {
        let name = rel.rsplit('/').next()?;
        let ext = name.rsplit_once('.')?.1.to_lowercase();
        Some(match ext.as_str() {
            "csv" => Format::Csv,
            "tsv" => Format::Tsv,
            "parquet" => Format::Parquet,
            "json" => Format::Json,
            "jsonl" | "ndjson" => Format::Lines,
            "xlsx" | "xlsm" | "xls" => Format::Excel,
            _ => return None,
        })
    }
    /// DuckDB reads these itself: many files at once, without holding them in memory.
    pub fn native(self) -> bool { matches!(self, Format::Csv | Format::Tsv | Format::Parquet) }
}

/// Files that become one table.
#[derive(Debug, PartialEq)]
/// `origin` is what the files have in common, so it stays the same as files come and go.
/// `chunk` marks a share of a large folder's files, loaded on its own.
pub struct Group { pub name: String, pub origin: String, pub format: Format, pub files: Vec<String>, pub hive: bool, pub chunk: bool }

/// A `key=value` folder, as Spark, Hive and most data tools split large tables.
fn partition(seg: &str) -> bool {
    seg.split_once('=').is_some_and(|(k, v)| !k.is_empty() && !v.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
}

/// The path with every run of digits as `#`, so `orders_2024_01.csv` and `orders_2024_02.csv` match.
fn numbers_out(rel: &str) -> String {
    let mut out = String::new();
    for c in rel.chars() {
        if c.is_ascii_digit() { if !out.ends_with('#') { out.push('#') } } else { out.push(c) }
    }
    out
}

fn stem(s: &str) -> &str {
    let (dir, name) = s.rsplit_once('/').map_or(("", s), |(d, n)| (d, n));
    let base = name.rsplit_once('.').map_or(name, |(n, _)| n);
    if dir.is_empty() { base } else { &s[..dir.len() + 1 + base.len()] }
}

/// Puts files that hold the same kind of rows in one table: files split into `key=value` folders, and
/// files whose paths differ only in numbers, such as one export per day or month. Any other file is a
/// table of its own, named after its path, as before.
pub fn groups(files: &[String]) -> Vec<Group> {
    let mut by: BTreeMap<(String, Format, bool), Vec<String>> = BTreeMap::new();
    for rel in files {
        let Some(format) = Format::of(rel) else { continue };
        let segs: Vec<&str> = rel.split('/').collect();
        let dirs = &segs[..segs.len() - 1];
        let key = if !format.native() {
            (rel.clone(), format, false)
        } else if let Some(i) = dirs.iter().position(|s| partition(s)) {
            (dirs[..i].join("/"), format, true)
        } else {
            (numbers_out(rel), format, false)
        };
        by.entry(key).or_default().push(rel.clone());
    }
    let mut out: Vec<Group> = by.into_iter().map(|((pattern, format, hive), mut files)| {
        files.sort();
        let origin = format!("{format:?}:{}{pattern}", if hive { "hive:" } else { "" });
        let name = if hive {
            let file = stem(&files[0]).rsplit('/').next().unwrap_or_default();
            let folder = if pattern.is_empty() { numbers_out(file).replace('#', "") } else { pattern };
            plain_name(&folder, "data")
        } else if files.len() == 1 {
            plain_name(stem(&files[0]), "file")
        } else {
            plain_name(&stem(&pattern).replace('#', ""), "data")
        };
        Group { name, origin, format, files, hive, chunk: false }
    }).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.files.cmp(&b.files)));
    out
}

/// Whether a path can be kept in the mirror as it is: no way up and out of the folder, and nothing
/// DuckDB would take as a pattern for several files.
pub fn safe_path(rel: &str) -> bool {
    !rel.is_empty() && !rel.contains(['*', '?', '[', ']', '{', '}', '\\', '\0'])
        && rel.split('/').all(|s| !s.is_empty() && s != "." && s != ".." && !s.starts_with(".elmu"))
}

/// What a group is, for a note or a message: its file, or how many files and where.
pub fn describe(g: &Group) -> String {
    match g.files.as_slice() {
        [one] => one.clone(),
        many => {
            let folder = many[0].rsplit_once('/').map_or("the top folder".to_string(), |(d, _)| format!("{d}/"));
            format!("{} files in {folder}, such as {}", many.len(), many[0])
        }
    }
}

fn text(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }
fn ident(s: &str) -> String { format!("\"{}\"", s.replace('"', "\"\"")) }
fn fail(e: duckdb::Error) -> String { e.to_string().lines().next().unwrap_or_default().chars().take(160).collect() }

/// Why files could not be read, and the file DuckDB named, when it named one of them.
struct Failed { why: String, file: Option<String> }
impl From<String> for Failed { fn from(why: String) -> Self { Self { why, file: None } } }

/// DuckDB's message ends with the settings it read the file with, among them `file = <path>`. The line after
/// the one quoting the file says what is wrong with it; the quoted line itself may hold personal data.
fn failed(e: duckdb::Error, mirror: &Path) -> Failed {
    let full = e.to_string();
    let prefix = format!("{}/", mirror.to_string_lossy());
    let file = full.lines().find_map(|l| l.trim().strip_prefix("file = ")).and_then(|p| p.strip_prefix(&prefix)).map(str::to_string);
    let first = full.lines().next().unwrap_or_default();
    let detail = full.lines().skip_while(|l| !l.starts_with("Original Line")).nth(1).map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("Possible Solution"));
    let why = match detail { Some(d) => format!("{first}. {d}"), None => first.to_string() };
    Failed { why: why.chars().take(200).collect(), file }
}

/// How many files DuckDB may name, one load after another, before Elmu looks for the bad ones itself.
const NAMED: usize = 20;

/// Where a source's copy lives: a list of what was loaded, one database file for each group of files,
/// and the downloaded files behind them.
#[derive(Clone, Debug)]
pub struct Copy { pub list: PathBuf, pub parts: PathBuf, pub mirror: PathBuf }

impl Copy {
    pub fn at(dir: &Path, key: &str) -> Copy {
        Copy { list: dir.join(format!("{key}.json")), parts: dir.join(format!("{key}.parts")), mirror: dir.join(format!("{key}.mirror")) }
    }
    fn temp(&self) -> String { self.parts.with_extension("tmp").to_string_lossy().into_owned() }
    fn part(&self, id: &str) -> PathBuf { self.parts.join(format!("{id}.duckdb")) }
    /// What was loaded last time, if anything has been.
    pub fn read(&self) -> Option<Manifest> { std::fs::read(&self.list).ok().and_then(|b| serde_json::from_slice(&b).ok()) }
}

/// What a copy holds. The tables are listed here, so seeing them needs no database opened.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub signature: String,
    #[serde(default)] pub skipped: Vec<String>,
    #[serde(default)] pub documents: usize,
    #[serde(default)] pub loaded_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)] pub groups: Vec<Done>,
    /// Files Elmu only lists: the first few, and how many in all.
    #[serde(default)] pub others: Vec<String>,
    #[serde(default)] pub other_count: usize,
    /// Groups still loading: during a first load, each table is put in place as soon as it is ready.
    #[serde(default)] pub waiting: usize,
}

impl Manifest {
    pub fn tables(&self) -> impl Iterator<Item = &Entry> { self.groups.iter().flat_map(|d| &d.tables) }
    /// How many data files went into the tables.
    pub fn files(&self) -> usize { self.groups.iter().map(Done::loaded).sum::<usize>() }
    /// Whether every group's database file is still there.
    pub fn complete(&self, copy: &Copy) -> bool { self.groups.iter().all(|d| d.on_disk(copy)) }
    /// Whether a table's date ranges have not been worked out yet.
    pub fn needs_ranges(&self) -> bool { self.tables().any(|e| e.ranges.is_none()) }
}

/// A group of files as it was loaded: the version of each file, what could not be read, and its tables.
/// Its database file is named after its fingerprint, so a group that has not changed is kept as it is.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Done {
    pub origin: String,
    pub fingerprint: String,
    pub format: Format,
    pub hive: bool,
    pub files: BTreeMap<String, String>,
    /// Files left out of the group, with why.
    #[serde(default)] pub bad: BTreeMap<String, String>,
    /// Why the whole group could not be loaded.
    #[serde(default)] pub error: Option<String>,
    #[serde(default)] pub tables: Vec<Entry>,
    /// A large folder of text files is loaded in chunks, each in a database file of its own, so a file that
    /// changes loads its chunk again and not the whole folder. The table joins them.
    #[serde(default)] pub chunks: Vec<Done>,
}

impl Done {
    /// The database files the group's tables are in.
    fn parts(&self) -> Vec<&str> {
        if self.tables.is_empty() { return vec![] }
        if self.chunks.is_empty() { return vec![&self.fingerprint] }
        self.chunks.iter().filter(|c| !c.tables.is_empty()).map(|c| c.fingerprint.as_str()).collect()
    }
    fn on_disk(&self, copy: &Copy) -> bool { self.parts().iter().all(|p| copy.part(p).exists()) }
    /// How many of its files went into its tables.
    fn loaded(&self) -> usize {
        if self.error.is_some() { 0 } else if self.chunks.is_empty() { self.files.len() - self.bad.len() } else { self.chunks.iter().map(Done::loaded).sum() }
    }
}

/// A table in a copy. `origin` stays the same while its files do, even when its name changes, as when a
/// second daily export turns `sales_2026_11_01` into `sales`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)] pub name: String,
    pub hint: String,
    pub origin: String,
    pub internal: String,
    pub source: String,
    pub headers: Vec<(String, String)>,
    pub columns: Vec<(String, String)>,
    pub rows: i64,
    /// The first and last day in each date or time column, so the AI knows what dates the files cover.
    /// None until worked out: copies made before Elmu did this get them at the next check.
    #[serde(default)] pub ranges: Option<Vec<(String, String, String)>>,
}

/// Changes whenever a group's files, or how Elmu reads them, change.
fn fingerprint(g: &Group, stamps: &HashMap<String, String>) -> String {
    let mut h = Sha256::new();
    h.update(format!("{LAYOUT}\n{:?}\n{}\n", g.format, g.hive));
    if g.chunk { h.update(b"chunk\n"); }
    for f in &g.files { h.update(format!("{f}\0{}\n", stamps.get(f).map_or("", String::as_str))); }
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

const LAYOUT: &str = "parts-1";
const MAX_SKIPPED: usize = 200;

/// A folder of more text files than this is loaded in chunks. DuckDB spends about 30 ms on each small file,
/// so without them fixing one file among 3,000 read all 3,000 again, which took a minute and a half.
#[cfg(not(test))]
const CHUNK_OVER: usize = 400;
/// A chunk ends after a file whose name says so, once it has at least `CHUNK_MIN` files, or at `CHUNK_MAX`.
/// As the end depends on names, not on how many files came before, a file added or taken away moves only
/// the end of its own chunk: the others keep their files and are not loaded again. About 300 files each.
#[cfg(not(test))]
const CHUNK_MIN: usize = 150;
#[cfg(not(test))]
const CHUNK_EVERY: u64 = 150;
#[cfg(not(test))]
const CHUNK_MAX: usize = 600;
// Smaller in tests, so a folder of a few hundred files shows how chunks behave.
#[cfg(test)]
const CHUNK_OVER: usize = 100;
#[cfg(test)]
const CHUNK_MIN: usize = 20;
#[cfg(test)]
const CHUNK_EVERY: u64 = 20;
#[cfg(test)]
const CHUNK_MAX: usize = 80;

fn chunked(g: &Group) -> bool { !g.chunk && matches!(g.format, Format::Csv | Format::Tsv) && g.files.len() > CHUNK_OVER }

/// Splits a folder's files, in order, into chunks.
fn chunks_of(files: &[String]) -> Vec<Vec<String>> {
    let ends = |f: &str| { let h = Sha256::digest(f.as_bytes()); u64::from_be_bytes(h[..8].try_into().unwrap_or_default()) % CHUNK_EVERY == 0 };
    let mut out = vec![];
    let mut now = vec![];
    for f in files {
        now.push(f.clone());
        if now.len() >= CHUNK_MAX || (now.len() >= CHUNK_MIN && ends(f)) { out.push(std::mem::take(&mut now)); }
    }
    if !now.is_empty() { out.push(now) }
    out
}

/// Brings the copy up to date with the files in the mirror. A group whose files did not change is kept;
/// one that only gained files keeps its rows and reads just the new ones; any other is loaded again. A
/// file that cannot be read is left out of its group, not the whole group. The list of tables is replaced
/// last, in one step, so a question sees the old copy or the new one, never half of each.
/// `progress` is told how many data files are done out of those whose groups need loading.
#[allow(clippy::too_many_arguments)]
/// `base` holds what the listing found; its groups and load time are filled in here.
pub fn build(copy: &Copy, groups: &[Group], stamps: &HashMap<String, String>, base: Manifest, progress: &dyn Fn(usize, usize)) -> Result<Manifest> {
    std::fs::create_dir_all(&copy.parts).map_err(AppError::internal)?;
    let old = copy.read();
    // With no copy yet, nobody can ask anything until all of it is loaded, so each table is put in place as
    // soon as it is ready. Later loads keep the copy they have until the new one is complete.
    let first = old.as_ref().is_none_or(|m| m.waiting > 0);
    let old = old.unwrap_or_default();
    let prints: Vec<String> = groups.iter().map(|g| fingerprint(g, stamps)).collect();
    let kept = |i: usize| old.groups.iter().find(|d| d.fingerprint == prints[i] && d.on_disk(copy));
    let todo: Vec<usize> = (0..groups.len()).filter(|&i| kept(i).is_none()).collect();
    let work: usize = todo.iter().map(|&i| groups[i].files.len()).sum();
    progress(0, work);
    let mut out = vec![];
    let mut done = 0;
    let mut left = todo.len();
    for (i, g) in groups.iter().enumerate() {
        if let Some(d) = kept(i) { let mut d = d.clone(); fill_ranges(copy, &mut d); out.push(d); continue; }
        let before = old.groups.iter().find(|d| d.origin == g.origin && d.format == g.format && d.hive == g.hive && !d.tables.is_empty());
        out.push(load_group(copy, g, &prints[i], stamps, before, &|n| progress(done + n, work)));
        done += g.files.len();
        left -= 1;
        progress(done, work);
        if first && left > 0 {
            let mut so_far = out.clone();
            named(&mut so_far);
            // Its own signature, so a load that stops halfway is finished later, keeping what it loaded.
            let partial = Manifest { signature: format!("{}-partial", base.signature), groups: so_far, waiting: left, loaded_at: None, ..base.clone() };
            write(copy, &partial)?;
        }
    }
    named(&mut out);
    let mut skipped = base.skipped;
    for d in &out {
        skipped.extend(d.error.clone());
        skipped.extend(d.chunks.iter().filter_map(|c| c.error.clone()));
        skipped.extend(d.bad.iter().map(|(f, why)| format!("{f} (could not be read: {why})")));
    }
    skipped.truncate(MAX_SKIPPED);
    let m = Manifest { skipped, loaded_at: Some(chrono::Utc::now()), groups: out, ..base };
    write(copy, &m)?;
    // Database files no group uses any more. A question still reading one keeps it open until it ends.
    let keep: std::collections::HashSet<String> = m.groups.iter().flat_map(Done::parts).map(|p| format!("{p}.duckdb")).collect();
    for f in std::fs::read_dir(&copy.parts).into_iter().flatten().flatten() {
        if !keep.contains(&*f.file_name().to_string_lossy()) { let _ = std::fs::remove_file(f.path()); }
    }
    Ok(m)
}

/// Names the tables, in order, so a name given while loading is the one it keeps.
fn named(groups: &mut [Done]) {
    let mut taken = vec![];
    for d in groups { for e in &mut d.tables { e.name = unique(e.hint.clone(), &mut taken); } }
}

/// Puts a new list of tables in place, in one step.
pub fn write(copy: &Copy, m: &Manifest) -> Result<()> {
    let tmp = copy.list.with_extension("json.new");
    std::fs::write(&tmp, serde_json::to_vec(m).map_err(AppError::internal)?).map_err(AppError::internal)?;
    std::fs::rename(&tmp, &copy.list).map_err(AppError::internal)
}

fn versions(g: &Group, stamps: &HashMap<String, String>) -> BTreeMap<String, String> {
    g.files.iter().map(|f| (f.clone(), stamps.get(f).cloned().unwrap_or_default())).collect()
}

/// Files found unreadable last time, and not changed since: they are left out straight away, as finding them
/// again among thousands of files takes several reads of the whole group.
fn known_bad(before: Option<&Done>, files: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    before.map(|b| b.bad.iter().filter(|(f, _)| b.files.get(*f).is_some_and(|s| files.get(*f) == Some(s)))
        .map(|(f, why)| (f.clone(), why.clone())).collect()).unwrap_or_default()
}

/// Loads one group, telling `progress` how many of its files are done as it goes.
fn load_group(copy: &Copy, g: &Group, print: &str, stamps: &HashMap<String, String>, before: Option<&Done>, progress: &dyn Fn(usize)) -> Done {
    if chunked(g) { return load_chunks(copy, g, print, stamps, before, progress) }
    let files = versions(g, stamps);
    let known = known_bad(before, &files);
    load_part(copy, g, print, files, before.filter(|b| b.chunks.is_empty()), known, &[])
}

/// Loads a large folder chunk by chunk. A chunk whose files did not change is kept; one that only gained
/// files reads just those, as a whole group does.
fn load_chunks(copy: &Copy, g: &Group, print: &str, stamps: &HashMap<String, String>, before: Option<&Done>, progress: &dyn Fn(usize)) -> Done {
    let mut d = Done { origin: g.origin.clone(), fingerprint: print.into(), format: g.format, hive: g.hive, files: versions(g, stamps),
        bad: BTreeMap::new(), error: None, tables: vec![], chunks: vec![] };
    let olds: Vec<&Done> = before.map(|b| b.chunks.iter().filter(|c| !c.tables.is_empty() && c.on_disk(copy)).collect()).unwrap_or_default();
    // Headings keep the names they had, so the chunks' columns line up when joined.
    let mut headers: Vec<(String, String)> = before.and_then(|b| b.tables.first()).map(|e| e.headers.clone()).unwrap_or_default();
    let mut done = 0;
    for files in chunks_of(&g.files) {
        let n = files.len();
        let cg = Group { name: g.name.clone(), origin: g.origin.clone(), format: g.format, files, hive: g.hive, chunk: true };
        let cprint = fingerprint(&cg, stamps);
        let versions = versions(&cg, stamps);
        let c = match olds.iter().find(|o| o.fingerprint == cprint) {
            Some(o) => (*o).clone(),
            None => {
                let grew = olds.iter().copied().find(|o| o.files.iter().all(|(f, s)| versions.get(f) == Some(s)));
                let known = known_bad(before, &versions);
                load_part(copy, &cg, &cprint, versions, grew, known, &headers)
            }
        };
        for h in c.tables.iter().flat_map(|e| &e.headers) { if !headers.iter().any(|(n, _)| *n == h.0) { headers.push(h.clone()) } }
        d.bad.extend(c.bad.clone());
        d.chunks.push(c);
        done += n;
        progress(done);
    }
    if d.chunks.iter().all(|c| c.tables.is_empty()) {
        d.error = Some(format!("{} (could not be read: {})", describe(g), d.chunks.iter().find_map(|c| c.error.clone()).unwrap_or_default()));
        d.chunks.retain(|c| c.error.is_none());
        return d;
    }
    match joined(copy, g, &d) {
        Ok(e) => d.tables = vec![e],
        Err(e) => d.error = Some(format!("{} (could not be read: {e})", describe(g))),
    }
    d
}

/// How the chunks of a folder read as one table.
fn union(d: &Done, at: &dyn Fn(usize) -> String) -> String {
    d.chunks.iter().filter(|c| !c.tables.is_empty()).enumerate().map(|(j, _)| format!("select * from {}.t0", at(j))).collect::<Vec<_>>().join(" union all by name ")
}

/// Describes the table a chunked folder makes.
fn joined(copy: &Copy, g: &Group, d: &Done) -> std::result::Result<Entry, String> {
    let c = Connection::open_in_memory().map_err(fail)?;
    for (j, ch) in d.chunks.iter().filter(|c| !c.tables.is_empty()).enumerate() {
        c.execute_batch(&format!("attach {} as c{j} (read_only)", text(&copy.part(&ch.fingerprint).to_string_lossy()))).map_err(fail)?;
    }
    c.execute_batch(&format!("create view t0 as {}", union(d, &|j| format!("c{j}")))).map_err(fail)?;
    let mut headers: Vec<(String, String)> = vec![];
    for h in d.chunks.iter().flat_map(|c| c.tables.iter().flat_map(|e| &e.headers)) { if !headers.iter().any(|(n, _)| *n == h.0) { headers.push(h.clone()) } }
    let folder = g.files[0].rsplit_once('/').map_or("the top folder".to_string(), |(d, _)| format!("{d}/"));
    Ok(Entry { name: String::new(), hint: g.name.clone(), origin: g.origin.clone(), internal: "t0".into(),
        source: format!("From {} files in {folder}, such as {}.", d.loaded(), g.files[0]), headers, columns: columns(&c, "t0")?,
        rows: d.chunks.iter().flat_map(|c| &c.tables).map(|e| e.rows).sum(), ranges: Some(merged_ranges(d)) })
}

/// The ranges of a chunked folder's table: the earliest first day and latest last day across its chunks.
fn merged_ranges(d: &Done) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = vec![];
    for (col, lo, hi) in d.chunks.iter().flat_map(|c| &c.tables).flat_map(|e| e.ranges.iter().flatten()) {
        match out.iter_mut().find(|r| r.0 == *col) {
            Some(r) => { if *lo < r.1 { r.1 = lo.clone() } if *hi > r.2 { r.2 = hi.clone() } }
            None => out.push((col.clone(), lo.clone(), hi.clone())),
        }
    }
    out.truncate(MAX_RANGES);
    out
}

/// Most date columns whose range is worked out in one table.
const MAX_RANGES: usize = 4;

/// The first and last day in a table's date and time columns, written as `2025-01-31`. ISO dates sort as
/// text, so ranges of chunks can be joined without reading them again.
fn ranges(c: &Connection, table: &str) -> Vec<(String, String, String)> {
    let Ok(cols) = columns(c, table) else { return vec![] };
    let dated: Vec<&String> = cols.iter().filter(|(_, k)| k == "date" || k.starts_with("timestamp")).map(|(n, _)| n).take(MAX_RANGES).collect();
    if dated.is_empty() { return vec![] }
    let sql = format!("select {} from {}", dated.iter().map(|n| format!("min({0})::date::varchar, max({0})::date::varchar", ident(n))).collect::<Vec<_>>().join(", "), ident(table));
    let got: std::result::Result<Vec<Option<String>>, _> = c.query_row(&sql, [], |r| (0..dated.len() * 2).map(|i| r.get::<_, Option<String>>(i)).collect());
    match got {
        Ok(v) => dated.iter().enumerate().filter_map(|(i, n)| Some(((*n).clone(), v[2 * i].clone()?, v[2 * i + 1].clone()?))).collect(),
        Err(e) => { tracing::info!("files: the dates in {table} could not be read: {e}"); vec![] }
    }
}

/// Works out the ranges of a table loaded before Elmu did this, from its database file as it is.
fn fill_ranges(copy: &Copy, d: &mut Done) {
    if d.tables.iter().all(|e| e.ranges.is_some()) { return }
    for ch in &mut d.chunks { fill_ranges(copy, ch); }
    if !d.chunks.is_empty() {
        let r = merged_ranges(d);
        for e in &mut d.tables { e.ranges = Some(r.clone()); }
        return;
    }
    let read = Connection::open_in_memory().and_then(|c| {
        c.execute_batch(&format!("attach {} as p (read_only); use p", text(&copy.part(&d.fingerprint).to_string_lossy())))?;
        Ok(c)
    });
    for e in &mut d.tables {
        e.ranges = Some(match &read { Ok(c) => ranges(c, &e.internal), Err(_) => vec![] });
    }
}

/// Loads a group, or a chunk of one, into its own database file, put in place once it is complete.
fn load_part(copy: &Copy, g: &Group, print: &str, files: BTreeMap<String, String>, before: Option<&Done>, known: BTreeMap<String, String>, headers: &[(String, String)]) -> Done {
    let mut d = Done { origin: g.origin.clone(), fingerprint: print.into(), format: g.format, hive: g.hive, files, bad: BTreeMap::new(), error: None, tables: vec![], chunks: vec![] };
    let target = copy.part(print);
    let tmp = target.with_extension("duckdb.new");
    let fresh = || -> std::result::Result<Connection, String> {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("new.wal"));
        let cfg = Config::default().enable_autoload_extension(false).and_then(|c| c.max_memory(&memory())).and_then(|c| c.threads(THREADS))
            .and_then(|c| c.with("autoinstall_known_extensions", "false")).and_then(|c| c.with("temp_directory", copy.temp())).map_err(fail)?;
        Connection::open_with_flags(&tmp, cfg).map_err(fail)
    };
    let loaded = (|| -> std::result::Result<(Vec<Entry>, BTreeMap<String, String>), String> {
        if !g.format.native() {
            let c = fresh()?;
            let t = load_sheets(&c, &copy.mirror, g)?;
            c.execute_batch("checkpoint").map_err(fail)?;
            return Ok((t, BTreeMap::new()));
        }
        // Only new files: the rows already loaded are copied over and just the new files are read.
        if let Some(b) = before.filter(|b| g.format != Format::Parquet && b.tables.len() == 1 && b.files.len() > 1 && b.chunks.is_empty()
            && copy.part(&b.fingerprint).exists() && b.files.iter().all(|(f, s)| d.files.get(f) == Some(s))) {
            let new: Vec<String> = g.files.iter().filter(|f| !b.files.contains_key(*f)).cloned().collect();
            let c = fresh()?;
            match append(&c, copy, g, b, &new) {
                Ok(r) => { c.execute_batch("checkpoint").map_err(fail)?; return Ok(r) }
                Err(e) => tracing::info!("files: reading {} again in full, as adding its new files did not work: {e}", g.name),
            }
        }
        let files: Vec<String> = g.files.iter().filter(|f| !known.contains_key(*f)).cloned().collect();
        let c = fresh()?;
        let (tables, mut bad) = load_checked(&c, &copy.mirror, g, &files, headers)?;
        c.execute_batch("checkpoint").map_err(fail)?;
        bad.extend(known);
        Ok((tables, bad))
    })();
    match loaded.and_then(|r| std::fs::rename(&tmp, &target).map(|_| r).map_err(|e| e.to_string())) {
        Ok((tables, bad)) => { d.tables = tables; d.bad = bad; }
        Err(e) => d.error = Some(format!("{} (could not be read: {e})", describe(g))),
    }
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(tmp.with_extension("new.wal"));
    d
}

/// Loads the files, and when that fails, finds the files that cannot be read on their own and loads the rest.
fn load_checked(c: &Connection, mirror: &Path, g: &Group, files: &[String], known: &[(String, String)]) -> std::result::Result<(Vec<Entry>, BTreeMap<String, String>), String> {
    let (files, mut skipped) = text_only(mirror, g, files);
    if files.is_empty() { return Err(skipped.into_values().next().unwrap_or_else(|| "no file could be read".into())) }
    let mut files = files;
    for _ in 0..=NAMED {
        match load_native(c, mirror, g, &files, known) {
            Ok(headers) => return Ok((vec![entry(c, g, files.len(), headers)?], skipped)),
            Err(e) if files.len() > 1 => {
                let _ = c.execute_batch("drop table if exists t0");
                let _ = c.execute_batch("drop view if exists t0");
                // DuckDB says which file it could not read: that one is left out, and the rest loaded again.
                if let Some(f) = e.file.filter(|f| files.contains(f)) {
                    files.retain(|x| *x != f);
                    skipped.insert(f, e.why);
                    continue;
                }
                let (good, bad) = sort_out(c, mirror, g, &files);
                if bad.is_empty() || good.is_empty() { return Err(e.why); }
                let headers = load_native(c, mirror, g, &good, known).map_err(|e| e.why)?;
                skipped.extend(bad);
                return Ok((vec![entry(c, g, good.len(), headers)?], skipped));
            }
            Err(e) => return Err(e.why),
        }
    }
    let (good, bad) = sort_out(c, mirror, g, &files);
    if good.is_empty() { return Err(bad.into_values().next().unwrap_or_else(|| "no file could be read".into())) }
    let headers = load_native(c, mirror, g, &good, known).map_err(|e| e.why)?;
    skipped.extend(bad);
    Ok((vec![entry(c, g, good.len(), headers)?], skipped))
}

/// Sorts a group that failed into the files that can be read and why the others cannot. Halves are read
/// together and only a half that fails is split again, so one bad file among thousands costs a few reads of
/// the group, not one read per file: each read has a cost of its own, and thousands of them took minutes.
fn sort_out(c: &Connection, mirror: &Path, g: &Group, files: &[String]) -> (Vec<String>, BTreeMap<String, String>) {
    let mut good = vec![];
    let mut bad = BTreeMap::new();
    split(c, mirror, g, files, true, &mut good, &mut bad);
    (good, bad)
}

/// Few enough files to read one at a time.
const ONE_BY_ONE: usize = 4;

fn split(c: &Connection, mirror: &Path, g: &Group, files: &[String], failed: bool, good: &mut Vec<String>, bad: &mut BTreeMap<String, String>) {
    if files.is_empty() { return }
    if !failed || files.len() == 1 {
        match readable(c, mirror, g, files) {
            Ok(()) => { good.extend_from_slice(files); return }
            Err(e) if files.len() == 1 => { bad.insert(files[0].clone(), e); return }
            Err(_) => {}
        }
    }
    if files.len() <= ONE_BY_ONE {
        for f in files { split(c, mirror, g, std::slice::from_ref(f), false, good, bad) }
        return;
    }
    let (a, b) = files.split_at(files.len() / 2);
    split(c, mirror, g, a, false, good, bad);
    split(c, mirror, g, b, false, good, bad);
}

#[cfg(test)]
thread_local! { static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn readable(c: &Connection, mirror: &Path, g: &Group, files: &[String]) -> std::result::Result<(), String> {
    #[cfg(test)]
    READS.with(|r| r.set(r.get() + 1));
    read_once(c, &format!("select count(*) from {}", source(mirror, g, files, false)))
}

/// Leaves out text files whose first line is not text, such as binary data named `.csv`: DuckDB reads such
/// a line as headings that cannot be written into a query, which would sink the whole group. Reading the
/// first line here takes a moment, where finding the file among thousands through DuckDB takes minutes.
fn text_only(mirror: &Path, g: &Group, files: &[String]) -> (Vec<String>, BTreeMap<String, String>) {
    if !matches!(g.format, Format::Csv | Format::Tsv) { return (files.to_vec(), BTreeMap::new()) }
    let first_line_is_text = |f: &String| -> bool {
        use std::io::Read;
        let mut head = vec![0; 64 * 1024];
        let n = std::fs::File::open(mirror.join(f)).and_then(|mut h| h.read(&mut head)).unwrap_or(0);
        !head[..n].split(|b| *b == b'\n').next().unwrap_or_default().contains(&0)
    };
    let (good, not): (Vec<String>, Vec<String>) = files.iter().cloned().partition(first_line_is_text);
    (good, not.into_iter().map(|f| (f, "its first line is not text".to_string())).collect())
}

/// Copies the rows of the group's last version and adds those of its new files.
fn append(c: &Connection, copy: &Copy, g: &Group, b: &Done, new: &[String]) -> std::result::Result<(Vec<Entry>, BTreeMap<String, String>), String> {
    let old = &b.tables[0];
    let (new, mut bad) = {
        let (new, mut not_text) = text_only(&copy.mirror, g, new);
        let src = source(&copy.mirror, g, &new, true);
        let (good, bad) = if new.is_empty() { (new, BTreeMap::new()) } else {
            match read_once(c, &format!("select count(*) from {src}")) {
                Ok(()) => (new, BTreeMap::new()),
                Err(_) => sort_out(c, &copy.mirror, g, &new),
            }
        };
        not_text.extend(bad);
        (good, not_text)
    };
    // With none of the new files readable, the table stays as it was.
    let (adding, headers) = if new.is_empty() { (String::new(), vec![]) } else {
        let src = source(&copy.mirror, g, &new, true);
        let cols = columns_of(c, &src)?;
        if !cols.iter().any(|c| c == "_elmu_file") { return Err("a file has a column Elmu uses itself".into()); }
        let (select, headers) = select_list(&copy.mirror, &cols, &old.headers);
        (format!(" union all by name select {} from {src}", select.join(", ")), headers)
    };
    c.execute_batch(&format!("attach {} as elmu_old (read_only)", text(&copy.part(&b.fingerprint).to_string_lossy()))).map_err(fail)?;
    let made = c.execute_batch(&format!("create table t0 as select * from elmu_old.{}{adding}", ident(&old.internal)));
    c.execute_batch("detach elmu_old").map_err(fail)?;
    made.map_err(fail)?;
    let mut all = old.headers.clone();
    for h in headers { if !all.iter().any(|(n, _)| *n == h.0) { all.push(h) } }
    for (f, why) in &b.bad { if !bad.contains_key(f) { bad.insert(f.clone(), why.clone()); } }
    let read = g.files.len() - bad.len();
    Ok((vec![entry(c, g, read, all)?], bad))
}

/// How DuckDB reads these files.
fn source(mirror: &Path, g: &Group, files: &[String], with_file: bool) -> String {
    let list = files.iter().map(|f| text(&mirror.join(f).to_string_lossy())).collect::<Vec<_>>().join(", ");
    let opts = format!("union_by_name = true, hive_partitioning = {}{}", g.hive, if with_file { ", filename = '_elmu_file'" } else { "" });
    match g.format {
        Format::Parquet => format!("read_parquet([{list}], {opts})"),
        Format::Tsv => format!("read_csv([{list}], header = true, delim = '\t', {opts})"),
        _ => format!("read_csv([{list}], header = true, {opts})"),
    }
}

/// Runs a statement that reads files, once. Through a prepared statement DuckDB works out the files'
/// headings twice, and for thousands of files each pass takes a minute or more.
fn read_once(c: &Connection, select: &str) -> std::result::Result<(), String> {
    c.execute_batch(&format!("create or replace temp table elmu_read as {select}")).map_err(fail)
}

fn columns_of(c: &Connection, src: &str) -> std::result::Result<Vec<String>, String> {
    columns_in(c, src, Path::new("")).map_err(|e| e.why)
}

/// The columns, or the file DuckDB could not read while working them out.
fn columns_in(c: &Connection, src: &str, mirror: &Path) -> std::result::Result<Vec<String>, Failed> {
    c.execute_batch(&format!("create or replace temp table elmu_read as select column_name from (describe select * from {src})")).map_err(|e| failed(e, mirror))?;
    let mut s = c.prepare("select column_name from elmu_read").map_err(fail)?;
    let cols = s.query_map([], |r| r.get::<_, String>(0)).map_err(fail)?.collect::<std::result::Result<_, _>>().map_err(fail);
    let _ = c.execute_batch("drop table if exists elmu_read");
    Ok(cols?)
}

/// The columns under plain names. A heading seen before keeps the name it had, so rows added later line up.
fn select_list(mirror: &Path, cols: &[String], known: &[(String, String)]) -> (Vec<String>, Vec<(String, String)>) {
    let prefix = format!("{}/", mirror.to_string_lossy());
    let mut names: Vec<String> = std::iter::once(FILE_COLUMN.to_string()).chain(known.iter().map(|(n, _)| n.clone())).collect();
    let mut select = vec![];
    let mut headers = vec![];
    for (i, col) in cols.iter().enumerate().filter(|(_, c)| *c != "_elmu_file").take(MAX_COLUMNS) {
        let n = match known.iter().find(|(n, h)| h == col && n != FILE_COLUMN) {
            Some((n, _)) => n.clone(),
            None => unique(plain_name(col, &format!("column_{}", i + 1)), &mut names),
        };
        select.push(format!("{} as {}", ident(col), ident(&n)));
        headers.push((n, col.clone()));
    }
    if cols.iter().any(|c| c == "_elmu_file") {
        select.push(format!("replace(\"_elmu_file\", {}, '') as {}", text(&prefix), ident(FILE_COLUMN)));
        headers.push((FILE_COLUMN.into(), "The file each row came from".into()));
    }
    (select, headers)
}

/// Loads files into table `t0`. Returns the headings.
/// Parquet is already stored the way DuckDB reads fastest, so its table is a view over the downloaded files,
/// read where they are: a new day of files changes the view, not millions of copied rows. Other files are
/// loaded into a table.
fn load_native(c: &Connection, mirror: &Path, g: &Group, files: &[String], known: &[(String, String)]) -> std::result::Result<Vec<(String, String)>, Failed> {
    // A table made from several files says which file each row came from. A file with a column of
    // that name already cannot be told apart, so it does without.
    let many = g.files.len() > 1 || g.chunk;
    let (src, cols) = match many.then(|| { let s = source(mirror, g, files, true); columns_in(c, &s, mirror).map(|c| (s, c)) }) {
        Some(Ok(found)) => found,
        // A file that cannot be read fails either way: no need to work the columns out again.
        Some(Err(e)) if e.file.is_some() => return Err(e),
        _ => { let s = source(mirror, g, files, false); let c = columns_in(c, &s, mirror)?; (s, c) }
    };
    let (select, headers) = select_list(mirror, &cols, known);
    if select.is_empty() { return Err("it has no columns".to_string().into()); }
    let kind = if g.format == Format::Parquet { "view" } else { "table" };
    c.execute_batch(&format!("create {kind} t0 as select {} from {src}", select.join(", "))).map_err(|e| failed(e, mirror))?;
    // A view only reads the files' footers when made; counting reads them all, so a broken one shows now.
    if kind == "view" { read_once(c, "select count(*) from t0").map_err(Failed::from)?; }
    Ok(headers)
}

/// Describes a table just loaded into `t0`.
fn entry(c: &Connection, g: &Group, files: usize, headers: Vec<(String, String)>) -> std::result::Result<Entry, String> {
    let source = if g.files.len() > 1 {
        let folder = g.files[0].rsplit_once('/').map_or("the top folder".to_string(), |(d, _)| format!("{d}/"));
        format!("From {files} files in {folder}, such as {}.", g.files[0])
    } else { format!("From the file {}.", g.files[0]) };
    Ok(Entry { name: String::new(), hint: g.name.clone(), origin: g.origin.clone(), internal: "t0".into(), source, headers, columns: columns(c, "t0")?, rows: rows(c, "t0")?, ranges: Some(ranges(c, "t0")) })
}

fn columns(c: &Connection, table: &str) -> std::result::Result<Vec<(String, String)>, String> {
    let mut s = c.prepare("select column_name, data_type from duckdb_columns() where database_name = current_database() and schema_name = 'main' and table_name = ? order by column_index").map_err(fail)?;
    s.query_map([table], |r| Ok((r.get::<_, String>(0)?, kind(&r.get::<_, String>(1)?)))).map_err(fail)?.collect::<std::result::Result<_, _>>().map_err(fail)
}
fn rows(c: &Connection, table: &str) -> std::result::Result<i64, String> {
    c.query_row(&format!("select count(*) from {}", ident(table)), [], |r| r.get::<_, i64>(0)).map_err(fail)
}

fn load_sheets(c: &Connection, mirror: &Path, g: &Group) -> std::result::Result<Vec<Entry>, String> {
    let rel = &g.files[0];
    let bytes = std::fs::read(mirror.join(rel)).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for (i, s) in read_sheets(&bytes, g.format, g.name.clone(), rel)?.iter().enumerate() {
        let internal = format!("t{i}");
        let headers = load_sheet(c, s, &internal)?;
        out.push(Entry { name: String::new(), hint: s.name.clone(), origin: format!("{}#{}", g.origin, s.source), internal: internal.clone(),
            source: format!("From the file {}.", s.source), headers, columns: columns(c, &internal)?, rows: rows(c, &internal)?, ranges: Some(ranges(c, &internal)) });
    }
    Ok(out)
}

fn load_sheet(c: &Connection, s: &Sheet, internal: &str) -> std::result::Result<Vec<(String, String)>, String> {
    let mut names = vec![];
    let cols: Vec<(String, String, &'static str)> = s.headers.iter().take(MAX_COLUMNS).enumerate().map(|(i, h)| {
        let n = unique(plain_name(h, &format!("column_{}", i + 1)), &mut names);
        (n, h.trim().to_string(), column_kind(s.rows.iter().map(|r| &r[i])))
    }).collect();
    let defs = cols.iter().map(|(n, _, k)| format!("{} {}", ident(n), match *k { "integer" => "bigint", "real" => "double", _ => "varchar" })).collect::<Vec<_>>().join(", ");
    c.execute_batch("begin").map_err(fail)?;
    let done = (|| {
        c.execute_batch(&format!("create table {} ({defs})", ident(internal))).map_err(fail)?;
        let mut app = c.appender(internal).map_err(fail)?;
        for r in &s.rows {
            app.append_row(appender_params_from_iter(cols.iter().enumerate().map(|(i, (_, _, kind))| match (&r[i], *kind) {
                (Cell::Null, _) => D::Null,
                (Cell::Int(n), "integer") => D::BigInt(*n),
                (Cell::Int(n), "real") => D::Double(*n as f64),
                (Cell::Real(f), "real") => D::Double(*f),
                (Cell::Int(n), _) => D::Text(n.to_string()),
                (Cell::Real(f), _) => D::Text(f.to_string()),
                (Cell::Text(t), _) => D::Text(t.clone()),
            }))).map_err(fail)?;
        }
        app.flush().map_err(fail)?;
        Ok(())
    })();
    c.execute_batch(if done.is_ok() { "commit" } else { "rollback" }).map_err(fail)?;
    done.map(|_| cols.into_iter().map(|(n, h, _)| (n, h)).collect())
}

/// Opens a copy to read: each group's database read-only, a view for each table under its name, and then
/// every way out turned off and the settings locked.
fn open(copy: &Copy, m: &Manifest) -> Result<Connection> {
    // Where to spill is set first: once files are turned off, DuckDB refuses to change it.
    let cfg = Config::default().with("temp_directory", copy.temp())
        .and_then(|c| c.enable_autoload_extension(false)).and_then(|c| c.with("autoinstall_known_extensions", "false"))
        .and_then(|c| c.max_memory(&memory())).and_then(|c| c.threads(THREADS))
        .map_err(|e| AppError::internal(format!("duckdb settings: {e}")))?;
    let c = Connection::open_in_memory_with_flags(cfg).map_err(|e| AppError::internal(format!("duckdb open: {e}")))?;
    let mut sql = String::new();
    let mut in_place = vec![];
    for (i, d) in m.groups.iter().enumerate().filter(|(_, d)| !d.tables.is_empty()) {
        if d.chunks.is_empty() {
            sql += &format!("attach {} as p{i} (read_only);\n", text(&copy.part(&d.fingerprint).to_string_lossy()));
            for e in &d.tables { sql += &format!("create view {} as select * from p{i}.{};\n", ident(&e.name), ident(&e.internal)); }
        } else {
            for (j, p) in d.parts().iter().enumerate() { sql += &format!("attach {} as p{i}_{j} (read_only);\n", text(&copy.part(p).to_string_lossy())); }
            for e in &d.tables { sql += &format!("create view {} as {};\n", ident(&e.name), union(d, &|j| format!("p{i}_{j}"))); }
        }
        if d.format == Format::Parquet {
            in_place.extend(d.files.keys().filter(|f| !d.bad.contains_key(*f)).map(|f| text(&copy.mirror.join(f).to_string_lossy())));
        }
    }
    // Parquet tables read their downloaded files where they are: those files, and no other, stay readable.
    if !in_place.is_empty() { sql += &format!("set allowed_paths = [{}];\n", in_place.join(", ")); }
    sql += "set enable_external_access = false; set lock_configuration = true;";
    c.execute_batch(&sql).map_err(|e| AppError::internal(format!("duckdb attach: {e}")))?;
    Ok(c)
}

/// One open copy per source, shared by its questions until a new list of tables is in place: its memory
/// limit then holds for the source as a whole, and a question does not open every table again.
struct Shared { tables: String, root: Connection, used: std::time::Instant }
static SHARED: std::sync::LazyLock<std::sync::Mutex<HashMap<PathBuf, Shared>>> = std::sync::LazyLock::new(Default::default);
/// A copy no question used for this long is closed.
const IDLE: Duration = Duration::from_secs(15 * 60);

/// What a copy holds: a new load changes it.
fn holds(m: &Manifest) -> String {
    m.groups.iter().map(|d| format!("{}:{}", d.fingerprint, d.tables.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join(";")
}

fn connect(copy: &Copy, m: &Manifest) -> Result<Connection> {
    let tables = holds(m);
    {
        let mut open = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        open.retain(|_, s| s.used.elapsed() < IDLE);
        if let Some(s) = open.get_mut(&copy.list).filter(|s| s.tables == tables) {
            s.used = std::time::Instant::now();
            return s.root.try_clone().map_err(AppError::internal);
        }
    }
    let root = open(copy, m)?;
    let c = root.try_clone().map_err(AppError::internal)?;
    SHARED.lock().unwrap_or_else(|e| e.into_inner()).insert(copy.list.clone(), Shared { tables, root, used: std::time::Instant::now() });
    Ok(c)
}

/// Closes the shared copy of a source, as when its copy is deleted.
pub fn close(copy: &Copy) { SHARED.lock().unwrap_or_else(|e| e.into_inner()).remove(&copy.list); }

/// A column's type in plain words.
fn kind(t: &str) -> String {
    let t = t.to_lowercase();
    let base = t.split('(').next().unwrap_or_default();
    match base {
        "tinyint" | "smallint" | "integer" | "bigint" | "hugeint" | "utinyint" | "usmallint" | "uinteger" | "ubigint" | "uhugeint" => "integer".into(),
        "float" | "double" | "decimal" => "real".into(),
        "varchar" => "text".into(),
        "timestamp with time zone" => "timestamp".into(),
        _ => base.into(),
    }
}

/// Runs a query on the copy. `check` gets the name of every table and view in it, readable or not, and
/// returns the query made safe. Both use the same open copy, so a new copy put in place meanwhile cannot
/// bring in a table the check never saw.
/// It is stopped at `until`.
pub fn query(copy: &Copy, check: impl FnOnce(&[String]) -> Result<String>, max: usize, until: Instant) -> Result<Rows> {
    // A copy replaced just as it is opened may have lost a file: the new list is read again once.
    let c = match connect(copy, &copy.read().ok_or_else(|| AppError::bad("The files have not been loaded yet."))?) {
        Ok(c) => c,
        Err(_) => connect(copy, &copy.read().ok_or_else(|| AppError::bad("The files have not been loaded yet."))?)?,
    };
    let mut names = vec![];
    {
        let mut s = c.prepare("select table_name from duckdb_tables() union all select view_name from duckdb_views()").map_err(AppError::internal)?;
        for n in s.query_map([], |r| r.get::<_, String>(0)).map_err(AppError::internal)? { names.push(n.map_err(AppError::internal)?); }
    }
    let sql = check(&names)?;
    // Questions on a source share its memory: one that runs out while others are busy waits and tries again.
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() { return Err(too_long()); }
        match run(&c, &sql, max, left) {
            Err(e) if e.to_string().contains("Out of Memory") && left > Duration::from_secs(5) => std::thread::sleep(Duration::from_secs(1)),
            Err(e) => {
                let m = e.to_string();
                return Err(if m.to_lowercase().contains("interrupt") { too_long() }
                    else if m.contains("Out of Memory") { AppError::bad("Too many large questions are running on these files at once, so this one was stopped. Try again in a moment.") }
                    else { AppError::bad(format!("The files could not answer that: {}", m.lines().next().unwrap_or_default())) });
            }
            Ok(rows) => return Ok(rows),
        }
    }
}

/// Runs one query, stopped after `limit`.
fn run(c: &Connection, sql: &str, max: usize, limit: Duration) -> std::result::Result<Rows, duckdb::Error> {
    let mut got = Collector::new(max);
    let wrapped = format!("select * from ({sql}) as elmu_query limit {}", got.max_rows + 1);
    let stop = c.interrupt_handle();
    let (done, wait) = mpsc::channel::<()>();
    std::thread::spawn(move || if wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) { stop.interrupt() });
    let mut s = c.prepare(&wrapped)?;
    let mut rows = s.query([])?;
    got.out.columns = rows.as_ref().map(|s| s.column_names()).unwrap_or_default();
    let n = got.out.columns.len();
    while let Some(r) = rows.next()? {
        if !got.push((0..n).map(|i| r.get::<_, D>(i).map_or(Value::Null, json)).collect()) { break; }
    }
    drop(done);
    Ok(got.out)
}

fn int(n: i128) -> Value { if n.unsigned_abs() < 1 << 53 { Value::from(n as i64) } else { Value::String(n.to_string()) } }
fn num(f: f64) -> Value { serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number) }
fn micros(unit: TimeUnit, n: i64) -> i64 {
    match unit { TimeUnit::Second => n.saturating_mul(1_000_000), TimeUnit::Millisecond => n.saturating_mul(1_000), TimeUnit::Microsecond => n, TimeUnit::Nanosecond => n / 1_000 }
}

/// A DuckDB value as JSON: numbers too large to be exact in JavaScript become text, and dates and times
/// are written as text, such as 2026-01-31 and 2026-01-31 14:05:00.
#[allow(unreachable_patterns)]
fn json(v: D) -> Value {
    match v {
        D::Null => Value::Null,
        D::Boolean(b) => b.into(),
        D::TinyInt(n) => n.into(),
        D::SmallInt(n) => n.into(),
        D::Int(n) => n.into(),
        D::UTinyInt(n) => n.into(),
        D::USmallInt(n) => n.into(),
        D::UInt(n) => n.into(),
        D::BigInt(n) => int(n as i128),
        D::UBigInt(n) => int(n as i128),
        D::HugeInt(n) => int(n),
        D::UHugeInt(n) => i128::try_from(n).map_or_else(|_| Value::String(n.to_string()), int),
        D::Float(f) => num(f as f64),
        D::Double(f) => num(f),
        D::Decimal(d) => {
            let s = d.to_string();
            match s.parse::<f64>() { Ok(f) if f.abs() < 1e15 => num(f), _ => Value::String(s) }
        }
        D::Timestamp(u, n) => chrono::DateTime::from_timestamp_micros(micros(u, n)).map_or(Value::Null, |t| {
            let s = t.format("%Y-%m-%d %H:%M:%S%.f").to_string();
            Value::String(s.trim_end_matches(".000000").trim_end_matches(".000").to_string())
        }),
        D::Date32(d) => chrono::NaiveDate::from_num_days_from_ce_opt(719_163 + d).map_or(Value::Null, |d| Value::String(d.format("%Y-%m-%d").to_string())),
        D::Time64(u, n) => {
            let us = micros(u, n);
            chrono::NaiveTime::from_num_seconds_from_midnight_opt((us / 1_000_000) as u32, ((us % 1_000_000) * 1_000) as u32)
                .map_or(Value::Null, |t| Value::String(t.format("%H:%M:%S").to_string()))
        }
        D::Interval { months, days, nanos } => Value::String(format!("{months} months {days} days {} seconds", nanos / 1_000_000_000)),
        D::Text(s) | D::Enum(s) => Value::String(s),
        D::Blob(_) | D::Geometry(_) => Value::String("[binary]".into()),
        D::List(l) | D::Array(l) => Value::Array(l.into_iter().map(json).collect()),
        D::Struct(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), json(v.clone()))).collect()),
        D::Map(m) => Value::Object(m.iter().map(|(k, v)| (match json(k.clone()) { Value::String(s) => s, o => o.to_string() }, json(v.clone()))).collect()),
        D::Union(b) => json(*b),
        _ => Value::Null,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn soon() -> Instant { Instant::now() + Duration::from_secs(30) }

    fn names(files: &[&str]) -> Vec<(String, usize, bool)> {
        groups(&files.iter().map(|s| s.to_string()).collect::<Vec<_>>()).into_iter().map(|g| (g.name, g.files.len(), g.hive)).collect()
    }

    #[test]
    fn groups_files() {
        assert_eq!(names(&["people.csv", "sales/2024/q1 orders.csv", "backups/old.csv"]),
            [("backups_old".into(), 1, false), ("people".into(), 1, false), ("sales_2024_q1_orders".into(), 1, false)]);
        // One file per month, or per day in a folder each, is one table.
        assert_eq!(names(&["sales/orders_2024_01.csv", "sales/orders_2024_02.csv", "exports/2026-01-01/stock.csv", "exports/2026-01-02/stock.csv"]),
            [("exports_stock".into(), 2, false), ("sales_orders".into(), 2, false)]);
        // Folders split by key=value are one table, named after the folder above them.
        assert_eq!(names(&["lake/events/year=2024/month=1/part-0.parquet", "lake/events/year=2024/month=2/part-0.parquet", "year=2025/a.parquet"]),
            [("a".into(), 1, true), ("lake_events".into(), 2, true)]);
        // Spreadsheets and JSON stay one table per file, and different kinds of file never mix.
        assert_eq!(names(&["r/jan_1.xlsx", "r/jan_2.xlsx", "d/x1.csv", "d/x2.parquet"]),
            [("d_x1".into(), 1, false), ("d_x2".into(), 1, false), ("r_jan_1".into(), 1, false), ("r_jan_2".into(), 1, false)]);
        assert!(safe_path("a/b c.csv") && !safe_path("a/../b.csv") && !safe_path("a/*.csv") && !safe_path("/a.csv") && !safe_path("a//b.csv"));
    }

    /// Writes the Parquet files for the demo bucket and for the storage tests. Run by hand when they change:
    /// `cargo test --bin elmu write_demo_parquet -- --ignored`.
    #[test]
    #[ignore]
    fn write_demo_parquet() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("set threads = 1; select setseed(0.7)").unwrap();
        for (i, (month, days)) in [("2026-09", 30), ("2026-10", 31), ("2026-11", 30)].into_iter().enumerate() {
            let dir = root.join(format!("demo/files/bucket/web/sessions/month={month}"));
            std::fs::create_dir_all(&dir).unwrap();
            c.execute_batch(&format!("copy (select 'S{i}' || lpad(n::varchar, 5, '0') as session_id, \
                timestamp '{month}-01 00:00:00' + to_seconds((random() * {days} * 86400)::bigint) as started_at, \
                ['search', 'social', 'email', 'direct', 'referral'][1 + floor(random() * 5)::int] as channel, \
                ['phone', 'desktop', 'tablet'][1 + floor(random() * 3)::int] as device, \
                1 + floor(random() * 12)::int as pages, \
                random() < 0.045 as bought, \
                case when random() < 0.045 then round(20 + random() * 380, 2) else 0 end as revenue_usd \
                from range(4000) t(n) order by started_at) to {} (format parquet)", text(&dir.join("part-0.parquet").to_string_lossy()))).unwrap();
        }
        for y in [2024, 2025] {
            c.execute_batch(&format!("copy (select {y} * 10 + i as id, 'store ' || i as store from range(3) t(i)) to {} (format parquet)",
                text(&root.join(format!("src/sources/testdata/lake-{y}.parquet")).to_string_lossy()))).unwrap();
        }
    }

    fn stamped(files: &[String], v: &str) -> HashMap<String, String> { files.iter().map(|f| (f.clone(), v.to_string())).collect() }
    fn base() -> Manifest { Manifest { signature: "sig".into(), documents: 2, ..Default::default() } }
    fn place(name: &str) -> Copy {
        let dir = std::env::temp_dir().join(format!("elmu-duck-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let copy = Copy::at(&dir, "k");
        std::fs::create_dir_all(&copy.mirror).unwrap();
        copy
    }
    fn put(copy: &Copy, rel: &str, body: &[u8]) {
        let p = copy.mirror.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn loads_and_reads_safely() {
        let copy = place("read");
        let dir = copy.list.parent().unwrap().to_path_buf();
        put(&copy, "sales/orders_2024_01.csv", b"Order ID,Zip,Total,Day\n1,00123,10.5,2024-01-02\n");
        put(&copy, "sales/orders_2024_02.csv", b"Order ID,Zip,Total,Day\n2,04567,3,2024-02-03\n");
        put(&copy, "events.jsonl", b"{\"kind\":\"view\",\"n\":1}\n{\"kind\":\"buy\",\"n\":2}\n");
        // Parquet split by year, written by DuckDB itself.
        let w = Connection::open_in_memory().unwrap();
        for y in [2024, 2025] {
            std::fs::create_dir_all(copy.mirror.join(format!("lake/year={y}"))).unwrap();
            w.execute_batch(&format!("copy (select {y} * 10 + i as id, 'store ' || i as store from range(3) t(i)) to {} (format parquet)",
                text(&copy.mirror.join(format!("lake/year={y}/part-0.parquet")).to_string_lossy()))).unwrap();
        }
        let files: Vec<String> = ["sales/orders_2024_01.csv", "sales/orders_2024_02.csv", "events.jsonl", "lake/year=2024/part-0.parquet", "lake/year=2025/part-0.parquet"]
            .iter().map(|s| s.to_string()).collect();
        let m = build(&copy, &groups(&files), &stamped(&files, "1"), base(), &|_, _| {}).unwrap();
        assert!(m.skipped.is_empty(), "{:?}", m.skipped);
        let read = copy.read().unwrap();
        assert_eq!((read.signature.as_str(), read.documents, read.files()), ("sig", 2, 5));

        let t: Vec<&Entry> = m.tables().collect();
        assert_eq!(t.iter().map(|t| (t.name.as_str(), t.rows)).collect::<Vec<_>>(), [("events", 2), ("lake", 6), ("sales_orders", 2)]);
        let orders = t.iter().find(|t| t.name == "sales_orders").unwrap();
        assert_eq!(orders.columns, [("order_id".into(), "integer".into()), ("zip".into(), "text".into()), ("total".into(), "real".into()), ("day".into(), "date".into()), (FILE_COLUMN.into(), "text".into())]);
        assert_eq!(orders.headers[0], ("order_id".into(), "Order ID".into()));
        assert!(t.iter().find(|t| t.name == "lake").unwrap().columns.iter().any(|(n, k)| n == "year" && k == "integer"));

        let run = |sql: &str| query(&copy, |_| Ok(sql.to_string()), 10, soon());
        let r = run("select zip, total, day, source_file from sales_orders order by 1").unwrap();
        assert_eq!(serde_json::to_string(&r.rows).unwrap(), r#"[["00123",10.5,"2024-01-02","sales/orders_2024_01.csv"],["04567",3.0,"2024-02-03","sales/orders_2024_02.csv"]]"#);
        let r = run("select kind, sum(n) as n from events group by kind order by kind").unwrap();
        assert_eq!(serde_json::to_string(&r.rows).unwrap(), r#"[["buy",2],["view",1]]"#);
        let r = run("select year, count(*) from lake group by 1 order by 1").unwrap();
        assert_eq!(serde_json::to_string(&r.rows).unwrap(), r#"[[2024,3],[2025,3]]"#);
        let r = query(&copy, |_| Ok("select * from range(100)".into()), 5, soon()).unwrap();
        assert!(r.truncated && r.rows.len() == 5);
        // A question still running at its deadline is stopped, and one that starts past it does not run.
        let began = Instant::now();
        let slow = "select sum(a.range * b.range) from range(1000000) a, range(1000000) b";
        let e = query(&copy, |_| Ok(slow.into()), 1, Instant::now() + Duration::from_millis(300)).unwrap_err();
        assert!(e.1.starts_with("The question took longer than") && began.elapsed() < Duration::from_secs(10), "{} after {:?}", e.1, began.elapsed());
        assert!(query(&copy, |_| Ok("select 1".into()), 1, Instant::now()).unwrap_err().1.starts_with("The question took longer than"));
        // The names given to the check include DuckDB's own views and the tables behind each view.
        let mut seen = vec![];
        query(&copy, |n| { seen = n.to_vec(); Ok("select 1".into()) }, 1, soon()).unwrap();
        assert!(seen.contains(&"lake".to_string()) && seen.contains(&"t0".to_string()) && seen.iter().any(|n| n.starts_with("duckdb_")), "{seen:?}");

        // Even past the check, the copy reaches no files, settings or extensions, and changes nothing.
        let outside = dir.join("secret.csv");
        std::fs::write(&outside, "a\nleak\n").unwrap();
        for bad in [format!("select * from read_csv({})", text(&outside.to_string_lossy())), format!("select * from {}", text(&outside.to_string_lossy())),
            "select * from read_text('/etc/passwd')".into(), "set enable_external_access = true".into(), "install httpfs".into(), "load httpfs".into(),
            format!("attach {} as x", text(&dir.join("other.duckdb").to_string_lossy())), format!("copy lake to {}", text(&dir.join("out.csv").to_string_lossy())),
            "create table x (a int)".into(), "delete from lake".into()] {
            assert!(run(&bad).is_err(), "{bad}");
        }
        // The same straight on the connection, without the SELECT around it.
        let c = open(&copy, &m).unwrap();
        for bad in ["set enable_external_access = true", "set lock_configuration = false", "install httpfs", "load httpfs", "load '/tmp/x.duckdb_extension'",
            "create table p0.x (a int)", "insert into p1.t0 values (1, 'x', 2026)", "delete from p1.t0", "copy lake to '/tmp/elmu-out.csv'",
            "select * from read_csv('/etc/passwd')", "select * from read_text('/etc/hostname')", &format!("attach {} as x", text(&dir.join("other.duckdb").to_string_lossy()))] {
            assert!(c.execute_batch(bad).is_err(), "{bad}");
        }
        assert!(!dir.join("out.csv").exists() && !dir.join("other.duckdb").exists());

        // Parquet is read where it was downloaded: its table is a view, and the copy holds no rows of it.
        let views: i64 = c.query_row("select count(*) from duckdb_views() where database_name = 'p1' and view_name = 't0'", [], |r| r.get(0)).unwrap();
        assert_eq!(views, 1);
        // Only the files of its tables: another Parquet file in the same folder stays out of reach.
        let hidden = copy.mirror.join("lake/hidden.parquet");
        std::fs::copy(copy.mirror.join("lake/year=2024/part-0.parquet"), &hidden).unwrap();
        let read_hidden = format!("select * from read_parquet({})", text(&hidden.to_string_lossy()));
        assert!(c.execute_batch(&read_hidden).is_err() && run(&read_hidden).is_err());

        // Questions share one open copy, until a new list of tables is in place.
        let first = query(&copy, |_| Ok("select current_setting('max_memory')".into()), 1, soon()).unwrap();
        let shared = |copy: &Copy| SHARED.lock().unwrap().get(&copy.list).map(|s| s.tables.clone());
        let before = shared(&copy).unwrap();
        run("select count(*) from lake").unwrap();
        assert_eq!(shared(&copy).unwrap(), before);
        assert_eq!(first.rows.len(), 1);
        let fewer: Vec<String> = files.iter().filter(|f| !f.starts_with("events")).cloned().collect();
        build(&copy, &groups(&fewer), &stamped(&fewer, "1"), base(), &|_, _| {}).unwrap();
        assert!(run("select * from events").is_err());
        assert_ne!(shared(&copy).unwrap(), before);
        close(&copy);
        assert!(shared(&copy).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_load_opens_tables_as_they_load() {
        let copy = place("first");
        let dir = copy.list.parent().unwrap().to_path_buf();
        for (f, n) in [("a.csv", 1), ("b.csv", 2), ("c.csv", 3)] { put(&copy, f, format!("n\n{n}\n").as_bytes()); }
        let files: Vec<String> = ["a.csv", "b.csv", "c.csv"].iter().map(|s| s.to_string()).collect();
        let run = |sql: &str| query(&copy, |_| Ok(sql.to_string()), 10, soon()).map(|r| serde_json::to_string(&r.rows).unwrap());
        let seen = std::cell::RefCell::new(vec![]);
        let m = build(&copy, &groups(&files), &stamped(&files, "1"), base(), &|done, _| if done == 2 {
            // The first table is in place and answers; the others are not there yet.
            let m = copy.read().unwrap();
            seen.borrow_mut().push((m.waiting, m.tables().map(|t| t.name.clone()).collect::<Vec<_>>(), m.signature.clone()));
            assert_eq!(run("select n from a").unwrap(), "[[1]]");
            assert!(run("select n from c").unwrap_err().1.contains("does not exist"));
        }).unwrap();
        assert_eq!(*seen.borrow(), [(2, vec!["a".to_string()], "sig-partial".to_string())]);
        assert_eq!((m.waiting, m.signature.as_str(), m.tables().count()), (0, "sig", 3));
        assert_eq!(run("select n from c").unwrap(), "[[3]]");

        // Later loads keep the copy they have until the new one is complete.
        put(&copy, "a.csv", b"n\n10\n");
        put(&copy, "c.csv", b"n\n30\n");
        let mut stamps = stamped(&files, "1");
        stamps.insert("a.csv".into(), "2".into());
        stamps.insert("c.csv".into(), "2".into());
        build(&copy, &groups(&files), &stamps, base(), &|done, _| if done == 1 {
            let m = copy.read().unwrap();
            assert_eq!((m.waiting, m.tables().count()), (0, 3));
            assert_eq!(run("select n from a").unwrap(), "[[1]]");
        }).unwrap();
        assert_eq!(run("select n from a").unwrap(), "[[10]]");

        // A first load that stopped halfway is finished later, keeping the tables it had loaded.
        let half = Manifest { signature: "sig-partial".into(), waiting: 1, ..copy.read().unwrap() };
        write(&copy, &half).unwrap();
        let loaded = std::cell::Cell::new(9);
        build(&copy, &groups(&files), &stamps, base(), &|_, total| loaded.set(total)).unwrap();
        assert_eq!(loaded.get(), 0);
        assert_eq!(copy.read().unwrap().signature, "sig");
        close(&copy);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_only_what_changed() {
        let copy = place("changes");
        let dir = copy.list.parent().unwrap().to_path_buf();
        let head = "Order ID,Zip,Total,Day\n";
        put(&copy, "sales/orders_2024_01.csv", format!("{head}1,00123,10.5,2024-01-02\n").as_bytes());
        put(&copy, "sales/orders_2024_02.csv", format!("{head}2,04567,3,2024-02-03\n").as_bytes());
        put(&copy, "people.csv", b"name\nAyu\n");
        let mut files: Vec<String> = ["sales/orders_2024_01.csv", "sales/orders_2024_02.csv", "people.csv"].iter().map(|s| s.to_string()).collect();
        let mut stamps = stamped(&files, "1");
        let work = std::cell::Cell::new(usize::MAX);
        let build_now = |files: &[String], stamps: &HashMap<String, String>| {
            build(&copy, &groups(files), stamps, base(), &|_, total| work.set(total)).unwrap()
        };
        let parts = || std::fs::read_dir(&copy.parts).unwrap().count();
        let rows = |sql: &str| serde_json::to_string(&query(&copy, |_| Ok(sql.to_string()), 50, soon()).unwrap().rows).unwrap();

        let first = build_now(&files, &stamps);
        assert_eq!((work.get(), parts()), (3, 2));
        let range = |m: &Manifest| m.tables().find(|t| t.name == "sales_orders").unwrap().ranges.clone();
        assert_eq!(range(&first), Some(vec![("day".into(), "2024-01-02".into(), "2024-02-03".into())]));
        assert_eq!(first.tables().find(|t| t.name == "people").unwrap().ranges, Some(vec![]));
        // A copy made before ranges were worked out gets them without loading any table again.
        let mut old = first.clone();
        for d in &mut old.groups { for e in &mut d.tables { e.ranges = None } }
        write(&copy, &old).unwrap();
        assert!(copy.read().unwrap().needs_ranges());
        let filled = build_now(&files, &stamps);
        assert_eq!((work.get(), range(&filled), filled.needs_ranges()), (0, range(&first), false));
        // Nothing changed: nothing is loaded again.
        let same = build_now(&files, &stamps);
        assert_eq!((work.get(), parts()), (0, 2));
        assert_eq!(same.groups.iter().map(|d| &d.fingerprint).collect::<Vec<_>>(), first.groups.iter().map(|d| &d.fingerprint).collect::<Vec<_>>());

        // A new month, with a new column: only its table is loaded, by adding the new file's rows.
        put(&copy, "sales/orders_2024_03.csv", format!("Order ID,Zip,Total,Day,Note\n3,00999,7,2024-03-04,gift\n").as_bytes());
        files.push("sales/orders_2024_03.csv".into());
        stamps.insert("sales/orders_2024_03.csv".into(), "1".into());
        let m = build_now(&files, &stamps);
        assert_eq!((work.get(), parts()), (3, 2));
        let orders = m.tables().find(|t| t.name == "sales_orders").unwrap();
        assert!(orders.headers.contains(&("note".into(), "Note".into())) && orders.rows == 3, "{orders:?}");
        assert_eq!(range(&m), Some(vec![("day".into(), "2024-01-02".into(), "2024-03-04".into())]));
        assert_eq!(rows("select order_id, zip, note, source_file from sales_orders order by 1"),
            r#"[[1,"00123",null,"sales/orders_2024_01.csv"],[2,"04567",null,"sales/orders_2024_02.csv"],[3,"00999","gift","sales/orders_2024_03.csv"]]"#);

        // A file that cannot be read is left out, and the rest of its table stays.
        put(&copy, "sales/orders_2024_04.csv", b"Order ID,Zip,Total,Day\n4,\xff\xfe\x00,2,2024-04-01\n\"5,1,1\n");
        files.push("sales/orders_2024_04.csv".into());
        stamps.insert("sales/orders_2024_04.csv".into(), "1".into());
        let m = build_now(&files, &stamps);
        assert_eq!(work.get(), 4);
        assert!(m.skipped.len() == 1 && m.skipped[0].starts_with("sales/orders_2024_04.csv (could not be read"), "{:?}", m.skipped);
        assert_eq!(rows("select count(*) from sales_orders"), "[[3]]");
        assert_eq!(m.files(), 4);

        // A file that changed loads its table again in full; the bad file is still left out, without
        // being looked for again.
        put(&copy, "sales/orders_2024_01.csv", format!("{head}1,00123,99,2024-01-02\n").as_bytes());
        stamps.insert("sales/orders_2024_01.csv".into(), "2".into());
        READS.with(|r| r.set(0));
        let m = build_now(&files, &stamps);
        assert_eq!(READS.with(|r| r.get()), 0);
        assert_eq!((work.get(), parts()), (4, 2));
        assert_eq!(rows("select total from sales_orders where order_id = 1"), "[[99]]");
        assert_eq!(m.skipped.len(), 1);

        // Among many files, the bad ones are found in a few reads, not one read for each file.
        let many: Vec<String> = (1..=64).map(|d| format!("logs/day_{d:02}.csv")).collect();
        for (i, f) in many.iter().enumerate() {
            match i { 20 => put(&copy, f, b"Day,Visits\n2026-01-21,\xff\xfe\n\"broken,1\n"), 50 => put(&copy, f, b"\x00\x01\x02 not text"),
                _ => put(&copy, f, format!("Day,Visits\n2026-01-{:02},{}\n", i + 1, i).as_bytes()) }
        }
        files.extend(many.iter().cloned());
        stamps.extend(stamped(&many, "1"));
        READS.with(|r| r.set(0));
        let m = build_now(&files, &stamps);
        let reads = READS.with(|r| r.get());
        let left: Vec<&str> = m.skipped.iter().filter(|s| s.starts_with("logs/")).map(|s| s.split(' ').next().unwrap()).collect();
        assert_eq!(left, ["logs/day_21.csv", "logs/day_51.csv"], "{:?}", m.skipped);
        assert!(m.skipped.iter().any(|s| s.starts_with("logs/day_51.csv (could not be read: its first line is not text")), "{:?}", m.skipped);
        // DuckDB named the bad file, so it was left out without looking for it, with what is wrong with it.
        assert!(m.skipped.iter().any(|s| s.starts_with("logs/day_21.csv") && s.contains("utf-8")), "{:?}", m.skipped);
        assert_eq!(reads, 0);
        assert_eq!(rows("select count(*), sum(visits) from logs_day"), format!("[[62,{}]]", (0..64).sum::<i64>() - 20 - 50));

        // A table whose files go keeps its origin when its name changes.
        let one = groups(&["daily/2026_11_01.csv".to_string()]);
        let two = groups(&["daily/2026_11_01.csv".to_string(), "daily/2026_11_02.csv".to_string()]);
        assert_eq!((one[0].name.as_str(), two[0].name.as_str()), ("daily_2026_11_01", "daily"));
        assert_eq!(one[0].origin, two[0].origin);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_large_folders_in_chunks() {
        let copy = place("chunks");
        let dir = copy.list.parent().unwrap().to_path_buf();
        let day = |i: usize| format!("logs/day_{i:04}.csv");
        let mut files: Vec<String> = (1..=300).map(day).collect();
        let when = |i: usize| (chrono::NaiveDate::from_ymd_opt(2025, 1, 1).unwrap() + chrono::Days::new(i as u64 - 1)).to_string();
        for (i, f) in files.iter().enumerate() { put(&copy, f, format!("Day,Visits,When\n{},{},{}\n", i + 1, i + 1, when(i + 1)).as_bytes()); }
        let mut stamps = stamped(&files, "1");
        let build_now = |files: &[String], stamps: &HashMap<String, String>| build(&copy, &groups(files), stamps, base(), &|_, _| {}).unwrap();
        let rows = |sql: &str| serde_json::to_string(&query(&copy, |_| Ok(sql.to_string()), 50, soon()).unwrap().rows).unwrap();
        let prints = |m: &Manifest| m.groups[0].chunks.iter().map(|c| c.fingerprint.clone()).collect::<Vec<_>>();
        let changed = |a: &[String], b: &[String]| b.iter().filter(|p| !a.contains(p)).count();

        let m = build_now(&files, &stamps);
        let first = prints(&m);
        assert!(first.len() >= 4, "{first:?}");
        assert!(m.groups[0].error.is_none(), "{:?}", m.skipped);
        assert!(m.groups[0].chunks.iter().all(|c| (1..=CHUNK_MAX).contains(&c.files.len())));
        assert_eq!(std::fs::read_dir(&copy.parts).unwrap().count(), first.len());
        let t = m.tables().next().unwrap();
        assert_eq!((t.name.as_str(), t.rows, m.files()), ("logs_day", 300, 300));
        assert!(t.source.starts_with("From 300 files in logs/"), "{}", t.source);
        assert_eq!(rows("select count(*), sum(visits), count(distinct source_file) from logs_day"), "[[300,45150,300]]");
        // Each chunk's dates join into the table's.
        assert_eq!(t.ranges, Some(vec![("when".into(), "2025-01-01".into(), when(300))]));

        // One file changes: only its chunk is loaded again.
        put(&copy, &day(150), b"Day,Visits\n150,1000\n");
        stamps.insert(day(150), "2".into());
        let m = build_now(&files, &stamps);
        assert_eq!(changed(&first, &prints(&m)), 1);
        assert_eq!(rows("select sum(visits) from logs_day"), format!("[[{}]]", 45150 - 150 + 1000));

        // A bad file added in the middle is left out, and moves the end of one chunk at most.
        let before = prints(&m);
        let bad = "logs/day_01505.csv".to_string();
        put(&copy, &bad, b"Day,Visits\n1,\xff\xfe\n\"broken,1\n");
        files.push(bad.clone());
        files.sort();
        stamps.insert(bad.clone(), "1".into());
        let m = build_now(&files, &stamps);
        assert!(changed(&before, &prints(&m)) <= 2, "{before:?} {:?}", prints(&m));
        assert!(m.skipped.iter().any(|s| s.starts_with("logs/day_01505.csv (could not be read")), "{:?}", m.skipped);
        assert_eq!((m.files(), rows("select count(*) from logs_day")), (300, "[[300]]".to_string()));

        // New days at the end, one with a new column: the chunks before keep their files and rows.
        let before = prints(&m);
        for i in 301..=310 {
            put(&copy, &day(i), if i == 310 { format!("Day,Visits,Note\n{i},{i},sale\n") } else { format!("Day,Visits\n{i},{i}\n") }.as_bytes());
            files.push(day(i));
            stamps.insert(day(i), "1".into());
        }
        let m = build_now(&files, &stamps);
        let after = prints(&m);
        assert_eq!(before[..before.len() - 1], after[..before.len() - 1]);
        assert_eq!(rows("select count(*), count(note) from logs_day"), "[[310,1]]");
        assert_eq!(rows("select note, source_file from logs_day where day = 310"), r#"[["sale","logs/day_0310.csv"]]"#);
        let t = m.tables().next().unwrap();
        assert!(t.columns.iter().any(|(n, _)| n == "note") && t.rows == 310, "{t:?}");

        // Nothing changed: nothing is loaded again, and the copy is still whole.
        let again = build_now(&files, &stamps);
        assert_eq!(prints(&again), after);
        assert!(again.complete(&copy));

        // Back under the size for chunks: one table file again.
        let few: Vec<String> = files.iter().take(50).cloned().collect();
        let m = build_now(&few, &stamps);
        assert!(m.groups[0].chunks.is_empty());
        assert_eq!(std::fs::read_dir(&copy.parts).unwrap().count(), 1);
        assert_eq!(rows("select count(*) from logs_day"), "[[50]]");
        close(&copy);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
