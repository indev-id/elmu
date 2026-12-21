//! The saved AI models. One of them is primary and answers every question.
use crate::{App, ai::{Kind, Models, Provider}, auth::{Admin, audit}, error::{AppError, Result}, llm};
use axum::{Json, extract::{Path, State}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

const MAX_ENGINES: i64 = 30;

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort { Low, #[default] Medium, High, Max }
impl Effort {
    fn as_str(self) -> &'static str { match self { Self::Low => "low", Self::Medium => "medium", Self::High => "high", Self::Max => "max" } }
}

/// A saved model with its key, ready to use. `effort` is `None` once the model has refused it.
pub struct Engine { pub id: Uuid, pub provider: Provider, pub model: String, pub effort: Option<String>, pub quick_model: Option<String> }

type Row = (Uuid, String, String, String, Option<Vec<u8>>, String, Option<bool>, Option<String>);
/// Opens one engine, or the primary one.
pub async fn open(app: &App, id: Option<Uuid>) -> Result<Option<Engine>> {
    let row: Option<Row> = sqlx::query_as("select id, kind, base_url, model, secret, effort, effort_ok, quick_model from ai_providers where case when $1::uuid is null then is_primary else id = $1 end")
        .bind(id).fetch_optional(&app.db).await?;
    let Some((id, kind, base_url, model, secret, effort, ok, quick_model)) = row else { return Ok(None) };
    let key = secret.map(|s| app.vault.open(&format!("ai:{id}"), &s)).transpose().map_err(AppError::internal)?;
    Ok(Some(Engine { id, provider: Provider { kind: Kind::parse(&kind)?, base_url, key }, model, effort: (ok != Some(false)).then_some(effort), quick_model }))
}
fn gone() -> AppError { AppError::not_found("That AI provider is no longer saved.") }

impl Engine {
    /// The model for small jobs, such as drafting notes: the smaller one if an admin picked it, else the main one.
    pub fn quick(&self) -> &str { self.quick_model.as_deref().filter(|m| !m.is_empty()).unwrap_or(&self.model) }
}

/// Remembers that a model runs at its own effort, unless the setting was changed meanwhile.
pub async fn refused(app: &App, id: Uuid, effort: &str) {
    if let Err(e) = sqlx::query("update ai_providers set effort_ok = false where id = $1 and effort = $2").bind(id).bind(effort).execute(&app.db).await { tracing::error!("effort: {e}"); }
}

#[derive(Serialize, sqlx::FromRow)]
struct Saved { id: Uuid, kind: String, base_url: String, model: String, effort: String, effort_ok: Option<bool>, is_primary: bool, has_key: bool, quick_model: Option<String> }

pub async fn list(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    let engines: Vec<Saved> = sqlx::query_as("select id, kind, base_url, model, effort, effort_ok, is_primary, secret is not null has_key, quick_model from ai_providers order by created_at, id").fetch_all(&app.db).await?;
    Ok(Json(json!({ "engines": engines, "rules": super::airules::load(&app).await?, "web": crate::search::shown(&app).await? })))
}

#[derive(Deserialize)]
pub struct Input { kind: Kind, base_url: Option<String>, key: Option<String>, model: Option<String>, #[serde(default)] effort: Effort, #[serde(default)] primary: bool }
impl Input {
    fn provider(&self) -> Result<Provider> { Provider::new(self.kind, self.base_url.as_deref(), self.key.as_deref()) }
}
fn clean_model(m: Option<&str>) -> Result<&str> {
    m.map(str::trim).filter(|m| !m.is_empty() && m.len() <= 200).ok_or_else(|| AppError::bad("Choose a model."))
}

pub async fn models(State(app): State<App>, _: Admin, Json(b): Json<Input>) -> Result<Json<Models>> {
    Ok(Json(b.provider()?.models(&app.http).await?))
}
/// The same list for a saved provider, so its key does not have to be pasted again.
pub async fn its_models(State(app): State<App>, _: Admin, Path(id): Path<Uuid>) -> Result<Json<Models>> {
    Ok(Json(open(&app, Some(id)).await?.ok_or_else(gone)?.provider.models(&app.http).await?))
}

/// Saves a model only after it has answered a test message. Adding the same one again updates it.
pub async fn add(State(app): State<App>, Admin(u): Admin, Json(b): Json<Input>) -> Result<Json<Value>> {
    let p = b.provider()?;
    let model = clean_model(b.model.as_deref())?;
    let ok = llm::check(&app.http, &p, model, b.effort.as_str()).await?;
    let mut tx = app.db.begin().await?;
    sqlx::query("lock table ai_providers in share row exclusive mode").execute(&mut *tx).await?;
    let (n, any, same): (i64, bool, Option<Uuid>) = sqlx::query_as("select count(*), coalesce(bool_or(is_primary), false), (array_agg(id order by created_at) filter (where kind = $1 and base_url = $2 and model = $3))[1] from ai_providers")
        .bind(p.kind.as_str()).bind(&p.base_url).bind(model).fetch_one(&mut *tx).await?;
    if same.is_none() && n >= MAX_ENGINES { return Err(AppError::bad("That is the most Elmu can save. Remove one you no longer use.")); }
    let id = same.unwrap_or_else(Uuid::new_v4);
    let secret = p.key.as_ref().map(|k| app.vault.seal(&format!("ai:{id}"), k));
    sqlx::query("insert into ai_providers (id, kind, base_url, model, secret, effort, effort_ok) values ($1, $2, $3, $4, $5, $6, $7)
            on conflict (id) do update set secret = excluded.secret, effort = excluded.effort, effort_ok = excluded.effort_ok")
        .bind(id).bind(p.kind.as_str()).bind(&p.base_url).bind(model).bind(secret).bind(b.effort.as_str()).bind(ok).execute(&mut *tx).await?;
    let primary = b.primary || !any;
    if primary { promote(&mut tx, id).await?; }
    tx.commit().await?;
    audit(&app.db, Some(u.id), "ai.saved", json!({ "id": id, "kind": p.kind, "model": model, "effort": b.effort, "primary": primary })).await;
    Ok(Json(json!({ "id": id })))
}

async fn promote(tx: &mut PgConnection, id: Uuid) -> Result<()> {
    sqlx::query("update ai_providers set is_primary = false where is_primary and id <> $1").bind(id).execute(&mut *tx).await?;
    if sqlx::query("update ai_providers set is_primary = true where id = $1").bind(id).execute(tx).await?.rows_affected() == 0 { return Err(gone()); }
    Ok(())
}

#[derive(Deserialize)]
pub struct Change { model: Option<String>, effort: Option<Effort>, key: Option<String>, /** Empty clears it. */ quick_model: Option<String> }
/// Tries the new settings before keeping them.
pub async fn change(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>, Json(b): Json<Change>) -> Result<Json<Value>> {
    let was = open(&app, Some(id)).await?.ok_or_else(gone)?;
    let effort: String = match b.effort { Some(e) => e.as_str().into(), None => sqlx::query_scalar("select effort from ai_providers where id = $1").bind(id).fetch_optional(&app.db).await?.ok_or_else(gone)? };
    let model = match &b.model { Some(m) => clean_model(Some(m))?, None => &was.model };
    let new_key = b.key.as_deref().map(str::trim).filter(|k| !k.is_empty());
    let p = Provider::new(was.provider.kind, Some(&was.provider.base_url), new_key.or(was.provider.key.as_deref()))?;
    let ok = llm::check(&app.http, &p, model, &effort).await?;
    // A model for small jobs is tested too, at the low effort those jobs use.
    let quick = match b.quick_model.as_deref().map(str::trim) {
        Some("") => Some(None),
        Some(m) => { let m = clean_model(Some(m))?; if m != model { llm::check(&app.http, &p, m, "low").await?; } Some(Some(m.to_string())) }
        None => None,
    };
    let secret = new_key.map(|k| app.vault.seal(&format!("ai:{id}"), k));
    if let Some(q) = &quick { sqlx::query("update ai_providers set quick_model = $2 where id = $1").bind(id).bind(q).execute(&app.db).await?; }
    let n = sqlx::query("update ai_providers set model = $2, effort = $3, effort_ok = $4, secret = coalesce($5, secret) where id = $1")
        .bind(id).bind(model).bind(&effort).bind(ok).bind(secret).execute(&app.db).await?.rows_affected();
    if n == 0 { return Err(gone()); }
    audit(&app.db, Some(u.id), "ai.changed", json!({ "id": id, "model": model, "effort": effort, "new_key": new_key.is_some(), "quick_model": quick })).await;
    Ok(Json(json!({})))
}

pub async fn make_primary(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let mut tx = app.db.begin().await?;
    sqlx::query("lock table ai_providers in share row exclusive mode").execute(&mut *tx).await?;
    promote(&mut tx, id).await?;
    tx.commit().await?;
    audit(&app.db, Some(u.id), "ai.primary", json!({ "id": id })).await;
    Ok(Json(json!({})))
}

/// The primary one can go only when it is the last, so questions never move to another provider unasked.
pub async fn remove(State(app): State<App>, Admin(u): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let mut tx = app.db.begin().await?;
    sqlx::query("lock table ai_providers in share row exclusive mode").execute(&mut *tx).await?;
    let (primary, others): (Option<bool>, bool) = sqlx::query_as("select bool_or(is_primary) filter (where id = $1), coalesce(bool_or(id <> $1), false) from ai_providers").bind(id).fetch_one(&mut *tx).await?;
    if primary.ok_or_else(gone)? && others { return Err(AppError::bad("This one is primary. Make another one primary first.")); }
    sqlx::query("delete from ai_providers where id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(&app.db, Some(u.id), "ai.removed", json!({ "id": id })).await;
    Ok(Json(json!({})))
}
