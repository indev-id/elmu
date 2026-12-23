use crate::{App, auth::{self, Admin, SessionToken, User}, crypto, embed::ClientIp, error::{AppError, Result}};
use axum::{Json, extract::{Path, State}, http::StatusCode, response::IntoResponse};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

const INVITE_DAYS: i32 = 7;
const RESET_HOURS: i32 = 24;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role { Admin, Member, Viewer }
impl Role { fn as_str(self) -> &'static str { match self { Self::Admin => "admin", Self::Member => "member", Self::Viewer => "viewer" } } }

#[derive(Deserialize)]
pub struct Login { email: String, password: String }

/// Wrong passwords for one account in ten minutes, from everywhere together.
const GUESSES: u32 = 200;

pub async fn login(State(app): State<App>, ClientIp(ip): ClientIp, Json(b): Json<Login>) -> Result<impl IntoResponse> {
    let email = b.email.trim().to_lowercase();
    if email.len() > 254 || b.password.len() > 512 { return Err(AppError::bad("That email and password do not match.")); }
    app.throttle.attempt(&format!("{email}|{ip}"))?;
    app.throttle.within(&format!("{email}|*"), GUESSES)?;
    let found: Option<(Uuid, Option<String>, String)> = sqlx::query_as("select id, password_hash, role from users where email = $1 and not disabled")
        .bind(&email).fetch_optional(&app.db).await?;
    let (id, hash, role) = (found.as_ref().map(|f| f.0), found.as_ref().and_then(|f| f.1.clone()), found.as_ref().map(|f| f.2.clone()));
    if !crypto::verify_password(b.password, hash).await {
        auth::audit(&app.db, id, "login.failed", json!({})).await;
        return Err(AppError(StatusCode::UNAUTHORIZED, "That email and password do not match.".into()));
    }
    let id = id.ok_or_else(|| AppError::internal("verified a missing user"))?;
    app.throttle.clear(&email);
    // Asked only once the password is right, so it says nothing about who has an account.
    if let Some(label) = crate::sso::passwords_for_admins_only(&app).await? && role.as_deref() != Some("admin") {
        return Err(AppError::forbidden(format!("Sign in with {label} instead.")));
    }
    auth::audit(&app.db, Some(id), "login", json!({})).await;
    Ok((auth::start_session(&app, id).await?, Json(json!({}))))
}

pub async fn logout(State(app): State<App>, SessionToken(t): SessionToken) -> Result<impl IntoResponse> {
    Ok((auth::end_session(&app, t).await?, Json(json!({}))))
}

#[derive(Serialize, FromRow)]
struct Person { id: Uuid, email: String, name: String, role: String, disabled: bool, sources: Vec<Uuid>,
    created_at: DateTime<Utc>, last_login_at: Option<DateTime<Utc>>, choose_password: bool, sign_ins: Value, password: bool }
#[derive(Serialize, FromRow)]
struct Invite { id: Uuid, email: String, name: String, role: String, sources: Vec<Uuid>, created_at: DateTime<Utc>, expires_at: DateTime<Utc>, invited_by: Option<String> }

/// Everyone who can sign in, and every invite not yet taken up, expired ones included so they can be sent again.
pub async fn list(State(app): State<App>, _: Admin) -> Result<Json<Value>> {
    let people: Vec<Person> = sqlx::query_as(
        "select u.id, u.email, u.name, u.role, u.disabled, array(select source_id from source_grants g where g.user_id = u.id) as sources,
                u.created_at, u.last_login_at, u.choose_password, u.password_hash is not null as password,
                coalesce((select jsonb_agg(jsonb_build_object('kind', l.kind, 'email', l.email, 'created_at', l.created_at, 'last_used_at', l.last_used_at) order by l.created_at)
                  from sign_in_links l where l.user_id = u.id), '[]'::jsonb) as sign_ins
           from users u order by u.created_at")
        .fetch_all(&app.db).await?;
    let invites: Vec<Invite> = sqlx::query_as(
        "select i.id, i.email, i.name, i.role, array(select s.id from sources s where s.id = any(i.source_ids)) as sources, i.created_at, i.expires_at, b.name as invited_by
         from invites i left join users b on b.id = i.invited_by where i.accepted_at is null order by i.created_at desc")
        .fetch_all(&app.db).await?;
    Ok(Json(json!({ "people": people, "invites": invites, "invite_days": INVITE_DAYS })))
}

/// A name to start from: ayu.putri+work@example.com becomes “Ayu Putri”. The person can change it when they join.
pub fn name_from_email(email: &str) -> String {
    let local = email.split('@').next().unwrap_or_default();
    let local = local.split('+').next().unwrap_or_default();
    let words: Vec<String> = local.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect()).unwrap_or_default()
    }).collect();
    let name = words.join(" ");
    if name.is_empty() { local.chars().take(80).collect() } else { name.chars().take(80).collect() }
}

#[derive(Deserialize)]
pub struct PersonChange { name: Option<String>, role: Option<Role>, disabled: Option<bool>, sources: Option<Vec<Uuid>> }

pub async fn update(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>, Json(b): Json<PersonChange>) -> Result<Json<Value>> {
    let name = b.name.as_deref().map(auth::clean_name).transpose()?;
    if id == me.id && b.disabled == Some(true) { return Err(AppError::bad("You cannot turn yourself off.")); }
    let mut tx = app.db.begin().await?;
    // Serialises changes, so two admins cannot demote each other at the same moment.
    sqlx::query("lock table users in exclusive mode").execute(&mut *tx).await?;
    let role = b.role.map(Role::as_str);
    let n = sqlx::query("update users set role = coalesce($2, role), disabled = coalesce($3, disabled), name = coalesce($4, name) where id = $1")
        .bind(id).bind(role).bind(b.disabled).bind(&name).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(AppError::not_found("That person no longer exists.")); }
    let admins: i64 = sqlx::query_scalar("select count(*) from users where role = 'admin' and not disabled").fetch_one(&mut *tx).await?;
    if admins == 0 { return Err(AppError::bad("Elmu needs at least one active admin.")); }
    if let Some(s) = &b.sources {
        sqlx::query("delete from source_grants where user_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("insert into source_grants (source_id, user_id) select s.id, $1 from sources s where s.id = any($2)").bind(id).bind(s).execute(&mut *tx).await?;
    }
    if b.disabled == Some(true) { sqlx::query("delete from sessions where user_id = $1").bind(id).execute(&mut *tx).await?; }
    tx.commit().await?;
    auth::audit(&app.db, Some(me.id), "person.changed", json!({ "person": id, "role": role, "disabled": b.disabled, "sources": b.sources, "renamed": name.is_some() })).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct NewInvites { emails: String, role: Role, #[serde(default)] sources: Vec<Uuid> }

fn emails(s: &str) -> Result<Vec<String>> {
    let mut emails = s.split([',', ';', ' ', '\n', '\t']).filter(|e| !e.trim().is_empty()).map(auth::clean_email).collect::<Result<Vec<_>>>()?;
    emails.sort();
    emails.dedup();
    if emails.is_empty() { return Err(AppError::bad("Enter at least one email address.")); }
    if emails.len() > 100 { return Err(AppError::bad("Invite up to 100 people at a time.")); }
    Ok(emails)
}
/// Admins use every source, and viewers ask nothing, so only members keep a list.
fn granted(role: Role, sources: Vec<Uuid>) -> Vec<Uuid> { if matches!(role, Role::Member) { sources } else { vec![] } }
// After the #, so the token never reaches a proxy's log.
fn invite_link(app: &App, token: &str) -> String { format!("{}/invite#{token}", app.public_url) }

/// Returns one link per person. The link is shown once: only its hash is kept.
pub async fn invite(State(app): State<App>, Admin(me): Admin, Json(b): Json<NewInvites>) -> Result<Json<Value>> {
    let emails = emails(&b.emails)?;
    let sources = granted(b.role, b.sources);
    let mut tx = app.db.begin().await?;
    let taken: Vec<String> = sqlx::query_scalar("select email from users where email = any($1)").bind(&emails).fetch_all(&mut *tx).await?;
    if !taken.is_empty() { return Err(AppError::bad(format!("Already here: {}.", taken.join(", ")))); }
    let mut links = vec![];
    for email in &emails {
        let token = crypto::token();
        // A new invite replaces the old link.
        sqlx::query("delete from invites where email = $1 and accepted_at is null").bind(email).execute(&mut *tx).await?;
        sqlx::query("insert into invites (id, email, name, role, source_ids, token_hash, invited_by, expires_at)
                     values ($1, $2, $3, $4, array(select id from sources where id = any($5)), $6, $7, now() + make_interval(days => $8))")
            .bind(Uuid::new_v4()).bind(email).bind(name_from_email(email)).bind(b.role.as_str()).bind(&sources).bind(crypto::digest(&token)).bind(me.id).bind(INVITE_DAYS)
            .execute(&mut *tx).await?;
        links.push(json!({ "email": email, "name": name_from_email(email), "link": invite_link(&app, &token) }));
    }
    tx.commit().await?;
    auth::audit(&app.db, Some(me.id), "people.invited", json!({ "emails": emails, "role": b.role.as_str(), "sources": sources })).await;
    Ok(Json(json!({ "links": links, "days": INVITE_DAYS })))
}

/// A fresh link for an invite, pending or expired. The old link stops working.
pub async fn resend(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let token = crypto::token();
    let joined: Option<String> = sqlx::query_scalar("select u.email from invites i join users u on u.email = i.email where i.id = $1").bind(id).fetch_optional(&app.db).await?;
    if let Some(email) = joined { return Err(AppError::bad(format!("Already here: {email}. Cancel this invite."))); }
    let email: String = sqlx::query_scalar("update invites set token_hash = $2, expires_at = now() + make_interval(days => $3), created_at = now(), invited_by = $4
                                            where id = $1 and accepted_at is null returning email")
        .bind(id).bind(crypto::digest(&token)).bind(INVITE_DAYS).bind(me.id).fetch_optional(&app.db).await?
        .ok_or_else(|| AppError::not_found("That invite was taken up or cancelled."))?;
    auth::audit(&app.db, Some(me.id), "invite.resent", json!({ "invite": id, "email": email })).await;
    Ok(Json(json!({ "email": email, "link": invite_link(&app, &token), "days": INVITE_DAYS })))
}

#[derive(Deserialize)]
pub struct InviteChange { role: Option<Role>, sources: Option<Vec<Uuid>> }
/// Changes what someone gets before they join.
pub async fn edit_invite(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>, Json(b): Json<InviteChange>) -> Result<Json<Value>> {
    let mut tx = app.db.begin().await?;
    let old: String = sqlx::query_scalar("select role from invites where id = $1 and accepted_at is null for update").bind(id).fetch_optional(&mut *tx).await?
        .ok_or_else(|| AppError::not_found("That invite was taken up or cancelled."))?;
    let role = b.role.unwrap_or(match old.as_str() { "admin" => Role::Admin, "viewer" => Role::Viewer, _ => Role::Member });
    let sources = b.sources.map(|s| granted(role, s));
    sqlx::query("update invites set role = $2, source_ids = case when $3::uuid[] is null then (case when $2 = 'member' then source_ids else '{}' end)
                 else array(select id from sources where id = any($3)) end where id = $1")
        .bind(id).bind(role.as_str()).bind(&sources).execute(&mut *tx).await?;
    tx.commit().await?;
    auth::audit(&app.db, Some(me.id), "invite.changed", json!({ "invite": id, "role": role.as_str(), "sources": sources })).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct NewPerson { email: String, name: Option<String>, role: Role, #[serde(default)] sources: Vec<Uuid>, password: String }
/// Makes an account at once with a password the admin chose. The person is asked to choose their own after signing in.
pub async fn create(State(app): State<App>, Admin(me): Admin, Json(b): Json<NewPerson>) -> Result<Json<Value>> {
    let email = auth::clean_email(&b.email)?;
    let name = match b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) { Some(n) => auth::clean_name(n)?, None => name_from_email(&email) };
    auth::check_password(&b.password)?;
    let hash = crypto::hash_password(b.password).await.map_err(AppError::internal)?;
    let sources = granted(b.role, b.sources);
    let id = Uuid::new_v4();
    let mut tx = app.db.begin().await?;
    let taken: bool = sqlx::query_scalar("select exists (select 1 from users where email = $1)").bind(&email).fetch_one(&mut *tx).await?;
    if taken { return Err(AppError::bad(format!("Already here: {email}."))); }
    sqlx::query("insert into users (id, email, name, password_hash, role, choose_password) values ($1, $2, $3, $4, $5, true)")
        .bind(id).bind(&email).bind(&name).bind(hash).bind(b.role.as_str()).execute(&mut *tx).await.map_err(|e| AppError::unique(e, format!("Already here: {email}.")))?;
    sqlx::query("insert into source_grants (source_id, user_id) select s.id, $1 from sources s where s.id = any($2)").bind(id).bind(&sources).execute(&mut *tx).await?;
    sqlx::query("delete from invites where email = $1 and accepted_at is null").bind(&email).execute(&mut *tx).await?;
    tx.commit().await?;
    auth::audit(&app.db, Some(me.id), "person.created", json!({ "person": id, "role": b.role.as_str(), "sources": sources })).await;
    Ok(Json(json!({ "id": id, "email": email, "name": name, "sign_in": app.public_url })))
}

#[derive(Deserialize)]
pub struct SetPassword { password: String }
/// An admin sets someone else's password. They are signed out everywhere and asked to choose their own next time.
pub async fn set_password(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>, Json(b): Json<SetPassword>) -> Result<Json<Value>> {
    if id == me.id { return Err(AppError::bad("Change your own password from your account instead.")); }
    auth::check_password(&b.password)?;
    let hash = crypto::hash_password(b.password).await.map_err(AppError::internal)?;
    let mut tx = app.db.begin().await?;
    let email: String = sqlx::query_scalar("update users set password_hash = $2, choose_password = true where id = $1 and not disabled returning email")
        .bind(id).bind(hash).fetch_optional(&mut *tx).await?.ok_or_else(|| AppError::not_found("That person is turned off or no longer exists."))?;
    sqlx::query("delete from sessions where user_id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("delete from password_resets where user_id = $1").bind(id).execute(&mut *tx).await?;
    end_app_keys(&mut tx, id).await?;
    tx.commit().await?;
    app.throttle.clear(&email);
    auth::audit(&app.db, Some(me.id), "person.password_set", json!({ "person": id })).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct MyPassword { current: String, password: String }
/// Anyone changes their own password with the one they have now. Their other sessions end; this one stays.
pub async fn my_password(State(app): State<App>, u: User, SessionToken(t): SessionToken, Json(b): Json<MyPassword>) -> Result<Json<Value>> {
    auth::check_password(&b.password)?;
    if b.current.len() > 512 { return Err(AppError::bad("That is not your current password.")); }
    app.throttle.attempt(&format!("{}|own", u.email))?;
    let hash: Option<String> = sqlx::query_scalar::<_, Option<String>>("select password_hash from users where id = $1").bind(u.id).fetch_optional(&app.db).await?.flatten();
    if !crypto::verify_password(b.current, hash).await {
        auth::audit(&app.db, Some(u.id), "password.change_failed", json!({})).await;
        return Err(AppError::bad("That is not your current password."));
    }
    app.throttle.clear(&u.email);
    let new = crypto::hash_password(b.password).await.map_err(AppError::internal)?;
    let mut tx = app.db.begin().await?;
    sqlx::query("update users set password_hash = $2, choose_password = false where id = $1").bind(u.id).bind(new).execute(&mut *tx).await?;
    sqlx::query("delete from sessions where user_id = $1 and token_hash <> $2").bind(u.id).bind(t.as_deref().map(crypto::digest).unwrap_or_default()).execute(&mut *tx).await?;
    sqlx::query("delete from password_resets where user_id = $1").bind(u.id).execute(&mut *tx).await?;
    tx.commit().await?;
    auth::audit(&app.db, Some(u.id), "password.changed", json!({})).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct MyName { name: String }
pub async fn my_name(State(app): State<App>, u: User, Json(b): Json<MyName>) -> Result<Json<Value>> {
    let name = auth::clean_name(&b.name)?;
    sqlx::query("update users set name = $2 where id = $1").bind(u.id).bind(&name).execute(&app.db).await?;
    Ok(Json(json!({ "name": name })))
}

pub async fn revoke(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    sqlx::query("delete from invites where id = $1 and accepted_at is null").bind(id).execute(&app.db).await?;
    auth::audit(&app.db, Some(me.id), "invite.revoked", json!({ "invite": id })).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Token { token: String }
const STALE: &str = "This invite has expired or was already used. Ask for a new one.";

pub async fn open_invite(State(app): State<App>, Json(b): Json<Token>) -> Result<Json<Value>> {
    let found: Option<(String, String, String)> = sqlx::query_as("select email, name, role from invites where token_hash = $1 and accepted_at is null and expires_at > now()")
        .bind(crypto::digest(&b.token)).fetch_optional(&app.db).await?;
    let (email, name, role) = found.ok_or_else(|| AppError::not_found(STALE))?;
    Ok(Json(json!({ "email": email, "name": name, "role": role })))
}

#[derive(Deserialize)]
pub struct Accept { token: String, name: String, password: String }

pub async fn accept(State(app): State<App>, Json(b): Json<Accept>) -> Result<impl IntoResponse> {
    let name = auth::clean_name(&b.name)?;
    auth::check_password(&b.password)?;
    let token = crypto::digest(&b.token);
    let open: Option<String> = sqlx::query_scalar("select role from invites where token_hash = $1 and accepted_at is null and expires_at > now()")
        .bind(&token).fetch_optional(&app.db).await?;
    let role = open.ok_or_else(|| AppError::not_found(STALE))?;
    if let Some(label) = crate::sso::passwords_for_admins_only(&app).await? && role != "admin" {
        return Err(AppError::bad(format!("Join with {label} instead.")));
    }
    let hash = crypto::hash_password(b.password).await.map_err(AppError::internal)?;
    let id = Uuid::new_v4();
    let mut tx = app.db.begin().await?;
    let (email, role, sources): (String, String, Vec<Uuid>) = sqlx::query_as(
        "update invites set accepted_at = now() where token_hash = $1 and accepted_at is null and expires_at > now() returning email, role, source_ids")
        .bind(&token).fetch_optional(&mut *tx).await?.ok_or_else(|| AppError::not_found(STALE))?;
    sqlx::query("insert into users (id, email, name, password_hash, role) values ($1, $2, $3, $4, $5)")
        .bind(id).bind(email).bind(name).bind(hash).bind(role).execute(&mut *tx).await.map_err(|e| AppError::unique(e, "You already have an account here. Sign in instead."))?;
    // Sources removed since the invite was made are left out.
    sqlx::query("insert into source_grants (source_id, user_id) select s.id, $1 from sources s where s.id = any($2)").bind(id).bind(&sources).execute(&mut *tx).await?;
    tx.commit().await?;
    auth::audit(&app.db, Some(id), "invite.accepted", json!({})).await;
    Ok((auth::start_session(&app, id).await?, Json(json!({}))))
}

/// A one-time link to choose a new password. It replaces any older link for the same person.
pub async fn make_reset(db: &PgPool, public_url: &str, user: Uuid, by: Option<Uuid>) -> Result<String> {
    let token = crypto::token();
    let mut tx = db.begin().await?;
    sqlx::query("delete from password_resets where user_id = $1").bind(user).execute(&mut *tx).await?;
    sqlx::query("insert into password_resets (token_hash, user_id, created_by, expires_at) values ($1, $2, $3, now() + make_interval(hours => $4))")
        .bind(crypto::digest(&token)).bind(user).bind(by).bind(RESET_HOURS).execute(&mut *tx).await?;
    tx.commit().await?;
    // After the #, so the token never reaches a proxy's log.
    Ok(format!("{public_url}/reset#{token}"))
}

pub async fn reset_link(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let active: bool = sqlx::query_scalar("select exists (select 1 from users where id = $1 and not disabled)").bind(id).fetch_one(&app.db).await?;
    if !active { return Err(AppError::not_found("That person is turned off or no longer exists.")); }
    let link = make_reset(&app.db, &app.public_url, id, Some(me.id)).await?;
    auth::audit(&app.db, Some(me.id), "person.reset_link", json!({ "person": id })).await;
    Ok(Json(json!({ "link": link, "hours": RESET_HOURS })))
}

const STALE_RESET: &str = "This reset link has expired or was already used. Ask an admin for a new one.";

pub async fn open_reset(State(app): State<App>, Json(b): Json<Token>) -> Result<Json<Value>> {
    let email: Option<String> = sqlx::query_scalar("select u.email from password_resets r join users u on u.id = r.user_id
        where r.token_hash = $1 and r.used_at is null and r.expires_at > now() and not u.disabled")
        .bind(crypto::digest(&b.token)).fetch_optional(&app.db).await?;
    Ok(Json(json!({ "email": email.ok_or_else(|| AppError::not_found(STALE_RESET))? })))
}

#[derive(Deserialize)]
pub struct NewPassword { token: String, password: String }

/// Sets the new password, signs the person out everywhere else and signs them in here.
pub async fn reset(State(app): State<App>, Json(b): Json<NewPassword>) -> Result<impl IntoResponse> {
    auth::check_password(&b.password)?;
    // Looked at first: hashing is slow, so a made-up link must not cause any.
    let role: Option<String> = sqlx::query_scalar("select u.role from password_resets r join users u on u.id = r.user_id
        where r.token_hash = $1 and r.used_at is null and r.expires_at > now() and not u.disabled").bind(crypto::digest(&b.token)).fetch_optional(&app.db).await?;
    let role = role.ok_or_else(|| AppError::not_found(STALE_RESET))?;
    if let Some(label) = crate::sso::passwords_for_admins_only(&app).await? && role != "admin" {
        return Err(AppError::forbidden(format!("Sign in with {label} instead.")));
    }
    let hash = crypto::hash_password(b.password).await.map_err(AppError::internal)?;
    let mut tx = app.db.begin().await?;
    let user: Uuid = sqlx::query_scalar("update password_resets set used_at = now() where token_hash = $1 and used_at is null and expires_at > now() returning user_id")
        .bind(crypto::digest(&b.token)).fetch_optional(&mut *tx).await?.ok_or_else(|| AppError::not_found(STALE_RESET))?;
    let n = sqlx::query("update users set password_hash = $2, choose_password = false where id = $1 and not disabled").bind(user).bind(hash).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(AppError::not_found(STALE_RESET)); }
    sqlx::query("delete from sessions where user_id = $1").bind(user).execute(&mut *tx).await?;
    end_app_keys(&mut tx, user).await?;
    tx.commit().await?;
    app.throttle.clear(&sqlx::query_scalar::<_, String>("select email from users where id = $1").bind(user).fetch_one(&app.db).await?);
    auth::audit(&app.db, Some(user), "password.reset", json!({})).await;
    Ok((auth::start_session(&app, user).await?, Json(json!({}))))
}

/// Ends what the person's AI apps sign in with, so whoever connected one with a stolen session is out as well.
/// The apps stay listed; each asks to be connected again.
async fn end_app_keys(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, user: Uuid) -> Result<()> {
    sqlx::query("delete from oauth_tokens where connection_id in (select id from app_connections where user_id = $1)").bind(user).execute(&mut **tx).await?;
    sqlx::query("delete from oauth_codes where user_id = $1").bind(user).execute(&mut **tx).await?;
    Ok(())
}

/// Admins may use every source; everyone else needs a grant.
pub async fn may_use(app: &App, u: &User, source: Uuid) -> Result<()> {
    if u.role == "admin" { return Ok(()); }
    let ok: bool = sqlx::query_scalar("select exists (select 1 from source_grants where source_id = $1 and user_id = $2)").bind(source).bind(u.id).fetch_one(&app.db).await?;
    // The same answer as a source that does not exist.
    if ok { Ok(()) } else { Err(AppError::not_found("That source does not exist.")) }
}

/// Signs the person out on every device and out of their AI apps. They can sign in again.
pub async fn sign_out(State(app): State<App>, Admin(me): Admin, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    if id == me.id { return Err(AppError::bad("Sign yourself out from your account menu.")); }
    let mut tx = app.db.begin().await?;
    let n = sqlx::query("delete from sessions where user_id = $1").bind(id).execute(&mut *tx).await?.rows_affected();
    end_app_keys(&mut tx, id).await?;
    tx.commit().await?;
    auth::audit(&app.db, Some(me.id), "person.signed_out", json!({ "person": id, "sessions": n })).await;
    Ok(Json(json!({ "sessions": n })))
}

/// Unlinks the person's account at a provider and signs them out. Signing in with the provider again
/// links whichever account they use, if its email matches theirs.
pub async fn unlink(State(app): State<App>, Admin(me): Admin, Path((id, kind)): Path<(Uuid, String)>) -> Result<Json<Value>> {
    let mut tx = app.db.begin().await?;
    let n = sqlx::query("delete from sign_in_links where user_id = $1 and kind = $2").bind(id).bind(&kind).execute(&mut *tx).await?.rows_affected();
    if n == 0 { return Err(AppError::not_found("That sign-in is no longer linked.")); }
    if id != me.id { sqlx::query("delete from sessions where user_id = $1").bind(id).execute(&mut *tx).await?; }
    tx.commit().await?;
    auth::audit(&app.db, Some(me.id), "person.sign_in_removed", json!({ "person": id, "provider": kind })).await;
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_email() {
        assert_eq!(name_from_email("ayu.putri@example.com"), "Ayu Putri");
        assert_eq!(name_from_email("bima_santoso+work@example.com"), "Bima Santoso");
        assert_eq!(name_from_email("j-doe99@example.com"), "J Doe");
        assert_eq!(name_from_email("RINA@example.com"), "Rina");
        assert_eq!(name_from_email("12345@example.com"), "12345");
    }

    #[test]
    fn only_members_keep_a_source_list() {
        let s = vec![Uuid::new_v4()];
        assert_eq!(granted(Role::Member, s.clone()), s);
        assert!(granted(Role::Admin, s.clone()).is_empty());
        assert!(granted(Role::Viewer, s).is_empty());
    }
}
