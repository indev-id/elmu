//! Uploading a file for the next question, and showing an attached image again.
use crate::{App, auth::User, error::{AppError, Result}, files::{self, Upload}};
use axum::{Json, body::Bytes, extract::{Path, State}, http::{HeaderMap, HeaderValue, header}, response::IntoResponse};
use serde_json::{Value, json};
use uuid::Uuid;

/// Files never attached to a question are cleared out after a day.
pub const UNUSED_HOURS: i32 = 24;

pub async fn upload(State(app): State<App>, u: User, headers: HeaderMap, body: Bytes) -> Result<Json<Value>> {
    if u.role == "viewer" { return Err(AppError::forbidden("Viewers cannot ask questions.")); }
    let raw = headers.get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or("file");
    let name: String = unescape(raw).chars().filter(|c| !c.is_control()).take(160).collect::<String>().trim().to_string();
    let name = if name.is_empty() { "file".to_string() } else { name };
    let size = body.len() as i32;
    let read = { let (n, b) = (name.clone(), body.clone()); tokio::task::spawn_blocking(move || files::read(&n, &b)).await.map_err(AppError::internal)? };
    let id = Uuid::new_v4();
    let out = match read.map_err(AppError::bad)? {
        Upload::Image { mime } => {
            sqlx::query("insert into uploads (id, user_id, name, mime, size, kind, data) values ($1, $2, $3, $4, $5, 'image', $6)")
                .bind(id).bind(u.id).bind(&name).bind(mime).bind(size).bind(body.as_ref()).execute(&app.db).await?;
            json!({ "id": id, "name": name, "mime": mime, "size": size, "kind": "image" })
        }
        Upload::Document { text, cut } => {
            let text = text.replace('\0', "");
            sqlx::query("insert into uploads (id, user_id, name, mime, size, kind, text) values ($1, $2, $3, 'text/plain', $4, 'document', $5)")
                .bind(id).bind(u.id).bind(&name).bind(size).bind(&text).execute(&app.db).await?;
            json!({ "id": id, "name": name, "mime": "text/plain", "size": size, "kind": "document", "cut": cut })
        }
    };
    let _ = sqlx::query("delete from uploads where chat_id is null and created_at < now() - make_interval(hours => $1)").bind(UNUSED_HOURS).execute(&app.db).await;
    Ok(Json(out))
}

/// Only images are sent back, and only to the person who sent them.
pub async fn show(State(app): State<App>, u: User, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    let (mime, data): (String, Vec<u8>) = sqlx::query_as("select mime, data from uploads where id = $1 and user_id = $2 and kind = 'image' and data is not null")
        .bind(id).bind(u.id).fetch_optional(&app.db).await?.ok_or_else(|| AppError::not_found("That file is gone."))?;
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).map_err(AppError::internal)?);
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=604800, immutable"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("inline"));
    Ok((h, data))
}

/// The browser sends the name percent-encoded, as headers are ASCII.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..(i + 3).min(b.len())]).unwrap_or(""), 16) {
            out.push(v);
            i += 3;
        } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_come_back_whole() {
        assert_eq!(super::unescape("Q3%20plan%20%E2%80%94%20final.pdf"), "Q3 plan — final.pdf");
        assert_eq!(super::unescape("100%.txt"), "100%.txt");
    }
}
