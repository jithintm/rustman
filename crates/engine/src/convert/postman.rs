//! Postman collection v2.0/v2.1 and environment files.
use serde_json::{Map, Value, json};

use super::{has_bare_key, userinfo, variable};
use crate::model::*;

const SCHEMA: &str = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";

/// Postman Collection v2.1. Secret variables and credentials typed in as text are left blank; `{{names}}` are kept.
pub fn export_postman(col: &Collection) -> String {
    let mut out = json!({
        "info": { "_postman_id": col.id, "name": col.name, "schema": SCHEMA },
        "item": items_out(&col.items),
    });
    if let Some(auth) = auth_out(&col.auth) {
        out["auth"] = auth;
    }
    if !col.variables.is_empty() {
        let variables = col.variables.iter().map(|v| {
            let value = if v.secret { "" } else { &v.value };
            let mut o = json!({ "key": v.key, "value": value, "type": if v.secret { "secret" } else { "string" } });
            if !v.enabled {
                o["disabled"] = true.into();
            }
            o
        });
        out["variable"] = variables.collect();
    }
    format!("{out:#}")
}

fn items_out(items: &[Item]) -> Value {
    items
        .iter()
        .map(|item| match item {
            Item::Folder(f) => {
                let mut o = json!({ "name": f.name, "item": items_out(&f.items) });
                if let Some(auth) = auth_out(&f.auth) {
                    o["auth"] = auth;
                }
                o
            }
            Item::Request(r) => request_out(r),
        })
        .collect()
}

fn rows_out(rows: &[KeyValue]) -> Value {
    rows.iter()
        .filter(|r| !r.key.is_empty() || !r.value.is_empty())
        .map(|r| {
            let mut o = json!({ "key": r.key, "value": r.value });
            if !r.enabled {
                o["disabled"] = true.into();
            }
            o
        })
        .collect()
}

/// Keeps a credential only when it is made of `{{names}}`, after an optional scheme.
fn safe(text: &str) -> &str {
    let scheme = ["bearer", "basic", "token", "digest", "apikey"];
    let mut rest = text.trim_start().split_once(' ').filter(|(word, _)| scheme.contains(&word.to_ascii_lowercase().as_str())).map_or(text, |x| x.1);
    let mut names = 0;
    while let Some((before, after)) = rest.split_once("{{") {
        let Some((_, after)) = after.split_once("}}") else { return "" };
        if !before.chars().all(|c| c.is_whitespace() || c == ':') {
            return "";
        }
        names += 1;
        rest = after;
    }
    if names > 0 && rest.trim().is_empty() { text } else { "" }
}

fn header_out(key: &str, value: &str) -> String {
    const WORDS: &[&str] = &["token", "secret", "password", "passwd", "credential", "jwt", "session", "api-key", "api_key", "apikey", "access-key", "subscription-key", "functions-key"];
    let key = key.trim().to_ascii_lowercase();
    if key.contains("cookie") {
        // Cookie names are not secret, and show which values to fill in.
        let pairs = value.split(';').map(|p| p.split_once('=').map_or_else(|| safe(p).to_string(), |(k, v)| format!("{k}={}", safe(v))));
        return pairs.collect::<Vec<_>>().join(";");
    }
    let auth = key.contains("auth") && (!key.contains("author") || key.contains("authoriz"));
    let secret = auth || ["key", "x-key"].contains(&key.as_str()) || WORDS.iter().any(|w| key.contains(w));
    if secret { safe(value) } else { value }.to_string()
}

fn headers_out(rows: &[KeyValue]) -> Vec<KeyValue> {
    rows.iter().map(|r| KeyValue { value: header_out(&r.key, &r.value), ..r.clone() }).collect()
}

/// Blanks the password, or a lone token, in front of the host.
fn url_out(url: &str) -> String {
    let Some(range) = userinfo(url) else { return url.into() };
    let info = &url[range.clone()];
    let info = info.split_once(':').map_or_else(|| safe(info).to_string(), |(user, password)| format!("{user}:{}", safe(password)));
    format!("{}{info}{}", &url[..range.start], &url[range.end..])
}

/// Keeps a value from splitting or ending the query in the "raw" URL.
fn in_raw(s: &str) -> String {
    s.replace('&', "%26").replace('#', "%23")
}

fn request_out(r: &Request) -> Value {
    // A query typed into the URL has to be listed, or re-import would lose it.
    let address = url_out(&r.url);
    let (rest, fragment) = address.split_at(address.find('#').unwrap_or(address.len()));
    let (base, inline) = rest.split_once('?').unwrap_or((rest, ""));
    let mut query: Vec<String> = pieces(inline).map(str::to_string).collect();
    let mut listed: Vec<Value> = pieces(inline)
        .map(|p| match p.split_once('=') {
            Some((k, v)) => json!({ "key": k, "value": v }),
            None => json!({ "key": p, "value": null }),
        })
        .collect();
    listed.extend(list(&rows_out(&r.params)).iter().cloned());
    query.extend(r.params.iter().filter(|p| p.enabled && !p.key.is_empty()).map(|p| format!("{}={}", in_raw(&p.key).replace('=', "%3D"), in_raw(&p.value))));
    let mut raw = base.to_string();
    if !query.is_empty() {
        raw = format!("{raw}?{}", query.join("&"));
    }
    raw.push_str(fragment);

    let mut url = json!({ "raw": raw, "query": listed });
    // Postman itself builds the address from the parts, not from "raw".
    let (protocol, address) = base.split_once("://").map_or((None, base), |(p, a)| (Some(p), a));
    let (authority, path) = address.split_once('/').map_or((address, None), |(a, p)| (a, Some(p)));
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (h, Some(p)),
        _ => (authority, None),
    };
    if let Some(protocol) = protocol {
        url["protocol"] = protocol.into();
    }
    url["host"] = host.split('.').collect::<Vec<_>>().into();
    if let Some(port) = port {
        url["port"] = port.into();
    }
    if let Some(path) = path {
        url["path"] = path.split('/').collect::<Vec<_>>().into();
    }
    let mut request = json!({ "method": r.method, "header": rows_out(&headers_out(&r.headers)), "url": url });
    if let Some(auth) = auth_out(&r.auth) {
        request["auth"] = auth;
    }
    if let Some(body) = body_out(&r.body) {
        request["body"] = body;
    }
    if !r.notes.is_empty() {
        request["description"] = r.notes.clone().into();
    }
    // What Postman has no place for.
    let mut extra = Map::new();
    if r.protocol != Protocol::Http {
        extra.insert("protocol".into(), json!(r.protocol));
        extra.insert("grpc".into(), json!(Grpc { metadata: headers_out(&r.grpc.metadata), ..r.grpc.clone() }));
    }
    if !r.assertions.is_empty() {
        extra.insert("assertions".into(), json!(r.assertions));
    }
    if !r.extracts.is_empty() {
        extra.insert("extracts".into(), json!(r.extracts));
    }
    let s = &r.settings;
    let defaults = RequestSettings::default();
    if (s.timeout_ms, s.use_cookies) != (defaults.timeout_ms, defaults.use_cookies) || !s.verify_tls {
        extra.insert("settings".into(), json!(s));
    }
    if !extra.is_empty() {
        request["_rustman"] = extra.into();
    }
    let mut item = json!({ "name": r.name, "request": request });
    if !s.follow_redirects {
        item["protocolProfileBehavior"] = json!({ "followRedirects": false });
    }
    item
}

fn auth_out(a: &Auth) -> Option<Value> {
    let attrs = |pairs: &[(&str, &str)]| -> Value { pairs.iter().map(|(k, v)| json!({ "key": k, "value": v, "type": "string" })).collect() };
    let (kind, list) = match a.mode {
        AuthMode::Inherit => return None,
        AuthMode::None => return Some(json!({ "type": "noauth" })),
        AuthMode::Bearer => ("bearer", attrs(&[("token", safe(&a.token))])),
        AuthMode::Basic => ("basic", attrs(&[("username", &a.username), ("password", safe(&a.password))])),
        AuthMode::ApiKey => {
            let place = if a.place == KeyPlace::Header { "header" } else { "query" };
            ("apikey", attrs(&[("key", &a.key), ("value", safe(&a.value)), ("in", place)]))
        }
        AuthMode::Oauth2 => {
            let o = &a.oauth2;
            let signs_in = o.grant == Grant::AuthorizationCode;
            let mut pairs = vec![
                ("grant_type", if signs_in { "authorization_code_with_pkce" } else { "client_credentials" }),
                ("accessTokenUrl", &o.token_url),
                ("clientId", &o.client_id),
                ("clientSecret", safe(&o.client_secret)),
                ("scope", &o.scope),
                ("audience", &o.audience),
            ];
            if signs_in {
                pairs.extend([("authUrl", o.auth_url.as_str()), ("redirect_uri", if o.callback.is_empty() { crate::oauth::CALLBACK } else { &o.callback })]);
            }
            ("oauth2", attrs(&pairs))
        }
    };
    Some(json!({ "type": kind, kind: list }))
}

fn body_out(b: &Body) -> Option<Value> {
    let raw = |text: &str, language: &str| json!({ "mode": "raw", "raw": text, "options": { "raw": { "language": language } } });
    Some(match b.mode {
        BodyMode::None => return None,
        BodyMode::Json => raw(&b.json, "json"),
        BodyMode::Text => raw(&b.text, "text"),
        BodyMode::Xml => raw(&b.xml, "xml"),
        BodyMode::Form => json!({ "mode": "urlencoded", "urlencoded": rows_out(&b.form) }),
        BodyMode::Multipart => {
            let parts: Value = b
                .multipart
                .iter()
                .filter(|r| !r.key.is_empty() || !r.value.is_empty())
                .map(|r| {
                    let mut o = if r.is_file {
                        json!({ "key": r.key, "type": "file", "src": r.value })
                    } else {
                        json!({ "key": r.key, "type": "text", "value": r.value })
                    };
                    if !r.enabled {
                        o["disabled"] = true.into();
                    }
                    o
                })
                .collect();
            json!({ "mode": "formdata", "formdata": parts })
        }
        BodyMode::Graphql => json!({ "mode": "graphql", "graphql": { "query": b.graphql_query, "variables": b.graphql_variables } }),
        BodyMode::Binary => json!({ "mode": "file", "file": { "src": b.file_path } }),
    })
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn row(v: &Value) -> KeyValue {
    let key = if v["key"].is_null() { &v["id"] } else { &v["key"] };
    KeyValue {
        enabled: v["disabled"] != true && v["enabled"] != false,
        secret: v["type"] == "secret",
        ..KeyValue::new(text(key), text(&v["value"]))
    }
}

fn pieces(query: &str) -> impl Iterator<Item = &str> {
    query.split('&').filter(|p| !p.is_empty())
}

/// The key of a query piece as the server reads it.
fn decoded(key: &str) -> String {
    let piece = format!("{}=", key.replace('&', "%26").replace('=', "%3D"));
    url::form_urlencoded::parse(piece.as_bytes()).next().map(|p| p.0.into_owned()).unwrap_or_default()
}

/// Rewrites Postman's dynamic variables to the built-in ones and collects those that have none.
fn dynamic(v: &mut Value, unknown: &mut Vec<String>) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|v| dynamic(v, unknown)),
        Value::Object(o) => o.iter_mut().filter(|(k, _)| !["event", "response"].contains(&k.as_str())).for_each(|(_, v)| dynamic(v, unknown)),
        Value::String(s) if s.contains("{{") => {
            let mut out = String::new();
            let mut rest = s.as_str();
            while let Some(start) = rest.find("{{") {
                let Some(len) = rest[start + 2..].find("}}") else { break };
                let end = start + len + 4;
                match rest[start + 2..end - 2].trim() {
                    "$guid" | "$randomUUID" => {
                        out.push_str(&rest[..start]);
                        out.push_str("{{$uuid}}");
                    }
                    name => {
                        if name.starts_with('$') && !["$uuid", "$timestamp", "$isoTimestamp", "$randomInt"].contains(&name) && !unknown.iter().any(|u| u == name) {
                            unknown.push(name.into());
                        }
                        out.push_str(&rest[..end]);
                    }
                }
                rest = &rest[end..];
            }
            out.push_str(rest);
            *s = out;
        }
        _ => {}
    }
}

fn dynamic_in(v: &Value, warnings: &mut Vec<String>) -> Value {
    let mut v = v.clone();
    let mut unknown = vec![];
    dynamic(&mut v, &mut unknown);
    if !unknown.is_empty() {
        warnings.push(format!("These Postman variables have no equivalent and are sent as written: {}.", unknown.join(", ")));
    }
    v
}

fn scripts(v: &Value, name: &str, warnings: &mut Vec<String>) {
    let has_code = list(&v["event"]).iter().any(|e| {
        let exec = &e["script"]["exec"];
        exec.as_str().is_some_and(|s| !s.trim().is_empty()) || list(exec).iter().any(|l| !text(l).trim().is_empty())
    });
    if has_code {
        warnings.push(format!("Scripts in \"{name}\" were not imported."));
    }
}

pub fn collection(v: &Value) -> ImportResult {
    let name = v["info"]["name"].as_str().unwrap_or("Imported collection").to_string();
    let mut warnings = vec![];
    let v = &dynamic_in(v, &mut warnings);
    let mut variables: Vec<KeyValue> = list(&v["variable"]).iter().map(row).collect();
    scripts(v, &name, &mut warnings);
    let items = items_in(&v["item"], &mut variables, &mut warnings);
    let auth = auth_in(&v["auth"], &name, &mut warnings);
    let collections = vec![Collection { name, auth, variables, items, ..Collection::default() }];
    ImportResult { format: "postman".into(), collections, warnings, ..ImportResult::default() }
}

fn items_in(v: &Value, variables: &mut Vec<KeyValue>, warnings: &mut Vec<String>) -> Vec<Item> {
    let mut out = vec![];
    for item in list(v) {
        let name = item["name"].as_str().unwrap_or_default().to_string();
        scripts(item, &name, warnings);
        if item["item"].is_array() {
            let auth = auth_in(&item["auth"], &name, warnings);
            let items = items_in(&item["item"], variables, warnings);
            out.push(Item::Folder(Folder { name, auth, items, ..Folder::default() }));
        } else if item["request"].is_object() || item["request"].is_string() {
            out.push(Item::Request(request_in(item, name, variables, warnings)));
        } else {
            warnings.push(format!("\"{name}\" has no request and was skipped."));
        }
    }
    out
}

fn request_in(item: &Value, name: String, variables: &mut Vec<KeyValue>, warnings: &mut Vec<String>) -> Request {
    let v = &item["request"];
    let mut r = Request { name, ..Request::default() };
    r.method = v["method"].as_str().unwrap_or("GET").to_string();
    let url = if v.is_string() { v } else { &v["url"] };
    let mut raw = url.as_str().or_else(|| url["raw"].as_str()).unwrap_or_default().to_string();
    if raw.is_empty() && url.is_object() {
        let join = |v: &Value, sep: &str| v.as_str().map(str::to_string).unwrap_or_else(|| list(v).iter().map(text).collect::<Vec<_>>().join(sep));
        raw = join(&url["host"], ".");
        if let Some(protocol) = url["protocol"].as_str() {
            raw = format!("{protocol}://{raw}");
        }
        if !url["port"].is_null() {
            raw = format!("{raw}:{}", text(&url["port"]));
        }
        let path = join(&url["path"], "/");
        if !path.is_empty() {
            raw = format!("{raw}/{}", path.trim_start_matches('/'));
        }
    }
    // Postman writes null for a key without "=", which only the URL can keep.
    let bare = |q: &&Value| q["value"].is_null() && row(q).enabled && !row(q).key.is_empty();
    let (rest, fragment) = raw.split_at(raw.find('#').unwrap_or(raw.len()));
    let (base, inline) = rest.split_once('?').unwrap_or((rest, ""));
    r.params = list(&url["query"]).iter().filter(|q| !bare(q)).map(row).collect();
    // A query only in the raw URL (some exporters write "query": []) is added.
    let known: Vec<String> = r.params.iter().map(|p| decoded(&p.key)).collect();
    let mut missing: Vec<String> = pieces(inline).filter(|q| q.split_once('=').is_none_or(|(k, _)| !known.contains(&decoded(k)))).map(str::to_string).collect();
    for q in list(&url["query"]).iter().filter(bare) {
        let key = in_raw(&text(&q["key"])).replace('=', "%3D");
        if !pieces(inline).any(|p| decoded(p.split_once('=').map_or(p, |x| x.0)) == decoded(&key)) {
            missing.push(key);
        }
    }
    let mut query = missing.join("&");
    if !has_bare_key(&query) {
        r.params.extend(pieces(&query).filter_map(|p| p.split_once('=')).map(|(k, v)| KeyValue::new(k, v)));
        query.clear();
    }
    let mut base = base.to_string();
    // ":id" path variables become {{id}} with a collection variable.
    for var in list(&url["variable"]).iter().map(row).filter(|r| !r.key.is_empty()) {
        let is_var = |s: &str| s.strip_prefix(':') == Some(var.key.as_str());
        if base.split('/').any(is_var) {
            let name = format!("{{{{{}}}}}", variable(variables, &var.key, &var.value));
            base = base.split('/').map(|s| if is_var(s) { name.as_str() } else { s }).collect::<Vec<_>>().join("/");
        }
    }
    if !query.is_empty() {
        base = format!("{base}?{query}");
    }
    r.url = base + fragment;

    r.headers = match &v["header"] {
        Value::String(s) => s.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| KeyValue::new(k.trim(), v.trim())).collect(),
        h => list(h).iter().map(row).collect(),
    };
    r.auth = auth_in(&v["auth"], &r.name, warnings);
    r.notes = v["description"].as_str().or_else(|| v["description"]["content"].as_str()).unwrap_or_default().to_string();
    body_in(&v["body"], &mut r, warnings);

    let extra = &v["_rustman"];
    let get = |key: &str| extra.get(key).cloned().unwrap_or(Value::Null);
    if let Ok(x) = serde_json::from_value(get("protocol")) {
        r.protocol = x;
    }
    if let Ok(x) = serde_json::from_value(get("grpc")) {
        r.grpc = x;
    }
    if let Ok(x) = serde_json::from_value(get("assertions")) {
        r.assertions = x;
    }
    if let Ok(x) = serde_json::from_value(get("extracts")) {
        r.extracts = x;
    }
    if let Ok(x) = serde_json::from_value(get("settings")) {
        r.settings = x;
    }
    if item["protocolProfileBehavior"]["followRedirects"] == false {
        r.settings.follow_redirects = false;
    }
    r
}

/// v2.1 lists the fields as {key, value}; v2.0 uses a plain object.
fn auth_in(v: &Value, name: &str, warnings: &mut Vec<String>) -> Auth {
    let mut a = Auth::default();
    let Some(kind) = v["type"].as_str() else { return a };
    let fields = &v[kind];
    let get = |key: &str| match fields.as_array() {
        Some(list) => list.iter().find(|f| f["key"] == key).map(|f| text(&f["value"])).unwrap_or_default(),
        None => text(&fields[key]),
    };
    a.mode = match kind {
        "noauth" => AuthMode::None,
        "bearer" => {
            a.token = get("token");
            AuthMode::Bearer
        }
        "basic" => {
            (a.username, a.password) = (get("username"), get("password"));
            AuthMode::Basic
        }
        "apikey" => {
            (a.key, a.value) = (get("key"), get("value"));
            a.place = if get("in") == "query" { KeyPlace::Query } else { KeyPlace::Header };
            AuthMode::ApiKey
        }
        "oauth2" if get("grant_type") == "client_credentials" || (get("grant_type").starts_with("authorization_code") && !get("authUrl").is_empty()) => {
            let signs_in = get("grant_type") != "client_credentials";
            // Postman's own callback pages cannot bring the browser back here.
            let callback = get("redirect_uri");
            let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"].iter().any(|h| callback.starts_with(h));
            if signs_in && !callback.is_empty() && !local {
                warnings.push(format!("\"{name}\" signs in through {callback}. Register {} with the provider to sign in from Yonder.", crate::oauth::CALLBACK));
            }
            a.oauth2 = OAuth2 {
                grant: if signs_in { Grant::AuthorizationCode } else { Grant::ClientCredentials },
                auth_url: if signs_in { get("authUrl") } else { String::new() },
                callback: if signs_in && local && callback != crate::oauth::CALLBACK { callback } else { String::new() },
                token_url: get("accessTokenUrl"),
                client_id: get("clientId"),
                client_secret: get("clientSecret"),
                scope: get("scope"),
                audience: get("audience"),
            };
            AuthMode::Oauth2
        }
        "oauth2" if !get("accessToken").is_empty() => {
            a.token = get("accessToken");
            AuthMode::Bearer
        }
        other => {
            warnings.push(format!("\"{name}\" uses {other} authentication, which is not supported."));
            AuthMode::None
        }
    };
    a
}

fn body_in(v: &Value, r: &mut Request, warnings: &mut Vec<String>) {
    let b = &mut r.body;
    match v["mode"].as_str() {
        Some("raw") => {
            let raw = text(&v["raw"]);
            let header = r.headers.iter().find(|h| h.enabled && h.key.eq_ignore_ascii_case("content-type"));
            let kind = v["options"]["raw"]["language"].as_str().or(header.map(|h| h.value.as_str())).unwrap_or_default();
            if kind.contains("json") {
                (b.mode, b.json) = (BodyMode::Json, raw);
            } else if kind.contains("xml") {
                (b.mode, b.xml) = (BodyMode::Xml, raw);
            } else {
                (b.mode, b.text) = (BodyMode::Text, raw);
            }
        }
        Some("urlencoded") => (b.mode, b.form) = (BodyMode::Form, list(&v["urlencoded"]).iter().map(row).collect()),
        Some("formdata") => {
            b.mode = BodyMode::Multipart;
            for part in list(&v["formdata"]) {
                let base = KeyValue { secret: false, ..row(part) };
                if part["type"] != "file" {
                    b.multipart.push(base);
                    continue;
                }
                // Several files under one name become one row each.
                let sources = part["src"].as_array().cloned().unwrap_or_else(|| vec![part["src"].clone()]);
                for src in sources {
                    b.multipart.push(KeyValue { id: new_id(), value: text(&src), is_file: true, ..base.clone() });
                }
            }
        }
        Some("graphql") => {
            b.mode = BodyMode::Graphql;
            b.graphql_query = text(&v["graphql"]["query"]);
            b.graphql_variables = text(&v["graphql"]["variables"]);
        }
        Some("file") => (b.mode, b.file_path) = (BodyMode::Binary, text(&v["file"]["src"])),
        Some(other) => warnings.push(format!("\"{}\" has an unsupported body mode: {other}.", r.name)),
        None => {}
    }
    if v["disabled"] == true {
        b.mode = BodyMode::None;
    }
}

pub fn environment(v: &Value) -> ImportResult {
    let name = v["name"].as_str().unwrap_or("Imported environment").to_string();
    let mut warnings = vec![];
    let v = dynamic_in(v, &mut warnings);
    let variables = list(&v["values"]).iter().map(row).collect();
    let environments = vec![Environment { name, variables, ..Environment::default() }];
    ImportResult { format: "postmanEnvironment".into(), environments, warnings, ..ImportResult::default() }
}
