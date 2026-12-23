//! Files people attach to a question. Images go to the model as images; documents are turned into
//! text here, so every model can read them, whichever provider it comes from.
use std::io::{Cursor, Read};

pub const MAX_IMAGE: usize = 5 * 1024 * 1024;
pub const MAX_DOCUMENT: usize = 20 * 1024 * 1024;
/// Longest text kept from one document. About 25,000 tokens.
pub const MAX_TEXT: usize = 100_000;
const SHEET_ROWS: usize = 2_000;
const ZIP_PART: u64 = 50 * 1024 * 1024;

pub enum Upload { Image { mime: &'static str }, Document { text: String, cut: bool } }

/// The command that reads one document in a process of its own.
pub const APART: &str = "read-document";
/// Memory and time that process may take.
const APART_MEMORY: u64 = 1536 * 1024 * 1024;
const APART_SECONDS: u64 = 60;
const ODD: &str = "That file is too large or too unusual to read.";

/// The text of a document, cut to `max` characters. PDF and Office files are packed formats, and a small one can be made
/// to unpack into far more than this computer has. So each is read in a process of its own with a limit on memory and
/// time, and without Elmu's settings and secrets. A bad file ends that process and nothing else.
pub async fn text_safely(name: &str, bytes: &[u8], max: usize) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    static ONCE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let packed = bytes.starts_with(b"%PDF") || bytes.starts_with(b"PK\x03\x04") || name.to_ascii_lowercase().ends_with(".xls");
    if !packed || cfg!(test) {
        let (name, bytes) = (name.to_string(), bytes.to_vec());
        return tokio::task::spawn_blocking(move || text_of_capped(&name, &bytes, max)).await.unwrap_or_else(|_| Err(ODD.into()));
    }
    let _turn = ONCE.acquire().await;
    let broke = |e: std::io::Error| { tracing::error!("reading a document: {e}"); "That file could not be read.".to_string() };
    let mut child = tokio::process::Command::new(std::env::current_exe().map_err(broke)?).arg(APART).arg(max.to_string()).arg(name).env_clear().kill_on_drop(true)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(broke)?;
    let (mut to, mut from) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
    let got = tokio::time::timeout(std::time::Duration::from_secs(APART_SECONDS), async {
        // One that ends early closes its side. What it answered, if anything, is what counts.
        let _ = to.write_all(bytes).await;
        drop(to);
        let mut out = vec![];
        let _ = from.read_to_end(&mut out).await;
        (out, child.wait().await.is_ok_and(|s| s.success()))
    }).await;
    match got {
        Ok((out, true)) => match (out.first(), out.get(1..).and_then(|t| std::str::from_utf8(t).ok())) { (Some(b'y'), Some(t)) => Ok(t.into()), (Some(b'n'), Some(t)) => Err(t.into()), _ => Err(ODD.into()) },
        _ => Err(ODD.into()),
    }
}

/// The other side of [`text_safely`]: the document comes in, its text goes out, after a letter that says whether it worked.
pub fn apart() -> std::process::ExitCode {
    use std::io::Write;
    let args: Vec<String> = std::env::args().collect();
    let most = |what, n: u64| { let l = libc::rlimit { rlim_cur: n as _, rlim_max: n as _ }; unsafe { libc::setrlimit(what, &l) == 0 } };
    let limited = most(libc::RLIMIT_AS, APART_MEMORY) & most(libc::RLIMIT_CPU, APART_SECONDS);
    // Linux, where Elmu runs, always takes these. Elsewhere it is someone trying Elmu out.
    if !limited && cfg!(target_os = "linux") { return std::process::ExitCode::FAILURE; }
    let (Some(max), Some(name)) = (args.get(2).and_then(|n| n.parse().ok()), args.get(3)) else { return std::process::ExitCode::FAILURE };
    let mut bytes = vec![];
    if std::io::stdin().read_to_end(&mut bytes).is_err() { return std::process::ExitCode::FAILURE; }
    let (mark, text) = match text_of_capped(name, &bytes, max) { Ok(t) => (b"y", t), Err(e) => (b"n", e) };
    let mut out = std::io::stdout().lock();
    if out.write_all(mark).and_then(|_| out.write_all(text.as_bytes())).and_then(|_| out.flush()).is_ok() { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE }
}

/// Works out what a file is from its first bytes and its name, never from what the browser claims.
pub async fn read(name: &str, bytes: &[u8]) -> Result<Upload, String> {
    if bytes.is_empty() { return Err("That file is empty.".into()); }
    if let Some(mime) = image(bytes) {
        if bytes.len() > MAX_IMAGE { return Err("Images can be up to 5 MB.".into()); }
        return Ok(Upload::Image { mime });
    }
    if bytes.len() > MAX_DOCUMENT { return Err("Documents can be up to 20 MB.".into()); }
    let text = text_safely(name, bytes, MAX_TEXT + 1).await?;
    let cut = text.chars().count() > MAX_TEXT;
    Ok(Upload::Document { text: if cut { text.chars().take(MAX_TEXT).collect() } else { text }, cut })
}

/// The text of a document, tidied: PDF, Word, PowerPoint, Excel, HTML or plain text.
fn text_of(name: &str, bytes: &[u8]) -> Result<String, String> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let text = if bytes.starts_with(b"%PDF") { pdf(bytes)? }
        else if bytes.starts_with(b"PK\x03\x04") {
            match ext.as_str() {
                "docx" => office(bytes, |n| n == "word/document.xml", "p", "t")?,
                "pptx" => slides(bytes)?,
                "xlsx" | "xlsm" | "ods" => sheets(bytes)?,
                _ => return Err("Elmu reads PDF, Word, PowerPoint, Excel, CSV and text files.".into()),
            }
        }
        else if matches!(ext.as_str(), "xls") { sheets(bytes)? }
        else if let Ok(t) = std::str::from_utf8(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)) {
            if t.contains('\0') { return Err("That file is not text Elmu can read.".into()); }
            let t = t.replace("\r\n", "\n");
            if matches!(ext.as_str(), "html" | "htm") { html_text(&t) } else { t }
        } else { return Err("Elmu reads images, PDF, Word, PowerPoint, Excel, CSV and text files.".into()) };
    let text = tidy(&text);
    if text.trim().is_empty() { return Err("No text could be read from that file. If it is a scan, send it as an image instead.".into()); }
    Ok(text)
}

/// The text of a document, cut to at most `max` characters.
fn text_of_capped(name: &str, bytes: &[u8], max: usize) -> Result<String, String> {
    let t = text_of(name, bytes)?;
    Ok(if t.chars().count() > max { t.chars().take(max).collect() } else { t })
}

/// The words of a web page: scripts, styles and tags removed, block ends turned into line breaks.
fn html_text(h: &str) -> String {
    // ASCII only, so every position in `lower` is the same position in `h`.
    let lower = h.to_ascii_lowercase();
    let mut out = String::with_capacity(h.len() / 2);
    let mut i = 0;
    while i < h.len() {
        let rest = &lower[i..];
        if let Some((_, end)) = [("<script", "</script>"), ("<style", "</style>"), ("<noscript", "</noscript>"), ("<!--", "-->")].iter().find(|(t, _)| rest.starts_with(t)) {
            i += rest.find(end).map_or(rest.len(), |j| j + end.len());
            continue;
        }
        if rest.starts_with('<') {
            let end = rest.find('>').unwrap_or(rest.len());
            let close = (end + 1).min(rest.len());
            let tag = &rest[1..end];
            let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            if matches!(name.as_str(), "p" | "div" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "section" | "article" | "table" | "ul" | "ol") { out.push('\n'); }
            else if matches!(name.as_str(), "td" | "th") { out.push(' '); }
            i += close;
            continue;
        }
        let next = rest.find('<').unwrap_or(rest.len());
        out.push_str(&h[i..i + next]);
        i += next;
    }
    out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

/// SVG is left out on purpose: it can carry script.
fn image(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") { Some("image/png") }
    else if b.starts_with(b"\xFF\xD8\xFF") { Some("image/jpeg") }
    else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") { Some("image/gif") }
    else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" { Some("image/webp") }
    else { None }
}

fn tidy(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut blank = 0;
    for line in t.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() { blank += 1; if blank > 1 { continue; } } else { blank = 0; }
        out.push_str(l);
        out.push('\n');
    }
    out.trim().to_string()
}

fn pdf(bytes: &[u8]) -> Result<String, String> {
    // The PDF reader can panic on unusual files; that must not take the server down.
    let b = bytes.to_vec();
    std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&b))
        .map_err(|_| "That PDF could not be read.".to_string())?
        .map_err(|_| "That PDF could not be read. If it is protected with a password, remove the password first.".into())
}

fn archive(bytes: &[u8]) -> Result<zip::ZipArchive<Cursor<&[u8]>>, String> {
    zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "That file could not be opened.".to_string())
}
fn part(z: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, String> {
    let f = z.by_name(name).map_err(|_| "That file could not be opened.".to_string())?;
    let mut s = String::new();
    // A small file can unpack into a huge one, so reading stops at a limit.
    f.take(ZIP_PART).read_to_string(&mut s).map_err(|_| "That file could not be opened.".to_string())?;
    Ok(s)
}

/// Names come as bytes or text depending on the event; both are compared as text.
fn name<T: AsRef<[u8]> + ?Sized>(n: &T) -> &str { std::str::from_utf8(n.as_ref()).unwrap_or("") }

/// Text from Office XML: a new line after each paragraph, a tab between table cells.
fn xml_text(xml: &str, para: &str, text: &str) -> String {
    use quick_xml::{Reader, events::Event};
    let mut r = Reader::from_str(xml);
    let (mut out, mut inside) = (String::new(), false);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if name(e.local_name().as_ref()) == text => inside = true,
            Ok(Event::End(e)) => match name(e.local_name().as_ref()) {
                n if n == text => inside = false,
                n if n == para => out.push('\n'),
                "tc" => out.push('\t'),
                _ => {}
            },
            Ok(Event::Empty(e)) => match name(e.local_name().as_ref()) { "tab" => out.push('\t'), "br" => out.push('\n'), _ => {} },
            Ok(Event::Text(t)) if inside => out.push_str(&t.html_content()),
            Ok(Event::GeneralRef(g)) if inside => if let Ok(Some(c)) = g.resolve_char_ref() { out.push(c) } else {
                out.push_str(match name(g.as_ref()) { "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", _ => "" })
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn office(bytes: &[u8], pick: impl Fn(&str) -> bool, para: &str, text: &str) -> Result<String, String> {
    let mut z = archive(bytes)?;
    let names: Vec<String> = z.file_names().filter_map(|n| n.ok().map(|c| c.into_owned())).filter(|n| pick(n)).collect();
    let mut out = String::new();
    for n in names { out += &xml_text(&part(&mut z, &n)?, para, text); }
    Ok(out)
}

fn slides(bytes: &[u8]) -> Result<String, String> {
    let mut z = archive(bytes)?;
    let mut names: Vec<(u32, String)> = z.file_names().filter_map(|n| n.ok().map(|c| c.into_owned())).filter_map(|n| {
        let no = n.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse().ok()?;
        Some((no, n.to_string()))
    }).collect();
    names.sort();
    let mut out = String::new();
    for (no, n) in names { out += &format!("Slide {no}\n{}\n", xml_text(&part(&mut z, &n)?, "p", "t")); }
    Ok(out)
}

fn sheets(bytes: &[u8]) -> Result<String, String> {
    use calamine::{Data, Reader, open_workbook_auto_from_rs};
    let mut wb = open_workbook_auto_from_rs(Cursor::new(bytes.to_vec())).map_err(|_| "That spreadsheet could not be opened.".to_string())?;
    let (mut out, mut broken) = (String::new(), false);
    for name in wb.sheet_names() {
        // One sheet too large to hold does not take the others with it.
        let Ok(range) = wb.worksheet_range(&name) else { broken = true; continue };
        out += &format!("Sheet “{name}”\n");
        for row in range.rows().take(SHEET_ROWS) {
            let cells: Vec<String> = row.iter().map(|c| match c { Data::Empty => String::new(), d => d.to_string().replace(['\t', '\n'], " ") }).collect();
            if cells.iter().any(|c| !c.is_empty()) { out += &cells.join("\t"); out.push('\n'); }
        }
        if range.height() > SHEET_ROWS { out += &format!("(Only the first {SHEET_ROWS} of {} rows are shown.)\n", range.height()); }
        out.push('\n');
    }
    if broken && out.is_empty() { return Err(ODD.into()); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn web_pages_become_their_words() {
        let t = super::html_text("<html><head><style>p{x:1}</style><script>alert(1)</script></head><body><h1>Returns</h1><p>Within <b>30</b>&nbsp;days.</p><!-- hidden --></body></html>");
        assert!(t.contains("Returns") && t.contains("Within 30 days."), "{t}");
        assert!(!t.contains("alert") && !t.contains("hidden") && !t.contains("x:1"));
        // A tag that never ends.
        for odd in ["a <é", "<", "<é", "a <p", "é<b>ü</"] { super::html_text(odd); }
    }
    use super::*;
    use std::io::Write;

    fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
        for (n, body) in files { w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap(); w.write_all(body.as_bytes()).unwrap(); }
        w.finish().unwrap().into_inner()
    }
    fn read(name: &str, bytes: &[u8]) -> Result<Upload, String> { tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(super::read(name, bytes)) }
    fn text(r: Result<Upload, String>) -> String { match r { Ok(Upload::Document { text, .. }) => text, Ok(_) => "image".into(), Err(e) => format!("error: {e}") } }

    #[test]
    fn knows_images_by_their_bytes() {
        assert!(matches!(read("x.txt", b"\x89PNG\r\n\x1a\nrest"), Ok(Upload::Image { mime: "image/png" })));
        assert!(matches!(read("photo", b"\xFF\xD8\xFF\xE0"), Ok(Upload::Image { mime: "image/jpeg" })));
        // An SVG is text, never an image to show.
        assert_eq!(text(read("a.svg", b"<svg onload=alert(1)>")), "<svg onload=alert(1)>");
    }

    #[test]
    fn reads_word_and_powerpoint() {
        let doc = zipped(&[("word/document.xml", r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>Q3 plan</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Sales &amp; ops</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>12</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#)]);
        let t = text(read("plan.docx", &doc));
        assert!(t.starts_with("Q3 plan\nSales & ops"), "{t}");
        assert!(t.contains("12"));
        let deck = zipped(&[("ppt/slides/slide2.xml", "<p:sld xmlns:a=\"a\"><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:sld>"), ("ppt/slides/slide1.xml", "<p:sld xmlns:a=\"a\"><a:p><a:r><a:t>First</a:t></a:r></a:p></p:sld>")]);
        let t = text(read("deck.pptx", &deck));
        assert!(t.find("First").unwrap() < t.find("Second").unwrap(), "{t}");
    }

    #[test]
    fn reads_text_and_turns_down_the_rest() {
        assert_eq!(text(read("a.csv", b"\xEF\xBB\xBFa,b\r\n1,2\r\n")), "a,b\n1,2");
        assert!(text(read("a.bin", &[0, 159, 146, 150])).starts_with("error"));
        assert!(text(read("a.zip", &zipped(&[("x", "y")]))).starts_with("error"));
        assert!(text(read("e.txt", b"")).starts_with("error"));
        let long = "word ".repeat(30_000);
        assert!(matches!(read("long.txt", long.as_bytes()), Ok(Upload::Document { cut: true, .. })));
    }
}
