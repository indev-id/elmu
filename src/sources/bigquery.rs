//! Google BigQuery, over its web API, with a service account's key. The key only ever goes into a short-lived signed
//! request to Google's own sign-in address, and the access it gets back is asked for as read-only.
use super::{Check, Collector, Column, Inspection, Outcome::{Fail, Pass, Warn}, QUERY_SECONDS, Rows, Table, Target, pii};
use crate::error::{AppError, Result};
use futures_util::{StreamExt, TryStreamExt};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::{LazyLock, Mutex}, time::{Duration, Instant}};

pub const HOST: &str = "bigquery.googleapis.com";
/// Fixed here rather than read from the key file, so an altered file cannot send a signed request elsewhere.
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// Lets the holder run queries, but not change data, tables or access.
const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform.read-only";
/// Each table takes two requests to look at.
const MOST_TABLES: usize = 500;
const AT_ONCE: usize = 12;
/// Stands for `_PARTITIONTIME`, which a subquery may not pass on under its own name.
pub const ARRIVED: &str = "partition_time";
pub const ARRIVED_KIND: &str = "TIMESTAMP (partition)";
const GB: u64 = 1_000_000_000;

/// Google's own setting for a stand-in server, which needs no sign-in. For tests.
static EMULATOR: LazyLock<Option<String>> = LazyLock::new(|| std::env::var("BIGQUERY_EMULATOR_HOST").ok().filter(|h| !h.is_empty()).map(|h| if h.contains("://") { h } else { format!("http://{h}") }));
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(QUERY_SECONDS + 5))
    .redirect(reqwest::redirect::Policy::none()).build().expect("plain client"));

/// `dataset`, or `project.dataset`.
pub fn is_dataset(s: &str) -> bool {
    let (project, set) = match s.rsplit_once('.') { Some((p, d)) => (Some(p), d), None => (None, s) };
    !set.is_empty() && set.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        // An old project may have its organisation's domain in front, as in example.com:shop.
        && project.is_none_or(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-.:".contains(c)))
}

#[derive(Deserialize)]
struct Key { #[serde(rename = "type")] kind: String, project_id: String, client_email: String, private_key: String }
fn key(t: &Target, password: &str) -> Result<Key> {
    let k: Key = serde_json::from_str(password.trim()).map_err(|_| AppError::bad("That is not a service account key. Paste the whole JSON file that Google Cloud gave you."))?;
    if k.kind != "service_account" { return Err(AppError::bad("That key is of another kind. Create a JSON key for a service account.")); }
    if !k.project_id.chars().all(|c| c.is_ascii_alphanumeric() || "-.:".contains(c)) || k.project_id.is_empty() { return Err(AppError::bad("The key’s project ID is not usable.")); }
    if !k.client_email.eq_ignore_ascii_case(&t.user) { return Err(AppError::bad(format!("That key belongs to {}, not {}.", k.client_email, t.user))); }
    Ok(k)
}

/// Access Google gave out, used until shortly before it runs out.
static TOKENS: LazyLock<Mutex<HashMap<[u8; 32], (String, Instant)>>> = LazyLock::new(Default::default);

struct Session { base: String, token: String, project: String, data_project: String, dataset: String }
async fn session(t: &Target, password: &str) -> Result<Session> {
    let k = key(t, password)?;
    let (data_project, dataset) = t.database.rsplit_once('.').map_or((k.project_id.clone(), t.database.clone()), |(p, d)| (p.into(), d.into()));
    let made = |base: String, token: String| Session { base, token, project: k.project_id.clone(), data_project: data_project.clone(), dataset: dataset.clone() };
    if let Some(e) = &*EMULATOR { return Ok(made(e.clone(), String::new())); }
    let base = format!("https://{HOST}");
    let id = super::login_key(t, password);
    let lock = || TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((tok, until)) = lock().get(&id) && Instant::now() < *until { return Ok(made(base, tok.clone())); }
    let now = chrono::Utc::now().timestamp();
    let signer = EncodingKey::from_rsa_pem(k.private_key.as_bytes()).map_err(|_| AppError::bad("The private key in that file could not be read. Paste the whole file, unchanged."))?;
    let claims = json!({ "iss": k.client_email, "scope": SCOPE, "aud": TOKEN_URL, "iat": now, "exp": now + 3600 });
    let jwt = jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &signer).map_err(AppError::internal)?;
    let r = HTTP.post(TOKEN_URL).form(&[("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", &jwt)]).send().await.map_err(unreachable)?;
    let v: Value = r.json().await.unwrap_or_default();
    let Some(token) = v["access_token"].as_str() else {
        tracing::warn!("BigQuery sign-in: {}", v["error"]);
        return Err(AppError::bad(match v["error_description"].as_str() {
            Some(d) if d.contains("Invalid JWT") && d.contains("time") => "Google refused the key because this server’s clock is wrong.".into(),
            Some(d) => format!("Google refused that key: {}", d.chars().take(200).collect::<String>()),
            None => "Google refused that key. It may have been deleted or turned off.".to_string(),
        }));
    };
    let secs = v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
    let mut m = lock();
    m.retain(|_, (_, until)| Instant::now() < *until);
    m.insert(id, (token.into(), Instant::now() + Duration::from_secs(secs)));
    Ok(made(base, token.into()))
}
fn unreachable(e: reqwest::Error) -> AppError { tracing::warn!("BigQuery: {}", e.without_url()); AppError::bad("Google did not answer. Check that this server can reach the internet.") }

/// What went wrong, in Google's words, with its reason, such as `accessDenied`.
struct Refused { reason: String, message: String }
impl Session {
    async fn call(&self, method: Method, path: &str, query: &[(&str, String)], body: Option<Value>) -> Result<std::result::Result<Value, Refused>> {
        let mut r = HTTP.request(method, format!("{}/bigquery/v2/projects/{path}", self.base)).query(query);
        if !self.token.is_empty() { r = r.bearer_auth(&self.token); }
        if let Some(b) = &body { r = r.json(b); }
        let r = r.send().await.map_err(unreachable)?;
        let ok = r.status().is_success();
        let v: Value = r.json().await.map_err(unreachable)?;
        if ok { return Ok(Ok(v)); }
        let e = &v["error"];
        Ok(Err(Refused { reason: e["errors"][0]["reason"].as_str().or(e["status"].as_str()).unwrap_or_default().into(), message: e["message"].as_str().unwrap_or("no reason given").chars().take(600).collect() }))
    }
    fn set(&self) -> String { format!("{}/datasets/{}", self.data_project, self.dataset) }
}

/// A type as BigQuery writes it, with what is inside a record.
fn type_of(f: &Value) -> String {
    let inner = match f["type"].as_str().unwrap_or("STRING") {
        "RECORD" | "STRUCT" => format!("STRUCT<{}>", f["fields"].as_array().into_iter().flatten().map(|c| format!("{} {}", c["name"].as_str().unwrap_or_default(), type_of(c))).collect::<Vec<_>>().join(", ")),
        "INTEGER" => "INT64".into(), "FLOAT" => "FLOAT64".into(), "BOOLEAN" => "BOOL".into(), t => t.to_string(),
    };
    if f["mode"] == "REPEATED" { format!("ARRAY<{inner}>") } else { inner }
}
/// A record is masked whole, so one that holds anything personal starts masked.
fn personal_inside(f: &Value) -> bool { f["fields"].as_array().into_iter().flatten().any(|c| pii::looks_personal(c["name"].as_str().unwrap_or_default()) || personal_inside(c)) }

fn table_of(schema: &str, v: &Value) -> Table {
    let mut note = v["description"].as_str().unwrap_or_default().to_string();
    let by = v["timePartitioning"]["field"].as_str().or(v["rangePartitioning"]["field"].as_str());
    if v["requirePartitionFilter"] == true || v["timePartitioning"]["requirePartitionFilter"] == true {
        note = format!("Every query must limit {}.{}{note}", by.unwrap_or(ARRIVED), if note.is_empty() { "" } else { " " });
    } else if let Some(by) = by { note = format!("{note}{}Limiting {by} makes a query quicker and cheaper.", if note.is_empty() { "" } else { " " }); }
    Table {
        schema: schema.into(), name: v["tableReference"]["tableId"].as_str().unwrap_or_default().into(), note,
        approx_rows: v["numRows"].as_str().and_then(|n| n.parse().ok()).filter(|_| v["type"] != "VIEW"),
        // A table split by when rows arrived has no column for it. The guard reads this one from BigQuery's own name.
        columns: v["schema"]["fields"].as_array().into_iter().flatten().map(|f| {
            let kind = type_of(f);
            Column { name: f["name"].as_str().unwrap_or_default().into(), masked: personal_inside(f), note: f["description"].as_str().unwrap_or_default().into(), range: None,
                kind: if kind.chars().count() > 600 { format!("{}…", kind.chars().take(600).collect::<String>()) } else { kind } }
        }).chain((v["timePartitioning"].is_object() && by.is_none()).then(|| Column { name: ARRIVED.into(), kind: ARRIVED_KIND.into(), masked: false, note: "When the rows arrived. Limiting it makes a query quicker and cheaper.".into(), range: None })).collect(),
    }
}

/// Rights that would let the account change the tables.
const WRITES: [&str; 4] = ["bigquery.tables.updateData", "bigquery.tables.update", "bigquery.tables.delete", "bigquery.tables.setIamPolicy"];

pub async fn inspect(t: &Target, password: &str) -> Result<Inspection> {
    let s = session(t, password).await?;
    let set = s.set();
    let mut names: Vec<String> = vec![];
    let (mut page, mut more) = (String::new(), false);
    loop {
        let mut q = vec![("maxResults", "1000".to_string())];
        if !page.is_empty() { q.push(("pageToken", page.clone())); }
        let v = s.call(Method::GET, &format!("{set}/tables"), &q, None).await?.map_err(|e| AppError::bad(match e.reason.as_str() {
            "notFound" => format!("There is no dataset called “{}” in the project {}.", s.dataset, s.data_project),
            "accessDenied" => format!("{} may not open that dataset. Give it the role BigQuery Data Viewer on the dataset.", t.user),
            _ => format!("Google answered: {}", e.message),
        }))?;
        names.extend(v["tables"].as_array().into_iter().flatten().filter(|t| t["type"] != "MODEL").filter_map(|t| t["tableReference"]["tableId"].as_str().map(Into::into)));
        page = v["nextPageToken"].as_str().unwrap_or_default().into();
        if names.len() > MOST_TABLES { more = true; names.truncate(MOST_TABLES); break; }
        if page.is_empty() { break; }
    }
    // One table's settings and rights at a time, a dozen side by side.
    let look = |name: String| { let (s, set) = (&s, &set); async move {
        let full = format!("{set}/tables/{name}");
        let rights = format!("{full}:testIamPermissions");
        let (info, rights) = tokio::try_join!(s.call(Method::GET, &full, &[], None), s.call(Method::POST, &rights, &[], Some(json!({ "permissions": WRITES }))))?;
        // A stand-in server has no rights to ask about.
        let held = match rights { Ok(v) => v["permissions"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect(), Err(_) if EMULATOR.is_some() => vec![],
            Err(e) => return Err(AppError::bad(format!("Google would not say what the account may do with {name}: {}", e.message))) };
        Ok::<_, AppError>((info.ok(), held))
    } };
    let seen: Vec<(Option<Value>, Vec<String>)> = futures_util::stream::iter(names.into_iter().map(look)).buffered(AT_ONCE).try_collect().await?;
    let mut held: Vec<String> = vec![];
    for p in seen.iter().flat_map(|x| &x.1) { if !held.contains(p) { held.push(p.clone()); } }
    // A query that reads nothing proves the account may run queries at all.
    if let Err(e) = s.call(Method::POST, &format!("{}/queries", s.project), &[], Some(json!({ "query": "SELECT 1", "useLegacySql": false, "dryRun": true }))).await? {
        return Err(AppError::bad(if e.reason == "accessDenied" { format!("{} may not run queries. Give it the role BigQuery Job User on the project {}.", t.user, s.project) } else { format!("Google answered: {}", e.message) }));
    }
    let gb = crate::limits::now().bigquery_max_gb;
    let mut checks = vec![if held.is_empty() { Check::new(Pass, "The account can only read", "It has no right to change these tables") }
        else { Check::new(Fail, "This account can change data", format!("It holds {}. Give it only BigQuery Data Viewer and BigQuery Job User.", held.join(", "))) },
        Check::new(Pass, "Access is asked for as read-only", "A second lock, set by Elmu each time"),
        Check::new(Pass, "Traffic is encrypted", "TLS, certificate verified"),
        Check::new(Pass, "Queries are capped", format!("30 seconds, 5,000 rows and {gb} GB read each. BigQuery works out the size first, so a larger one costs nothing"))];
    if more { checks.push(Check::new(Warn, "Only some tables are listed", format!("The dataset has more than {MOST_TABLES} tables. Put the ones to ask about in a dataset of their own."))); }
    let tables = seen.iter().filter_map(|x| x.0.as_ref()).map(|v| table_of(&t.database, v)).collect();
    Ok(Inspection { checks, tables, documents: None, origins: Default::default() })
}

fn refused(e: Refused) -> AppError {
    AppError::bad(match e.reason.as_str() {
        "bytesBilledLimitExceeded" => too_big(None),
        "accessDenied" => "The account may not read that. Check its roles in Google Cloud.".into(),
        "quotaExceeded" | "rateLimitExceeded" => "BigQuery is over its quota right now. Try again later.".into(),
        "stopped" | "timeout" => format!("The query took longer than {QUERY_SECONDS} seconds, so it was stopped."),
        _ => format!("The database could not run that: {}", e.message),
    })
}
fn too_big(bytes: Option<u64>) -> String {
    let cap = crate::limits::now().bigquery_max_gb;
    let reads = bytes.map_or("more".to_string(), |b| format!("{} GB", b.div_ceil(GB)));
    format!("That would read {reads}, over the limit of {cap} GB for one question. Name fewer columns or limit the dates.")
}

pub async fn query(t: &Target, password: &str, sql: String, max: usize) -> Result<Rows> {
    let s = session(t, password).await?;
    let path = format!("{}/queries", s.project);
    let cap = crate::limits::now().bigquery_max_gb as u64 * GB;
    // First only checked by BigQuery: what kind of statement it is, and how much it would read.
    let plan = s.call(Method::POST, &path, &[], Some(json!({ "query": sql, "useLegacySql": false, "dryRun": true }))).await?.map_err(refused)?;
    if plan["statementType"].as_str().is_some_and(|k| k != "SELECT") { return Err(AppError::bad("Elmu only reads. Only SELECT queries are allowed.")); }
    let bytes = plan["totalBytesProcessed"].as_str().and_then(|b| b.parse().ok()).unwrap_or(0u64);
    if bytes > cap { return Err(AppError::bad(too_big(Some(bytes)))); }

    let until = Instant::now() + Duration::from_secs(QUERY_SECONDS);
    let wait = || until.saturating_duration_since(Instant::now()).as_millis().min(20_000) as u64;
    let mut got = Collector::new(max);
    let page = (max + 1).min(2_000);
    let mut v = s.call(Method::POST, &path, &[], Some(json!({ "query": sql, "useLegacySql": false, "maxResults": page, "timeoutMs": wait(), "jobTimeoutMs": (QUERY_SECONDS * 1000).to_string(),
        "maximumBytesBilled": cap.to_string(), "formatOptions": { "useInt64Timestamp": true }, "labels": { "app": "elmu" } }))).await?.map_err(refused)?;
    let job = v["jobReference"]["jobId"].as_str().unwrap_or_default().to_string();
    let location = v["jobReference"]["location"].as_str().unwrap_or_default().to_string();
    let mut fields: Vec<Value> = vec![];
    loop {
        if v["jobComplete"] == false {
            if wait() == 0 { return Err(refused(Refused { reason: "timeout".into(), message: String::new() })); }
        } else {
            if fields.is_empty() {
                fields = v["schema"]["fields"].as_array().cloned().unwrap_or_default();
                got.out.columns = fields.iter().map(|f| f["name"].as_str().unwrap_or_default().into()).collect();
            }
            for r in v["rows"].as_array().into_iter().flatten() {
                if !got.push(fields.iter().enumerate().map(|(i, f)| flat(value(f, &r["f"][i]["v"]))).collect()) { return Ok(got.out); }
            }
        }
        let next = v["pageToken"].as_str().unwrap_or_default().to_string();
        if v["jobComplete"] != false && next.is_empty() { return Ok(got.out); }
        if job.is_empty() || !job.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) { return Err(AppError::bad("BigQuery’s answer could not be read.")); }
        let mut q = vec![("maxResults", page.to_string()), ("timeoutMs", wait().to_string()), ("formatOptions.useInt64Timestamp", "true".into())];
        if !location.is_empty() { q.push(("location", location.clone())); }
        if !next.is_empty() { q.push(("pageToken", next)); }
        v = s.call(Method::GET, &format!("{path}/{job}"), &q, None).await?.map_err(refused)?;
    }
}

/// Lists and records are shown as JSON text, like JSON columns elsewhere.
fn flat(v: Value) -> Value { if v.is_object() || v.is_array() { Value::String(v.to_string()) } else { v } }

fn value(f: &Value, v: &Value) -> Value {
    if v.is_null() { return Value::Null; }
    if f["mode"] == "REPEATED" && let Some(list) = v.as_array() {
        let mut one = f.clone();
        one["mode"] = "NULLABLE".into();
        return list.iter().map(|x| value(&one, &x["v"])).collect::<Vec<_>>().into();
    }
    let s = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
    match f["type"].as_str().unwrap_or_default() {
        "RECORD" | "STRUCT" => f["fields"].as_array().into_iter().flatten().enumerate().map(|(i, c)| (c["name"].as_str().unwrap_or_default().to_string(), value(c, &v["f"][i]["v"]))).collect::<Map<_, _>>().into(),
        // A browser counts exactly up to 2^53; larger ones stay text.
        "INTEGER" | "INT64" => s.parse::<i64>().ok().filter(|n| n.unsigned_abs() <= 1 << 53).map_or(s.into(), Value::from),
        "FLOAT" | "FLOAT64" => s.parse::<f64>().ok().filter(|n| n.is_finite()).map_or(s.into(), Value::from),
        "BOOLEAN" | "BOOL" => (s == "true").into(),
        "BYTES" => "[binary]".into(),
        "TIMESTAMP" => moment(&s).unwrap_or(s).into(),
        "DATETIME" => s.replacen('T', " ", 1).into(),
        _ => s.into(),
    }
}
/// Microseconds since 1970, or seconds with a fraction from a server that ignores what was asked.
fn moment(s: &str) -> Option<String> {
    let micros = if s.contains(['.', 'e', 'E']) { (s.parse::<f64>().ok()? * 1e6).round() as i64 } else { s.parse().ok()? };
    Some(chrono::DateTime::from_timestamp_micros(micros)?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datasets() {
        for ok in ["sales", "my-project.sales_2026", "example.com:shop.sales"] { assert!(is_dataset(ok), "{ok}"); }
        for bad in ["", "sales.", ".sales", "a/b", "my project.sales", "sales?x=1", "p.sales-x", "../x"] { assert!(!is_dataset(bad), "{bad}"); }
    }

    #[test]
    fn values() {
        let f = |t: &str| json!({ "name": "x", "type": t });
        assert_eq!(value(&f("INTEGER"), &json!("42")), json!(42));
        assert_eq!(value(&f("INTEGER"), &json!("9007199254740993")), json!("9007199254740993"));
        assert_eq!(value(&f("TIMESTAMP"), &json!("1767348000000000")), json!("2026-01-02 10:00:00 UTC"));
        assert_eq!(value(&f("TIMESTAMP"), &json!("1.767348E9")), json!("2026-01-02 10:00:00 UTC"));
        assert_eq!(value(&f("DATETIME"), &json!("2026-01-02T10:00:00")), json!("2026-01-02 10:00:00"));
        assert_eq!(value(&f("BOOLEAN"), &json!("true")), json!(true));
        assert_eq!(value(&f("NUMERIC"), &Value::Null), Value::Null);
        let items = json!({ "name": "items", "type": "RECORD", "mode": "REPEATED", "fields": [f("STRING"), { "name": "n", "type": "INTEGER" }] });
        assert_eq!(flat(value(&items, &json!([{ "v": { "f": [{ "v": "tent" }, { "v": "2" }] } }]))), Value::String(json!([{ "x": "tent", "n": 2 }]).to_string()));
        assert_eq!(type_of(&items), "ARRAY<STRUCT<x STRING, n INT64>>");
    }

    #[test]
    fn a_record_with_something_personal_starts_masked() {
        let v = json!({ "tableReference": { "tableId": "orders" }, "numRows": "5", "type": "TABLE", "requirePartitionFilter": true, "timePartitioning": { "field": "day" }, "schema": { "fields": [
            { "name": "day", "type": "DATE" }, { "name": "buyer", "type": "RECORD", "fields": [{ "name": "contact", "type": "RECORD", "fields": [{ "name": "email", "type": "STRING" }] }] }] } });
        let t = table_of("sales", &v);
        assert!(!t.columns[0].masked && t.columns[1].masked && t.approx_rows == Some(5));
        assert_eq!(t.note, "Every query must limit day.");
    }

    #[test]
    fn keys_are_checked_before_use() {
        let t = Target { user: "bot@shop.iam.gserviceaccount.com".into(), ..Default::default() };
        let k = |email: &str, kind: &str| json!({ "type": kind, "project_id": "shop", "client_email": email, "private_key": "x", "token_uri": "https://evil.example" }).to_string();
        assert!(key(&t, &k("bot@shop.iam.gserviceaccount.com", "service_account")).is_ok());
        for bad in [k("other@shop.iam.gserviceaccount.com", "service_account"), k("bot@shop.iam.gserviceaccount.com", "authorized_user"), "secret".into()] { assert!(key(&t, &bad).is_err()); }
    }
}
