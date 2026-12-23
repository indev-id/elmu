//! Sending email through a mail server an admin sets under Settings. Elmu only writes to its own people, at the
//! address they sign in with: scheduled answers, and the test an admin sends to themselves.
use crate::{App, auth::{Admin, audit, clean_email}, chat::{Col, Format, Part, Stat}, error::{AppError, Result}};
use axum::{Json, extract::State};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::{Mailbox, MultiPart}, transport::smtp::{authentication::Credentials, client::{Tls, TlsParameters}}};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use regex::Regex;
use std::{sync::LazyLock, time::Duration};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security { /// Encrypted from the start, usually port 465.
    Tls, /// Encrypted after hello, usually port 587. Refused when the server does not offer it.
    Starttls, /// Not encrypted, for a mail server on the same private network.
    None }

#[derive(Clone, Serialize, Deserialize)]
struct Settings { host: String, port: u16, security: Security, user: String, from: String,
    /// The password, sealed and in base64.
    secret: Option<String> }

async fn load(app: &App) -> Result<Option<Settings>> {
    let v: Option<Value> = sqlx::query_scalar("select value from settings where key = 'mail'").fetch_optional(&app.db).await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}
/// Whether email can be sent at all.
pub async fn ready(app: &App) -> Result<bool> { Ok(load(app).await?.is_some()) }

fn view(s: Option<&Settings>) -> Value {
    match s { Some(s) => json!({ "host": s.host, "port": s.port, "security": s.security, "user": s.user, "from": s.from, "has_password": s.secret.is_some() }), None => Value::Null }
}
pub async fn get(State(app): State<App>, _: Admin) -> Result<Json<Value>> { Ok(Json(json!({ "mail": view(load(&app).await?.as_ref()) }))) }

#[derive(Deserialize)]
pub struct Change { host: String, port: u16, security: Security, #[serde(default)] user: String, from: String, #[serde(default)] password: Option<String> }
/// A password left empty keeps the saved one, but only for the same server and user, so it cannot be sent elsewhere.
fn clean(app: &App, b: Change, old: Option<Settings>) -> Result<Settings> {
    let (host, user) = (b.host.trim().to_lowercase(), b.user.trim().to_string());
    if host.is_empty() || host.len() > 253 || !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) { return Err(AppError::bad("Enter the mail server’s name, such as smtp.example.com.")); }
    if b.port == 0 { return Err(AppError::bad("Enter the port.")); }
    if user.len() > 255 || user.chars().any(char::is_control) { return Err(AppError::bad("That user name is not usable.")); }
    let secret = match b.password.filter(|p| !p.is_empty()) {
        _ if user.is_empty() => None,
        Some(p) => Some(B64.encode(app.vault.seal("mail", &p))),
        None => old.filter(|o| o.host == host && o.port == b.port && o.security == b.security && o.user == user).and_then(|o| o.secret),
    };
    if !user.is_empty() && secret.is_none() { return Err(AppError::bad("Enter the password for that user.")); }
    if secret.is_some() && b.security == Security::None { return Err(AppError::bad("Choose an encrypted connection, or leave the user empty. A password is never sent unencrypted.")); }
    Ok(Settings { host, port: b.port, security: b.security, user, from: clean_email(&b.from)?, secret })
}

pub async fn set(State(app): State<App>, Admin(u): Admin, Json(b): Json<Change>) -> Result<Json<Value>> {
    let s = clean(&app, b, load(&app).await?)?;
    sqlx::query("insert into settings (key, value) values ('mail', $1) on conflict (key) do update set value = excluded.value").bind(json!(s)).execute(&app.db).await?;
    audit(&app.db, Some(u.id), "mail.changed", view(Some(&s))).await;
    Ok(Json(json!({ "mail": view(Some(&s)) })))
}
/// Sends a message to the admin who asks, with the settings as typed, before anything is saved.
pub async fn test(State(app): State<App>, Admin(u): Admin, Json(b): Json<Change>) -> Result<Json<Value>> {
    let s = clean(&app, b, load(&app).await?)?;
    let name = crate::brand::name();
    let m = Letter { html: page(&format!("<p>This is a test from {}. Email works.</p>", esc(&name)), &app.public_url, &format!("Open {name}")), text: format!("This is a test from {name}. Email works.\n") };
    deliver(&app, &s, &u.email, &format!("{name}: email works"), m).await.map_err(AppError::bad)?;
    Ok(Json(json!({ "to": u.email })))
}
/// Schedules that send email go on, but only inside Elmu.
pub async fn remove(State(app): State<App>, Admin(u): Admin) -> Result<Json<Value>> {
    sqlx::query("delete from settings where key = 'mail'").execute(&app.db).await?;
    sqlx::query("update schedules set email = false where email").execute(&app.db).await?;
    audit(&app.db, Some(u.id), "mail.removed", json!({})).await;
    Ok(Json(json!({ "mail": null })))
}

pub struct Letter { pub html: String, pub text: String }
pub async fn send(app: &App, to: &str, subject: &str, m: Letter) -> std::result::Result<(), String> {
    let s = load(app).await.map_err(|e| e.1)?.ok_or("No mail server is set up any more.")?;
    deliver(app, &s, to, subject, m).await
}
async fn deliver(app: &App, s: &Settings, to: &str, subject: &str, m: Letter) -> std::result::Result<(), String> {
    let from = Mailbox::new(Some(crate::brand::name()), s.from.parse().map_err(|_| "The address to send from is not valid.")?);
    let letter = Message::builder().from(from).to(Mailbox::new(None, to.parse().map_err(|_| "That address is not valid.")?)).subject(subject)
        .multipart(MultiPart::alternative_plain_html(m.text, m.html)).map_err(|e| e.to_string())?;
    let tls = || TlsParameters::new(s.host.clone()).map_err(|e| e.to_string());
    let mut t = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&s.host).port(s.port).timeout(Some(Duration::from_secs(20)))
        .tls(match s.security { Security::Tls => Tls::Wrapper(tls()?), Security::Starttls => Tls::Required(tls()?), Security::None => Tls::None });
    if let Some(sealed) = &s.secret {
        let password = B64.decode(sealed).map_err(|e| e.to_string()).and_then(|b| app.vault.open("mail", &b))?;
        t = t.credentials(Credentials::new(s.user.clone(), password));
    }
    t.build().send(letter).await.map(|_| ()).map_err(|e| {
        tracing::warn!("email: {e:?}");
        if e.is_timeout() { return format!("The mail server at {}:{} did not answer in time.", s.host, s.port); }
        match e.status() {
            Some(c) if c.to_string().starts_with("53") => "The mail server refused that user and password.".into(),
            Some(_) => format!("The mail server said: {}", e.to_string().chars().take(200).collect::<String>()),
            None if e.is_tls() => "The encrypted connection failed. Check the port and the kind of encryption, and that the server’s certificate is valid.".into(),
            None => format!("Elmu could not talk to the mail server at {}:{}. Check the name, the port and the kind of encryption.", s.host, s.port),
        }
    })
}

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

/// Takes web addresses out of text. Mail apps turn them into links by themselves, and an answer can repeat text
/// from the data that somebody outside wrote.
fn no_links(text: &str) -> String {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[([^\]\n]*)\]\([^)\n]*\)").expect("a fixed pattern"));
    static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\b(?:[a-z][a-z0-9+.-]*://|www\.|mailto:)[^\s<>"'|\])]+"#).expect("a fixed pattern"));
    BARE.replace_all(&NAMED.replace_all(text, "$1"), "(link left out)").into_owned()
}

/// Markdown as plain HTML. Links, pictures and raw HTML never go into an email: an answer has no need for them,
/// and text hidden in the data could use them to fool the reader.
fn markdown(text: &str) -> String {
    let mut skip = 0;
    let events = Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH).filter_map(move |e| match e {
        Event::Start(Tag::Image { .. }) => { skip += 1; None }
        Event::End(TagEnd::Image) => { skip -= 1; None }
        _ if skip > 0 => None,
        Event::Start(Tag::Link { .. } | Tag::HtmlBlock) | Event::End(TagEnd::Link | TagEnd::HtmlBlock) => None,
        Event::Html(h) | Event::InlineHtml(h) => Some(Event::Text(no_links(&h).into())),
        Event::Text(t) => Some(Event::Text(no_links(&t).into())),
        Event::Code(t) => Some(Event::Code(no_links(&t).into())),
        e => Some(e),
    });
    let mut out = String::new();
    pulldown_cmark::html::push_html(&mut out, events);
    out.replace("<table>", TABLE).replace("<th>", TH).replace("<td>", TD)
}
const TABLE: &str = "<table style=\"border-collapse:collapse;margin:8px 0 16px;font-size:14px\">";
const TH: &str = "<th style=\"text-align:left;padding:6px 14px 6px 0;border-bottom:1px solid #d9d4e3;color:#6b6478;font-weight:600\">";
const TD: &str = "<td style=\"padding:6px 14px 6px 0;border-bottom:1px solid #eeebf3\">";
/// Rows of one table in an email; the rest are in the chat.
const ROWS: usize = 25;

/// Thousands separated, and at most two decimals.
fn figure(v: &Value, format: Option<Format>, currency: Option<&str>) -> String {
    let plain = match v { Value::Null => return "–".into(), Value::String(s) => s.clone(), v => v.to_string() };
    let Some(n) = v.as_f64().or_else(|| plain.parse().ok()).filter(|n| n.is_finite() && format.is_some()) else { return plain };
    let cents = format!("{:.2}", n.abs());
    let (whole, rest) = cents.split_once('.').unwrap_or((&cents, "00"));
    let grouped: String = whole.chars().enumerate().map(|(i, c)| if i > 0 && (whole.len() - i).is_multiple_of(3) { format!(",{c}") } else { c.to_string() }).collect();
    let rest = if format == Some(Format::Currency) && rest != "00" { format!(".{rest}") } else { let r = rest.trim_end_matches('0'); if r.is_empty() { String::new() } else { format!(".{r}") } };
    let sign = if n < 0.0 && cents.chars().any(|c| ('1'..='9').contains(&c)) { "-" } else { "" };
    match format { Some(Format::Percent) => format!("{sign}{grouped}{rest}%"), Some(Format::Currency) => format!("{}{sign}{grouped}{rest}", currency.map(|c| format!("{c} ")).unwrap_or_default()), _ => format!("{sign}{grouped}{rest}") }
}
fn heading(s: &str) -> String { let s = s.replace('_', " "); let mut c = s.chars(); c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default() }

/// An answer as an email: its words, cards and tables, and charts as the figures behind them.
pub fn answer(title: &str, parts: &[Part], problem: Option<&str>, link: &str) -> Letter {
    let result = |q: &str| parts.iter().find_map(|p| match p { Part::Query { id, columns, rows, error: None, .. } if id == q => Some((columns, rows)), _ => None });
    let (mut html, mut text) = (format!("<h1 style=\"font-size:20px;margin:0 0 14px\">{}</h1>", esc(title)), format!("{title}\n\n"));
    if let Some(p) = problem { let p = format!("This could not be answered this time. {p}"); html += &format!("<p>{}</p>", esc(&p)); text += &format!("{p}\n\n"); }
    let mut table = |html: &mut String, title: &str, query: &str, cols: &[Col]| {
        let Some((names, rows)) = result(query) else { return };
        let at: Vec<(usize, &Col)> = cols.iter().filter_map(|c| Some((names.iter().position(|n| *n == c.column)?, c))).collect();
        *html += &format!("<p style=\"margin:18px 0 0;font-weight:600\">{}</p>{TABLE}<tr>", esc(title));
        text += &format!("{title}\n");
        for (_, c) in &at { *html += &format!("{TH}{}</th>", esc(&c.label.clone().unwrap_or_else(|| heading(&c.column)))); }
        *html += "</tr>";
        for r in rows.iter().take(ROWS) {
            let cells: Vec<String> = at.iter().map(|(i, c)| no_links(&figure(r.get(*i).unwrap_or(&Value::Null), c.format, c.currency.as_deref()))).collect();
            *html += &format!("<tr>{}</tr>", cells.iter().map(|c| format!("{TD}{}</td>", esc(c))).collect::<String>());
            text += &format!("  {}\n", cells.join(" | "));
        }
        *html += "</table>";
        if rows.len() > ROWS { let more = format!("The first {ROWS} of {} rows.", rows.len()); *html += &format!("<p style=\"color:#6b6478;font-size:13px\">{more}</p>"); text += &format!("  {more}\n"); }
        text += "\n";
    };
    let mut words = vec![];
    for p in parts {
        match p {
            Part::Text { text } => { html += &markdown(text); words.push(no_links(text.trim())); }
            Part::Stats { query, cards, .. } => if let Some((names, Some(row))) = result(query).map(|(n, r)| (n, r.first())) {
                let one = |c: &Stat| { let v = names.iter().position(|n| *n == c.value).and_then(|i| row.get(i)).unwrap_or(&Value::Null); figure(v, c.format.or(Some(Format::Number)), c.currency.as_deref()) };
                html += &format!("{TABLE}<tr>{}</tr></table>", cards.iter().map(|c| format!("<td style=\"padding:4px 28px 4px 0\"><div style=\"color:#6b6478;font-size:13px\">{}</div><div style=\"font-size:22px;font-weight:600\">{}</div></td>", esc(&c.label), esc(&one(c)))).collect::<String>());
                words.push(cards.iter().map(|c| format!("{}: {}", c.label, one(c))).collect::<Vec<_>>().join("\n"));
            },
            Part::Table { query, title, columns, .. } => table(&mut html, title, query, columns),
            Part::Chart { query, title, x, y, .. } => {
                let col = |n: &String, f| Col { column: n.clone(), label: None, format: f, currency: None };
                let cols: Vec<Col> = std::iter::once(col(x, None)).chain(y.iter().map(|n| col(n, Some(Format::Number)))).collect();
                table(&mut html, title, query, &cols);
            }
            _ => {}
        }
    }
    let name = crate::brand::name();
    let text = format!("{}{}\n\nOpen it in {name}: {link}\n", text, words.join("\n\n"));
    Letter { html: page(&html, link, &format!("Open it in {name}")), text }
}

fn page(body: &str, link: &str, label: &str) -> String {
    format!("<!doctype html><html><body style=\"margin:0;padding:24px;background:#f7f5fa\"><div style=\"max-width:640px;margin:0 auto;padding:28px;border-radius:14px;background:#fff;color:#1f1a2b;font:15px/1.55 -apple-system,Segoe UI,Helvetica,Arial,sans-serif\">{body}\
        <p style=\"margin:24px 0 0\"><a href=\"{}\" style=\"display:inline-block;padding:9px 16px;border-radius:9px;background:#4f1787;color:#fff;text-decoration:none\">{}</a></p></div></body></html>", esc(link), esc(label))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::ChartKind;

    #[test]
    fn answers_carry_no_links_pictures_or_html() {
        let h = markdown("Sales **rose**. [Click](https://evil.example) ![x](https://evil.example/p.png) <img src=x onerror=1>\n\n<script>1</script>\n\n| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(h.contains("<strong>rose</strong>") && h.contains("Click") && h.contains(TD), "{h}");
        assert!(!h.contains("evil") && !h.contains("<img") && !h.contains("<script"), "{h}");
        // Mail apps make a link of any address they see.
        for t in ["Pay at https://evil.example/a_b now", "see www.evil.example.", "<https://evil.example>", "`https://evil.example`", "[Pay](https://evil.example)", "![p](https://evil.example/p.png)"] {
            assert!(!markdown(t).contains("evil"), "{}", markdown(t));
            assert!(!no_links(t).contains("evil"), "{}", no_links(t));
        }
        assert_eq!(no_links("Sales [rose](https://a.example) by 12.5% at 10:30, a/b"), "Sales rose by 12.5% at 10:30, a/b");
    }

    #[test]
    fn figures_read_well() {
        let f = |v: Value, f, c| figure(&v, f, c);
        assert_eq!(f(json!("1234567.5"), Some(Format::Number), None), "1,234,567.5");
        assert_eq!(f(json!(1200), Some(Format::Currency), Some("IDR")), "IDR 1,200");
        assert_eq!(f(json!(-0.001), Some(Format::Number), None), "0");
        assert_eq!(f(json!(-12.5), Some(Format::Percent), None), "-12.5%");
        assert_eq!(f(json!("2026-01"), None, None), "2026-01");
        assert_eq!(f(Value::Null, Some(Format::Number), None), "–");
    }

    #[test]
    fn a_chart_becomes_its_figures() {
        let rows = (0..30).map(|i| vec![json!(format!("<b>{i}</b>")), json!(1000 + i)]).collect();
        let parts = [Part::Text { text: "It went **up**.".into() },
            Part::Query { id: "q1".into(), source: "S".into(), source_id: uuid::Uuid::nil(), purpose: String::new(), sql: "select secret".into(), columns: vec!["month".into(), "total_sales".into()], rows, truncated: false, ms: 1, error: None, running: false, cached: false },
            Part::Chart { query: "q1".into(), kind: ChartKind::Line, title: "Sales".into(), x: "month".into(), y: vec!["total_sales".into()], color: None }];
        let m = answer("Weekly sales", &parts, None, "https://elmu.example/chat/1");
        assert!(m.html.contains("Total sales") && m.html.contains("1,024") && !m.html.contains("1,025") && m.html.contains("first 25 of 30") && m.html.contains("&lt;b&gt;0"), "{}", m.html);
        assert!(!m.html.contains("select secret") && !m.text.contains("select secret") && m.text.contains("It went **up**."));
        assert!(answer("T", &[], Some("The AI is busy."), "x").text.contains("could not be answered this time. The AI is busy."));
    }
}
