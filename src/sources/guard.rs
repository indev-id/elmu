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
//! default schema, so a table name that slipped through unrewritten would not resolve. SQL Server always has a
//! default schema, so there [`cte_order`] makes sure that a name taken for a CTE is one.
use super::{Kind, Table};
use sqlparser::ast::{AccessExpr, BinaryOperator, Expr, visit_relations, Function, FunctionArg, FunctionArgExpr, FunctionArguments, GroupByExpr, Ident, ObjectName, Query, Select, SelectItem, SetExpr, Statement, TableFactor, Value, Visit, Visitor, VisitMut, VisitorMut};
use sqlparser::dialect::{BigQueryDialect, Dialect, DuckDbDialect, MsSqlDialect, MySqlDialect, PostgreSqlDialect};
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer};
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

/// The same for SQL Server's own functions.
const TSQL: &[&str] = &[
    "getdate", "getutcdate", "sysdatetime", "sysutcdatetime", "sysdatetimeoffset", "dateadd", "datepart", "datename", "datediff_big", "eomonth", "datefromparts", "datetimefromparts", "datetrunc", "isdate", "switchoffset", "todatetimeoffset",
    "format", "charindex", "patindex", "stuff", "replicate", "space", "str", "quotename", "translate", "datalength", "unicode", "nchar", "char", "difference", "soundex",
    "choose", "square", "isnumeric", "count_big", "stdev", "stdevp", "var", "varp", "grouping_id", "checksum_agg", "convert", "try_convert", "try_cast", "parse", "try_parse", "json_value", "json_query", "isjson",
];
/// And BigQuery's.
const BIGQUERY: &[&str] = &[
    "safe_divide", "safe_cast", "safe_add", "safe_subtract", "safe_multiply", "safe_negate", "ieee_divide", "div", "countif", "logical_and", "logical_or", "approx_quantiles", "approx_top_count", "approx_top_sum", "array_concat_agg",
    "format_date", "format_datetime", "format_timestamp", "format_time", "parse_date", "parse_datetime", "parse_timestamp", "parse_time", "current_datetime", "date_from_unix_date", "unix_date", "unix_seconds", "unix_millis", "unix_micros", "timestamp_seconds", "timestamp_millis", "timestamp_micros",
    "timestamp_trunc", "timestamp_diff", "timestamp_add", "timestamp_sub", "datetime_trunc", "datetime_diff", "datetime_add", "datetime_sub", "time_trunc", "time_diff", "time_add", "time_sub", "generate_date_array", "generate_array", "string", "int64", "float64", "bool",
    "json_value", "json_query", "json_extract_scalar", "json_value_array", "json_query_array", "json_extract_array", "to_json_string", "regexp_contains", "regexp_extract_all", "regexp_instr", "regexp_substr", "split", "array_to_string", "array_reverse", "array_concat", "normalize", "normalize_and_casefold", "contains_substr", "byte_length", "format", "struct", "is_nan", "is_inf", "range_bucket", "farm_fingerprint", "to_hex", "sha256", "offset", "safe_offset", "ordinal", "safe_ordinal",
];
/// Functions that make text longer.
const GROWS: [&str; 5] = ["repeat", "replicate", "space", "lpad", "rpad"];
const LONGEST: u32 = 1_000;

fn known(kind: Kind, name: &str) -> bool {
    FUNCTIONS.contains(&name) || (kind == Kind::Sqlserver && TSQL.contains(&name)) || (kind == Kind::Bigquery && BIGQUERY.contains(&name))
}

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
    if kind == Kind::Sqlserver { cte_order(&query)?; }
    if let ControlFlow::Break(e) = query.visit(&mut check) { return Err(e); }
    if let ControlFlow::Break(e) = VisitMut::visit(&mut query, &mut Replace { check: &check }) { return Err(e); }

    let text = query.to_string();
    if parse(kind, &text).ok().as_ref() != Some(&query) { return Err("Elmu could not confirm that this query is safe, so it was not run.".into()); }
    plain_names(kind, &text)?;
    no_comments(kind, &text)?;
    Ok(text)
}

/// SQL Server reads a name as a table in the user's default schema unless a CTE by that name comes before it. So a
/// WITH may only start the query, and no CTE may use the name of a later one.
fn cte_order(q: &Query) -> Res<()> {
    struct Nested(usize);
    impl Visitor for Nested {
        type Break = String;
        fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<String> {
            self.0 += 1;
            if self.0 > 1 && q.with.is_some() { return ControlFlow::Break("Put WITH at the very start of the query.".into()); }
            ControlFlow::Continue(())
        }
    }
    if let ControlFlow::Break(e) = q.visit(&mut Nested(0)) { return Err(e); }
    let Some(with) = &q.with else { return Ok(()) };
    let mut seen: Vec<&str> = vec![];
    for c in &with.cte_tables {
        let own = c.alias.name.value.as_str();
        if !own.is_ascii() || seen.iter().any(|s| s.eq_ignore_ascii_case(own)) { return Err(format!("“{own}” cannot be used as a name here.")); }
        let early = visit_relations(&c.query, |n| match n.0.as_slice() {
            [one] => match one.as_ident() {
                Some(i) if i.value != own && !seen.contains(&i.value.as_str()) && with.cte_tables.iter().any(|c| c.alias.name.value == i.value) => ControlFlow::Break(i.value.clone()),
                _ => ControlFlow::Continue(()),
            },
            _ => ControlFlow::Continue(()),
        });
        if let ControlFlow::Break(n) = early { return Err(format!("“{n}” is used before it is defined. Put it first.")); }
        seen.push(own);
    }
    Ok(())
}

/// Quotes inside a quoted name are where the parser and a database could disagree on its end. The names Elmu
/// knows never have them, so none are let through.
fn plain_names(kind: Kind, text: &str) -> Res<()> {
    if !matches!(kind, Kind::Sqlserver | Kind::Bigquery) { return Ok(()); }
    let d = dialect(kind);
    let tokens = Tokenizer::new(&*d, text).tokenize().map_err(|e| e.to_string())?;
    let odd = tokens.iter().any(|t| matches!(t, Token::Word(w) if w.quote_style.is_some() && w.value.contains(['"', '`', '[', ']', '\\', '\n'])));
    if odd { Err("A name in the query has a quote or bracket in it, which Elmu does not allow.".into()) } else { Ok(()) }
}

/// A second lock: nothing outside quotes may start a comment, whatever the parser took it for. The database would
/// skip from there and run something other than what was checked.
fn no_comments(kind: Kind, text: &str) -> Res<()> {
    let d = dialect(kind);
    let bare: String = Tokenizer::new(&*d, text).tokenize().map_err(|e| e.to_string())?.iter().map(|t| match t {
        Token::Word(w) if w.quote_style.is_some() => "x".to_string(),
        Token::SingleQuotedString(_) | Token::DoubleQuotedString(_) | Token::NationalStringLiteral(_) => "x".to_string(),
        t => t.to_string(),
    }).collect();
    if bare.contains("--") || bare.contains("/*") { Err("The query uses an operator Elmu does not allow.".into()) } else { Ok(()) }
}

/// The query behind a table preview.
pub fn select_all(kind: Kind, t: &Table) -> String { format!("SELECT * FROM {}", full_name(kind, t)) }

fn dialect(kind: Kind) -> Box<dyn Dialect> {
    match kind {
        Kind::Postgres => Box::new(PostgreSqlDialect {}),
        Kind::Mysql => Box::new(MySqlDialect {}),
        Kind::Sqlserver => Box::new(MsSqlDialect {}),
        Kind::Bigquery => Box::new(BigQueryDialect {}),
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

/// Adds many rows up into one value that shows none of them. MIN and MAX show one value, which the totals setting allows.
const TOTALS: &[&str] = &["count", "count_big", "count_if", "countif", "sum", "avg", "min", "max", "median", "total", "favg", "fsum", "approx_count_distinct",
    "stddev", "stddev_pop", "stddev_samp", "stdev", "stdevp", "variance", "var_pop", "var_samp", "var", "varp", "percentile_cont", "percentile_disc", "quantile_cont", "quantile_disc", "approx_quantile",
    "corr", "covar_pop", "covar_samp", "regr_slope", "regr_intercept", "regr_r2", "bool_and", "bool_or", "every", "logical_and", "logical_or"];

/// A column that names one record or one person. Grouping by it would list them one by one.
fn names_one(column: &str) -> bool {
    let last = column.rsplit('.').next().unwrap_or(column).trim_start_matches('$').to_lowercase();
    matches!(last.as_str(), "id" | "_id" | "uuid" | "guid" | "rowid" | "ctid") || super::pii::looks_personal(&last)
}

/// Whether a query only gives totals: everything its outer SELECT shows is a total, or what the rows are grouped by.
/// A widget that may not show single records only runs these.
pub fn sums_up(kind: Kind, sql: &str) -> bool {
    if kind == Kind::Mongodb {
        let Ok(serde_json::Value::Array(stages)) = serde_json::from_str::<serde_json::Value>(sql).map(|v| v.get("pipeline").cloned().unwrap_or(v)) else { return false };
        return stages_sum_up(&stages);
    }
    let Ok(q) = parse(kind, sql) else { return false };
    let SetExpr::Select(s) = q.body.as_ref() else { return false };
    let GroupByExpr::Expressions(by, more) = &s.group_by else { return false };
    if !more.is_empty() { return false; }
    let mut shown: Vec<(Option<&str>, &Expr)> = vec![];
    for p in &s.projection {
        match p { SelectItem::UnnamedExpr(e) => shown.push((None, e)), SelectItem::ExprWithAlias { expr, alias } => shown.push((Some(&alias.value), expr)), _ => return false }
    }
    // GROUP BY may point at a shown column by its place or its new name.
    let mut keys: Vec<&Expr> = vec![];
    for k in by {
        let named = match k {
            Expr::Value(v) => match v.to_string().parse::<usize>().ok().and_then(|n| shown.get(n.wrapping_sub(1))) { Some((_, e)) => Some(*e), None => return false },
            Expr::Identifier(i) => shown.iter().find(|(a, _)| a.is_some_and(|a| a.eq_ignore_ascii_case(&i.value))).map(|(_, e)| *e),
            _ => None,
        };
        keys.push(k);
        keys.extend(named);
    }
    struct Names;
    impl Visitor for Names {
        type Break = ();
        fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
            let one = match e { Expr::Identifier(i) => names_one(&i.value), Expr::CompoundIdentifier(p) => p.last().is_some_and(|i| names_one(&i.value)), Expr::Subquery(_) => true, _ => false };
            if one { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
        }
    }
    if keys.iter().any(|k| k.visit(&mut Names).is_break()) { return false; }
    // Names are compared without their table, and in any case, as "o.Region" and "region" are the same column here.
    fn plain(e: &Expr) -> String { match e { Expr::CompoundIdentifier(p) if p.len() == 2 => p[1].value.to_lowercase(), Expr::Identifier(i) => i.value.to_lowercase(), e => e.to_string().to_lowercase() } }
    let keys: Vec<String> = keys.into_iter().map(plain).collect();
    // Takes totals and keys out of what is shown. Nothing left may read a column.
    struct Out<'a>(&'a [String]);
    impl VisitorMut for Out<'_> {
        type Break = ();
        fn pre_visit_expr(&mut self, e: &mut Expr) -> ControlFlow<()> {
            let total = matches!(e, Expr::Function(f) if f.over.is_none() && TOTALS.contains(&f.name.to_string().to_lowercase().as_str()));
            if total || self.0.contains(&plain(e)) { *e = Expr::Value(Value::Null.into()); return ControlFlow::Continue(()); }
            match e {
                Expr::Identifier(_) | Expr::CompoundIdentifier(_) | Expr::CompoundFieldAccess { .. } | Expr::Subquery(_) | Expr::Exists { .. } | Expr::InSubquery { .. } | Expr::Wildcard(_) | Expr::QualifiedWildcard(..) => ControlFlow::Break(()),
                Expr::Function(f) if f.over.is_some() || matches!(&f.args, FunctionArguments::List(l) if l.args.iter().any(|a| matches!(a, FunctionArg::Unnamed(FunctionArgExpr::Wildcard | FunctionArgExpr::QualifiedWildcard(_))))) => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            }
        }
    }
    let mut total = !by.is_empty();
    for (_, e) in &shown {
        let mut e = (*e).clone();
        let before = e.clone();
        if VisitMut::visit(&mut e, &mut Out(&keys)).is_break() { return false; }
        total |= e != before;
    }
    // Without groups or totals, only fixed values are shown, once for every row.
    total
}

/// The same for MongoDB: once a stage has grouped or counted, nothing after it may bring records back.
fn stages_sum_up(stages: &[serde_json::Value]) -> bool {
    use serde_json::Value as J;
    fn whole(v: &J) -> bool {
        match v {
            J::String(s) => s.starts_with("$$ROOT") || s.starts_with("$$CURRENT"),
            J::Array(a) => a.iter().any(whole),
            J::Object(m) => m.values().any(whole),
            _ => false,
        }
    }
    fn keyed(v: &J) -> bool {
        match v { J::String(s) => s.starts_with('$') && names_one(s), J::Array(a) => a.iter().any(keyed), J::Object(m) => m.values().any(keyed), _ => false }
    }
    fn adds(m: &serde_json::Map<String, J>) -> bool {
        m.values().all(|v| v.as_object().is_some_and(|o| o.len() == 1 && o.keys().all(|k| ["$sum", "$avg", "$min", "$max", "$count", "$stdDevPop", "$stdDevSamp", "$median", "$percentile"].contains(&k.as_str()))))
    }
    let mut done = false;
    for s in stages {
        let Some((name, body)) = s.as_object().and_then(|m| m.iter().next()) else { return false };
        let ok = match name.as_str() {
            "$count" => { done = true; true }
            "$sortByCount" => { let ok = (done || !keyed(body)) && !whole(body); done = true; ok }
            "$group" => {
                let was = done;
                done = true;
                let Some(mut m) = body.as_object().cloned() else { return false };
                let key = m.remove("_id").unwrap_or(J::Null);
                (was || !keyed(&key)) && !whole(body) && adds(&m)
            }
            "$bucket" | "$bucketAuto" => { let was = done; done = true; (was || !keyed(&body["groupBy"])) && !whole(body) && body.get("output").is_none_or(|o| o.as_object().is_some_and(adds)) }
            "$facet" => {
                let all = body.as_object().is_some_and(|m| !m.is_empty() && m.values().all(|p| p.as_array().is_some_and(|p| done || stages_sum_up(p))));
                done = true;
                all
            }
            "$lookup" | "$unionWith" => !done,
            _ => true,
        };
        if !ok { return false; }
    }
    done
}

fn quote(kind: Kind) -> char { if matches!(kind, Kind::Mysql | Kind::Bigquery) { '`' } else { '"' } }
fn quoted(kind: Kind, s: &str) -> String { format!("{0}{s}{0}", quote(kind)) }
/// Files live in one DuckDB file, where a schema in front would name another database.
fn full_name(kind: Kind, t: &Table) -> String {
    if kind == Kind::Files { quoted(kind, &t.name) }
    // A BigQuery dataset may have its project in front.
    else if kind == Kind::Bigquery && let Some((project, set)) = t.schema.rsplit_once('.') { [project, set, &t.name].map(|p| quoted(kind, p)).join(".") }
    else { format!("{}.{}", quoted(kind, &t.schema), quoted(kind, &t.name)) }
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
        // SQL Server mostly ignores case in names. What runs is the name Elmu knows, not the one that was written.
        let same = |a: &str, b: &str| if self.kind == Kind::Sqlserver { a.eq_ignore_ascii_case(b) } else { a == b };
        let found: Vec<&Table> = match p.as_slice() {
            [t] if self.ctes.contains(t) => return Ok(None),
            [t] => self.allowed.iter().filter(|x| same(&x.name, t)).collect(),
            [s, t] => self.allowed.iter().filter(|x| same(&x.schema, s) && same(&x.name, t)).collect(),
            [p, s, t] if self.kind == Kind::Bigquery => self.allowed.iter().filter(|x| x.schema == format!("{p}.{s}") && same(&x.name, t)).collect(),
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
        if !known(self.kind, &name) { return Err(format!("The function “{name}” is not allowed.")); }
        if GROWS.contains(&name.as_str()) { self.grows(&name, f)?; }
        if !matches!(f.parameters, FunctionArguments::None) || f.uses_odbc_syntax { return Err(format!("“{name}” is written in a form Elmu does not allow.")); }
        Ok(())
    }

    /// Text can only be made longer by a set, small amount, so one value cannot fill the memory of Elmu or the database.
    fn grows(&self, name: &str, f: &Function) -> Res<()> {
        let FunctionArguments::List(l) = &f.args else { return Err(format!("“{name}” needs its values in brackets.")) };
        let small = l.args.get(if name == "space" { 0 } else { 1 }).is_some_and(|n| n.to_string().parse::<u32>().is_ok_and(|n| n <= LONGEST));
        if !small { return Err(format!("Give “{name}” a plain number up to {LONGEST} as its length.")); }
        struct Inside;
        impl Visitor for Inside {
            type Break = ();
            fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
                if let Expr::Function(f) = e && GROWS.iter().any(|g| f.name.to_string().eq_ignore_ascii_case(g)) { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
            }
        }
        if l.visit(&mut Inside).is_break() { return Err(format!("“{name}” cannot be used on text that was already repeated or padded.")); }
        Ok(())
    }

    fn select(&self, s: &Select) -> Res<()> {
        let odd = s.into.is_some() || !s.lateral_views.is_empty() || s.prewhere.is_some() || s.connect_by.is_some()
            || s.value_table_mode.is_some() || (s.top.is_some() && self.kind != Kind::Sqlserver) || matches!(&s.group_by, GroupByExpr::All(_));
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
            // Rows out of an array column. What is inside the brackets is checked like any other expression.
            TableFactor::UNNEST { with_ordinality: false, .. } if self.kind == Kind::Bigquery => Ok(()),
            TableFactor::Derived { .. } | TableFactor::NestedJoin { .. } => Ok(()),
            _ => Err("Elmu can only read from tables and subqueries.".into()),
        })
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<String> {
        flow(match e {
            Expr::Function(f) => self.function(f),
            Expr::Identifier(i) if i.value.starts_with('@') => Err("Variables are not allowed.".into()),
            Expr::CompoundIdentifier(p) if p.first().is_some_and(|i| i.value.starts_with('@')) => Err("Variables are not allowed.".into()),
            // Postgres takes far more characters for an operator than it uses, and reads a comment inside one.
            Expr::BinaryOp { op: BinaryOperator::Custom(_) | BinaryOperator::PGCustomBinaryOperator(_), .. } => Err("The query uses an operator Elmu does not allow.".into()),
            // Postgres runs (x).f as f(x), so a field could be any function at all.
            Expr::CompoundFieldAccess { access_chain, .. } if self.kind == Kind::Postgres && access_chain.iter().any(|a| matches!(a, AccessExpr::Dot(_))) => Err("Write a field as table.column, without brackets.".into()),
            // The driver cannot read these types.
            Expr::Cast { data_type: t, .. } | Expr::Convert { data_type: Some(t), .. } if self.kind == Kind::Sqlserver && ["sql_variant", "hierarchyid", "geography", "geometry"].contains(&t.to_string().to_lowercase().trim_matches(['"', '[', ']'])) => Err(format!("The type {t} is not allowed.")),
            _ => Ok(()),
        })
    }

    /// Only plain literals. A backslash means different things to different databases, so none are let through.
    fn pre_visit_value(&mut self, v: &Value) -> ControlFlow<String> {
        flow(match v {
            Value::Number(..) | Value::Boolean(_) | Value::Null => Ok(()),
            // BigQuery does not read '' as an apostrophe, so text with one must be in double quotes there.
            Value::SingleQuotedString(s) if self.kind == Kind::Bigquery && s.contains('\'') => Err("Put text that contains an apostrophe in double quotes.".into()),
            Value::SingleQuotedString(s) if !s.contains(['\\', '\0']) => Ok(()),
            Value::NationalStringLiteral(s) if self.kind == Kind::Sqlserver && !s.contains(['\\', '\0']) => Ok(()),
            Value::DoubleQuotedString(s) if matches!(self.kind, Kind::Mysql | Kind::Bigquery) && !s.contains(['\\', '\0', '"']) => Ok(()),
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
        if kind == Kind::Bigquery && c.kind == "TIMESTAMP (partition)" { return format!("_PARTITIONTIME AS {q}"); }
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

    /// Forms the parser and the database read differently, found in a review of this file.
    #[test]
    fn hidden_sql_is_refused() {
        for q in [
            // Postgres starts a comment here; the parser saw one long operator.
            "select 1 &/* '*/ 1, 42 as leaked --'", "select 1 ||-- '\n 2, 42 as leaked -- '", "select 1 <-- '\n 2 -- '", "select 1 #/* '*/ 1 --'",
            // Postgres reads (x).f as f(x), so this calls functions that are not on the list.
            "select ('data_directory'::text).current_setting", "select ('select 1'::text).ts_stat", "select (name).upper from accounts", "select (total).pg_sleep from orders",
            "select ((select 'x'::text)).current_setting", "select (array['x'::text])[1].current_setting",
        ] { assert!(pg(q).is_err(), "let through: {q} -> {:?}", pg(q)); }
        for q in ["select @@global.secure_file_priv", "select @@session.sql_mode"] { assert!(my(q).is_err(), "let through: {q} -> {:?}", my(q)); }
        for (k, q) in [(Kind::Files, "select 1 &/* '*/ 1, 42 as leaked --'"), (Kind::Files, "select ('x').getenv()"),
            (Kind::Sqlserver, "select 1 &/* '*/ 1, 42 as leaked --'"), (Kind::Bigquery, "select 1 |/* '*/ 1, 42 as leaked --'"), (Kind::Mysql, "select 1 |/* '*/ 1, 42 as leaked -- '")] {
            let out = rewrite(k, q, &tables());
            assert!(out.as_ref().map_or(true, |t| !t.contains("/*") && !t.contains("--") && !t.contains("getenv")), "let through: {q} -> {out:?}");
        }
    }

    #[test]
    fn text_cannot_grow_without_end() {
        for q in ["select repeat('█', 20) from orders", "select lpad(name, 10, '0') from accounts"] { assert!(pg(q).is_ok(), "{q}: {:?}", pg(q)); }
        for q in ["select repeat('x', 1000000000)", "select lpad('x', 5000)", "select repeat('x', id) from orders", "select repeat(repeat('x', 1000), 1000)", "select repeat(upper(lpad('x', 1000)), 1000)"] { assert!(pg(q).is_err(), "let through: {q}"); }
        assert!(rewrite(Kind::Sqlserver, "select space(100000000)", &tables()).is_err());
        for q in ["select cast(name as sql_variant) from accounts", "select convert(geography, name) from accounts", "select cast(name as [hierarchyid]) from accounts"] { assert!(rewrite(Kind::Sqlserver, q, &tables()).is_err(), "let through: {q}"); }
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
        for q in ["SELECT date_trunc('month', created_at) AS m, round(sum(total) * 1.1, 2) FROM orders GROUP BY 1 ORDER BY 1", "SELECT o.Region, count(*) FROM orders o GROUP BY region", "SELECT CASE WHEN total > 5 THEN 'big' ELSE 'small' END AS size, count(*) FROM orders GROUP BY size",
            "WITH m AS (SELECT id, sum(total) AS t FROM orders GROUP BY id) SELECT avg(t), 'all' AS label FROM m", "SELECT count(DISTINCT id), sum(total) / nullif(count(*), 0) FROM orders", "SELECT region FROM orders GROUP BY region HAVING count(*) > 3"] { assert!(sums_up(Kind::Postgres, q), "{q}"); }
        for q in ["SELECT name, sum(total) OVER (PARTITION BY id) FROM orders", "SELECT name, 'count(' FROM orders", "SELECT name, (SELECT count(*) FROM orders) FROM accounts", "SELECT id, sum(total) FROM orders GROUP BY id", "SELECT id AS x, sum(total) FROM orders GROUP BY x",
            "SELECT id, sum(total) FROM orders GROUP BY 1", "SELECT email, count(*) FROM accounts GROUP BY email", "SELECT string_agg(name, ',') FROM accounts", "SELECT array_agg(name), count(*) FROM accounts", "SELECT 1 FROM orders", "SELECT count(*), name FROM orders", "SELECT *, count(*) FROM orders GROUP BY region",
            "SELECT count(*) FROM orders UNION ALL SELECT name FROM accounts", "SELECT region, count(*) FROM orders GROUP BY region, (SELECT 1)"] { assert!(!sums_up(Kind::Postgres, q), "{q}"); }
        let mongo = |p: &str| sums_up(Kind::Mongodb, &format!(r#"{{"collection": "orders", "pipeline": {p}}}"#));
        for p in [r#"[{"$group": {"_id": {"s": "$state"}, "n": {"$sum": 1}}}, {"$sort": {"n": -1}}, {"$group": {"_id": "$_id", "n": {"$max": "$n"}}}]"#, r#"[{"$facet": {"a": [{"$count": "n"}]}}]"#, r#"[{"$sortByCount": "$state"}]"#, r#"[{"$group": {"_id": null, "n": {"$avg": "$total"}}}]"#] { assert!(mongo(p), "{p}"); }
        for p in [r#"[{"$group": {"_id": "$_id", "n": {"$sum": 1}}}]"#, r#"[{"$group": {"_id": "$state", "all": {"$push": "$$ROOT"}}}]"#, r#"[{"$group": {"_id": "$state", "one": {"$first": "$total"}}}]"#, r#"[{"$group": {"_id": "$$ROOT"}}]"#, r#"[{"$group": {"_id": "$state", "m": {"$max": "$$ROOT"}}}]"#,
            r#"[{"$count": "n"}, {"$lookup": {"from": "people", "pipeline": [], "as": "x"}}]"#, r#"[{"$facet": {"a": [{"$count": "n"}], "b": [{"$match": {}}]}}]"#, r#"[{"$sortByCount": "$customer.email"}]"#] { assert!(!mongo(p), "{p}"); }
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

    fn ms(s: &str) -> Res<String> { rewrite(Kind::Sqlserver, s, &tables()) }
    fn bq(s: &str) -> Res<String> { rewrite(Kind::Bigquery, s, &tables()) }

    #[test]
    fn sql_server() {
        assert_eq!(ms("select top 5 a.email from Sales.Accounts a").unwrap(), r#"SELECT TOP 5 a.email FROM (SELECT "id", "name", CASE WHEN "email" IS NULL THEN NULL ELSE '[masked]' END AS "email" FROM "sales"."accounts") AS a"#);
        for q in [
            "select top (10) [name], count(*) as n from [sales].[accounts] group by [name] order by n desc", "select year(id) y, sum(total) as t from orders group by year(id)",
            "with m as (select datefromparts(year(id), month(id), 1) as d, total from orders), s as (select d, sum(total) as t from m group by d) select d, t, lag(t) over (order by d) as was from s",
            "select convert(varchar(7), id, 120) as m, try_cast(total as decimal(12, 2)) as t from orders where id >= dateadd(month, -3, getdate())",
            "select name from accounts where name like N'%é%' order by id offset 10 rows fetch next 10 rows only", "select string_agg(name, ', ') within group (order by name) as x from accounts",
            "with r as (select 1 as n union all select n + 1 from r where n < 5) select n from r", "select case when total > 5 then 'big' else 'small' end as size, isnull(total, 0) as t from orders",
        ] { assert!(ms(q).is_ok(), "{q}: {:?}", ms(q)); }
        for q in [
            "select * from secrets", "select * from dbo.secrets", "select * from shop..secrets", "select * from shop.sales.orders", "select * from sys.objects", "select * from #t", "select @@version", "select @x",
            "exec xp_cmdshell 'dir'", "select * from openrowset('x', 'y', 'z')", "select * from openquery(s, 'select 1')", "select * into x from orders", "select * from orders with (tablockx)", "select * from orders for json auto",
            "waitfor delay '0:0:10'", "select 1 waitfor delay '0:0:10'", "select 1; drop table orders", "select object_definition(1)", "select is_srvrolemember('sysadmin')", "select dbo.f(1)", "select * from fn_my_permissions(null, 'SERVER')",
            "select next value for dbo.s", "select [a]]b] from orders", "select 'x\\' from orders", "select * from string_split('a,b', ',')", "delete top (1) from orders", "merge orders using accounts on 1 = 1 when matched then delete;",
        ] { assert!(ms(q).is_err(), "let through: {q} -> {:?}", ms(q)); }
        // SQL Server has a default schema, so a CTE's name must never be read as a table by it.
        for q in ["with a as (select * from secrets), secrets as (select 1 as x) select * from a", "select * from (with secrets as (select 1 as x) select * from secrets) t, secrets",
            "with a as (select * from (select * from secrets) t), secrets as (select 1 as x) select * from a", "with secrets as (select 1 as x) select * from Secrets", "with ａ as (select 1 as x) select * from ａ",
            "with a as (select 1 as x where exists (select 1 from secrets)), secrets as (select 1 as x) select * from a"] { assert!(ms(q).is_err(), "let through: {q} -> {:?}", ms(q)); }
    }

    #[test]
    fn bigquery() {
        assert!(bq("select email from sales.accounts").unwrap().contains("ELSE '[masked]' END AS `email` FROM `sales`.`accounts`) AS `accounts`"));
        for q in [
            "select date_trunc(id, month) as m, countif(total > 5) as n, safe_divide(sum(total), count(*)) as a from sales.orders group by m order by m", "select name from `sales.accounts` where name = \"O'Brien\"",
            "select format_date('%Y-%m', id) as m from sales.orders where id >= date_sub(current_date(), interval 3 month)", "select o.id, i.name from sales.orders as o, unnest(o.total) as i",
            "select (select max(x) from unnest(total) as x) as m from sales.orders", "select safe_cast(total as numeric) as t, extract(year from id) as y from sales.orders limit 10",
        ] { assert!(bq(q).is_ok(), "{q}: {:?}", bq(q)); }
        for q in [
            "select * from sales.secrets", "select * from other.accounts", "select * from `sales.INFORMATION_SCHEMA.TABLES`", "select * from sales.INFORMATION_SCHEMA.TABLES", "select * from `sales.*`", "select * from `sales.acc*`",
            "select 'O''Brien' from sales.orders", "select 'a\\' from sales.orders", "select * from external_query('c', 'select 1')", "select session_user()", "select * from ml.predict(model sales.m, table sales.orders)",
            "create table sales.x as select 1", "select 1; select 2", "declare x int64", "export data options(uri='gs://x') as select 1", "select * from unnest((select array_agg(email) from sales.secrets))", "select net.host('x')", "select \"\"\"x\"\"\"", "select r'x'",
        ] { assert!(bq(q).is_err(), "let through: {q} -> {:?}", bq(q)); }
        // A dataset in another project.
        let far: Vec<Table> = tables().into_iter().map(|t| Table { schema: "my-project.sales".into(), ..t }).collect();
        let q = rewrite(Kind::Bigquery, "select id from `my-project.sales.orders`", &far).unwrap();
        assert!(q.contains("FROM `my-project`.`sales`.`orders`"), "{q}");
        assert!(rewrite(Kind::Bigquery, "select id from `other.sales.orders`", &far).is_err());
    }
}
