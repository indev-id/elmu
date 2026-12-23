pub mod airules;
pub mod apps;
pub mod chats;
pub mod embeds;
pub mod engines;
pub mod files;
pub mod people;
pub mod projects;
pub mod reports;
pub mod saved;
pub mod search;
pub mod setup;
pub mod share;
pub mod sources;

use crate::App;
use axum::{Router, routing::{delete, get, patch, post, put}};

/// Uploads take a larger body than everything else, so they sit on their own.
pub fn upload_routes() -> Router<App> {
    Router::new().route("/", post(files::upload))
}
/// A document read into a chat widget's knowledge.
pub fn doc_upload_routes() -> Router<App> {
    Router::new().route("/{id}", post(embeds::add_file))
}
/// A file a widget's visitor attaches, kept smaller than what signed-in people may send.
pub fn visitor_upload_routes() -> Router<App> {
    Router::new().route("/{key}", post(crate::embed::public::upload))
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/status", get(setup::status))
        .route("/setup/admin", post(setup::create_admin))
        .route("/setup/finish", post(setup::finish))
        .route("/workspace", get(setup::get_workspace).put(setup::set_workspace))
        .route("/reset/open", post(people::open_reset))
        .route("/reset", post(people::reset))
        .route("/people/{id}/reset", post(people::reset_link))
        .route("/ai/models", post(engines::models))
        .route("/ai", get(engines::list).post(engines::add))
        .route("/ai/{id}", patch(engines::change).delete(engines::remove))
        .route("/ai/{id}/models", get(engines::its_models))
        .route("/ai/{id}/primary", post(engines::make_primary))
        .route("/ai/rules", put(airules::set))
        .route("/ai/web", put(crate::search::set))
        .route("/chats", get(chats::list))
        .route("/news", get(chats::news))
        .route("/chats/search", post(search::search))
        .route("/chats/ask", post(chats::ask))
        .route("/chats/{id}", get(chats::one).patch(chats::rename).delete(chats::remove))
        .route("/chats/{id}/copy", post(chats::copy))
        .route("/chats/{id}/read", post(chats::read))
        .route("/chats/{id}/live", get(chats::live))
        .route("/chats/{id}/results/{query}", get(chats::results))
        .route("/chats/{id}/stop", post(chats::stop))
        .route("/chats/{id}/share", get(share::get).put(share::put).delete(share::delete))
        .route("/shared", get(share::with_me))
        .route("/share/people", get(share::people))
        .route("/share/{token}", get(share::view))
        .route("/share/{token}/unlock", post(share::unlock))
        .route("/share/{token}/files/{fid}", get(share::file))
        .route("/share/{token}/results/{query}", get(share::results))
        .route("/files/{id}", get(files::show))
        .route("/chats/{id}/move", post(chats::reorder))
        .route("/reports", get(reports::list).post(reports::create))
        .route("/reports/{id}", get(reports::one).post(reports::handle))
        .route("/reports/message/{id}", delete(reports::withdraw))
        .route("/corrections", get(reports::corrections).post(reports::add))
        .route("/corrections/{id}", patch(reports::change).delete(reports::remove))
        .route("/saved", get(saved::list).post(saved::create))
        .route("/saved/{id}", patch(saved::change).delete(saved::remove))
        .route("/saved/{id}/run", post(saved::run))
        .route("/saved/{id}/schedule", put(saved::schedule).delete(saved::unschedule))
        .route("/mail", get(crate::mail::get).put(crate::mail::set).delete(crate::mail::remove))
        .route("/mail/test", post(crate::mail::test))
        .route("/projects", post(projects::create))
        .route("/projects/{id}", patch(projects::rename).delete(projects::remove))
        .route("/projects/{id}/move", post(projects::reorder))
        .route("/login", post(people::login))
        .route("/limits", get(crate::limits::get).put(crate::limits::set).delete(crate::limits::reset))
        .route("/brand", get(crate::brand::get).put(crate::brand::set).delete(crate::brand::reset))
        .route("/server", get(setup::server))
        .route("/sso", get(crate::sso::get))
        .route("/sso/providers/{kind}", put(crate::sso::set).delete(crate::sso::remove))
        .route("/sso/active", put(crate::sso::switch))
        .route("/sso/passwords", put(crate::sso::passwords))
        .route("/sso/check", post(crate::sso::check))
        .route("/sso/test", post(crate::sso::test))
        .route("/logout", post(people::logout))
        .route("/people", get(people::list).post(people::create))
        .route("/people/{id}", patch(people::update))
        .route("/invites", post(people::invite))
        .route("/invites/{id}", delete(people::revoke).patch(people::edit_invite))
        .route("/invites/{id}/resend", post(people::resend))
        .route("/people/{id}/password", post(people::set_password))
        .route("/people/{id}/sign-out", post(people::sign_out))
        .route("/people/{id}/sign-ins/{kind}", delete(people::unlink))
        .route("/me/password", post(people::my_password))
        .route("/me", patch(people::my_name))
        .route("/invites/open", post(people::open_invite))
        .route("/invites/accept", post(people::accept))
        .route("/oauth/request", post(apps::open))
        .route("/oauth/approve", post(apps::approve))
        .route("/oauth/deny", post(apps::deny))
        .route("/apps", get(apps::list))
        .route("/apps/allowed", put(apps::set_allowed))
        .route("/apps/{id}", patch(apps::change).delete(apps::disconnect))
        .route("/embeds", get(embeds::list).post(embeds::create))
        .route("/embeds/{id}", get(embeds::one).put(embeds::update).delete(embeds::remove))
        .route("/embeds/{id}/secret", get(embeds::secret).post(embeds::new_secret))
        .route("/embeds/{id}/docs", post(embeds::add_doc))
        .route("/embeds/{id}/docs/{doc}", get(embeds::doc).patch(embeds::change_doc).delete(embeds::remove_doc))
        .route("/embeds/{id}/chats", get(embeds::chats))
        .route("/embeds/{id}/chats/{chat}", get(embeds::chat))
        .route("/w/{key}/start", post(crate::embed::public::start))
        .route("/w/{key}/ask", post(crate::embed::public::ask))
        .route("/sources", get(sources::list).post(sources::create))
        .route("/sources/check", post(sources::check))
        .route("/sources/explain", post(sources::explain))
        .route("/sources/sample", post(sources::sample))
        .route("/sources/{id}", get(sources::one).patch(sources::update).delete(sources::remove))
        .route("/sources/{id}/preview", post(sources::preview))
        .route("/sources/{id}/check", post(sources::recheck))
        .route("/sources/{id}/files", get(sources::files))
        .route("/sources/{id}/files/sync", post(sources::sync_files))
}
