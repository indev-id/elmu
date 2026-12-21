//! An optional practice database: a small coffee company, kept apart from Elmu's own tables.
use super::{Kind, Target, Tls};
use crate::{App, crypto, error::{AppError, Result}};
use sqlx::{ConnectOptions, Connection, Executor};

const DB: &str = "elmu_sample";
const ROLE: &str = "elmu_sample_reader";

/// Creates the database and a login that can only select from it. Returns how to reach it.
pub async fn create(app: &App) -> Result<(Kind, Target, String)> {
    let fail = |e: sqlx::Error| {
        tracing::error!("sample data: {e}");
        AppError::bad("Elmu’s own database does not let it create the sample company. Connect a database of your own instead.")
    };
    let mut admin = app.db.acquire().await?;
    let password = crypto::token(); // letters, digits, - and _ only
    let has_role: bool = sqlx::query_scalar("select exists (select 1 from pg_roles where rolname = $1)").bind(ROLE).fetch_one(&mut *admin).await?;
    let verb = if has_role { "alter" } else { "create" };
    admin.execute(format!("{verb} role {ROLE} login nosuperuser nocreatedb nocreaterole password '{password}'").as_str()).await.map_err(fail)?;
    let has_db: bool = sqlx::query_scalar("select exists (select 1 from pg_database where datname = $1)").bind(DB).fetch_one(&mut *admin).await?;
    if !has_db { admin.execute(format!("create database {DB}").as_str()).await.map_err(fail)?; }

    let mut c = app.db_options.clone().database(DB).connect().await.map_err(fail)?;
    c.execute(include_str!("sample.sql")).await.map_err(fail)?;
    let _ = c.close().await;
    let o = &app.db_options;
    Ok((Kind::Postgres, Target { host: o.get_host().into(), port: o.get_port(), database: DB.into(), user: ROLE.into(), tls: Tls::Prefer, ..Default::default() }, password))
}
