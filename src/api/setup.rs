use crate::{App, auth::{self, Admin, User}, crypto, error::{AppError, Result}};
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgExecutor;
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub async fn has_admin(db: impl PgExecutor<'_>) -> Result<bool> {
    Ok(sqlx::query_scalar("select exists (select 1 from users where role = 'admin')").fetch_one(db).await?)
}

pub async fn status(State(app): State<App>, user: Result<User>) -> Result<Json<Value>> {
    // Signed out is a normal state here; a broken database is not.
    let user = match user { Ok(u) => Some(u), Err(e) if e.0 == StatusCode::UNAUTHORIZED => None, Err(e) => return Err(e) };
    let (has_admin, space): (bool, Option<Value>) = sqlx::query_as("select exists (select 1 from users where role = 'admin'), (select value from settings where key = 'workspace')").fetch_one(&app.db).await?;
    // The name only, so the sign-in page can say where it leads.
    // Where Elmu's source code is, as its licence asks: from Cargo.toml, so a changed copy points to its own.
    let mut out = json!({ "has_admin": has_admin, "user": user, "workspace": space.as_ref().map(|w| &w["name"]),
        "source": { "url": env!("CARGO_PKG_REPOSITORY"), "version": env!("CARGO_PKG_VERSION") }, "sso": crate::sso::public(&app).await? });
    if user.is_some_and(|u| u.role == "admin") {
        let (done, ai, sources): (bool, Option<String>, i64) = sqlx::query_as(
            "select exists (select 1 from settings where key = 'setup_done'), (select model from ai_providers where is_primary), (select count(*) from sources)")
            .fetch_one(&app.db).await?;
        out["setup"] = json!({ "done": done, "ai": ai, "sources": sources });
    }
    Ok(Json(out))
}

/// What only the server's environment sets, shown under Settings so an admin knows where it comes from.
pub async fn server(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    Ok(Json(json!({ "public_url": app.public_url, "version": env!("CARGO_PKG_VERSION"), "behind_proxy": crate::embed::behind_proxy() })))
}

pub async fn workspace(app: &App) -> Result<Option<Value>> {
    Ok(sqlx::query_scalar("select value from settings where key = 'workspace'").fetch_optional(&app.db).await?)
}

#[derive(Deserialize)]
pub struct Workspace { name: String, #[serde(default)] about: String }

pub async fn set_workspace(State(app): State<App>, Admin(u): Admin, Json(b): Json<Workspace>) -> Result<Json<Value>> {
    let name = b.name.trim();
    if name.is_empty() || name.chars().count() > 80 { return Err(AppError::bad("Enter a workspace name of up to 80 characters.")); }
    let about = b.about.trim();
    if about.chars().count() > 600 { return Err(AppError::bad("Keep the description under 600 characters.")); }
    let v = json!({ "name": name, "about": about });
    sqlx::query("insert into settings (key, value) values ('workspace', $1) on conflict (key) do update set value = excluded.value").bind(&v).execute(&app.db).await?;
    auth::audit(&app.db, Some(u.id), "workspace.changed", v.clone()).await;
    Ok(Json(v))
}

pub async fn get_workspace(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    Ok(Json(workspace(&app).await?.unwrap_or_else(|| json!({ "name": "", "about": "" }))))
}

#[derive(Deserialize)]
pub struct NewAdmin { code: String, name: String, email: String, password: String }

pub async fn create_admin(State(app): State<App>, Json(b): Json<NewAdmin>) -> Result<impl IntoResponse> {
    app.throttle.attempt("setup")?;
    if !bool::from(b.code.trim().as_bytes().ct_eq(app.setup_code.as_bytes())) {
        return Err(AppError::forbidden("That setup link has expired. Copy the newest one from Elmu’s log."));
    }
    let (name, email) = (auth::clean_name(&b.name)?, auth::clean_email(&b.email)?);
    auth::check_password(&b.password)?;
    let hash = crypto::hash_password(b.password).await.map_err(AppError::internal)?;
    let id = Uuid::new_v4();
    let mut tx = app.db.begin().await?;
    // Two people opening the link at once must not both become the first admin.
    sqlx::query("lock table users in exclusive mode").execute(&mut *tx).await?;
    if has_admin(&mut *tx).await? { return Err(AppError::forbidden("Elmu already has an admin. Sign in instead.")); }
    sqlx::query("insert into users (id, email, name, password_hash, role) values ($1, $2, $3, $4, 'admin')")
        .bind(id).bind(&email).bind(name).bind(hash).execute(&mut *tx).await?;
    tx.commit().await?;
    app.throttle.clear("setup");
    auth::audit(&app.db, Some(id), "setup.admin_created", json!({})).await;
    Ok((auth::start_session(&app, id).await?, Json(json!({}))))
}

pub async fn finish(State(app): State<App>, Admin(u): Admin) -> Result<Json<Value>> {
    sqlx::query("insert into settings (key, value) values ('setup_done', 'true') on conflict do nothing").execute(&app.db).await?;
    auth::audit(&app.db, Some(u.id), "setup.finished", json!({})).await;
    Ok(Json(json!({})))
}
