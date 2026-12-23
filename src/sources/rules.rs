//! Privacy rules an admin sets for a whole source. Two kinds are enforced by Elmu on every result,
//! after it is fetched and before the AI or the person sees it; the third is guidance the AI is told to follow.
use super::{MASK, Rows};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_RULES: usize = 20;
const MAX_TEXT: usize = 500;
const MAX_PATTERN: usize = 200;
const MAX_NAMES: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detect { Email, Phone, Card, Iban, Ip, Custom }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Rule {
    /// Text that looks like this is replaced, in any column.
    Values { detect: Detect, #[serde(default)] pattern: String, #[serde(default = "yes")] on: bool },
    /// Whole columns, or document fields, whose name matches one of these. `*` stands for anything.
    Columns { names: Vec<String>, #[serde(default = "yes")] on: bool },
    /// Told to the AI as a rule it must follow. Not enforced by Elmu.
    Guide { text: String, #[serde(default = "yes")] on: bool },
}
fn yes() -> bool { true }

impl Rule {
    fn on(&self) -> bool { match self { Rule::Values { on, .. } | Rule::Columns { on, .. } | Rule::Guide { on, .. } => *on } }

    /// One line for the AI, so it knows what it will not see and why.
    pub fn describe(&self) -> Option<String> {
        if !self.on() { return None; }
        Some(match self {
            Rule::Values { detect, .. } => format!("Elmu replaces {} in every result with “{MASK}”.", match detect {
                Detect::Email => "email addresses", Detect::Phone => "phone numbers", Detect::Card => "payment card numbers",
                Detect::Iban => "bank account numbers (IBAN)", Detect::Ip => "IP addresses", Detect::Custom => "text matching a pattern the admin set",
            }),
            Rule::Columns { names, .. } => format!("Elmu replaces every value in result columns or fields named {} with “{MASK}”. Do not rename these columns to get around it.", names.join(", ")),
            Rule::Guide { text, .. } => format!("Rule: {}", one_line(text)),
        })
    }
}

fn one_line(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

/// Checks and tidies the rules an admin sent.
pub fn clean(rules: Vec<Rule>) -> Result<Vec<Rule>, String> {
    if rules.len() > MAX_RULES { return Err(format!("A source can have at most {MAX_RULES} rules.")); }
    rules.into_iter().map(|r| Ok(match r {
        Rule::Values { detect, pattern, on } => {
            let pattern = if detect == Detect::Custom { pattern.trim().to_string() } else { String::new() };
            if detect == Detect::Custom {
                if pattern.is_empty() { return Err("Write the pattern to look for.".into()); }
                if pattern.len() > MAX_PATTERN { return Err(format!("A pattern can be at most {MAX_PATTERN} characters.")); }
                compile(&pattern).map_err(|_| format!("“{pattern}” is not a pattern Elmu can read. Use a regular expression such as EMP-\\d{{5}}."))?;
            }
            Rule::Values { detect, pattern, on }
        }
        Rule::Columns { names, on } => {
            let names: Vec<String> = names.iter().flat_map(|n| n.split(',')).map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
            if names.is_empty() { return Err("Write at least one column name.".into()); }
            if names.len() > MAX_NAMES || names.iter().any(|n| n.len() > 60) { return Err(format!("Use at most {MAX_NAMES} names of up to 60 characters.")); }
            if names.iter().any(|n| n.chars().all(|c| c == '*')) { return Err("A name of only * would hide every column. Pause the source instead.".into()); }
            Rule::Columns { names, on }
        }
        Rule::Guide { text, on } => {
            let text = text.trim().to_string();
            if text.is_empty() { return Err("Write the rule for the AI.".into()); }
            if text.chars().count() > MAX_TEXT { return Err(format!("A rule can be at most {MAX_TEXT} characters.")); }
            Rule::Guide { text, on }
        }
    })).collect()
}

fn compile(p: &str) -> Result<Regex, regex::Error> { RegexBuilder::new(p).size_limit(1 << 20).dfa_size_limit(1 << 20).build() }

fn detector(d: Detect, custom: &str) -> Option<Regex> {
    let p = match d {
        Detect::Email => r"(?i)[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}",
        // Grouped digits, so plain amounts and dates like 2026-01-31 are left alone.
        Detect::Phone => r"\+\d[\d\s().-]{6,}\d|\(\d{2,4}\)\s?\d{3,4}[\s.-]?\d{3,4}|\b\d{3,4}[\s.-]\d{3,4}[\s.-]\d{3,4}\b",
        Detect::Card => r"\b(?:\d[ -]?){12,18}\d\b",
        Detect::Iban => r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]){11,30}\b",
        Detect::Ip => r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b",
        Detect::Custom => custom,
    };
    compile(p).ok()
}

/// Payment card numbers pass the Luhn check; most other long numbers do not.
fn luhn(s: &str) -> bool {
    let d: Vec<u32> = s.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&d.len()) { return false; }
    d.iter().rev().enumerate().map(|(i, &n)| if i % 2 == 1 { let m = n * 2; if m > 9 { m - 9 } else { m } } else { n }).sum::<u32>() % 10 == 0
}

fn glob(pattern: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 { return name == pattern; }
    let mut at = 0;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() { continue; }
        if i == 0 { if !name.starts_with(p) { return false; } at = p.len(); continue; }
        if i == parts.len() - 1 { return name.len() >= at + p.len() && name[at..].ends_with(p); }
        match name[at..].find(p) { Some(j) => at += j + p.len(), None => return false }
    }
    true
}

/// Rules ready to run against results.
pub struct Applied { values: Vec<(Detect, Regex)>, names: Vec<String> }

impl Applied {
    pub fn new(rules: &[Rule]) -> Self {
        let mut a = Applied { values: vec![], names: vec![] };
        for r in rules.iter().filter(|r| r.on()) {
            match r {
                Rule::Values { detect, pattern, .. } => if let Some(re) = detector(*detect, pattern) { a.values.push((*detect, re)); },
                Rule::Columns { names, .. } => a.names.extend(names.iter().cloned()),
                Rule::Guide { .. } => {}
            }
        }
        // Longer, stricter shapes first, so a phone number is never found inside a card number.
        a.values.sort_by_key(|(d, _)| match d { Detect::Card => 0, Detect::Iban => 1, Detect::Email => 2, Detect::Ip => 3, Detect::Phone => 4, Detect::Custom => 5 });
        a
    }
    /// Marks the columns, or document fields, that a rule hides as masked. The database then masks them
    /// itself, so no alias, expression or count can reach the real values.
    pub fn mask_tables(&self, tables: &mut [super::Table]) {
        if self.names.is_empty() { return; }
        for c in tables.iter_mut().flat_map(|t| t.columns.iter_mut()) {
            // A document's field is written with its path, and a record's fields are named inside its type. A record can
            // only be masked whole, and so is one whose type was too long to keep.
            let inside = || c.name.rsplit('.').next().is_some_and(|n| self.hides(n))
                || (c.kind.contains("STRUCT") && (c.kind.ends_with('…') || c.kind.split(|x: char| !x.is_alphanumeric() && x != '_').any(|w| !w.is_empty() && self.hides(w))));
            if self.hides(&c.name) || inside() { c.masked = true; }
        }
    }
    /// Text with every value the rules hide replaced, such as a document before it is stored.
    pub fn mask_text(&self, s: &str) -> String { self.text(s).unwrap_or_else(|| s.to_string()) }
    pub fn is_empty(&self) -> bool { self.values.is_empty() && self.names.is_empty() }
    fn hides(&self, name: &str) -> bool { self.names.iter().any(|p| glob(p, name)) }

    /// Masks what the rules say, and returns how many values were changed.
    pub fn apply(&self, rows: &mut Rows) -> usize {
        if self.is_empty() { return 0; }
        let whole: Vec<bool> = rows.columns.iter().map(|c| self.hides(c)).collect();
        let mut n = 0;
        for row in &mut rows.rows {
            for (i, v) in row.iter_mut().enumerate() {
                if whole.get(i) == Some(&true) {
                    if !v.is_null() && v.as_str() != Some(MASK) { *v = Value::String(MASK.into()); n += 1; }
                } else { n += self.value(v); }
            }
        }
        n
    }

    fn value(&self, v: &mut Value) -> usize {
        match v {
            Value::String(s) => match self.text(s) { Some(t) => { *s = t; 1 } None => 0 },
            Value::Array(a) => a.iter_mut().map(|x| self.value(x)).sum(),
            Value::Object(o) => o.iter_mut().map(|(k, x)| {
                if self.hides(k) { if x.is_null() || x.as_str() == Some(MASK) { 0 } else { *x = Value::String(MASK.into()); 1 } } else { self.value(x) }
            }).sum(),
            // Numbers are left alone: amounts and ids would be hidden by mistake far too often.
            _ => 0,
        }
    }

    fn text(&self, s: &str) -> Option<String> {
        let mut out = s.to_string();
        let mut changed = false;
        for (d, re) in &self.values {
            if !re.is_match(&out) { continue; }
            let next = re.replace_all(&out, |c: &regex::Captures| {
                if *d == Detect::Card && !luhn(&c[0]) { c[0].to_string() } else { changed = true; MASK.to_string() }
            }).into_owned();
            out = next;
        }
        changed.then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(rules: Vec<Rule>, columns: &[&str], rows: Vec<Vec<Value>>) -> (Rows, usize) {
        let mut r = Rows { columns: columns.iter().map(|c| c.to_string()).collect(), rows, truncated: false };
        let n = Applied::new(&clean(rules).unwrap()).apply(&mut r);
        (r, n)
    }
    fn values(d: Detect) -> Rule { Rule::Values { detect: d, pattern: String::new(), on: true } }

    #[test]
    fn hides_what_it_should_and_leaves_the_rest() {
        let (r, n) = run(vec![values(Detect::Email), values(Detect::Phone), values(Detect::Card), values(Detect::Ip)], &["a"], vec![
            vec![json!("write to ayu@example.co.id today")],
            vec![json!("call +1 555 0142 or (021) 555-1234")],
            vec![json!("card 4111 1111 1111 1111")],
            vec![json!("from 10.0.0.12")],
            vec![json!("2026-01-31")],
            vec![json!("order 1234567890123")],
            vec![json!(4111111111111111u64)],
        ]);
        let got: Vec<&Value> = r.rows.iter().map(|x| &x[0]).collect();
        assert_eq!(got[0], &json!(format!("write to {MASK} today")));
        assert_eq!(got[1], &json!(format!("call {MASK} or {MASK}")));
        assert_eq!(got[2], &json!(format!("card {MASK}")));
        assert_eq!(got[3], &json!(format!("from {MASK}")));
        assert_eq!(got[4], &json!("2026-01-31"));
        assert_eq!(got[5], &json!("order 1234567890123"), "not a card: fails the Luhn check");
        assert_eq!(got[6], &json!(4111111111111111u64), "numbers are left alone");
        assert_eq!(n, 4);
    }

    #[test]
    fn columns_and_fields_by_name() {
        let rule = Rule::Columns { names: vec!["*salary*, ssn".into()], on: true };
        let (r, _) = run(vec![rule], &["Base_Salary", "team", "info"], vec![
            vec![json!(5000), json!("Ops"), json!({ "ssn": "123", "pets": 2, "inner": { "salary_band": "B" } })],
            vec![Value::Null, json!("Ops"), json!(null)],
        ]);
        assert_eq!(r.rows[0], vec![json!(MASK), json!("Ops"), json!({ "ssn": MASK, "pets": 2, "inner": { "salary_band": MASK } })]);
        assert_eq!(r.rows[1][0], Value::Null);
    }

    #[test]
    fn custom_patterns_and_switched_off_rules() {
        let custom = Rule::Values { detect: Detect::Custom, pattern: r"EMP-\d{5}".into(), on: true };
        let off = Rule::Values { detect: Detect::Email, pattern: String::new(), on: false };
        let (r, n) = run(vec![custom, off], &["a"], vec![vec![json!("EMP-00042 is a@b.co")]]);
        assert_eq!(r.rows[0][0], json!(format!("{MASK} is a@b.co")));
        assert_eq!(n, 1);
    }

    #[test]
    fn bad_rules_are_refused() {
        assert!(clean(vec![Rule::Values { detect: Detect::Custom, pattern: "(".into(), on: true }]).is_err());
        assert!(clean(vec![Rule::Columns { names: vec!["*".into()], on: true }]).is_err());
        assert!(clean(vec![Rule::Guide { text: "  ".into(), on: true }]).is_err());
        assert!(clean(vec![Rule::Guide { text: "ok".into(), on: true }; MAX_RULES + 1]).is_err());
        assert!(glob("emp_*_id", "emp_home_id") && glob("*name", "first_name") && !glob("*name", "names") && glob("ssn", "SSN"));
    }
}
