//! Streams one model turn from any provider and returns it in one common shape.
use crate::{ai::{Kind, Provider, Refusal, TRIES, detail, pause}, error::{AppError, Result}, search::{Found, Native, Sites}};
use reqwest::{Client, Response};
use serde_json::{Map, Value, json};
use std::time::Duration;

const MAX_OUTPUT: u32 = 16_000;
/// Models that take an effort spend part of this on thinking.
const MAX_WITH_THINKING: u32 = 64_000;
/// Longest silence allowed between two pieces of an answer.
const SILENCE: Duration = Duration::from_secs(180);

pub struct Tool { pub name: &'static str, pub description: &'static str, pub schema: Value }

#[derive(Clone, Debug)]
pub struct Call { pub id: String, pub name: String, /** `None` when the model wrote broken JSON. */ pub args: Option<Value> }
#[derive(Clone, Debug)]
pub struct ToolResult { pub id: String, pub name: String, pub content: String, pub error: bool }

#[derive(Clone, Debug)]
pub enum Msg {
    User(String),
    /// A question with images attached, already base64-encoded.
    UserImages { text: String, images: Vec<Image> },
    /// `raw` is the provider's own form. Anthropic needs its thinking blocks back unchanged within a turn.
    Assistant { text: String, calls: Vec<Call>, raw: Option<Value> },
    Results(Vec<ToolResult>),
}

#[derive(Clone, Debug)]
pub struct Image { pub mime: String, pub data: String }

#[derive(Debug, PartialEq)]
pub enum Stop { Done, Length, Refused, /** The provider paused its own work, such as a web search, and goes on when asked again. */ Paused }
#[derive(Debug, Default, Clone, Copy)]
pub struct Usage { pub input: i64, pub cached: i64, pub output: i64 }
#[derive(Debug)]
pub struct Turn {
    pub text: String, pub calls: Vec<Call>, pub raw: Option<Value>, pub stop: Stop, pub usage: Usage,
    /** The model would not take the effort, and answered without it. */ pub effort_refused: bool,
    /** Where the provider ran code for this answer, such as to sift search results. Later steps go back to it. */ pub container: Option<String>,
}

#[derive(Clone, Default)]
pub struct Request<'a> {
    pub model: &'a str, pub effort: Option<&'a str>, pub system: &'a str, pub tools: &'a [Tool], pub messages: &'a [Msg],
    /// The provider's own web search, for providers that have one.
    pub web: Option<&'a Native>,
    pub container: Option<&'a str>,
}

/// What a model turn tells its caller as it goes.
#[derive(Debug, PartialEq)]
pub enum Event<'a> {
    Text(&'a str),
    /// The provider began a web search, or began reading a page, on its side.
    WebStart { id: String, search: bool, what: String },
    WebDone { id: String, search: bool, found: Vec<Found>, error: Option<String> },
}

/// A failure that may pass if tried again, or one that will not.
enum Fail { Brief(AppError), Final(AppError) }
impl From<AppError> for Fail { fn from(e: AppError) -> Self { Self::Final(e) } }

/// Calls `on_text` with each piece as it arrives. A dropped stream is retried only while nothing has been shown.
pub async fn stream(http: &Client, p: &Provider, r: &Request<'_>, mut on: impl FnMut(Event)) -> Result<Turn> {
    let path = match p.kind { Kind::Anthropic => "/v1/messages", Kind::Ollama => "/api/chat", _ => "/chat/completions" };
    let build = |r: &Request| {
        let mut b = match p.kind { Kind::Anthropic => anthropic_body(r), Kind::Ollama => ollama_body(r), _ => openai_body(r) };
        // Some providers turn down an empty tool list.
        if b["tools"].as_array().is_some_and(Vec::is_empty) && let Some(o) = b.as_object_mut() { o.remove("tools"); }
        b
    };
    let (mut body, mut effort, mut refused) = (build(r), r.effort, false);
    let mut attempt = 1;
    loop {
        let sent = p.open(|| {
            let q = p.auth(http.post(format!("{}{path}", p.base_url))).timeout(Duration::from_secs(1800)).json(&body);
            if body.get("fallbacks").is_some() { q.header("anthropic-beta", "server-side-fallback-2026-07-01") } else { q }
        }).await;
        let res = match sent {
            Ok(r) => r,
            // Not every model takes every effort. If leaving it out helps, that was the reason.
            Err(Refusal(400 | 422, _)) if effort.take().is_some() => { body = build(&Request { effort: None, ..r.clone() }); refused = true; continue; }
            Err(e) => return Err(e.into()),
        };
        let mut shown = false;
        let mut emit = |e: Event| if e != Event::Text("") { shown = true; on(e) };
        let lines = Lines { res, buf: vec![], at: 0 };
        let got = match p.kind {
            Kind::Anthropic => anthropic(lines, &mut emit).await,
            Kind::Ollama => ollama(lines, &mut emit).await,
            _ => openai(lines, &mut emit).await,
        };
        match got {
            Ok(t) => return Ok(Turn { effort_refused: refused, ..t }),
            Err(Fail::Brief(_)) if !shown && attempt < TRIES => { pause(attempt, None).await; attempt += 1; }
            Err(Fail::Brief(e) | Fail::Final(e)) => return Err(e),
        }
    }
}

struct Lines { res: Response, buf: Vec<u8>, at: usize }
impl Lines {
    async fn next(&mut self) -> std::result::Result<Option<String>, Fail> {
        let dropped = || Fail::Brief(AppError::bad("The connection to the AI dropped before it finished."));
        loop {
            if let Some(n) = self.buf[self.at..].iter().position(|b| *b == b'\n') {
                let line = String::from_utf8_lossy(&self.buf[self.at..self.at + n]).trim().to_string();
                self.at += n + 1;
                return Ok(Some(line));
            }
            self.buf.drain(..self.at);
            self.at = 0;
            if self.buf.len() > 8 * 1024 * 1024 { return Err(AppError::bad("The AI sent more than Elmu can handle.").into()); }
            match tokio::time::timeout(SILENCE, self.res.chunk()).await {
                Err(_) => return Err(Fail::Brief(AppError::bad("The AI stopped answering."))),
                Ok(Err(_)) => return Err(dropped()),
                Ok(Ok(None)) if self.buf.is_empty() => return Ok(None),
                Ok(Ok(None)) => self.buf.push(b'\n'),
                Ok(Ok(Some(c))) => self.buf.extend_from_slice(&c),
            }
        }
    }
    /// The next JSON value, in either server-sent events or one object per line.
    async fn json(&mut self) -> std::result::Result<Option<Value>, Fail> {
        while let Some(l) = self.next().await? {
            let l = l.strip_prefix("data:").map(str::trim).unwrap_or(&l);
            if l == "[DONE]" { return Ok(None); }
            if !l.starts_with('{') { continue; }
            let v: Value = serde_json::from_str(l).map_err(|_| AppError::bad("The AI answered in a form Elmu does not understand."))?;
            if v["error"].is_object() || v["error"].is_string() {
                return Err(Fail::Brief(AppError::bad(format!("The AI reported a problem: {}", detail(&v).unwrap_or_default()))));
            }
            return Ok(Some(v));
        }
        Ok(None)
    }
}
fn cut() -> Fail { Fail::Brief(AppError::bad("The connection to the AI dropped before it finished.")) }
fn add(to: &mut Value, key: &str, piece: &Value) {
    if let Some(p) = piece.as_str() { to[key] = format!("{}{p}", to[key].as_str().unwrap_or("")).into(); }
}
/// No arguments at all is a valid call with an empty object.
fn args(text: &str) -> Option<Value> {
    if text.trim().is_empty() { return Some(json!({})); }
    serde_json::from_str(text).ok().filter(Value::is_object)
}

// ---- Anthropic

/// Models whose declined requests Anthropic can hand to another of its models.
fn has_fallback(model: &str) -> bool {
    ["claude-opus-5", "claude-sonnet-5-5", "claude-fable-5", "claude-mythos-5"].iter().any(|m| model.starts_with(m))
}

fn anthropic_body(r: &Request) -> Value {
    let messages: Vec<Value> = r.messages.iter().map(|m| match m {
        Msg::User(t) => json!({ "role": "user", "content": t }),
        Msg::UserImages { text, images } => {
            let mut c: Vec<Value> = images.iter().map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": i.mime, "data": i.data } })).collect();
            c.push(json!({ "type": "text", "text": if text.trim().is_empty() { "(see the attached image)" } else { text } }));
            json!({ "role": "user", "content": c })
        }
        Msg::Assistant { raw: Some(raw), .. } => json!({ "role": "assistant", "content": raw }),
        Msg::Assistant { text, calls, .. } => {
            let mut c = vec![];
            if !text.trim().is_empty() { c.push(json!({ "type": "text", "text": text.trim_end() })); }
            c.extend(calls.iter().map(|c| json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": c.args.clone().unwrap_or(json!({})) })));
            json!({ "role": "assistant", "content": c })
        }
        Msg::Results(rs) => json!({ "role": "user", "content": rs.iter().map(|t|
            json!({ "type": "tool_result", "tool_use_id": t.id, "content": t.content, "is_error": t.error })).collect::<Vec<_>>() }),
    }).collect();
    let mut b = json!({
        "model": r.model, "max_tokens": MAX_OUTPUT, "stream": true, "messages": messages,
        // Two cache points: the instructions and table list, then the growing conversation.
        "system": [{ "type": "text", "text": r.system, "cache_control": { "type": "ephemeral" } }],
        "cache_control": { "type": "ephemeral" },
        "tools": r.tools.iter().map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.schema })).collect::<Vec<_>>(),
    });
    if has_fallback(r.model) { b["fallbacks"] = "default".into(); }
    if let Some(e) = r.effort { b["output_config"] = json!({ "effort": e }); b["max_tokens"] = MAX_WITH_THINKING.into(); }
    if let Some(w) = r.web && let Some(tools) = b["tools"].as_array_mut() { tools.extend(web_tools(r.model, w)); }
    if let Some(c) = r.container { b["container"] = c.into(); }
    b
}

/// Anthropic's own search and page reading, within the sites the admin allows.
/// Newer models sift results with code before reading them; older ones take the plain versions.
fn web_tools(model: &str, w: &Native) -> Vec<Value> {
    let (search, fetch) = if sifts(model) { ("web_search_20260318", "web_fetch_20260318") } else { ("web_search_20250305", "web_fetch_20250910") };
    let mut t = vec![json!({ "type": search, "name": "web_search", "max_uses": 5 })];
    if w.fetch { t.push(json!({ "type": fetch, "name": "web_fetch", "max_uses": 5 })); }
    let list = match w.sites { Sites::Only => Some("allowed_domains"), Sites::Except => Some("blocked_domains"), Sites::Any => None };
    if let Some(k) = list && !w.domains.is_empty() { for x in &mut t { x[k] = json!(w.domains); } }
    t
}

/// Claude 4.6 and later, and every model named since.
fn sifts(model: &str) -> bool {
    let m = model.to_lowercase();
    if m.starts_with("claude-3") || m.starts_with("claude-2") || m.starts_with("claude-instant") { return false; }
    let Some(rest) = ["opus-", "sonnet-", "haiku-"].iter().find_map(|f| m.split_once(f).map(|(_, r)| r.to_string())) else { return true };
    let mut nums = rest.split('-').map(|p| if p.len() <= 2 { p.parse::<u32>().ok() } else { None });
    match (nums.next().flatten(), nums.next().flatten()) { (Some(major), _) if major >= 5 => true, (Some(4), Some(minor)) => minor >= 6, _ => false }
}

/// The pages from a search or a page read, or what went wrong.
fn web_result(b: &Value) -> (Vec<Found>, Option<String>) {
    let c = &b["content"];
    let found = |r: &Value| -> Option<Found> {
        let url = r["url"].as_str()?;
        let title = r["title"].as_str().or_else(|| r["content"]["title"].as_str()).filter(|t| !t.trim().is_empty()).unwrap_or(url);
        Some(Found { title: title.trim().into(), url: url.into() })
    };
    match c.as_array() {
        Some(list) => (list.iter().filter_map(found).collect(), None),
        None if c["type"].as_str().is_some_and(|t| t.ends_with("error")) => {
            let why = match c["error_code"].as_str().unwrap_or("") {
                "max_uses_exceeded" => "It had already searched as much as one answer allows.",
                "too_many_requests" => "The search was busy. It may work if you ask again.",
                "url_not_accessible" | "url_not_allowed" => "That page could not be opened.",
                "unsupported_content_type" => "That page is not text it can read.",
                _ => "The search did not work.",
            };
            (vec![], Some(why.into()))
        }
        None => (found(c).into_iter().collect(), None),
    }
}

async fn anthropic(mut l: Lines, emit: &mut impl FnMut(Event)) -> std::result::Result<Turn, Fail> {
    let (mut blocks, mut inputs): (Vec<Value>, Vec<String>) = (vec![], vec![]);
    let (mut usage, mut stop, mut ended) = (Usage::default(), String::new(), false);
    let mut container = None;
    while let Some(v) = l.json().await? {
        let i = v["index"].as_u64().unwrap_or(0) as usize;
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                if let Some(c) = v["message"]["container"]["id"].as_str() { container = Some(c.into()); }
                let u = &v["message"]["usage"];
                let n = |k: &str| u[k].as_i64().unwrap_or(0);
                usage.cached = n("cache_read_input_tokens");
                usage.input = n("input_tokens") + n("cache_creation_input_tokens") + usage.cached;
            }
            "content_block_start" => {
                if i != blocks.len() { return Err(cut()); }
                let b = &v["content_block"];
                match b["type"].as_str().unwrap_or("") {
                    kind @ ("web_search_tool_result" | "web_fetch_tool_result") => {
                        let (found, error) = web_result(b);
                        emit(Event::WebDone { id: b["tool_use_id"].as_str().unwrap_or("").into(), search: kind == "web_search_tool_result", found, error });
                    }
                    _ => emit(Event::Text(b["text"].as_str().unwrap_or(""))),
                }
                blocks.push(b.clone());
                inputs.push(String::new());
            }
            // Once a search's words are in, it is shown as begun.
            "content_block_stop" if i < blocks.len() && blocks[i]["type"] == "server_tool_use" => {
                if let Some(a) = args(&inputs[i]) { blocks[i]["input"] = a; }
                let b = &blocks[i];
                let (name, input) = (b["name"].as_str().unwrap_or(""), &b["input"]);
                let what = match name { "web_search" => input["query"].as_str(), "web_fetch" => input["url"].as_str(), _ => None };
                if let Some(what) = what { emit(Event::WebStart { id: b["id"].as_str().unwrap_or("").into(), search: name == "web_search", what: what.into() }); }
            }
            "content_block_delta" if i < blocks.len() => {
                let d = &v["delta"];
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => { add(&mut blocks[i], "text", &d["text"]); emit(Event::Text(d["text"].as_str().unwrap_or(""))); }
                    "input_json_delta" => inputs[i].push_str(d["partial_json"].as_str().unwrap_or("")),
                    "thinking_delta" => add(&mut blocks[i], "thinking", &d["thinking"]),
                    "signature_delta" => add(&mut blocks[i], "signature", &d["signature"]),
                    "citations_delta" => match blocks[i]["citations"].as_array_mut() {
                        Some(list) => list.push(d["citation"].clone()),
                        None => blocks[i]["citations"] = json!([d["citation"]]),
                    },
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(c) = v["delta"]["container"]["id"].as_str() { container = Some(c.into()); }
                stop = v["delta"]["stop_reason"].as_str().unwrap_or("").into();
                usage.output = v["usage"]["output_tokens"].as_i64().unwrap_or(usage.output);
            }
            "message_stop" => { ended = true; break; }
            _ => {}
        }
    }
    if !ended { return Err(cut()); }
    let (mut text, mut calls) = (String::new(), vec![]);
    for (b, input) in blocks.iter_mut().zip(inputs) {
        match b["type"].as_str().unwrap_or("") {
            "text" => text.push_str(b["text"].as_str().unwrap_or("")),
            "server_tool_use" if !input.is_empty() => if let Some(a) = args(&input) { b["input"] = a; },
            "tool_use" => {
                let a = args(&input);
                b["input"] = a.clone().unwrap_or(json!({}));
                calls.push(Call { id: b["id"].as_str().unwrap_or("").into(), name: b["name"].as_str().unwrap_or("").into(), args: a });
            }
            _ => {}
        }
    }
    // The API does not accept empty text back.
    blocks.retain(|b| b["type"] != "text" || !b["text"].as_str().unwrap_or("").trim().is_empty());
    let stop = match stop.as_str() { "refusal" => Stop::Refused, "max_tokens" | "model_context_window_exceeded" => Stop::Length, "pause_turn" => Stop::Paused, _ => Stop::Done };
    Ok(Turn { text, calls, raw: Some(blocks.into()), stop, usage, effort_refused: false, container })
}

// ---- OpenAI and everything compatible with it

fn functions(tools: &[Tool]) -> Vec<Value> {
    tools.iter().map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.schema } })).collect()
}

/// `text_args`: OpenAI wants arguments as a string, Ollama as an object.
fn chat_messages(r: &Request, text_args: bool) -> Vec<Value> {
    let mut out = vec![json!({ "role": "system", "content": r.system })];
    for m in r.messages {
        match m {
            Msg::User(t) => out.push(json!({ "role": "user", "content": t })),
            // OpenAI and those like it take a list of parts; Ollama takes the images beside the text.
            Msg::UserImages { text, images } if text_args => {
                let mut c = vec![json!({ "type": "text", "text": if text.trim().is_empty() { "(see the attached image)" } else { text } })];
                c.extend(images.iter().map(|i| json!({ "type": "image_url", "image_url": { "url": format!("data:{};base64,{}", i.mime, i.data) } })));
                out.push(json!({ "role": "user", "content": c }));
            }
            Msg::UserImages { text, images } => out.push(json!({ "role": "user", "content": text, "images": images.iter().map(|i| &i.data).collect::<Vec<_>>() })),
            Msg::Assistant { text, calls, raw } => {
                let mut v = json!({ "role": "assistant", "content": text });
                if !calls.is_empty() {
                    v["tool_calls"] = calls.iter().map(|c| {
                        let a = c.args.clone().unwrap_or(json!({}));
                        json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": if text_args { a.to_string().into() } else { a } } })
                    }).collect();
                }
                if let Some(raw) = raw {
                    for k in ["reasoning_content", "reasoning_details"] { if !raw[k].is_null() { v[k] = raw[k].clone(); } }
                    for (i, x) in raw["extra"].as_array().into_iter().flatten().enumerate() { if !x.is_null() { v["tool_calls"][i]["extra_content"] = x.clone(); } }
                }
                out.push(v);
            }
            Msg::Results(rs) => out.extend(rs.iter().map(|t| json!({ "role": "tool", "tool_call_id": t.id, "tool_name": t.name, "content": t.content }))),
        }
    }
    if text_args { for m in &mut out { if let Some(o) = m.as_object_mut() { o.remove("tool_name"); } } }
    out
}

fn openai_body(r: &Request) -> Value {
    let mut b = json!({ "model": r.model, "stream": true, "stream_options": { "include_usage": true }, "messages": chat_messages(r, true), "tools": functions(r.tools) });
    if let Some(e) = r.effort { b["reasoning_effort"] = e.into(); }
    b
}

async fn openai(mut l: Lines, emit: &mut impl FnMut(Event)) -> std::result::Result<Turn, Fail> {
    let (mut text, mut refusal, mut reason, mut usage) = (String::new(), false, String::new(), Usage::default());
    let mut calls: Vec<(String, String, String, Value)> = vec![];
    let (mut thought, mut details): (Value, Vec<Value>) = (json!({}), vec![]);
    while let Some(v) = l.json().await? {
        if let Some(u) = v["usage"].as_object() {
            let n = |k: &str| u.get(k).and_then(Value::as_i64).unwrap_or(0);
            usage = Usage { input: n("prompt_tokens"), output: n("completion_tokens"), cached: v["usage"]["prompt_tokens_details"]["cached_tokens"].as_i64().unwrap_or(0) };
        }
        let c = &v["choices"][0];
        let d = &c["delta"];
        // Mistral sends a list while it thinks, with the thinking and the answer as separate pieces.
        let pieces = d["content"].as_array().into_iter().flatten().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str());
        for t in d["content"].as_str().into_iter().chain(pieces) { text.push_str(t); emit(Event::Text(t)); }
        add(&mut thought, "reasoning_content", &d["reasoning_content"]);
        for piece in d["reasoning_details"].as_array().into_iter().flatten() { join(&mut details, piece); }
        refusal |= d["refusal"].is_string();
        for t in d["tool_calls"].as_array().into_iter().flatten() {
            // Some servers leave out the index and send each call whole.
            let i = t["index"].as_u64().map_or(calls.len(), |i| i as usize);
            if i > 64 { return Err(AppError::bad("The AI asked for too many things at once.").into()); }
            while calls.len() <= i { calls.push(Default::default()); }
            let s = |v: &Value| v.as_str().unwrap_or("").to_string();
            let f = &t["function"];
            if calls[i].0.is_empty() { calls[i].0 = s(&t["id"]); }
            calls[i].1.push_str(&s(&f["name"]));
            calls[i].2.push_str(&if f["arguments"].is_object() { f["arguments"].to_string() } else { s(&f["arguments"]) });
            if !t["extra_content"].is_null() { calls[i].3 = t["extra_content"].clone(); }
        }
        if let Some(f) = c["finish_reason"].as_str() { reason = f.into(); }
    }
    if reason.is_empty() { return Err(cut()); }
    calls.retain(|c| !c.1.is_empty());
    // Some providers refuse the next step of an answer unless their own notes come back with it.
    let extra: Vec<Value> = calls.iter().map(|c| c.3.clone()).collect();
    if extra.iter().any(|x| !x.is_null()) { thought["extra"] = extra.into(); }
    if !details.is_empty() { thought["reasoning_details"] = details.into(); }
    let raw = thought.as_object().is_some_and(|o| !o.is_empty()).then_some(thought);
    let calls = calls.into_iter().enumerate().map(|(i, (id, name, a, _))| Call { id: if id.is_empty() { format!("call_{i}") } else { id }, name, args: args(&a) }).collect();
    let stop = match reason.as_str() { "length" => Stop::Length, "content_filter" => Stop::Refused, _ if refusal => Stop::Refused, _ => Stop::Done };
    Ok(Turn { text, calls, raw, stop, usage, effort_refused: false, container: None })
}

/// Puts the streamed pieces of one reasoning block back together.
fn join(all: &mut Vec<Value>, piece: &Value) {
    let Some(last) = all.last_mut().filter(|l| l["type"] == piece["type"] && l["index"] == piece["index"]) else { return all.push(piece.clone()) };
    for (k, v) in piece.as_object().into_iter().flatten() {
        if matches!(k.as_str(), "text" | "summary" | "data") { add(last, k, v); } else if !v.is_null() { last[k] = v.clone(); }
    }
}

/// Sends one short message the way a real question goes, with a tool, and returns whether the model took the effort.
pub async fn check(http: &Client, p: &Provider, model: &str, effort: &str) -> Result<bool> {
    let tools = [Tool { name: "look_up", description: "Looks something up. Not needed for this message.", schema: json!({ "type": "object", "properties": { "what": { "type": "string" } }, "required": ["what"] }) }];
    let messages = [Msg::User("Reply with the single word: ready".into())];
    let r = Request { model, effort: Some(effort), system: "This is a connection test.", tools: &tools, messages: &messages, ..Default::default() };
    let t = tokio::time::timeout(Duration::from_secs(180), stream(http, p, &r, |_| {})).await.map_err(|_| AppError::bad("The model took too long to answer a test message."))??;
    Ok(!t.effort_refused)
}

// ---- Ollama

fn ollama_body(r: &Request) -> Value {
    // Ollama's own default window is small and silently drops the start of a longer prompt.
    let mut b = json!({ "model": r.model, "stream": true, "messages": chat_messages(r, false), "tools": functions(r.tools), "options": { "num_ctx": 16_384 } });
    if let Some(e) = r.effort { b["think"] = e.into(); }
    b
}

async fn ollama(mut l: Lines, emit: &mut impl FnMut(Event)) -> std::result::Result<Turn, Fail> {
    let (mut text, mut calls) = (String::new(), vec![]);
    while let Some(v) = l.json().await? {
        if let Some(t) = v["message"]["content"].as_str() { text.push_str(t); emit(Event::Text(t)); }
        for c in v["message"]["tool_calls"].as_array().into_iter().flatten() {
            let f = &c["function"];
            let a = if f["arguments"].is_string() { args(f["arguments"].as_str().unwrap_or("")) } else { Some(f["arguments"].clone()).filter(Value::is_object).or(Some(Value::Object(Map::new()))) };
            let id = c["id"].as_str().map_or_else(|| format!("call_{}", calls.len()), Into::into);
            calls.push(Call { id, name: f["name"].as_str().unwrap_or("").into(), args: a });
        }
        if v["done"] == true {
            let n = |k: &str| v[k].as_i64().unwrap_or(0);
            let stop = if v["done_reason"] == "length" { Stop::Length } else { Stop::Done };
            return Ok(Turn { text, calls, raw: None, stop, usage: Usage { input: n("prompt_eval_count"), cached: 0, output: n("eval_count") }, effort_refused: false, container: None });
        }
    }
    Err(cut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_go_in_each_providers_shape() {
        let m = [Msg::UserImages { text: "What is this?".into(), images: vec![Image { mime: "image/png".into(), data: "AAAA".into() }] }];
        let r = Request { model: "m", effort: None, system: "s", tools: &[], messages: &m, ..Default::default() };
        let a = anthropic_body(&r);
        assert_eq!(a["messages"][0]["content"][0]["source"]["data"], "AAAA");
        assert_eq!(a["messages"][0]["content"][1]["text"], "What is this?");
        let o = openai_body(&r);
        assert_eq!(o["messages"][1]["content"][1]["image_url"]["url"], "data:image/png;base64,AAAA");
        let l = ollama_body(&r);
        assert_eq!(l["messages"][1]["images"][0], "AAAA");
        assert_eq!(l["messages"][1]["content"], "What is this?");
    }
    use axum::{Json, Router, body::Body, extract::State, http::StatusCode, response::IntoResponse, routing::post};
    use std::sync::{Arc, Mutex};

    /// Serves the given replies in order, a few bytes at a time, and records each request.
    type Seen = Arc<Mutex<(Vec<(u16, String)>, Vec<Value>)>>;
    async fn serve(replies: Vec<(u16, String)>) -> (String, Seen) {
        let st: Seen = Arc::new(Mutex::new((replies, vec![])));
        async fn reply(State(s): State<Seen>, Json(b): Json<Value>) -> impl IntoResponse {
            let mut s = s.lock().unwrap();
            s.1.push(b);
            let (code, text) = s.0.remove(0);
            let bits: Vec<std::result::Result<Vec<u8>, std::io::Error>> = text.into_bytes().chunks(7).map(|c| Ok(c.to_vec())).collect();
            (StatusCode::from_u16(code).unwrap(), Body::from_stream(futures_util::stream::iter(bits)))
        }
        let app = Router::new().route("/{*p}", post(reply)).with_state(st.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (url, st)
    }
    async fn run(kind: Kind, replies: Vec<(u16, String)>, msgs: &[Msg]) -> (Result<Turn>, String, Vec<Value>) {
        let (base_url, st) = serve(replies).await;
        let p = Provider { kind, base_url, key: Some("k".into()) };
        let tools = [Tool { name: "run_query", description: "d", schema: json!({ "type": "object" }) }];
        let mut shown = String::new();
        let t = stream(&Client::new(), &p, &Request { model: "claude-opus-5-5", effort: Some("medium"), system: "sys", tools: &tools, messages: msgs, ..Default::default() }, |e| if let Event::Text(t) = e { shown.push_str(t) }).await;
        let seen = st.lock().unwrap().1.clone();
        (t, shown, seen)
    }
    fn sse(events: &[Value]) -> String { events.iter().map(|e| format!("event: x\ndata: {e}\n\n")).collect() }
    fn claude() -> String {
        sse(&[json!({"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":90,"cache_creation_input_tokens":5}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}), json!({"type":"ping"}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Café "}}), json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"ok"}}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t1","name":"run_query","input":{}}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"sql\":"}}), json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"\"select 1\"}"}}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":7}}), json!({"type":"message_stop"})])
    }

    #[tokio::test]
    async fn anthropic_searches_the_web_on_its_side() {
        let paused = sse(&[json!({"type":"message_start","message":{"usage":{"input_tokens":5}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"usd idr rate\"}"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[{"type":"web_search_result","title":"Rates","url":"https://x.com/r","encrypted_content":"e","page_age":null}]}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"About 16,200."}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://x.com/r","title":"Rates","encrypted_index":"i","cited_text":"16,200"}}}),
            json!({"type":"content_block_stop","index":2}),
            json!({"type":"message_delta","delta":{"stop_reason":"pause_turn","container":{"id":"cont_1"}},"usage":{"output_tokens":3}}), json!({"type":"message_stop"})]);
        let (base_url, st) = serve(vec![(200, paused.clone()), (200, paused)]).await;
        let p = Provider { kind: Kind::Anthropic, base_url, key: Some("k".into()) };
        let web = Native { sites: Sites::Only, domains: vec!["x.com".into()], fetch: true };
        let question = [Msg::User("rate?".into())];
        let mut events = vec![];
        let t = stream(&Client::new(), &p, &Request { model: "claude-sonnet-5", system: "s", messages: &question, web: Some(&web), ..Default::default() }, |e| events.push(format!("{e:?}"))).await.unwrap();
        assert_eq!(events, [r#"WebStart { id: "srvtoolu_1", search: true, what: "usd idr rate" }"#,
            r#"WebDone { id: "srvtoolu_1", search: true, found: [Found { title: "Rates", url: "https://x.com/r" }], error: None }"#, r#"Text("About 16,200.")"#]);
        assert_eq!((t.stop, t.container.as_deref(), t.text.as_str()), (Stop::Paused, Some("cont_1"), "About 16,200."));
        let raw = t.raw.clone().unwrap();
        assert_eq!(raw[0]["input"], json!({ "query": "usd idr rate" }));
        assert_eq!(raw[2]["citations"][0]["cited_text"], "16,200");
        let sent = st.lock().unwrap().1[0].clone();
        assert_eq!(sent["tools"], json!([{ "type": "web_search_20260318", "name": "web_search", "max_uses": 5, "allowed_domains": ["x.com"] }, { "type": "web_fetch_20260318", "name": "web_fetch", "max_uses": 5, "allowed_domains": ["x.com"] }]));
        // Asked again, it goes on in the same place, with everything it did so far.
        let again = [Msg::User("rate?".into()), Msg::Assistant { text: t.text, calls: t.calls, raw: t.raw }];
        stream(&Client::new(), &p, &Request { model: "claude-sonnet-5", system: "s", messages: &again, web: Some(&web), container: Some("cont_1"), ..Default::default() }, |_| {}).await.unwrap();
        let sent = st.lock().unwrap().1[1].clone();
        assert_eq!(sent["container"], "cont_1");
        assert_eq!(sent["messages"][1]["content"], raw);
    }

    #[test]
    fn older_models_get_the_plain_web_tools() {
        for m in ["claude-sonnet-5", "claude-opus-4-6", "claude-haiku-5-5", "claude-fable-5-2", "claude-opus-5-5"] { assert!(sifts(m), "{m}"); }
        for m in ["claude-haiku-4-5", "claude-sonnet-4-20250514", "claude-3-7-sonnet-latest", "claude-opus-4-1"] { assert!(!sifts(m), "{m}"); }
        let (found, error) = web_result(&json!({ "type": "web_search_tool_result", "content": { "type": "web_search_tool_result_error", "error_code": "max_uses_exceeded" } }));
        assert!(found.is_empty() && error.unwrap().contains("as much as one answer allows"));
        let (found, _) = web_result(&json!({ "type": "web_fetch_tool_result", "content": { "type": "web_fetch_result", "url": "https://a.org", "content": { "type": "document", "title": "A page" } } }));
        assert_eq!(found, [Found { title: "A page".into(), url: "https://a.org".into() }]);
    }

    #[tokio::test]
    async fn anthropic_turn() {
        let (t, shown, seen) = run(Kind::Anthropic, vec![(529, "{}".into()), (200, claude())], &[Msg::User("hi".into())]).await;
        let t = t.unwrap();
        assert_eq!((shown.as_str(), t.text.as_str(), seen.len()), ("Café ok", "Café ok", 2));
        assert_eq!(t.calls[0].args, Some(json!({ "sql": "select 1" })));
        assert_eq!((t.usage.input, t.usage.cached, t.usage.output), (105, 90, 7));
        assert_eq!(seen[1]["fallbacks"], "default");
        assert!(seen[1].get("temperature").is_none());
        // Thinking goes back exactly as it came, in the same turn.
        let again = [Msg::User("hi".into()), Msg::Assistant { text: t.text, calls: t.calls, raw: t.raw }, Msg::Results(vec![ToolResult { id: "t1".into(), name: "run_query".into(), content: "x".into(), error: false }])];
        let (_, _, seen) = run(Kind::Anthropic, vec![(200, claude())], &again).await;
        assert_eq!(seen[0]["messages"][1]["content"][0], json!({ "type": "thinking", "thinking": "", "signature": "sig" }));
        assert_eq!(seen[0]["messages"][2]["content"][0]["tool_use_id"], "t1");
    }

    #[tokio::test]
    async fn openai_turn() {
        let body = sse(&[json!({"choices":[{"delta":{"content":"Hi"}}]}),
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"run_query","arguments":"{\"sql\""}},{"index":1,"id":"b","function":{"name":"run_query","arguments":"{bad"}}]}}]}),
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":":\"s\"}"}}]},"finish_reason":"tool_calls"}]}),
            json!({"choices":[],"usage":{"prompt_tokens":5,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":3}}})]) + "data: [DONE]\n\n";
        let (t, shown, seen) = run(Kind::Compatible, vec![(200, body)], &[Msg::User("hi".into())]).await;
        let t = t.unwrap();
        assert_eq!(shown, "Hi");
        assert_eq!((t.calls[0].args.clone(), t.calls[1].args.clone(), t.usage.cached), (Some(json!({"sql":"s"})), None, 3));
        assert_eq!((&seen[0]["messages"][0]["role"], &seen[0]["reasoning_effort"]), (&json!("system"), &json!("medium")));
    }

    #[tokio::test]
    async fn effort_is_left_out_when_refused() {
        let ok = sse(&[json!({"choices":[{"delta":{"content":"Hi"},"finish_reason":"stop"}]})]);
        for code in [400, 422] {
            let (t, _, seen) = run(Kind::Compatible, vec![(code, "{}".into()), (200, ok.clone())], &[]).await;
            assert!(t.unwrap().effort_refused && seen[1].get("reasoning_effort").is_none());
        }
        let (t, _, seen) = run(Kind::Anthropic, vec![(400, "{}".into()), (400, "{}".into())], &[]).await;
        assert!(t.is_err() && seen.len() == 2);
        assert_eq!((&seen[0]["output_config"]["effort"], &seen[0]["max_tokens"], &seen[1]["max_tokens"]), (&json!("medium"), &json!(64_000), &json!(16_000)));
        assert!(seen[1].get("output_config").is_none());
    }

    #[tokio::test]
    async fn notes_go_back_with_the_next_step() {
        let body = sse(&[json!({"choices":[{"delta":{"content":[{"type":"thinking","thinking":[{"type":"text","text":"hmm"}]},{"type":"text","text":"Hi"}],"reasoning_content":"a"}}]}),
            json!({"choices":[{"delta":{"reasoning_content":"b","reasoning_details":[{"type":"reasoning.text","index":0,"text":"x"}]}}]}),
            json!({"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.text","index":0,"text":"y","signature":"s"}]}}]}),
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"run_query","arguments":"{}"},"extra_content":{"google":{"thought_signature":"sig"}}}]},"finish_reason":"tool_calls"}]})]);
        let (t, shown, _) = run(Kind::Compatible, vec![(200, body.clone())], &[]).await;
        let t = t.unwrap();
        assert_eq!(shown, "Hi");
        let (_, _, seen) = run(Kind::Compatible, vec![(200, body)], &[Msg::Assistant { text: t.text, calls: t.calls, raw: t.raw }]).await;
        let m = &seen[0]["messages"][1];
        assert_eq!((&m["reasoning_content"], &m["tool_calls"][0]["extra_content"]["google"]["thought_signature"]), (&json!("ab"), &json!("sig")));
        assert_eq!(m["reasoning_details"], json!([{"type":"reasoning.text","index":0,"text":"xy","signature":"s"}]));
    }

    #[tokio::test]
    async fn ollama_turn() {
        let body = [json!({"message":{"content":"A"},"done":false}), json!({"message":{"content":"","tool_calls":[{"function":{"name":"run_query","arguments":{"sql":"s"}}}]},"done":false}),
            json!({"message":{"content":"B"},"done":true,"done_reason":"stop","eval_count":4})].map(|v| v.to_string()).join("\n");
        let (t, shown, _) = run(Kind::Ollama, vec![(200, body)], &[Msg::User("hi".into())]).await;
        let t = t.unwrap();
        assert_eq!((shown.as_str(), t.calls.len(), t.usage.output), ("AB", 1, 4));
    }

    #[tokio::test]
    async fn dropped_streams_retry_only_before_text() {
        let half = sse(&[json!({"choices":[{"delta":{"content":"Hi"}}]})]);
        let whole = sse(&[json!({"choices":[{"delta":{"content":"Hi"},"finish_reason":"stop"}]})]);
        let (t, shown, seen) = run(Kind::Openai, vec![(200, sse(&[json!({"choices":[]})])), (200, whole.clone())], &[]).await;
        assert!(t.is_ok() && shown == "Hi" && seen.len() == 2);
        let (t, shown, seen) = run(Kind::Openai, vec![(200, half), (200, whole)], &[]).await;
        assert!(t.is_err() && shown == "Hi" && seen.len() == 1);
        let (t, _, seen) = run(Kind::Openai, vec![(401, "{}".into())], &[]).await;
        assert!(t.unwrap_err().1.contains("key") && seen.len() == 1);
    }
}
