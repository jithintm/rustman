use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use engine::{Sink, http::Http, http::is_newer, model::*, ws};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

type Seen = Arc<Mutex<Vec<String>>>;

/// Reads one request (headers plus Content-Length body) as sent on the wire.
async fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut data = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let n = stream.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&data);
        if let Some(end) = text.find("\r\n\r\n") {
            let length = header(&text, "content-length").first().and_then(|v| v.parse().ok()).unwrap_or(0);
            if data.len() >= end + 4 + length {
                return Some(text.into_owned());
            }
        }
    }
}

fn header(request: &str, name: &str) -> Vec<String> {
    let head = request.split("\r\n\r\n").next().unwrap_or("");
    head.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().to_string())
        .collect()
}

fn reply(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

async fn serve(handler: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Seen::default();
    let (log, handler) = (seen.clone(), Arc::new(handler));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (log, handler) = (log.clone(), handler.clone());
            tokio::spawn(async move {
                let Some(request) = read_request(&mut stream).await else { return };
                log.lock().unwrap().push(request.clone());
                let _ = stream.write_all(&handler(&request)).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (base, seen)
}

async fn ok() -> (String, Seen) {
    serve(|_| reply("200 OK", "", b"ok")).await
}

fn request(url: impl Into<String>) -> Request {
    Request { url: url.into(), ..Request::default() }
}
fn vars(pairs: &[(&str, &str)]) -> Vars {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}
fn quiet() -> Sink {
    Arc::new(|_| {})
}
fn recorder() -> (Sink, Arc<Mutex<Vec<StreamEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    (Arc::new(move |e| log.lock().unwrap().push(e)), events)
}
async fn send(http: &Http, req: &Request) -> Result<HttpResponse, String> {
    http.send("t", req, &Vars::new(), CancellationToken::new(), quiet()).await
}

#[tokio::test]
async fn headers_params_and_body_type_on_the_wire() {
    let (base, seen) = ok().await;
    let mut req = request(format!("{base}/p?a=%20&flag"));
    req.method = "PURGE".into();
    req.headers = vec![KeyValue::new("X-A", "1"), KeyValue::new("X-A", "{{two}}"), KeyValue::new("content-TYPE", "application/vnd+json"), KeyValue::new("{{name}}", "v")];
    req.params = vec![KeyValue::new("q", "a b&c+%41"), KeyValue::new("{{name}}", "100%")];
    req.body.mode = BodyMode::Json;
    req.body.json = "{}".into();
    let v = vars(&[("two", "2"), ("name", "X-N")]);
    let response = Http::default().send("t", &req, &v, CancellationToken::new(), quiet()).await.unwrap();

    let wire = seen.lock().unwrap()[0].clone();
    assert!(wire.starts_with("PURGE /p?a=%20&flag&q=a%20b%26c%2B%41&X-N=100%25 HTTP/1.1"), "{wire}");
    assert_eq!(header(&wire, "x-a"), ["1", "2"]);
    assert_eq!(header(&wire, "x-n"), ["v"]);
    assert_eq!(header(&wire, "content-type"), ["application/vnd+json"]);
    // Everything on the wire is reported, and nothing else.
    let mut on_wire: Vec<String> = wire.split("\r\n\r\n").next().unwrap().lines().skip(1).map(str::to_lowercase).collect();
    let mut reported: Vec<String> = response.request_headers.iter().map(|(k, v)| format!("{k}: {v}").to_lowercase()).collect();
    on_wire.sort();
    reported.sort();
    assert_eq!(on_wire, reported);
}

#[tokio::test]
async fn get_without_body_has_no_body_headers() {
    let (base, seen) = ok().await;
    let response = send(&Http::default(), &request(base)).await.unwrap();
    assert_eq!((response.status, response.body.as_str()), (200, "ok"));
    let wire = seen.lock().unwrap()[0].clone();
    assert!(header(&wire, "content-length").is_empty() && header(&wire, "content-type").is_empty(), "{wire}");
}

#[tokio::test]
async fn jsonc_graphql_multipart_and_binary_bodies() {
    let (base, seen) = ok().await;
    let http = Http::default();
    let mut req = request(base);
    req.method = "POST".into();
    req.body.mode = BodyMode::Json;
    req.body.json = "{ // c\n \"u\": \"http://x/*y*/,]\", /* d */ \"a\": [1,2,], }".into();
    send(&http, &req).await.unwrap();
    let valid = "{ \"a\" :  \"// no\" }";
    req.body.json = valid.into();
    send(&http, &req).await.unwrap();

    req.body.mode = BodyMode::Graphql;
    req.body.graphql_query = "query { a }".into();
    req.body.graphql_variables = "{\"id\": 12345678901234567890123,}".into();
    send(&http, &req).await.unwrap();
    req.body.graphql_variables = "{nope".into();
    assert!(send(&http, &req).await.unwrap_err().contains("GraphQL variables"));

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "from-disk").unwrap();
    let path = file.to_str().unwrap();
    req.headers = vec![KeyValue::new("Content-Type", "multipart/form-data")];
    req.body.mode = BodyMode::Multipart;
    req.body.multipart = vec![KeyValue::new("t", "text"), KeyValue { is_file: true, ..KeyValue::new("f", path) }];
    send(&http, &req).await.unwrap();
    req.headers.clear();
    req.body.mode = BodyMode::Binary;
    req.body.file_path = path.into();
    send(&http, &req).await.unwrap();
    req.body.file_path = "/nope/missing.bin".into();
    assert!(send(&http, &req).await.unwrap_err().contains("/nope/missing.bin"));

    let seen = seen.lock().unwrap();
    let body = |i: usize| seen[i].split_once("\r\n\r\n").unwrap().1.to_string();
    let parsed: serde_json::Value = serde_json::from_str(&body(0)).unwrap();
    assert_eq!(parsed["u"], "http://x/*y*/,]");
    assert_eq!(body(1), valid);
    assert_eq!(body(2), "{\"query\":\"query { a }\",\"variables\":{\"id\":12345678901234567890123}}");
    let types = header(&seen[3], "content-type");
    assert_eq!(types.len(), 1);
    let boundary = types[0].strip_prefix("multipart/form-data; boundary=").unwrap();
    assert!(body(3).contains(boundary) && body(3).contains("from-disk") && body(3).contains("filename=\"a.txt\""));
    assert_eq!((body(4).as_str(), header(&seen[4], "content-length")), ("from-disk", vec!["9".into()]));
}

#[tokio::test]
async fn cancel_and_timeout_finish_quickly() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut req = request(format!("127.0.0.1:{}/?api_key=SECRET", listener.local_addr().unwrap().port()));
    let http = Http::default();
    let token = CancellationToken::new();
    let cancel = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
    });
    let started = Instant::now();
    let error = http.send("t", &req, &Vars::new(), token, quiet()).await.unwrap_err();
    assert_eq!(error, "Cancelled");
    req.settings.timeout_ms = 200;
    let error = send(&http, &req).await.unwrap_err();
    assert!(error.contains("timed out after 200 ms") && !error.contains("SECRET"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(2));

    drop(listener);
    let error = send(&http, &req).await.unwrap_err();
    assert!(error.contains("refused") && !error.contains("SECRET"), "{error}");
    assert!(send(&http, &request("https://{{host}}/x")).await.unwrap_err().contains("{{host}}"));
}

#[tokio::test]
async fn pretty_keeps_numbers_order_and_escapes() {
    let json = r#"{"z":1.0,"a":123456789012345678901234567,"z":"\u00e9 {,}","e":[],"o":{ }}"#;
    let (base, _) = serve(move |_| reply("200 OK", "Content-Type: application/json\r\nX-D: 1\r\nX-D: 2\r\n", json.as_bytes())).await;
    let response = send(&Http::default(), &request(base)).await.unwrap();
    assert_eq!(response.body, json);
    let expected = "{\n  \"z\": 1.0,\n  \"a\": 123456789012345678901234567,\n  \"z\": \"\\u00e9 {,}\",\n  \"e\": [],\n  \"o\": {}\n}";
    assert_eq!(response.pretty.as_deref(), Some(expected));
    assert_eq!(response.headers.iter().filter(|h| h.0 == "x-d").count(), 2);
}

#[tokio::test]
async fn truncation_charset_binary_gzip_and_save() {
    let big = "€".repeat(2_000_000); // 6 MB, and 5 MB falls inside a character
    let sent = big.clone();
    let (base, _) = serve(move |r| {
        if r.starts_with("GET /latin") {
            reply("200 OK", "Content-Type: text/plain; charset=iso-8859-1\r\n", b"caf\xe9")
        } else if r.starts_with("GET /png") {
            reply("200 OK", "Content-Type: image/png\r\n", b"\x89PNG\x00")
        } else if r.starts_with("GET /gzip") {
            let hello = b"\x1f\x8b\x08\0\0\0\0\0\0\x03\xcb\x48\xcd\xc9\xc9\x07\0\x86\xa6\x10\x36\x05\0\0\0";
            reply("200 OK", "Content-Encoding: gzip\r\nContent-Type: text/plain\r\n", hello)
        } else {
            reply("200 OK", "Content-Type: text/plain; charset=utf-8\r\n", sent.as_bytes())
        }
    })
    .await;
    let http = Http::default();
    let response = send(&http, &request(base.clone())).await.unwrap();
    assert!(response.truncated && response.size_bytes == 6_000_000);
    assert!(response.body.len() <= 5 << 20 && response.body.ends_with('€'));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("body");
    http.save_body("t", &path).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), big.as_bytes());
    assert!(http.save_body("unknown", &path).await.is_err());

    assert_eq!(send(&http, &request(format!("{base}/latin"))).await.unwrap().body, "café");
    let png = send(&http, &request(format!("{base}/png"))).await.unwrap();
    assert!(png.is_binary && png.body.is_empty() && png.image_base64.as_deref() == Some("iVBORwA="));
    let mut req = request(format!("{base}/gzip"));
    req.headers = vec![KeyValue::new("Accept-Encoding", "gzip")];
    let gzip = send(&http, &req).await.unwrap();
    assert_eq!(gzip.body, "hello");
    assert!(!gzip.headers.iter().any(|h| h.0 == "content-encoding" || h.0 == "content-length"));
}

#[tokio::test]
async fn redirect_to_another_origin_drops_credentials() {
    let (other, seen_other) = ok().await;
    let target = format!("http://{other}/end");
    let (base, seen) = serve(move |r| {
        if r.starts_with("POST /start") {
            reply("302 Found", "Location: /same\r\n", b"")
        } else {
            reply("307 Temporary Redirect", &format!("Location: {target}\r\n"), b"")
        }
    })
    .await;
    let mut req = request(format!("{base}/start"));
    req.method = "POST".into();
    req.body.mode = BodyMode::Text;
    req.body.text = "x".into();
    req.headers = vec![KeyValue::new("Authorization", "mine"), KeyValue::new("Accept-Language", "ta"), KeyValue::new("Host", "internal.corp"), KeyValue::new("X-JWT", "j"), KeyValue::new("X-Token", "t")];
    req.auth = Auth { mode: AuthMode::ApiKey, key: "X-API-Key".into(), value: "k".into(), ..Auth::default() };
    let response = send(&Http::default(), &req).await.unwrap();
    assert_eq!(response.url, format!("http://{other}/end"));

    let same = seen.lock().unwrap()[1].clone();
    assert!(same.starts_with("GET /same") && header(&same, "x-api-key") == ["k"] && header(&same, "authorization") == ["mine"]);
    let end = seen_other.lock().unwrap()[0].clone();
    assert_eq!(header(&end, "accept-language"), ["ta"]);
    assert_eq!(header(&end, "host"), [other.as_str()]);
    for name in ["authorization", "x-jwt", "x-api-key", "x-token"] {
        assert!(header(&end, name).is_empty(), "{end}");
    }
}

#[tokio::test]
async fn cookies_persist_until_cleared() {
    let (base, seen) = serve(|_| reply("200 OK", "Set-Cookie: s=1; Path=/\r\n", b"")).await;
    let http = Http::default();
    let req = request(base);
    send(&http, &req).await.unwrap();
    send(&http, &req).await.unwrap();
    http.clear_cookies();
    send(&http, &req).await.unwrap();
    let cookies: Vec<_> = seen.lock().unwrap().iter().map(|r| header(r, "cookie")).collect();
    assert_eq!(cookies, [vec![], vec!["s=1".to_string()], vec![]]);
}

#[tokio::test]
async fn cookies_reach_websockets_but_not_whole_suffixes() {
    let (base, seen) = serve(|_| reply("200 OK", "Set-Cookie: s=1; Path=/\r\nSet-Cookie: wide=1; Domain=localhost\r\n", b"")).await;
    let port = base.rsplit(':').next().unwrap();
    let http = Http::default();
    send(&http, &request(format!("http://a.localhost:{port}"))).await.unwrap();
    send(&http, &request(format!("http://b.localhost:{port}"))).await.unwrap();
    let mut req = request(format!("ws://a.localhost:{port}"));
    req.protocol = Protocol::Websocket;
    let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = ws::run(&http, "w", &req, &Vars::new(), rx, CancellationToken::new(), quiet()).await;
    let cookies: Vec<_> = seen.lock().unwrap().iter().map(|r| header(r, "cookie")).collect();
    assert_eq!(cookies, [vec![], vec![], vec!["s=1".to_string()]]);
}

#[tokio::test]
async fn oauth_token_is_cached_and_refreshed_on_401() {
    let issued = Mutex::new(0);
    let (base, seen) = serve(move |r| {
        if r.starts_with("POST /token") {
            let mut n = issued.lock().unwrap();
            *n += 1;
            reply("200 OK", "", format!("{{\"access_token\":\"t{n}\",\"expires_in\":\"3600\"}}").as_bytes())
        } else if r.starts_with("GET /expired") && header(r, "authorization") == ["Bearer t1"] {
            reply("401 Unauthorized", "", b"")
        } else {
            reply("200 OK", "", b"")
        }
    })
    .await;
    let http = Http::default();
    let mut req = request(format!("{base}/api"));
    req.auth.mode = AuthMode::Oauth2;
    req.auth.oauth2 = OAuth2 { token_url: format!("{base}/token"), client_id: "id".into(), client_secret: "s".into(), ..OAuth2::default() };
    send(&http, &req).await.unwrap();
    send(&http, &req).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 3);
    req.url = format!("{base}/expired");
    assert_eq!(send(&http, &req).await.unwrap().status, 200);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 6);
    assert_eq!(header(&seen[5], "authorization"), ["Bearer t2"]);
}

#[tokio::test]
async fn sse_split_chunks_and_cancel() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((mut stream, _)) = listener.accept().await {
            let finite = read_request(&mut stream).await.unwrap().starts_with("GET /finite");
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").await.unwrap();
            // Splits inside a CRLF, a field name and a multi-byte character.
            let chunks: [&[u8]; 6] = [b"\xef\xbb\xbf: hi\r\nevent: up\r", b"\ndata: a\r\nda", b"ta:  b\r\n\r\ndata: \xe2\x82", b"\xac\n\n", b"data\r\r", b"data: unfinished"];
            for chunk in chunks {
                stream.write_all(chunk).await.unwrap();
                stream.flush().await.unwrap();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            if !finite {
                open.push(stream);
            }
        }
    });
    let http = Http::default();
    let (sink, events) = recorder();
    let mut req = request(format!("{url}/finite"));
    req.settings.timeout_ms = 60; // shorter than the stream: must not cut it off
    let response = http.send("s", &req, &Vars::new(), CancellationToken::new(), sink).await.unwrap();
    assert!(response.body.ends_with("data: unfinished"));
    let got: Vec<_> = events.lock().unwrap().iter().map(|e| format!("{}|{}|{}", e.kind, e.event, e.data)).collect();
    assert_eq!(got, ["open||200 OK", "message|up|a\n b", "message|message|€", "message|message|", "close||"]);

    let token = CancellationToken::new();
    let cancel = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        cancel.cancel();
    });
    let response = http.send("s", &request(url), &Vars::new(), token, quiet()).await.unwrap();
    assert!(response.body.contains("data: a"));
}

#[tokio::test]
async fn websocket_echo_close_and_cancel() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}/ws", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(message)) = socket.next().await {
                    if message.to_text().is_ok_and(|t| t == "bye") {
                        let frame = tokio_tungstenite::tungstenite::protocol::CloseFrame { code: 4000.into(), reason: "done".into() };
                        let _ = socket.close(Some(frame)).await;
                    } else if message.is_text() {
                        let _ = socket.send(message).await;
                        let _ = socket.send(tokio_tungstenite::tungstenite::Message::binary(vec![1u8, 2])).await;
                    }
                }
            });
        }
    });
    for end_by_server in [true, false] {
        let (sink, events) = recorder();
        let (tx, rx) = mpsc::unbounded_channel();
        let token = CancellationToken::new();
        let (req, cancel) = (request(url.clone()), token.clone());
        let task = tokio::spawn(async move { ws::run(&Http::default(), "w", &req, &vars(&[("x", "hi")]), rx, cancel, sink).await });
        tx.send("{{x}}".to_string()).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        if end_by_server {
            tx.send("bye".to_string()).unwrap();
        } else {
            token.cancel();
        }
        tokio::time::timeout(Duration::from_secs(3), task).await.unwrap().unwrap().unwrap();
        let got: Vec<_> = events.lock().unwrap().iter().filter(|e| e.kind != "open").map(|e| format!("{}|{}|{}", e.kind, e.event, e.data)).collect();
        let mut expected = vec!["sent||hi", "message||hi", "message|binary|AQI="];
        if end_by_server {
            expected.extend(["sent||bye", "close||4000 done"]);
        } else {
            expected.push("close||1000");
        }
        assert_eq!(got, expected);
    }
}

// Tauri commands need these futures to be Send; this fails to compile otherwise.
#[allow(dead_code)]
fn futures_are_send(http: &Http, req: &Request, vars: &Vars) {
    fn send<T: Send>(_: T) {}
    send(http.send("", req, vars, CancellationToken::new(), quiet()));
    send(http.save_body("", std::path::Path::new("")));
    send(http.latest_release(""));
}

#[tokio::test]
async fn bodiless_responses_and_range() {
    let (base, seen) = serve(|r| {
        let status = if r.starts_with("GET /304") { "304 Not Modified" } else if r.starts_with("GET /204") { "204 No Content" } else { "200 OK" };
        format!("HTTP/1.1 {status}\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if r.starts_with("HEAD") { 25 } else { 0 }).into_bytes()
    })
    .await;
    let http = Http::default();
    for (method, path) in [("HEAD", "/"), ("GET", "/204"), ("GET", "/304")] {
        let mut req = request(format!("{base}{path}"));
        req.method = method.into();
        assert_eq!(send(&http, &req).await.map(|r| r.size_bytes), Ok(0), "{method} {path}");
    }
    let mut req = request(base);
    req.headers = vec![KeyValue::new("Range", "bytes=0-1")];
    let response = send(&http, &req).await.unwrap();
    let wire = seen.lock().unwrap()[3].clone();
    let reported: Vec<_> = response.request_headers.iter().filter(|h| h.0 == "accept-encoding").map(|h| h.1.clone()).collect();
    assert_eq!(header(&wire, "accept-encoding"), reported, "{wire}");
}

#[tokio::test]
async fn websocket_close_without_hangup() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        // A close frame (code 1001) with the TCP connection then left open.
        socket.get_mut().write_all(&[0x88, 0x02, 0x03, 0xe9]).await.unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
        drop(socket);
    });
    let (sink, events) = recorder();
    let (_tx, rx) = mpsc::unbounded_channel();
    let (req, vars) = (request(url), Vars::new());
    let jar = Http::default();
    let run = ws::run(&jar, "w", &req, &vars, rx, CancellationToken::new(), sink);
    tokio::time::timeout(Duration::from_secs(3), run).await.expect("hung after close").unwrap();
    let got: Vec<_> = events.lock().unwrap().iter().map(|e| format!("{}|{}", e.kind, e.data)).collect();
    assert_eq!(got[1..], ["close|1001"]);
}

#[test]
fn versions_compare_numerically() {
    assert!(is_newer("v0.10.0", "0.9.9") && is_newer("1.0.0", "1.0.0-rc1"));
    assert!(!is_newer("1.2", "1.2.0") && !is_newer("1.0.0-rc1", "1.0.0"));
}

#[tokio::test]
async fn url_credentials_keep_every_character() {
    let (base, seen) = serve(|_| reply("200 OK", "", b"")).await;
    let address = base.trim_start_matches("http://");
    send(&Http::default(), &request(format!("http://me:a&b+c%2Fd=e@{address}/"))).await.unwrap();
    // me:a&b+c/d=e
    assert_eq!(header(&seen.lock().unwrap()[0], "authorization"), ["Basic bWU6YSZiK2MvZD1l"]);
}
