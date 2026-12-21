//! The SQL gate. Nothing reaches a source database without passing through [`rewrite`].
//!
//! 1. Exactly one plain `SELECT` is accepted, using only known-safe functions.
//! 2. Every table is checked against the admin's list, then replaced by a subquery that names the
//!    allowed columns and masks the sensitive ones. Masking therefore happens inside the database,
//!    and no alias, join or expression can reach the real value.
//! 3. The query is rendered from the checked syntax tree, then parsed again and compared. What runs
//!    is what was checked; comments and anything the parser reads differently do not survive.
//!
//! The database adds its own locks: a read-only login, a read-only transaction, a time limit and no
//! default schema, so a table name that slipped through unrewritten would not resolve.
use super::{Kind, Table};
use sqlparser::ast::{Expr, Function, FunctionArguments, GroupByExpr, Ident, ObjectName, Query, Select, SetExpr, Statement, TableFactor, Value, Visit, Visitor, VisitMut, VisitorMut};
use sqlparser::dialect::{Dialect, DuckDbDialect, MySqlDialect, PostgreSqlDialect};
use sqlparser::parser::Parser;
use std::{collections::HashSet, ops::ControlFlow};

pub const MASK: &str = "[masked]";
const MAX_SQL: usize = 20_000;

/// Functions that only compute on their arguments. Anything else is refused, because some functions
/// read files, run SQL held in a string, sleep, or change settings.
const FUNCTIONS: &[&str] = &[
    "count", "sum", "avg", "min", "max", "stddev", "stddev_pop", "stddev_samp", "variance", "var_pop", "var_samp", "median", "mode",
    "percentile_cont", "percentile_disc", "corr", "covar_pop", "covar_samp", "regr_slope", "regr_intercept", "regr_r2",
    "string_agg", "array_agg", "group_concat", "bool_and", "bool_or", "every",
    "row_number", "rank", "dense_rank", "percent_rank", "cume_dist", "ntile", "lag", "lead", "first_value", "last_value", "nth_value",
    "abs", "ceil", "ceiling", "floor", "round", "trunc", "truncate", "mod", "power", "pow", "sqrt", "exp", "ln", "log", "log10", "log2", "sign", "greatest", "least", "width_bucket",
    "lower", "upper", "initcap", "length", "char_length", "character_length", "octet_length", "trim", "ltrim", "rtrim", "btrim", "substring", "substr", "left", "right",
    "replace", "concat", "concat_ws", "split_part", "substring_index", "position", "strpos", "instr", "locate", "reverse", "starts_with",
    "coalesce", "nullif", "ifnull", "if", "isnull", "grouping",
    "now", "current_date", "current_time", "current_timestamp", "localtime", "localtimestamp", "curdate", "curtime", "utc_date", "utc_timestamp", "date", "time", "timestamp", "year", "quarter", "month", "week", "day", "hour", "minute", "second",
    "dayofweek", "dayofmonth", "dayofyear", "weekday", "weekofyear", "yearweek", "dayname", "monthname", "last_day", "datediff", "timestampdiff", "timestampadd", "date_add", "date_sub", "adddate", "subdate", "date_format", "str_to_date", "from_unixtime", "unix_timestamp", "makedate",
    "date_trunc", "date_part", "extract", "age", "to_char", "to_date", "to_timestamp", "to_number", "make_date", "make_interval", "justify_days", "convert_tz",
    "datetime", "strftime", "julianday", "unixepoch", "printf", "iif", "total",
    "strptime", "date_diff", "datesub", "time_bucket", "epoch", "epoch_ms", "make_timestamp", "isodow", "isoyear", "yearweek", "era", "century", "decade", "millennium",
    "quantile_cont", "quantile_disc", "approx_count_distinct", "approx_quantile", "arg_max", "arg_min", "max_by", "min_by", "any_value", "count_if", "first", "last", "product", "kurtosis", "skewness", "entropy", "favg", "fsum",
    "regexp_matches", "regexp_replace", "regexp_extract", "contains", "ends_with", "prefix", "suffix", "lpad", "rpad", "repeat", "ascii", "chr", "md5", "hash", "bit_length", "strip_accents", "lcase", "ucase", "len", "even", "gcd", "lcm", "factorial", "pi", "degrees", "radians", "sin", "cos", "tan", "atan", "atan2", "cbrt", "isnan", "isinf", "isfinite", "try_strptime", "list_contains", "list_sort", "list_aggregate",
    "json_extract", "json_unquote", "json_extract_path_text", "jsonb_extract_path_text", "json_array_length", "jsonb_array_length", "json_length", "array_length", "cardinality",
];

type Res<T> = Result<T, String>;

#[cfg(test)]
pub fn rewrite(kind: Kind, sql: &str, allowed: &[Table]) -> Res<String> { rewrite_among(kind, sql, allowed, &[]) }

/// `others` names the tables in the database that Elmu may not read. A CTE may share a name with
/// no table at all: a name the check takes for a CTE is left as it is, and must never reach a real table.
pub fn rewrite_among(kind: Kind, sql: &str, allowed: &[Table], others: &[String]) -> Res<String> {
    if sql.len() > MAX_SQL { return Err("That query is too long.".into()); }
    let mut query = parse(kind, sql)?;

    let mut check = Check { kind, allowed, ctes: HashSet::new() };
    let taken: HashSet<String> = allowed.iter().map(|t| t.name.to_lowercase()).chain(others.iter().map(|n| n.to_lowercase())).collect();
    // Names first: a CTE may be used before the visitor reaches its definition.
    let mut names = CteNames { kind, names: HashSet::new(), taken };
    if let ControlFlow::Break(e) = query.visit(&mut names) { return Err(e); }
    check.ctes = names.names;
    if let ControlFlow::Break(e) = query.visit(&mut check) { return Err(e); }
    if let ControlFlow::Break(e) = VisitMut::visit(&mut query, &mut Replace { check: &check }) { return Err(e); }

    let text = query.to_string();
    if parse(kind, &text).ok().as_ref() != Some(&query) { return Err("Elmu could not confirm that this query is safe, so it was not run.".into()); }
    Ok(text)
}

/// The query behind a table preview.
pub fn select_all(kind: Kind, t: &Table) -> String { format!("SELECT * FROM {}", full_name(kind, t)) }

fn dialect(kind: Kind) -> Box<dyn Dialect> {
    match kind {
        Kind::Postgres => Box::new(PostgreSqlDialect {}),
        Kind::Mysql => Box::new(MySqlDialect {}),
        Kind::Files => Box::new(DuckDbDialect {}),
        Kind::Mongodb => unreachable!("MongoDB queries go through mongo::rewrite"),
    }
}

fn parse(kind: Kind, sql: &str) -> Res<Query> {
    let mut all = Parser::new(&*dialect(kind)).with_recursion_limit(60).try_with_sql(sql)
        .and_then(|mut p| p.parse_statements()).map_err(|e| format!("That is not a query Elmu can read: {e}"))?;
    match (all.pop(), all.is_empty()) {
        (Some(Statement::Query(q)), true) => Ok(*q),
        (Some(_), true) => Err("Elmu only reads. Only SELECT queries are allowed.".into()),
        (None, _) => Err("The query is empty.".into()),
        _ => Err("Send one query at a time.".into()),
    }
}

/// Whether a query only gives totals: its outer SELECT groups rows or adds them up. A widget that may not
/// show single records only runs these. MongoDB pipelines must group or count.
pub fn sums_up(kind: Kind, sql: &str) -> bool {
    const AGG: [&str; 12] = ["count", "sum", "avg", "min", "max", "median", "stddev", "variance", "percentile_cont", "percentile_disc", "mode", "total"];
    if kind == Kind::Mongodb {
        let Ok(serde_json::Value::Array(stages)) = serde_json::from_str::<serde_json::Value>(sql).map(|v| v.get("pipeline").cloned().unwrap_or(v)) else { return false };
        return stages.iter().any(|s| ["$group", "$count", "$bucket", "$bucketAuto", "$sortByCount"].iter().any(|k| s.get(*k).is_some()));
    }
    let Ok(q) = parse(kind, sql) else { return false };
    let SetExpr::Select(s) = q.body.as_ref() else { return false };
    let grouped = match &s.group_by { GroupByExpr::Expressions(e, _) => !e.is_empty(), GroupByExpr::All(_) => true };
    grouped || s.projection.iter().any(|p| {
        let t = p.to_string().to_lowercase();
        AGG.iter().any(|f| t.match_indices(f).any(|(i, _)| t[i + f.len()..].trim_start().starts_with('(') && !t[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_')))
    })
}

fn quote(kind: Kind) -> char { if kind == Kind::Mysql { '`' } else { '"' } }
fn quoted(kind: Kind, s: &str) -> String { format!("{0}{s}{0}", quote(kind)) }
/// Files live in one DuckDB file, where a schema in front would name another database.
fn full_name(kind: Kind, t: &Table) -> String {
    if kind == Kind::Files { quoted(kind, &t.name) } else { format!("{}.{}", quoted(kind, &t.schema), quoted(kind, &t.name)) }
}

/// The name as the database will read it. Tables made from files always have lower-case names.
fn folded(kind: Kind, i: &Ident) -> String {
    if matches!(kind, Kind::Postgres | Kind::Files) && i.quote_style.is_none() { i.value.to_lowercase() } else { i.value.clone() }
}
fn parts(kind: Kind, n: &ObjectName) -> Res<Vec<String>> {
    n.0.iter().map(|p| p.as_ident().map(|i| folded(kind, i)).ok_or_else(|| format!("“{n}” is not a table name Elmu can read."))).collect()
}

struct CteNames { kind: Kind, names: HashSet<String>, taken: HashSet<String> }
impl Visitor for CteNames {
    type Break = String;
    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<String> {
        for c in q.with.iter().flat_map(|w| &w.cte_tables) {
            let n = folded(self.kind, &c.alias.name);
            let low = n.to_lowercase();
            if self.taken.contains(&low) { return ControlFlow::Break(format!("A table is already called “{n}”. Give the CTE another name.")); }
            // Postgres always searches pg_catalog, and DuckDB keeps its own views under duckdb_, pg_ and sqlite_, so these names must never be skipped by the table check.
            if ["pg_", "sqlite_", "_elmu", "duckdb_", "pragma_", "information_schema"].iter().any(|p| low.starts_with(p)) { return ControlFlow::Break(format!("“{n}” cannot be used as a name here.")); }
            self.names.insert(n);
        }
        ControlFlow::Continue(())
    }
}

struct Check<'a> { kind: Kind, allowed: &'a [Table], ctes: HashSet<String> }

impl Check<'_> {
    /// `None` means a name defined by the query itself.
    fn table(&self, n: &ObjectName) -> Res<Option<&Table>> {
        let p = parts(self.kind, n)?;
        let same = |a: &str, b: &str| a == b;
        let found: Vec<&Table> = match p.as_slice() {
            [t] if self.ctes.contains(t) => return Ok(None),
            [t] => self.allowed.iter().filter(|x| same(&x.name, t)).collect(),
            [s, t] => self.allowed.iter().filter(|x| same(&x.schema, s) && same(&x.name, t)).collect(),
            _ => vec![],
        };
        match found.as_slice() {
            [t] => Ok(Some(t)),
            [] => Err(format!("“{n}” is not a table Elmu may read.")),
            _ => Err(format!("More than one table is called “{n}”. Add the schema name.")),
        }
    }

    fn function(&self, f: &Function) -> Res<()> {
        let name = match parts(self.kind, &f.name)?.as_slice() {
            [one] => one.to_lowercase(),
            _ => return Err(format!("The function “{}” is not allowed.", f.name)),
        };
        if !FUNCTIONS.contains(&name.as_str()) { return Err(format!("The function “{name}” is not allowed.")); }
        if !matches!(f.parameters, FunctionArguments::None) || f.uses_odbc_syntax { return Err(format!("“{name}” is written in a form Elmu does not allow.")); }
        Ok(())
    }

    fn select(&self, s: &Select) -> Res<()> {
        let odd = s.into.is_some() || !s.lateral_views.is_empty() || s.prewhere.is_some() || s.connect_by.is_some()
            || s.value_table_mode.is_some() || s.top.is_some() || matches!(&s.group_by, GroupByExpr::All(_));
        if odd { Err("The query uses a form Elmu does not allow.".into()) } else { Ok(()) }
    }

    fn body(&self, b: &SetExpr) -> Res<()> {
        match b {
            SetExpr::Select(s) => self.select(s),
            SetExpr::Query(_) | SetExpr::Values(_) => Ok(()),
            SetExpr::SetOperation { left, right, .. } => { self.body(left)?; self.body(right) }
            _ => Err("Elmu only reads. Only SELECT queries are allowed.".into()),
        }
    }
}

fn flow(r: Res<()>) -> ControlFlow<String> { match r { Ok(()) => ControlFlow::Continue(()), Err(e) => ControlFlow::Break(e) } }

impl Visitor for Check<'_> {
    type Break = String;

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<String> {
        if !q.locks.is_empty() { return ControlFlow::Break("Elmu only reads, so it cannot lock rows.".into()); }
        if q.for_clause.is_some() || q.settings.is_some() || q.format_clause.is_some() || !q.pipe_operators.is_empty() {
            return ControlFlow::Break("The query uses a form Elmu does not allow.".into());
        }
        flow(self.body(&q.body))
    }

    /// Runs for every table name anywhere in the query.
    fn pre_visit_relation(&mut self, n: &ObjectName) -> ControlFlow<String> { flow(self.table(n).map(|_| ())) }

    fn pre_visit_table_factor(&mut self, t: &TableFactor) -> ControlFlow<String> {
        flow(match t {
            TableFactor::Table { args: None, with_hints, version: None, partitions, json_path: None, sample: None, index_hints, with_ordinality: false, .. }
                if with_hints.is_empty() && partitions.is_empty() && index_hints.is_empty() => Ok(()),
            TableFactor::Derived { .. } | TableFactor::NestedJoin { .. } => Ok(()),
            _ => Err("Elmu can only read from tables and subqueries.".into()),
        })
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<String> {
        flow(match e {
            Expr::Function(f) => self.function(f),
            Expr::Identifier(i) if i.value.starts_with('@') => Err("Variables are not allowed.".into()),
            _ => Ok(()),
        })
    }

    /// Only plain literals. A backslash means different things to different databases, so none are let through.
    fn pre_visit_value(&mut self, v: &Value) -> ControlFlow<String> {
        flow(match v {
            Value::Number(..) | Value::Boolean(_) | Value::Null => Ok(()),
            Value::SingleQuotedString(s) if !s.contains(['\\', '\0']) => Ok(()),
            Value::DoubleQuotedString(s) if self.kind == Kind::Mysql && !s.contains(['\\', '\0', '"']) => Ok(()),
            Value::SingleQuotedString(_) | Value::DoubleQuotedString(_) => Err("Text in a query cannot contain a backslash.".into()),
            _ => Err(format!("The value {v} is written in a form Elmu does not allow.")),
        })
    }
}

struct Replace<'a> { check: &'a Check<'a> }
impl VisitorMut for Replace<'_> {
    type Break = String;
    /// After the visit, so the subquery put in here is not itself rewritten.
    fn post_visit_table_factor(&mut self, f: &mut TableFactor) -> ControlFlow<String> {
        let TableFactor::Table { name, alias, .. } = f else { return ControlFlow::Continue(()) };
        let t = match self.check.table(name) {
            Ok(None) => return ControlFlow::Continue(()),
            Ok(Some(t)) => t,
            Err(e) => return ControlFlow::Break(e),
        };
        let mut masked = match masked_table(self.check.kind, t) { Ok(m) => m, Err(e) => return ControlFlow::Break(e) };
        if let (Some(given), TableFactor::Derived { alias: a, .. }) = (alias.take(), &mut masked) { *a = Some(given); }
        *f = masked;
        ControlFlow::Continue(())
    }
}

fn masked_table(kind: Kind, t: &Table) -> Res<TableFactor> {
    let cols: Vec<String> = t.columns.iter().map(|c| {
        let q = quoted(kind, &c.name);
        if c.masked { format!("CASE WHEN {q} IS NULL THEN NULL ELSE '{MASK}' END AS {q}") } else { q }
    }).collect();
    let q = parse(kind, &format!("SELECT * FROM (SELECT {} FROM {}) AS {}", cols.join(", "), full_name(kind, t), quoted(kind, &t.name)))?;
    match *q.body {
        SetExpr::Select(mut s) if s.from.len() == 1 => Ok(s.from.remove(0).relation),
        _ => Err("Elmu could not prepare that table.".into()),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::sources::Column;

    pub fn tables() -> Vec<Table> {
        let t = |n: &str, cols: &[(&str, bool)]| Table { schema: "sales".into(), name: n.into(), approx_rows: None, note: String::new(),
            columns: cols.iter().map(|(c, m)| Column { name: (*c).into(), kind: "text".into(), masked: *m, note: String::new(), range: None }).collect() };
        vec![t("orders", &[("id", false), ("account_id", false), ("total", false)]), t("accounts", &[("id", false), ("name", false), ("email", true)])]
    }
    fn pg(s: &str) -> Res<String> { rewrite(Kind::Postgres, s, &tables()) }
    fn my(s: &str) -> Res<String> { rewrite(Kind::Mysql, s, &tables()) }

    #[test]
    fn masks_inside_the_database() {
        let q = pg("select a.email as x from sales.accounts a").unwrap();
        assert_eq!(q, r#"SELECT a.email AS x FROM (SELECT "id", "name", CASE WHEN "email" IS NULL THEN NULL ELSE '[masked]' END AS "email" FROM "sales"."accounts") AS a"#);
        assert!(my("select * from accounts").unwrap().contains("FROM `sales`.`accounts`) AS `accounts`"));
    }

    #[test]
    fn ordinary_questions_work() {
        for q in [
            "select count(*) from orders",
            "select date_trunc('month', id) m, sum(total) from sales.orders group by 1 order by 1 desc limit 12",
            "with top as (select account_id, sum(total) t from orders group by account_id) select a.name, top.t from top join accounts a on a.id = top.account_id where a.name ilike 'a%'",
            "select name, rank() over (partition by name order by id) from accounts union all select 'x', 1",
            "select * from orders where account_id in (select id from accounts where name is not null) and total between 1 and 5",
            "select case when total > 5 then 'big' else 'small' end, cast(total as numeric), extract(year from now()) from orders",
            "select name from accounts where name = 'O''Brien'",
            "select \"orders\".\"id\" from \"sales\".\"orders\";",
            "select o.id from orders o left join lateral (select name from accounts a where a.id = o.account_id) n on true",
        ] { assert!(pg(q).is_ok(), "{q}: {:?}", pg(q)); }
        for q in ["select `id`, date_format(id, '%Y-%m') from `sales`.`orders` limit 5", "select group_concat(name) from accounts where name = \"x\""] { assert!(my(q).is_ok(), "{q}: {:?}", my(q)); }
    }

    /// Every real table in the output must sit inside a generated subquery.
    #[test]
    fn every_position_is_rewritten() {
        for q in [
            "select (select email from accounts limit 1)",
            "select 1 from orders where exists (select 1 from accounts where email like 'a%')",
            "select 1 from orders order by (select email from accounts limit 1)",
            "select 1 from orders group by id having max(total) > (select count(email) from accounts)",
            "select sum(total) filter (where id in (select id from accounts)) from orders",
            "select 1 from orders o join accounts a on a.id = (select max(id) from accounts)",
            "with x as (select email from accounts) select * from x",
            "select * from (orders cross join accounts)",
            "select 1 from orders limit (select count(*) from accounts)",
            "select count(*) over (order by (select email from accounts limit 1)) from orders",
        ] {
            let out = pg(q).unwrap_or_else(|e| panic!("{q}: {e}"));
            let real = out.matches(r#""sales"."accounts""#).count();
            assert!(real > 0 && real == out.matches("'[masked]'").count(), "{out}");
            assert!(!out.contains("FROM accounts") && !out.contains("JOIN accounts"), "{out}");
        }
    }

    #[test]
    fn refuses_everything_else() {
        for q in [
            "", ";", "delete from orders", "update orders set id = 1", "insert into orders values (1)", "drop table orders", "truncate orders",
            "select 1; drop table orders", "create table x as select 1", "copy orders to '/tmp/x'", "explain analyze delete from orders",
            "with d as (delete from orders returning *) select * from d", "with d as (insert into orders values (1) returning id) select * from d",
            "select * into x from orders", "select * from orders for update", "table sales.secrets", "table accounts",
            "select * from secrets", "select * from sales.secrets", "select * from other.orders", "select * from a.sales.orders",
            "select * from pg_shadow", "select * from pg_catalog.pg_authid", "select * from information_schema.tables", "select * from SALES.\"ORDERS\"",
            "select pg_read_file('/etc/passwd')", "select pg_sleep(10)", "select query_to_xml('select * from x', true, true, '')", "select set_config('a','b',false)",
            "select dblink('x', 'y')", "select lo_import('/etc/passwd')", "select pg_catalog.pg_read_file('x')", "select \"pg_read_file\"('x')", "select current_setting('x')",
            "select * from pg_ls_dir('.')", "select * from generate_series(1, 10)", "select * from query_to_xml('select 1', true, true, '') x", "select * from unnest(array[1])",
            "with pg_shadow as (select 1) select * from pg_shadow", "select 1 where 'a\\' = 'b'", "select E'a\\'b'", "select $$x$$",
            "select count(*) filter (where pg_sleep(1) is null) from orders", "select id from orders order by pg_sleep(1)", "select sum(pg_sleep(1)) over () from orders",
            "select 1 limit (select pg_sleep(1))", "select array(select * from secrets)", "select 1 from orders o, lateral (select * from secrets) s",
        ] { assert!(pg(q).is_err(), "let through: {q} -> {:?}", pg(q)); }
        for q in [
            "select load_file('/etc/passwd')", "select sleep(5)", "select benchmark(1, 2)", "select 1 into outfile '/tmp/x'", "select @@secure_file_priv", "select @a",
            "select * from mysql.user", "select 'a\\\\' union select 1", "select \"a\\\"\"", "handler orders open", "select get_lock('a', 1)",
        ] { assert!(my(q).is_err(), "let through: {q} -> {:?}", my(q)); }
    }

    #[test]
    fn files_use_bare_lower_case_names() {
        let q = rewrite(Kind::Files, "select email, count(*) from Accounts group by 1", &tables()).unwrap();
        assert!(q.contains(r#"FROM "accounts") AS "accounts""#) && !q.contains(r#""sales"."#), "{q}");
        assert!(rewrite(Kind::Files, "select strftime('%Y', id) from sales.orders", &tables()).is_ok());
        for bad in ["select * from sqlite_master", "select load_extension('x')", "pragma table_info(orders)", "select readfile('x')"] {
            assert!(rewrite(Kind::Files, bad, &tables()).is_err(), "{bad}");
        }
    }

    #[test]
    fn escaped_quotes_stay_inside_the_text() {
        assert_eq!(my("select 'a\\' union select * from mysql.user -- '").unwrap(), "SELECT 'a'' union select * from mysql.user -- '");
    }

    #[test]
    fn comments_do_not_survive() {
        for q in ["select 1 /*!50000 union select * from mysql.user */", "select 1 /* hidden */ -- note"] {
            if let Ok(out) = my(q) { assert!(!out.contains("/*") && !out.contains("--") && !out.contains("mysql"), "{out}"); }
        }
    }

    #[test]
    fn totals_only() {
        for q in ["SELECT count(*) FROM orders", "SELECT region, SUM(total) AS t FROM orders GROUP BY region", "SELECT max(created_at) FROM orders"] { assert!(sums_up(Kind::Postgres, q), "{q}"); }
        for q in ["SELECT * FROM orders", "SELECT email, total FROM orders", "SELECT counter FROM t", "SELECT my_sum(x) FROM t", "DELETE FROM t"] { assert!(!sums_up(Kind::Postgres, q), "{q}"); }
        assert!(sums_up(Kind::Mongodb, r#"{"collection": "orders", "pipeline": [{"$group": {"_id": "$state", "n": {"$sum": 1}}}]}"#));
        assert!(!sums_up(Kind::Mongodb, r#"{"collection": "orders", "pipeline": [{"$match": {}}]}"#));
    }

    /// A CTE name only covers its own query. Outside it, the name must not reach a real table unmasked.
    #[test]
    fn cte_names_cannot_hide_tables() {
        for q in ["select * from (with accounts as (select 1) select * from accounts) x, accounts", "with accounts as (select * from sales.accounts) select * from accounts",
            "with ACCOUNTS as (select 1) select * from accounts"] { assert!(pg(q).is_err(), "{q}"); }
        // Tables Elmu may not read count too, when the source says which they are.
        let others = ["secrets".to_string()];
        assert!(rewrite_among(Kind::Files, "select * from (with secrets as (select 1) select * from secrets) x, orders", &tables(), &others).is_err());
        assert!(rewrite_among(Kind::Files, "with sqlite_x as (select 1) select * from sqlite_x", &tables(), &others).is_err());
        assert!(rewrite_among(Kind::Files, "with top as (select 1) select * from top", &tables(), &others).is_ok());
    }
}
