//! Microsoft SQL Server and Azure SQL. SQL Server has no read-only session, so each lookup runs in a transaction
//! that is always rolled back, on top of the guard and a login that may only select.
use super::{Check, Collector, Column, Inspection, Outcome::{Fail, Pass}, QUERY_SECONDS, Rows, Table, Target, Tls};
use crate::error::{AppError, Result};
use futures_util::{FutureExt, TryStreamExt};
use serde_json::Value;
use std::{sync::LazyLock, time::{Duration, Instant}};
use tiberius::{AuthMethod, Client, ColumnData, Config, EncryptionLevel, Row, error::Error};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

type Conn = Client<Compat<TcpStream>>;

/// Traffic is always encrypted: every SQL Server can do that, with a certificate it makes itself if it has no other.
async fn connect(t: &Target, password: &str) -> Result<Conn> {
    let (mut host, mut port) = (t.host.clone(), t.port);
    // Azure SQL may answer with the address of the server that holds the database.
    for _ in 0..3 {
        let mut c = Config::new();
        c.host(&host);
        c.port(port);
        c.database(&t.database);
        c.authentication(AuthMethod::sql_server(&t.user, password));
        c.application_name("Elmu");
        c.encryption(EncryptionLevel::Required);
        c.readonly(true);
        c.lossy_utf16_decoding(true);
        if t.tls == Tls::Verify { c.trust_webpki_roots(); } else { c.trust_cert(); }
        let tcp = TcpStream::connect((host.as_str(), port)).await.map_err(|e| { tracing::warn!("source connection: {e}"); AppError::bad(format!("Nothing answered at {}:{}. Check the host, the port and the firewall.", t.host, t.port)) })?;
        let _ = tcp.set_nodelay(true);
        // Signing in is a deep call; on the heap it does not add to the stack of the task that waits for it.
        match Box::pin(Client::connect(c, tcp.compat_write())).await {
            Err(Error::Routing { host: h, port: p }) => { host = h; port = p; }
            r => return r.map_err(|e| connect_error(e, t)),
        }
    }
    Err(AppError::bad("The server kept sending Elmu to another address."))
}

async fn run(c: &mut Conn, sql: &str) -> Result<()> { c.simple_query(sql).await.map_err(query_error)?.into_results().await.map(|_| ()).map_err(query_error) }

async fn open(t: &Target, password: &str) -> Result<Conn> {
    let mut c = connect(t, password).await?;
    // Elmu waits at most ten seconds for a locked table, and gives way when it and another user block each other.
    run(&mut c, "SET QUOTED_IDENTIFIER ON; SET ANSI_NULLS ON; SET ANSI_WARNINGS ON; SET CONCAT_NULL_YIELDS_NULL ON; SET ARITHABORT ON; SET XACT_ABORT ON; SET NOCOUNT ON; SET DATEFORMAT ymd; SET LOCK_TIMEOUT 10000; SET DEADLOCK_PRIORITY LOW").await?;
    Ok(c)
}

fn connect_error(e: Error, t: &Target) -> AppError {
    tracing::warn!("source connection: {e}");
    AppError::bad(match &e {
        Error::Server(s) => match s.code() {
            18456 | 18452 | 18470 | 18486 | 18487 | 18488 => "The database refused that user and password.".into(),
            4060 | 40532 => format!("There is no database called “{}”, or this user may not open it.", t.database),
            40615 | 40914 => "The Azure firewall turned Elmu away. Allow this server’s address under Networking in the Azure portal.".into(),
            40613 => "The database is waking up or busy. Try again in a minute.".into(),
            _ => format!("The database answered: {}", s.message()),
        },
        Error::Tls(_) => "The encrypted connection failed. The server may be too old for TLS 1.2, or its certificate could not be verified.".into(),
        _ => format!("Elmu could not connect to {}:{}. Check that this is a SQL Server.", t.host, t.port),
    })
}
fn query_error(e: Error) -> AppError {
    match &e {
        Error::Server(s) if s.code() == 1222 => AppError::bad("Another program is changing that table, so it could not be read. Try again in a moment."),
        Error::Server(s) => AppError::bad(format!("The database could not run that: {}", s.message())),
        Error::Io { .. } | Error::Protocol(_) | Error::Tls(_) => { tracing::warn!("source query: {e}"); AppError::bad("The database connection dropped while reading.") }
        _ => { tracing::warn!("source query: {e}"); AppError::bad("The result has a kind of value Elmu cannot read. Convert it to text in the query.") }
    }
}

/// Rights that cannot change anything.
fn harmless(right: &str) -> bool {
    right.starts_with("VIEW ") || ["CONNECT", "CONNECT SQL", "CONNECT ANY DATABASE", "SELECT", "SELECT ALL USER SECURABLES", "SHOWPLAN", "REFERENCES", "SUBSCRIBE QUERY NOTIFICATIONS", "UNMASK"].contains(&right)
}

/// Everything the login holds that could change data, from the widest right to one on a single column.
async fn risky(c: &mut Conn) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    let mut add = |s: String| if !out.contains(&s) { out.push(s) };
    for (scope, name) in [("SERVER", "on the server"), ("DATABASE", "on the database")] {
        let sql = format!("select permission_name from sys.fn_my_permissions(null, '{scope}')");
        let rows = c.simple_query(sql).await.map_err(query_error)?.into_first_result().await.map_err(query_error)?;
        let bad: Vec<String> = rows.iter().map(|r| text(r, 0)).filter(|r| !harmless(r)).collect();
        // An owner holds dozens of rights; naming one says enough.
        if let Some(b) = bad.iter().find(|b| b.starts_with("CONTROL")).or(bad.first()) { add(format!("{b} {name}")); }
    }
    let sql = "select top 5 x.r, quotename(s.name) + '.' + quotename(o.name) from sys.objects o join sys.schemas s on s.schema_id = o.schema_id
        cross join (values ('INSERT'), ('UPDATE'), ('DELETE'), ('ALTER')) x(r)
        where o.type in ('U', 'V') and o.is_ms_shipped = 0 and has_perms_by_name(quotename(s.name) + '.' + quotename(o.name), 'OBJECT', x.r) = 1";
    for r in c.simple_query(sql).await.map_err(query_error)?.into_first_result().await.map_err(query_error)? { add(format!("{} on {}", text(&r, 0), text(&r, 1))); }
    // Grants on one column, one schema or one procedure, held directly or through a role.
    let sql = "select distinct top 20 p.permission_name, p.class_desc from sys.database_permissions p
        where p.state in ('G', 'W') and not (p.class = 1 and p.major_id < 0) and (p.grantee_principal_id = database_principal_id() or is_member(user_name(p.grantee_principal_id)) = 1)";
    for r in c.simple_query(sql).await.map_err(query_error)?.into_first_result().await.map_err(query_error)? {
        let right = text(&r, 0);
        if !harmless(&right) { add(format!("{right} on {}", match text(&r, 1).as_str() { "SCHEMA" => "a schema", "DATABASE" => "the database", _ => "a table, column or procedure" })); }
    }
    out.truncate(4);
    Ok(out)
}

pub async fn inspect(t: &Target, password: &str) -> Result<Inspection> {
    let mut c = open(t, password).await?;
    let bad = risky(&mut c).await?;
    let checks = vec![if bad.is_empty() { Check::new(Pass, "The login can only select", "It has no right to insert, update, delete or run procedures") }
        else { Check::new(Fail, "This login can change data", format!("It holds {}. Use a login that can only select.", bad.join(", "))) },
        Check::new(Pass, "Every lookup is undone", "Each runs in a transaction that Elmu always rolls back, as a second lock"),
        Check::new(Pass, "Traffic is encrypted", if t.tls == Tls::Verify { "TLS, certificate verified" } else { "TLS, certificate not verified" }),
        Check::new(Pass, "Queries are capped", "30 seconds and 5,000 rows each")];

    // Descriptions kept with the database become the first notes. Columns the login may not read, and spatial or
    // other .NET types that cannot be shown, are left out.
    let sql = "select top 50000 s.name, o.name, c.name, ty.name + case when ty.name in ('decimal', 'numeric') then concat('(', c.precision, ',', c.scale, ')') else '' end,
            convert(varchar(20), (select sum(p.rows) from sys.partitions p where p.object_id = o.object_id and p.index_id in (0, 1))),
            convert(nvarchar(600), te.value), convert(nvarchar(300), ce.value)
        from sys.objects o join sys.schemas s on s.schema_id = o.schema_id join sys.columns c on c.object_id = o.object_id join sys.types ty on ty.user_type_id = c.user_type_id
        left join sys.extended_properties te on te.class = 1 and te.major_id = o.object_id and te.minor_id = 0 and te.name = 'MS_Description'
        left join sys.extended_properties ce on ce.class = 1 and ce.major_id = o.object_id and ce.minor_id = c.column_id and ce.name = 'MS_Description'
        where o.type in ('U', 'V') and o.is_ms_shipped = 0 and ty.is_assembly_type = 0 and ty.name <> 'sql_variant'
            and has_perms_by_name(quotename(s.name) + '.' + quotename(o.name), 'OBJECT', 'SELECT', c.name, 'COLUMN') = 1
        order by s.name, o.name, c.column_id";
    let rows = c.simple_query(sql).await.map_err(query_error)?.into_first_result().await.map_err(query_error)?;
    let mut tables: Vec<Table> = vec![];
    for r in &rows {
        let (schema, name) = (text(r, 0), text(r, 1));
        if tables.last().is_none_or(|t| t.name != name || t.schema != schema) { tables.push(Table { schema, name, approx_rows: text(r, 4).parse().ok(), columns: vec![], note: text(r, 5) }); }
        tables.last_mut().expect("just pushed").columns.push(Column { name: text(r, 2), kind: text(r, 3), masked: false, note: text(r, 6), range: None });
    }
    let _ = c.close().await;
    Ok(Inspection { checks, tables, documents: None, origins: Default::default() })
}

static KEPT: LazyLock<super::Idle<Conn>> = LazyLock::new(Default::default);
pub fn sweep() { KEPT.sweep() }
/// Runs setup for the live tests, one batch at a time, waiting for a server that is still starting.
#[cfg(test)]
pub async fn setup(t: &Target, password: &str, batches: &[&str]) {
    let until = Instant::now() + Duration::from_secs(90);
    let mut c = loop {
        match open(t, password).await { Ok(c) => break c, Err(e) if Instant::now() > until => panic!("{}", e.1), Err(_) => tokio::time::sleep(Duration::from_secs(2)).await }
    };
    for b in batches { c.simple_query(*b).await.unwrap_or_else(|e| panic!("{b}: {e}")).into_results().await.unwrap_or_else(|e| panic!("{b}: {e}")); }
}
#[cfg(test)]
pub fn kept(t: &Target, password: &str) -> usize { KEPT.count(&super::login_key(t, password)) }

pub async fn query(t: &Target, password: &str, sql: String, max: usize) -> Result<Rows> {
    let key = super::login_key(t, password);
    let kept = match KEPT.take(&key) { Some((mut c, born)) => run(&mut c, "BEGIN TRANSACTION").await.is_ok().then_some((c, born)), None => None };
    let (mut c, born) = match kept { Some(k) => k, None => { let mut c = open(t, password).await?; run(&mut c, "BEGIN TRANSACTION").await?; (c, Instant::now()) } };
    let mut got = Collector::new(max);
    // The driver panics on a few rare types. That ends this lookup with a message, and its connection is not kept.
    let read = tokio::time::timeout(Duration::from_secs(QUERY_SECONDS), std::panic::AssertUnwindSafe(async {
        let mut s = c.simple_query(sql).await.map_err(query_error)?;
        if let Some(cols) = s.columns().await.map_err(query_error)? {
            // A computed column without a name gets one, so an answer can point at it.
            got.out.columns = cols.iter().enumerate().map(|(i, c)| if c.name().is_empty() { format!("column_{}", i + 1) } else { c.name().into() }).collect();
        }
        let mut rows = s.into_row_stream();
        while let Some(r) = rows.try_next().await.map_err(query_error)? { if !got.push((0..r.len()).map(|i| value(&r, i)).collect()) { break; } }
        Ok(())
    }).catch_unwind()).await.map(|r| r.unwrap_or_else(|_| Err(AppError::bad("That result has a type of value Elmu cannot read. Leave that column out, or turn it into text.")))).unwrap_or_else(|_| Err(AppError::bad(format!("The query took longer than {QUERY_SECONDS} seconds, so it was stopped."))));
    // Closing the connection is what stops a query that is still running, and undoes its transaction. An error undoes it too.
    if read.is_ok() && !got.out.truncated && run(&mut c, "IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION").await.is_ok() { KEPT.give(key, c, born); }
    read.map(|_| got.out)
}

fn text(r: &Row, i: usize) -> String { r.try_get::<&str, _>(i).ok().flatten().unwrap_or_default().to_string() }

fn value(r: &Row, i: usize) -> Value {
    use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime};
    fn shown<'a, T: tiberius::FromSql<'a> + ToString>(r: &'a Row, i: usize) -> Value { r.try_get::<T, _>(i).ok().flatten().map_or(Value::Null, |v| v.to_string().into()) }
    let Ok(v) = r.get_column_data(i) else { return Value::Null };
    match v {
        ColumnData::U8(n) => (*n).into(),
        ColumnData::I16(n) => (*n).into(),
        ColumnData::I32(n) => (*n).into(),
        ColumnData::I64(n) => n.map_or(Value::Null, |n| n.to_string().into()),
        // The shortest text of a 32-bit number, so 1.1 does not become 1.10000002.
        ColumnData::F32(n) => n.and_then(|n| n.to_string().parse::<f64>().ok()).map_or(Value::Null, Value::from),
        ColumnData::F64(n) => (*n).map_or(Value::Null, Value::from),
        ColumnData::Bit(b) => (*b).into(),
        ColumnData::String(s) => s.as_deref().into(),
        ColumnData::Guid(g) => g.map_or(Value::Null, |g| g.to_string().into()),
        ColumnData::Numeric(n) => n.map_or(Value::Null, |n| decimal(n.value(), n.scale()).into()),
        ColumnData::Xml(x) => x.as_ref().map_or(Value::Null, |x| x.to_string().into()),
        ColumnData::Binary(b) => b.as_ref().map_or(Value::Null, |_| "[binary]".into()),
        ColumnData::Date(_) => shown::<NaiveDate>(r, i),
        ColumnData::Time(_) => shown::<NaiveTime>(r, i),
        ColumnData::DateTime(_) | ColumnData::SmallDateTime(_) | ColumnData::DateTime2(_) => shown::<NaiveDateTime>(r, i),
        ColumnData::DateTimeOffset(_) => shown::<DateTime<FixedOffset>>(r, i),
        #[allow(unreachable_patterns)]
        _ => "[unreadable]".into(),
    }
}
/// An exact decimal, such as -1234 with two decimals as "-12.34".
fn decimal(n: i128, scale: u8) -> String {
    let (sign, digits, scale) = (if n < 0 { "-" } else { "" }, n.unsigned_abs().to_string(), scale as usize);
    if scale == 0 { return format!("{sign}{digits}"); }
    let digits = format!("{digits:0>width$}", width = scale + 1);
    let (whole, rest) = digits.split_at(digits.len() - scale);
    format!("{sign}{whole}.{rest}")
}

#[cfg(test)]
mod tests {
    use super::{decimal, harmless};
    #[test]
    fn decimals_are_exact() {
        for (n, s, want) in [(-1234, 2, "-12.34"), (5, 2, "0.05"), (-5, 2, "-0.05"), (0, 2, "0.00"), (12, 0, "12"), (99_999_999_999_999_999_999_999_999_999_999_999_999, 4, "9999999999999999999999999999999999.9999")] { assert_eq!(decimal(n, s), want); }
    }
    #[test]
    fn rights() {
        for ok in ["SELECT", "CONNECT", "VIEW ANY DATABASE", "VIEW DEFINITION", "CONNECT SQL"] { assert!(harmless(ok), "{ok}"); }
        for bad in ["INSERT", "EXECUTE", "CONTROL", "CONTROL SERVER", "ALTER ANY SCHEMA", "TAKE OWNERSHIP", "IMPERSONATE", "CREATE TABLE", "BACKUP DATABASE"] { assert!(!harmless(bad), "{bad}"); }
    }
}
