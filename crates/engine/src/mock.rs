//! A local server that answers as described by API files: HTTP, and gRPC over plaintext HTTP/2.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited, StreamBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::header::{self, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{HeaderMap, Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, MethodDescriptor};
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::net::TcpListener;

use crate::convert::{self, openapi};
use crate::grpc::{json as grpc_json, schema};
use crate::model::Item;
use openapi::{entries, list, resolve, text};

const MAX_BODY: usize = 10 * 1024 * 1024;
const MAX_LOG_BODY: usize = 64 * 1024;
const MAX_LOG: usize = 200;
/// Limits for generated bodies: recursive and branching schemas would otherwise never end.
const MAX_DEPTH: usize = 24;
const MAX_NODES: usize = 5000;
const MAX_BYTES: usize = 1 << 20;

pub struct Options {
    pub host: String,
    pub port: u16,
    pub delay_ms: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options { host: "127.0.0.1".into(), port: 0, delay_ms: 0 }
    }
}

#[derive(Serialize, Clone)]
pub struct RouteInfo {
    pub method: String,
    pub path: String,
}

/// One received request.
#[derive(Serialize, Clone)]
pub struct Entry {
    pub time: String,
    pub method: String,
    pub path: String,
    pub query: String,
    pub status: u16,
    pub headers: Map<String, Value>,
    pub body: String,
    pub truncated: bool,
}

pub type Log = Arc<dyn Fn(&Entry) + Send + Sync>;

struct Segment {
    prefix: String,
    name: Option<String>,
    suffix: String,
}

struct Route {
    method: String,
    path: String,
    segments: Vec<Segment>,
    /// The document that `$ref`s point into.
    doc: usize,
    /// Required parameters as (place, name).
    required: Vec<(String, String)>,
    body_required: bool,
    /// Shaped like OpenAPI `responses`, whatever the source.
    responses: Value,
    /// Saved responses are sent exactly as written.
    saved: bool,
}

struct Call {
    path: String,
    /// The framed sample message.
    frame: Bytes,
    server_streaming: bool,
    client_streaming: bool,
}

#[derive(Default)]
pub struct Mock {
    /// Answers server reflection.
    pool: Option<DescriptorPool>,
    calls: Vec<Call>,
    docs: Vec<Value>,
    routes: Vec<Route>,
    warnings: Vec<String>,
}

impl Mock {
    pub async fn load(files: Vec<String>) -> Result<Mock, String> {
        if files.is_empty() {
            return Err("Name at least one file to mock.".into());
        }
        let mut mock = Mock::default();
        let (protos, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.to_ascii_lowercase().ends_with(".proto"));
        if !protos.is_empty() {
            let pool = schema::compile(protos).await?;
            mock.proto(&pool)?;
            mock.pool = Some(pool);
        }
        for file in files {
            let content = tokio::fs::read_to_string(&file).await.map_err(|e| format!("Cannot read {file}: {e}"))?;
            mock.add(&file, content.trim_start_matches('\u{feff}'))?;
        }
        if mock.routes.is_empty() && mock.calls.is_empty() {
            return Err("The files describe nothing to serve.".into());
        }
        Ok(mock)
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn routes(&self) -> Vec<RouteInfo> {
        let http = self.routes.iter().map(|r| RouteInfo { method: r.method.clone(), path: r.path.clone() });
        http.chain(self.calls.iter().map(|c| RouteInfo { method: "GRPC".into(), path: c.path.clone() })).collect()
    }

    fn proto(&mut self, pool: &DescriptorPool) -> Result<(), String> {
        for service in pool.services().filter(|s| !schema::is_reflection(s.full_name())) {
            for method in service.methods() {
                self.calls.push(Call {
                    path: format!("/{}/{}", service.full_name(), method.name()),
                    frame: frame(&method)?,
                    server_streaming: method.is_server_streaming(),
                    client_streaming: method.is_client_streaming(),
                });
            }
        }
        Ok(())
    }

    fn add(&mut self, file: &str, content: &str) -> Result<(), String> {
        let parsed = serde_json::from_str::<Value>(content).ok();
        match parsed {
            Some(v) if openapi::is_spec(&v) => self.spec(v),
            Some(v) if v["info"].is_object() && v["item"].is_array() => {
                self.postman(&v, &v, 0);
                Ok(())
            }
            None if openapi::parse_yaml(content).is_ok_and(|v| openapi::is_spec(&v)) => self.spec(openapi::parse_yaml(content)?),
            _ => {
                let imported = convert::import(content, Some(file)).map_err(|e| format!("{file}: {e}"))?;
                for c in &imported.collections {
                    let variables: Vec<_> = c.variables.iter().map(|v| (v.key.clone(), v.value.clone())).collect();
                    self.items(&c.items, &variables, 0);
                }
                if imported.collections.is_empty() {
                    return Err(format!("{file} is not an API description or collection."));
                }
                Ok(())
            }
        }
    }

    fn spec(&mut self, root: Value) -> Result<(), String> {
        let paths = root["paths"].as_object().ok_or("The API description has no paths.")?;
        let base = url_path(&openapi::base_url(&root));
        let doc = self.docs.len();
        for (path, item) in paths {
            let item = resolve(&root, item);
            for (method, op) in entries(item) {
                if !["get", "put", "post", "delete", "options", "head", "patch", "trace"].contains(&method.as_str()) {
                    continue;
                }
                let mut required: Vec<(String, String)> = vec![];
                let mut body_required = resolve(&root, &op["requestBody"])["required"] == true;
                // The operation's parameters override those of the path.
                let mut seen = vec![];
                for p in list(&op["parameters"]).iter().chain(list(&item["parameters"])) {
                    let p = resolve(&root, p);
                    let key = (text(&p["in"]), text(&p["name"]));
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(key.clone());
                    if p["required"] != true {
                        continue;
                    }
                    match key.0.as_str() {
                        "body" | "formData" => body_required = true,
                        "query" | "header" | "cookie" => required.push(key),
                        _ => {}
                    }
                }
                let responses = op["responses"].clone();
                self.route(&method.to_uppercase(), &format!("{base}{path}"), Route { doc, required, body_required, responses, ..blank() });
            }
        }
        self.docs.push(root);
        Ok(())
    }

    fn postman(&mut self, root: &Value, folder: &Value, depth: usize) {
        for item in list(&folder["item"]) {
            if item["item"].is_array() {
                if depth < MAX_DEPTH {
                    self.postman(root, item, depth + 1);
                }
                continue;
            }
            let request = &item["request"];
            let url = if request.is_string() { request } else { &request["url"] };
            let mut raw = url.as_str().or_else(|| url["raw"].as_str()).unwrap_or_default().to_string();
            if raw.is_empty() {
                raw = format!("/{}", list(&url["path"]).iter().map(text).collect::<Vec<_>>().join("/"));
            }
            let variables: Vec<_> = list(&root["variable"]).iter().map(|v| (text(&v["key"]), text(&v["value"]))).collect();
            let mut responses = Map::new();
            for saved in list(&item["response"]) {
                let code = saved["code"].as_u64().unwrap_or(200).to_string();
                let kind = list(&saved["header"]).iter().find(|h| text(&h["key"]).eq_ignore_ascii_case("content-type"));
                let body = text(&saved["body"]);
                let fallback = if serde_json::from_str::<Value>(&body).is_ok() { "application/json" } else { "text/plain" };
                let kind = kind.map_or_else(|| fallback.to_string(), |h| text(&h["value"]));
                let response = responses.entry(code).or_insert_with(|| json!({ "content": {} }));
                let media = &mut response["content"][kind];
                let name = text(&saved["name"]);
                media["examples"][name]["value"] = body.into();
            }
            let method = request["method"].as_str().unwrap_or("GET").to_uppercase();
            self.collected(&method, &raw, &variables, responses);
        }
    }

    fn items(&mut self, items: &[Item], variables: &[(String, String)], depth: usize) {
        for item in items {
            match item {
                Item::Folder(f) if depth < MAX_DEPTH => self.items(&f.items, variables, depth + 1),
                Item::Request(r) => self.collected(&r.method.to_uppercase(), &r.url, variables, Map::new()),
                _ => {}
            }
        }
    }

    /// A route from a saved request, whose URL may be built from variables.
    fn collected(&mut self, method: &str, url: &str, variables: &[(String, String)], mut responses: Map<String, Value>) {
        let mut url = url.to_string();
        // Only the leading variable is an address; the others are path parameters.
        for (key, value) in variables {
            if let Some(rest) = url.strip_prefix(&format!("{{{{{key}}}}}")) {
                url = format!("{value}{rest}");
                break;
            }
        }
        let saved = !responses.is_empty();
        if !saved {
            responses.insert("200".into(), json!({ "content": { "application/json": { "example": {} } } }));
        }
        let path = url_path(&url);
        let path = if path.is_empty() { "/".into() } else { path };
        self.route(method, &path, Route { saved, responses: responses.into(), ..blank() });
    }

    fn route(&mut self, method: &str, path: &str, mut route: Route) {
        route.method = method.into();
        route.segments = split(path).map(segment).collect();
        route.path = path.into();
        if self.routes.iter().any(|r| r.method == route.method && r.path == route.path) {
            self.warnings.push(format!("{method} {path} is defined twice; the first one is served."));
        } else {
            self.routes.push(route);
        }
    }

    /// The best route for each method on this path: fixed text wins over parameters.
    fn matching(&self, path: &str) -> Vec<(&Route, Vec<(String, String)>)> {
        let parts: Vec<String> = split(path).map(decode).collect();
        let mut found: Vec<_> = self
            .routes
            .iter()
            .filter(|r| r.segments.len() == parts.len())
            .filter_map(|r| {
                let mut params = vec![];
                let mut rank = vec![];
                for (s, part) in r.segments.iter().zip(&parts) {
                    match &s.name {
                        None if s.prefix == *part => rank.push(2),
                        None => return None,
                        Some(name) => {
                            let value = part.strip_prefix(&s.prefix)?.strip_suffix(&s.suffix)?;
                            if value.is_empty() {
                                return None;
                            }
                            params.push((name.clone(), value.to_string()));
                            rank.push(u8::from(!s.prefix.is_empty() || !s.suffix.is_empty()));
                        }
                    }
                }
                Some((rank, r, params))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0));
        found.into_iter().map(|(_, r, p)| (r, p)).collect()
    }

    fn similar(&self, path: &str) -> Vec<String> {
        let parts: Vec<&str> = split(path).collect();
        let mut scored: Vec<_> = self
            .routes
            .iter()
            .map(|r| {
                let same = r.segments.iter().filter(|s| s.name.is_none() && parts.contains(&s.prefix.as_str())).count();
                (same * 4, r.segments.len().abs_diff(parts.len()), format!("{} {}", r.method, r.path))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().take(5).map(|s| s.2).collect()
    }
}

fn blank() -> Route {
    Route { method: String::new(), path: String::new(), segments: vec![], doc: 0, required: vec![], body_required: false, responses: Value::Null, saved: false }
}

/// The path of a URL, without server, query or trailing slash.
fn url_path(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("", |i| &rest[i..]),
        None if url.starts_with("{{") => url.find('/').map_or("", |i| &url[i..]),
        // `localhost:3000/x` has a server, `v1/x` does not.
        None => match url.split_once('/') {
            Some((host, _)) if host.contains(':') || host.contains('.') || host == "localhost" => &url[host.len()..],
            _ => url,
        },
    };
    let path = path.trim_matches('/');
    if path.is_empty() { String::new() } else { format!("/{path}") }
}

fn split(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|s| !s.is_empty())
}

/// `{id}`, `{{id}}`, `:id` and `file-{id}.json`.
fn segment(s: &str) -> Segment {
    let fixed = |s: &str| Segment { prefix: s.into(), name: None, suffix: String::new() };
    let param = |prefix: &str, name: &str, suffix: &str| Segment { prefix: prefix.into(), name: Some(name.into()), suffix: suffix.into() };
    if let Some(name) = s.strip_prefix(':') {
        return param("", name, "");
    }
    match s.split_once('{').and_then(|(prefix, rest)| Some((prefix, rest.split_once('}')?))) {
        Some((prefix, (name, suffix))) => param(prefix, name.trim_start_matches('{'), suffix.strip_prefix('}').unwrap_or(suffix)),
        None => fixed(s),
    }
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |j: usize| bytes.get(j).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Builds a value from a schema; the same schema always gives the same value.
struct Generator<'a> {
    root: &'a Value,
    refs: Vec<&'a str>,
    nodes: usize,
    bytes: usize,
}

impl<'a> Generator<'a> {
    /// None where a cycle or a limit stops.
    fn value(&mut self, schema: &'a Value, depth: usize) -> Option<Value> {
        self.nodes += 1;
        if depth > MAX_DEPTH || self.nodes > MAX_NODES || self.bytes > MAX_BYTES {
            return None;
        }
        if let Some(r) = schema["$ref"].as_str() {
            if self.refs.contains(&r) {
                return None;
            }
            self.refs.push(r);
            let out = self.value(resolve(self.root, schema), depth + 1);
            self.refs.pop();
            return out;
        }
        let given = schema.get("example").or_else(|| schema["examples"].get(0));
        if let Some(v) = given.or_else(|| schema.get("default")).or_else(|| schema.get("const")).or_else(|| schema["enum"].get(0)) {
            self.bytes += v.to_string().len();
            return (self.bytes <= MAX_BYTES).then(|| v.clone());
        }
        if let Some(parts) = schema["allOf"].as_array() {
            let mut merged = Map::new();
            let mut other = None;
            for part in parts {
                match self.value(part, depth + 1) {
                    Some(Value::Object(o)) => merged.extend(o),
                    v => other = v.or(other),
                }
            }
            merged.extend(self.object(schema, depth));
            return if merged.is_empty() { other } else { Some(merged.into()) };
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(options) = schema[key].as_array() {
                let first = options.iter().find(|o| o["type"] != "null").or(options.first())?;
                return self.value(first, depth + 1);
            }
        }
        let kind = schema["type"].as_str().or_else(|| list(&schema["type"]).iter().filter_map(Value::as_str).find(|t| *t != "null"));
        Some(match kind {
            Some("array") => {
                let max = schema["maxItems"].as_u64().unwrap_or(u64::MAX);
                let count = schema["minItems"].as_u64().unwrap_or(1).clamp(1, 20).min(max);
                (0..count).map_while(|_| self.value(&schema["items"], depth + 1)).collect::<Vec<_>>().into()
            }
            Some("integer") => (number(schema, 1.0) as i64).into(),
            Some("number") => number(schema, 0.5).into(),
            Some("boolean") => true.into(),
            Some("string") => {
                let s = string(schema);
                self.bytes += s.len();
                s.into()
            }
            Some("object") => self.object(schema, depth).into(),
            _ if schema["properties"].is_object() || schema["additionalProperties"].is_object() => self.object(schema, depth).into(),
            _ => Value::Null,
        })
    }

    fn object(&mut self, schema: &'a Value, depth: usize) -> Map<String, Value> {
        let mut out = Map::new();
        for (name, property) in entries(&schema["properties"]) {
            if self.nodes > MAX_NODES || self.bytes > MAX_BYTES {
                break;
            }
            if resolve(self.root, property)["writeOnly"] != true
                && let Some(v) = self.value(property, depth + 1)
            {
                self.bytes += name.len();
                out.insert(name.clone(), v);
            }
        }
        if !schema["properties"].is_object()
            && schema["additionalProperties"].is_object()
            && let Some(v) = self.value(&schema["additionalProperties"], depth + 1)
        {
            out.insert("key".into(), v);
        }
        out
    }
}

/// Zero, moved inside the bounds.
fn number(schema: &Value, step: f64) -> f64 {
    let mut n: f64 = 0.0;
    // OpenAPI 3.1 gives a number for the exclusive bounds, older versions a flag.
    if let Some(min) = schema["exclusiveMinimum"].as_f64() {
        n = n.max(min + step);
    } else if let Some(min) = schema["minimum"].as_f64() {
        n = n.max(if schema["exclusiveMinimum"] == true { min + step } else { min });
    }
    if let Some(max) = schema["exclusiveMaximum"].as_f64() {
        n = n.min(max - step);
    } else if let Some(max) = schema["maximum"].as_f64() {
        n = n.min(if schema["exclusiveMaximum"] == true { max - step } else { max });
    }
    n
}

fn string(schema: &Value) -> String {
    let fixed = match schema["format"].as_str() {
        Some("date-time") => Some("2024-01-01T00:00:00Z"),
        Some("date") => Some("2024-01-01"),
        Some("uuid") => Some("00000000-0000-4000-8000-000000000000"),
        Some("email") => Some("user@example.com"),
        Some("uri" | "url") => Some("https://example.com"),
        _ => None,
    };
    if let Some(s) = fixed {
        return s.into();
    }
    let min = schema["minLength"].as_u64().unwrap_or(0).min(1024) as usize;
    let max = schema["maxLength"].as_u64().unwrap_or(1024).min(1024) as usize;
    let mut s = "string".to_string();
    while s.len() < min {
        s.push('x');
    }
    s.truncate(max);
    s
}

struct Reply {
    status: u16,
    content_type: Option<String>,
    body: Vec<u8>,
    allow: Option<String>,
}

fn reply(status: u16, body: &Value) -> Reply {
    Reply { status, content_type: Some("application/json".into()), body: body.to_string().into_bytes(), allow: None }
}

fn failure(status: u16, message: impl Into<String>) -> Reply {
    reply(status, &json!({ "error": message.into() }))
}

fn empty(status: u16) -> Reply {
    Reply { status, content_type: None, body: vec![], allow: None }
}

/// `code=404` or `example=name` from `Prefer`, or `?__code=404`.
fn preference(headers: &HeaderMap, query: &[(String, String)], name: &str) -> Option<String> {
    if let Some((_, v)) = query.iter().find(|(k, _)| k.strip_prefix("__") == Some(name)) {
        return Some(v.clone());
    }
    headers
        .get_all("prefer")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split([',', ';']))
        .filter_map(|v| v.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.trim_matches('"').to_string())
}

fn answer(mock: &Mock, route: &Route, params: &[(String, String)], headers: &HeaderMap, query: &[(String, String)]) -> Reply {
    let root = mock.docs.get(route.doc).unwrap_or(&Value::Null);
    let all: Vec<(&String, &Value)> = entries(&route.responses).filter(|(k, _)| !k.starts_with("x-")).collect();
    let code = |key: &str| key.replace(['X', 'x'], "0").parse::<u16>().ok().filter(|c| (200..600).contains(c));
    let find = |key: &str| all.iter().find(|(k, _)| k.eq_ignore_ascii_case(key));
    let lowest = all.iter().filter(|(k, _)| code(k).is_some_and(|c| c < 300)).min_by_key(|(k, _)| code(k));
    let chosen = match preference(headers, query, "code") {
        Some(wanted) => {
            let Some(status) = code(&wanted) else { return failure(400, format!("'{wanted}' is not a status code.")) };
            let range = format!("{}XX", status / 100);
            match find(&wanted).or_else(|| find(&range)).or_else(|| find("default")) {
                Some((_, r)) => Some((status, *r)),
                None => return failure(400, format!("Status {status} is not declared for {} {}.", route.method, route.path)),
            }
        }
        None => lowest.or_else(|| find("default")).or_else(|| all.first()).map(|(k, r)| (code(k).unwrap_or(200), *r)),
    };
    let Some((status, response)) = chosen else { return empty(200) };
    let response = resolve(root, response);

    let json_type = |t: &str| t.contains("json") || t == "*/*";
    let wanted = preference(headers, query, "example");
    // Swagger 2 has `schema` and `examples` on the response itself.
    let swagger = response["content"].is_null();
    let mut media: Vec<(String, &Value)> = entries(&response["content"]).map(|(k, v)| (k.clone(), v)).collect();
    media.sort_by_key(|(t, m)| (wanted.as_ref().is_some_and(|w| m["examples"].get(w).is_none()), !json_type(t)));
    let (mut content_type, mut value, schema) = match media.first() {
        Some((t, m)) => {
            let named = match &wanted {
                Some(name) => match m["examples"].get(name) {
                    Some(e) => Some(e),
                    None => return failure(400, format!("There is no example named '{name}'.")),
                },
                None => None,
            };
            let first = || m["examples"].as_object().and_then(|e| e.values().next());
            let value = match named {
                Some(e) => resolve(root, e).get("value"),
                None => m.get("example").or_else(|| first().and_then(|e| resolve(root, e).get("value"))),
            };
            (t.clone(), value.cloned(), m.get("schema"))
        }
        None => {
            if let Some(name) = &wanted {
                return failure(400, format!("There is no example named '{name}'."));
            }
            let example = entries(&response["examples"]).min_by_key(|(t, _)| !json_type(t));
            let kind = example.map_or("application/json", |e| e.0.as_str()).to_string();
            (kind, example.map(|e| e.1.clone()), response.get("schema").filter(|_| swagger))
        }
    };
    if value.is_none() {
        value = schema.and_then(|s| Generator { root, refs: vec![], nodes: 0, bytes: 0 }.value(s, 0));
    }
    if content_type.contains('*') {
        content_type = "application/json".into();
    }
    let Some(mut value) = value.filter(|_| status != 204 && status != 205) else { return empty(status) };
    if status < 300
        && !route.saved
        && let Value::Object(fields) = &mut value
    {
        for (name, param) in params {
            let Some(field) = fields.get_mut(name) else { continue };
            let typed = serde_json::from_str::<Value>(param).ok();
            match field {
                Value::String(s) => *s = param.clone(),
                Value::Number(n) => {
                    if let Some(Value::Number(new)) = typed
                        && (new.as_i64().is_some() || n.as_i64().is_none())
                    {
                        *n = new;
                    }
                }
                Value::Bool(b) => *b = param.parse().unwrap_or(*b),
                _ => {}
            }
        }
    }
    let body = match value {
        Value::String(s) if route.saved || !json_type(&content_type) => s.into_bytes(),
        v => v.to_string().into_bytes(),
    };
    Reply { status, content_type: Some(content_type), body, allow: None }
}

/// A sample of the output type, with the gRPC length prefix.
fn frame(method: &MethodDescriptor) -> Result<Bytes, String> {
    let fail = |e: serde_json::Error| format!("Cannot build a sample for {}: {e}", method.full_name());
    let sample = grpc_json::sample(&method.output(), false);
    let mut json = serde_json::Deserializer::from_str(&sample);
    let message = DynamicMessage::deserialize(method.output(), &mut json).map_err(fail)?.encode_to_vec();
    Ok(framed(&message))
}
fn framed(message: &[u8]) -> Bytes {
    let mut out = vec![0];
    out.extend((message.len() as u32).to_be_bytes());
    out.extend(message);
    out.into()
}

type Body = BoxBody<Bytes, std::convert::Infallible>;

/// Messages then the status in trailers; an error is sent as headers only.
fn grpc_response(frames: Vec<Bytes>, code: u8) -> Response<Body> {
    let mut trailers = HeaderMap::new();
    trailers.insert("grpc-status", HeaderValue::from(u16::from(code)));
    let mut response = if code == 0 {
        let frames = frames.into_iter().map(Frame::data).chain([Frame::trailers(trailers)]).map(Ok);
        Response::new(StreamBody::new(tokio_stream::iter(frames.collect::<Vec<_>>())).boxed())
    } else {
        let mut response = Response::new(Full::default().boxed());
        response.headers_mut().extend(trailers);
        response
    };
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
    response
}

/// Answers each question as it arrives: a client asks the next one only after reading the last answer.
fn reflection(pool: DescriptorPool, body: Incoming) -> Response<Body> {
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        let (mut body, mut waiting, mut code) = (Limited::new(body, MAX_BODY), Vec::new(), 0u16);
        'read: while let Some(Ok(part)) = body.frame().await {
            let Ok(data) = part.into_data() else { continue };
            waiting.extend_from_slice(&data);
            while let Some(size) = waiting.get(1..5).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize).filter(|n| waiting.len() - 5 >= *n) {
                let message: Vec<u8> = waiting.drain(..5 + size).collect();
                // Compressed messages were never offered.
                let Some(answer) = Some(&message).filter(|m| m[0] == 0).and_then(|m| schema::answer(&pool, &m[5..]).ok()) else {
                    code = 3;
                    break 'read;
                };
                if tx.send(Ok(Frame::data(framed(&answer)))).await.is_err() {
                    return;
                }
            }
        }
        let _ = tx.send(Ok(Frame::trailers(HeaderMap::from_iter([(HeaderName::from_static("grpc-status"), HeaderValue::from(code))])))).await;
    });
    let mut response = Response::new(StreamBody::new(tokio_stream::wrappers::ReceiverStream::new(rx)).boxed());
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/grpc"));
    response
}

struct State {
    mock: Mock,
    delay: Duration,
    log: Log,
    entries: Mutex<VecDeque<Entry>>,
}

impl State {
    fn entries(&self) -> std::sync::MutexGuard<'_, VecDeque<Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn control(&self, method: &Method, path: &str) -> Reply {
        match (method.as_str(), path) {
            ("GET", "/__yonder/routes") => reply(200, &json!(self.mock.routes())),
            ("GET", "/__yonder/requests") => reply(200, &json!(*self.entries())),
            ("DELETE", "/__yonder/requests") => {
                self.entries().clear();
                empty(204)
            }
            _ => failure(404, "Use GET /__yonder/routes, or GET or DELETE /__yonder/requests."),
        }
    }

    fn respond(&self, method: &Method, path: &str, headers: &HeaderMap, query: &str, body: &[u8]) -> Reply {
        let found = self.mock.matching(path);
        if found.is_empty() {
            return reply(404, &json!({ "error": format!("No route for {path}."), "similar": self.mock.similar(path) }));
        }
        let mut allow: Vec<&str> = found.iter().map(|(r, _)| r.method.as_str()).collect();
        if allow.contains(&"GET") {
            allow.push("HEAD");
        }
        allow.push("OPTIONS");
        allow.sort();
        allow.dedup();
        let allow = allow.join(", ");
        if method == Method::OPTIONS {
            return Reply { allow: Some(allow), ..empty(204) };
        }
        let by = |m: &str| found.iter().find(|(r, _)| r.method == m);
        let Some((route, params)) = by(method.as_str()).or_else(|| by("GET").filter(|_| method == Method::HEAD)) else {
            return Reply { allow: Some(allow), ..failure(405, format!("{method} is not allowed on {path}.")) };
        };
        let query: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
        for (place, name) in &route.required {
            let present = match place.as_str() {
                "query" => query.iter().any(|(k, _)| k == name || k.strip_prefix(name.as_str()).is_some_and(|r| r.starts_with('['))),
                "header" => headers.contains_key(name.as_str()),
                _ => headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).any(|c| c.trim().split('=').next() == Some(name)),
            };
            if !present {
                return failure(400, format!("Missing required {place} parameter '{name}'."));
            }
        }
        if route.body_required && body.is_empty() {
            return failure(400, "A request body is required.");
        }
        let is_json = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.split(';').next().is_some_and(|t| t.trim().ends_with("json")));
        if is_json && !body.is_empty() && serde_json::from_slice::<serde::de::IgnoredAny>(body).is_err() {
            return failure(400, "The request body is not valid JSON.");
        }
        answer(&self.mock, route, params, headers, &query)
    }

    fn record(&self, head: &hyper::http::request::Parts, status: u16, body: &[u8]) {
        let entry = Entry {
            time: chrono::Utc::now().to_rfc3339(),
            method: head.method.to_string(),
            path: head.uri.path().to_string(),
            query: head.uri.query().unwrap_or_default().to_string(),
            status,
            headers: head.headers.iter().map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into())).collect(),
            body: String::from_utf8_lossy(&body[..body.len().min(MAX_LOG_BODY)]).into_owned(),
            truncated: body.len() > MAX_LOG_BODY,
        };
        (self.log)(&entry);
        let mut entries = self.entries();
        if entries.len() >= MAX_LOG {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    async fn grpc(&self, head: hyper::http::request::Parts, body: Incoming) -> Response<Body> {
        if let (Some(pool), "/grpc.reflection.v1.ServerReflection/ServerReflectionInfo" | "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo") = (&self.mock.pool, head.uri.path()) {
            return reflection(pool.clone(), body);
        }
        let call = self.mock.calls.iter().find(|c| c.path == head.uri.path());
        let body = Limited::new(body, MAX_BODY);
        // A bidirectional caller may wait for an answer before it stops sending.
        let body = if call.is_some_and(|c| c.client_streaming && c.server_streaming) {
            tokio::spawn(async move {
                let mut body = body;
                while let Some(Ok(_)) = body.frame().await {}
            });
            Bytes::new()
        } else {
            match body.collect().await {
                Ok(body) => body.to_bytes(),
                Err(_) => return grpc_response(vec![], 8),
            }
        };
        self.record(&head, 200, &body);
        tokio::time::sleep(self.delay).await;
        match call {
            Some(c) => grpc_response(vec![c.frame.clone(); if c.server_streaming { 3 } else { 1 }], 0),
            // Unimplemented.
            None => grpc_response(vec![], 12),
        }
    }

    async fn handle(&self, request: Request<Incoming>) -> Response<Body> {
        let (head, body) = request.into_parts();
        let kind = head.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
        if !self.mock.calls.is_empty() && (kind == "application/grpc" || kind.starts_with("application/grpc+proto")) {
            return self.grpc(head, body).await;
        }
        let path = head.uri.path();
        let control = path == "/__yonder" || path.starts_with("/__yonder/");
        let (reply, body) = match Limited::new(body, MAX_BODY).collect().await {
            Err(_) => (failure(413, "The request body is over 10 MB or could not be read."), Bytes::new()),
            Ok(body) => {
                let body = body.to_bytes();
                let query = head.uri.query().unwrap_or_default();
                let reply = if control { self.control(&head.method, path) } else { self.respond(&head.method, path, &head.headers, query, &body) };
                (reply, body)
            }
        };
        if !control {
            self.record(&head, reply.status, &body);
            tokio::time::sleep(self.delay).await;
        }
        let mut response = Response::new(Full::new(Bytes::from(reply.body)).boxed());
        *response.status_mut() = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::OK);
        let out = response.headers_mut();
        let mut set = |name: HeaderName, value: &str| {
            if let Ok(value) = HeaderValue::from_str(value) {
                out.insert(name, value);
            }
        };
        if let Some(t) = &reply.content_type {
            set(header::CONTENT_TYPE, t);
        }
        if let Some(allow) = &reply.allow {
            set(header::ALLOW, allow);
        }
        // Not on the control endpoints: a web page must not read what other clients sent.
        if !control {
            let asked = head.headers.get(header::ACCESS_CONTROL_REQUEST_HEADERS).and_then(|v| v.to_str().ok());
            set(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
            set(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS");
            set(header::ACCESS_CONTROL_ALLOW_HEADERS, asked.unwrap_or("*"));
            set(header::ACCESS_CONTROL_EXPOSE_HEADERS, "*");
        }
        response
    }
}

/// A running server; dropping it stops accepting.
pub struct Server {
    pub addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    pub async fn wait(mut self) {
        let _ = (&mut self.task).await;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub async fn serve(mock: Mock, options: Options, log: Log) -> Result<Server, String> {
    let at = format!("{}:{}", options.host, options.port);
    let fail = |e: std::io::Error| format!("Cannot listen on {at}: {e}");
    let listener = TcpListener::bind((options.host.as_str(), options.port)).await.map_err(fail)?;
    let addr = listener.local_addr().map_err(fail)?;
    let state = Arc::new(State { mock, delay: Duration::from_millis(options.delay_ms), log, entries: Mutex::default() });
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            let state = state.clone();
            tokio::spawn(async move {
                let service = service_fn(move |request| {
                    let state = state.clone();
                    async move { Ok::<_, std::convert::Infallible>(state.handle(request).await) }
                });
                let _ = auto::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(stream), service).await;
            });
        }
    });
    Ok(Server { addr, task })
}
