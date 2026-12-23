//! Shared data model. Mirrors ui/types.ts field for field (camelCase on the wire).
//! Every field has a default, so adding one never breaks an existing state file.
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Vars = HashMap<String, String>;

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

macro_rules! modes {
    ($name:ident { $first:ident $(, $rest:ident)* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { #[default] $first $(, $rest)* }
    };
}
modes!(Protocol { Http, Grpc, Websocket });
modes!(AuthMode { Inherit, None, Bearer, Basic, ApiKey, Oauth2 });
modes!(BodyMode { None, Json, Text, Xml, Form, Multipart, Graphql, Binary });
modes!(KeyPlace { Header, Query });
modes!(Grant { ClientCredentials, AuthorizationCode });
modes!(ProxyMode { System, None, Custom });

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeyValue {
    pub id: String,
    pub key: String,
    pub value: String,
    pub enabled: bool,
    /// Multipart only: `value` is a path to a file to upload.
    pub is_file: bool,
    /// Environment variables only: masked in the UI and left out of exports.
    pub secret: bool,
}
impl Default for KeyValue {
    fn default() -> Self {
        Self { id: new_id(), key: String::new(), value: String::new(), enabled: true, is_file: false, secret: false }
    }
}
impl KeyValue {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self { key: key.into(), value: value.into(), ..Self::default() }
    }
}

/// Every mode keeps its own fields, so switching modes in the UI never loses input.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Auth {
    pub mode: AuthMode,
    pub token: String,
    pub username: String,
    pub password: String,
    pub key: String,
    pub value: String,
    pub place: KeyPlace,
    pub oauth2: OAuth2,
}

/// Tokens are not here: they are kept apart, so a request can be shared or copied without them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OAuth2 {
    pub grant: Grant,
    /// Signing in only: the page to open. Extra parameters can be part of it.
    pub auth_url: String,
    /// Signing in only: the address on this Mac the browser comes back to. Empty means `oauth::CALLBACK`.
    pub callback: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub scope: String,
    pub audience: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Body {
    pub mode: BodyMode,
    pub json: String,
    pub text: String,
    pub xml: String,
    pub form: Vec<KeyValue>,
    pub multipart: Vec<KeyValue>,
    pub graphql_query: String,
    pub graphql_variables: String,
    pub file_path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Grpc {
    pub service: String,
    pub method: String,
    /// One JSON object, or a JSON array of messages for client-streaming methods.
    pub message: String,
    pub metadata: Vec<KeyValue>,
    /// Empty means use server reflection.
    pub proto_paths: Vec<String>,
    pub tls: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RequestSettings {
    /// 0 means no timeout.
    pub timeout_ms: u64,
    pub follow_redirects: bool,
    pub verify_tls: bool,
    pub use_cookies: bool,
}
impl Default for RequestSettings {
    fn default() -> Self {
        Self { timeout_ms: 30_000, follow_redirects: true, verify_tls: true, use_cookies: true }
    }
}

/// source: "status" | "time" | "header" | "body". `path` is a header name or JSONPath.
/// op: "equals" | "notEquals" | "contains" | "exists" | "lessThan" | "greaterThan".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Assertion {
    pub id: String,
    pub enabled: bool,
    pub source: String,
    pub path: String,
    pub op: String,
    pub value: String,
}

/// After a response, copy a value into a variable of the active environment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Extract {
    pub id: String,
    pub enabled: bool,
    pub source: String,
    pub path: String,
    pub variable: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    /// Any token is allowed, so custom methods work.
    pub method: String,
    pub url: String,
    pub params: Vec<KeyValue>,
    pub headers: Vec<KeyValue>,
    pub auth: Auth,
    pub body: Body,
    pub grpc: Grpc,
    pub settings: RequestSettings,
    pub assertions: Vec<Assertion>,
    pub extracts: Vec<Extract>,
    pub notes: String,
}
impl Default for Request {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: "New request".into(),
            protocol: Protocol::Http,
            method: "GET".into(),
            url: String::new(),
            params: vec![],
            headers: vec![],
            auth: Auth::default(),
            body: Body::default(),
            grpc: Grpc::default(),
            settings: RequestSettings::default(),
            assertions: vec![],
            extracts: vec![],
            notes: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)] // almost every item is a request
pub enum Item {
    Folder(Folder),
    Request(Request),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub auth: Auth,
    pub items: Vec<Item>,
}
impl Default for Folder {
    fn default() -> Self {
        Self { id: new_id(), name: "New folder".into(), auth: Auth::default(), items: vec![] }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub auth: Auth,
    pub variables: Vec<KeyValue>,
    pub items: Vec<Item>,
    /// Also kept as files here, one per request. See `folder.rs`.
    pub folder: Option<String>,
}
impl Default for Collection {
    fn default() -> Self {
        Self { id: new_id(), name: "New collection".into(), auth: Auth::default(), variables: vec![], items: vec![], folder: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub variables: Vec<KeyValue>,
}
impl Default for Environment {
    fn default() -> Self {
        Self { id: new_id(), name: "New environment".into(), variables: vec![] }
    }
}

/// How connections leave this computer. The proxy is for HTTP only, certificates are for every protocol.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Network {
    pub proxy: ProxyMode,
    pub proxy_url: String,
    pub proxy_user: String,
    pub proxy_password: String,
    /// Hosts that are reached directly, separated by commas.
    pub proxy_bypass: String,
    pub certificates: Vec<Certificate>,
}
impl Default for Network {
    fn default() -> Self {
        Self { proxy: ProxyMode::System, proxy_url: String::new(), proxy_user: String::new(), proxy_password: String::new(), proxy_bypass: "localhost, 127.0.0.1, ::1".into(), certificates: vec![] }
    }
}
/// A client certificate, shown only to servers that match `host`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Certificate {
    pub id: String,
    pub enabled: bool,
    /// `api.example.com`, `*.example.com`, or either with a port.
    pub host: String,
    /// PEM, or .p12 and .pfx, which hold the key too.
    pub cert_path: String,
    pub key_path: String,
    pub passphrase: String,
}
impl Default for Certificate {
    fn default() -> Self {
        Self { id: new_id(), enabled: true, host: String::new(), cert_path: String::new(), key_path: String::new(), passphrase: String::new() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cookie {
    pub domain: String,
    /// Without this, subdomains get it too.
    pub host_only: bool,
    pub path: String,
    pub name: String,
    pub value: String,
    pub secure: bool,
    pub http_only: bool,
    /// Unix milliseconds. None lasts until Yonder quits, and so does every other cookie.
    pub expires: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HistoryEntry {
    pub id: String,
    /// Unix milliseconds. 0 when migrated from a version that did not record it.
    pub at: u64,
    pub request: Request,
    /// HTTP status or gRPC code (where 0 is OK). Meaningless when `failed`.
    pub status: u16,
    /// No response arrived at all.
    pub failed: bool,
    pub elapsed_ms: u64,
    /// The user kept the response, which is in its own file. Such an entry is never dropped to make room.
    pub saved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub version: u32,
    pub collections: Vec<Collection>,
    pub environments: Vec<Environment>,
    pub active_env_id: Option<String>,
    pub history: Vec<HistoryEntry>,
    pub network: Network,
    /// Owned by the UI and stored as is.
    pub settings: Value,
    pub session: Value,
}
impl Default for State {
    fn default() -> Self {
        Self { version: 2, collections: vec![], environments: vec![], active_env_id: None, history: vec![], network: Network::default(), settings: Value::Null, session: Value::Null }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HttpResponse {
    /// Same as the request run id. Rust keeps the full bytes under it for `save_response_body`.
    pub id: String,
    pub status: u16,
    pub status_text: String,
    pub http_version: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// What was really sent, after substitution and auth.
    pub request_headers: Vec<(String, String)>,
    /// Decoded text exactly as received, cut at the display limit. Empty when `is_binary`.
    pub body: String,
    /// Indented JSON that keeps key order and number text. None when the body is not JSON.
    pub pretty: Option<String>,
    pub truncated: bool,
    pub is_binary: bool,
    /// Base64 for images up to 10 MB, for preview.
    pub image_base64: Option<String>,
    pub content_type: String,
    pub size_bytes: u64,
    /// Until response headers.
    pub ttfb_ms: u64,
    pub total_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrpcMethod {
    pub name: String,
    pub input_type: String,
    pub output_type: String,
    pub client_streaming: bool,
    pub server_streaming: bool,
    pub sample: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrpcService {
    pub name: String,
    pub methods: Vec<GrpcMethod>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrpcResponse {
    pub id: String,
    /// gRPC status code, 0 is OK. A non-zero status is a response, not an Err.
    pub code: i32,
    pub code_name: String,
    pub message: String,
    /// Pretty JSON, one per response message.
    pub messages: Vec<String>,
    pub headers: Vec<(String, String)>,
    pub trailers: Vec<(String, String)>,
    pub total_ms: u64,
}

/// Emitted on the "stream" event for WebSocket and server-sent events.
/// kind: "open" | "sent" | "message" | "close" | "error".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StreamEvent {
    pub id: String,
    pub kind: String,
    /// SSE event name, or "binary" for a binary WebSocket frame (data is then base64).
    pub event: String,
    pub data: String,
    pub at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportResult {
    /// "curl" | "postman" | "postmanEnvironment" | "openapi" | "dotenv" | "rustman"
    pub format: String,
    pub request: Option<Request>,
    pub collections: Vec<Collection>,
    pub environments: Vec<Environment>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LoadResult {
    pub state: State,
    /// Shown to the user, for example when a damaged file was set aside.
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    pub url: String,
}

/// Replace `{{name}}` (spaces inside the braces allowed) in one pass, so a value is
/// resolved the same way every time. Values may refer to other variables up to 8 levels deep.
/// Unknown names stay as written. Built in: $uuid, $timestamp, $isoTimestamp, $randomInt.
pub fn substitute(text: &str, vars: &Vars) -> String {
    let mut out = String::with_capacity(text.len());
    expand(text, vars, &mut Vec::new(), &mut { MAX_EXPANSION }, &mut out);
    out
}
/// Variables that repeat each other can grow without limit, so what they may add is capped.
const MAX_EXPANSION: usize = 32 << 20;

fn expand(text: &str, vars: &Vars, open: &mut Vec<String>, budget: &mut usize, out: &mut String) {
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start + 2..].find("}}") else { break };
        out.push_str(&rest[..start]);
        let raw = &rest[start..start + len + 4];
        let name = rest[start + 2..start + 2 + len].trim();
        // A name inside its own value stays as written.
        let value = if open.iter().any(|n| n == name) { None } else { lookup(name, vars) };
        match value {
            Some(v) if v.len() < *budget => {
                *budget -= v.len().max(1);
                if open.len() < 8 {
                    open.push(name.into());
                    expand(&v, vars, open, budget, out);
                    open.pop();
                } else {
                    out.push_str(&v);
                }
            }
            _ => out.push_str(raw),
        }
        rest = &rest[start + len + 4..];
    }
    out.push_str(rest);
}
fn lookup(name: &str, vars: &Vars) -> Option<String> {
    if let Some(v) = vars.get(name) {
        return Some(v.clone());
    }
    Some(match name {
        "$uuid" => new_id(),
        "$timestamp" => chrono::Utc::now().timestamp().to_string(),
        "$isoTimestamp" => chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "$randomInt" => rand::random_range(0..1000).to_string(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> Vars {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn substitutes_nested_spaced_and_unknown() {
        let v = vars(&[("base", "https://{{host}}"), ("host", "x.dev")]);
        assert_eq!(substitute("{{ base }}/a?b={{nope}}", &v), "https://x.dev/a?b={{nope}}");
    }

    #[test]
    fn cyclic_variables_terminate() {
        let v = vars(&[("a", "{{b}}"), ("b", "{{a}}")]);
        assert!(substitute("{{a}}", &v).contains("{{"));
    }

    #[test]
    fn repeating_variables_stay_small() {
        let own = vars(&[("a", &"{{a}}".repeat(10))]);
        assert_eq!(substitute("{{a}}", &own), "{{a}}".repeat(10));
        let mut chain = vars(&[("v0", "xxxxxxxxxx")]);
        for i in 1..8 {
            chain.insert(format!("v{i}"), format!("{{{{v{}}}}}", i - 1).repeat(20));
        }
        assert!(substitute("{{v7}}", &chain).len() < 200 << 20);
    }

    #[test]
    fn unclosed_braces_are_kept() {
        assert_eq!(substitute("a {{b", &Vars::new()), "a {{b");
    }
}
