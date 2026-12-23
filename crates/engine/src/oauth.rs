//! OAuth 2.0: client credentials, and signing in with the browser (authorization code with PKCE).
use std::{collections::HashMap, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as URL64};
use reqwest::header;
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{http::{CANCELLED, Http, USER_AGENT, friendly, lock, now_ms, parse_url}, model::*, secret};

/// Providers want this address registered, so it is always the same.
pub const CALLBACK: &str = "http://localhost:9410/callback";
const PATIENCE: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Token {
    access: String,
    refresh: Option<String>,
    /// Unix milliseconds. None when the server did not say.
    expires: Option<u64>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedIn {
    pub expires: Option<u64>,
    /// It is renewed without asking.
    pub renews: bool,
}

struct Refused {
    /// The server answered, and the answer was no.
    code: Option<String>,
    message: String,
}

/// Requests with the same settings share one token, whichever collection they are in.
fn key(o: &OAuth2) -> String {
    secret::hash(&serde_json::to_string(o).unwrap_or_default())
}
pub fn substituted(o: &OAuth2, vars: &Vars) -> OAuth2 {
    let sub = |s: &str| substitute(s, vars).trim().to_string();
    OAuth2 {
        grant: o.grant,
        auth_url: sub(&o.auth_url),
        callback: sub(&o.callback),
        token_url: sub(&o.token_url),
        client_id: substitute(&o.client_id, vars),
        client_secret: substitute(&o.client_secret, vars),
        scope: substitute(&o.scope, vars),
        audience: substitute(&o.audience, vars),
    }
}
fn random() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| "No random numbers are available.")?;
    Ok(URL64.encode(bytes))
}

impl Http {
    /// A token that is not `stale`. None when the one there is was refused and there is no way to a newer one.
    pub(crate) async fn token(&self, o: &OAuth2, verify_tls: bool, stale: Option<&str>) -> Result<Option<String>, String> {
        let key = key(o);
        let held = || lock(&self.tokens).get(&key).cloned();
        let good = |t: &Token| t.expires.is_none_or(|at| at > now_ms()) && Some(t.access.as_str()) != stale;
        if let Some(t) = held().filter(good) {
            return Ok(Some(t.access));
        }
        // One at a time: many servers accept a refresh token only once.
        let _turn = self.renewing.lock().await;
        let old = held();
        if let Some(t) = old.clone().filter(good) {
            return Ok(Some(t.access));
        }
        let signed_in = o.grant == Grant::AuthorizationCode;
        let mut form = vec![];
        if signed_in {
            let Some(old) = &old else { return Err("You are not signed in. Press Sign in under Auth, then send again.".into()) };
            match &old.refresh {
                Some(refresh) => form.extend([("grant_type", "refresh_token"), ("refresh_token", refresh.as_str())]),
                None if stale.is_some() => return Ok(None),
                None => return Err("Your sign-in has expired. Press Sign in under Auth, then send again.".into()),
            }
        } else {
            form.push(("grant_type", "client_credentials"));
            form.extend([("scope", o.scope.as_str()), ("audience", o.audience.as_str())].into_iter().filter(|(_, v)| !v.is_empty()));
        }
        let mut new = match self.ask(o, verify_tls, form).await {
            Ok(new) => new,
            Err(Refused { code: Some(_), message }) if signed_in => {
                lock(&self.tokens).remove(&key);
                self.keep_tokens();
                return Err(format!("Your sign-in has ended. Press Sign in under Auth, then send again. {message}"));
            }
            Err(e) => return Err(e.message),
        };
        if new.refresh.is_none() {
            new.refresh = old.and_then(|t| t.refresh);
        }
        if !signed_in {
            // Not saying is common here, and an hour is what most mean. A 401 gets a new one anyway.
            new.expires = new.expires.or(Some(now_ms() + 3_570_000));
        }
        let access = new.access.clone();
        lock(&self.tokens).insert(key, new);
        if signed_in {
            self.keep_tokens();
        }
        Ok(Some(access))
    }

    /// One request to the token address.
    async fn ask(&self, o: &OAuth2, verify_tls: bool, mut form: Vec<(&str, &str)>) -> Result<Token, Refused> {
        let local = |message: String| Refused { code: None, message };
        if o.token_url.trim().is_empty() {
            return Err(local("Enter the OAuth token URL.".into()));
        }
        let url = parse_url(&o.token_url, false).map_err(|e| local(format!("OAuth token URL: {e}")))?;
        let client = self.client_for(verify_tls, &url).map_err(local)?;
        let encode = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
        // Client credentials have always gone in the header here. For signing in, the large providers document the body.
        let mut in_header = o.grant == Grant::ClientCredentials;
        if !in_header {
            form.push(("client_id", &o.client_id));
        }
        loop {
            let mut fields = form.clone();
            let mut request = client.post(url.clone()).header(header::ACCEPT, "application/json").header(header::USER_AGENT, USER_AGENT);
            if in_header {
                request = request.basic_auth(encode(&o.client_id), Some(encode(&o.client_secret)));
            } else if !o.client_secret.is_empty() {
                fields.push(("client_secret", &o.client_secret));
            }
            let failed = |e| local(format!("Could not get an OAuth token. {}", friendly(e, &url)));
            let response = request.form(&fields).timeout(Duration::from_secs(30)).send().await.map_err(failed)?;
            let status = response.status();
            let body = response.bytes().await.map_err(failed)?;
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            if let Some(token) = json["access_token"].as_str().filter(|_| status.is_success()) {
                let seconds = &json["expires_in"];
                let seconds = seconds.as_u64().or_else(|| seconds.as_str()?.parse().ok());
                return Ok(Token {
                    access: token.into(),
                    refresh: json["refresh_token"].as_str().filter(|t| !t.is_empty()).map(String::from),
                    expires: seconds.map(|s| now_ms().saturating_add((s - (s / 10).min(30)).saturating_mul(1000))),
                });
            }
            let code = json["error"].as_str().unwrap_or_default().to_string();
            if !in_header && code == "invalid_client" && !o.client_secret.is_empty() {
                in_header = true;
                continue;
            }
            let detail: Vec<_> = ["error", "error_description"].iter().filter_map(|k| json[*k].as_str()).collect();
            let detail = if detail.is_empty() { "no access_token in the reply".into() } else { detail.join(": ") };
            let message = format!("The OAuth server did not give a token (HTTP {}): {}.", status.as_u16(), detail.trim_end_matches('.'));
            // A server that is down has not ended anything.
            return Err(Refused { code: (!code.is_empty() && !status.is_server_error()).then_some(code), message });
        }
    }

    /// Opens the provider's page and waits for the browser to come back.
    pub async fn sign_in(&self, o: &OAuth2, verify_tls: bool, open: impl FnOnce(&str) -> Result<(), String>, cancel: CancellationToken) -> Result<SignedIn, String> {
        for (value, what) in [(&o.auth_url, "sign-in URL"), (&o.token_url, "token URL"), (&o.client_id, "client ID")] {
            if value.trim().is_empty() {
                return Err(format!("Enter the {what} first."));
            }
            if value.contains("{{") {
                return Err(format!("The {what} has a variable without a value."));
            }
        }
        let mut page = parse_url(&o.auth_url, false).map_err(|e| format!("Sign-in URL: {e}"))?;
        let callback = if o.callback.is_empty() { CALLBACK } else { &o.callback };
        let back = Url::parse(callback).ok().filter(|u| u.scheme() == "http" && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
            .ok_or("The callback address must be on this computer, such as http://localhost:9410/callback.")?;
        let listeners = listen(&back).await?;
        let (state, verifier) = (random()?, random()?);
        let challenge = URL64.encode(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, verifier.as_bytes()));
        {
            let mut query = page.query_pairs_mut();
            query.extend_pairs([("response_type", "code"), ("client_id", &o.client_id), ("redirect_uri", callback), ("state", &state), ("code_challenge", &challenge), ("code_challenge_method", "S256")]);
            query.extend_pairs([("scope", &o.scope), ("audience", &o.audience)].iter().filter(|(_, v)| !v.is_empty()));
        }
        open(page.as_str())?;

        let answer = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(CANCELLED.into()),
            answer = wait(listeners, back.path().to_string(), state) => answer,
            _ = tokio::time::sleep(PATIENCE) => return Err("Nobody signed in within 5 minutes. Press Sign in to try again.".into()),
        };
        let code = answer?;
        let form = vec![("grant_type", "authorization_code"), ("code", code.as_str()), ("redirect_uri", callback), ("code_verifier", verifier.as_str())];
        let token = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(CANCELLED.into()),
            token = self.ask(o, verify_tls, form) => token.map_err(|e| e.message)?,
        };
        lock(&self.tokens).insert(key(o), token);
        self.keep_tokens();
        self.signed_in(o).ok_or("The sign-in was not kept.".into())
    }
    pub fn signed_in(&self, o: &OAuth2) -> Option<SignedIn> {
        lock(&self.tokens).get(&key(o)).map(|t| SignedIn { expires: t.expires, renews: t.refresh.is_some() })
    }
    /// Forgets the token here. The provider is not told.
    pub fn sign_out(&self, o: &OAuth2) {
        lock(&self.tokens).remove(&key(o));
        self.keep_tokens();
    }

    /// `keep` is called with everything whenever a sign-in changes.
    pub fn restore_tokens(&self, saved: Option<serde_json::Value>, keep: Box<dyn Fn(serde_json::Value) + Send + Sync>) {
        if let Some(saved) = saved.and_then(|v| serde_json::from_value::<HashMap<String, Token>>(v).ok()) {
            lock(&self.tokens).extend(saved);
        }
        let _ = self.on_tokens.set(keep);
    }
    fn keep_tokens(&self) {
        if let Some(keep) = self.on_tokens.get() {
            let all = lock(&self.tokens).clone();
            keep(serde_json::to_value(all).unwrap_or_default());
        }
    }
}

/// "localhost" can mean either address, depending on the browser.
async fn listen(back: &Url) -> Result<Vec<TcpListener>, String> {
    let port = back.port().unwrap_or(80);
    let hosts: &[&str] = match back.host_str() {
        Some("127.0.0.1") => &["127.0.0.1"],
        Some("[::1]") => &["::1"],
        _ => &["127.0.0.1", "::1"],
    };
    let mut found = vec![];
    for (i, host) in hosts.iter().enumerate() {
        match TcpListener::bind((*host, port)).await {
            Ok(l) => found.push(l),
            // Not every computer has IPv6. Another program on the port is a different matter.
            Err(e) if i > 0 && e.kind() != std::io::ErrorKind::AddrInUse => {}
            Err(e) => return Err(format!("The callback address {back} cannot be used ({e}). Another app may be using port {port}. Choose a different one here and with the provider.")),
        }
    }
    Ok(found)
}

async fn wait(listeners: Vec<TcpListener>, path: String, state: String) -> Result<String, String> {
    let (tx, mut rx) = mpsc::channel(1);
    let mut tasks = tokio::task::JoinSet::new();
    for listener in listeners {
        let (tx, path, state) = (tx.clone(), path.clone(), state.clone());
        tasks.spawn(async move {
            // Browsers open spare connections, so none may hold up the others.
            let mut open = tokio::task::JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                let (tx, path, state) = (tx.clone(), path.clone(), state.clone());
                open.spawn(async move {
                    if let Ok(Some(answer)) = tokio::time::timeout(Duration::from_secs(10), serve(stream, &path, &state)).await {
                        let _ = tx.send(answer).await;
                    }
                });
            }
        });
    }
    rx.recv().await.unwrap_or_else(|| Err("The callback address stopped working.".into()))
}

/// None for anything that is not the answer to this sign-in.
async fn serve(mut stream: TcpStream, path: &str, state: &str) -> Option<Result<String, String>> {
    let mut bytes = vec![];
    let mut part = [0u8; 2048];
    while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut part).await.ok()?;
        if n == 0 || bytes.len() > 32_768 {
            return None;
        }
        bytes.extend_from_slice(&part[..n]);
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut words = text.lines().next()?.split(' ');
    let target = (words.next()? == "GET").then(|| words.next()).flatten()?;
    let url = Url::parse("http://localhost").ok()?.join(target).ok()?;
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    let answer = (url.path() == path && query.get("state").is_some_and(|s| s == state)).then(|| match (query.get("code"), query.get("error")) {
        (_, Some(error)) => Err(match query.get("error_description") {
            Some(why) => format!("The provider did not sign you in: {error} ({why})."),
            None => format!("The provider did not sign you in: {error}."),
        }),
        (Some(code), _) => Ok(code.clone()),
        _ => Err("The provider sent no code.".into()),
    });
    // Says nothing from the address itself: anyone can make a link to it.
    let (status, title, line) = match &answer {
        Some(Ok(_)) => ("200 OK", "You can close this page", "Go back to Yonder to continue."),
        Some(Err(_)) => ("200 OK", "You are not signed in", "Go back to Yonder to see why."),
        None => ("404 Not Found", "Nothing here", "This page only answers a sign-in that Yonder started."),
    };
    let page = format!("<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width'><title>Yonder</title><style>:root{{color-scheme:light dark}}body{{display:grid;place-content:center;min-height:90vh;margin:0;font:16px/1.5 -apple-system,sans-serif;text-align:center}}h1{{margin:0;font-size:22px}}p{{margin:6px 0;opacity:.7}}</style><h1>{title}</h1><p>{line}</p></html>");
    let reply = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}", page.len());
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
    answer
}
