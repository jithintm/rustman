use crate::model::{Auth, BodyKind, Environment, RequestSpec, substitute};

pub fn to_curl(spec: &RequestSpec, env: &Environment) -> String {
    let url = substitute(&spec.url, env);
    let method = spec.method.as_str();

    let mut parts = vec![format!("curl -X {method} \\")];
    parts.push(format!("  '{url}'"));

    // Headers
    for h in spec.headers.iter().filter(|h| h.enabled && !h.key.is_empty()) {
        let k = substitute(&h.key, env);
        let v = substitute(&h.value, env);
        parts.push(format!("  -H '{k}: {v}' \\"));
    }

    // Auth
    match &spec.auth {
        Auth::Bearer(token) => {
            let t = substitute(token, env);
            parts.push(format!("  -H 'Authorization: Bearer {t}' \\"));
        }
        Auth::Basic { username, password } => {
            let u = substitute(username, env);
            let p = substitute(password, env);
            parts.push(format!("  -u '{u}:{p}' \\"));
        }
        Auth::ApiKey { key, value, in_header } if *in_header => {
            let k = substitute(key, env);
            let v = substitute(value, env);
            parts.push(format!("  -H '{k}: {v}' \\"));
        }
        _ => {}
    }

    // Body
    match &spec.body {
        BodyKind::RawJson(text) => {
            let t = substitute(text, env);
            parts.push(format!("  -H 'Content-Type: application/json' \\"));
            parts.push(format!("  -d '{t}'"));
        }
        BodyKind::RawText(text) => {
            let t = substitute(text, env);
            parts.push(format!("  -d '{t}'"));
        }
        BodyKind::FormUrlEncoded(pairs) => {
            for p in pairs.iter().filter(|p| p.enabled && !p.key.is_empty()) {
                let k = substitute(&p.key, env);
                let v = substitute(&p.value, env);
                parts.push(format!("  -d '{k}={v}' \\"));
            }
        }
        BodyKind::None => {}
    }

    // Query params appended to URL line
    let qs: Vec<String> = spec
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.is_empty())
        .map(|p| format!("{}={}", substitute(&p.key, env), substitute(&p.value, env)))
        .collect();
    if !qs.is_empty() {
        // Insert ?... into the URL line (index 1)
        let sep = if url.contains('?') { '&' } else { '?' };
        let qs_str = qs.join("&");
        parts[1] = format!("  '{url}{sep}{qs_str}'");
    }

    // Clean up trailing backslashes
    let last = parts.len() - 1;
    parts[last] = parts[last].trim_end_matches(" \\").to_string();

    parts.join(" \\\n")
}

pub fn to_python(spec: &RequestSpec, env: &Environment) -> String {
    let url = substitute(&spec.url, env);
    let method = spec.method.as_str().to_lowercase();

    let mut lines = vec![
        "import requests".to_string(),
        String::new(),
    ];

    // URL
    lines.push(format!("url = \"{url}\""));

    // Headers
    let headers: Vec<String> = spec.headers.iter()
        .filter(|h| h.enabled && !h.key.is_empty())
        .map(|h| format!("    \"{}\": \"{}\"", substitute(&h.key, env), substitute(&h.value, env)))
        .collect();

    // Auth header
    let auth_header = match &spec.auth {
        Auth::Bearer(t) => Some(format!("    \"Authorization\": \"Bearer {}\"", substitute(t, env))),
        Auth::ApiKey { key, value, in_header: true } =>
            Some(format!("    \"{}\": \"{}\"", substitute(key, env), substitute(value, env))),
        _ => None,
    };

    let mut all_headers = headers;
    if let Some(ah) = auth_header { all_headers.push(ah); }

    if !all_headers.is_empty() {
        lines.push("headers = {".to_string());
        for h in &all_headers { lines.push(format!("{h},")); }
        lines.push("}".to_string());
    } else {
        lines.push("headers = {}".to_string());
    }

    // Params
    let params: Vec<String> = spec.params.iter()
        .filter(|p| p.enabled && !p.key.is_empty())
        .map(|p| format!("    \"{}\": \"{}\"", substitute(&p.key, env), substitute(&p.value, env)))
        .collect();
    if !params.is_empty() {
        lines.push("params = {".to_string());
        for p in &params { lines.push(format!("{p},")); }
        lines.push("}".to_string());
    } else {
        lines.push("params = None".to_string());
    }

    // Body
    match &spec.body {
        BodyKind::RawJson(text) => {
            lines.push(format!("json_body = {}", substitute(text, env)));
            lines.push(String::new());
            lines.push(format!("response = requests.{method}(url, headers=headers, params=params, json=json_body)"));
        }
        BodyKind::RawText(text) => {
            lines.push(format!("data = \"\"\"{}\"\"\"", substitute(text, env)));
            lines.push(String::new());
            lines.push(format!("response = requests.{method}(url, headers=headers, params=params, data=data)"));
        }
        BodyKind::FormUrlEncoded(pairs) => {
            let form: Vec<String> = pairs.iter()
                .filter(|p| p.enabled && !p.key.is_empty())
                .map(|p| format!("    \"{}\": \"{}\"", substitute(&p.key, env), substitute(&p.value, env)))
                .collect();
            lines.push("data = {".to_string());
            for f in form { lines.push(format!("{f},")); }
            lines.push("}".to_string());
            lines.push(String::new());
            lines.push(format!("response = requests.{method}(url, headers=headers, params=params, data=data)"));
        }
        BodyKind::None => {
            match &spec.auth {
                Auth::Basic { username, password } => {
                    let u = substitute(username, env);
                    let p = substitute(password, env);
                    lines.push(String::new());
                    lines.push(format!("response = requests.{method}(url, headers=headers, params=params, auth=('{u}', '{p}'))"));
                }
                _ => {
                    lines.push(String::new());
                    lines.push(format!("response = requests.{method}(url, headers=headers, params=params)"));
                }
            }
        }
    }

    lines.push(String::new());
    lines.push("print(response.status_code)".to_string());
    lines.push("print(response.json())".to_string());

    lines.join("\n")
}

pub fn to_js_fetch(spec: &RequestSpec, env: &Environment) -> String {
    let url = substitute(&spec.url, env);
    let method = spec.method.as_str();

    // Build query string
    let qs: Vec<String> = spec.params.iter()
        .filter(|p| p.enabled && !p.key.is_empty())
        .map(|p| format!("{}={}", substitute(&p.key, env), substitute(&p.value, env)))
        .collect();
    let full_url = if qs.is_empty() {
        format!("\"{url}\"")
    } else {
        let sep = if url.contains('?') { "&" } else { "?" };
        format!("\"{url}{sep}{}\"", qs.join("&"))
    };

    let mut lines = vec![];

    // Headers object
    let mut header_entries: Vec<String> = spec.headers.iter()
        .filter(|h| h.enabled && !h.key.is_empty())
        .map(|h| format!("  \"{}\": \"{}\"", substitute(&h.key, env), substitute(&h.value, env)))
        .collect();

    match &spec.auth {
        Auth::Bearer(t) => header_entries.push(format!("  \"Authorization\": \"Bearer {}\"", substitute(t, env))),
        Auth::ApiKey { key, value, in_header: true } =>
            header_entries.push(format!("  \"{}\": \"{}\"", substitute(key, env), substitute(value, env))),
        _ => {}
    }

    if !header_entries.is_empty() {
        lines.push("const headers = {".to_string());
        for h in &header_entries { lines.push(format!("{h},")); }
        lines.push("};".to_string());
    } else {
        lines.push("const headers = {};".to_string());
    }

    // Options
    lines.push(String::new());
    lines.push("const options = {".to_string());
    lines.push(format!("  method: \"{method}\","));
    lines.push("  headers,".to_string());

    match &spec.body {
        BodyKind::RawJson(text) => {
            let t = substitute(text, env);
            lines.push(format!("  body: JSON.stringify({t}),"));
        }
        BodyKind::RawText(text) => {
            lines.push(format!("  body: `{}`,", substitute(text, env)));
        }
        BodyKind::FormUrlEncoded(pairs) => {
            let form: Vec<String> = pairs.iter()
                .filter(|p| p.enabled && !p.key.is_empty())
                .map(|p| format!("{}={}", substitute(&p.key, env), substitute(&p.value, env)))
                .collect();
            lines.push(format!("  body: \"{}\",", form.join("&")));
        }
        BodyKind::None => {}
    }

    lines.push("};".to_string());
    lines.push(String::new());
    lines.push(format!("const response = await fetch({full_url}, options);"));
    lines.push("const data = await response.json();".to_string());
    lines.push("console.log(data);".to_string());

    lines.join("\n")
}

/// Parse a curl command string into a RequestSpec (best-effort).
pub fn from_curl(cmd: &str) -> Result<crate::model::RequestSpec, String> {
    use crate::model::{KeyValue, Method};

    let tokens: Vec<&str> = shell_split(cmd);
    let mut spec = crate::model::RequestSpec::default();
    spec.params.clear();
    spec.headers.clear();

    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "curl" => {}
            "-X" | "--request" => {
                i += 1;
                if let Some(m) = tokens.get(i) {
                    spec.method = match m.to_uppercase().as_str() {
                        "GET" => Method::Get,
                        "POST" => Method::Post,
                        "PUT" => Method::Put,
                        "PATCH" => Method::Patch,
                        "DELETE" => Method::Delete,
                        "HEAD" => Method::Head,
                        "OPTIONS" => Method::Options,
                        _ => Method::Get,
                    };
                }
            }
            "-H" | "--header" => {
                i += 1;
                if let Some(h) = tokens.get(i) {
                    if let Some((k, v)) = h.split_once(':') {
                        let k = k.trim().to_string();
                        let v = v.trim().to_string();
                        if k.to_lowercase() == "authorization" {
                            if let Some(token) = v.strip_prefix("Bearer ") {
                                spec.auth = Auth::Bearer(token.trim().to_string());
                            } else if let Some(rest) = v.strip_prefix("Basic ") {
                                // decode base64 if possible
                                spec.auth = Auth::Basic {
                                    username: rest.trim().to_string(),
                                    password: String::new(),
                                };
                            }
                        } else {
                            spec.headers.push(KeyValue { key: k, value: v, enabled: true });
                        }
                    }
                }
            }
            "-d" | "--data" | "--data-raw" => {
                i += 1;
                if let Some(body) = tokens.get(i) {
                    let is_json = body.trim_start().starts_with('{') || body.trim_start().starts_with('[');
                    if is_json {
                        spec.body = BodyKind::RawJson(body.to_string());
                    } else {
                        spec.body = BodyKind::RawText(body.to_string());
                    }
                }
            }
            "-u" | "--user" => {
                i += 1;
                if let Some(up) = tokens.get(i) {
                    if let Some((u, p)) = up.split_once(':') {
                        spec.auth = Auth::Basic { username: u.to_string(), password: p.to_string() };
                    }
                }
            }
            s if !s.starts_with('-') && (s.starts_with("http://") || s.starts_with("https://")) => {
                // URL — split out query params
                let clean = s.trim_matches('\'').trim_matches('"');
                if let Some((base, qs)) = clean.split_once('?') {
                    spec.url = base.to_string();
                    for pair in qs.split('&') {
                        if let Some((k, v)) = pair.split_once('=') {
                            spec.params.push(KeyValue { key: k.to_string(), value: v.to_string(), enabled: true });
                        }
                    }
                } else {
                    spec.url = clean.to_string();
                }
            }
            _ => {}
        }
        i += 1;
    }

    if spec.url.is_empty() {
        return Err("No URL found in curl command".into());
    }

    if spec.headers.is_empty() { spec.headers.push(KeyValue::new()); }
    if spec.params.is_empty() { spec.params.push(KeyValue::new()); }

    Ok(spec)
}

/// Minimal shell tokenizer — handles single-quoted strings and backslash continuations.
fn shell_split(input: &str) -> Vec<&str> {
    // Strip line-continuation backslashes, then split by whitespace respecting quotes
    let cleaned = input;
    let mut tokens: Vec<&str> = vec![];
    let bytes = cleaned.as_bytes();
    let mut start: Option<usize> = None;
    let mut in_quote = false;
    let mut quote_char = b'"';
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if in_quote {
            if b == quote_char {
                // end of quoted section: emit from after open-quote to here
                if let Some(s) = start {
                    tokens.push(&cleaned[s..i]);
                }
                start = None;
                in_quote = false;
            }
        } else if b == b'\'' || b == b'"' {
            if let Some(s) = start {
                tokens.push(&cleaned[s..i]);
            }
            in_quote = true;
            quote_char = b;
            start = Some(i + 1);
        } else if b == b' ' || b == b'\t' || b == b'\n' || b == b'\\' {
            if let Some(s) = start {
                let slice = cleaned[s..i].trim();
                if !slice.is_empty() { tokens.push(slice); }
                start = None;
            }
        } else if start.is_none() {
            start = Some(i);
        }
        i += 1;
    }
    if let Some(s) = start {
        let slice = cleaned[s..].trim();
        if !slice.is_empty() { tokens.push(slice); }
    }
    tokens
}

/// Export a Collection to Postman Collection v2.1 JSON.
pub fn export_collection_postman(col: &crate::model::Collection) -> String {
    use crate::model::{Auth, BodyKind};
    use serde_json::{json, Value};

    let all_requests: Vec<_> = col.requests.iter().chain(
        col.folders.iter().flat_map(|f| f.requests.iter())
    ).collect();
    let items: Vec<Value> = all_requests.iter().map(|req| {
        let mut request = json!({
            "method": req.method.as_str(),
            "url": {
                "raw": req.url,
                "query": req.params.iter().filter(|p| p.enabled && !p.key.is_empty()).map(|p| json!({
                    "key": p.key, "value": p.value, "disabled": !p.enabled
                })).collect::<Vec<_>>()
            },
            "header": req.headers.iter().filter(|h| h.enabled && !h.key.is_empty()).map(|h| json!({
                "key": h.key, "value": h.value, "disabled": !h.enabled
            })).collect::<Vec<Value>>()
        });

        // Auth
        let auth_val = match &req.auth {
            Auth::None => json!({"type": "noauth"}),
            Auth::Bearer(t) => json!({"type": "bearer", "bearer": [{"key": "token", "value": t}]}),
            Auth::Basic { username, password } => json!({
                "type": "basic",
                "basic": [{"key": "username", "value": username}, {"key": "password", "value": password}]
            }),
            Auth::ApiKey { key, value, in_header } => json!({
                "type": "apikey",
                "apikey": [{"key": "key", "value": key}, {"key": "value", "value": value}, {"key": "in", "value": if *in_header { "header" } else { "query" }}]
            }),
        };
        request["auth"] = auth_val;

        // Body
        match &req.body {
            BodyKind::None => {}
            BodyKind::RawJson(text) => {
                request["body"] = json!({"mode": "raw", "raw": text, "options": {"raw": {"language": "json"}}});
            }
            BodyKind::RawText(text) => {
                request["body"] = json!({"mode": "raw", "raw": text});
            }
            BodyKind::FormUrlEncoded(pairs) => {
                request["body"] = json!({
                    "mode": "urlencoded",
                    "urlencoded": pairs.iter().filter(|p| !p.key.is_empty()).map(|p| json!({
                        "key": p.key, "value": p.value, "disabled": !p.enabled
                    })).collect::<Vec<_>>()
                });
            }
        }

        json!({ "name": req.name, "request": request })
    }).collect();

    let collection = json!({
        "info": {
            "name": col.name,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
        },
        "item": items
    });

    serde_json::to_string_pretty(&collection).unwrap_or_default()
}

/// Import a Postman Collection v2.1 JSON string into a Collection.
pub fn import_collection_postman(json_str: &str) -> Result<crate::model::Collection, String> {
    use crate::model::{Collection, KeyValue, Method};
    use serde_json::Value;

    let v: Value = serde_json::from_str(json_str).map_err(|e| e.to_string())?;
    let name = v["info"]["name"].as_str().unwrap_or("Imported").to_string();

    fn parse_items(items: &Value) -> Vec<crate::model::RequestSpec> {
        let mut out = vec![];
        if let Some(arr) = items.as_array() {
            for item in arr {
                // Could be a folder (has "item") or a request
                if item["item"].is_array() {
                    out.extend(parse_items(&item["item"]));
                    continue;
                }
                let req_val = &item["request"];
                if req_val.is_null() { continue; }

                let name = item["name"].as_str().unwrap_or("").to_string();
                let method_str = req_val["method"].as_str().unwrap_or("GET");
                let method = match method_str.to_uppercase().as_str() {
                    "POST" => Method::Post,
                    "PUT" => Method::Put,
                    "PATCH" => Method::Patch,
                    "DELETE" => Method::Delete,
                    "HEAD" => Method::Head,
                    "OPTIONS" => Method::Options,
                    _ => Method::Get,
                };

                let raw_url = req_val["url"]["raw"].as_str()
                    .or_else(|| req_val["url"].as_str())
                    .unwrap_or("").to_string();
                // Strip query string from raw (params come from query array)
                let url = raw_url.split('?').next().unwrap_or(&raw_url).to_string();

                // Params
                let mut params: Vec<KeyValue> = req_val["url"]["query"].as_array()
                    .map(|arr| arr.iter().map(|q| KeyValue {
                        key: q["key"].as_str().unwrap_or("").to_string(),
                        value: q["value"].as_str().unwrap_or("").to_string(),
                        enabled: !q["disabled"].as_bool().unwrap_or(false),
                    }).collect())
                    .unwrap_or_default();
                if params.is_empty() { params.push(KeyValue::new()); }

                // Headers
                let mut headers: Vec<KeyValue> = req_val["header"].as_array()
                    .map(|arr| arr.iter().map(|h| KeyValue {
                        key: h["key"].as_str().unwrap_or("").to_string(),
                        value: h["value"].as_str().unwrap_or("").to_string(),
                        enabled: !h["disabled"].as_bool().unwrap_or(false),
                    }).collect())
                    .unwrap_or_default();
                if headers.is_empty() { headers.push(KeyValue::new()); }

                // Auth
                let auth = match req_val["auth"]["type"].as_str() {
                    Some("bearer") => {
                        let token = req_val["auth"]["bearer"].as_array()
                            .and_then(|a| a.iter().find(|x| x["key"] == "token"))
                            .and_then(|x| x["value"].as_str()).unwrap_or("").to_string();
                        crate::model::Auth::Bearer(token)
                    }
                    Some("basic") => {
                        let arr = req_val["auth"]["basic"].as_array();
                        let u = arr.and_then(|a| a.iter().find(|x| x["key"] == "username")).and_then(|x| x["value"].as_str()).unwrap_or("").to_string();
                        let p = arr.and_then(|a| a.iter().find(|x| x["key"] == "password")).and_then(|x| x["value"].as_str()).unwrap_or("").to_string();
                        crate::model::Auth::Basic { username: u, password: p }
                    }
                    _ => crate::model::Auth::None,
                };

                // Body
                let body = match req_val["body"]["mode"].as_str() {
                    Some("raw") => {
                        let text = req_val["body"]["raw"].as_str().unwrap_or("").to_string();
                        let lang = req_val["body"]["options"]["raw"]["language"].as_str().unwrap_or("");
                        if lang == "json" { BodyKind::RawJson(text) } else { BodyKind::RawText(text) }
                    }
                    Some("urlencoded") => {
                        let pairs = req_val["body"]["urlencoded"].as_array()
                            .map(|arr| arr.iter().map(|p| KeyValue {
                                key: p["key"].as_str().unwrap_or("").to_string(),
                                value: p["value"].as_str().unwrap_or("").to_string(),
                                enabled: !p["disabled"].as_bool().unwrap_or(false),
                            }).collect())
                            .unwrap_or_default();
                        BodyKind::FormUrlEncoded(pairs)
                    }
                    _ => BodyKind::None,
                };

                out.push(crate::model::RequestSpec { name, method, url, params, headers, auth, body, ..Default::default() });
            }
        }
        out
    }

    let requests = parse_items(&v["item"]);
    Ok(Collection { name, requests, ..Default::default() })
}
