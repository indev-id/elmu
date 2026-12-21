//! Tidies up once an hour, so nothing grows without end: old activity and usage records, ended sign-ins,
//! links and keys that have run out, files nobody used, and idle connections to data sources.
use crate::App;
use std::time::Duration;

/// How long records are kept, in days. Both can be changed with an environment variable.
pub struct Keep { pub activity_days: i32, pub usage_days: i32 }
impl Keep {
    pub fn from_env() -> Self {
        let days = |k: &str, d: i32| std::env::var(k).ok().and_then(|v| v.trim().parse::<i32>().ok()).filter(|n| *n > 0).unwrap_or(d);
        Self { activity_days: days("ELMU_KEEP_ACTIVITY_DAYS", 180), usage_days: days("ELMU_KEEP_USAGE_DAYS", 400) }
    }
}

const EVERY: Duration = Duration::from_secs(3600);

pub fn start(app: App, keep: Keep) {
    tokio::spawn(async move {
        crate::docs::reset(&app).await;
        // Connections are swept every minute; the rest once an hour, the first time soon after starting.
        let mut minute = tokio::time::interval(Duration::from_secs(60));
        let mut next = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            minute.tick().await;
            crate::sources::sweep();
            if tokio::time::Instant::now() >= next {
                next = tokio::time::Instant::now() + EVERY;
                run(&app, &keep).await;
            }
        }
    });
}

pub async fn run(app: &App, keep: &Keep) {
    let jobs: [(&str, String); 11] = [
        ("activity", format!("delete from audit_log where at < now() - make_interval(days => {})", keep.activity_days)),
        ("usage", format!("delete from usage_events where at < now() - make_interval(days => {})", keep.usage_days)),
        ("sign-ins", "delete from sessions where expires_at < now()".into()),
        ("password links", "delete from password_resets where expires_at < now() - interval '7 days'".into()),
        ("app codes", "delete from oauth_codes where expires_at < now()".into()),
        ("app keys", "delete from oauth_tokens where expires_at < now()".into()),
        // An app that registered but was never approved by anyone.
        ("unused apps", "delete from oauth_clients c where created_at < now() - interval '1 day' and not exists (select 1 from app_connections a where a.client_id = c.id) and not exists (select 1 from oauth_codes o where o.client_id = c.id)".into()),
        ("unused files", format!("delete from uploads where chat_id is null and created_at < now() - make_interval(hours => {})", crate::api::files::UNUSED_HOURS)),
        // Invites stay listed after they expire, so they can be sent again, but not for ever.
        ("old invites", "delete from invites where expires_at < now() - interval '90 days'".into()),
        // Visitors' conversations with chat widgets are kept as long as other activity.
        ("widget conversations", format!("delete from embed_chats where updated_at < now() - make_interval(days => {})", keep.activity_days)),
        ("unused widget files", "delete from embed_files where chat_id is null and created_at < now() - interval '1 day'".into()),
    ];
    for (what, sql) in jobs {
        match sqlx::query(&sql).execute(&app.db).await {
            Ok(r) if r.rows_affected() > 0 => tracing::info!("housekeeping: removed {} {what}", r.rows_affected()),
            Ok(_) => {}
            Err(e) => tracing::warn!("housekeeping, {what}: {e}"),
        }
    }
    crate::sources::files::tidy();
    // File sources are checked for new and changed files, and their documents read.
    crate::docs::sync_all(app).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retention_reads_the_environment() {
        let k = Keep::from_env();
        assert!(k.activity_days > 0 && k.usage_days > 0);
    }
}
