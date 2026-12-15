use std::time::Instant;

use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};

use crate::model::{Auth, BodyKind, Environment, RequestSpec, ResponseData, substitute};

static DISPLAY_BODY_LIMIT: usize = 1024 * 1024; // 1 MB

pub fn execute(spec: &RequestSpec, env: &Environment) -> Result<ResponseData, String> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;

    let url = substitute(&spec.url, env);

    // Build URL with query params
    let mut req = client.request(
        reqwest::Method::from_bytes(spec.method.as_str().as_bytes())
            .map_err(|e| e.to_string())?,
        &url,
    );

    let enabled_params: Vec<_> = spec
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.is_empty())
        .map(|p| (substitute(&p.key, env), substitute(&p.value, env)))
        .collect();
    if !enabled_params.is_empty() {
        req = req.query(&enabled_params);
    }

    // Headers
    let mut headers = HeaderMap::new();
    for h in spec.headers.iter().filter(|h| h.enabled && !h.key.is_empty()) {
        let name = HeaderName::from_bytes(h.key.as_bytes()).map_err(|e| e.to_string())?;
        let value =
            HeaderValue::from_str(&substitute(&h.value, env)).map_err(|e| e.to_string())?;
        headers.insert(name, value);
    }

    // Auth
    match &spec.auth {
        Auth::None => {}
        Auth::Bearer(token) => {
            let token = substitute(token, env);
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {token}")).map_err(|e| e.to_string())?,
            );
        }
        Auth::Basic { username, password } => {
            req = req.basic_auth(substitute(username, env), Some(substitute(password, env)));
        }
        Auth::ApiKey { key, value, in_header } => {
            if *in_header {
                let name = HeaderName::from_bytes(key.as_bytes()).map_err(|e| e.to_string())?;
                let val =
                    HeaderValue::from_str(&substitute(value, env)).map_err(|e| e.to_string())?;
                headers.insert(name, val);
            } else {
                req = req.query(&[(substitute(key, env), substitute(value, env))]);
            }
        }
    }

    // Body
    match &spec.body {
        BodyKind::None => {}
        BodyKind::RawJson(text) => {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            req = req.body(substitute(text, env));
        }
        BodyKind::RawText(text) => {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
            req = req.body(substitute(text, env));
        }
        BodyKind::FormUrlEncoded(pairs) => {
            let form: Vec<_> = pairs
                .iter()
                .filter(|p| p.enabled && !p.key.is_empty())
                .map(|p| (substitute(&p.key, env), substitute(&p.value, env)))
                .collect();
            req = req.form(&form);
        }
    }

    req = req.headers(headers);

    let start = Instant::now();
    let response = req.send().map_err(|e| e.to_string())?;
    let elapsed_ms = start.elapsed().as_millis();

    let status = response.status().as_u16();
    let status_text = response
        .status()
        .canonical_reason()
        .unwrap_or("")
        .to_string();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let resp_headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();

    let bytes = response.bytes().map_err(|e| e.to_string())?;
    let size_bytes = bytes.len();
    let body_raw = if size_bytes > DISPLAY_BODY_LIMIT {
        format!(
            "[Response body too large to display ({} bytes). First 1 MB shown]\n{}",
            size_bytes,
            String::from_utf8_lossy(&bytes[..DISPLAY_BODY_LIMIT])
        )
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };

    // Pretty-print JSON
    let body = if content_type.contains("json") {
        serde_json::from_str::<serde_json::Value>(&body_raw)
            .map(|v| serde_json::to_string_pretty(&v).unwrap_or(body_raw.clone()))
            .unwrap_or(body_raw)
    } else {
        body_raw
    };

    Ok(ResponseData { status, status_text, headers: resp_headers, body, size_bytes, elapsed_ms, content_type })
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use crate::model::{Method, RequestSpec};

    use super::*;

    fn start_echo_server() -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let body = format!("{{\"echo\":{}}}", serde_json::to_string(request.as_ref()).unwrap());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (port, handle)
    }

    #[test]
    fn get_request_returns_200() {
        let (port, _handle) = start_echo_server();
        let spec = RequestSpec {
            url: format!("http://127.0.0.1:{port}/test"),
            method: Method::Get,
            ..Default::default()
        };
        let env = Environment::default();
        let result = execute(&spec, &env);
        assert!(result.is_ok(), "expected ok, got: {:?}", result.err());
        let resp = result.unwrap();
        assert_eq!(resp.status, 200);
    }
}
