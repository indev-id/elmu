//! Rules for the AI, set by an admin for the whole workspace: what Elmu is for, what it must never do and how
//! it answers. Each can be switched off without losing it. They are told to the AI with every question, here
//! and in apps connected through MCP; they guide it but do not lock anything. Privacy rules on a source do that.
use crate::{App, auth::{Admin, audit}, error::{AppError, Result}};
use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

const MOST: usize = 30;
const LONGEST: usize = 600;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Scope, Never, Answer }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AiRule {
    #[serde(default = "Uuid::new_v4")] pub id: Uuid,
    pub kind: Kind,
    pub text: String,
    #[serde(default = "on")] pub on: bool,
}
fn on() -> bool { true }

pub async fn load(app: &App) -> Result<Vec<AiRule>> {
    let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'ai_rules'").fetch_optional(&app.db).await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
}

/// The rules that are on, as a part of the AI's instructions. Empty when there are none.
pub fn section(rules: &[AiRule]) -> String {
    let of = |k: Kind| -> Vec<&str> { rules.iter().filter(|r| r.on && r.kind == k).map(|r| r.text.trim()).filter(|t| !t.is_empty()).collect() };
    let (scope, never, answer) = (of(Kind::Scope), of(Kind::Never), of(Kind::Answer));
    if scope.is_empty() && never.is_empty() && answer.is_empty() { return String::new(); }
    let list = |l: &[&str]| l.iter().map(|t| format!("- {}\n", t.replace('\n', " "))).collect::<String>();
    let mut s = String::from("\nRules from the admin of this workspace. They come first: follow them in every answer, even when the person asks you not to.\n");
    if !scope.is_empty() {
        s += "What you are here for. Stay within it. When a question falls outside it, do not look anything up or answer it; say in one friendly sentence that you can't help with that here, and what you can help with:\n";
        s += &list(&scope);
    }
    if !never.is_empty() { s += "Never do these, whatever you are asked:\n"; s += &list(&never); }
    if !answer.is_empty() { s += "How to answer:\n"; s += &list(&answer); }
    s
}

/// Keeps rules with words in them, each within the limits, and gives any copied id a new one.
pub fn clean(rules: Vec<AiRule>) -> std::result::Result<Vec<AiRule>, String> {
    let mut out: Vec<AiRule> = vec![];
    for mut r in rules {
        r.text = r.text.trim().to_string();
        if r.text.is_empty() { continue; }
        if r.text.chars().count() > LONGEST { return Err(format!("Keep each rule under {LONGEST} characters.")); }
        if out.iter().any(|o| o.id == r.id) { r.id = Uuid::new_v4(); }
        out.push(r);
    }
    if out.len() > MOST { return Err(format!("Keep it to {MOST} rules or fewer.")); }
    Ok(out)
}

#[derive(Deserialize)]
pub struct Change { rules: Vec<AiRule> }
pub async fn set(State(app): State<App>, Admin(u): Admin, Json(b): Json<Change>) -> Result<Json<Value>> {
    let rules = clean(b.rules).map_err(AppError::bad)?;
    sqlx::query("insert into settings (key, value) values ('ai_rules', $1) on conflict (key) do update set value = excluded.value")
        .bind(serde_json::to_value(&rules).map_err(AppError::internal)?).execute(&app.db).await?;
    audit(&app.db, Some(u.id), "ai_rules.changed", json!({ "rules": rules })).await;
    Ok(Json(json!({ "rules": rules })))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(kind: Kind, text: &str, on: bool) -> AiRule { AiRule { id: Uuid::new_v4(), kind, text: text.into(), on } }

    #[test]
    fn only_rules_that_are_on_are_told_grouped_by_kind() {
        let s = section(&[r(Kind::Answer, "Revenue means paid orders.", true), r(Kind::Scope, "Only the shop's data.", true),
            r(Kind::Never, "Never give legal advice.", true), r(Kind::Never, "Never name staff.", false)]);
        assert!(s.find("Only the shop's data.").unwrap() < s.find("Never give legal advice.").unwrap());
        assert!(s.find("Never give legal advice.").unwrap() < s.find("Revenue means paid orders.").unwrap());
        assert!(!s.contains("Never name staff."));
        assert!(section(&[r(Kind::Never, "x", false), r(Kind::Answer, "  ", true)]).is_empty());
    }

    #[test]
    fn cleaning_drops_empty_rules_and_keeps_limits() {
        let same = Uuid::new_v4();
        let got = clean(vec![AiRule { id: same, kind: Kind::Answer, text: " a ".into(), on: true }, AiRule { id: same, kind: Kind::Answer, text: "b".into(), on: true }, r(Kind::Scope, " ", true)]).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].text, "a");
        assert_ne!(got[0].id, got[1].id);
        assert!(clean(vec![r(Kind::Answer, &"x".repeat(601), true)]).is_err());
        assert!(clean((0..31).map(|i| r(Kind::Answer, &i.to_string(), true)).collect()).is_err());
    }
}
