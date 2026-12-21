use super::{Check, Collector, Column, Inspection, Outcome::{Fail, Pass, Warn}, QUERY_SECONDS, Rows, Table, Target, Tls, connect_error, query_error};
use crate::error::Result;
use std::{sync::LazyLock, time::Instant};
use futures_util::TryStreamExt;
use serde_json::Value;
use sqlx::{Column as _, ConnectOptions, Connection, Executor, MySqlConnection, Row, TypeInfo, ValueRef, mysql::{MySqlConnectOptions, MySqlRow, MySqlSslMode}};

/// No default database is chosen, so a bare table name cannot resolve.
async fn connect(t: &Target, password: &str) -> Result<MySqlConnection> {
    let ssl = match t.tls { Tls::Prefer => MySqlSslMode::Preferred, Tls::Require => MySqlSslMode::Required, Tls::Verify => MySqlSslMode::VerifyIdentity };
    MySqlConnectOptions::new().host(&t.host).port(t.port).username(&t.user).password(password).ssl_mode(ssl)
        .disable_statement_logging().connect().await.map_err(|e| connect_error(e, t))
}

async fn open(t: &Target, password: &str) -> Result<MySqlConnection> {
    let mut c = connect(t, password).await?;
    // MySQL counts in milliseconds; MariaDB has its own setting, in seconds.
    if c.execute(format!("set session max_execution_time = {}", QUERY_SECONDS * 1000).as_str()).await.is_err() {
        c.execute(format!("set session max_statement_time = {QUERY_SECONDS}").as_str()).await.map_err(query_error)?;
    }
    for s in ["set session transaction read only", "start transaction read only"] { c.execute(s).await.map_err(query_error)?; }
    Ok(c)
}

/// Rights that cannot change anything. A grant with any other right is refused.
const HARMLESS: &[&str] = &["USAGE", "SELECT", "SHOW VIEW", "SHOW DATABASES", "REPLICATION CLIENT"];

/// Reads one line of `SHOW GRANTS` and returns the rights that could change data.
fn risky(grant: &str) -> Vec<String> {
    let Some(rest) = grant.strip_prefix("GRANT ") else { return vec![grant.into()] };
    let mut out: Vec<String> = vec![];
    if grant.contains(" WITH GRANT OPTION") { out.push("GRANT OPTION".into()); }
    let Some((rights, _)) = rest.split_once(" ON ") else { out.push(format!("the role {}", rest.split(" TO ").next().unwrap_or(rest))); return out };
    // Column lists such as SELECT (`a`, `b`) have commas of their own.
    let (mut depth, mut word) = (0, String::new());
    for ch in rights.chars().chain([',']) {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => { let w = word.trim().to_uppercase(); if !HARMLESS.contains(&w.as_str()) { out.push(w); } word.clear(); }
            _ if depth == 0 => word.push(ch),
            _ => {}
        }
    }
    out
}

pub async fn inspect(t: &Target, password: &str) -> Result<Inspection> {
    let mut c = open(t, password).await?;
    let grants = c.fetch_all("show grants").await.map_err(query_error)?;
    let mut bad: Vec<String> = grants.iter().flat_map(|r| risky(&text(r, 0).unwrap_or_default())).collect();
    bad.dedup();
    bad.truncate(4);
    let mut checks = vec![if bad.is_empty() { Check::new(Pass, "The login can only select", "It has no right to insert, update or delete") }
        else { Check::new(Fail, "This login can change data", format!("It holds {}. Use a login that can only select.", bad.join(", "))) },
        Check::new(Pass, "Sessions open read-only", "A second lock, set by Elmu each time")];
    let cipher = c.fetch_optional("show session status like 'Ssl_cipher'").await.map_err(query_error)?.and_then(|r| text(&r, 1)).unwrap_or_default();
    checks.push(match (cipher.is_empty(), t.tls) {
        (false, Tls::Verify) => Check::new(Pass, "Traffic is encrypted", "TLS, certificate verified"),
        (false, _) => Check::new(Pass, "Traffic is encrypted", "TLS, certificate not verified"),
        _ => Check::new(Warn, "Traffic is not encrypted", "Fine on a private network; avoid it across the internet"),
    });
    checks.push(Check::new(Pass, "Queries are capped", "30 seconds and 5,000 rows each"));

    // Table and column comments become the first notes. MySQL writes VIEW as the comment of every view.
    let rows = sqlx::query("select c.table_name, cast(t.table_rows as char), c.column_name, c.column_type,
                case when t.table_comment = 'VIEW' then '' else t.table_comment end, c.column_comment from information_schema.columns c
         join information_schema.tables t on t.table_schema = c.table_schema and t.table_name = c.table_name
         where c.table_schema = ? order by c.table_name, c.ordinal_position limit 50000")
        .bind(&t.database).fetch_all(&mut c).await.map_err(query_error)?;
    let mut tables: Vec<Table> = vec![];
    for r in &rows {
        let get = |i| text(r, i).unwrap_or_default();
        let name = get(0);
        if tables.last().is_none_or(|t| t.name != name) {
            tables.push(Table { schema: t.database.clone(), name, approx_rows: text(r, 1).and_then(|n| n.parse().ok()), columns: vec![], note: get(4) });
        }
        tables.last_mut().expect("just pushed").columns.push(Column { name: get(2), kind: get(3), masked: false, note: get(5), range: None });
    }
    let _ = c.close().await;
    Ok(Inspection { checks, tables, documents: None, origins: Default::default() })
}

static KEPT: LazyLock<super::Idle<MySqlConnection>> = LazyLock::new(Default::default);
pub fn sweep() { KEPT.sweep() }
#[cfg(test)]
pub fn kept(t: &Target, password: &str) -> usize { KEPT.count(&super::login_key(t, password)) }

pub async fn query(t: &Target, password: &str, sql: String, max: usize) -> Result<Rows> {
    let key = super::login_key(t, password);
    // A kept connection already has its read-only session; it only needs a new transaction.
    let kept = match KEPT.take(&key) { Some((mut c, born)) => c.execute("start transaction read only").await.is_ok().then_some((c, born)), None => None };
    let (mut c, born) = match kept { Some(k) => k, None => (open(t, password).await?, Instant::now()) };
    let mut got = Collector::new(max);
    let read: Result<()> = async {
        let mut rows = c.fetch(sql.as_str());
        while let Some(r) = rows.try_next().await.map_err(query_error)? {
            if got.out.columns.is_empty() { got.out.columns = r.columns().iter().map(|c| c.name().into()).collect(); }
            if !got.push((0..r.len()).map(|i| value(&r, i)).collect()) { break; }
        }
        Ok(())
    }.await;
    // Rolling back does not clear user variables, so a connection whose query could have set one is not kept.
    if !got.out.truncated && !sql.contains('@') && c.execute("rollback").await.is_ok() { KEPT.give(key, c, born); }
    read.map(|_| got.out)
}

fn text(r: &MySqlRow, i: usize) -> Option<String> {
    r.try_get_unchecked::<Option<Vec<u8>>, _>(i).ok().flatten().and_then(|b| String::from_utf8(b).ok())
}

fn value(r: &MySqlRow, i: usize) -> Value {
    let Ok(v) = r.try_get_raw(i) else { return Value::Null };
    if v.is_null() { return Value::Null; }
    let kind = v.type_info().name().to_string();
    let Some(s) = text(r, i) else { return Value::String("[binary]".into()) };
    match kind.as_str() {
        "BOOLEAN" | "TINYINT" | "SMALLINT" | "MEDIUMINT" | "INT" => s.parse::<i64>().map_or_else(|_| s.into(), Value::from),
        _ => Value::String(s),
    }
}

#[cfg(test)]
mod tests {
    use super::risky;
    #[test]
    fn grants() {
        for ok in ["GRANT USAGE ON *.* TO `r`@`%`", "GRANT SELECT, SHOW VIEW ON `shop`.* TO `r`@`%`", "GRANT SELECT (`a`, `b`) ON `shop`.`t` TO `r`@`%`"] { assert!(risky(ok).is_empty(), "{ok}"); }
        for bad in ["GRANT ALL PRIVILEGES ON `shop`.* TO `r`@`%`", "GRANT SELECT, INSERT ON `shop`.* TO `r`@`%`", "GRANT SELECT, UPDATE (`a`, `b`) ON `s`.`t` TO `r`@`%`",
            "GRANT SELECT ON *.* TO `r`@`%` WITH GRANT OPTION", "GRANT `writer`@`%` TO `r`@`%`", "GRANT FILE ON *.* TO `r`@`%`", "anything else"] { assert!(!risky(bad).is_empty(), "{bad}"); }
    }
}
