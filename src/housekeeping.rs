//! Tidies up once an hour, so nothing grows without end: old activity and usage records, ended sign-ins,
//! links and keys that have run out, files nobody used, and idle connections to data sources.
use crate::App;
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(3600);

pub fn start(app: App) {
    tokio::spawn(async move {
        crate::docs::reset(&app).await;
        // Connections are swept every minute; the rest once an hour, the first time soon after starting.
        let mut minute = tokio::time::interval(Duration::from_secs(60));
        let mut next = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            minute.tick().await;
            crate::sources::sweep();
            crate::api::saved::tick(&app).await;
            if tokio::time::Instant::now() >= next {
                next = tokio::time::Instant::now() + EVERY;
                run(&app).await;
            }
        }
    });
}

pub async fn run(app: &App) {
    // How long records are kept, as set under Settings.
    let keep = crate::limits::now();
    let jobs: [(&str, String); 12] = [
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
        // A handled report holds a copy of someone's answer, so it goes with other old activity. Corrections stay.
        ("handled reports", format!("delete from answer_reports where handled_at < now() - make_interval(days => {})", keep.activity_days)),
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
