//! The files in a file source, and what its documents say. Every file is listed, so the AI can tell
//! which files there are. PDF, Word, PowerPoint and text files are read in the background and split
//! into short passages that the AI searches, so it finds what it needs without opening every file.
//!
//! Personal details are masked before any text is stored, by the source's privacy rules and, unless the
//! admin turns it off, by Elmu's own checks for emails, phone numbers, card and bank account numbers.
//! A file is read again only when it changes, or when the masking changes.
use crate::{App, error::{AppError, Result}, sources::{Target, files::{self, Object, Sort, Store}, rules::{Applied, Detect, Rule}}};
use chrono::{DateTime, Utc};
use futures_util::{StreamExt, stream};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, types::Json as Db};
use std::{collections::HashSet, sync::{Mutex, OnceLock}};
use uuid::Uuid;

/// Most documents read in one source. The newest come first.
pub const MAX_DOCS: usize = 10_000;
const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// Most text kept from one document, about 80,000 words.
const MAX_TEXT: usize = 500_000;
/// A few paragraphs: long enough to answer from, short enough to send several at once.
const PASSAGE: usize = 1_200;
const AT_ONCE: usize = 4;

/// Sources being read, and whether something changed while they were, so they are read again after.
#[derive(Default)]
struct Running { now: HashSet<Uuid>, again: HashSet<Uuid> }
fn running() -> std::sync::MutexGuard<'static, Running> {
    static R: OnceLock<Mutex<Running>> = OnceLock::new();
    R.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}
fn busy(id: Uuid) -> bool { running().now.contains(&id) }

/// Starts reading a source's files in the background. When that is already happening, it goes round
/// once more after, so a change to its folders or privacy rules is never missed.
pub fn start(app: &App, id: Uuid) {
    {
        let mut r = running();
        if !r.now.insert(id) { r.again.insert(id); return; }
    }
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            let r = sync(&app, id).await;
            if let Err(e) = r {
                tracing::warn!("reading the files of source {id}: {}", e.1);
                let _ = sqlx::query("update sources set index_state = 'failed', index_error = $2, index_finished = now() where id = $1")
                    .bind(id).bind(&e.1).execute(&app.db).await;
            }
            let mut r = running();
            if !r.again.remove(&id) { r.now.remove(&id); break; }
        }
    });
}

/// Every live file source is checked for changed files. Run by housekeeping once an hour.
pub async fn sync_all(app: &App) {
    let ids: Vec<Uuid> = sqlx::query_scalar("select id from sources where kind = 'files' and active").fetch_all(&app.db).await.unwrap_or_default();
    for id in ids { start(app, id); }
}

/// A reading that was cut short by a restart is not running any more.
pub async fn reset(app: &App) {
    let _ = sqlx::query("update sources set index_state = 'idle' where index_state = 'running'").execute(&app.db).await;
}

/// How many files a source lists, and how many documents can be searched.
pub async fn counts(app: &App, id: Uuid) -> Result<(i64, i64)> {
    Ok(sqlx::query_as("select count(*), count(*) filter (where status = 'read') from source_files where source_id = $1").bind(id).fetch_one(&app.db).await?)
}

/// Removes what was read from a source's documents, such as when it is paused. The list of files stays.
pub async fn forget(app: &App, id: Uuid) -> Result<()> {
    let mut tx = app.db.begin().await?;
    sqlx::query("delete from source_passages where source_id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("update source_files set status = 'listed', note = '', passages = 0, read_etag = null, read_at = null where source_id = $1 and sort = 'document'").bind(id).execute(&mut *tx).await?;
    sqlx::query("update sources set index_done = 0, index_total = 0 where id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// The masking used for documents: the source's rules, and Elmu's own checks unless turned off.
fn masking(rules: &[Rule], private: bool) -> (Applied, String) {
    let mut all: Vec<Rule> = rules.iter().filter(|r| !matches!(r, Rule::Guide { .. })).cloned().collect();
    if private {
        for d in [Detect::Email, Detect::Phone, Detect::Card, Detect::Iban] { all.push(Rule::Values { detect: d, pattern: String::new(), on: true }); }
    }
    let sig = Sha256::digest(serde_json::to_vec(&all).unwrap_or_default()).iter().take(12).map(|b| format!("{b:02x}")).collect();
    (Applied::new(&all), sig)
}

#[derive(FromRow)]
struct Doc { key: String, object: String, size: i64, etag: String, read_etag: Option<String> }

async fn sync(app: &App, id: Uuid) -> Result<()> {
    type Row = (String, Db<Target>, Vec<u8>, Db<Vec<Rule>>, bool, bool, bool, String);
    let row: Option<Row> = sqlx::query_as("select kind, config, secret, rules, active, docs_read, docs_private, index_mask from sources where id = $1")
        .bind(id).fetch_optional(&app.db).await?;
    let Some((kind, target, secret, rules, active, read, private, mask_was)) = row else { return Ok(()) };
    if kind != "files" || !active { return Ok(()); }
    let t = target.0;
    let password = app.vault.open(&format!("source:{id}"), &secret).map_err(AppError::internal)?;
    sqlx::query("update sources set index_state = 'running', index_started = now(), index_error = null, index_done = 0, index_total = 0 where id = $1").bind(id).execute(&app.db).await?;

    // 1. The list of files, kept the same as the bucket. A file that is gone takes its passages with it.
    let store = Store::new(&t, &password)?;
    let listed: Vec<(String, Object, Sort)> = store.list().await?.into_iter().filter(|o| !o.key.ends_with('/')).filter_map(|o| {
        let rel = files::relative(&t, &o.key);
        (!rel.is_empty() && files::wanted(&t, &rel)).then(|| { let s = Sort::of(&o.key); (rel, o, s) })
    }).collect();
    let keys: Vec<&str> = listed.iter().map(|(k, _, _)| k.as_str()).collect();
    let mut tx = app.db.begin().await?;
    sqlx::query("delete from source_files where source_id = $1 and not (key = any($2))").bind(id).bind(&keys).execute(&mut *tx).await?;
    for chunk in listed.chunks(5_000) {
        let (mut k, mut obj, mut size, mut etag, mut modified, mut sort) = (vec![], vec![], vec![], vec![], vec![], vec![]);
        for (rel, o, s) in chunk { k.push(rel.as_str()); obj.push(o.key.as_str()); size.push(o.size as i64); etag.push(o.etag.as_str()); modified.push(o.modified); sort.push(s.as_str()); }
        sqlx::query("insert into source_files (source_id, key, object, size, etag, modified, sort)
                select $1, * from unnest($2::text[], $3::text[], $4::int8[], $5::text[], $6::timestamptz[], $7::text[])
                on conflict (source_id, key) do update set object = excluded.object, size = excluded.size, etag = excluded.etag, modified = excluded.modified, sort = excluded.sort")
            .bind(id).bind(&k).bind(&obj).bind(&size).bind(&etag).bind(&modified).bind(&sort).execute(&mut *tx).await?;
    }
    // A file that stopped being a document (renamed, say) keeps no passages.
    sqlx::query("delete from source_passages p using source_files f where f.source_id = $1 and p.source_id = f.source_id and p.key = f.key and f.sort <> 'document'").bind(id).execute(&mut *tx).await?;

    // 2. When the masking changed, everything read before is removed at once and read again.
    let (mask, sig) = masking(&rules.0, private);
    if !read || sig != mask_was {
        sqlx::query("delete from source_passages where source_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("update source_files set status = 'listed', note = '', passages = 0, read_etag = null, read_at = null where source_id = $1 and sort = 'document'").bind(id).execute(&mut *tx).await?;
        sqlx::query("update sources set index_mask = $2 where id = $1").bind(id).bind(if read { sig.as_str() } else { "" }).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if !read {
        sqlx::query("update sources set index_state = 'idle', index_finished = now() where id = $1").bind(id).execute(&app.db).await?;
        return Ok(());
    }

    // 3. Which documents to read: new or changed ones, newest first, up to the limits.
    let docs: Vec<Doc> = sqlx::query_as("select key, object, size, etag, read_etag from source_files where source_id = $1 and sort = 'document' order by modified desc nulls last, key")
        .bind(id).fetch_all(&app.db).await?;
    let (mut over, mut big, mut todo) = (vec![], vec![], vec![]);
    for (i, d) in docs.into_iter().enumerate() {
        if i >= MAX_DOCS { over.push(d.key) }
        else if d.size as u64 > MAX_BYTES { big.push(d.key) }
        else if d.read_etag.as_deref() != Some(d.etag.as_str()) { todo.push(d) }
    }
    for (keys, why) in [(&over, format!("Only the newest {MAX_DOCS} documents are read.")), (&big, "Larger than 20 MB.".to_string())] {
        if keys.is_empty() { continue; }
        sqlx::query("delete from source_passages where source_id = $1 and key = any($2)").bind(id).bind(keys).execute(&app.db).await?;
        sqlx::query("update source_files set status = 'skipped', note = $3, passages = 0, read_etag = etag where source_id = $1 and key = any($2)").bind(id).bind(keys).bind(why).execute(&app.db).await?;
    }

    let mask = std::sync::Arc::new(mask);
    // 4. Read them, a few at a time, saying how far it has got.
    let total = todo.len();
    sqlx::query("update sources set index_total = $2 where id = $1").bind(id).bind(total as i32).execute(&app.db).await?;
    let mut done = 0;
    let mut reads = stream::iter(todo).map(|d| read_one(app, &store, id, &mask, d)).buffer_unordered(AT_ONCE);
    while let Some(r) = reads.next().await {
        if let Err(e) = r { tracing::warn!("saving a document of source {id}: {}", e.1); }
        done += 1;
        if done % 10 == 0 || done == total {
            sqlx::query("update sources set index_done = $2 where id = $1").bind(id).bind(done as i32).execute(&app.db).await?;
            // Paused, removed, or its masking changed while reading: stop here. A pause removes what was read.
            let now: Option<bool> = sqlx::query_scalar("select active from sources where id = $1").bind(id).fetch_optional(&app.db).await?;
            if now != Some(true) {
                drop(reads);
                if now == Some(false) { forget(app, id).await?; }
                sqlx::query("update sources set index_state = 'idle', index_finished = now() where id = $1").bind(id).execute(&app.db).await?;
                return Ok(());
            }
            if running().again.contains(&id) { break; }
        }
    }
    sqlx::query("update sources set index_state = 'idle', index_finished = now() where id = $1").bind(id).execute(&app.db).await?;
    Ok(())
}

/// Reads one document into passages. A file that cannot be read is marked with the reason, and is
/// tried again only when it changes, or next time if it could not be downloaded.
async fn read_one(app: &App, store: &Store<'_>, id: Uuid, mask: &std::sync::Arc<Applied>, d: Doc) -> Result<()> {
    let o = Object { key: d.object.clone(), size: d.size as u64, etag: d.etag.clone(), modified: None };
    let mut fetched = false;
    let got = match store.download_up_to(&o, MAX_BYTES).await {
        Err(e) => Err(format!("Could not be downloaded: {}", e.1.trim_end_matches('.'))),
        Ok(bytes) => {
            let name = d.key.clone();
            fetched = true;
            let mask = mask.clone();
            // Masking and splitting a long document takes a while, so it runs away from the threads that answer requests.
            match crate::files::text_safely(&name, &bytes, MAX_TEXT).await {
                Ok(t) => Ok(tokio::task::spawn_blocking(move || passages(&mask.mask_text(&t))).await.map_err(AppError::internal)?),
                Err(e) => Err(e),
            }
        }
    };
    let mut tx = app.db.begin().await?;
    sqlx::query("delete from source_passages where source_id = $1 and key = $2").bind(id).bind(&d.key).execute(&mut *tx).await?;
    match got {
        Ok(list) if !list.is_empty() => {
            let words = d.key.replace(['/', '_', '-', '.'], " ");
            sqlx::query("insert into source_passages (source_id, key, n, body, search)
                    select $1, $2, p.n, p.body, setweight(to_tsvector('simple', $3), 'A') || setweight(to_tsvector('english', p.body), 'B') || to_tsvector('simple', p.body)
                    from unnest($4::text[]) with ordinality as p(body, n)")
                .bind(id).bind(&d.key).bind(&words).bind(&list).execute(&mut *tx).await?;
            sqlx::query("update source_files set status = 'read', note = '', passages = $3, read_etag = $4, read_at = now() where source_id = $1 and key = $2")
                .bind(id).bind(&d.key).bind(list.len() as i32).bind(&d.etag).execute(&mut *tx).await?;
        }
        Ok(_) => { mark(&mut tx, id, &d, "No text was found in it. A scanned page has none to read.").await?; }
        Err(why) => {
            mark(&mut tx, id, &d, &why).await?;
            // A download that failed may work next time, so it is tried again then.
            if !fetched { sqlx::query("update source_files set read_etag = null where source_id = $1 and key = $2").bind(id).bind(&d.key).execute(&mut *tx).await?; }
        }
    }
    tx.commit().await?;
    Ok(())
}

async fn mark(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: Uuid, d: &Doc, why: &str) -> Result<()> {
    sqlx::query("update source_files set status = 'failed', note = $3, passages = 0, read_etag = $4, read_at = now() where source_id = $1 and key = $2")
        .bind(id).bind(&d.key).bind(why.chars().take(200).collect::<String>()).bind(&d.etag).execute(&mut **tx).await?;
    Ok(())
}

/// Splits text into passages of a few paragraphs, breaking long paragraphs between sentences.
pub fn passages(text: &str) -> Vec<String> {
    let text = text.replace('\0', "");
    let mut out = vec![];
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| { let t = cur.trim(); if !t.is_empty() { out.push(t.to_string()); } cur.clear(); };
    for para in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if cur.chars().count() + para.chars().count() > PASSAGE && !cur.is_empty() { flush(&mut cur, &mut out); }
        if para.chars().count() <= PASSAGE { cur.push_str(para); cur.push_str("\n\n"); continue; }
        // A long paragraph is cut after a sentence, or failing that a space, near the passage length.
        let mut rest = para;
        // Looks no further than one passage each time, so one very long paragraph does not take minutes.
        while let Some((limit, _)) = rest.char_indices().nth(PASSAGE) {
            let window = &rest[..limit];
            let cut = window.rfind(". ").map(|i| i + 1).filter(|i| *i > limit / 2).or_else(|| window.rfind(char::is_whitespace).filter(|i| *i > limit / 2)).unwrap_or(limit);
            cur.push_str(rest[..cut].trim());
            flush(&mut cur, &mut out);
            rest = rest[cut..].trim_start();
        }
        cur.push_str(rest);
        cur.push_str("\n\n");
    }
    flush(&mut cur, &mut out);
    out
}

/// Words to search for: letters and digits, without the most common words, which match everything.
fn terms(words: &str) -> Vec<String> {
    const COMMON: &[&str] = &["is", "it", "of", "to", "in", "on", "a", "an", "the", "and", "for", "with", "that", "this", "from", "are", "was", "our", "you", "your", "what", "how", "about", "which", "who", "when", "where", "does", "have", "has", "can", "any", "all", "dan", "yang", "untuk", "dengan", "ini", "itu", "di", "ke", "dari"];
    let mut out: Vec<String> = vec![];
    for w in words.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase) {
        if w.chars().count() < 2 || COMMON.contains(&w.as_str()) || out.contains(&w) { continue; }
        out.push(w);
        if out.len() == 12 { break; }
    }
    out
}

#[derive(Serialize, FromRow, Clone)]
pub struct Hit { pub key: String, pub n: i32, pub body: String, pub modified: Option<DateTime<Utc>> }

/// The passages that best fit the words, at most two from one file, so several files have a say.
pub async fn search(app: &App, id: Uuid, words: &str, folder: &str, most: usize) -> Result<Vec<Hit>> {
    let t = terms(words);
    if t.is_empty() { return Ok(vec![]); }
    let q = t.join(" | ");
    let rows: Vec<Hit> = sqlx::query_as(
        "with q as (select to_tsquery('english', $2) || to_tsquery('simple', $2) as q)
         select p.key, p.n, p.body, f.modified from source_passages p join source_files f on f.source_id = p.source_id and f.key = p.key, q
         where p.source_id = $1 and p.search @@ q.q and ($3 = '' or left(p.key, length($3) + 1) = $3 || '/')
         order by ts_rank_cd(p.search, q.q, 32) desc, f.modified desc nulls last limit 80")
        .bind(id).bind(&q).bind(folder.trim().trim_matches('/')).fetch_all(&app.db).await?;
    let mut per: std::collections::HashMap<String, usize> = Default::default();
    Ok(rows.into_iter().filter(|h| { let n = per.entry(h.key.clone()).or_default(); *n += 1; *n <= 2 }).take(most).collect())
}

/// Passages of one document in order, from passage `from`.
pub async fn read(app: &App, id: Uuid, key: &str, from: i32, count: i64) -> Result<(Vec<Hit>, i32)> {
    let total: Option<i32> = sqlx::query_scalar("select passages from source_files where source_id = $1 and key = $2 and status = 'read'").bind(id).bind(key).fetch_optional(&app.db).await?;
    let Some(total) = total else { return Ok((vec![], 0)) };
    let rows = sqlx::query_as("select p.key, p.n, p.body, f.modified from source_passages p join source_files f on f.source_id = p.source_id and f.key = p.key
            where p.source_id = $1 and p.key = $2 and p.n >= $3 order by p.n limit $4")
        .bind(id).bind(key).bind(from.max(1)).bind(count).fetch_all(&app.db).await?;
    Ok((rows, total))
}

#[derive(Serialize, FromRow)]
pub struct FileRow { pub key: String, pub size: i64, pub modified: Option<DateTime<Utc>>, pub sort: String, pub status: String, pub note: String, pub passages: i32 }

/// What to list: any of these may be left empty.
#[derive(Default, serde::Deserialize)]
pub struct Filter {
    #[serde(default)] pub folder: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub sort: String,
    #[serde(default)] pub status: String,
    #[serde(default)] pub since: Option<DateTime<Utc>>,
    #[serde(default)] pub offset: i64,
}

#[derive(Serialize)]
pub struct Listing { pub folders: Vec<(String, i64)>, pub files: Vec<FileRow>, pub total: i64 }

/// Files in a folder, newest first, with the folders one level down and how many files each holds.
pub async fn list(app: &App, id: Uuid, f: &Filter, limit: i64) -> Result<Listing> {
    let folder = f.folder.trim().trim_matches('/').to_string();
    let name = f.name.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    const WHERE: &str = "source_id = $1 and ($2 = '' or left(key, length($2) + 1) = $2 || '/') and ($3 = '' or key ilike '%' || $3 || '%')
        and ($4 = '' or sort = $4) and ($5 = '' or status = $5) and ($6::timestamptz is null or modified >= $6)";
    let files: Vec<FileRow> = sqlx::query_as(&format!("select key, size, modified, sort, status, note, passages from source_files where {WHERE} order by modified desc nulls last, key limit $7 offset $8"))
        .bind(id).bind(&folder).bind(&name).bind(&f.sort).bind(&f.status).bind(f.since).bind(limit).bind(f.offset.max(0)).fetch_all(&app.db).await?;
    let total: i64 = sqlx::query_scalar(&format!("select count(*) from source_files where {WHERE}"))
        .bind(id).bind(&folder).bind(&name).bind(&f.sort).bind(&f.status).bind(f.since).fetch_one(&app.db).await?;
    let folders: Vec<(String, i64)> = sqlx::query_as(
        "with inside as (select substr(key, case when $2 = '' then 1 else length($2) + 2 end) as rest from source_files
                         where source_id = $1 and ($2 = '' or left(key, length($2) + 1) = $2 || '/'))
         select split_part(rest, '/', 1), count(*) from inside where position('/' in rest) > 0 group by 1 order by 2 desc, 1 limit 40")
        .bind(id).bind(&folder).fetch_all(&app.db).await?;
    Ok(Listing { folders, files, total })
}

/// How the reading is going, and what the source holds.
pub async fn status(app: &App, id: Uuid) -> Result<serde_json::Value> {
    type S = (String, i32, i32, Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<String>, bool, bool);
    let (state, done, total, started, finished, error, read, private): S = sqlx::query_as(
        "select index_state, index_done, index_total, index_started, index_finished, index_error, docs_read, docs_private from sources where id = $1")
        .bind(id).fetch_optional(&app.db).await?.ok_or_else(|| AppError::not_found("That source does not exist."))?;
    let counts: Vec<(String, String, i64, i64)> = sqlx::query_as("select sort, status, count(*), coalesce(sum(passages), 0) from source_files where source_id = $1 group by 1, 2")
        .bind(id).fetch_all(&app.db).await?;
    let n = |sort: &str, status: Option<&str>| counts.iter().filter(|c| c.0 == sort && status.is_none_or(|s| c.1 == s)).map(|c| c.2).sum::<i64>();
    let state = if busy(id) { "running" } else if state == "running" { "idle" } else { state.as_str() };
    Ok(serde_json::json!({
        "state": state, "done": done, "total": total, "started": started, "finished": finished, "error": error, "read_documents": read, "private": private,
        "files": counts.iter().map(|c| c.2).sum::<i64>(), "data": n("data", None), "documents": n("document", None), "other": n("other", None),
        "read": n("document", Some("read")), "failed": n("document", Some("failed")), "skipped": n("document", Some("skipped")),
        "passages": counts.iter().map(|c| c.3).sum::<i64>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passages_keep_paragraphs_together_and_cut_long_ones_between_sentences() {
        let short = "Returns are accepted within 30 days.\n\nDamaged items are replaced free of charge.";
        assert_eq!(passages(short).len(), 1);
        let long = "This is one sentence about the policy. ".repeat(100);
        let p = passages(&long);
        assert!(p.len() >= 3, "{}", p.len());
        assert!(p.iter().all(|x| x.chars().count() <= PASSAGE + 2 && x.ends_with('.')), "{p:?}");
        assert!(passages("a\0b").iter().all(|x| !x.contains('\0')));
    }

    #[test]
    fn search_words_leave_out_common_ones() {
        assert_eq!(terms("What is the refund policy for DAMAGED items, 2024?"), vec!["refund", "policy", "damaged", "items", "2024"]);
        assert!(terms("a ? !").is_empty());
    }

    #[test]
    fn documents_are_masked_by_default() {
        let (m, a) = masking(&[], true);
        assert_eq!(m.mask_text("Write to ayu@example.com or call +62 812 3456 7890."), "Write to [masked] or call [masked].");
        let (off, b) = masking(&[], false);
        assert_eq!(off.mask_text("ayu@example.com"), "ayu@example.com");
        assert_ne!(a, b);
    }
}
