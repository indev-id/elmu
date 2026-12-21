use super::{Check, Collector, Column, Inspection, Outcome::{Fail, Pass, Warn}, QUERY_SECONDS, Rows, Table, Target, Tls, connect_error, query_error};
use crate::error::Result;
use std::{sync::LazyLock, time::Instant};
use futures_util::TryStreamExt;
use serde_json::Value;
use sqlx::{Column as _, ConnectOptions, Connection, Executor, PgConnection, Row, TypeInfo, ValueRef, postgres::{PgConnectOptions, PgRow, PgSslMode}};

async fn connect(t: &Target, password: &str) -> Result<PgConnection> {
    let ssl = match t.tls { Tls::Prefer => PgSslMode::Prefer, Tls::Require => PgSslMode::Require, Tls::Verify => PgSslMode::VerifyFull };
    PgConnectOptions::new_without_pgpass().application_name("elmu")
        .host(&t.host).port(t.port).database(&t.database).username(&t.user).password(password).ssl_mode(ssl)
        .disable_statement_logging().connect().await.map_err(|e| connect_error(e, t))
}

/// Every session starts with these. The empty search path stops bare names from resolving.
fn session() -> String {
    format!("begin transaction read only; set local statement_timeout = {}; set local lock_timeout = 2000; \
             set local standard_conforming_strings = on; set local search_path = ''", QUERY_SECONDS * 1000)
}

pub async fn inspect(t: &Target, password: &str) -> Result<Inspection> {
    let mut c = connect(t, password).await?;
    c.execute(session().as_str()).await.map_err(query_error)?;
    let mut checks = vec![];

    let powers: Vec<String> = sqlx::query_scalar(
        "select p from pg_catalog.pg_roles r, lateral (values
            (r.rolsuper, 'is a superuser'), (r.rolcreaterole, 'can create logins'), (r.rolcreatedb, 'can create databases'),
            (r.rolreplication, 'can replicate the server'), (r.rolbypassrls, 'skips row security'),
            (pg_catalog.pg_has_role(r.oid, 'pg_write_server_files', 'member'), 'can write files on the server'),
            (pg_catalog.pg_has_role(r.oid, 'pg_read_server_files', 'member'), 'can read files on the server'),
            (pg_catalog.pg_has_role(r.oid, 'pg_execute_server_program', 'member'), 'can run programs on the server')
         ) v(has, p) where r.rolname = current_user and v.has")
        .fetch_all(&mut c).await.map_err(query_error)?;
    let writable: Vec<String> = sqlx::query_scalar(
        "select n.nspname || '.' || c.relname from pg_catalog.pg_class c join pg_catalog.pg_namespace n on n.oid = c.relnamespace
         where c.relkind in ('r','p','v','m','f') and n.nspname not in ('pg_catalog','information_schema') and n.nspname !~ '^pg_(toast|temp)'
           and pg_catalog.has_schema_privilege(n.oid, 'usage')
           and (pg_catalog.has_table_privilege(c.oid, 'insert, update, delete, truncate') or pg_catalog.has_any_column_privilege(c.oid, 'insert, update'))
         order by 1 limit 4")
        .fetch_all(&mut c).await.map_err(query_error)?;
    let creatable: Vec<String> = sqlx::query_scalar(
        "select nspname::text from pg_catalog.pg_namespace where nspname !~ '^pg_' and nspname <> 'information_schema'
           and pg_catalog.has_schema_privilege(oid, 'create') order by 1 limit 4")
        .fetch_all(&mut c).await.map_err(query_error)?;

    checks.push(if !powers.is_empty() { Check::new(Fail, "This login is too powerful", format!("It {}. Use a login that can only select.", powers.join(", "))) }
        else if !writable.is_empty() { Check::new(Fail, "This login can change data", format!("It may write to {}. Use a login that can only select.", writable.join(", "))) }
        else { Check::new(Pass, "The login can only select", "It has no right to insert, update or delete") });
    if powers.is_empty() && !creatable.is_empty() {
        // Postgres 14 and older let everyone do this by default, so it is a warning.
        checks.push(Check::new(Warn, "The login can add new tables", format!("Elmu never will. To close it: revoke create on schema {} from public;", creatable[0])));
    }
    checks.push(Check::new(Pass, "Sessions open read-only", "A second lock, set by Elmu each time"));
    let ssl: bool = sqlx::query_scalar("select coalesce((select ssl from pg_catalog.pg_stat_ssl where pid = pg_catalog.pg_backend_pid()), false)")
        .fetch_one(&mut c).await.map_err(query_error)?;
    checks.push(match (ssl, t.tls) {
        (true, Tls::Verify) => Check::new(Pass, "Traffic is encrypted", "TLS, certificate verified"),
        (true, _) => Check::new(Pass, "Traffic is encrypted", "TLS, certificate not verified"),
        _ => Check::new(Warn, "Traffic is not encrypted", "Fine on a private network; avoid it across the internet"),
    });
    checks.push(Check::new(Pass, "Queries are capped", "30 seconds and 5,000 rows each"));

    // Comments made with COMMENT ON become the first notes.
    let rows: Vec<(String, String, i64, String, String, String, String)> = sqlx::query_as(
        "select n.nspname::text, c.relname::text, c.reltuples::int8, a.attname::text, pg_catalog.format_type(a.atttypid, a.atttypmod),
                coalesce(pg_catalog.obj_description(c.oid, 'pg_class'), ''), coalesce(pg_catalog.col_description(c.oid, a.attnum), '')
         from pg_catalog.pg_class c join pg_catalog.pg_namespace n on n.oid = c.relnamespace
         join pg_catalog.pg_attribute a on a.attrelid = c.oid and a.attnum > 0 and not a.attisdropped
         where c.relkind in ('r','p','v','m','f') and not c.relispartition
           and n.nspname not in ('pg_catalog','information_schema') and n.nspname !~ '^pg_(toast|temp)'
           and pg_catalog.has_schema_privilege(n.oid, 'usage') and pg_catalog.has_column_privilege(c.oid, a.attnum, 'select')
         order by 1, 2, a.attnum limit 50000")
        .fetch_all(&mut c).await.map_err(query_error)?;
    let mut tables: Vec<Table> = vec![];
    for (schema, name, n, col, kind, about, note) in rows {
        if tables.last().is_none_or(|t| t.schema != schema || t.name != name) {
            // -1 means the table was never analysed, so there is no estimate.
            tables.push(Table { schema, name, approx_rows: (n >= 0).then_some(n), columns: vec![], note: about });
        }
        tables.last_mut().expect("just pushed").columns.push(Column { name: col, kind, masked: false, note, range: None });
    }
    let _ = c.close().await;
    Ok(Inspection { checks, tables, documents: None, origins: Default::default() })
}

static KEPT: LazyLock<super::Idle<PgConnection>> = LazyLock::new(Default::default);
pub fn sweep() { KEPT.sweep() }
#[cfg(test)]
pub fn kept(t: &Target, password: &str) -> usize { KEPT.count(&super::login_key(t, password)) }

/// A connection inside a fresh read-only transaction: a kept one if it still answers, else a new one.
async fn begin(t: &Target, password: &str, key: &[u8; 32]) -> Result<(PgConnection, Instant)> {
    if let Some((mut c, born)) = KEPT.take(key) && c.execute(session().as_str()).await.is_ok() { return Ok((c, born)); }
    let mut c = connect(t, password).await?;
    c.execute(session().as_str()).await.map_err(query_error)?;
    Ok((c, Instant::now()))
}

pub async fn query(t: &Target, password: &str, sql: String, max: usize) -> Result<Rows> {
    let key = super::login_key(t, password);
    let (mut c, born) = begin(t, password, &key).await?;
    let mut got = Collector::new(max);
    let read: Result<()> = async {
        // The text protocol gives every type in readable form.
        let mut rows = c.fetch(sql.as_str());
        while let Some(r) = rows.try_next().await.map_err(query_error)? {
            if got.out.columns.is_empty() { got.out.columns = r.columns().iter().map(|c| c.name().into()).collect(); }
            if !got.push((0..r.len()).map(|i| value(&r, i)).collect()) { break; }
        }
        Ok(())
    }.await;
    // A connection left mid-result is dropped, which ends the query. Otherwise the transaction is rolled back,
    // which also undoes any setting the query changed, and the connection is kept for the next lookup.
    if !got.out.truncated && c.execute("rollback").await.is_ok() { KEPT.give(key, c, born); }
    read.map(|_| got.out)
}

fn value(r: &PgRow, i: usize) -> Value {
    let Ok(v) = r.try_get_raw(i) else { return Value::Null };
    if v.is_null() { return Value::Null; }
    let kind = v.type_info().name().to_string();
    let Ok(s) = v.as_str() else { return Value::String("[binary]".into()) };
    match kind.as_str() {
        "BOOL" => Value::Bool(s == "t"),
        // Larger whole numbers and decimals stay as text, so no digits are lost on the way to the browser.
        "INT2" | "INT4" => s.parse::<i64>().map_or_else(|_| s.into(), Value::from),
        "BYTEA" => Value::String("[binary]".into()),
        _ => Value::String(s.into()),
    }
}
