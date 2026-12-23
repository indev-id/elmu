use axum::{Json, http::StatusCode, response::{IntoResponse, Response}};
use serde_json::json;

/// An error that is safe to show to the person who made the request.
#[derive(Debug)]
pub struct AppError(pub StatusCode, pub String);
pub type Result<T> = std::result::Result<T, AppError>;

impl AppError {
    pub fn bad(m: impl Into<String>) -> Self { Self(StatusCode::BAD_REQUEST, m.into()) }
    pub fn not_found(m: impl Into<String>) -> Self { Self(StatusCode::NOT_FOUND, m.into()) }
    pub fn forbidden(m: impl Into<String>) -> Self { Self(StatusCode::FORBIDDEN, m.into()) }
    /// Logs the cause and shows a neutral message.
    pub fn internal(e: impl std::fmt::Display) -> Self {
        tracing::error!("{e}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on the server. The log has the details.".into())
    }
    /// For a row that must be the only one of its kind: says `taken` when someone else added it first.
    pub fn unique(e: sqlx::Error, taken: impl Into<String>) -> Self {
        if e.as_database_error().is_some_and(|d| d.is_unique_violation()) { Self::bad(taken) } else { e.into() }
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self { Self::internal(e) }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response { (self.0, Json(json!({ "error": self.1 }))).into_response() }
}
