//! All languages are written from one resolved `Call`, so they send the same request.
//! User text only ever appears inside string literals, never in comments or code.
use base64::Engine;
use serde_json::{Value, json};
use url::form_urlencoded::byte_serialize;

use super::{content_type, scheme_end, userinfo};
use crate::{http::{clean_json, encode_query}, model::*};

struct Call {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    basic: Option<(String, String)>,
    body: Payload,
    timeout_ms: u64,
    follow: bool,
    verify: bool,
}

enum Payload {
    None,
    Text(String),
    Form(Vec<(String, String)>),
    /// name, text or path, is a file
    Multipart(Vec<(String, String, bool)>),
    File(String),
}

/// lang: "curl" | "python" | "javascript" | "go" | "rust"
pub fn codegen(req: &Request, vars: &Vars, lang: &str) -> Result<String, String> {
    let emit = match lang {
        "curl" => curl,
        "python" => python,
        "javascript" => javascript,
        "go" => go,
        "rust" => rust,
        _ => return Err(format!("Unknown language: {lang}")),
    };
    emit(&resolve(req, vars)?)
}

fn encode_form(pairs: &[(String, String)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

/// Line breaks are not allowed in HTTP headers and would add extra ones.
fn one_line(s: String) -> String {
    s.replace(['\r', '\n'], " ")
}

fn resolve(req: &Request, vars: &Vars) -> Result<Call, String> {
    if req.protocol != Protocol::Http {
        return Err("Code can only be generated for HTTP requests.".into());
    }
    let sub = |s: &str| substitute(s, vars);
    let rows = |rows: &[KeyValue]| -> Vec<(String, String)> {
        rows.iter().filter(|r| r.enabled && !r.key.is_empty()).map(|r| (sub(&r.key), sub(&r.value))).collect()
    };
    // Sent exactly as written, like `http::resolve` does.
    let method = if req.method.trim().is_empty() { "GET" } else { req.method.trim() }.to_string();
    if !method.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) {
        return Err("The method is not a valid HTTP method.".into());
    }

    let mut headers: Vec<(String, String)> = rows(&req.headers).into_iter().map(|(k, v)| (one_line(k.trim().into()), one_line(v))).collect();
    let mut params = rows(&req.params);
    let mut basic = None;
    let a = &req.auth;
    let mut auth_header = None;
    match a.mode {
        AuthMode::Bearer => auth_header = Some(("Authorization".to_string(), format!("Bearer {}", sub(&a.token)))),
        AuthMode::Basic => basic = Some((sub(&a.username), sub(&a.password))),
        AuthMode::ApiKey if !a.key.is_empty() => match a.place {
            KeyPlace::Header => auth_header = Some((sub(&a.key), sub(&a.value))),
            KeyPlace::Query => params.push((sub(&a.key), sub(&a.value))),
        },
        // The token is fetched at send time, so only a placeholder can be written.
        AuthMode::Oauth2 => auth_header = Some(("Authorization".into(), "Bearer ACCESS_TOKEN".into())),
        _ => {}
    }
    // As when sending, a header the user wrote wins over the auth settings.
    let has = |name: &str| headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    if has("Authorization") {
        basic = None;
    }
    if let Some((k, v)) = auth_header
        && !has(&k)
    {
        headers.push((one_line(k), one_line(v)));
    }

    let mut url = sub(req.url.trim());
    // Credentials in the URL are sent as basic auth, unless something else sets Authorization.
    if let Some(range) = userinfo(&url) {
        let decode = |s: &str| url::form_urlencoded::parse(format!("x={}", s.replace('&', "%26").replace('+', "%2B")).as_bytes()).next().map(|p| p.1.into_owned()).unwrap_or_default();
        let (user, password) = url[range.clone()].split_once(':').unwrap_or((&url[range.clone()], ""));
        let given = (decode(user), decode(password));
        if given != Default::default() && basic.is_none() && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")) {
            basic = Some(given);
        }
        url.replace_range(range.start..range.end + 1, "");
    }

    let b = &req.body;
    let body = match b.mode {
        BodyMode::None => Payload::None,
        BodyMode::Json => Payload::Text(clean_json(sub(&b.json))),
        BodyMode::Text => Payload::Text(sub(&b.text)),
        BodyMode::Xml => Payload::Text(sub(&b.xml)),
        BodyMode::Form => Payload::Form(rows(&b.form)),
        BodyMode::Multipart => {
            let parts: Vec<_> = b.multipart.iter().filter(|r| r.enabled && !r.key.is_empty()).map(|r| (sub(&r.key), sub(&r.value), r.is_file)).collect();
            if parts.is_empty() { Payload::None } else { Payload::Multipart(parts) }
        }
        BodyMode::Graphql => {
            let raw = clean_json(sub(&b.graphql_variables));
            let variables: Value = if raw.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&raw).map_err(|e| format!("GraphQL variables are not valid JSON: {e}"))?
            };
            let body = json!({ "query": sub(&b.graphql_query), "variables": variables });
            Payload::Text(body.to_string())
        }
        BodyMode::Binary => Payload::File(sub(&b.file_path)),
    };
    let has_type = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type"));
    match content_type(b.mode) {
        Some(t) if !has_type => headers.push(("Content-Type".into(), t.into())),
        // The client has to write the boundary itself.
        None if b.mode == BodyMode::Multipart => headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type")),
        _ => {}
    }

    if scheme_end(&url).is_none() && !url.starts_with("{{") {
        let host = url.split(['/', '?', '#', ':']).next().unwrap_or_default().to_ascii_lowercase();
        let local = host == "localhost" || host == "127.0.0.1" || host.ends_with(".localhost") || url.starts_with("[::1]");
        url.insert_str(0, if local { "http://" } else { "https://" });
    }
    url.truncate(url.find('#').unwrap_or(url.len())); // never sent
    url = url.chars().map(|c| if c <= ' ' || c == '\u{7f}' { format!("%{:02X}", c as u32) } else { c.into() }).collect();
    for (k, v) in &params {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&format!("{}={}", encode_query(k), encode_query(v)));
    }

    let s = &req.settings;
    Ok(Call { method, url, headers, basic, body, timeout_ms: s.timeout_ms, follow: s.follow_redirects, verify: s.verify_tls })
}

/// Headers with basic auth turned into one, for the languages that have no better way.
fn all_headers(c: &Call) -> Vec<(String, String)> {
    let mut headers = c.headers.clone();
    if let Some((u, p)) = &c.basic {
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
        headers.push(("Authorization".into(), format!("Basic {token}")));
    }
    headers
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// One bash word.
fn sh(s: &str) -> String {
    if !s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return format!("'{}'", s.replace('\'', r"'\''"));
    }
    let mut out = String::from("$'");
    for c in s.chars() {
        match c {
            '\'' => out.push_str(r"\'"),
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            c if c.is_control() => c.encode_utf8(&mut [0; 4]).bytes().for_each(|b| out.push_str(&format!("\\x{b:02x}"))),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn curl(c: &Call) -> Result<String, String> {
    let mut texts: Vec<&String> = c.headers.iter().flat_map(|(k, v)| [k, v]).chain([&c.url]).collect();
    texts.extend(c.basic.iter().flat_map(|(u, p)| [u, p]));
    match &c.body {
        Payload::None => {}
        Payload::Text(t) | Payload::File(t) => texts.push(t),
        Payload::Form(f) => texts.extend(f.iter().flat_map(|(k, v)| [k, v])),
        Payload::Multipart(parts) => texts.extend(parts.iter().flat_map(|(k, v, _)| [k, v])),
    }
    if texts.iter().any(|t| t.contains('\0')) {
        return Err("A shell command cannot contain a NUL character.".into());
    }
    let mut first = String::from("curl --globoff");
    if c.follow {
        first.push_str(" -L");
    }
    if !c.verify {
        first.push_str(" -k");
    }
    let head = c.method == "HEAD";
    let has_body = !head && !matches!(c.body, Payload::None);
    if head {
        first.push_str(" -I");
    } else if c.method != if has_body { "POST" } else { "GET" } {
        first.push_str(&format!(" -X {}", sh(&c.method)));
    }
    let mut lines = vec![format!("{first} {}", sh(&c.url))];
    let form = matches!(c.body, Payload::Form(ref f) if !f.is_empty());
    for (k, v) in &c.headers {
        // curl adds this one itself for --data-urlencode.
        if form && k.eq_ignore_ascii_case("content-type") && v == "application/x-www-form-urlencoded" {
            continue;
        }
        if k.starts_with('@') {
            return Err("curl cannot send a header whose name starts with @.".into());
        }
        // "Name:" would remove the header; "Name;" sends it empty.
        let header = if v.trim().is_empty() { format!("{k};") } else { format!("{k}: {v}") };
        lines.push(format!("-H {}", sh(&header)));
    }
    if let Some((u, p)) = &c.basic {
        if u.contains(':') {
            let header = all_headers(c).pop().map(|(k, v)| format!("{k}: {v}")).unwrap_or_default();
            lines.push(format!("-H {}", sh(&header)));
        } else {
            lines.push(format!("-u {}", sh(&format!("{u}:{p}"))));
        }
    }
    if has_body {
        match &c.body {
            Payload::None => {}
            Payload::Text(t) => lines.push(format!("--data-raw {}", sh(t))),
            Payload::Form(f) if f.is_empty() => lines.push("--data-raw ''".into()),
            Payload::Form(f) => {
                for (k, v) in f {
                    let name: String = byte_serialize(k.as_bytes()).collect();
                    lines.push(format!("--data-urlencode {}", sh(&format!("{name}={v}"))));
                }
            }
            Payload::Multipart(parts) => {
                for (k, v, is_file) in parts {
                    if k.contains('=') {
                        return Err("curl cannot send a form field whose name contains =.".into());
                    }
                    if *is_file {
                        let path = v.replace('\\', r"\\").replace('"', "\\\"");
                        lines.push(format!("-F {}", sh(&format!("{k}=@\"{path}\""))));
                    } else {
                        // -F would treat a leading @ or < as a file to read.
                        lines.push(format!("--form-string {}", sh(&format!("{k}={v}"))));
                    }
                }
            }
            Payload::File(path) => lines.push(format!("--data-binary {}", sh(&format!("@{path}")))),
        }
    }
    Ok(lines.join(" \\\n  "))
}

/// A string literal that Python, JavaScript and Go all read the same way.
fn lit(s: &str) -> String {
    Value::from(s).to_string().replace('\u{feff}', "\\ufeff")
}

fn python(c: &Call) -> Result<String, String> {
    let mut out = String::from("import requests\n\n");
    // requests takes a dict, so repeated headers are joined the way HTTP allows.
    let mut headers: Vec<(String, String)> = vec![];
    for (k, v) in all_headers(c) {
        match headers.iter_mut().find(|h| h.0.eq_ignore_ascii_case(&k)) {
            Some(h) => h.1 = format!("{}{}{v}", h.1, if k.eq_ignore_ascii_case("cookie") { "; " } else { ", " }),
            None => headers.push((k, v)),
        }
    }
    if c.method.bytes().any(|b| b.is_ascii_lowercase()) {
        out.push_str("# requests sends the method in upper case.\n");
    }
    let mut args = vec![format!("    {}", lit(&c.method)), format!("    {}", lit(&c.url))];
    if !headers.is_empty() {
        out.push_str("headers = {\n");
        for (k, v) in &headers {
            let encode = if v.is_ascii() { "" } else { ".encode(\"utf-8\")" };
            out.push_str(&format!("    {}: {}{encode},\n", lit(k), lit(v)));
        }
        out.push_str("}\n");
        args.push("    headers=headers".into());
    }
    match &c.body {
        Payload::None => {}
        Payload::Text(t) => args.push(format!("    data={}.encode(\"utf-8\")", lit(t))),
        Payload::Form(f) => args.push(format!("    data={}", lit(&encode_form(f)))),
        Payload::Multipart(parts) => {
            out.push_str("files = [\n");
            for (k, v, is_file) in parts {
                let value = if *is_file { format!("({}, open({}, \"rb\"))", lit(file_name(v)), lit(v)) } else { format!("(None, {})", lit(v)) };
                out.push_str(&format!("    ({}, {value}),\n", lit(k)));
            }
            out.push_str("]\n");
            args.push("    files=files".into());
        }
        Payload::File(path) => args.push(format!("    data=open({}, \"rb\")", lit(path))),
    }
    if !c.follow {
        args.push("    allow_redirects=False".into());
    }
    if !c.verify {
        args.push("    verify=False".into());
    }
    if c.timeout_ms > 0 {
        args.push(format!("    timeout={}", c.timeout_ms as f64 / 1000.0));
    }
    out.push_str(&format!("\nresponse = requests.request(\n{},\n)\nprint(response.status_code)\nprint(response.text)\n", args.join(",\n")));
    Ok(out)
}

fn javascript(c: &Call) -> Result<String, String> {
    let mut imports = String::new();
    let mut setup = String::new();
    let mut options = vec![format!("  method: {}", lit(&c.method))];
    let headers = all_headers(c);
    if !headers.is_empty() {
        // fetch takes one byte per character, so other text is passed as its UTF-8 bytes.
        let value = |v: &str| if v.is_ascii() { lit(v) } else { format!("Buffer.from({}, \"utf8\").toString(\"latin1\")", lit(v)) };
        let list: String = headers.iter().map(|(k, v)| format!("    [{}, {}],\n", lit(k), value(v))).collect();
        options.push(format!("  headers: [\n{list}  ]"));
    }
    // fetch rewrites the case of these methods only.
    let upper = c.method.to_ascii_uppercase();
    if upper != c.method && matches!(upper.as_str(), "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "OPTIONS") {
        setup.push_str("// fetch sends the method in upper case.\n");
    }
    let no_body = matches!(upper.as_str(), "GET" | "HEAD") && !matches!(c.body, Payload::None);
    if no_body {
        setup.push_str("// The body is left out: fetch cannot send one with this method.\n");
    } else {
        match &c.body {
            Payload::None => {}
            Payload::Text(t) => options.push(format!("  body: {}", lit(t))),
            Payload::Form(f) => options.push(format!("  body: {}", lit(&encode_form(f)))),
            Payload::Multipart(parts) => {
                if parts.iter().any(|p| p.2) {
                    imports.push_str("import { openAsBlob } from \"node:fs\";\n");
                }
                setup.push_str("const form = new FormData();\n");
                for (k, v, is_file) in parts {
                    let value = if *is_file { format!("await openAsBlob({}), {}", lit(v), lit(file_name(v))) } else { lit(v) };
                    setup.push_str(&format!("form.append({}, {value});\n", lit(k)));
                }
                options.push("  body: form".into());
            }
            Payload::File(path) => {
                imports.push_str("import { readFile } from \"node:fs/promises\";\n");
                options.push(format!("  body: await readFile({})", lit(path)));
            }
        }
    }
    if !c.follow {
        options.push("  redirect: \"manual\"".into());
    }
    if c.timeout_ms > 0 {
        options.push(format!("  signal: AbortSignal.timeout({})", c.timeout_ms));
    }
    if !c.verify {
        setup.push_str("// To skip TLS verification in Node, run with NODE_TLS_REJECT_UNAUTHORIZED=0.\n");
    }
    if !imports.is_empty() {
        imports.push('\n');
    }
    Ok(format!(
        "{imports}{setup}const response = await fetch({}, {{\n{},\n}});\nconsole.log(response.status);\nconsole.log(await response.text());\n",
        lit(&c.url),
        options.join(",\n")
    ))
}

fn go(c: &Call) -> Result<String, String> {
    let check = "\tif err != nil {\n\t\tpanic(err)\n\t}\n";
    let mut imports = vec!["fmt", "io", "net/http"];
    let mut body = String::new();
    let mut reader = "nil";
    let mut headers = all_headers(c);
    let text = match &c.body {
        Payload::Text(t) => Some(t.clone()),
        Payload::Form(f) => Some(encode_form(f)),
        _ => None,
    };
    if let Some(t) = text {
        imports.push("strings");
        body.push_str(&format!("\tbody := strings.NewReader({})\n", lit(&t)));
        reader = "body";
    }
    match &c.body {
        Payload::File(path) => {
            // Read whole, so that Content-Length is sent.
            imports.extend(["bytes", "os"]);
            body.push_str(&format!("\tdata, err := os.ReadFile({})\n{check}\tbody := bytes.NewReader(data)\n", lit(path)));
            reader = "body";
        }
        Payload::Multipart(parts) => {
            imports.extend(["bytes", "mime/multipart"]);
            body.push_str("\tbody := &bytes.Buffer{}\n\tform := multipart.NewWriter(body)\n");
            for (k, v, is_file) in parts {
                if *is_file {
                    imports.extend(["os"]);
                    body.push_str(&format!(
                        "\t{{\n\t\tfile, err := os.Open({})\n\t\tif err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tdefer file.Close()\n\t\tpart, err := form.CreateFormFile({}, {})\n\t\tif err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tif _, err := io.Copy(part, file); err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t}}\n",
                        lit(v), lit(k), lit(file_name(v))
                    ));
                } else {
                    body.push_str(&format!("\tif err := form.WriteField({}, {}); err != nil {{\n\t\tpanic(err)\n\t}}\n", lit(k), lit(v)));
                }
            }
            body.push_str("\tif err := form.Close(); err != nil {\n\t\tpanic(err)\n\t}\n");
            reader = "body";
        }
        _ => {}
    }
    let mut client = vec![];
    if c.timeout_ms > 0 {
        imports.push("time");
        client.push(format!("\t\tTimeout: {} * time.Millisecond,\n", c.timeout_ms));
    }
    if !c.follow {
        client.push("\t\tCheckRedirect: func(*http.Request, []*http.Request) error {\n\t\t\treturn http.ErrUseLastResponse\n\t\t},\n".into());
    }
    if !c.verify {
        imports.push("crypto/tls");
        client.push("\t\tTransport: &http.Transport{TLSClientConfig: &tls.Config{InsecureSkipVerify: true}},\n".into());
    }
    let mut set = String::new();
    // Go takes the Host header from the request field only.
    headers.retain(|(k, v)| {
        let host = k.eq_ignore_ascii_case("host");
        if host {
            set.push_str(&format!("\treq.Host = {}\n", lit(v)));
        }
        !host
    });
    for (k, v) in &headers {
        set.push_str(&format!("\treq.Header.Add({}, {})\n", lit(k), lit(v)));
    }
    if matches!(c.body, Payload::Multipart(_)) {
        set.push_str("\treq.Header.Set(\"Content-Type\", form.FormDataContentType())\n");
    }
    imports.sort();
    imports.dedup();
    let imports: String = imports.iter().map(|i| format!("\t\"{i}\"\n")).collect();
    Ok(format!(
        "package main\n\nimport (\n{imports})\n\nfunc main() {{\n{body}\treq, err := http.NewRequest({}, {}, {reader})\n{check}{set}\tclient := &http.Client{{\n{}\t}}\n\tres, err := client.Do(req)\n{check}\tdefer res.Body.Close()\n\tout, err := io.ReadAll(res.Body)\n{check}\tfmt.Println(res.Status)\n\tfmt.Println(string(out))\n}}\n",
        lit(&c.method),
        lit(&c.url),
        client.concat()
    ))
}

fn rust(c: &Call) -> Result<String, String> {
    let r = |s: &str| format!("{s:?}");
    let mut builder = String::new();
    if c.timeout_ms > 0 {
        builder.push_str(&format!("\n        .timeout(std::time::Duration::from_millis({}))", c.timeout_ms));
    } else {
        builder.push_str("\n        .timeout(None)");
    }
    if !c.follow {
        builder.push_str("\n        .redirect(reqwest::redirect::Policy::none())");
    }
    if !c.verify {
        builder.push_str("\n        .danger_accept_invalid_certs(true)");
    }
    let mut setup = String::new();
    // Text outside ASCII is only accepted as bytes.
    let value = |v: &str| if v.is_ascii() { r(v) } else { format!("reqwest::header::HeaderValue::from_bytes({}.as_bytes())?", r(v)) };
    let mut chain: String = all_headers(c).iter().map(|(k, v)| format!("\n        .header({}, {})", r(k), value(v))).collect();
    let mut features = "\"blocking\"";
    match &c.body {
        Payload::None => {}
        Payload::Text(t) => chain.push_str(&format!("\n        .body({})", r(t))),
        Payload::Form(f) => chain.push_str(&format!("\n        .body({})", r(&encode_form(f)))),
        Payload::Multipart(parts) => {
            features = "\"blocking\", \"multipart\"";
            setup.push_str("    let form = reqwest::blocking::multipart::Form::new()");
            for (k, v, is_file) in parts {
                let call = if *is_file { "file" } else { "text" };
                let fail = if *is_file { "?" } else { "" };
                setup.push_str(&format!("\n        .{call}({}, {}){fail}", r(k), r(v)));
            }
            setup.push_str(";\n");
            chain.push_str("\n        .multipart(form)");
        }
        Payload::File(path) => chain.push_str(&format!("\n        .body(std::fs::File::open({})?)", r(path))),
    }
    Ok(format!(
        "// reqwest features: {features}\nfn main() -> Result<(), Box<dyn std::error::Error>> {{\n    let client = reqwest::blocking::Client::builder(){builder}\n        .build()?;\n{setup}    let response = client\n        .request(reqwest::Method::from_bytes({}.as_bytes())?, {}){chain}\n        .send()?;\n    println!(\"{{}}\", response.status());\n    println!(\"{{}}\", response.text()?);\n    Ok(())\n}}\n",
        r(&c.method),
        r(&c.url)
    ))
}
