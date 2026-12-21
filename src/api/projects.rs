use crate::{App, auth::User, error::{AppError, Result}};
use axum::{Json, extract::{Path, State}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

const MAX: i64 = 100;

#[derive(Serialize, FromRow)]
pub struct Project { id: Uuid, name: String }
pub async fn all(db: &PgPool, user: Uuid) -> Result<Vec<Project>> {
    Ok(sqlx::query_as("select id, name from projects where user_id = $1 order by position, created_at, id").bind(user).fetch_all(db).await?)
}
/// Refuses a project that is not theirs. The lock keeps it from being deleted before the chat is filed.
pub async fn check(db: &mut PgConnection, user: Uuid, project: Option<Uuid>) -> Result<()> {
    let Some(p) = project else { return Ok(()) };
    sqlx::query_scalar::<_, i32>("select 1 from projects where id = $1 and user_id = $2 for key share").bind(p).bind(user).fetch_optional(db).await?.map(|_| ()).ok_or_else(gone)
}
fn gone() -> AppError { AppError::not_found("That project does not exist.") }

#[derive(Deserialize)]
pub struct Name { name: String }
impl Name {
    fn clean(&self) -> Result<String> {
        let n = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if n.is_empty() { return Err(AppError::bad("Enter a project name.")); }
        if n.chars().count() > 60 { return Err(AppError::bad("Keep the project name under 60 characters.")); }
        Ok(n)
    }
}
pub async fn create(State(app): State<App>, u: User, Json(b): Json<Name>) -> Result<Json<Project>> {
    let p = Project { id: Uuid::new_v4(), name: b.clean()? };
    // A new project goes to the top, where it is seen.
    let n = sqlx::query("insert into projects (id, user_id, name, position) select $1, $2, $3, coalesce((select min(position) from projects where user_id = $2), 1) - 1
                         where (select count(*) from projects where user_id = $2) < $4").bind(p.id).bind(u.id).bind(&p.name).bind(MAX).execute(&app.db).await?.rows_affected();
    if n == 0 { Err(AppError::bad("You can have up to 100 projects. Delete one you no longer need.")) } else { Ok(Json(p)) }
}
pub async fn rename(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<Name>) -> Result<Json<Value>> {
    let n = sqlx::query("update projects set name = $3 where id = $1 and user_id = $2").bind(id).bind(u.id).bind(b.clean()?).execute(&app.db).await?.rows_affected();
    if n == 0 { Err(gone()) } else { Ok(Json(json!({}))) }
}
#[derive(Deserialize)]
pub struct Move { before: Option<Uuid> }
/// Puts a project before another one, or last.
pub async fn reorder(State(app): State<App>, u: User, Path(id): Path<Uuid>, Json(b): Json<Move>) -> Result<Json<Value>> {
    let mut tx = app.db.begin().await?;
    let mut ids: Vec<Uuid> = sqlx::query_scalar("select id from projects where user_id = $1 order by position, created_at, id for update").bind(u.id).fetch_all(&mut *tx).await?;
    let from = ids.iter().position(|x| *x == id).ok_or_else(gone)?;
    if b.before != Some(id) {
        ids.remove(from);
        let at = match b.before { Some(x) => ids.iter().position(|p| *p == x).ok_or_else(gone)?, None => ids.len() };
        ids.insert(at, id);
    }
    let places: Vec<i64> = (0..ids.len() as i64).collect();
    sqlx::query("update projects p set position = v.place from unnest($1::uuid[], $2::bigint[]) v(id, place) where p.id = v.id and p.user_id = $3")
        .bind(&ids).bind(&places).bind(u.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({})))
}
pub async fn remove(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let n = sqlx::query("delete from projects where id = $1 and user_id = $2").bind(id).bind(u.id).execute(&app.db).await?.rows_affected();
    if n == 0 { Err(gone()) } else { Ok(Json(json!({}))) }
}
