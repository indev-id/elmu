//! Measures a file source on a large bucket. Ignored by default: `bench/run.sh` starts the bucket and runs it
//! twice, once on the first files and once after more arrive.
use super::{Kind, Table, Target, Tls, files, inspect, query};
use std::path::Path;
use std::time::{Duration, Instant};

const SECRET: &str = "reader-pw-bench";

fn size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() { std::fs::read_dir(p).map(|d| d.flatten().map(|e| size(&e.path())).sum()).unwrap_or(0) } else { m.len() }
}
fn gb(b: u64) -> String { format!("{:.2} GB", b as f64 / 1e9) }
fn peak_memory() -> String {
    std::fs::read_to_string("/proc/self/status").ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM")).map(|l| l.split_whitespace().nth(1).unwrap_or("0").parse::<u64>().unwrap_or(0)))
        .map(|kb| format!("{:.2} GB", kb as f64 / 1e6)).unwrap_or_default()
}
fn parts(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir.join("files")).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".parts"))
        .flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.ends_with(".duckdb")).collect()
}

/// Checks the source as an admin would, waiting for a long load to end however long it takes.
async fn check(t: &Target) -> (super::Inspection, Duration) {
    let began = Instant::now();
    let mut last = Instant::now();
    loop {
        let seen = inspect(Kind::Files, t, SECRET).await.unwrap();
        let still = seen.checks.iter().any(|c| c.title.starts_with("Still loading"));
        if !still { return (seen, began.elapsed()) }
        loop {
            let s = files::status(t, SECRET).await.unwrap();
            if last.elapsed() > Duration::from_secs(15) {
                println!("    … {:>5.0}s  {} {} of {}", began.elapsed().as_secs_f64(), s.loading.state, s.loading.done, s.loading.total);
                last = Instant::now();
            }
            if s.loading.state == "idle" { break }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

async fn ask(t: &Target, tables: &[Table], what: &str, sql: &str) -> String {
    let began = Instant::now();
    let r = query(Kind::Files, t, SECRET, tables, sql, 20).await;
    let took = began.elapsed().as_secs_f64();
    match r {
        Ok(r) => { let first = serde_json::to_string(r.rows.first().unwrap_or(&vec![])).unwrap(); println!("  {took:>7.2}s  {what}  → {first}"); first }
        Err(e) => { println!("  {took:>7.2}s  {what}  → FAILED: {}", e.1); String::new() }
    }
}

const QUESTIONS: &[(&str, &str)] = &[
    ("Count every event", "select count(*) from events"),
    ("Events and revenue by kind", "select kind, count(*) as n, round(sum(amount), 2) as revenue from events group by kind order by n desc"),
    ("Top countries in June 2025 (one month of folders)", "select country, round(sum(amount), 2) as revenue from events where date between '2025-06-01' and '2025-06-30' group by 1 order by 2 desc limit 10"),
    ("Distinct users per month", "select date_trunc('month', ts) as month, count(distinct user_id) as users from events group by 1 order by 1 limit 20"),
    ("Busiest sessions (sort 70M rows)", "select session, count(*) as n from events group by 1 order by 2 desc limit 5"),
    ("Store sales, top 5 stores", "select store, round(sum(net_usd), 2) as net from stores_sales group by 1 order by 2 desc limit 5"),
    ("Events joined to country names", "select c.name, count(*) as n from events e join ref_countries c on c.code = e.country group by 1 order by 2 desc limit 5"),
    ("A small reference table", "select count(*) from ref_maple"),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn big_bucket() {
    let Ok(host) = std::env::var("ELMU_BENCH_FILES") else { return };
    let phase = std::env::var("ELMU_BENCH_PHASE").unwrap_or_else(|_| "first".into());
    let dir = Path::new("/bench-copy");
    files::set_dir(dir.to_path_buf());
    let t = Target { host, port: 9000, database: "bench".into(), user: "reader".into(), tls: Tls::Prefer, region: "us-east-1".into(), ..Default::default() };
    println!("\n== {phase} ==");
    if phase == "cold" {
        // Questions before the first load ends: tables loaded so far answer, the others say they are still loading.
        let (known, _) = check(&t).await;
        let _ = std::fs::remove_dir_all(dir.join("files"));
        let began = Instant::now();
        let r = query(Kind::Files, &t, SECRET, &[], "select 1", 1).await;
        println!("  {:>7.1}s  A question before the first load ends → {}", began.elapsed().as_secs_f64(), match &r { Ok(_) => "answered".into(), Err(e) => e.1.clone() });
        for (what, sql) in [QUESTIONS[1], QUESTIONS[5]] {
            let asked = Instant::now();
            let r = query(Kind::Files, &t, SECRET, &known.tables, sql, 5).await;
            println!("  {:>7.1}s  while loading, “{what}” ({:.2}s) → {}", began.elapsed().as_secs_f64(), asked.elapsed().as_secs_f64(),
                match &r { Ok(r) => serde_json::to_string(&r.rows.first()).unwrap(), Err(e) => e.1.clone() });
        }
        let mut shown = String::new();
        loop {
            let s = files::status(&t, SECRET).await.unwrap();
            let now = format!("{} {} of {}", s.loading.state, s.loading.done, s.loading.total);
            if now != shown && (began.elapsed().as_secs() % 10 == 0 || s.loading.state == "idle") { println!("  {:>7.0}s  status: {now}", began.elapsed().as_secs_f64()); shown = now; }
            if s.loading.state == "idle" { break }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        println!("  {:>7.1}s  First load done in the background", began.elapsed().as_secs_f64());
    }
    let before = parts(dir);

    let (seen, took) = check(&t).await;
    let s = files::status(&t, SECRET).await.unwrap();
    println!("  {:>7.1}s  {} load: {} tables from {} files, {} left out", took.as_secs_f64(), if phase == "first" { "First" } else { "Re" }, s.tables, s.files, s.skipped.len());
    for k in &s.skipped { println!("            left out: {k}"); }
    for c in seen.checks.iter().filter(|c| c.outcome != super::Outcome::Pass) { println!("            check: {}: {}", c.title, c.detail); }
    let after = parts(dir);
    if !before.is_empty() {
        let kept = after.iter().filter(|p| before.contains(p)).count();
        println!("            {kept} of {} table files kept as they were, {} written again", after.len(), after.len() - kept);
    }
    let files_dir = dir.join("files");
    let (mirror, partsize): (u64, u64) = std::fs::read_dir(&files_dir).unwrap().flatten().fold((0, 0), |(m, p), e| {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.ends_with(".mirror") { (m + size(&e.path()), p) } else if n.ends_with(".parts") { (m, p + size(&e.path())) } else { (m, p) }
    });
    println!("            disk: downloaded files {}, loaded tables {}; peak memory so far {}", gb(mirror), gb(partsize), peak_memory());

    let began = Instant::now();
    let (_, again) = check(&t).await;
    println!("  {:>7.2}s  Check again with nothing changed ({:.2}s overall)", again.as_secs_f64(), began.elapsed().as_secs_f64());

    let names: Vec<String> = seen.tables.iter().map(|t| format!("{} ({})", t.name, t.approx_rows.map_or("?".into(), |r| r.to_string()))).collect();
    let shown: Vec<&String> = names.iter().filter(|n| !n.starts_with("ref_") || n.starts_with("ref_countries") || n.starts_with("ref_maple")).collect();
    println!("            tables: {} (+{} more ref_ tables)", shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "), names.len() - shown.len());

    println!("  Questions (first run, then again):");
    for (what, sql) in QUESTIONS {
        ask(&t, &seen.tables, what, sql).await;
        ask(&t, &seen.tables, "  again", sql).await;
    }
    let began = Instant::now();
    let tasks: Vec<_> = (0..4).map(|_| { let (t, tables) = (t.clone(), seen.tables.clone()); tokio::spawn(async move {
        query(Kind::Files, &t, SECRET, &tables, QUESTIONS[1].1, 20).await.is_ok() }) }).collect();
    let mut ok = 0;
    for x in tasks { if x.await.unwrap() { ok += 1 } }
    println!("  {:>7.2}s  4 people asking “events by kind” at once ({ok} answered)", began.elapsed().as_secs_f64());
    let people: usize = std::env::var("ELMU_BENCH_PEOPLE").ok().and_then(|n| n.parse().ok()).unwrap_or(6);
    for (what, sql) in [QUESTIONS[3], QUESTIONS[4]] {
        let began = Instant::now();
        let tasks: Vec<_> = (0..people).map(|_| { let (t, tables) = (t.clone(), seen.tables.clone()); tokio::spawn(async move {
            let r = query(Kind::Files, &t, SECRET, &tables, sql, 20).await.map_err(|e| e.1);
            (began.elapsed().as_secs_f64(), r) }) }).collect();
        let mut ok = 0;
        let mut each = vec![];
        let mut failed = vec![];
        for x in tasks { let (took, r) = x.await.unwrap(); each.push(format!("{took:.0}s")); match r { Ok(_) => ok += 1, Err(e) => failed.push(e) } }
        println!("  {:>7.2}s  {people} people asking “{what}” at once ({ok} answered; each {}){}; peak memory {}", began.elapsed().as_secs_f64(),
            each.join(" "), failed.first().map(|e| format!(", failed: {e}")).unwrap_or_default(), peak_memory());
    }
    println!("            peak memory {}", peak_memory());
}
