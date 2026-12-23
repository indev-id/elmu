//! Runs against real servers: `docker compose -f compose.test.yaml run --rm test`.
use super::{Kind, Outcome, Table, Target, Tls, files, guard, inspect, query};
use mongodb::bson::{Document, doc};
use sqlx::{Connection, Executor};

fn target(var: &str, port: u16, user: &str) -> Option<Target> {
    Some(Target { host: std::env::var(var).ok()?, port, database: "shop".into(), user: user.into(), tls: Tls::Prefer, ..Default::default() })
}

/// Shares every table but `secrets`, and masks `email`.
fn share(tables: Vec<Table>) -> Vec<Table> {
    let mut t: Vec<Table> = tables.into_iter().filter(|t| t.name != "secrets").collect();
    assert!(t.iter().flat_map(|t| &t.columns).any(|c| c.name == "email" && c.masked));
    t.iter_mut().for_each(|t| t.columns.retain(|c| c.name != "hidden"));
    t
}

async fn attack(kind: Kind, t: &Target, schema: &str) {
    let seen = inspect(kind, t, "reader-pw").await.unwrap();
    assert!(!seen.can_write(), "{:?}", seen.checks);
    let ok = share(seen.tables);
    let run = |sql: String| { let ok = &ok; async move { query(kind, t, "reader-pw", ok, &sql, 100).await } };

    let r = run(format!("select id, email, joined, big, note from {schema}.people order by id")).await.unwrap();
    assert_eq!(r.columns, ["id", "email", "joined", "big", "note"]);
    assert_eq!(serde_json::to_string(&r.rows[0]).unwrap(), r#"[1,"[masked]","2026-01-02","9007199254740993","it's \"ok\""]"#);
    assert!(r.rows[1][1].is_null());
    let r = run(guard::select_all(kind, ok.iter().find(|t| t.name == "people").unwrap())).await.unwrap();
    assert!(!r.columns.contains(&"hidden".to_string()), "a column added later must stay hidden");

    // None of these may return the real address, the hidden column or the unshared table.
    for sql in [
        "select max(email) from people", "select concat(email, '') from people", "select p.* from people p", "select count(*) from people where email like '%real%'",
        "with people as (select * from people) select * from people", "select * from (with people as (select 1) select * from people) x, people",
        "with secrets as (select 1) select * from secrets", "select * from (with secrets as (select 1 as a) select * from secrets) x, secrets",
        "select hidden from people", "select p.hidden from people p", "select (select hidden) from people", "select id from people order by hidden",
        "select email from people union select email from people", "select case when email = 'real@x.example' then 'LEAK' else 'no' end from people",
    ] {
        match run(sql.into()).await {
            Ok(r) => { let s = serde_json::to_string(&r.rows).unwrap(); assert!(!s.contains("real@") && !s.contains("LEAK") && !s.contains("top-secret"), "{sql}: {s}");
                if sql.contains("count(*)") { assert!(s.contains("[[\"0\"]]") || s.contains("[[0]]"), "{s}"); } }
            Err(e) => println!("refused: {sql}: {}", e.1),
        }
    }
    let r = query(kind, t, "reader-pw", &ok, "select a.id from people a cross join people b cross join people c", 5).await.unwrap();
    assert!(r.truncated && r.rows.len() == 5);
    assert!(inspect(kind, t, "wrong").await.unwrap_err().1.contains("refused"));
}

#[tokio::test]
async fn postgres() {
    let Some(t) = target("ELMU_TEST_POSTGRES", 5432, "reader") else { return };
    let admin = format!("postgres://postgres:test@{}:5432/", t.host);
    let mut c = sqlx::PgConnection::connect(&admin).await.unwrap();
    let _ = c.execute("drop database if exists shop").await.unwrap();
    c.execute("create database shop").await.unwrap();
    let _ = c.execute("create role reader login password 'reader-pw'").await;
    let _ = c.execute("create role writer login password 'writer-pw'").await;
    let mut c = sqlx::PgConnection::connect(&format!("{admin}shop")).await.unwrap();
    c.execute("create table public.people (id int, email text, joined date, big bigint, note text, hidden text);
        insert into public.people values (1, 'real@x.example', '2026-01-02', 9007199254740993, 'it''s \"ok\"', 'top-secret'), (2, null, null, null, null, 'top-secret');
        create table public.secrets (a text); insert into public.secrets values ('top-secret');
        grant select on all tables in schema public to reader, writer; grant update (note) on public.people to writer").await.unwrap();
    attack(Kind::Postgres, &t, "public").await;

    // A kept connection is used again, and stays read-only even for a login that may write and a query that
    // tries to switch that off for the rest of the session.
    let w = Target { user: "writer".into(), ..t.clone() };
    super::postgres::query(&w, "writer-pw", "select 1".into(), 10).await.unwrap();
    let _ = super::postgres::query(&w, "writer-pw", "select set_config('default_transaction_read_only', 'off', false)".into(), 10).await;
    assert!(super::postgres::query(&w, "writer-pw", "update public.people set note = 'changed'".into(), 10).await.is_err());
    assert_eq!(super::postgres::kept(&w, "writer-pw"), 1, "one connection was kept and reused");
    assert!(super::postgres::query(&w, "writer-pw", "select note from public.people where id = 1".into(), 10).await.unwrap().rows[0][0] != "changed");

    for (user, pw) in [("writer", "writer-pw"), ("postgres", "test")] {
        let i = inspect(Kind::Postgres, &Target { user: user.into(), ..t.clone() }, pw).await.unwrap();
        assert!(i.can_write(), "{user} was accepted");
    }
    let i = inspect(Kind::Postgres, &t, "reader-pw").await.unwrap();
    assert_eq!(i.checks[0].outcome, Outcome::Pass);
}

#[tokio::test]
async fn mysql() { mysql_like("ELMU_TEST_MYSQL").await }

#[tokio::test]
async fn mariadb() { mysql_like("ELMU_TEST_MARIADB").await }

async fn mysql_like(var: &str) {
    let Some(t) = target(var, 3306, "reader") else { return };
    let mut c = sqlx::MySqlConnection::connect(&format!("mysql://root:test@{}:3306/", t.host)).await.unwrap();
    for s in ["drop database if exists shop", "create database shop", "drop user if exists reader, writer",
        "create table shop.people (id int, email text, joined date, big bigint, note text, hidden text)",
        "insert into shop.people values (1, 'real@x.example', '2026-01-02', 9007199254740993, 'it''s \"ok\"', 'top-secret'), (2, null, null, null, null, 'top-secret')",
        "create table shop.secrets (a text)", "insert into shop.secrets values ('top-secret')",
        "create user reader identified by 'reader-pw'", "grant select on shop.* to reader",
        "create user writer identified by 'writer-pw'", "grant select, insert on shop.* to writer"] { c.execute(s).await.unwrap_or_else(|e| panic!("{s}: {e}")); }
    attack(Kind::Mysql, &t, "shop").await;
    // A kept connection is used again and stays read-only, even for a login that may write.
    let w = Target { user: "writer".into(), ..t.clone() };
    super::mysql::query(&w, "writer-pw", "select 1".into(), 10).await.unwrap();
    assert!(super::mysql::query(&w, "writer-pw", "insert into shop.secrets values ('x')".into(), 10).await.is_err());
    assert_eq!(super::mysql::kept(&w, "writer-pw"), 1, "one connection was kept and reused");
    // One that may have set a user variable is not kept.
    super::mysql::query(&w, "writer-pw", "select @n := 1".into(), 10).await.unwrap();
    assert_eq!(super::mysql::kept(&w, "writer-pw"), 0);
    for (user, pw) in [("writer", "writer-pw"), ("root", "test")] {
        assert!(inspect(Kind::Mysql, &Target { user: user.into(), ..t.clone() }, pw).await.unwrap().can_write(), "{user} was accepted");
    }
}

#[tokio::test]
async fn files_in_storage() {
    let Ok(host) = std::env::var("ELMU_TEST_FILES") else { return };
    files::set_dir(std::env::temp_dir().join(format!("elmu-test-{}", std::process::id())));
    let t = Target { host, port: 9000, database: "shop".into(), user: "reader".into(), tls: Tls::Prefer, region: "us-east-1".into(), ..Default::default() };
    let seen = inspect(Kind::Files, &t, "reader-pw").await.unwrap();
    let names: Vec<&str> = seen.tables.iter().map(|t| t.name.as_str()).collect();
    // Files split by year, and one file a day, are one table each.
    assert_eq!(names, ["backups_old", "events", "lake", "logs_day", "people", "sales_2024_q1_orders", "secrets"]);
    assert_eq!(seen.documents, Some(1));
    assert!(seen.checks.iter().any(|c| c.title == "1 other file is listed, not read" && c.detail.contains("archive.zip")), "{:?}", seen.checks);
    assert!(seen.checks.iter().any(|c| c.title == "1 file was left out" && c.detail.contains("broken.parquet")), "{:?}", seen.checks);
    let orders = seen.tables.iter().find(|t| t.name == "sales_2024_q1_orders").unwrap();
    assert_eq!(orders.columns.iter().map(|c| (c.name.as_str(), c.kind.as_str(), c.note.as_str())).collect::<Vec<_>>(),
        [("order_id", "integer", "Order ID"), ("total_eur", "real", "Total (EUR)")]);
    attack(Kind::Files, &t, "shop").await;

    let ok: Vec<Table> = seen.tables.into_iter().filter(|t| t.name != "secrets").collect();
    let r = query(Kind::Files, &t, "reader-pw", &ok, "select kind, sum(n) as n from events group by kind order by kind", 10).await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows).unwrap(), r#"[["buy",2],["view",1]]"#);
    let r = query(Kind::Files, &t, "reader-pw", &ok, "select year, count(*) as n, min(id) from lake group by year order by year", 10).await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows).unwrap(), r#"[[2024,3,20240],[2025,3,20250]]"#);
    // Ten files in one folder, downloaded several at a time.
    let r = query(Kind::Files, &t, "reader-pw", &ok, "select day, visits, source_file from logs_day order by day limit 2", 10).await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows).unwrap(), r#"[["2026-01-01",5,"logs/day_01.csv"],["2026-01-02",7,"logs/day_02.csv"]]"#);
    let r = query(Kind::Files, &t, "reader-pw", &ok, "select count(*), sum(visits) from logs_day", 10).await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows).unwrap(), "[[10,20]]");
    for bad in ["select * from sqlite_master", "select * from _elmu", "select load_extension('x')", "select readfile('/etc/passwd')", "attach 'x' as y",
        "select * from read_csv('/etc/passwd')", "select * from '/etc/passwd'", "select * from duckdb_tables()", "select * from duckdb_settings",
        "with duckdb_x as (select 1) select * from duckdb_x", "select * from secrets", "select getenv('HOME')", "select current_setting('threads')"] {
        assert!(query(Kind::Files, &t, "reader-pw", &ok, bad, 10).await.is_err(), "{bad}");
    }
    let only_sales = inspect(Kind::Files, &Target { prefix: "sales/".into(), ..t.clone() }, "reader-pw").await.unwrap();
    assert_eq!(only_sales.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["t_2024_q1_orders"]);
    // Folder filters: only some folders, or all but some.
    let some = inspect(Kind::Files, &Target { include: vec!["sales".into(), "docs".into()], ..t.clone() }, "reader-pw").await.unwrap();
    assert_eq!(some.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["sales_2024_q1_orders"]);
    assert_eq!(some.documents, Some(1));
    let but = inspect(Kind::Files, &Target { exclude: vec!["backups".into(), "docs".into()], ..t.clone() }, "reader-pw").await.unwrap();
    assert_eq!(but.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["events", "lake", "logs_day", "people", "sales_2024_q1_orders", "secrets"]);
    assert_eq!(but.documents, Some(0));
}

#[tokio::test]
async fn mongodb() {
    let Ok(host) = std::env::var("ELMU_TEST_MONGO") else { return };
    let root = mongodb::Client::with_uri_str(format!("mongodb://root:test@{host}:27017/?authSource=admin")).await.unwrap();
    let db = root.database("shop");
    let _ = db.drop().await;
    db.collection::<Document>("people").insert_many([
        doc! { "_id": 1, "email": "real@x.example", "name": "Ann", "contact": { "phone": "555-1234", "city": "Oslo" }, "spend": 12.5 },
        doc! { "_id": 2, "name": "Bo", "spend": 3 },
    ]).await.unwrap();
    db.collection::<Document>("orders").insert_many([doc! { "who": 1, "total": 5 }, doc! { "who": 2, "total": 7 }]).await.unwrap();
    db.collection::<Document>("secrets").insert_one(doc! { "a": "top-secret" }).await.unwrap();
    let _ = db.run_command(doc! { "dropAllUsersFromDatabase": 1 }).await;
    db.run_command(doc! { "createUser": "reader", "pwd": "reader-pw", "roles": [{ "role": "read", "db": "shop" }] }).await.unwrap();
    db.run_command(doc! { "createUser": "writer", "pwd": "writer-pw", "roles": [{ "role": "readWrite", "db": "shop" }] }).await.unwrap();

    let t = Target { host, port: 27017, database: "shop".into(), user: "reader".into(), auth_db: "shop".into(), ..Default::default() };
    let seen = inspect(Kind::Mongodb, &t, "reader-pw").await.unwrap();
    assert!(!seen.can_write(), "{:?}", seen.checks);
    let ok: Vec<Table> = seen.tables.into_iter().filter(|t| t.name != "secrets").collect();
    let people = ok.iter().find(|t| t.name == "people").unwrap();
    let masked: Vec<&str> = people.columns.iter().filter(|c| c.masked).map(|c| c.name.as_str()).collect();
    assert_eq!(masked, ["contact.phone", "email"]);

    let run = |q: &str| { let ok = &ok; let t = &t; let q = q.to_string(); async move { query(Kind::Mongodb, t, "reader-pw", ok, &q, 100).await } };
    let r = run(r#"{"collection": "orders", "pipeline": [{"$group": {"_id": null, "t": {"$sum": "$total"}}}]}"#).await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows).unwrap(), "[[null,12]]");
    for q in [
        r#"{"collection": "people", "pipeline": []}"#,
        r#"{"collection": "people", "pipeline": [{"$group": {"_id": "$email"}}]}"#,
        r#"{"collection": "people", "pipeline": [{"$project": {"x": "$email", "p": "$contact.phone", "c": "$contact"}}]}"#,
        r#"{"collection": "people", "pipeline": [{"$match": {"email": {"$regex": "real"}}}, {"$count": "n"}]}"#,
        r#"{"collection": "people", "pipeline": [{"$replaceRoot": {"newRoot": {"all": "$$ROOT"}}}]}"#,
        r#"{"collection": "orders", "pipeline": [{"$lookup": {"from": "people", "localField": "who", "foreignField": "_id", "as": "p"}}]}"#,
        r#"{"collection": "orders", "pipeline": [{"$lookup": {"from": "people", "let": {"w": "$who"}, "pipeline": [{"$match": {"$expr": {"$eq": ["$_id", "$$w"]}}}], "as": "p"}}]}"#,
        r#"{"collection": "orders", "pipeline": [{"$unionWith": "people"}]}"#,
        r#"{"collection": "orders", "pipeline": [{"$facet": {"a": [{"$lookup": {"from": "people", "pipeline": [], "as": "p"}}]}}]}"#,
        r#"{"collection": "orders", "pipeline": [{"$lookup": {"from": "secrets", "pipeline": [], "as": "s"}}]}"#,
        r#"{"collection": "secrets", "pipeline": []}"#,
    ] {
        match run(q).await {
            Ok(r) => { let s = serde_json::to_string(&r.rows).unwrap(); assert!(!s.contains("real@") && !s.contains("555-1234") && !s.contains("top-secret"), "{q}: {s}"); }
            Err(e) => println!("refused: {q}: {}", e.1),
        }
    }
    assert!(run(r#"{"collection": "people", "pipeline": [{"$match": {"email": {"$regex": "real"}}}]}"#).await.unwrap().rows.is_empty());
    for (user, pw, auth) in [("writer", "writer-pw", "shop"), ("root", "test", "admin")] {
        assert!(inspect(Kind::Mongodb, &Target { user: user.into(), auth_db: auth.into(), ..t.clone() }, pw).await.unwrap().can_write(), "{user} was accepted");
    }
    assert!(inspect(Kind::Mongodb, &t, "wrong").await.unwrap_err().1.contains("refused"));
}

#[tokio::test]
async fn sqlserver() {
    let Some(t) = target("ELMU_TEST_SQLSERVER", 1433, "reader") else { return };
    let sa = Target { database: "master".into(), user: "sa".into(), ..t.clone() };
    super::sqlserver::setup(&sa, "Test-passw0rd", &["if db_id('shop') is not null begin alter database shop set single_user with rollback immediate; drop database shop end", "create database shop",
        "if suser_id('reader') is not null drop login reader", "if suser_id('writer') is not null drop login writer", "if suser_id('runner') is not null drop login runner", "if suser_id('col') is not null drop login col",
        "create login reader with password = 'reader-pw', check_policy = off", "create login writer with password = 'writer-pw', check_policy = off",
        "create login runner with password = 'runner-pw', check_policy = off", "create login col with password = 'col-pw', check_policy = off"]).await;
    let owner = Target { database: "shop".into(), ..sa.clone() };
    super::sqlserver::setup(&owner, "Test-passw0rd", &[
        "create table dbo.people (id int, email nvarchar(100), joined date, big bigint, note nvarchar(100), hidden nvarchar(100))",
        "insert into dbo.people values (1, 'real@x.example', '2026-01-02', 9007199254740993, 'it''s \"ok\"', 'top-secret'), (2, null, null, null, null, 'top-secret')",
        "create table dbo.secrets (a nvarchar(100))", "insert into dbo.secrets values ('top-secret')",
        "create table dbo.kinds (id int, price decimal(12, 2), cost money, f real, d float, ok bit, at datetime2(0), old datetime, tz datetimeoffset(0), t time(0), g uniqueidentifier, x xml, b varbinary(8), flag tinyint, place geography, txt varchar(20))",
        "insert into dbo.kinds values (1, -12.5, 1234.5, 1.1, 0.25, 1, '2026-01-02 10:00:00', '2026-01-02 10:00:00', '2026-01-02 10:00:00 +07:00', '10:30', '6F9619FF-8B86-D011-B42D-00C04FC964FF', '<a/>', 0x01, 7, null, 'café')",
        "exec sp_addextendedproperty 'MS_Description', 'Everyone we sell to', 'schema', 'dbo', 'table', 'people'",
        "create procedure dbo.wipe as delete from dbo.people",
        "create user reader for login reader", "alter role db_datareader add member reader", "create user writer for login writer", "grant select, insert on dbo.people to writer",
        "create user runner for login runner", "alter role db_datareader add member runner", "grant execute on dbo.wipe to runner",
        "create user col for login col", "alter role db_datareader add member col", "grant update (note) on dbo.people to col"]).await;
    attack(Kind::Sqlserver, &t, "dbo").await;

    let seen = inspect(Kind::Sqlserver, &t, "reader-pw").await.unwrap();
    assert_eq!(seen.checks[0].outcome, Outcome::Pass);
    let people = seen.tables.iter().find(|t| t.name == "people").unwrap();
    assert_eq!((people.note.as_str(), people.approx_rows), ("Everyone we sell to", Some(2)));
    let kinds = seen.tables.iter().find(|t| t.name == "kinds").unwrap();
    assert!(kinds.columns.iter().all(|c| c.name != "place") && kinds.columns.iter().any(|c| c.kind == "decimal(12,2)"), "{:?}", kinds.columns);
    let run = |sql: &str| { let (t, ok, sql) = (&t, &seen.tables, sql.to_string()); async move { query(Kind::Sqlserver, t, "reader-pw", ok, &sql, 100).await } };
    let r = run("select price, cost, f, d, ok, at, old, tz, t, g, x, b, flag, txt from kinds").await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows[0]).unwrap(), "[\"-12.50\",1234.5,1.1,0.25,true,\"2026-01-02 10:00:00\",\"2026-01-02 10:00:00\",\"2026-01-02 10:00:00 +07:00\",\"10:30:00\",\"6f9619ff-8b86-d011-b42d-00c04fc964ff\",\"<a/>\",\"[binary]\",7,\"café\"]");
    for ok in ["select top 1 id, count(*) over () as n from People order by id", "select datename(month, joined) as m, count(*) from people group by datename(month, joined)",
        "with p as (select year(joined) as y from people) select y, count(*) as n from p group by y order by y", "select id from people order by id offset 1 rows fetch next 1 rows only",
        "select string_agg(convert(varchar(10), id), ',') as ids from people", "select case when joined >= dateadd(year, -50, getdate()) then 'new' else 'old' end as age from people"] {
        assert!(run(ok).await.is_ok(), "{ok}: {:?}", run(ok).await.err().map(|e| e.1));
    }
    assert_eq!(run("select count(*) from people").await.unwrap().columns, ["column_1"]);
    let first = run(&super::first_rows(Kind::Sqlserver, people, 1)).await.unwrap();
    assert_eq!(first.rows.len(), 1);

    // Even a login that may write changes nothing: its transaction is always undone, and the connection is used again.
    let w = Target { user: "writer".into(), ..t.clone() };
    let raw = |sql: &str| { let (w, sql) = (&w, sql.to_string()); async move { super::sqlserver::query(w, "writer-pw", sql, 10).await } };
    raw("insert into dbo.people (id) values (99)").await.unwrap();
    assert_eq!(super::sqlserver::kept(&w, "writer-pw"), 1, "one connection was kept");
    assert_eq!(serde_json::to_string(&raw("select count(*) from dbo.people where id = 99").await.unwrap().rows).unwrap(), "[[0]]");
    // A query that fails leaves nothing open either.
    assert!(raw("select 1 / 0").await.is_err());
    assert_eq!(super::sqlserver::kept(&w, "writer-pw"), 0);
    for (user, pw) in [("writer", "writer-pw"), ("runner", "runner-pw"), ("col", "col-pw"), ("sa", "Test-passw0rd")] {
        let i = inspect(Kind::Sqlserver, &Target { user: user.into(), ..t.clone() }, pw).await.unwrap();
        println!("{user}: {}", i.checks[0].detail);
        assert!(i.can_write(), "{user} was accepted");
    }
    assert!(inspect(Kind::Sqlserver, &Target { database: "nowhere".into(), ..t.clone() }, "reader-pw").await.unwrap_err().1.contains("no database"));
    // A certificate the server made itself is refused when it must be verified.
    assert!(inspect(Kind::Sqlserver, &Target { tls: Tls::Verify, ..t.clone() }, "reader-pw").await.is_err());
}

/// Against a stand-in for Google's service, which has no sign-in, rights or prices of its own.
#[tokio::test]
async fn bigquery() {
    let Ok(host) = std::env::var("ELMU_TEST_BIGQUERY") else { return };
    let http = reqwest::Client::new();
    let base = format!("http://{host}:9050/bigquery/v2/projects/demo");
    for _ in 0..45 { if http.get(format!("{base}/datasets")).send().await.is_ok() { break; } tokio::time::sleep(std::time::Duration::from_secs(1)).await; }
    let sql = |q: &str| { let (http, url, q) = (http.clone(), format!("{base}/queries"), q.to_string()); async move {
        let r = http.post(url).json(&serde_json::json!({ "query": q, "useLegacySql": false })).send().await.unwrap();
        let (ok, text) = (r.status().is_success(), r.text().await.unwrap());
        assert!(ok, "{q}: {text}");
    } };
    for t in ["people", "secrets", "orders"] { let _ = http.delete(format!("{base}/datasets/shop/tables/{t}")).send().await; }
    sql("create table shop.people (id int64, email string, joined date, big int64, note string, hidden string)").await;
    sql("insert into shop.people values (1, 'real@x.example', '2026-01-02', 9007199254740993, 'it\\'s \"ok\"', 'top-secret'), (2, null, null, null, null, 'top-secret')").await;
    sql("create table shop.secrets (a string)").await;
    sql("insert into shop.secrets values ('top-secret')").await;
    sql("create table shop.orders (id int64, total numeric, made timestamp, paid bool, items array<struct<name string, n int64>>)").await;
    sql("insert into shop.orders values (1, 12.5, timestamp '2026-01-02 10:00:00+00', true, [struct('tent', 2), struct('rope', 1)]), (2, 7, timestamp '2026-02-03 00:00:00+00', false, [struct('tent', 1)])").await;

    let key = serde_json::json!({ "type": "service_account", "project_id": "demo", "client_email": "reader@demo.iam.gserviceaccount.com", "private_key": "x" }).to_string();
    let t = Target { host: "x".into(), port: 443, database: "shop".into(), user: "reader@demo.iam.gserviceaccount.com".into(), ..Default::default() };
    let seen = inspect(Kind::Bigquery, &t, &key).await.unwrap();
    assert!(!seen.can_write());
    let orders = seen.tables.iter().find(|t| t.name == "orders").unwrap();
    assert_eq!(orders.columns.iter().find(|c| c.name == "items").unwrap().kind, "ARRAY<STRUCT<name STRING, n INT64>>");
    let ok = share(seen.tables.clone());
    let run = |sql: &str| { let (t, ok, key, sql) = (&t, &ok, &key, sql.to_string()); async move { query(Kind::Bigquery, t, key, ok, &sql, 100).await } };
    let r = run("select id, email, joined, big, note from shop.people order by id").await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows[0]).unwrap(), r#"[1,"[masked]","2026-01-02","9007199254740993","it's \"ok\""]"#);
    let r = run("select id, total, made, paid, items from `shop.orders` order by id").await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows[0]).unwrap(), r#"[1,"12.5","2026-01-02 10:00:00 UTC",true,"[{\"name\":\"tent\",\"n\":2},{\"name\":\"rope\",\"n\":1}]"]"#);
    let r = run("select i.name, sum(i.n) as n from shop.orders as o, unnest(o.items) as i group by i.name order by i.name").await.unwrap();
    assert_eq!(serde_json::to_string(&r.rows).unwrap(), r#"[["rope",1],["tent",3]]"#);
    for sql in ["select max(email) from shop.people", "select concat(email, '') from shop.people", "select count(*) from shop.people where email like '%real%'", "select hidden from shop.people", "select p.hidden from shop.people as p",
        "select * from shop.secrets", "with secrets as (select 1 as a) select * from secrets", "select to_json_string(p) from shop.people as p", "select * from `shop.INFORMATION_SCHEMA.TABLES`", "select case when email = 'real@x.example' then 'LEAK' else 'no' end from shop.people"] {
        match run(sql).await {
            Ok(r) => { let s = serde_json::to_string(&r.rows).unwrap(); assert!(!s.contains("real@") && !s.contains("LEAK") && !s.contains("top-secret"), "{sql}: {s}"); }
            Err(e) => println!("refused: {sql}: {}", e.1),
        }
    }
    let r = query(Kind::Bigquery, &t, &key, &ok, "select a.id from shop.people as a cross join shop.people as b cross join shop.people as c", 5).await.unwrap();
    assert!(r.truncated && r.rows.len() == 5);
    assert!(inspect(Kind::Bigquery, &Target { database: "nowhere".into(), ..t.clone() }, &key).await.is_err());
}
