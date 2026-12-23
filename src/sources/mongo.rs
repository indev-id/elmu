//! MongoDB. The model sends one aggregation as JSON: `{"collection": "...", "pipeline": [...]}`.
//!
//! [`rewrite`] accepts only stages that read, refuses anything that runs code or writes, and puts
//! masking stages in front of every collection the pipeline touches, so private fields are
//! replaced inside the database. Collections are noted as a whole; their fields are found by
//! sampling documents and are not set one by one.
use super::{Check, Collector, Column, Inspection, MASK, Outcome::{Fail, Pass, Warn}, QUERY_SECONDS, Rows, Table, Target, Tls, pii};
use crate::error::{AppError, Result};
use futures_util::TryStreamExt;
use mongodb::{Client, Database, bson::{Bson, Document, doc}, options::{ClientOptions, Credential, ReadPreference, SelectionCriteria, ServerAddress, Tls as MTls, TlsOptions}};
use serde_json::{Map, Value};
use std::{collections::{BTreeMap, HashMap}, sync::{LazyLock, Mutex}, time::{Duration, Instant}};

const MAX_TEXT: usize = 20_000;
const MAX_STAGES: usize = 40;
const MAX_COLLECTIONS: usize = 300;
/// Documents read from each collection to learn its fields.
const SAMPLE: i64 = 200;
const MAX_FIELDS: usize = 300;
const MAX_DEPTH: usize = 4;

/// Stages that only read and reshape documents.
const STAGES: &[&str] = &[
    "$match", "$project", "$addFields", "$set", "$unset", "$group", "$sort", "$limit", "$skip", "$count", "$unwind", "$sortByCount",
    "$bucket", "$bucketAuto", "$facet", "$lookup", "$unionWith", "$replaceRoot", "$replaceWith", "$setWindowFields", "$sample", "$densify", "$fill",
];
/// Refused anywhere in a pipeline: these write, run JavaScript, reach other collections unchecked, or read server state.
const FORBIDDEN: &[&str] = &[
    "$out", "$merge", "$where", "$function", "$accumulator", "$graphLookup", "$documents", "$currentOp", "$collStats", "$indexStats",
    "$listSessions", "$listLocalSessions", "$planCacheStats", "$changeStream", "$changeStreamSplitLargeEvent", "$search", "$searchMeta",
    "$vectorSearch", "$listSearchIndexes", "$queryStats", "$shardedDataDistribution", "$listSampledQueries", "$listClusterCatalog",
    // Search results can quote the text they matched, masked or not.
    "$meta",
];
/// What a read-only login may do. Anything else means it can change something.
const READ_ACTIONS: &[&str] = &[
    "find", "listCollections", "listIndexes", "collStats", "dbStats", "dbHash", "changeStream", "killCursors", "listDatabases",
    "listSearchIndexes", "planCacheRead", "indexStats", "listCollectionsName",
    // MongoDB 8 gives the read role this, for reading the raw form of time-series collections.
    "performRawDataOperations",
];

/// A checked aggregation, ready to run.
#[derive(Debug)]
pub struct Plan { pub collection: String, pub pipeline: Vec<Document> }

type Res<T> = std::result::Result<T, String>;

pub fn rewrite(text: &str, allowed: &[Table]) -> Res<Plan> {
    if text.len() > MAX_TEXT { return Err("That query is too long.".into()); }
    let t = text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    let v: Value = serde_json::from_str(t).map_err(|_| "A MongoDB query is JSON: {\"collection\": \"name\", \"pipeline\": [ ...stages... ]}.".to_string())?;
    let collection = v["collection"].as_str().ok_or("Say which collection to read, as \"collection\".")?;
    let stages = v["pipeline"].as_array().ok_or("Put the stages in a list called \"pipeline\".")?;
    if let Some(k) = forbidden(&v["pipeline"]) { return Err(format!("{k} is not allowed. Elmu only reads.")); }
    if let Some(p) = unseen(&v["pipeline"], allowed) { return Err(format!("“{p}” looks personal and is not a field Elmu knows, so it cannot be read. If it is a name you gave a total, choose another.")); }
    let table = find(allowed, collection)?;
    let mut pipeline = masking(table);
    pipeline.extend(check_pipeline(stages, allowed, false)?);
    Ok(Plan { collection: table.name.clone(), pipeline })
}

fn find<'a>(allowed: &'a [Table], name: &str) -> Res<&'a Table> {
    allowed.iter().find(|t| t.name == name).ok_or_else(|| format!("“{name}” is not a collection Elmu may read."))
}

/// The first key that is not allowed anywhere in the value, if any.
fn forbidden(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => m.iter().find_map(|(k, v)| if FORBIDDEN.contains(&k.as_str()) { Some(k.clone()) } else { forbidden(v) }),
        Value::Array(a) => a.iter().find_map(forbidden),
        _ => None,
    }
}

/// A path that looks personal, which no collection has as a field that may be read. Only some documents are looked at to
/// learn the fields, so a rare one is unknown, unmasked, and refused here instead.
fn unseen(v: &Value, allowed: &[Table]) -> Option<String> {
    let odd = |path: &str| path.split('.').any(pii::looks_personal) && !allowed.iter().flat_map(|t| &t.columns).any(|c| c.name == path);
    match v {
        Value::String(s) => {
            let path = s.strip_prefix("$$ROOT.").or(s.strip_prefix("$$CURRENT.")).or(s.strip_prefix('$'))?;
            (!path.starts_with('$') && odd(path)).then(|| path.to_string())
        }
        Value::Array(a) => a.iter().find_map(|v| unseen(v, allowed)),
        Value::Object(m) => m.iter().find_map(|(k, v)| {
            if k == "$literal" { return None; }
            if k == "$getField" {
                let f = v.as_str().or(v["field"].as_str()).or(v["field"]["$literal"].as_str()).or(v["$literal"].as_str());
                match f { Some(f) if !odd(f) => {} Some(f) => return Some(f.to_string()), None => return Some("$getField".into()) }
            }
            unseen(v, allowed)
        }),
        _ => None,
    }
}

fn check_pipeline(stages: &[Value], allowed: &[Table], in_facet: bool) -> Res<Vec<Document>> {
    if stages.len() > MAX_STAGES { return Err(format!("Use at most {MAX_STAGES} stages.")); }
    stages.iter().map(|s| {
        let m = s.as_object().filter(|m| m.len() == 1).ok_or("Each stage is an object with one key, such as {\"$match\": {...}}.")?;
        let (name, body) = m.iter().next().expect("one key");
        if !STAGES.contains(&name.as_str()) { return Err(format!("The stage {name} is not allowed.")); }
        let body = match name.as_str() {
            "$lookup" => lookup(body, allowed)?,
            "$unionWith" if in_facet => return Err("$unionWith cannot be used inside $facet.".into()),
            "$unionWith" => union_with(body, allowed)?,
            "$facet" if in_facet => return Err("$facet cannot be used inside $facet.".into()),
            "$facet" => {
                let f = body.as_object().ok_or("$facet takes an object of pipelines.")?;
                let mut out = Map::new();
                for (k, p) in f {
                    let list = p.as_array().ok_or("Each $facet entry is a pipeline.")?;
                    out.insert(k.clone(), Value::Array(check_pipeline(list, allowed, true)?.into_iter().map(|d| Bson::Document(d).into_relaxed_extjson()).collect()));
                }
                Value::Object(out)
            }
            _ => body.clone(),
        };
        let mut d = Document::new();
        d.insert(name.clone(), to_bson(body)?);
        Ok(d)
    }).collect()
}

fn to_bson(v: Value) -> Res<Bson> { Bson::try_from(v).map_err(|e| format!("That stage could not be read: {e}")) }

/// A joined collection is masked first, inside the join's own pipeline. Needs MongoDB 5 or later.
fn lookup(body: &Value, allowed: &[Table]) -> Res<Value> {
    let mut m = body.as_object().cloned().ok_or("$lookup takes an object.")?;
    let from = m.get("from").and_then(Value::as_str).ok_or("$lookup needs \"from\", a collection name.")?;
    let t = find(allowed, from)?;
    // The database matches this one against the real values, before the masking inside the join.
    if let Some(f) = m.get("foreignField") {
        let f = f.as_str().ok_or("\"foreignField\" is the name of a field.")?;
        let within = |a: &str, b: &str| a == b || a.strip_prefix(b).is_some_and(|r| r.starts_with('.'));
        let known = t.columns.iter().any(|c| c.name == f);
        if t.columns.iter().any(|c| c.masked && (within(f, &c.name) || within(&c.name, f))) || (!known && f.split('.').any(pii::looks_personal)) { return Err(format!("“{f}” is masked, so it cannot be used to join.")); }
    }
    let given = match m.get("pipeline") { None => vec![], Some(p) => p.as_array().cloned().ok_or("The $lookup pipeline must be a list.")? };
    m.insert("pipeline".into(), joined(t, &given, allowed)?);
    Ok(Value::Object(m))
}

fn union_with(body: &Value, allowed: &[Table]) -> Res<Value> {
    let (coll, given) = match body {
        Value::String(c) => (c.as_str(), vec![]),
        Value::Object(m) => (m.get("coll").and_then(Value::as_str).ok_or("$unionWith needs \"coll\", a collection name.")?,
            match m.get("pipeline") { None => vec![], Some(p) => p.as_array().cloned().ok_or("The $unionWith pipeline must be a list.")? }),
        _ => return Err("$unionWith takes a collection name.".into()),
    };
    let t = find(allowed, coll)?;
    Ok(serde_json::json!({ "coll": t.name, "pipeline": joined(t, &given, allowed)? }))
}

fn joined(t: &Table, given: &[Value], allowed: &[Table]) -> Res<Value> {
    let mut p = masking(t);
    p.extend(check_pipeline(given, allowed, false)?);
    Ok(Value::Array(p.into_iter().map(|d| Bson::Document(d).into_relaxed_extjson()).collect()))
}

/// Replaces each masked field. A field inside a masked one is covered by its parent.
fn masking(t: &Table) -> Vec<Document> {
    let mut paths: Vec<&str> = t.columns.iter().filter(|c| c.masked).map(|c| c.name.as_str()).collect();
    paths.sort_unstable();
    let mut keep: Vec<&str> = vec![];
    for p in paths { if !keep.iter().any(|k| p.starts_with(&format!("{k}."))) { keep.push(p); } }
    if keep.is_empty() { return vec![]; }
    let mut set = Document::new();
    for p in keep { set.insert(p, doc! { "$literal": MASK }); }
    vec![doc! { "$set": set }]
}

async fn connect(t: &Target, password: &str) -> Result<(Client, Database)> {
    let mut o = if t.srv {
        ClientOptions::parse(format!("mongodb+srv://{}/", t.host)).await.map_err(|e| connect_error(e, t))?
    } else {
        let mut o = ClientOptions::default();
        o.hosts = vec![ServerAddress::Tcp { host: t.host.clone(), port: Some(t.port) }];
        o
    };
    o.app_name = Some("elmu".into());
    o.credential = Some(Credential::builder().username(t.user.clone()).password(password.to_string()).source(t.auth_db.clone()).build());
    o.connect_timeout = Some(Duration::from_secs(10));
    o.server_selection_timeout = Some(Duration::from_secs(12));
    // A copy of the data takes the reading when there is one, so the main server is not slowed.
    o.selection_criteria = Some(SelectionCriteria::ReadPreference(ReadPreference::SecondaryPreferred { options: Default::default() }));
    o.tls = match (t.tls, t.srv) {
        (Tls::Prefer, false) => None,
        (Tls::Verify, _) | (Tls::Prefer, true) => Some(MTls::Enabled(TlsOptions::default())),
        (Tls::Require, _) => Some(MTls::Enabled(TlsOptions::builder().allow_invalid_certificates(true).build())),
    };
    let c = Client::with_options(o).map_err(|e| connect_error(e, t))?;
    let db = c.database(&t.database);
    Ok((c, db))
}

fn connect_error(e: mongodb::error::Error, t: &Target) -> AppError {
    use mongodb::error::ErrorKind;
    tracing::warn!("mongodb connection: {e}");
    let at = t.place(super::Kind::Mongodb);
    AppError::bad(match &*e.kind {
        ErrorKind::Authentication { .. } => "MongoDB refused that user and password. Check the auth database too.".into(),
        ErrorKind::ServerSelection { .. } => format!("Nothing answered at {at}, or it would not accept the connection. Check the host, the port, TLS and the firewall."),
        ErrorKind::DnsResolve { .. } => format!("{} could not be found. Check the host name.", t.host),
        ErrorKind::InvalidArgument { message, .. } => format!("That connection is not valid: {message}"),
        ErrorKind::Command(c) if c.code == 13 => "This login may not read that.".into(),
        ErrorKind::Command(c) => format!("MongoDB answered: {}", c.message),
        _ => format!("Elmu could not connect to {at}."),
    })
}

fn query_error(e: mongodb::error::Error) -> AppError {
    use mongodb::error::ErrorKind;
    match &*e.kind {
        ErrorKind::Command(c) if c.code == 50 => AppError::bad(format!("The query took longer than {QUERY_SECONDS} seconds, so it was stopped.")),
        ErrorKind::Command(c) => AppError::bad(format!("MongoDB could not run that: {}", c.message)),
        _ => { tracing::warn!("mongodb query: {e}"); AppError::bad("The connection to MongoDB dropped while reading.") }
    }
}

pub async fn inspect(t: &Target, password: &str) -> Result<Inspection> {
    let (client, db) = connect(t, password).await?;
    let status = db.run_command(doc! { "connectionStatus": 1, "showPrivileges": true }).await.map_err(|e| connect_error(e, t))?;
    let info = status.get_document("authInfo").cloned().unwrap_or_default();
    let users = info.get_array("authenticatedUsers").map(|a| a.len()).unwrap_or(0);
    let mut actions: Vec<String> = vec![];
    for p in info.get_array("authenticatedUserPrivileges").cloned().unwrap_or_default() {
        if let Some(a) = p.as_document().and_then(|d| d.get_array("actions").ok()) {
            for x in a.iter().filter_map(Bson::as_str) { if !actions.iter().any(|y| y == x) { actions.push(x.to_string()); } }
        }
    }
    let extra: Vec<&str> = actions.iter().map(String::as_str).filter(|a| !READ_ACTIONS.contains(a)).collect();
    // Asking for every database needs a right a reader lacks. If it works anyway, the server checks no rights at all.
    let open = !actions.iter().any(|a| a == "listDatabases")
        && client.database("admin").run_command(doc! { "listDatabases": 1, "nameOnly": true, "authorizedDatabases": false }).await.is_ok();

    let mut checks = vec![if users == 0 {
        Check::new(Fail, "No login was checked", "Elmu needs a MongoDB user, so it can prove the user can only read.")
    } else if open {
        Check::new(Fail, "This server does not check rights", "Any login can change data. Turn on access control and use a user with the read role.")
    } else if !extra.is_empty() {
        Check::new(Fail, "This login can change data", format!("It may {}. Use a user with only the read role.", extra.iter().take(5).copied().collect::<Vec<_>>().join(", ")))
    } else {
        Check::new(Pass, "The login can only read", "Its roles allow finding documents and nothing more")
    }];
    checks.push(Check::new(Pass, "Only read stages run", "Elmu refuses stages that write or run code"));
    checks.push(match (t.tls, t.srv) {
        (Tls::Verify, _) | (Tls::Prefer, true) => Check::new(Pass, "Traffic is encrypted", "TLS, certificate verified"),
        (Tls::Require, _) => Check::new(Pass, "Traffic is encrypted", "TLS, certificate not verified"),
        (Tls::Prefer, false) => Check::new(Warn, "Traffic is not encrypted", "Fine on a private network; avoid it across the internet"),
    });
    checks.push(Check::new(Pass, "Queries are capped", "30 seconds and 5,000 documents each"));
    if checks[0].outcome == Fail { return Ok(Inspection { checks, tables: vec![], documents: None, origins: Default::default() }); }

    let listed = db.run_command(doc! { "listCollections": 1, "nameOnly": true, "authorizedCollections": true, "cursor": { "batchSize": 1000 } })
        .await.map_err(query_error)?;
    let mut names: Vec<(String, bool)> = listed.get_document("cursor").and_then(|c| c.get_array("firstBatch")).cloned().unwrap_or_default()
        .iter().filter_map(Bson::as_document).filter_map(|d| {
            let name = d.get_str("name").ok()?;
            let kind = d.get_str("type").unwrap_or("collection");
            (!name.starts_with("system.") && matches!(kind, "collection" | "view")).then(|| (name.to_string(), kind == "view"))
        }).collect();
    names.sort();
    names.truncate(MAX_COLLECTIONS);

    let mut tables = vec![];
    for (name, view) in names {
        let coll = db.collection::<Document>(&name);
        let approx_rows = if view { None } else { coll.estimated_document_count().await.ok().map(|n| n as i64) };
        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        if let Ok(mut docs) = coll.aggregate([doc! { "$sample": { "size": SAMPLE } }]).max_time(Duration::from_secs(10)).await {
            while let Ok(Some(d)) = docs.try_next().await { walk(&d, "", 0, &mut fields); }
        }
        // Of too many fields, the personal ones are always kept, since a field Elmu does not know is not masked.
        let mut fields: Vec<(String, String)> = fields.into_iter().collect();
        fields.sort_by_key(|(n, _)| !n.split('.').any(pii::looks_personal));
        fields.truncate(MAX_FIELDS);
        fields.sort();
        let columns = fields.into_iter().map(|(name, kind)| Column { masked: false, name, kind, note: String::new(), range: None }).collect();
        tables.push(Table { schema: t.database.clone(), name, approx_rows, columns, note: String::new() });
    }
    Ok(Inspection { checks, tables, documents: None, origins: Default::default() })
}

/// Collects field paths and their kinds. Documents inside lists count as part of the list's path.
fn walk(d: &Document, prefix: &str, depth: usize, out: &mut BTreeMap<String, String>) {
    for (k, v) in d {
        if k.is_empty() || k.starts_with('$') || k.contains(['.', '"', '`', '\'', '\\', '\0']) { continue; }
        let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        let kind = kind_of(v);
        match out.get(&path) {
            Some(old) if old != kind && old != "null" && kind != "null" => { out.insert(path.clone(), "mixed".into()); }
            Some(old) if old != "null" => {}
            _ => { out.insert(path.clone(), kind.into()); }
        }
        if depth + 1 >= MAX_DEPTH { continue; }
        match v {
            Bson::Document(sub) => walk(sub, &path, depth + 1, out),
            Bson::Array(a) => for x in a.iter().take(10) { if let Bson::Document(sub) = x { walk(sub, &path, depth + 1, out); } },
            _ => {}
        }
    }
}

fn kind_of(v: &Bson) -> &'static str {
    match v {
        Bson::String(_) => "string", Bson::Int32(_) | Bson::Int64(_) => "int", Bson::Double(_) => "double", Bson::Decimal128(_) => "decimal",
        Bson::Boolean(_) => "bool", Bson::DateTime(_) | Bson::Timestamp(_) => "date", Bson::ObjectId(_) => "objectId",
        Bson::Document(_) => "object", Bson::Array(_) => "array", Bson::Null | Bson::Undefined => "null", _ => "other",
    }
}

/// A MongoDB client keeps its own connections and knows the servers, so one is shared per login and
/// closed after some idle minutes.
static CLIENTS: LazyLock<Mutex<HashMap<[u8; 32], (Client, Database, Instant)>>> = LazyLock::new(Default::default);
const CLIENT_IDLE: Duration = Duration::from_secs(600);
pub fn sweep() { CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, (_, _, used)| used.elapsed() < CLIENT_IDLE); }
async fn shared(t: &Target, password: &str) -> Result<Database> {
    let key = super::login_key(t, password);
    if let Some((_, db, used)) = CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&key) && used.elapsed() < CLIENT_IDLE {
        *used = Instant::now();
        return Ok(db.clone());
    }
    let (c, db) = connect(t, password).await?;
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (c, db.clone(), Instant::now()));
    Ok(db)
}

pub async fn query(t: &Target, password: &str, plan: Plan, max: usize) -> Result<Rows> {
    let db = shared(t, password).await?;
    let mut cursor = db.collection::<Document>(&plan.collection).aggregate(plan.pipeline)
        .max_time(Duration::from_secs(QUERY_SECONDS)).allow_disk_use(false).batch_size(500).await.map_err(query_error)?;
    let mut docs = vec![];
    let mut got = Collector::new(max);
    let mut size = 0;
    while let Some(d) = cursor.try_next().await.map_err(query_error)? {
        size += heft(&Bson::Document(d.clone()));
        docs.push(d);
        if size > super::MAX_BYTES { got.out.truncated = true; break; }
        if docs.len() > got.max_rows { break; }
    }
    // Columns are the top-level fields, in the order they first appear.
    for d in &docs { for k in d.keys() { if !got.out.columns.contains(k) && got.out.columns.len() < 100 { got.out.columns.push(k.clone()); } } }
    let cols = got.out.columns.clone();
    for d in &docs {
        let row = cols.iter().map(|c| d.get(c).map_or(Value::Null, |v| value(c, v))).collect();
        if !got.push(row) { break; }
    }
    Ok(got.out)
}

/// Roughly how much memory a value takes.
fn heft(v: &Bson) -> usize {
    16 + match v { Bson::String(s) => s.len(), Bson::Binary(b) => b.bytes.len(), Bson::Document(d) => d.iter().map(|(k, v)| k.len() + heft(v)).sum(), Bson::Array(a) => a.iter().map(heft).sum(), _ => 0 }
}

/// Text under a field that looks personal is masked here too, for fields the sample did not see.
fn value(key: &str, v: &Bson) -> Value {
    match v {
        Bson::String(s) if pii::looks_personal(key) && s != MASK => Value::String(MASK.into()),
        Bson::String(s) => Value::String(s.clone()),
        Bson::Int32(n) => (*n).into(),
        Bson::Int64(n) if n.unsigned_abs() < 1 << 53 => (*n).into(),
        Bson::Int64(n) => Value::String(n.to_string()),
        Bson::Double(f) => serde_json::Number::from_f64(*f).map_or(Value::Null, Value::Number),
        Bson::Boolean(b) => (*b).into(),
        Bson::Null | Bson::Undefined => Value::Null,
        Bson::ObjectId(o) => Value::String(o.to_hex()),
        Bson::DateTime(d) => Value::String(d.try_to_rfc3339_string().unwrap_or_else(|_| d.to_string())),
        Bson::Decimal128(d) => Value::String(d.to_string()),
        Bson::Binary(_) => Value::String("[binary]".into()),
        Bson::Document(_) | Bson::Array(_) => Value::String(scrub(v.clone().into_relaxed_extjson()).to_string()),
        other => Value::String(other.to_string()),
    }
}

fn scrub(v: Value) -> Value {
    match v {
        // $objectToArray turns a field into its name and value.
        Value::Object(mut m) if m.len() == 2 && m.contains_key("v") && m.get("k").and_then(Value::as_str).is_some_and(pii::looks_personal) => { m.insert("v".into(), MASK.into()); Value::Object(m) }
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| {
            let v = if matches!(v, Value::String(_)) && pii::looks_personal(&k) { Value::String(MASK.into()) } else { scrub(v) };
            (k, v)
        }).collect()),
        Value::Array(a) => Value::Array(a.into_iter().map(scrub).collect()),
        v => v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables() -> Vec<Table> {
        let c = |n: &str, m: bool| Column { name: n.into(), kind: "string".into(), masked: m, note: String::new(), range: None };
        vec![
            Table { schema: "shop".into(), name: "orders".into(), approx_rows: None, note: String::new(), columns: vec![c("total", false), c("customer", false), c("customer.email", true)] },
            Table { schema: "shop".into(), name: "people".into(), approx_rows: None, note: String::new(), columns: vec![c("email", true), c("contact", true), c("contact.phone", true)] },
        ]
    }
    fn run(s: &str) -> Res<Plan> { rewrite(s, &tables()) }
    fn text(p: &Plan) -> String { Bson::Array(p.pipeline.iter().cloned().map(Bson::Document).collect()).into_relaxed_extjson().to_string() }

    #[test]
    fn masks_before_anything_else() {
        let p = run(r#"{"collection": "orders", "pipeline": [{"$group": {"_id": "$customer.email", "n": {"$sum": 1}}}]}"#).unwrap();
        assert_eq!(p.collection, "orders");
        assert_eq!(p.pipeline[0], doc! { "$set": { "customer.email": { "$literal": MASK } } });
        assert!(p.pipeline[1].contains_key("$group"));
        // A parent that is masked covers its children.
        let p = run(r#"{"collection": "people", "pipeline": []}"#).unwrap();
        assert_eq!(p.pipeline, vec![doc! { "$set": { "contact": { "$literal": MASK }, "email": { "$literal": MASK } } }]);
    }

    #[test]
    fn joined_collections_are_masked_too() {
        let p = run(r#"{"collection": "orders", "pipeline": [{"$lookup": {"from": "people", "localField": "customer", "foreignField": "_id", "as": "who"}}]}"#).unwrap();
        assert!(text(&p).contains(r#""$lookup":{"from":"people","localField":"customer","foreignField":"_id","as":"who","pipeline":[{"$set":{"contact""#), "{}", text(&p));
        let p = run(r#"{"collection": "orders", "pipeline": [{"$unionWith": "people"}, {"$facet": {"a": [{"$lookup": {"from": "people", "pipeline": [], "as": "x"}}]}}]}"#).unwrap();
        assert_eq!(text(&p).matches(r#""email":{"$literal":"[masked]"}"#).count(), 2, "{}", text(&p));
    }

    #[test]
    fn ordinary_questions_work() {
        for q in [
            r#"{"collection": "orders", "pipeline": [{"$match": {"total": {"$gt": 5}, "at": {"$gte": {"$date": "2026-01-01T00:00:00Z"}}}}, {"$group": {"_id": null, "sum": {"$sum": "$total"}}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$sort": {"total": -1}}, {"$limit": 5}, {"$project": {"total": 1}}]}"#,
            "```json\n{\"collection\": \"orders\", \"pipeline\": [{\"$count\": \"n\"}]}\n```",
        ] { assert!(run(q).is_ok(), "{q}: {:?}", run(q)); }
    }

    #[test]
    fn refuses_everything_else() {
        for q in [
            "", "db.orders.find()", "{}", r#"{"collection": "secrets", "pipeline": []}"#, r#"{"collection": "orders"}"#,
            r#"{"collection": "orders", "pipeline": [{"$out": "x"}]}"#, r#"{"collection": "orders", "pipeline": [{"$merge": {"into": "x"}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$match": {"$where": "sleep(100)"}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$project": {"x": {"$function": {"body": "1", "args": [], "lang": "js"}}}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$group": {"_id": 1, "x": {"$accumulator": {}}}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$lookup": {"from": "secrets", "localField": "a", "foreignField": "b", "as": "c"}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$lookup": {"localField": "a", "foreignField": "b", "as": "c"}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$unionWith": {"coll": "secrets"}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$graphLookup": {"from": "people"}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$currentOp": {}}]}"#, r#"{"collection": "orders", "pipeline": [{"$collStats": {}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$match": {}, "$out": "x"}]}"#, r#"{"collection": "orders", "pipeline": [{"$facet": {"a": [{"$facet": {}}]}}]}"#,
            r#"{"collection": "orders", "pipeline": [{"$facet": {"a": [{"$out": "x"}]}}]}"#, r#"{"collection": "orders", "pipeline": [{"$documents": [{"a": 1}]}]}"#,
        ] { assert!(run(q).is_err(), "let through: {q}"); }
    }

    #[test]
    fn masked_values_cannot_be_reached_another_way() {
        for p in [r#"[{"$lookup": {"from": "people", "localField": "guess", "foreignField": "email", "as": "x"}}]"#, r#"[{"$lookup": {"from": "people", "localField": "g", "foreignField": "contact.phone", "as": "x"}}]"#,
            r#"[{"$lookup": {"from": "orders", "localField": "g", "foreignField": "customer", "as": "x"}}]"#, r#"[{"$project": {"a": {"$meta": "textScore"}}}]"#, r#"[{"$project": {"a": "$home_phone"}}]"#, r#"[{"$project": {"a": "$$ROOT.home_phone"}}]"#,
            r#"[{"$project": {"a": {"$getField": "home_phone"}}}]"#, r#"[{"$project": {"a": {"$getField": {"field": {"$concat": ["home_", "phone"]}, "input": "$$ROOT"}}}}]"#] {
            assert!(run(&format!(r#"{{"collection": "orders", "pipeline": {p}}}"#)).is_err(), "let through: {p}");
        }
        for p in [r#"[{"$group": {"_id": "$customer.email", "n": {"$sum": 1}}}]"#, r#"[{"$match": {"total": {"$gt": 1}}}, {"$project": {"a": {"$getField": "total"}}}]"#] { assert!(run(&format!(r#"{{"collection": "orders", "pipeline": {p}}}"#)).is_ok(), "{p}"); }
        assert_eq!(scrub(serde_json::json!([{ "k": "email", "v": "a@b.c" }, { "k": "n", "v": "x" }])), serde_json::json!([{ "k": "email", "v": MASK }, { "k": "n", "v": "x" }]));
    }

    #[test]
    fn results_hide_private_text_the_sample_missed() {
        assert_eq!(value("email", &Bson::String("a@b.c".into())), Value::String(MASK.into()));
        assert_eq!(value("email_count", &Bson::Int32(3)), Value::from(3));
        let d = Bson::Document(doc! { "name": "x", "phone": "123", "n": 2 });
        assert_eq!(value("who", &d), Value::String(r#"{"name":"x","phone":"[masked]","n":2}"#.into()));
    }
}
