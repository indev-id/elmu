//! "This looks wrong": a person reports an answer, an admin looks at it with its lookups, and what the admin
//! writes guides later answers. Chats stay private; a report shares one question and its answer, nothing else.
use crate::{App, auth::{Admin, User, audit}, chat::{Part, Source}, error::{AppError, Result}};
use super::chats::tell;
use axum::{Json, extract::{Path, State}};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, types::Json as Db};
use uuid::Uuid;

const NOTE: usize = 1_000;
const CORRECTION: usize = 600;
/// Corrections told to the AI with every question they fit, so there is an end to how many can be on.
const MOST_ON: i64 = 60;

fn clean(s: &str, max: usize, what: &str) -> Result<String> {
    let s = s.trim().replace('\0', "");
    if s.chars().count() > max { return Err(AppError::bad(format!("Keep {what} under {max} characters."))); }
    Ok(s)
}
/// The sources an answer looked something up in.
pub fn sources_of(parts: &[Part]) -> Vec<Uuid> {
    let mut out = vec![];
    for p in parts { if let Part::Query { source_id, .. } | Part::Files { source_id, .. } = p && !out.contains(source_id) { out.push(*source_id); } }
    out
}
/// Has every admin's open pages look again, so the count in the side menu is right.
async fn tell_admins(app: &App) -> Result<()> {
    let ids: Vec<Uuid> = sqlx::query_scalar("select id from users where role = 'admin' and not disabled").fetch_all(&app.db).await?;
    for id in ids { tell(app, id, json!({ "chats": true })); }
    Ok(())
}

/// One finished answer in the person's own chat, with the question before it.
pub async fn answer(app: &App, user: Uuid, message: i64) -> Result<(String, Vec<Part>)> {
    let row: Option<(Db<Vec<Part>>, Option<Db<Vec<Part>>>)> = sqlx::query_as("select m.parts, (select q.parts from messages q where q.chat_id = m.chat_id and q.id < m.id and q.role = 'user' order by q.id desc limit 1)
            from messages m join chats c on c.id = m.chat_id where m.id = $1 and c.user_id = $2 and m.role = 'assistant' and m.error is null")
        .bind(message).bind(user).fetch_optional(&app.db).await?;
    let (parts, asked) = row.ok_or_else(|| AppError::not_found("That answer is gone."))?;
    let text = asked.map(|a| a.0).unwrap_or_default().iter().filter_map(|p| match p { Part::Text { text } => Some(text.as_str()), _ => None }).collect::<Vec<_>>().join("\n");
    Ok((if text.is_empty() { "Question about an attached file".into() } else { text }, parts.0))
}

#[derive(Deserialize)]
pub struct New { message: i64, #[serde(default)] note: String }
pub async fn create(State(app): State<App>, u: User, Json(b): Json<New>) -> Result<Json<Value>> {
    let note = clean(&b.note, NOTE, "the note")?;
    let (question, parts) = answer(&app, u.id, b.message).await?;
    let n = sqlx::query("insert into answer_reports (user_id, message_id, question, parts, note, source_ids) values ($1, $2, $3, $4, $5, $6) on conflict do nothing")
        .bind(u.id).bind(b.message).bind(&question).bind(Db(&parts)).bind(&note).bind(sources_of(&parts)).execute(&app.db).await?.rows_affected();
    if n > 0 {
        audit(&app.db, Some(u.id), "answer.reported", json!({ "message": b.message })).await;
        tell_admins(&app).await?;
    }
    Ok(Json(json!({ "report": { "state": "open", "reply": "" } })))
}

/// The person changed their mind. Once an admin has dealt with it, it stays.
pub async fn withdraw(State(app): State<App>, u: User, Path(message): Path<i64>) -> Result<Json<Value>> {
    let n = sqlx::query("delete from answer_reports where message_id = $1 and user_id = $2 and state = 'open'").bind(message).bind(u.id).execute(&app.db).await?.rows_affected();
    if n == 0 { return Err(AppError::bad("An admin has already dealt with this report.")); }
    tell_admins(&app).await?;
    Ok(Json(json!({})))
}

#[derive(Serialize, FromRow)]
struct Row { id: Uuid, person: String, question: String, note: String, state: String, reply: String, source_ids: Vec<Uuid>, created_at: DateTime<Utc>, handled_at: Option<DateTime<Utc>>, handled_by: Option<String> }
const ROW: &str = "select r.id, u.name person, r.question, r.note, r.state, r.reply, r.source_ids, r.created_at, r.handled_at, a.name handled_by
    from answer_reports r join users u on u.id = r.user_id left join users a on a.id = r.handled_by";

/// Open ones first, oldest first, then those dealt with, newest first.
pub async fn list(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    let rows: Vec<Row> = sqlx::query_as(&format!("{ROW} order by r.state <> 'open', case when r.state = 'open' then r.created_at end, r.handled_at desc limit 300")).fetch_all(&app.db).await?;
    Ok(Json(json!(rows)))
}

/// One report with the answer as the person saw it. Admins judge the lookups, so they also get each query's text.
pub async fn one(State(app): State<App>, _: Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let gone = || AppError::not_found("That report is gone.");
    let row: Row = sqlx::query_as(&format!("{ROW} where r.id = $1")).bind(id).fetch_optional(&app.db).await?.ok_or_else(gone)?;
    let parts: Db<Vec<Part>> = sqlx::query_scalar("select parts from answer_reports where id = $1").bind(id).fetch_optional(&app.db).await?.ok_or_else(gone)?;
    let lookups: Vec<Value> = parts.0.iter().filter_map(|p| match p {
        Part::Query { source, purpose, sql, error, rows, .. } => Some(json!({ "source": source, "purpose": purpose, "sql": sql, "error": error, "rows": rows.len() })), _ => None,
    }).collect();
    let mut v = json!(row);
    v["parts"] = json!(parts.0.iter().map(crate::chat::shown).collect::<Vec<_>>());
    v["lookups"] = json!(lookups);
    v["corrections"] = json!(sqlx::query_as::<_, Correction>(&format!("{CORRECTIONS} where c.report_id = $1 order by c.created_at")).bind(id).fetch_all(&app.db).await?);
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct Handle { fixed: bool, #[serde(default)] reply: String, #[serde(default)] correction: Option<NewCorrection> }
pub async fn handle(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>, Json(b): Json<Handle>) -> Result<Json<Value>> {
    let reply = clean(&b.reply, NOTE, "the reply")?;
    let mut tx = app.db.begin().await?;
    let who: Option<Uuid> = sqlx::query_scalar("update answer_reports set state = $2, reply = $3, handled_at = now(), handled_by = $4 where id = $1 and state = 'open' returning user_id")
        .bind(id).bind(if b.fixed { "fixed" } else { "dismissed" }).bind(&reply).bind(me.id).fetch_optional(&mut *tx).await?;
    let who = who.ok_or_else(|| AppError::bad("This report has already been dealt with."))?;
    if let Some(c) = b.correction.filter(|c| b.fixed && !c.text.trim().is_empty()) { insert(&mut tx, &me, c, Some(id)).await?; }
    tx.commit().await?;
    audit(&app.db, Some(me.id), "report.handled", json!({ "report": id, "fixed": b.fixed })).await;
    tell(&app, who, json!({ "chats": true }));
    tell_admins(&app).await?;
    Ok(Json(json!({})))
}

#[derive(Serialize, FromRow)]
pub struct Correction { id: Uuid, text: String, source_ids: Vec<Uuid>, active: bool, by: Option<String>, created_at: DateTime<Utc> }
const CORRECTIONS: &str = "select c.id, c.text, c.source_ids, c.active, u.name as by, c.created_at from corrections c left join users u on u.id = c.created_by";
#[derive(Deserialize)]
pub struct NewCorrection { text: String, #[serde(default)] source_ids: Vec<Uuid> }

async fn room(tx: &mut sqlx::PgConnection) -> Result<()> {
    let on: i64 = sqlx::query_scalar("select count(*) from corrections where active").fetch_one(tx).await?;
    if on >= MOST_ON { return Err(AppError::bad(format!("{MOST_ON} corrections are on, which is the most the AI is told. Turn one off, or put lasting ones in the notes of the source."))); }
    Ok(())
}
async fn insert(tx: &mut sqlx::PgConnection, me: &User, c: NewCorrection, report: Option<Uuid>) -> Result<()> {
    let text = clean(&c.text, CORRECTION, "the correction")?;
    if text.is_empty() { return Err(AppError::bad("Write what the AI should do.")); }
    room(tx).await?;
    let known: i64 = sqlx::query_scalar("select count(*) from sources where id = any($1)").bind(&c.source_ids).fetch_one(&mut *tx).await?;
    if known as usize != c.source_ids.len() { return Err(AppError::bad("One of those sources is gone. Choose again.")); }
    sqlx::query("insert into corrections (text, source_ids, report_id, created_by) values ($1, $2, $3, $4)").bind(&text).bind(&c.source_ids).bind(report).bind(me.id).execute(&mut *tx).await?;
    audit_in(tx, me.id, json!({ "text": text, "sources": c.source_ids })).await
}
async fn audit_in(tx: &mut sqlx::PgConnection, me: Uuid, detail: Value) -> Result<()> {
    sqlx::query("insert into audit_log (user_id, action, detail) values ($1, 'correction.added', $2)").bind(me).bind(detail).execute(tx).await?;
    Ok(())
}

pub async fn corrections(State(app): State<App>, _: Admin) -> Result<Json<Vec<Correction>>> {
    Ok(Json(sqlx::query_as(&format!("{CORRECTIONS} order by c.created_at desc")).fetch_all(&app.db).await?))
}
pub async fn add(State(app): State<App>, Admin(me): Admin, Json(b): Json<NewCorrection>) -> Result<Json<Value>> {
    let mut tx = app.db.begin().await?;
    insert(&mut tx, &me, b, None).await?;
    tx.commit().await?;
    Ok(Json(json!({})))
}
#[derive(Deserialize)]
pub struct Change { text: Option<String>, active: Option<bool> }
pub async fn change(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>, Json(b): Json<Change>) -> Result<Json<Value>> {
    let text = b.text.map(|t| clean(&t, CORRECTION, "the correction")).transpose()?;
    if text.as_deref() == Some("") { return Err(AppError::bad("Write what the AI should do.")); }
    let mut tx = app.db.begin().await?;
    let was: Option<bool> = sqlx::query_scalar("select active from corrections where id = $1 for update").bind(id).fetch_optional(&mut *tx).await?;
    let was = was.ok_or_else(|| AppError::not_found("That correction is gone."))?;
    if b.active == Some(true) && !was { room(&mut tx).await?; }
    sqlx::query("update corrections set text = coalesce($2, text), active = coalesce($3, active) where id = $1").bind(id).bind(&text).bind(b.active).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(&app.db, Some(me.id), "correction.changed", json!({ "correction": id, "text": text, "active": b.active })).await;
    Ok(Json(json!({})))
}
pub async fn remove(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let text: Option<String> = sqlx::query_scalar("delete from corrections where id = $1 returning text").bind(id).fetch_optional(&app.db).await?;
    let text = text.ok_or_else(|| AppError::not_found("That correction is gone."))?;
    audit(&app.db, Some(me.id), "correction.removed", json!({ "text": text })).await;
    Ok(Json(json!({})))
}

/// The corrections that fit these sources, as part of the AI's instructions. One about a source the person
/// cannot use is left out, since its words may say something about it.
pub async fn section(app: &App, sources: &[Source]) -> Result<String> {
    let ids: Vec<Uuid> = sources.iter().map(|s| s.id).collect();
    let list: Vec<String> = sqlx::query_scalar("select text from corrections where active and source_ids <@ $1 order by created_at").bind(&ids).fetch_all(&app.db).await?;
    Ok(written(&list))
}
fn written(list: &[String]) -> String {
    if list.is_empty() { return String::new(); }
    let lines: String = list.iter().map(|t| format!("- {}\n", t.split_whitespace().collect::<Vec<_>>().join(" "))).collect();
    format!("\nCorrections from the admin, written after earlier answers were wrong. Whenever a question touches one, follow it, even over notes on tables, how it was done earlier in this chat, or lookups you are given to reuse:\n{lines}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrections_are_told_one_a_line() {
        assert_eq!(written(&[]), "");
        let s = written(&["Revenue means paid orders,\n- after refunds.".into(), "Staff orders do not count.".into()]);
        assert!(s.ends_with("\n- Revenue means paid orders, - after refunds.\n- Staff orders do not count.\n"), "{s}");
    }

    #[test]
    fn a_report_names_each_source_once() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let q = |s: Uuid| Part::Query { id: "q".into(), source: "S".into(), source_id: s, purpose: String::new(), sql: String::new(), columns: vec![], rows: vec![], truncated: false, ms: 0, error: None, running: false, cached: false };
        assert_eq!(sources_of(&[q(a), Part::Text { text: "x".into() }, q(b), q(a)]), vec![a, b]);
    }
}
