//! Signing in, client certificates, the proxy, cookies and CSV.
use std::{
    collections::HashMap,
    path::Path,
    process::Command,
    sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering::SeqCst}},
    time::Duration,
};

use engine::{grpc, http::Http, model::*, sheet, ws};
use rustls::{RootCertStore, ServerConfig, crypto::aws_lc_rs, pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject}, server::WebPkiClientVerifier};
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWriteExt}, net::TcpListener};
use tokio_util::sync::CancellationToken;

type Seen = Arc<Mutex<Vec<String>>>;

async fn read(stream: &mut (impl AsyncRead + Unpin)) -> String {
    let (mut data, mut part) = (vec![], [0; 4096]);
    loop {
        let n = stream.read(&mut part).await.unwrap_or(0);
        data.extend_from_slice(&part[..n]);
        let text = String::from_utf8_lossy(&data).into_owned();
        let length = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
        if n == 0 || text.find("\r\n\r\n").is_some_and(|end| data.len() >= end + 4 + length) {
            return text;
        }
    }
}
fn reply(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}
async fn serve(handler: impl Fn(&str) -> String + Send + Sync + 'static) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (seen, handler) = (Seen::default(), Arc::new(handler));
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (log, handler) = (log.clone(), handler.clone());
            tokio::spawn(async move {
                let text = read(&mut stream).await;
                log.lock().unwrap().push(text.clone());
                let _ = stream.write_all(handler(&text).as_bytes()).await;
            });
        }
    });
    (address, seen)
}
async fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port()
}
fn get(url: impl Into<String>) -> Request {
    Request { url: url.into(), ..Default::default() }
}
async fn send(http: &Http, req: &Request) -> Result<HttpResponse, String> {
    http.send("r", req, &Vars::new(), CancellationToken::new(), Arc::new(|_| {})).await
}
fn form(text: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(text.split("\r\n\r\n").nth(1).unwrap_or("").as_bytes()).into_owned().collect()
}

/// A provider that checks the PKCE proof, gives short-lived tokens and accepts each refresh token once.
async fn provider(life: u64) -> (String, Seen) {
    let count = AtomicUsize::new(0);
    serve(move |r| {
        if !r.starts_with("POST /token") {
            return reply("200 OK", "", "");
        }
        let f = form(r);
        let n = count.load(SeqCst);
        let fine = match f["grant_type"].as_str() {
            "authorization_code" => f["code"].starts_with("code-") && f["code_verifier"].len() == 43 && f["client_id"] == "app" && f.get("client_secret").is_none_or(|s| s == "shh"),
            _ => f["refresh_token"] == format!("r{n}"),
        };
        if !fine {
            return reply("400 Bad Request", "", r#"{"error":"invalid_grant","error_description":"used up"}"#);
        }
        let n = count.fetch_add(1, SeqCst) + 1;
        reply("200 OK", "", &format!(r#"{{"access_token":"t{n}","refresh_token":"r{n}","expires_in":{life}}}"#))
    })
    .await
}
async fn config(address: &str) -> OAuth2 {
    OAuth2 { grant: Grant::AuthorizationCode, auth_url: format!("http://{address}/login?prompt=consent"), token_url: format!("http://{address}/token"), client_id: "app".into(), callback: format!("http://localhost:{}/back", free_port().await), scope: "a b".into(), ..Default::default() }
}
/// What the browser does: comes back with the answer, after a few stray requests.
fn browser(answer: &'static str) -> impl FnOnce(&str) -> Result<(), String> {
    move |page: &str| {
        let query: HashMap<_, _> = url::Url::parse(page).unwrap().query_pairs().into_owned().collect();
        assert_eq!((query["prompt"].as_str(), query["scope"].as_str(), query["code_challenge_method"].as_str(), query["code_challenge"].len()), ("consent", "a b", "S256", 43));
        let back = query["redirect_uri"].clone();
        let good = format!("{back}?state={}&{answer}", query["state"]);
        tokio::spawn(async move {
            let client = reqwest::Client::new();
            // A spare connection that never says anything must not hold up the rest.
            let _idle = tokio::net::TcpStream::connect(back.trim_start_matches("http://").split('/').next().unwrap()).await;
            for bad in [format!("{back}?code=code-evil&state=guess"), back.replace("/back", "/favicon.ico")] {
                assert_eq!(client.get(bad).send().await.unwrap().status(), 404);
            }
            assert!(client.get(good).send().await.unwrap().text().await.unwrap().contains("Go back to Yonder"));
        });
        Ok(())
    }
}

#[tokio::test]
async fn signing_in_renews_quietly_and_survives_a_restart() {
    let (address, seen) = provider(3600).await;
    let o = config(&address).await;
    let mut req = get(format!("http://{address}/api"));
    req.auth = Auth { mode: AuthMode::Oauth2, oauth2: o.clone(), ..Default::default() };
    let kept = Arc::new(Mutex::new(serde_json::Value::Null));
    let http = Http::default();
    let slot = kept.clone();
    http.restore_tokens(None, Box::new(move |all| *slot.lock().unwrap() = all));

    assert!(send(&http, &req).await.unwrap_err().contains("not signed in"));
    let done = http.sign_in(&o, true, browser("code=code-1"), CancellationToken::new()).await.unwrap();
    assert!(done.renews && done.expires.is_some());
    send(&http, &req).await.unwrap();
    assert!(seen.lock().unwrap().last().unwrap().contains("authorization: Bearer t1"));

    // The next run has it too, once it has expired there. Three at once still use the refresh token once.
    let mut saved = kept.lock().unwrap().clone();
    saved.as_object_mut().unwrap().values_mut().for_each(|t| t["expires"] = 1.into());
    let next = Http::default();
    let slot = kept.clone();
    next.restore_tokens(Some(saved), Box::new(move |all| *slot.lock().unwrap() = all));
    let (a, b, c) = tokio::join!(send(&next, &req), send(&next, &req), send(&next, &req));
    assert!(a.is_ok() && b.is_ok() && c.is_ok());
    assert_eq!(seen.lock().unwrap().iter().filter(|r| r.contains("grant_type=refresh_token")).count(), 1);
    assert!(kept.lock().unwrap().to_string().contains("\"r2\""), "the new refresh token was not kept");

    // gRPC gets the same token.
    let (ready, _) = next.for_grpc(&req, &Vars::new()).await.unwrap();
    assert_eq!((ready.auth.mode, ready.auth.token.as_str()), (AuthMode::Bearer, "t2"));
    next.sign_out(&o);
    assert!(next.signed_in(&o).is_none() && !kept.lock().unwrap().to_string().contains("t2"));
}

#[tokio::test]
async fn a_refused_token_is_renewed_once_or_the_sign_in_ends() {
    // The API never accepts anything.
    let (api, calls) = serve(|_| reply("401 Unauthorized", "", "")).await;
    let (address, _) = provider(3600).await;
    let o = config(&address).await;
    let http = Http::default();
    http.sign_in(&o, true, browser("code=code-1"), CancellationToken::new()).await.unwrap();
    let mut req = get(format!("http://{api}/"));
    req.auth = Auth { mode: AuthMode::Oauth2, oauth2: o.clone(), ..Default::default() };
    assert_eq!(send(&http, &req).await.unwrap().status, 401);
    assert_eq!(calls.lock().unwrap().len(), 2);

    // A provider that no longer accepts the refresh token.
    let (address, _) = serve(|r| if form(r)["grant_type"] == "authorization_code" { reply("200 OK", "", r#"{"access_token":"t","refresh_token":"r"}"#) } else { reply("400 Bad Request", "", r#"{"error":"invalid_grant"}"#) }).await;
    req.auth.oauth2.token_url = format!("http://{address}/token");
    let o = req.auth.oauth2.clone();
    http.sign_in(&o, true, browser("code=code-1"), CancellationToken::new()).await.unwrap();
    assert!(send(&http, &req).await.unwrap_err().contains("has ended"));
    assert!(http.signed_in(&o).is_none());
}

#[tokio::test]
async fn sign_in_reports_refusal_cancel_and_bad_settings() {
    let (address, _) = provider(60).await;
    let http = Http::default();
    let o = config(&address).await;
    assert!(http.sign_in(&o, true, browser("error=access_denied&error_description=no+thanks"), CancellationToken::new()).await.unwrap_err().contains("access_denied (no thanks)"));
    // The secret goes in the body, or in the header for a provider that wants it there.
    let (strict, seen) = serve(|r| if r.to_lowercase().contains("authorization: basic") { reply("200 OK", "", r#"{"access_token":"t"}"#) } else { reply("401 Unauthorized", "", r#"{"error":"invalid_client"}"#) }).await;
    let o2 = OAuth2 { client_secret: "shh".into(), token_url: format!("http://{strict}/token"), ..config(&address).await };
    assert!(!http.sign_in(&o2, true, browser("code=code-1"), CancellationToken::new()).await.unwrap().renews);
    assert!(form(&seen.lock().unwrap()[0]).contains_key("client_secret") && !form(&seen.lock().unwrap()[1]).contains_key("client_secret"));

    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let opened = |_: &str| { stop.cancel(); Ok(()) };
    assert_eq!(http.sign_in(&o, true, opened, cancel).await.unwrap_err(), "Cancelled");
    let never = |_: &str| panic!("opened the browser");
    for bad in [OAuth2 { callback: "https://evil.example/cb".into(), ..o.clone() }, OAuth2 { client_id: "".into(), ..o.clone() }, OAuth2 { auth_url: "file:///etc/passwd".into(), ..o.clone() }, OAuth2 { auth_url: "{{x}}".into(), ..o.clone() }] {
        assert!(http.sign_in(&bad, true, never, CancellationToken::new()).await.is_err());
    }
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bad = OAuth2 { callback: format!("http://127.0.0.1:{}/x", taken.local_addr().unwrap().port()), ..o };
    assert!(http.sign_in(&bad, true, never, CancellationToken::new()).await.unwrap_err().contains("using port"));
}

fn openssl(dir: &Path, args: &str) {
    let out = Command::new("/usr/bin/openssl").current_dir(dir).args(args.split(' ')).output().unwrap();
    assert!(out.status.success(), "{args}: {}", String::from_utf8_lossy(&out.stderr));
}
/// Notes which address was called and whether a certificate was shown.
async fn tls_server(dir: &Path) -> (u16, Seen) {
    let pem = |f: &str| std::fs::read(dir.join(f)).unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from_pem_slice(&pem("ca.pem")).unwrap()).unwrap();
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone()).allow_unauthenticated().build().unwrap();
    let mut config = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_client_cert_verifier(verifier)
        .with_single_cert(vec![CertificateDer::from_pem_slice(&pem("client.pem")).unwrap()], PrivateKeyDer::from_pem_slice(&pem("client.key")).unwrap()).unwrap();
    config.alpn_protocols = vec![b"http/1.1".to_vec(), b"h2".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Seen::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (acceptor, log) = (acceptor.clone(), log.clone());
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(stream).await else { return };
                let shown = tls.get_ref().1.peer_certificates().is_some();
                let h2 = tls.get_ref().1.alpn_protocol() == Some(b"h2");
                let text = if h2 { "GRPC / x".into() } else { read(&mut tls).await };
                log.lock().unwrap().push(format!("{} {shown}", text.split(' ').take(2).collect::<Vec<_>>().join(" ")));
                let answer = if text.starts_with("GET /away") { reply("302 Found", &format!("Location: https://127.0.0.1:{port}/other\r\n"), "") } else { reply("200 OK", "", "ok") };
                let _ = tls.write_all(answer.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (port, seen)
}

#[tokio::test]
async fn a_client_certificate_goes_to_its_host_only() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    openssl(dir, "req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 2 -subj /CN=ca");
    openssl(dir, "req -newkey rsa:2048 -nodes -keyout client.key -out client.csr -subj /CN=me");
    std::fs::write(dir.join("ext"), "basicConstraints=CA:FALSE\n").unwrap();
    openssl(dir, "x509 -req -in client.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out client.pem -days 2 -extfile ext");
    openssl(dir, "pkcs12 -export -in client.pem -inkey client.key -out both.p12 -passout pass:open");
    openssl(dir, "rsa -aes128 -in client.key -out locked.key -passout pass:open");
    let (port, seen) = tls_server(dir).await;
    let path = |f: &str| dir.join(f).to_string_lossy().into_owned();
    let certificate = |cert: &str, key: &str, passphrase: &str| Certificate { host: "LOCALHOST".into(), cert_path: path(cert), key_path: if key.is_empty() { String::new() } else { path(key) }, passphrase: passphrase.into(), ..Default::default() };
    let http = Http::default();
    let use_it = |c: Certificate| http.set_network(Network { certificates: vec![c], ..Default::default() });
    let mut req = get(format!("https://localhost:{port}/away"));
    req.settings.verify_tls = false;
    let take = || std::mem::take(&mut *seen.lock().unwrap());

    send(&http, &req).await.unwrap();
    assert_eq!(take(), ["GET /away false", "GET /other false"]);
    for c in [certificate("client.pem", "client.key", ""), certificate("both.p12", "", "open"), certificate("client.pem", "locked.key", "open")] {
        use_it(c);
        send(&http, &req).await.unwrap();
        assert_eq!(take(), ["GET /away true", "GET /other false"]);
    }
    // The other protocols show it too. This server does not speak them, so only the greeting counts.
    let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = ws::run(&http, "w", &Request { url: format!("wss://localhost:{port}/ws"), ..req.clone() }, &Vars::new(), rx, CancellationToken::new(), Arc::new(|_| {})).await;
    let mut call = Request { url: format!("grpcs://localhost:{port}"), ..req.clone() };
    call.settings.timeout_ms = 1500;
    let (call, identity) = http.for_grpc(&call, &Vars::new()).await.unwrap();
    let _ = grpc::describe(&call, &Vars::new(), identity).await;
    assert_eq!(take(), ["GET /ws true", "GRPC / true"]);

    use_it(certificate("both.p12", "", "wrong"));
    assert!(send(&http, &req).await.unwrap_err().contains("passphrase is wrong"));
    use_it(certificate("client.pem", "", ""));
    assert!(send(&http, &req).await.unwrap_err().contains("no private key"));
    use_it(certificate("missing.pem", "", ""));
    assert!(send(&http, &req).await.unwrap_err().contains("could not be read"));
}

#[test]
fn certificates_match_hosts_as_written() {
    let hits = |host: &str, url: &str| Network { certificates: vec![Certificate { host: host.into(), ..Default::default() }], ..Default::default() }.certificate(&url::Url::parse(url).unwrap()).is_some();
    assert!(hits("a.dev", "https://a.dev/x") && hits("a.dev:443", "https://a.dev") && hits("*.a.dev", "https://x.y.a.dev") && hits("a.dev:8443", "https://a.dev:8443") && hits("::1", "https://[::1]"));
    assert!(!hits("a.dev", "http://a.dev") && !hits("a.dev", "https://b.a.dev") && !hits("*.a.dev", "https://a.dev") && !hits("*.a.dev", "https://xa.dev") && !hits("a.dev:1", "https://a.dev") && !hits("", "https://a.dev"));
}

#[tokio::test]
async fn a_proxy_is_used_except_for_bypassed_hosts() {
    let (proxy, seen) = serve(|_| reply("200 OK", "", "via proxy")).await;
    let (direct, _) = serve(|_| reply("200 OK", "", "direct")).await;
    let http = Http::default();
    let network = Network { proxy: ProxyMode::Custom, proxy_url: proxy, proxy_user: "me".into(), proxy_password: "pw".into(), ..Default::default() };
    http.set_network(network.clone());
    assert_eq!(send(&http, &get("http://somewhere.invalid/a")).await.unwrap().body, "via proxy");
    let text = seen.lock().unwrap()[0].to_lowercase();
    assert!(text.starts_with("get http://somewhere.invalid/a") && text.contains("proxy-authorization: basic bwu6chc="), "{text}");
    assert_eq!(send(&http, &get(format!("http://{direct}"))).await.unwrap().body, "direct");
    http.set_network(Network { proxy_bypass: "".into(), ..network });
    assert_eq!(send(&http, &get(format!("http://{direct}"))).await.unwrap().body, "via proxy");
    http.set_network(Network { proxy: ProxyMode::Custom, ..Default::default() });
    assert!(send(&http, &get("http://a.dev")).await.unwrap_err().contains("proxy address"));
}

#[tokio::test]
async fn cookies_can_be_seen_added_changed_and_deleted() {
    let (address, seen) = serve(|_| reply("200 OK", "Set-Cookie: sid=1; Path=/; HttpOnly\r\nSet-Cookie: old=x; Max-Age=0\r\n", "")).await;
    let http = Http::default();
    send(&http, &get(format!("http://{address}/a"))).await.unwrap();
    let all = http.cookies();
    assert_eq!((all.len(), all[0].name.as_str(), all[0].domain.as_str(), all[0].host_only, all[0].http_only, all[0].expires), (1, "sid", "127.0.0.1", true, true, None));

    let changed = Cookie { name: "session".into(), value: "2".into(), ..all[0].clone() };
    http.set_cookie(Some(&all[0]), &changed).unwrap();
    assert_eq!(http.cookies(), std::slice::from_ref(&changed));
    send(&http, &get(format!("http://{address}/a"))).await.unwrap();
    assert!(seen.lock().unwrap()[1].contains("cookie: session=2"));

    let far = Cookie { domain: "Example.com".into(), path: "/v1".into(), name: "a".into(), value: "b".into(), secure: true, expires: Some(4_102_444_800_000), ..Default::default() };
    http.set_cookie(None, &far).unwrap();
    assert!(http.cookies().contains(&Cookie { domain: "example.com".into(), ..far.clone() }));
    let before = http.cookies();
    for bad in [Cookie { name: "a;b".into(), ..far.clone() }, Cookie { value: "x; Domain=evil".into(), ..far.clone() }, Cookie { domain: "co.uk".into(), ..far.clone() }, Cookie { domain: "a.dev/x".into(), ..far.clone() }, Cookie { path: "v1".into(), ..far.clone() }] {
        assert!(http.set_cookie(Some(&changed), &bad).is_err(), "{bad:?}");
    }
    assert_eq!(http.cookies(), before);
    http.delete_cookie(&changed);
    assert!(!http.cookies().iter().any(|c| c.name == "session"));
    tokio::time::sleep(Duration::ZERO).await;
}

#[test]
fn csv_from_any_spreadsheet_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("a.csv");
    let read = |text: &str| { std::fs::write(&path, text).unwrap(); sheet::read_csv(&path) };
    let want = vec![vec!["id".to_string(), "name".into()], vec!["1".into(), "Ann, \"A\"\nB".into()], vec!["2".into(), "".into()]];
    assert_eq!(read("\u{feff}id,name\r\n1,\"Ann, \"\"A\"\"\nB\"\r\n\r\n2,\r\n").unwrap(), want);
    assert_eq!(read("id;name\n1;\"Ann, \"\"A\"\"\nB\"\n2;\n").unwrap(), want);
    assert_eq!(read("id\n1\n").unwrap(), [["id"], ["1"]]);
    assert!(read("id,name\n").is_err());
}
