//! Reads a bash curl command, including the browsers' "Copy as cURL".
use base64::Engine;
use url::form_urlencoded::{byte_serialize, parse};

use super::{content_type, has_bare_key};
use crate::model::*;

pub fn looks_like(text: &str) -> bool {
    let text = text.strip_prefix("$ ").unwrap_or(text);
    text.strip_prefix("curl").is_some_and(|r| r.starts_with(|c: char| c.is_whitespace()) || r.starts_with(".exe "))
}

/// Splits like bash, without expanding anything. Stops where the command ends.
fn tokens(text: &str, warnings: &mut Vec<String>) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let mut word: Vec<u8> = vec![];
    let mut started = false;
    let mut chars = text.chars().peekable();
    let unterminated = || "The curl command has an unterminated quote.".to_string();
    let push = |word: &mut Vec<u8>, c: char| word.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        match c {
            '\\' if matches!(next, Some('\n' | '\r')) => {
                chars.next();
                if next == Some('\r') {
                    chars.next_if_eq(&'\n');
                }
                continue;
            }
            c if c.is_whitespace() => {
                if started {
                    out.push(String::from_utf8_lossy(&std::mem::take(&mut word)).into_owned());
                    started = false;
                }
                // The whole run at once, so that long runs stay cheap.
                let mut new_line = c == '\n';
                while let Some(c) = chars.next_if(|c| c.is_whitespace()) {
                    new_line |= c == '\n';
                }
                if new_line && chars.clone().take(5).eq("curl ".chars()) {
                    warnings.push("Only the first curl command was imported.".into());
                    break;
                }
                continue;
            }
            '|' | ';' => {
                warnings.push(format!("Everything from \"{c}\" on was ignored."));
                break;
            }
            '&' | '>' | '<' if !started || (c == '&' && next == Some('&')) || (c == '>' && word == b"2") => {
                if word == b"2" {
                    started = false;
                }
                warnings.push(format!("Everything from \"{c}\" on was ignored."));
                break;
            }
            '#' if !started => {
                while chars.next_if(|&c| c != '\n').is_some() {}
                continue;
            }
            '\\' => {
                if let Some(c) = chars.next() {
                    push(&mut word, c);
                }
            }
            '\'' => loop {
                match chars.next().ok_or_else(unterminated)? {
                    '\'' => break,
                    c => push(&mut word, c),
                }
            },
            '"' => loop {
                match chars.next().ok_or_else(unterminated)? {
                    '"' => break,
                    '\\' => match chars.next().ok_or_else(unterminated)? {
                        c @ ('"' | '\\' | '$' | '`') => push(&mut word, c),
                        '\n' => {}
                        c => {
                            word.push(b'\\');
                            push(&mut word, c);
                        }
                    },
                    c => push(&mut word, c),
                }
            },
            '$' if next == Some('\'') => {
                chars.next();
                ansi_c(&mut chars, &mut word).ok_or_else(unterminated)?;
            }
            c => push(&mut word, c),
        }
        started = true;
    }
    if started {
        out.push(String::from_utf8_lossy(&word).into_owned());
    }
    Ok(out)
}

/// The inside of $'...'. \x and octal escapes are bytes; \u escapes are characters.
fn ansi_c(chars: &mut std::iter::Peekable<std::str::Chars>, word: &mut Vec<u8>) -> Option<()> {
    fn number(chars: &mut std::iter::Peekable<std::str::Chars>, radix: u32, max: usize, first: u32) -> (u32, usize) {
        let (mut n, mut len) = (first, 0);
        while len < max {
            let Some(d) = chars.peek().and_then(|c| c.to_digit(radix)) else { break };
            chars.next();
            n = n * radix + d;
            len += 1;
        }
        (n, len)
    }
    let push = |word: &mut Vec<u8>, c: char| word.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    loop {
        match chars.next()? {
            '\'' => return Some(()),
            '\\' => match chars.next()? {
                'n' => word.push(b'\n'),
                't' => word.push(b'\t'),
                'r' => word.push(b'\r'),
                'a' => word.push(7),
                'b' => word.push(8),
                'e' | 'E' => word.push(27),
                'f' => word.push(12),
                'v' => word.push(11),
                'x' => word.push(number(chars, 16, 2, 0).0 as u8),
                d @ '0'..='7' => word.push(number(chars, 8, 2, d as u32 - '0' as u32).0 as u8),
                u @ ('u' | 'U') => {
                    let (mut n, _) = number(chars, 16, if u == 'u' { 4 } else { 8 }, 0);
                    // Surrogate pair written as two escapes.
                    let mut ahead = chars.clone();
                    if (0xD800..0xDC00).contains(&n) && ahead.next() == Some('\\') && ahead.next() == Some('u') {
                        let low = number(&mut ahead, 16, 4, 0).0;
                        if (0xDC00..0xE000).contains(&low) {
                            n = 0x10000 + ((n - 0xD800) << 10) + (low - 0xDC00);
                            *chars = ahead;
                        }
                    }
                    push(word, char::from_u32(n).unwrap_or('\u{fffd}'));
                }
                c @ ('\\' | '\'' | '"' | '?') => push(word, c),
                c => {
                    word.push(b'\\');
                    push(word, c);
                }
            },
            c => push(word, c),
        }
    }
}

/// Long name, short name, takes a value.
const FLAGS: &[(&str, char, bool)] = &[
    ("request", 'X', true), ("header", 'H', true), ("data", 'd', true), ("data-ascii", '\0', true), ("data-raw", '\0', true),
    ("data-binary", '\0', true), ("data-urlencode", '\0', true), ("json", '\0', true), ("form", 'F', true),
    ("form-string", '\0', true), ("user", 'u', true), ("cookie", 'b', true), ("user-agent", 'A', true), ("referer", 'e', true),
    ("url", '\0', true), ("upload-file", 'T', true), ("max-time", 'm', true), ("oauth2-bearer", '\0', true),
    ("get", 'G', false), ("head", 'I', false), ("insecure", 'k', false), ("location", 'L', false), ("compressed", '\0', false),
    ("output", 'o', true), ("write-out", 'w', true), ("connect-timeout", '\0', true), ("max-redirs", '\0', true),
    ("retry", '\0', true), ("dump-header", 'D', true), ("cookie-jar", 'c', true), ("proxy", 'x', true), ("cert", 'E', true),
    ("key", '\0', true), ("cacert", '\0', true), ("resolve", '\0', true), ("config", 'K', true),
    ("silent", 's', false), ("show-error", 'S', false), ("verbose", 'v', false), ("include", 'i', false), ("fail", 'f', false),
    ("globoff", 'g', false), ("no-buffer", 'N', false), ("http1.1", '\0', false), ("http2", '\0', false),
    ("remote-name", 'O', false), ("progress-bar", '#', false), ("range", 'r', true), ("proxy-user", 'U', true),
    ("retry-delay", '\0', true), ("retry-max-time", '\0', true), ("limit-rate", '\0', true), ("unix-socket", '\0', true),
    ("interface", '\0', true), ("ciphers", '\0', true), ("tls-max", '\0', true), ("aws-sigv4", '\0', true),
    ("connect-to", '\0', true), ("doh-url", '\0', true), ("noproxy", '\0', true), ("cert-type", '\0', true), ("pass", '\0', true),
];
/// Recognised, but they change what is sent and cannot be represented.
const UNSUPPORTED: &[&str] = &["proxy", "proxy-user", "cert", "key", "cacert", "resolve", "connect-to", "unix-socket", "aws-sigv4", "config"];

#[derive(Default)]
struct Parsed {
    method: Option<String>,
    urls: Vec<String>,
    headers: Vec<KeyValue>,
    /// The row that collects every -b.
    cookie: Option<usize>,
    data: Vec<String>,
    multipart: Vec<KeyValue>,
    file: Option<String>,
    upload: bool,
    json: bool,
    get: bool,
    head: bool,
}

pub fn import(text: &str) -> Result<ImportResult, String> {
    let mut warnings = vec![];
    let words = tokens(text.strip_prefix("$ ").unwrap_or(text), &mut warnings)?;
    let mut p = Parsed::default();
    let mut r = Request::default();
    r.auth.mode = AuthMode::None;
    r.settings.follow_redirects = false; // until -L
    let mut words = words.into_iter().skip(1);
    let mut options = true;
    while let Some(word) = words.next() {
        if options && word == "--" {
            options = false;
        } else if options && word.starts_with("--") {
            match FLAGS.iter().find(|f| f.0 == &word[2..]) {
                Some(&(name, _, true)) => match words.next() {
                    Some(v) => apply(name, v, &mut p, &mut r, &mut warnings),
                    None => warnings.push(format!("{word} has no value.")),
                },
                Some(&(name, _, false)) => apply(name, String::new(), &mut p, &mut r, &mut warnings),
                None => warnings.push(format!("Unknown option {word} was ignored.")),
            }
        } else if options && word.len() > 1 && word.starts_with('-') {
            for (i, short) in word.char_indices().skip(1) {
                match FLAGS.iter().find(|f| f.1 == short) {
                    Some(&(name, _, true)) => {
                        // -XPOST carries its value; -X POST takes the next word.
                        let rest = &word[i + short.len_utf8()..];
                        let value = if rest.is_empty() { words.next() } else { Some(rest.to_string()) };
                        match value {
                            Some(v) => apply(name, v, &mut p, &mut r, &mut warnings),
                            None => warnings.push(format!("-{short} has no value.")),
                        }
                        break;
                    }
                    Some(&(name, _, false)) => apply(name, String::new(), &mut p, &mut r, &mut warnings),
                    None => warnings.push(format!("Unknown option -{short} was ignored.")),
                }
            }
        } else {
            p.urls.push(word);
        }
    }
    finish(p, r, warnings)
}

fn apply(name: &str, v: String, p: &mut Parsed, r: &mut Request, warnings: &mut Vec<String>) {
    match name {
        "request" => p.method = Some(v),
        "header" => header(&v, p, r, warnings),
        "data" | "data-ascii" | "data-binary" => match v.strip_prefix('@') {
            Some(path) => set_file(path, p, warnings),
            None => p.data.push(v),
        },
        "data-raw" => p.data.push(v),
        "data-urlencode" => {
            // name=content, =content, content; the @file forms read a file at run time.
            let split = v.find(['=', '@']);
            match split.map(|i| (&v[..i], &v[i..i + 1], &v[i + 1..])) {
                Some((_, "@", _)) => warnings.push("--data-urlencode from a file is not supported.".into()),
                split => {
                    let (name, content) = split.map_or(("", v.as_str()), |s| (s.0, s.2));
                    let content: String = byte_serialize(content.as_bytes()).collect();
                    p.data.push(if name.is_empty() { content } else { format!("{name}={content}") });
                }
            }
        }
        "json" => {
            p.json = true;
            match v.strip_prefix('@') {
                Some(path) => set_file(path, p, warnings),
                // --json pieces are concatenated, not joined with &.
                None => match p.data.last_mut() {
                    Some(last) => last.push_str(&v),
                    None => p.data.push(v),
                },
            }
        }
        "form" | "form-string" => form(&v, name == "form", p, warnings),
        "user" => {
            let (user, password) = v.split_once(':').unwrap_or((&v, ""));
            (r.auth.mode, r.auth.username, r.auth.password) = (AuthMode::Basic, user.into(), password.into());
        }
        "oauth2-bearer" => (r.auth.mode, r.auth.token) = (AuthMode::Bearer, v),
        "cookie" if v.contains('=') => match p.cookie {
            // curl sends one Cookie header for all of them.
            Some(i) => {
                p.headers[i].value.push_str("; ");
                p.headers[i].value.push_str(&v);
            }
            None => {
                p.cookie = Some(p.headers.len());
                p.headers.push(KeyValue::new("Cookie", v));
            }
        },
        "cookie" => warnings.push("Reading cookies from a file is not supported.".into()),
        "user-agent" => p.headers.push(KeyValue::new("User-Agent", v)),
        "referer" => p.headers.push(KeyValue::new("Referer", v)),
        "url" => p.urls.insert(0, v),
        "upload-file" => {
            p.upload = true;
            set_file(&v, p, warnings);
        }
        "max-time" => {
            if let Ok(secs) = v.parse::<f64>() {
                r.settings.timeout_ms = (secs * 1000.0) as u64;
            }
        }
        "get" => p.get = true,
        "head" => p.head = true,
        "insecure" => r.settings.verify_tls = false,
        "location" => r.settings.follow_redirects = true,
        name if UNSUPPORTED.contains(&name) => warnings.push(format!("--{name} is not supported and was ignored.")),
        _ => {}
    }
}

fn set_file(path: &str, p: &mut Parsed, warnings: &mut Vec<String>) {
    if p.file.replace(path.to_string()).is_some() {
        warnings.push("Only one body file is supported; the last one was kept.".into());
    }
}

fn header(line: &str, p: &mut Parsed, r: &mut Request, warnings: &mut Vec<String>) {
    let Some((key, value)) = line.split_once(':') else {
        match line.strip_suffix(';') {
            Some(key) => p.headers.push(KeyValue::new(key.trim(), "")),
            None => warnings.push("A header without a colon was ignored.".into()),
        }
        return;
    };
    let (key, value) = (key.trim(), value.trim_start());
    // "Name:" tells curl to leave the header out.
    if key.is_empty() || value.is_empty() {
        return;
    }
    if key.eq_ignore_ascii_case("authorization") {
        if let Some(token) = value.strip_prefix("Bearer ") {
            (r.auth.mode, r.auth.token) = (AuthMode::Bearer, token.into());
            return;
        }
        let basic = value
            .strip_prefix("Basic ")
            .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b.trim()).ok())
            .and_then(|b| String::from_utf8(b).ok());
        if let Some((user, password)) = basic.as_deref().and_then(|b| b.split_once(':')) {
            (r.auth.mode, r.auth.username, r.auth.password) = (AuthMode::Basic, user.into(), password.into());
            return;
        }
    }
    p.headers.push(KeyValue::new(key, value));
}

fn form(v: &str, reads_files: bool, p: &mut Parsed, warnings: &mut Vec<String>) {
    let Some((key, value)) = v.split_once('=') else {
        warnings.push("A form field without = was ignored.".into());
        return;
    };
    let mut row = KeyValue::new(key, value);
    if reads_files && value.starts_with('<') {
        warnings.push(format!("Form field \"{key}\" reads its text from a file, which is not supported."));
    } else if reads_files && !value.starts_with('@') {
        let options = [";type=", ";filename=", ";headers=", ";encoder="].iter().filter_map(|o| value.find(o)).min();
        if let Some(at) = options {
            warnings.push(format!("Options on form field \"{key}\" were ignored: {}", &value[at..]));
            row.value.truncate(at);
        }
    } else if let Some(path) = value.strip_prefix('@').filter(|_| reads_files) {
        row.is_file = true;
        let (path, extra) = match path.strip_prefix('"') {
            Some(quoted) => {
                let mut path = String::new();
                let mut chars = quoted.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => path.extend(chars.next()),
                        c => path.push(c),
                    }
                }
                (path, chars.as_str().to_string())
            }
            None => {
                let (path, extra) = path.split_at(path.find(';').unwrap_or(path.len()));
                (path.to_string(), extra.to_string())
            }
        };
        if !extra.is_empty() {
            warnings.push(format!("Options on form file \"{key}\" were ignored: {extra}"));
        }
        row.value = path;
    }
    p.multipart.push(row);
}

/// Form rows, only if encoding them again gives the same body.
fn form_rows(body: &str) -> Option<Vec<KeyValue>> {
    let enc = |s: &str| byte_serialize(s.as_bytes()).collect::<String>();
    body.split('&')
        .map(|piece| {
            let (k, v) = parse(piece.as_bytes()).next()?;
            let again = format!("{}={}", enc(&k), enc(&v));
            (piece == again || piece == again.replace('+', "%20")).then(|| KeyValue::new(k, v))
        })
        .collect()
}

/// Sending leaves `%XX` as typed, so a decoded one has to be escaped again.
fn keep_percent(s: &str) -> String {
    let mut parts = s.split('%');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let hex = part.len() >= 2 && part.bytes().take(2).all(|b| b.is_ascii_hexdigit());
        out.push_str(if hex { "%25" } else { "%" });
        out.push_str(part);
    }
    out
}

fn query_rows(query: &str) -> Vec<KeyValue> {
    parse(query.as_bytes()).map(|(k, v)| KeyValue::new(keep_percent(&k), keep_percent(&v))).collect()
}

fn finish(mut p: Parsed, mut r: Request, mut warnings: Vec<String>) -> Result<ImportResult, String> {
    // A value of an unknown option may be among the positional words.
    let at = p.urls.iter().position(|u| u.contains("://")).unwrap_or(0);
    if p.urls.is_empty() {
        return Err("No URL found in the curl command.".into());
    }
    let mut url = p.urls.remove(at);
    if !p.urls.is_empty() {
        warnings.push(format!("Extra arguments were ignored: {}", p.urls.join(" ")));
    }
    if !url.contains("://") && !url.starts_with("{{") {
        url.insert_str(0, "http://");
    }
    if let Some(i) = url.find('#') {
        url.truncate(i);
    }
    if let Some((base, query)) = url.split_once('?') {
        // Keep the query in the URL if rows would add "=" to a bare key or damage non-UTF-8 bytes.
        if !has_bare_key(query) && parse(query.as_bytes()).all(|(k, v)| !k.contains('\u{fffd}') && !v.contains('\u{fffd}')) {
            r.params = query_rows(query);
            url = base.to_string();
        }
    }

    let has_data = !p.data.is_empty() || p.file.is_some();
    let data = p.data.join("&");
    let type_at = p.headers.iter().position(|h| h.key.eq_ignore_ascii_case("content-type"));
    let declared = type_at.map(|i| p.headers[i].value.to_ascii_lowercase());
    if p.get {
        if has_bare_key(&data) {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&data);
        } else {
            r.params.extend(query_rows(&data));
        }
    } else if !p.multipart.is_empty() {
        (r.body.mode, r.body.multipart) = (BodyMode::Multipart, std::mem::take(&mut p.multipart));
        if has_data {
            warnings.push("Both form fields and data were given; the data was ignored.".into());
        }
    } else if let Some(path) = p.file.take() {
        (r.body.mode, r.body.file_path) = (BodyMode::Binary, path);
        // curl labels -d @file as a form unless told otherwise; -T sends no type.
        if declared.is_none() && !p.upload {
            p.headers.push(KeyValue::new("Content-Type", "application/x-www-form-urlencoded"));
        }
        if !p.data.is_empty() {
            warnings.push("Both a file and inline data were given; only the file was kept.".into());
        }
    } else if has_data {
        let kind = declared.clone().unwrap_or_else(|| if p.json { "application/json" } else { "application/x-www-form-urlencoded" }.into());
        if kind.contains("json") {
            (r.body.mode, r.body.json) = (BodyMode::Json, data);
        } else if kind.contains("xml") {
            (r.body.mode, r.body.xml) = (BodyMode::Xml, data);
        } else if let Some(rows) = kind.contains("x-www-form-urlencoded").then(|| form_rows(&data)).flatten() {
            (r.body.mode, r.body.form) = (BodyMode::Form, rows);
        } else {
            (r.body.mode, r.body.text) = (BodyMode::Text, data);
            if declared.is_none() {
                p.headers.push(KeyValue::new("Content-Type", "application/x-www-form-urlencoded"));
            }
        }
    }
    // Drop a Content-Type that the body mode implies anyway.
    if let Some(i) = type_at
        && content_type(r.body.mode) == Some(p.headers[i].value.as_str())
    {
        p.headers.remove(i);
    }
    if p.json {
        for key in ["Content-Type", "Accept"] {
            let implied = key == "Content-Type" && r.body.mode == BodyMode::Json;
            if !implied && declared.is_none() && !p.headers.iter().any(|h| h.key.eq_ignore_ascii_case(key)) {
                p.headers.push(KeyValue::new(key, "application/json"));
            }
        }
    }
    r.method = match p.method {
        Some(m) => m,
        None if p.head => "HEAD".into(),
        None if p.upload => "PUT".into(),
        None if !p.get && (has_data || r.body.mode == BodyMode::Multipart) => "POST".into(),
        None => "GET".into(),
    };
    r.headers = p.headers;
    r.url = url;
    let path = r.url.split_once("://").map_or(r.url.as_str(), |x| x.1);
    r.name = format!("{} {}", r.method, path);
    Ok(ImportResult { format: "curl".into(), request: Some(r), warnings, ..ImportResult::default() })
}
