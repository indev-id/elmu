use crate::{App, auth::User, error::Result};
use axum::{Json, extract::State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

const MAX_WORDS: usize = 8;
/// The browser turns these marks into highlights. They are never HTML.
const SNIPPET: &str = "StartSel=\u{2}, StopSel=\u{3}, MaxFragments=1, MaxWords=24, MinWords=12";

#[derive(Deserialize)]
pub struct Search { q: String }
#[derive(Serialize, FromRow)]
pub struct Hit { id: Uuid, title: String, project: Option<String>, updated_at: DateTime<Utc>, snippet: Option<String> }

/// A chat is found when every word is somewhere in it, or when its title is close to what was typed.
/// Words in the title count most, then how much the chat is about them, then how recent it is.
const SQL: &str = "
with w as (select to_tsquery('simple', t || ':*') q from unnest($2::text[]) t),
mine as materialized (select id, title, project_id, updated_at, case when strpos(lower(title), $4) > 0 then 1.5 else word_similarity($4, title) end s,
    id in (select id from chats where user_id = $1 and words @@ to_tsquery('simple', $3)) said from chats where user_id = $1),
top as (select id, title, project_id, updated_at,
    3 * (select count(*) from w where to_tsvector('simple', title) @@ w.q)::float8 / cardinality($2::text[])
    + s + 2 * case when said then (select ts_rank(words, to_tsquery('simple', $5), 1) from chats c where c.id = mine.id) else 0 end
    + .5 * exp(-extract(epoch from now() - updated_at)::float8 / 7776000) score
  from mine where said or s >= .5
  order by score desc, updated_at desc limit 30)
select t.id, t.title, p.name project, t.updated_at, ts_headline('simple', m.body, to_tsquery('simple', $5), $6) snippet
from top t left join projects p on p.id = t.project_id
left join lateral (select body from messages where chat_id = t.id and search @@ to_tsquery('simple', $5) order by ts_rank_cd(search, to_tsquery('simple', $5), 32) desc, id desc limit 1) m on true
order by t.score desc, t.updated_at desc";

/// Only ever looks through the person's own chats.
pub async fn search(State(app): State<App>, u: User, Json(b): Json<Search>) -> Result<Json<Vec<Hit>>> {
    let text = b.q.trim().to_lowercase().chars().take(200).collect::<String>();
    let words = words(&text);
    if words.is_empty() { return Ok(Json(vec![])); }
    let each: Vec<String> = words.iter().map(|w| format!("{w}:*")).collect();
    Ok(Json(sqlx::query_as(SQL).bind(u.id).bind(&words).bind(each.join(" & ")).bind(&text).bind(each.join(" | ")).bind(SNIPPET).fetch_all(&app.db).await?))
}

/// Letters and digits only, so nothing typed can be read as search syntax.
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        let w = w.chars().take(40).collect();
        if !out.contains(&w) { out.push(w); }
        if out.len() == MAX_WORDS { break; }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_only_plain_words() {
        assert_eq!(super::words("pendapatan  per-bulan & !('x':*) per"), ["pendapatan", "per", "bulan", "x"]);
        assert!(super::words(" <-> | ' ").is_empty());
        assert_eq!(super::words(&"a b c d e f g h i j".to_string()).len(), 8);
    }
}
