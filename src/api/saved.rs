//! Questions a person saves to ask again, by hand or on a schedule. Every run asks the AI afresh, with the lookups
//! of the answer it was saved from as a guide, so the figures are counted the same way each time. A run uses the
//! access its owner has at that moment, never what they had when they saved it.
use super::{chats::{self, Ask, Rerun, Running}, reports};
use crate::{App, auth::{User, audit}, chat::Part, error::{AppError, Result}, mail};
use axum::{Json, extract::{Path, State}};
use chrono::{DateTime, NaiveTime, Utc};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool, types::Json as Db};
use std::{collections::HashSet, sync::{Arc, LazyLock, Mutex}};
use uuid::Uuid;

const MOST: i64 = 200;
const MOST_SCHEDULES: i64 = 20;
const LONGEST: usize = 4_000;
/// Scheduled answers running at once, over everyone. The rest wait for the next minute.
const AT_ONCE: i64 = 4;
/// A run that failed for a passing reason, such as a busy AI, is tried this often in all.
const TRIES: i32 = 3;

/// A lookup worth repeating.
#[derive(Clone, Serialize, Deserialize)]
struct Lookup { source_id: Uuid, purpose: String, sql: String }
const MOST_LOOKUPS: usize = 8;
const LOOKUP_BYTES: usize = 12_000;

#[derive(FromRow)]
struct Saved { id: Uuid, user_id: Uuid, title: String, question: String, source_ids: Vec<Uuid>, lookups: Db<Vec<Lookup>>, chat_id: Option<Uuid>, created_at: DateTime<Utc> }
const SAVED: &str = "select id, user_id, title, question, source_ids, lookups, chat_id, created_at from saved_questions";
fn gone() -> AppError { AppError::not_found("That saved question is gone.") }

async fn mine(app: &App, u: &User, id: Uuid) -> Result<Saved> {
    sqlx::query_as(&format!("{SAVED} where id = $1 and user_id = $2")).bind(id).bind(u.id).fetch_optional(&app.db).await?.ok_or_else(gone)
}
fn words(title: &str, question: &str) -> Result<(String, String)> {
    let question = question.trim().replace('\0', "");
    if question.is_empty() { return Err(AppError::bad("Type the question.")); }
    if question.chars().count() > LONGEST { return Err(AppError::bad("That question is too long to save.")); }
    let t = chats::title(if title.trim().is_empty() { &question } else { title });
    Ok((t, question))
}

pub async fn list(State(app): State<App>, u: User) -> Result<Json<Value>> {
    #[derive(Serialize, FromRow)]
    struct Row {
        id: Uuid, title: String, question: String, source_ids: Vec<Uuid>, chat_id: Option<Uuid>, from_chat: Option<Uuid>, last_run_at: Option<DateTime<Utc>>, created_at: DateTime<Utc>,
        every: Option<String>, at: Option<NaiveTime>, weekday: Option<i32>, month_day: Option<i32>, zone: Option<String>, email: Option<bool>, paused: Option<bool>, next_at: Option<DateTime<Utc>>, running: Option<bool>, problem: Option<String>,
    }
    let rows: Vec<Row> = sqlx::query_as("select q.id, q.title, q.question, q.source_ids, q.chat_id, m.chat_id from_chat, q.last_run_at, q.created_at,
            s.every, s.at, s.weekday, s.month_day, s.zone, s.email, s.paused, s.next_at, s.running, s.problem
            from saved_questions q left join schedules s on s.saved_id = q.id left join messages m on m.id = q.message_id where q.user_id = $1 order by q.created_at desc")
        .bind(u.id).fetch_all(&app.db).await?;
    Ok(Json(json!({ "saved": rows, "mail": mail::ready(&app).await? })))
}

#[derive(Deserialize)]
pub struct New { #[serde(default)] title: String, #[serde(default)] question: String, #[serde(default)] sources: Vec<Uuid>, message: Option<i64> }
/// Saves a question by itself, or from an answer, which also keeps how that answer looked things up.
pub async fn create(State(app): State<App>, u: User, Json(b): Json<New>) -> Result<Json<Value>> {
    if u.role == "viewer" { return Err(AppError::forbidden("Viewers cannot ask questions, so they cannot save them either.")); }
    let (mut sources, mut lookups, mut asked) = (b.sources, vec![], String::new());
    if let Some(m) = b.message {
        let old: Option<Uuid> = sqlx::query_scalar("select id from saved_questions where message_id = $1 and user_id = $2").bind(m).bind(u.id).fetch_optional(&app.db).await?;
        if let Some(id) = old { return Ok(Json(json!({ "id": id }))); }
        let (q, parts) = reports::answer(&app, u.id, m).await?;
        let used = reports::sources_of(&parts);
        // An answer that looked nothing up keeps the sources its chat was asking.
        sources = if used.is_empty() { sqlx::query_scalar("select c.source_ids from chats c join messages m on m.chat_id = c.id where m.id = $1").bind(m).fetch_one(&app.db).await? } else { used };
        lookups = worth_repeating(&parts);
        asked = q;
    }
    let (title, question) = words(&b.title, if b.question.trim().is_empty() { &asked } else { &b.question })?;
    if sources.is_empty() { return Err(AppError::bad("Choose at least one source to ask about.")); }
    let n: i64 = sqlx::query_scalar("select count(*) from saved_questions where user_id = $1").bind(u.id).fetch_one(&app.db).await?;
    if n >= MOST { return Err(AppError::bad(format!("You have {MOST} saved questions, which is the most. Remove one first."))); }
    let id: Uuid = sqlx::query_scalar("insert into saved_questions (user_id, title, question, source_ids, lookups, message_id) values ($1, $2, $3, $4, $5, $6)
            on conflict (message_id) where message_id is not null do update set message_id = excluded.message_id returning id")
        .bind(u.id).bind(title).bind(question).bind(&sources).bind(Db(&lookups)).bind(b.message).fetch_one(&app.db).await?;
    Ok(Json(json!({ "id": id })))
}
fn worth_repeating(parts: &[Part]) -> Vec<Lookup> {
    let mut left = LOOKUP_BYTES;
    parts.iter().filter_map(|p| match p {
        Part::Query { source_id, purpose, sql, error: None, running: false, .. } => Some(Lookup { source_id: *source_id, purpose: purpose.clone(), sql: sql.clone() }), _ => None,
    }).take(MOST_LOOKUPS).take_while(|l| { let fits = l.sql.len() <= left; left = left.saturating_sub(l.sql.len()); fits }).collect()
}

#[derive(Deserialize)]
pub struct Change { title: String, question: String, sources: Vec<Uuid> }
pub async fn change(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<Change>) -> Result<Json<Value>> {
    let old = mine(&app, &u, id).await?;
    let (title, question) = words(&b.title, &b.question)?;
    if b.sources.is_empty() { return Err(AppError::bad("Choose at least one source to ask about.")); }
    // Another question needs its own lookups, so the old ones no longer guide it.
    let keep = question == old.question;
    sqlx::query("update saved_questions set title = $3, question = $4, source_ids = $5, lookups = case when $6 then lookups else '[]' end where id = $1 and user_id = $2")
        .bind(id).bind(u.id).bind(&title).bind(question).bind(&b.sources).bind(keep).execute(&app.db).await?;
    Ok(Json(json!({})))
}
pub async fn remove(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let n = sqlx::query("delete from saved_questions where id = $1 and user_id = $2").bind(id).bind(u.id).execute(&app.db).await?.rows_affected();
    if n == 0 { Err(gone()) } else { Ok(Json(json!({}))) }
}

/// Asks it again now, in its own chat.
pub async fn run(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let q = mine(&app, &u, id).await?;
    let (chat, _) = start(&app, &u, &q, false).await?;
    Ok(Json(json!({ "chat": chat })))
}

async fn start(app: &App, u: &User, q: &Saved, again: bool) -> Result<(Uuid, Arc<Running>)> {
    let ask = Ask { chat: q.chat_id, project: None, text: q.question.clone(), sources: q.source_ids.clone(), files: vec![], again: again && q.chat_id.is_some() };
    let names: Vec<(Uuid, String)> = sqlx::query_as("select id, name from sources where id = any($1)").bind(&q.source_ids).fetch_all(&app.db).await?;
    let (chat, run) = chats::begin(app, u, ask, Some(Rerun { title: q.title.clone(), hint: hint(&q.lookups.0, &names, q.created_at) })).await?;
    sqlx::query("update saved_questions set chat_id = $2, last_run_at = now() where id = $1").bind(q.id).bind(chat).execute(&app.db).await?;
    Ok((chat, run))
}

/// Told to the AI beside the question. The lookups still pass every check when they run.
fn hint(lookups: &[Lookup], names: &[(Uuid, String)], saved: DateTime<Utc>) -> String {
    let list: String = lookups.iter().filter_map(|l| {
        let name = &names.iter().find(|n| n.0 == l.source_id)?.1;
        Some(format!("\n- In “{name}”, {}: {}", l.purpose.trim(), l.sql.trim()))
    }).collect();
    if list.is_empty() { return String::new(); }
    format!("\n\n(This is a saved question, asked again for today's figures. When it was saved, on {}, it was answered with the lookups below. Look things up the same way, so the answers can be compared over time, and move any dates on to today. Change a lookup only when the question, a correction from the admin or an error calls for it. Do not mention this note.{list})", saved.format("%-d %B %Y"))
}

#[derive(Deserialize)]
pub struct Schedule { every: String, at: String, #[serde(default = "one")] weekday: i32, #[serde(default = "one")] month_day: i32, zone: String, #[serde(default)] email: bool, #[serde(default)] paused: bool }
fn one() -> i32 { 1 }

pub async fn schedule(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<Schedule>) -> Result<Json<Value>> {
    if u.role == "viewer" { return Err(AppError::forbidden("Viewers cannot ask questions, so they cannot schedule them either.")); }
    mine(&app, &u, id).await?;
    let at = NaiveTime::parse_from_str(b.at.trim(), "%H:%M").map_err(|_| AppError::bad("Write the time like 09:00."))?;
    if !["day", "weekday", "week", "month"].contains(&b.every.as_str()) || !(1..=7).contains(&b.weekday) || !(1..=31).contains(&b.month_day) { return Err(AppError::bad("Choose when to ask it.")); }
    let known: bool = sqlx::query_scalar("select exists (select 1 from pg_timezone_names where name = $1)").bind(&b.zone).fetch_one(&app.db).await?;
    if !known { return Err(AppError::bad(format!("“{}” is not a time zone Elmu knows.", b.zone))); }
    if b.email && !mail::ready(&app).await? { return Err(AppError::bad("Elmu cannot send email yet. An admin sets up a mail server under Settings.")); }
    let n: i64 = sqlx::query_scalar("select count(*) from schedules s join saved_questions q on q.id = s.saved_id where q.user_id = $1 and q.id <> $2").bind(u.id).bind(id).fetch_one(&app.db).await?;
    if n >= MOST_SCHEDULES { return Err(AppError::bad(format!("You have {MOST_SCHEDULES} schedules, which is the most. Remove one first."))); }
    let next = next_at(&app.db, &b.every, at, b.weekday, b.month_day, &b.zone, Utc::now()).await?;
    sqlx::query("insert into schedules (saved_id, every, at, weekday, month_day, zone, email, paused, next_at) values ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            on conflict (saved_id) do update set every = excluded.every, at = excluded.at, weekday = excluded.weekday, month_day = excluded.month_day, zone = excluded.zone,
              email = excluded.email, paused = excluded.paused, next_at = excluded.next_at, tries = 0, problem = null")
        .bind(id).bind(&b.every).bind(at).bind(b.weekday).bind(b.month_day).bind(&b.zone).bind(b.email).bind(b.paused).bind(next).execute(&app.db).await?;
    audit(&app.db, Some(u.id), "schedule.saved", json!({ "question": id, "every": b.every, "email": b.email, "paused": b.paused })).await;
    Ok(Json(json!({ "next_at": next })))
}
pub async fn unschedule(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    mine(&app, &u, id).await?;
    sqlx::query("delete from schedules where saved_id = $1").bind(id).execute(&app.db).await?;
    Ok(Json(json!({})))
}

/// The next time after `after`, on the clock of its time zone. Postgres knows the zones and when clocks change.
async fn next_at(db: &PgPool, every: &str, at: NaiveTime, weekday: i32, month_day: i32, zone: &str, after: DateTime<Utc>) -> Result<DateTime<Utc>> {
    Ok(sqlx::query_scalar("select min((d::date + $2::time) at time zone $1)
            from generate_series(($6::timestamptz at time zone $1)::date, ($6::timestamptz at time zone $1)::date + 62, interval '1 day') d
            where (d::date + $2::time) at time zone $1 > $6 and case $3
              when 'day' then true
              when 'weekday' then extract(isodow from d) < 6
              when 'week' then extract(isodow from d) = $4
              else extract(day from d) = least($5, extract(day from date_trunc('month', d) + interval '1 month - 1 day')) end")
        .bind(zone).bind(at).bind(every).bind(weekday).bind(month_day).bind(after).fetch_one(db).await?)
}

/// A restart ends whatever was running; those are due again at once.
pub async fn recover(db: &PgPool) -> Result<()> {
    sqlx::query("update schedules set running = false where running").execute(db).await?;
    Ok(())
}

/// The schedules this server is answering now. One the database calls running that is not here was cut off.
static AT_WORK: LazyLock<Mutex<HashSet<Uuid>>> = LazyLock::new(Default::default);
fn work() -> std::sync::MutexGuard<'static, HashSet<Uuid>> { AT_WORK.lock().unwrap_or_else(|e| e.into_inner()) }
pub fn at_work() -> usize { work().len() }
struct AtWork(Uuid);
impl AtWork { fn on(id: Uuid) -> Self { work().insert(id); Self(id) } }
impl Drop for AtWork { fn drop(&mut self) { work().remove(&self.0); } }

/// Starts the scheduled questions that are due. Called every minute.
pub async fn tick(app: &App) {
    if app.closing.load(std::sync::atomic::Ordering::SeqCst) { return; }
    if let Err(e) = tidy(app).await { tracing::warn!("schedules: {}", e.1); return; }
    // Someone turned off, or made a viewer, gets nothing until that changes back.
    let due: std::result::Result<Vec<Uuid>, _> = sqlx::query_scalar("update schedules set running = true, tries = tries + 1 where saved_id in (
            select s.saved_id from schedules s join saved_questions q on q.id = s.saved_id join users u on u.id = q.user_id
            where s.next_at <= now() and not s.paused and not s.running and not u.disabled and u.role <> 'viewer'
            order by s.next_at limit greatest(0, $1 - (select count(*) from schedules where running)) for update of s skip locked) returning saved_id")
        .bind(AT_ONCE).fetch_all(&app.db).await;
    match due {
        Ok(ids) => for id in ids { let (app, at_work) = (app.clone(), AtWork::on(id)); tokio::spawn(async move { let _at_work = at_work; if let Err(e) = scheduled(&app, id).await { tracing::warn!("scheduled question: {}", e.1); let _ = done(&app, id, Some("Something went wrong on the server.")).await; } }); },
        Err(e) => tracing::warn!("schedules: {e}"),
    }
}

/// Frees the schedules whose run was lost, such as when the database was away as it ended, so they are asked
/// again. One lost on its last try waits for its next time, in case the question itself is what stops Elmu.
async fn tidy(app: &App) -> Result<()> {
    let here: Vec<Uuid> = work().iter().copied().collect();
    sqlx::query("update schedules set running = false where running and saved_id <> all($1)").bind(&here).execute(&app.db).await?;
    let spent: Vec<Uuid> = sqlx::query_scalar("select saved_id from schedules where not running and not paused and next_at <= now() and tries >= $1").bind(TRIES).fetch_all(&app.db).await?;
    for id in spent { done(app, id, Some("Elmu stopped each time before the answer was finished.")).await?; }
    Ok(())
}

/// Puts the schedule on to its next time.
async fn done(app: &App, id: Uuid, problem: Option<&str>) -> Result<()> {
    type When = (String, NaiveTime, i32, i32, String);
    let Some((every, at, weekday, month_day, zone)) = sqlx::query_as::<_, When>("select every, at, weekday, month_day, zone from schedules where saved_id = $1").bind(id).fetch_optional(&app.db).await? else { return Ok(()) };
    let next = next_at(&app.db, &every, at, weekday, month_day, &zone, Utc::now()).await?;
    sqlx::query("update schedules set running = false, tries = 0, last_at = now(), next_at = $2, problem = $3 where saved_id = $1").bind(id).bind(next).bind(problem).execute(&app.db).await?;
    Ok(())
}

async fn scheduled(app: &App, id: Uuid) -> Result<()> {
    let q: Saved = sqlx::query_as(&format!("{SAVED} where id = $1")).bind(id).fetch_optional(&app.db).await?.ok_or_else(gone)?;
    let u: User = sqlx::query_as("select id, email, name, role, choose_password, password_hash is not null as password from users where id = $1").bind(q.user_id).fetch_one(&app.db).await?;
    // A run cut off after its answer was saved has that answer already; only what comes after is left to do.
    let (tries, email, answered): (i32, bool, Option<i64>) = sqlx::query_as("select s.tries, s.email, (select m.id from messages m where m.chat_id = q.chat_id
            and q.last_run_at >= s.next_at and m.created_at >= q.last_run_at and m.role = 'assistant' and m.error is null order by m.id desc limit 1)
            from schedules s join saved_questions q on q.id = s.saved_id where s.saved_id = $1").bind(id).fetch_one(&app.db).await?;
    let (chat, message, problem) = match answered.filter(|_| tries > 1) {
        Some(m) => (q.chat_id, Some(m), None),
        None => match ask(app, &u, &q, tries).await {
            Ok((_, _, Some(why))) if why == chats::STOPPED => return done(app, id, None).await,
            Ok((chat, message, why)) => (Some(chat), message, why),
            // Not this question's fault, so it costs no try. It goes behind the others that are waiting.
            Err(e) if e.1 == chats::TOO_MANY => {
                sqlx::query("update schedules set running = false, tries = tries - 1, next_at = now() + interval '1 minute' where saved_id = $1").bind(id).execute(&app.db).await?;
                return Ok(());
            }
            Err(e) => (None, None, Some(e.1)),
        },
    };
    if let Some(why) = &problem && tries < TRIES && !lasting(why) {
        sqlx::query("update schedules set running = false, next_at = now() + interval '10 minutes', problem = $2 where saved_id = $1").bind(id).bind(why).execute(&app.db).await?;
        return Ok(());
    }
    // Before the email, so a restart while it is sent does not ask and send everything again.
    done(app, id, problem.as_deref()).await?;
    if email {
        let parts: Vec<Part> = match message.filter(|_| problem.is_none()) {
            Some(m) => sqlx::query_scalar::<_, Db<Vec<Part>>>("select parts from messages where id = $1").bind(m).fetch_one(&app.db).await?.0,
            None => vec![],
        };
        let link = chat.map_or_else(|| format!("{}/saved", app.public_url), |c| format!("{}/chat/{c}", app.public_url));
        let m = mail::answer(&q.title, &parts, problem.as_deref(), &link);
        if let Err(e) = mail::send(app, &u.email, &q.title, m).await {
            sqlx::query("update schedules set problem = $2 where saved_id = $1").bind(id).bind(format!("The answer is in Elmu, but its email was not sent: {e}")).execute(&app.db).await?;
        }
    }
    Ok(())
}

/// Asks and waits for the answer: its chat, its message, and what went wrong if something did.
async fn ask(app: &App, u: &User, q: &Saved, tries: i32) -> Result<(Uuid, Option<i64>, Option<String>)> {
    // A second try answers the question already in the chat, in place of the answer that failed.
    let again = tries > 1 && match q.chat_id {
        Some(c) => sqlx::query_scalar::<_, bool>("select coalesce((select role = 'user' or error is not null from messages where chat_id = $1 order by id desc limit 1), false)").bind(c).fetch_one(&app.db).await?,
        None => false,
    };
    let (chat, run) = start(app, u, q, again).await?;
    let mut events = std::pin::pin!(run.follow());
    // Only this run's own events are left holding it, so they end if the answer is lost.
    drop(run);
    while let Some(v) = events.next().await {
        if v.get("done").is_some() { return Ok((chat, v["message"].as_i64(), v["error"].as_str().map(String::from))); }
    }
    Ok((chat, None, Some(chats::INTERRUPTED.into())))
}

/// Trouble that trying again in ten minutes will not mend.
fn lasting(why: &str) -> bool { matches!(chats::kind_of(why), "setup" | "refused" | "limit") || why.contains("at least one source") }

#[cfg(test)]
mod tests {
    use super::*;

    fn q(source: u128, sql: &str, error: Option<&str>) -> Part {
        Part::Query { id: "q1".into(), source: "Shop".into(), source_id: Uuid::from_u128(source), purpose: "Add up sales".into(), sql: sql.into(), columns: vec![], rows: vec![], truncated: false, ms: 1, error: error.map(Into::into), running: false, cached: false }
    }

    #[test]
    fn only_lookups_that_worked_are_repeated() {
        let l = worth_repeating(&[q(1, "select 1", None), q(1, "broken", Some("no")), q(2, "select 2", None)]);
        assert_eq!(l.iter().map(|l| l.sql.as_str()).collect::<Vec<_>>(), ["select 1", "select 2"]);
        assert!(worth_repeating(&[q(1, &"x".repeat(LOOKUP_BYTES + 1), None)]).is_empty());
        assert_eq!(worth_repeating(&vec![q(1, "select 1", None); 20]).len(), MOST_LOOKUPS);
    }

    #[test]
    fn a_source_that_is_gone_is_left_out_of_the_hint() {
        let l = worth_repeating(&[q(1, "select 1", None), q(2, "select 2", None)]);
        let day = "2026-12-23T08:00:00Z".parse().unwrap();
        let h = hint(&l, &[(Uuid::from_u128(1), "Shop".into())], day);
        assert!(h.contains("on 23 December 2026") && h.contains("- In “Shop”, Add up sales: select 1") && !h.contains("select 2"));
        assert_eq!(hint(&l, &[], day), "");
    }

    #[test]
    fn passing_trouble_is_tried_again() {
        for no in ["The AI declined to answer that. Try asking it another way.", "Choose at least one source to ask about.", "The provider refused that key. Check that it is complete and still active."] { assert!(lasting(no), "{no}"); }
        for yes in ["The provider is limiting requests, or the account has no credit left.", "You already have three answers running. Wait for one to finish."] { assert!(!lasting(yes), "{yes}"); }
    }

    /// Needs Postgres: ELMU_TEST_DB=postgres://… cargo test -- --ignored next_times
    #[tokio::test]
    #[ignore]
    async fn next_times_follow_the_clock_of_the_zone() {
        let db = PgPool::connect(&std::env::var("ELMU_TEST_DB").unwrap()).await.unwrap();
        let t = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        let nine = NaiveTime::from_hms_opt(9, 0, 0).unwrap();
        for (every, wd, md, zone, after, want) in [
            ("day", 1, 1, "Asia/Jakarta", "2026-12-23T01:00:00Z", "2026-12-23T02:00:00Z"),
            // Exactly on time counts as done.
            ("day", 1, 1, "Asia/Jakarta", "2026-12-23T02:00:00Z", "2026-12-24T02:00:00Z"),
            ("weekday", 1, 1, "UTC", "2026-12-25T10:00:00Z", "2026-12-28T09:00:00Z"),
            ("week", 1, 1, "UTC", "2026-12-23T10:00:00Z", "2026-12-28T09:00:00Z"),
            ("month", 1, 31, "UTC", "2027-02-01T00:00:00Z", "2027-02-28T09:00:00Z"),
            ("month", 1, 31, "UTC", "2027-02-28T09:00:00Z", "2027-03-31T09:00:00Z"),
            // Clocks go forward in New York on 14 March 2027: nine o'clock moves from 14:00 to 13:00 UTC.
            ("day", 1, 1, "America/New_York", "2027-03-13T15:00:00Z", "2027-03-14T13:00:00Z"),
        ] { assert_eq!(next_at(&db, every, nine, wd, md, zone, t(after)).await.unwrap_or_else(|e| panic!("{}", e.1)), t(want), "{every} {zone} after {after}"); }
    }
}
