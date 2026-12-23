use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::{
    Body as ReqBody, Client, Method, StatusCode,
    cookie::CookieStore as _,
    header::{self, HeaderMap, HeaderName, HeaderValue},
    multipart,
};
use cookie_store::{CookieDomain, CookieExpiration};
use reqwest_cookie_store::CookieStoreMutex;
use tokio_tungstenite::tungstenite::http;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{Sink, model::*, oauth::{self, Token}};

const DISPLAY_LIMIT: usize = 5 << 20;
const IMAGE_LIMIT: usize = 10 << 20;
const PRETTY_LIMIT: usize = 40 << 20;
const KEEP_BYTES: usize = 200 << 20;
const KEEP_COUNT: usize = 30;
const MAX_REDIRECTS: usize = 10;
pub(crate) const USER_AGENT: &str = concat!("Yonder/", env!("CARGO_PKG_VERSION"));
/// The only request headers that follow a redirect to another origin.
const SAFE_ELSEWHERE: [&str; 14] = [
    "accept", "accept-encoding", "accept-language", "cache-control", "content-encoding", "content-language", "content-type",
    "if-match", "if-modified-since", "if-none-match", "if-unmodified-since", "pragma", "range", "user-agent",
];
pub(crate) const CANCELLED: &str = "Cancelled";

type Kept = VecDeque<(String, Option<Arc<Vec<u8>>>)>;

/// Holds clients, the cookie jar, OAuth tokens and recent response bytes.
#[derive(Default)]
pub struct Http {
    /// By `verify_tls` and client certificate. Redirects and cookies are handled here, not by the client.
    clients: Mutex<HashMap<(bool, Option<String>), Client>>,
    network: Mutex<Network>,
    jar: CookieStoreMutex,
    pub(crate) tokens: Mutex<HashMap<String, Token>>,
    pub(crate) renewing: tokio::sync::Mutex<()>,
    pub(crate) on_tokens: OnceLock<Box<dyn Fn(serde_json::Value) + Send + Sync>>,
    bodies: Mutex<Kept>,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The full app links two rustls providers (ring via tonic), so one has to be chosen.
pub(crate) fn install_tls_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

enum Payload {
    Empty,
    Bytes(Vec<u8>),
    File(String),
    Multipart(Vec<(String, String, bool)>),
}

/// A request after substitution and static auth. Built once so `$uuid` and friends
/// stay the same across redirects and the OAuth retry.
pub(crate) struct Resolved {
    pub url: Url,
    pub headers: HeaderMap,
    pub oauth: Option<OAuth2>,
    /// Never sent to another origin.
    secret_query: Option<String>,
    method: Method,
    payload: Payload,
}

fn enabled(list: &[KeyValue]) -> impl Iterator<Item = &KeyValue> {
    list.iter().filter(|p| p.enabled && !p.key.is_empty())
}

/// Adds a default scheme, rejects unresolved variables in the host and parses.
pub(crate) fn parse_url(text: &str, ws: bool) -> Result<Url, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Enter a URL.".into());
    }
    let first_delim = text.find(['/', '?', '#']).unwrap_or(text.len());
    let scheme_end = text.find("://").filter(|&i| i < first_delim);
    let rest = scheme_end.map_or(text, |i| &text[i + 3..]);
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if let Some(start) = authority.find("{{") {
        let name = authority[start..].find("}}").map_or(&authority[start..], |end| &authority[start..start + end + 2]);
        return Err(format!("The variable {name} in the host has no value. Set it in the active environment."));
    }
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = match host_port.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host_port.split(':').next().unwrap_or(""),
    }
    .to_ascii_lowercase();
    let local = host == "localhost" || host == "127.0.0.1" || host == "::1" || host.ends_with(".localhost");
    let scheme = match scheme_end {
        Some(i) => text[..i].to_ascii_lowercase(),
        None => if local { "http" } else { "https" }.into(),
    };
    let scheme = match (ws, scheme.as_str()) {
        (false, "http" | "https") => scheme.as_str(),
        (true, "http" | "ws") => "ws",
        (true, "https" | "wss") => "wss",
        _ => return Err(format!("The URL scheme \"{scheme}\" is not supported.")),
    };
    Url::parse(&format!("{scheme}://{rest}")).map_err(|e| format!("The URL is not valid: {e}."))
}

/// Percent-encodes a query key or value, leaving `%XX` the user already typed.
pub(crate) fn encode_query(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    for (i, &b) in bytes.iter().enumerate() {
        let escape = b == b'%' && bytes.get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit));
        if escape || b.is_ascii_alphanumeric() || b"-._~*!'()/:,;@$?".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn append_query(url: &mut Url, pair: &str) {
    let query = match url.query() {
        Some(q) if !q.is_empty() => format!("{q}&{pair}"),
        _ => pair.into(),
    };
    url.set_query(Some(&query));
}

fn header_name(name: &str) -> Result<HeaderName, String> {
    HeaderName::from_bytes(name.trim().as_bytes()).map_err(|_| format!("\"{name}\" is not a valid header name."))
}

fn header_value(name: &str, value: &str) -> Result<HeaderValue, String> {
    HeaderValue::from_bytes(value.as_bytes())
        .map_err(|_| format!("The value of header \"{name}\" contains a line break or control character."))
}

pub(crate) fn resolve(req: &Request, vars: &Vars, ws: bool) -> Result<Resolved, String> {
    let sub = |s: &str| substitute(s, vars);
    let mut url = parse_url(&sub(&req.url), ws)?;
    for p in enabled(&req.params) {
        append_query(&mut url, &format!("{}={}", encode_query(&sub(&p.key)), encode_query(&sub(&p.value))));
    }

    let mut headers = HeaderMap::new();
    for h in enabled(&req.headers) {
        let key = sub(&h.key);
        let name = header_name(&key)?;
        headers.append(name, header_value(&key, &sub(&h.value))?);
    }

    let auth = &req.auth;
    let mut oauth = None;
    let mut secret_query = None;
    let mut authorization = None;
    // Credentials typed into the URL become a header, so they are visible and stripped like one.
    if !url.username().is_empty() || url.password().is_some() {
        let decode = |s: &str| url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B").replace('&', "%26")).as_bytes()).next().map(|p| p.1.into_owned()).unwrap_or_default();
        authorization = Some(basic(&decode(url.username()), &decode(url.password().unwrap_or(""))));
        let _ = url.set_username("");
        let _ = url.set_password(None);
    }
    match auth.mode {
        AuthMode::None | AuthMode::Inherit => {}
        AuthMode::Bearer => authorization = Some(format!("Bearer {}", sub(&auth.token))),
        AuthMode::Basic => authorization = Some(basic(&sub(&auth.username), &sub(&auth.password))),
        AuthMode::ApiKey => {
            let (key, value) = (sub(&auth.key), sub(&auth.value));
            if key.is_empty() {
            } else if auth.place == KeyPlace::Query {
                let pair = format!("{}={}", encode_query(&key), encode_query(&value));
                append_query(&mut url, &pair);
                secret_query = Some(pair);
            } else {
                let name = header_name(&key)?;
                if !headers.contains_key(&name) {
                    headers.insert(name, header_value(&key, &value)?);
                }
            }
        }
        AuthMode::Oauth2 => {
            let o = &auth.oauth2;
            if !headers.contains_key(header::AUTHORIZATION) {
                oauth = Some(oauth::substituted(o, vars));
            }
        }
    }
    if let Some(value) = authorization
        && !headers.contains_key(header::AUTHORIZATION)
    {
        headers.insert(header::AUTHORIZATION, header_value("Authorization", &value)?);
    }

    let method = req.method.trim();
    let method = Method::from_bytes(if method.is_empty() { b"GET" } else { method.as_bytes() })
        .map_err(|_| format!("\"{method}\" is not a valid HTTP method."))?;

    let (payload, content_type) = if ws { (Payload::Empty, None) } else { payload(&req.body, vars)? };
    if let Some(ct) = content_type
        && !headers.contains_key(header::CONTENT_TYPE)
    {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    }
    Ok(Resolved { url, headers, oauth, secret_query, method, payload })
}

fn basic(user: &str, password: &str) -> String {
    format!("Basic {}", BASE64.encode(format!("{user}:{password}")))
}

fn payload(body: &Body, vars: &Vars) -> Result<(Payload, Option<&'static str>), String> {
    let sub = |s: &str| substitute(s, vars);
    let text = |s: String| Payload::Bytes(s.into_bytes());
    Ok(match body.mode {
        BodyMode::None => (Payload::Empty, None),
        BodyMode::Json => (text(clean_json(sub(&body.json))), Some("application/json")),
        BodyMode::Text => (text(sub(&body.text)), Some("text/plain")),
        BodyMode::Xml => (text(sub(&body.xml)), Some("application/xml")),
        BodyMode::Form => {
            let mut form = url::form_urlencoded::Serializer::new(String::new());
            for p in enabled(&body.form) {
                form.append_pair(&sub(&p.key), &sub(&p.value));
            }
            (text(form.finish()), Some("application/x-www-form-urlencoded"))
        }
        BodyMode::Multipart => {
            let parts = enabled(&body.multipart).map(|p| (sub(&p.key), sub(&p.value), p.is_file)).collect();
            (Payload::Multipart(parts), None)
        }
        BodyMode::Graphql => {
            let raw = clean_json(sub(&body.graphql_variables));
            let variables: serde_json::Value = if raw.trim().is_empty() {
                serde_json::json!({})
            } else {
                serde_json::from_str(&raw).map_err(|e| format!("The GraphQL variables are not valid JSON: {e}."))?
            };
            if !variables.is_object() && !variables.is_null() {
                return Err("The GraphQL variables must be a JSON object.".into());
            }
            let body = serde_json::json!({ "query": sub(&body.graphql_query), "variables": variables });
            (text(body.to_string()), Some("application/json"))
        }
        BodyMode::Binary => {
            let path = sub(&body.file_path);
            if path.is_empty() {
                return Err("Choose a file to send as the body.".into());
            }
            (Payload::File(path), Some("application/octet-stream"))
        }
    })
}

fn is_json(text: &str) -> bool {
    serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok()
}

/// Accepts comments and trailing commas, but never touches text that is already valid.
pub(crate) fn clean_json(text: String) -> String {
    if is_json(&text) {
        return text;
    }
    let stripped = strip_commas(&strip_comments(&text));
    if is_json(&stripped) { stripped } else { text }
}

/// Byte length of the JSON string literal at the start of `s`.
fn string_len(s: &[u8]) -> usize {
    let mut i = 1;
    while i < s.len() {
        match s[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    s.len()
}

fn strip_comments(text: &str) -> String {
    let s = text.as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'"' {
            let n = string_len(&s[i..]);
            out.extend_from_slice(&s[i..i + n]);
            i += n;
        } else if s[i..].starts_with(b"//") {
            i += s[i..].iter().position(|&b| b == b'\n').unwrap_or(s.len() - i);
        } else if s[i..].starts_with(b"/*") {
            match s[i + 2..].windows(2).position(|w| w == b"*/") {
                Some(end) => i += end + 4,
                None => return text.into(),
            }
            out.push(b' ');
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn strip_commas(text: &str) -> String {
    let s = text.as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'"' {
            let n = string_len(&s[i..]);
            out.extend_from_slice(&s[i..i + n]);
            i += n;
            continue;
        }
        if matches!(s[i], b'}' | b']')
            && let Some(last) = out.iter().rposition(|b: &u8| !b.is_ascii_whitespace())
            && out[last] == b','
        {
            out.remove(last);
        }
        out.push(s[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Re-indents valid JSON token by token, so numbers, escapes and key order stay as sent.
fn pretty_json(text: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}');
    if !is_json(text) {
        return None;
    }
    let s = text.as_bytes();
    let mut out = Vec::with_capacity(s.len() * 2);
    let (mut i, mut depth) = (0, 0usize);
    let newline = |out: &mut Vec<u8>, depth: usize| {
        out.push(b'\n');
        out.resize(out.len() + depth * 2, b' ');
    };
    while i < s.len() {
        match s[i] {
            b'"' => {
                let n = string_len(&s[i..]);
                out.extend_from_slice(&s[i..i + n]);
                i += n;
                continue;
            }
            open @ (b'{' | b'[') => {
                out.push(open);
                let next = i + 1 + s[i + 1..].iter().take_while(|b| b.is_ascii_whitespace()).count();
                if matches!(s.get(next), Some(b'}' | b']')) {
                    out.push(s[next]);
                    i = next + 1;
                    continue;
                }
                depth += 1;
                newline(&mut out, depth);
            }
            close @ (b'}' | b']') => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(close);
            }
            b',' => {
                out.push(b',');
                newline(&mut out, depth);
            }
            b':' => out.extend_from_slice(b": "),
            b if b.is_ascii_whitespace() => {}
            b => out.push(b),
        }
        // Indentation can multiply a deeply nested body many times over.
        if out.len() > PRETTY_LIMIT {
            return None;
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

pub(crate) fn causes(e: &dyn std::error::Error) -> String {
    let mut parts = vec![e.to_string()];
    let mut source = e.source();
    while let Some(s) = source {
        let text = s.to_string();
        if !parts.iter().any(|p| p.contains(&text)) {
            parts.push(text);
        }
        source = s.source();
    }
    parts.join(": ")
}

/// One sentence the user can act on. Never includes the URL, which may hold an API key.
pub(crate) fn friendly(e: reqwest::Error, url: &Url) -> String {
    let connect = e.is_connect();
    let cause = causes(&e.without_url());
    let lower = cause.to_ascii_lowercase();
    let host = url.host_str().unwrap_or("the server");
    let port = url.port_or_known_default().unwrap_or(0);
    let what = if lower.contains("dns error") || lower.contains("failed to lookup") {
        format!("Could not find the host {host}; check the spelling and your network")
    } else if lower.contains("connection refused") {
        format!("{host} refused the connection on port {port}; check that the server is running")
    } else if lower.contains("certificate") || lower.contains("handshake") || lower.contains("tls") {
        format!("The secure (TLS) connection to {host} failed; check the certificate, or turn off TLS verification for a test server")
    } else if connect {
        format!("Could not connect to {host} on port {port}")
    } else {
        format!("The request to {host} failed")
    };
    format!("{what} ({cause}).")
}

/// Runs `work` unless cancelled or past the deadline.
pub(crate) async fn guard<T>(
    work: impl Future<Output = Result<T, String>>,
    cancel: &CancellationToken,
    deadline: Option<tokio::time::Instant>,
    timeout_ms: u64,
) -> Result<T, String> {
    let limit = async {
        match deadline {
            Some(at) => tokio::time::sleep_until(at).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(CANCELLED.into()),
        out = work => out,
        _ = limit => Err(format!("The request timed out after {timeout_ms} ms. Raise the timeout in the request settings if the server is slow.")),
    }
}

pub(crate) fn deadline(timeout_ms: u64) -> Option<tokio::time::Instant> {
    (timeout_ms > 0).then(|| tokio::time::Instant::now().checked_add(Duration::from_millis(timeout_ms))).flatten()
}

struct Sent {
    response: reqwest::Response,
    headers: Vec<(String, String)>,
    with_token: bool,
}

impl Http {
    /// The client for one server: a certificate is only ever offered to the host it is meant for.
    pub(crate) fn client_for(&self, verify_tls: bool, url: &Url) -> Result<Client, String> {
        let network = lock(&self.network).clone();
        let certificate = network.certificate(url);
        let key = (verify_tls, certificate.map(|c| c.id.clone()));
        if let Some(client) = lock(&self.clients).get(&key) {
            return Ok(client.clone());
        }
        let client = network.client(verify_tls, certificate)?;
        lock(&self.clients).insert(key, client.clone());
        Ok(client)
    }
    pub fn set_network(&self, network: Network) {
        *lock(&self.network) = network;
        lock(&self.clients).clear();
    }
    /// Certificate and key for a connection that is not made by reqwest.
    pub(crate) fn identity(&self, url: &Url) -> Result<Option<Vec<u8>>, String> {
        let network = lock(&self.network).clone();
        network.certificate(url).map(crate::net::pem).transpose()
    }
    /// gRPC has its own connection: it gets the OAuth token as a bearer token, and the certificate.
    pub async fn for_grpc(&self, req: &Request, vars: &Vars) -> Result<(Request, Option<Vec<u8>>), String> {
        let mut req = req.clone();
        if req.auth.mode == AuthMode::Oauth2 {
            let o = oauth::substituted(&req.auth.oauth2, vars);
            req.auth.token = self.token(&o, req.settings.verify_tls, None).await?.unwrap_or_default();
            req.auth.mode = AuthMode::Bearer;
        }
        let address = substitute(&req.url, vars);
        let (scheme, rest) = address.trim().split_once("://").unwrap_or(("", address.trim()));
        let tls = matches!(scheme.to_ascii_lowercase().as_str(), "https" | "grpcs") || (req.grpc.tls && scheme != "wss");
        let url = Url::parse(&format!("https://{rest}")).ok().filter(|_| tls);
        let identity = url.map(|u| self.identity(&u)).transpose()?.flatten();
        Ok((req, identity))
    }

    /// Sends and follows redirects by hand: reqwest would forward custom key headers
    /// to other hosts and hide the headers it adds.
    async fn exchange(&self, r: &Resolved, settings: &RequestSettings, token: Option<&str>) -> Result<Sent, String> {
        let mut url = r.url.clone();
        let mut method = r.method.clone();
        let mut keep_body = true;
        let mut left_origin = false;
        for _ in 0..=MAX_REDIRECTS {
            let mut headers = r.headers.clone();
            if let Some(token) = token {
                headers.insert(header::AUTHORIZATION, header_value("Authorization", &format!("Bearer {token}"))?);
            }
            if left_origin {
                // Any other header may hold a credential, or a Host meant for the first server.
                let unsafe_names: Vec<_> = headers.keys().filter(|n| !SAFE_ELSEWHERE.contains(&n.as_str())).cloned().collect();
                for name in unsafe_names {
                    headers.remove(name);
                }
            }
            headers.remove(header::CONTENT_LENGTH);
            if !keep_body {
                for name in [header::CONTENT_TYPE, header::CONTENT_ENCODING, header::TRANSFER_ENCODING] {
                    headers.remove(name);
                }
            }
            headers.entry(header::ACCEPT).or_insert(HeaderValue::from_static("*/*"));
            headers.entry(header::USER_AGENT).or_insert(HeaderValue::from_static(USER_AGENT));
            // Set here so it is reported. A compressed byte range could not be decoded.
            let encodings = if headers.contains_key(header::RANGE) { "identity" } else { "gzip, br, deflate" };
            headers.entry(header::ACCEPT_ENCODING).or_insert(HeaderValue::from_static(encodings));
            if settings.use_cookies {
                self.add_cookies(&mut headers, &url);
            }

            let payload = if keep_body { &r.payload } else { &Payload::Empty };
            let client = self.client_for(settings.verify_tls, &url)?;
            let mut builder = client.request(method.clone(), url.clone());
            let mut content_type = None;
            match payload {
                Payload::Empty => {
                    if matches!(method, Method::POST | Method::PUT | Method::PATCH) {
                        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(0));
                    }
                }
                Payload::Bytes(bytes) => {
                    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(bytes.len()));
                    builder = builder.body(bytes.clone());
                }
                Payload::File(path) => {
                    let (file, len) = open(path).await?;
                    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
                    builder = builder.body(ReqBody::from(file));
                }
                Payload::Multipart(parts) => {
                    let mut form = multipart::Form::new();
                    for (name, value, is_file) in parts {
                        let part = if *is_file {
                            open(value).await?;
                            multipart::Part::file(value).await.map_err(|e| format!("Could not read the file {value}: {e}."))?
                        } else {
                            multipart::Part::text(value.clone())
                        };
                        form = form.part(name.clone(), part);
                    }
                    // The boundary must be ours; a user's multipart subtype is kept.
                    let subtype = headers
                        .remove(header::CONTENT_TYPE)
                        .and_then(|v| Some(v.to_str().ok()?.split(';').next()?.trim().to_string()))
                        .filter(|t| t.to_ascii_lowercase().starts_with("multipart/"))
                        .unwrap_or_else(|| "multipart/form-data".into());
                    content_type = Some(header_value("Content-Type", &format!("{subtype}; boundary={}", form.boundary()))?);
                    builder = builder.multipart(form);
                }
            }
            let mut request = builder.build().map_err(|e| friendly(e, &url))?;
            // `multipart` has already set its type and length; everything else is ours.
            if let Some(ct) = content_type {
                if let Some(len) = request.headers().get(header::CONTENT_LENGTH) {
                    headers.insert(header::CONTENT_LENGTH, len.clone());
                }
                headers.insert(header::CONTENT_TYPE, ct);
            }
            let mut sent: Vec<(String, String)> = Vec::with_capacity(headers.len() + 1);
            if !headers.contains_key(header::HOST) {
                let host = url.host_str().unwrap_or("");
                sent.push(("host".into(), url.port().map_or(host.into(), |p| format!("{host}:{p}"))));
            }
            sent.extend(header_list(&headers));
            let with_token = token.is_some() && !left_origin;
            *request.headers_mut() = headers;

            let response = client.execute(request).await.map_err(|e| friendly(e, &url))?;
            if settings.use_cookies {
                self.keep_cookies(response.headers(), &url);
            }
            let status = response.status().as_u16();
            let location = response.headers().get(header::LOCATION);
            let next = match location {
                Some(l) if settings.follow_redirects && matches!(status, 301 | 302 | 303 | 307 | 308) => {
                    String::from_utf8_lossy(l.as_bytes()).into_owned()
                }
                _ => return Ok(Sent { response, headers: sent, with_token }),
            };
            let mut next = url.join(&next).map_err(|_| "The server redirected to an invalid URL.".to_string())?;
            if !matches!(next.scheme(), "http" | "https") {
                return Err(format!("The server redirected to an unsupported \"{}\" URL.", next.scheme()));
            }
            if (status == 303 && method != Method::HEAD) || (matches!(status, 301 | 302) && method == Method::POST) {
                method = Method::GET;
                keep_body = false;
            }
            left_origin |= next.origin() != r.url.origin();
            if left_origin && let (Some(secret), Some(query)) = (&r.secret_query, next.query()) {
                let kept: Vec<_> = query.split('&').filter(|pair| pair != secret).collect();
                let kept = kept.join("&");
                next.set_query((!kept.is_empty()).then_some(kept.as_str()));
            }
            url = next;
        }
        Err(format!("Stopped after {MAX_REDIRECTS} redirects; the server may be redirecting in a loop."))
    }

    async fn start(&self, r: &Resolved, settings: &RequestSettings) -> Result<Sent, String> {
        let Some(oauth) = &r.oauth else {
            return self.exchange(r, settings, None).await;
        };
        let token = self.token(oauth, settings.verify_tls, None).await?.unwrap_or_default();
        let sent = self.exchange(r, settings, Some(&token)).await?;
        if sent.response.status() != StatusCode::UNAUTHORIZED || !sent.with_token {
            return Ok(sent);
        }
        match self.token(oauth, settings.verify_tls, Some(&token)).await? {
            Some(newer) => self.exchange(r, settings, Some(&newer)).await,
            None => Ok(sent),
        }
    }

    pub async fn send(&self, id: &str, req: &Request, vars: &Vars, cancel: CancellationToken, sink: Sink) -> Result<HttpResponse, String> {
        let r = resolve(req, vars, false)?;
        let timeout = req.settings.timeout_ms;
        let deadline = deadline(timeout);
        let started = Instant::now();
        let Sent { mut response, headers: request_headers, .. } =
            guard(self.start(&r, &req.settings), &cancel, deadline, timeout).await?;
        let ttfb_ms = started.elapsed().as_millis() as u64;

        let status = response.status();
        let url = response.url().clone();
        let http_version = format!("{:?}", response.version());
        let response_headers = header_list(response.headers());
        let content_type_value = response.headers().get(header::CONTENT_TYPE).cloned();
        let content_type = content_type_value.as_ref().map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).unwrap_or_default();

        let stream = content_type.trim_start().to_ascii_lowercase().starts_with("text/event-stream");
        let emit = |kind: &str, event: &str, data: String| {
            sink(StreamEvent { id: id.into(), kind: kind.into(), event: event.into(), data, at: now_ms() });
        };
        let mut sse = stream.then(Sse::default);
        if stream {
            emit("open", "", status.to_string());
        }
        // A stream stays open as long as the server likes.
        let body_deadline = if stream { None } else { deadline };

        let mut bytes = Vec::new();
        let mut size = 0u64;
        let mut oversized = false;
        loop {
            let chunk = guard(async { response.chunk().await.map_err(|e| format!("The response was cut off ({}).", causes(&e.without_url()))) }, &cancel, body_deadline, timeout).await;
            let chunk = match chunk {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(e) if stream => {
                    if e != CANCELLED {
                        emit("error", "", e);
                    }
                    break;
                }
                Err(e) => return Err(e),
            };
            size += chunk.len() as u64;
            if let Some(sse) = &mut sse {
                sse.feed(&chunk, &mut |event, data| emit("message", event, data));
            }
            if !oversized && bytes.len() + chunk.len() > KEEP_BYTES {
                oversized = true;
                bytes.truncate(DISPLAY_LIMIT + 4);
                bytes.shrink_to_fit();
            }
            if !oversized {
                bytes.extend_from_slice(&chunk);
            } else if bytes.len() < DISPLAY_LIMIT + 4 {
                bytes.extend_from_slice(&chunk[..chunk.len().min(DISPLAY_LIMIT + 4 - bytes.len())]);
            }
        }
        if stream {
            emit("close", "", String::new());
        }
        let total_ms = started.elapsed().as_millis() as u64;

        let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let is_binary = is_binary(&mime, &content_type, &bytes);
        let mut body = String::new();
        let mut truncated = size > DISPLAY_LIMIT as u64;
        if !is_binary {
            body = decode(&bytes[..bytes.len().min(DISPLAY_LIMIT + 4)], content_type_value).await;
            if body.len() > DISPLAY_LIMIT {
                let mut end = DISPLAY_LIMIT;
                while !body.is_char_boundary(end) {
                    end -= 1;
                }
                body.truncate(end);
                truncated = true;
            }
        }
        let pretty = (!truncated && !stream && (mime.contains("json") || body.trim_start().starts_with(['{', '['])))
            .then(|| pretty_json(&body))
            .flatten();
        let image_base64 = (mime.starts_with("image/") && !oversized && bytes.len() <= IMAGE_LIMIT).then(|| BASE64.encode(&bytes));
        bytes.shrink_to_fit();
        self.keep(id, (!oversized).then(|| Arc::new(bytes)));

        Ok(HttpResponse {
            id: id.into(),
            status: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or("").into(),
            http_version,
            url: url.into(),
            headers: response_headers,
            request_headers,
            body,
            pretty,
            truncated,
            is_binary,
            image_base64,
            content_type,
            size_bytes: size,
            ttfb_ms,
            total_ms,
        })
    }

    fn keep(&self, id: &str, bytes: Option<Arc<Vec<u8>>>) {
        let mut kept = lock(&self.bodies);
        kept.retain(|(other, _)| other != id);
        kept.push_back((id.into(), bytes));
        let mut total: usize = kept.iter().filter_map(|(_, b)| b.as_ref()).map(|b| b.len()).sum();
        while kept.len() > KEEP_COUNT || total > KEEP_BYTES {
            let Some((_, old)) = kept.pop_front() else { break };
            total -= old.map_or(0, |b| b.len());
        }
    }

    pub async fn save_body(&self, id: &str, path: &Path) -> Result<(), String> {
        let found = lock(&self.bodies).iter().find(|(other, _)| other == id).map(|(_, b)| b.clone());
        let bytes = match found {
            Some(Some(bytes)) => bytes,
            Some(None) => return Err("This response was too large to keep in memory, so it cannot be saved.".into()),
            None => return Err("This response is no longer in memory. Send the request again, then save it.".into()),
        };
        tokio::fs::write(path, bytes.as_slice()).await.map_err(|e| format!("Could not save to {}: {e}.", path.display()))
    }

    /// A Cookie header typed by the user wins over the jar.
    pub(crate) fn add_cookies(&self, headers: &mut HeaderMap, url: &Url) {
        if !headers.contains_key(header::COOKIE)
            && let Some(cookies) = self.jar.cookies(&as_http(url))
        {
            headers.insert(header::COOKIE, cookies);
        }
    }

    pub(crate) fn keep_cookies(&self, headers: &HeaderMap, url: &Url) {
        let host = url.host_str().unwrap_or("").to_ascii_lowercase();
        let allowed: Vec<_> = headers.get_all(header::SET_COOKIE).iter().filter_map(|c| scoped(c, &host)).collect();
        if !allowed.is_empty() {
            self.jar.set_cookies(&mut allowed.iter(), &as_http(url));
        }
    }

    pub fn clear_cookies(&self) {
        lock_jar(&self.jar).clear();
    }
    pub fn cookies(&self) -> Vec<Cookie> {
        let mut all: Vec<_> = lock_jar(&self.jar).iter_unexpired().map(|c| {
            let (domain, host_only) = match &c.domain {
                CookieDomain::Suffix(d) => (d.clone(), false),
                CookieDomain::HostOnly(d) => (d.clone(), true),
                _ => (String::new(), true),
            };
            let expires = match c.expires {
                CookieExpiration::AtUtc(at) => u64::try_from(at.unix_timestamp()).ok().map(|s| s * 1000),
                CookieExpiration::SessionEnd => None,
            };
            Cookie { domain, host_only, path: c.path.as_ref().into(), name: c.name().into(), value: c.value().into(), secure: c.secure().unwrap_or(false), http_only: c.http_only().unwrap_or(false), expires }
        }).collect();
        all.sort_by(|a, b| (&a.domain, &a.path, &a.name).cmp(&(&b.domain, &b.path, &b.name)));
        all
    }
    /// Adds a cookie, or puts it in the place of `old`.
    pub fn set_cookie(&self, old: Option<&Cookie>, new: &Cookie) -> Result<(), String> {
        let domain = new.domain.trim().trim_start_matches('.').to_ascii_lowercase();
        let (name, path) = (new.name.trim(), if new.path.trim().is_empty() { "/" } else { new.path.trim() });
        if name.is_empty() || name.contains(['=', ';', ' ', '\t']) {
            return Err("Enter a cookie name without spaces, = or ;".into());
        }
        if [name, new.value.as_str(), path].iter().any(|t| t.contains(';') || t.chars().any(char::is_control)) {
            return Err("A cookie cannot contain ; or line breaks.".into());
        }
        if !path.starts_with('/') {
            return Err("The path has to start with /".into());
        }
        if !new.host_only && domain.contains('.') && psl::suffix_str(&domain) == Some(&domain) {
            return Err(format!("{domain} is shared by many sites, so a cookie cannot be for all of it."));
        }
        let host = if domain.contains(':') { format!("[{}]", domain.trim_matches(['[', ']'])) } else { domain.clone() };
        let url = Url::parse(&format!("https://{host}/")).ok().filter(|u| !domain.is_empty() && u.host_str() == Some(&host)).ok_or("Enter the site as a plain host, such as api.example.com.")?;
        let mut text = format!("{name}={}; Path={path}", new.value);
        if !new.host_only {
            text += &format!("; Domain={domain}");
        }
        if let Some(at) = new.expires {
            let at = i64::try_from(at).ok().and_then(chrono::DateTime::from_timestamp_millis).ok_or("That date is not valid.")?;
            text += &format!("; Expires={}", at.format("%a, %d %b %Y %H:%M:%S GMT"));
        }
        text += if new.secure { "; Secure" } else { "" };
        text += if new.http_only { "; HttpOnly" } else { "" };
        let value = HeaderValue::from_str(&text).ok().and_then(|v| scoped(&v, &domain)).ok_or("This cookie is not valid.")?;
        let mut jar = lock_jar(&self.jar);
        jar.parse(value.to_str().map_err(|_| "A cookie can only have plain characters.")?, &url).map_err(|e| format!("This cookie is not valid ({e})."))?;
        if let Some(old) = old && (old.domain.as_str(), old.path.as_str(), old.name.as_str()) != (domain.as_str(), path, name) {
            jar.remove(&old.domain, &old.path, &old.name);
        }
        Ok(())
    }
    pub fn delete_cookie(&self, c: &Cookie) {
        lock_jar(&self.jar).remove(&c.domain, &c.path, &c.name);
    }

    pub async fn latest_release(&self, current: &str) -> Result<UpdateInfo, String> {
        install_tls_provider();
        let url = "https://api.github.com/repos/jithintm/yonder/releases/latest";
        let failed = |e: reqwest::Error| format!("Could not check for updates ({}).", causes(&e.without_url()));
        let network = lock(&self.network).clone();
        let response = network.proxied(Client::builder())?
            .timeout(Duration::from_secs(15))
            .user_agent("yonder-update-check")
            .build()
            .map_err(failed)?
            .get(url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(failed)?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(UpdateInfo { current: current.into(), latest: current.into(), newer: false, url: String::new() });
        }
        if !status.is_success() {
            return Err(format!("Could not check for updates: GitHub answered HTTP {}. Try again later.", status.as_u16()));
        }
        let body = response.bytes().await.map_err(failed)?;
        let json: serde_json::Value = serde_json::from_slice(&body).map_err(|e| format!("Could not read GitHub's reply: {e}."))?;
        let tag = json["tag_name"].as_str().ok_or("GitHub's reply had no release tag.")?;
        let latest = tag.trim_start_matches(['v', 'V']);
        Ok(UpdateInfo {
            current: current.into(),
            latest: latest.into(),
            newer: is_newer(latest, current),
            url: json["html_url"].as_str().unwrap_or("").into(),
        })
    }
}

/// The jar only knows http and https. ws and wss follow the same rules.
fn as_http(url: &Url) -> Url {
    let text = url.as_str();
    let mapped = text.strip_prefix("ws").map(|rest| format!("http{rest}"));
    mapped.and_then(|u| Url::parse(&u).ok()).unwrap_or_else(|| url.clone())
}

/// Refuses cookies for a whole public suffix such as `co.uk`, as browsers do. A host that is itself one keeps them to itself.
fn scoped(cookie: &HeaderValue, host: &str) -> Option<HeaderValue> {
    let Ok(text) = cookie.to_str() else { return Some(cookie.clone()) };
    let domain = |part: &str| part.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case("domain")).map(|(_, v)| v.trim().trim_start_matches('.').to_ascii_lowercase());
    let is_suffix = |d: &str| psl::suffix_str(d) == Some(d);
    let wide = text.split(';').skip(1).filter_map(domain).any(|d| is_suffix(&d) && d != host);
    if wide {
        return None;
    }
    let mut parts = text.split(';');
    let first = parts.next().unwrap_or("");
    let kept: Vec<_> = std::iter::once(first).chain(parts.filter(|p| !domain(p).is_some_and(|d| is_suffix(&d)))).collect();
    HeaderValue::from_str(&kept.join(";")).ok()
}

fn lock_jar(jar: &CookieStoreMutex) -> MutexGuard<'_, reqwest_cookie_store::CookieStore> {
    jar.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Numeric semantic version comparison; a release is newer than its own pre-releases.
pub fn is_newer(latest: &str, current: &str) -> bool {
    fn parts(v: &str) -> ([u64; 3], bool) {
        let v = v.trim().trim_start_matches(['v', 'V']).split('+').next().unwrap_or("");
        let (core, pre) = v.split_once('-').map_or((v, false), |(c, _)| (c, true));
        let mut numbers = core.split('.').map(|n| n.parse().unwrap_or(0));
        ([(); 3].map(|_| numbers.next().unwrap_or(0)), !pre)
    }
    parts(latest) > parts(current)
}

async fn open(path: &str) -> Result<(tokio::fs::File, u64), String> {
    let failed = |e: std::io::Error| format!("Could not read the file {path}: {e}.");
    let file = tokio::fs::File::open(path).await.map_err(failed)?;
    let meta = file.metadata().await.map_err(failed)?;
    if meta.is_dir() {
        return Err(format!("{path} is a folder; choose a file."));
    }
    Ok((file, meta.len()))
}

fn header_list(headers: &HeaderMap) -> Vec<(String, String)> {
    headers.iter().map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect()
}

pub(crate) fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

fn is_binary(mime: &str, content_type: &str, bytes: &[u8]) -> bool {
    let textual = mime.starts_with("text/")
        || ["json", "xml", "javascript", "yaml", "urlencoded", "svg"].iter().any(|t| mime.contains(t));
    let lower = content_type.to_ascii_lowercase();
    if lower.contains("utf-16") || lower.contains("utf-32") || (lower.contains("charset=") && textual) {
        return false;
    }
    if !textual && (["image/", "audio/", "video/", "font/"].iter().any(|t| mime.starts_with(t)) || mime == "application/pdf" || mime == "application/zip") {
        return true;
    }
    let head = &bytes[..bytes.len().min(8192)];
    // `error_len` is None when the only fault is a character cut off at the end.
    head.contains(&0) || (!textual && std::str::from_utf8(head).is_err_and(|e| e.error_len().is_some()))
}

/// Decodes by the response charset, using reqwest's decoder.
async fn decode(bytes: &[u8], content_type: Option<HeaderValue>) -> String {
    let mut response = http::Response::new(bytes.to_vec());
    if let Some(ct) = content_type {
        response.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    match reqwest::Response::from(response).text().await {
        Ok(text) => text,
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Server-sent events parser, fed raw chunks that may split anywhere.
#[derive(Default)]
struct Sse {
    line: Vec<u8>,
    data: String,
    event: String,
    skip_lf: bool,
    past_first_line: bool,
}

impl Sse {
    fn feed(&mut self, chunk: &[u8], emit: &mut impl FnMut(&str, String)) {
        for &b in chunk {
            if std::mem::take(&mut self.skip_lf) && b == b'\n' {
                continue;
            }
            match b {
                b'\r' | b'\n' => {
                    self.skip_lf = b == b'\r';
                    self.end_line(emit);
                }
                _ if self.line.len() < DISPLAY_LIMIT => self.line.push(b),
                _ => {}
            }
        }
    }

    fn end_line(&mut self, emit: &mut impl FnMut(&str, String)) {
        let line = std::mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&line);
        let mut line = line.as_ref();
        if !std::mem::replace(&mut self.past_first_line, true) {
            line = line.trim_start_matches('\u{feff}');
        }
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            let mut data = std::mem::take(&mut self.data);
            if data.pop().is_some() {
                emit(if event.is_empty() { "message" } else { &event }, data);
            }
            return;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" if self.data.len() < DISPLAY_LIMIT => {
                self.data.push_str(value);
                self.data.push('\n');
            }
            "event" => self.event = value.into(),
            _ => {}
        }
    }
}
