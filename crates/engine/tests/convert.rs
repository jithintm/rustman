use std::{fs, process::Command};

use engine::{convert, model::*};
use serde_json::{Value, json};

const HOSTILE: &str = "a'b\"c`d$HOME $(touch PWNED) ${x} \\ \\n ;|&> <!-- %s {0} #{y}\nnew\r\tline é ☃ 😀 \u{1} \u{202e} \u{2028} \u{feff} '''\"\"\" */ end";

fn import(text: &str) -> ImportResult {
    convert::import(text, None).unwrap()
}
fn curl(text: &str) -> Request {
    import(text).request.unwrap()
}
fn pairs(rows: &[KeyValue]) -> Vec<(&str, &str)> {
    rows.iter().map(|r| (r.key.as_str(), r.value.as_str())).collect()
}
fn requests(items: &[Item]) -> Vec<&Request> {
    items
        .iter()
        .flat_map(|i| match i {
            Item::Folder(f) => requests(&f.items),
            Item::Request(r) => vec![r],
        })
        .collect()
}
fn gen_code(r: &Request, lang: &str) -> String {
    convert::codegen(r, &Vars::new(), lang).unwrap()
}

#[test]
fn curl_from_a_browser() {
    let r = curl(concat!(
        "curl 'https://a.dev/p?q=a%20b&flag#f' \\\n  -H 'accept: */*' \\\r\n  -H $'x-q: it\\'s\\u0021\\x41' -b 'a=1; b=2' \\\n",
        "  -H 'authorization: Basic dXNlcjpwdw==' -H 'content-type: application/json' \\\n",
        "  --data-raw $'{\"a\":\"\\n\\ud83d\\ude00\"}' --compressed -sSkL"
    ));
    assert_eq!((r.method.as_str(), r.url.as_str()), ("POST", "https://a.dev/p?q=a%20b&flag"));
    assert!(r.params.is_empty());
    assert_eq!(pairs(&r.headers), [("accept", "*/*"), ("x-q", "it's!A"), ("Cookie", "a=1; b=2")]);
    assert_eq!((r.auth.mode, r.auth.username.as_str(), r.auth.password.as_str()), (AuthMode::Basic, "user", "pw"));
    assert_eq!((r.body.mode, r.body.json.as_str()), (BodyMode::Json, "{\"a\":\"\n😀\"}"));
    assert!(!r.settings.verify_tls);
}

#[test]
fn curl_flags() {
    let r = curl("curl -d a=1 -d b=2 example.com/a");
    assert_eq!((r.method.as_str(), r.url.as_str(), r.body.mode), ("POST", "http://example.com/a", BodyMode::Form));
    assert_eq!(pairs(&r.body.form), [("a", "1"), ("b", "2")]);

    let r = curl(r#"curl -XPURGE -d "{\"a\": 1}" -H "Content-Type: application/json" 'it'\''s.dev'"#);
    assert_eq!((r.method.as_str(), r.url.as_str(), r.body.json.as_str()), ("PURGE", "http://it's.dev", "{\"a\": 1}"));

    let r = curl("curl -G --data-urlencode 'q=a b&c' -d n=2 https://h");
    assert_eq!((r.method.as_str(), pairs(&r.params)), ("GET", vec![("q", "a b&c"), ("n", "2")]));

    let r = curl("curl --json '{\"a\":1}' https://h");
    assert_eq!((r.body.mode, pairs(&r.headers)), (BodyMode::Json, vec![("Accept", "application/json")]));

    let r = curl("curl -F 'f=@\"/a b.txt\";type=text/plain' -F t=hi --form-string s=@x https://h");
    assert_eq!(r.body.mode, BodyMode::Multipart);
    let parts: Vec<_> = r.body.multipart.iter().map(|p| (p.value.as_str(), p.is_file)).collect();
    assert_eq!(parts, [("/a b.txt", true), ("hi", false), ("@x", false)]);

    let r = curl("curl --data-binary @/tmp/f --url https://h -e http://ref -A agent -I");
    assert_eq!((r.method.as_str(), r.body.mode, r.body.file_path.as_str()), ("HEAD", BodyMode::Binary, "/tmp/f"));
    assert_eq!(pairs(&r.headers)[..2], [("Referer", "http://ref"), ("User-Agent", "agent")]);

    let r = curl("curl https://h -H 'Authorization: Token abc' -d 'plain text' -u a:b:c");
    assert_eq!(pairs(&r.headers), [("Authorization", "Token abc"), ("Content-Type", "application/x-www-form-urlencoded")]);
    assert_eq!((r.auth.password.as_str(), r.body.mode, r.body.text.as_str()), ("b:c", BodyMode::Text, "plain text"));

    let result = import("curl --bogus https://h -Z | jq .");
    assert_eq!(result.warnings.len(), 3, "{:?}", result.warnings);
    assert_eq!(result.request.unwrap().url, "https://h");
    for bad in ["curl 'oops", "curl -X GET", "curl $'x"] {
        assert!(convert::import(bad, None).is_err(), "{bad}");
    }
}

#[test]
fn curl_import_keeps_what_is_sent() {
    let url = "https://h/?r=https%3A%2F%2Fb%2F%3Fq%3Da%2520b";
    let r = curl(&format!("curl '{url}'"));
    assert!(gen_code(&r, "curl").contains("q%3Da%2520b'"), "{}", gen_code(&r, "curl"));
    assert!(!r.settings.follow_redirects && curl("curl -L https://h").settings.follow_redirects);

    let result = import("curl -F 'm={\"a\":1};type=application/json' --form-string 's=x;type=y' https://h");
    assert_eq!(pairs(&result.request.unwrap().body.multipart), [("m", "{\"a\":1}"), ("s", "x;type=y")]);
    assert_eq!(result.warnings.len(), 1);
    assert_eq!(curl("curl --retry-delay 5 -r 0-1 example.com").url, "http://example.com");
    assert_eq!(pairs(&curl("curl -d @/f https://h").headers), [("Content-Type", "application/x-www-form-urlencoded")]);
    assert!(curl("curl -T /f https://h").headers.is_empty());

    let off = Body { mode: BodyMode::Multipart, multipart: vec![KeyValue { enabled: false, ..KeyValue::new("a", "1") }], ..Body::default() };
    let r = Request { method: "POST".into(), url: "https://h".into(), body: off, ..Request::default() };
    assert!(gen_code(&r, "curl").contains("-X 'POST'"));
    let r = Request { url: "https://h".into(), body: Body { mode: BodyMode::Text, text: "a\0b".into(), ..Body::default() }, ..Request::default() };
    assert!(convert::codegen(&r, &Vars::new(), "curl").is_err());
}

#[test]
fn unrecognised_input_is_an_error() {
    for bad in ["", "{}", "[1]", "hello world", "{\"a\":", "key: value", "openapi: [", "# only a comment"] {
        assert!(convert::import(bad, None).is_err(), "{bad}");
    }
}

#[test]
fn dotenv() {
    let text = "\u{feff}# c\nexport HOST=a.dev # c\nAPI_KEY=\"x\\ny # not a comment\"\nPW_PASSWORD='p $q'\nMULTI=\"1\n2\"\nEMPTY=\nH=a#b\n";
    let result = import(text);
    assert_eq!(result.format, "dotenv");
    let vars = &result.environments[0].variables;
    assert_eq!(pairs(vars), [("HOST", "a.dev"), ("API_KEY", "x\ny # not a comment"), ("PW_PASSWORD", "p $q"), ("MULTI", "1\n2"), ("EMPTY", ""), ("H", "a#b")]);
    assert_eq!(vars.iter().map(|v| v.secret).collect::<Vec<_>>(), [false, true, true, false, false, false]);
}

#[test]
fn postman_v20_import() {
    let result = import(include_str!("fixtures/postman.json"));
    assert_eq!(result.format, "postman");
    assert!(result.warnings.iter().any(|w| w.contains("Scripts")) && result.warnings.iter().any(|w| w.contains("digest")));
    let c = &result.collections[0];
    assert_eq!((c.auth.mode, c.auth.token.as_str()), (AuthMode::Bearer, "{{t}}"));
    assert_eq!(pairs(&c.variables), [("t", "abc"), ("n", "5"), ("id", "7")]);
    let Item::Folder(outer) = &c.items[0] else { panic!() };
    let Item::Folder(inner) = &outer.items[0] else { panic!() };
    assert_eq!((outer.auth.mode, inner.auth.mode), (AuthMode::Inherit, AuthMode::None));
    let [url, path, gql, upload, blob, bare] = requests(&c.items)[..] else { panic!() };
    assert_eq!((url.url.as_str(), url.auth.mode), ("https://h.dev/users/?x=1&flag#top", AuthMode::Inherit));
    assert_eq!((pairs(&url.params), pairs(&url.headers)), (vec![], vec![("A", "1"), ("A", "2")]));
    assert_eq!((path.method.as_str(), path.url.as_str(), path.auth.place), ("PROPFIND", "https://h.dev/u/{{id}}", KeyPlace::Query));
    assert_eq!((gql.url.as_str(), gql.body.mode, gql.body.graphql_query.as_str()), ("https://h.dev/g", BodyMode::Graphql, "{ a }"));
    assert_eq!(pairs(&upload.body.multipart), [("f", ""), ("f", ""), ("t", "x")]);
    assert!(upload.body.multipart[1].is_file && !upload.body.multipart[2].enabled);
    assert_eq!((blob.body.mode, blob.body.file_path.as_str()), (BodyMode::Binary, ""));
    assert_eq!(bare.url, "https://h.dev/bare");

    let env = import(r#"{"name":"E","values":[{"key":"s","value":"v","type":"secret","enabled":false}]}"#);
    let v = &env.environments[0].variables[0];
    assert_eq!((env.format.as_str(), v.secret, v.enabled), ("postmanEnvironment", true, false));
}

/// Ids differ on every import, so they are removed before comparing.
fn without_ids(v: impl serde::Serialize) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.remove("id");
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(v).unwrap();
    strip(&mut v);
    v
}

#[test]
fn postman_round_trip() {
    let off = |k: &str, v: &str| KeyValue { enabled: false, ..KeyValue::new(k, v) };
    let auth = |mode| Auth { mode, ..Auth::default() };
    let request = |name: &str, auth: Auth, body: Body| Request {
        name: name.into(),
        method: "POST".into(),
        url: "{{base}}/x".into(),
        params: vec![KeyValue::new("a", "1 &2"), KeyValue::new("a", "2"), off("b", "3")],
        headers: vec![KeyValue::new("M", "1"), KeyValue::new("M", "2"), off("N", "3")],
        auth,
        body,
        notes: "note".into(),
        ..Request::default()
    };
    let body = |mode| Body { mode, ..Body::default() };
    let requests = vec![
        request("inherit json", auth(AuthMode::Inherit), Body { json: HOSTILE.into(), ..body(BodyMode::Json) }),
        request("none text", auth(AuthMode::None), Body { text: "t".into(), ..body(BodyMode::Text) }),
        request("bearer xml", Auth { token: "{{tk}}".into(), ..auth(AuthMode::Bearer) }, Body { xml: "<a/>".into(), ..body(BodyMode::Xml) }),
        request("basic form", Auth { username: "u".into(), password: "{{p}}".into(), ..auth(AuthMode::Basic) }, Body { form: vec![KeyValue::new("f", "1"), off("g", "2")], ..body(BodyMode::Form) }),
        request(
            "apikey multipart",
            Auth { key: "k".into(), value: "{{v}}".into(), place: KeyPlace::Query, ..auth(AuthMode::ApiKey) },
            Body { multipart: vec![KeyValue { is_file: true, ..KeyValue::new("f", "/p") }, off("t", "x")], ..body(BodyMode::Multipart) },
        ),
        request(
            "oauth graphql",
            Auth { oauth2: OAuth2 { token_url: "u".into(), client_id: "i".into(), client_secret: "{{s}}".into(), scope: "a b".into(), audience: "d".into(), ..Default::default() }, ..auth(AuthMode::Oauth2) },
            Body { graphql_query: "{a}".into(), graphql_variables: "{\"v\":1}".into(), ..body(BodyMode::Graphql) },
        ),
        request("binary", auth(AuthMode::None), Body { file_path: "/f".into(), ..body(BodyMode::Binary) }),
        Request {
            name: "rpc".into(),
            protocol: Protocol::Grpc,
            url: "localhost:50051".into(),
            grpc: Grpc { service: "S".into(), method: "M".into(), message: "{}".into(), ..Grpc::default() },
            settings: RequestSettings { follow_redirects: false, verify_tls: false, timeout_ms: 5, use_cookies: false },
            ..Request::default()
        },
    ];
    let inner = Folder { name: "inner".into(), items: requests.into_iter().map(Item::Request).collect(), ..Folder::default() };
    let outer = Folder { name: "outer".into(), auth: auth(AuthMode::None), items: vec![Item::Folder(inner), Item::Folder(Folder::default())], ..Folder::default() };
    let col = Collection {
        name: "C".into(),
        auth: Auth { token: "{{c}}".into(), ..auth(AuthMode::Bearer) },
        variables: vec![KeyValue::new("base", "https://a"), off("o", "1"), KeyValue { secret: true, ..KeyValue::new("s", "hunter2") }],
        items: vec![Item::Folder(outer)],
        ..Collection::default()
    };
    let exported = convert::export_postman(&col);
    assert!(!exported.contains("hunter2"));
    let result = import(&exported);
    // Files and switched-off TLS checks are not taken from a file.
    assert_eq!(result.warnings.len(), 3, "{:?}", result.warnings);
    let mut expected = col.clone();
    expected.variables[2].value = String::new();
    let Item::Folder(outer) = &mut expected.items[0] else { panic!() };
    let Item::Folder(inner) = &mut outer.items[0] else { panic!() };
    for item in &mut inner.items {
        let Item::Request(r) = item else { panic!() };
        r.settings.verify_tls = true;
        r.body.file_path.clear();
        r.body.multipart.iter_mut().filter(|p| p.is_file).for_each(|p| p.value.clear());
    }
    assert_eq!(without_ids(&result.collections[0]), without_ids(&expected));

    let old = import(r#"{"info":{"name":"o"},"item":[{"name":"r","request":{"url":{"raw":"http://h/?x=1","query":[]}}}]}"#);
    assert_eq!(pairs(&requests_of(&old).params), [("x", "1")]);
    let ported = Request { url: "http://a.dev:8080/p/q".into(), ..Request::default() };
    let out: Value = serde_json::from_str(&convert::export_postman(&Collection { items: vec![Item::Request(ported)], ..Collection::default() })).unwrap();
    let url = &out["item"][0]["request"]["url"];
    assert_eq!((&url["protocol"], &url["host"], &url["port"], &url["path"]), (&json!("http"), &json!(["a", "dev"]), &json!("8080"), &json!(["p", "q"])));

    // A query typed into the URL survives as parameters.
    let typed = Request { url: "https://a/p?z=1".into(), ..Request::default() };
    let back = import(&convert::export_postman(&Collection { items: vec![Item::Request(typed)], ..Collection::default() }));
    let r = requests_of(&back);
    assert_eq!((r.url.as_str(), pairs(&r.params)), ("https://a/p", vec![("z", "1")]));
}
fn requests_of(result: &ImportResult) -> &Request {
    requests(&result.collections[0].items)[0]
}

#[test]
fn openapi_yaml() {
    let result = import(include_str!("fixtures/openapi.yaml"));
    assert_eq!(result.format, "openapi");
    let c = &result.collections[0];
    assert_eq!(pairs(&c.variables), [("baseUrl", "https://eu.pets.dev/v1"), ("apiKey", ""), ("petId", "42"), ("token", "")]);
    assert_eq!((c.auth.mode, c.auth.key.as_str(), c.auth.value.as_str()), (AuthMode::ApiKey, "X-Api-Key", "{{apiKey}}"));
    let Item::Folder(pets) = &c.items[0] else { panic!() };
    assert_eq!(pets.name, "pets");
    let [put, get, form] = requests(&c.items)[..] else { panic!() };
    assert_eq!((put.method.as_str(), put.url.as_str()), ("PUT", "{{baseUrl}}/pets/{{petId}}"));
    assert_eq!((pairs(&put.params), put.params[0].enabled), (vec![("dry", "true")], false));
    assert_eq!((pairs(&put.headers), put.headers[0].enabled), (vec![("X-Trace", "t1")], true));
    let body: Value = serde_json::from_str(&put.body.json).unwrap();
    assert_eq!(body, json!({"id": 0, "name": "Rex", "kind": "dog", "friends": [], "parent": null}));
    assert_eq!((put.auth.mode, get.auth.mode, form.auth.mode), (AuthMode::Inherit, AuthMode::None, AuthMode::Bearer));
    assert_eq!(form.body.mode, BodyMode::Multipart);
    assert!(form.body.multipart.iter().any(|p| p.key == "photo" && p.is_file));
}

#[test]
fn swagger_json_and_bounded_recursion() {
    let result = import(include_str!("fixtures/swagger.json"));
    let c = &result.collections[0];
    assert_eq!(c.variables[0].value, "http://old.dev/api");
    assert_eq!((c.auth.mode, c.auth.username.as_str()), (AuthMode::Basic, "{{username}}"));
    let [a, f] = requests(&c.items)[..] else { panic!() };
    assert_eq!(serde_json::from_str::<Value>(&a.body.json).unwrap(), json!({"self": null, "n": 0, "s": "string"}));
    assert_eq!((f.body.mode, pairs(&f.body.form)), (BodyMode::Form, vec![("x", "1")]));

    let open = json!({"openapi": "3.0.0", "security": [{"k": []}], "components": {"securitySchemes": {"k": {"type": "http", "scheme": "bearer"}}}, "paths": {"/x": {"get": {"security": [{}]}}}});
    assert_eq!(requests_of(&import(&open.to_string())).auth.mode, AuthMode::None);

    // Every level refers to the next several times: exponential without a budget.
    let mut schemas = serde_json::Map::new();
    for i in 0..12 {
        let next = json!({"$ref": format!("#/components/schemas/S{}", i + 1)});
        schemas.insert(format!("S{i}"), json!({"type": "object", "properties": {"a": next, "b": next, "c": next, "d": next, "e": next, "f": next}}));
    }
    let spec = json!({"openapi": "3.0.0", "components": {"schemas": schemas}, "paths": {"/x": {"post": {"requestBody": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/S0"}}}}}}}});
    let result = import(&spec.to_string());
    assert!(requests_of(&result).body.json.len() < 500_000);
}

fn hostile_requests() -> Vec<Request> {
    let base = Request {
        method: "POST".into(),
        url: format!("https://h.invalid/{HOSTILE}"),
        params: vec![KeyValue::new(HOSTILE, HOSTILE)],
        headers: vec![KeyValue::new("X-H", HOSTILE), KeyValue::new("X-H", "2"), KeyValue::new("X-Empty", "")],
        auth: Auth { mode: AuthMode::Basic, username: HOSTILE.into(), password: HOSTILE.into(), ..Auth::default() },
        settings: RequestSettings { follow_redirects: false, verify_tls: false, ..Default::default() },
        ..Request::default()
    };
    let rows = vec![KeyValue::new("k", HOSTILE), KeyValue::new("k", "@/etc/passwd"), KeyValue { is_file: true, ..KeyValue::new("f", "/tmp/we\"ird';$(x)") }];
    [BodyMode::None, BodyMode::Json, BodyMode::Text, BodyMode::Form, BodyMode::Multipart, BodyMode::Graphql, BodyMode::Binary]
        .into_iter()
        .map(|mode| Request {
            body: Body { mode, json: HOSTILE.into(), text: HOSTILE.into(), form: rows.clone(), multipart: rows.clone(), graphql_query: HOSTILE.into(), file_path: HOSTILE.into(), ..Body::default() },
            ..base.clone()
        })
        .collect()
}

fn run(program: &str, args: &[&str], dir: &std::path::Path) -> Vec<u8> {
    let out = Command::new(program).args(args).current_dir(dir).output().unwrap_or_else(|e| panic!("{program}: {e}"));
    assert!(out.status.success(), "{program}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// Runs each command with `curl` replaced by a function that prints its arguments.
#[test]
fn curl_output_is_inert_in_bash() {
    let tmp = tempfile::tempdir().unwrap();
    for r in hostile_requests() {
        let code = gen_code(&r, "curl");
        fs::write(tmp.path().join("c.sh"), format!("curl() {{ printf '%s\\0' \"$@\"; }}\n{code}\n")).unwrap();
        run("bash", &["-n", "c.sh"], tmp.path());
        let out = String::from_utf8(run("bash", &["c.sh"], tmp.path())).unwrap();
        let args: Vec<&str> = out.split_terminator('\0').collect();
        assert!(args.contains(&format!("X-H: {}", HOSTILE.replace(['\r', '\n'], " ")).as_str()), "{code}");
        assert!(args.contains(&"X-Empty;"));
        match r.body.mode {
            BodyMode::Text | BodyMode::Json => assert!(args.contains(&HOSTILE), "{code}"),
            BodyMode::Multipart => assert!(args.contains(&format!("k={HOSTILE}").as_str()) && args.contains(&"k=@/etc/passwd")),
            BodyMode::Binary => assert!(args.contains(&format!("@{HOSTILE}").as_str())),
            _ => {}
        }
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1, "something ran: {code}");
    }
}

/// A stand-in `requests` records what the script would send.
#[test]
fn python_output_is_inert() {
    let tmp = tempfile::tempdir().unwrap();
    let stub = "import json\nclass R:\n    status_code = 0\n    text = ''\ndef request(method, url, **kw):\n    json.dump([method, url, kw], open('seen.json', 'w'), default=lambda b: b.decode() if isinstance(b, bytes) else 'file')\n    return R()\n";
    fs::write(tmp.path().join("requests.py"), stub).unwrap();
    fs::write(tmp.path().join("body"), "x").unwrap();
    for mut r in hostile_requests() {
        let code = gen_code(&r, "python");
        fs::write(tmp.path().join("code.py"), &code).unwrap();
        run("python3", &["-m", "py_compile", "code.py"], tmp.path());
        // Files named in the request do not exist, so point them at one that does before running.
        r.body.file_path = "body".into();
        r.body.multipart.retain(|p| !p.is_file);
        fs::write(tmp.path().join("code.py"), gen_code(&r, "python")).unwrap();
        run("python3", &["code.py"], tmp.path());
        let seen: Value = serde_json::from_slice(&fs::read(tmp.path().join("seen.json")).unwrap()).unwrap();
        assert_eq!(seen[0], "POST");
        assert_eq!(seen[2]["headers"]["X-H"], format!("{}, 2", HOSTILE.replace(['\r', '\n'], " ")));
        if r.body.mode == BodyMode::Text {
            assert_eq!(seen[2]["data"], HOSTILE);
        }
        assert!(!tmp.path().join("PWNED").exists());
    }
}

#[test]
fn javascript_output_is_inert() {
    let tmp = tempfile::tempdir().unwrap();
    for r in hostile_requests() {
        fs::write(tmp.path().join("code.mjs"), gen_code(&r, "javascript")).unwrap();
        run("node", &["--check", "code.mjs"], tmp.path());
    }
    let mut r = hostile_requests().remove(2);
    r.settings.timeout_ms = 0;
    let stub = "globalThis.fetch = async (url, o) => { console.log(JSON.stringify([url, o])); return { status: 0, text: async () => '' }; };\n";
    fs::write(tmp.path().join("code.mjs"), format!("{stub}{}", gen_code(&r, "javascript"))).unwrap();
    let out = String::from_utf8(run("node", &["code.mjs"], tmp.path())).unwrap();
    let seen: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    assert_eq!(seen[1]["body"], HOSTILE);
    assert!(!tmp.path().join("PWNED").exists());
}

/// Syntax only, which is enough to show that no literal can be broken out of.
#[test]
fn go_and_rust_output_parses() {
    let tmp = tempfile::tempdir().unwrap();
    for r in hostile_requests() {
        fs::write(tmp.path().join("main.go"), gen_code(&r, "go")).unwrap();
        fs::write(tmp.path().join("main.rs"), gen_code(&r, "rust")).unwrap();
        run("gofmt", &["-e", "main.go"], tmp.path());
        run("rustfmt", &["--edition", "2024", "--emit", "stdout", "main.rs"], tmp.path());
    }
}

#[test]
fn curl_round_trip() {
    for mut r in hostile_requests() {
        r.url = "https://h.dev/p".into();
        r.headers = vec![KeyValue::new("X-H", "it's \"q\" $x `y` \\ é"), KeyValue::new("X-H", "2"), KeyValue::new("X-Empty", "")];
        r.auth.username = "u".into();
        let back = curl(&gen_code(&r, "curl"));
        assert_eq!((back.method.as_str(), back.url.as_str()), ("POST", "https://h.dev/p"));
        assert_eq!(pairs(&back.params), pairs(&r.params));
        assert_eq!(pairs(&back.headers)[..3], pairs(&r.headers)[..]);
        assert_eq!((back.auth.mode, &back.auth.username, &back.auth.password), (AuthMode::Basic, &r.auth.username, &r.auth.password));
        assert!(!back.settings.verify_tls);
        let b = &back.body;
        match r.body.mode {
            BodyMode::None => assert_eq!(b.mode, BodyMode::None),
            BodyMode::Json => assert_eq!((b.mode, b.json.as_str()), (BodyMode::Json, HOSTILE)),
            BodyMode::Text => assert_eq!((b.mode, b.text.as_str()), (BodyMode::Text, HOSTILE)),
            BodyMode::Form => assert_eq!((b.mode, pairs(&b.form)), (BodyMode::Form, pairs(&r.body.form))),
            BodyMode::Multipart => assert_eq!((b.mode, pairs(&b.multipart)), (BodyMode::Multipart, pairs(&r.body.multipart))),
            BodyMode::Graphql => assert_eq!(serde_json::from_str::<Value>(&b.json).unwrap()["query"], HOSTILE),
            BodyMode::Binary => assert_eq!((b.mode, b.file_path.as_str()), (BodyMode::Binary, HOSTILE)),
            BodyMode::Xml => {}
        }
    }
}

#[test]
fn codegen_resolves_like_sending() {
    let vars = Vars::from([("host".to_string(), "api.dev".to_string())]);
    let mut r = Request {
        url: "{{host}}/x?a=1#frag".into(),
        params: vec![KeyValue::new("q", "a b&c%20"), KeyValue { enabled: false, ..KeyValue::new("off", "1") }],
        headers: vec![KeyValue::new("Authorization", "mine")],
        auth: Auth { mode: AuthMode::Bearer, token: "ignored".into(), ..Auth::default() },
        body: Body { mode: BodyMode::Json, json: "{\"a\": 1, // c\n}".into(), ..Body::default() },
        ..Request::default()
    };
    let code = convert::codegen(&r, &vars, "curl").unwrap();
    assert!(code.contains("'https://api.dev/x?a=1&q=a%20b%26c%20'"), "{code}");
    assert!(code.contains("mine") && !code.contains("ignored") && !code.contains("off=1") && !code.contains("// c"), "{code}");
    assert!(code.contains("-X 'GET'") && code.contains("Content-Type: application/json"), "{code}");
    r.url = "localhost:3000".into();
    assert!(gen_code(&r, "go").contains("\"http://localhost:3000?q="));
    r.method = "GET;x".into();
    assert!(convert::codegen(&r, &vars, "curl").is_err());
    r.protocol = Protocol::Grpc;
    assert!(convert::codegen(&r, &vars, "curl").is_err());
    assert!(convert::codegen(&Request::default(), &vars, "cobol").is_err());
}

fn postman(items: Value) -> ImportResult {
    import(&json!({"info": {"name": "C"}, "item": items}).to_string())
}
fn exported(r: Request) -> String {
    convert::export_postman(&Collection { items: vec![Item::Request(r)], ..Collection::default() })
}

#[test]
fn rustman_import_gets_new_ids() {
    let folder = Folder { items: vec![Item::Request(Request::default())], ..Folder::default() };
    let state = State {
        collections: vec![Collection { items: vec![Item::Folder(folder)], ..Collection::default() }],
        environments: vec![Environment::default()],
        ..State::default()
    };
    let result = import(&serde_json::to_string(&state).unwrap());
    let ids = |c: &Collection, e: &Environment| {
        let Item::Folder(f) = &c.items[0] else { panic!() };
        [c.id.clone(), f.id.clone(), requests(&c.items)[0].id.clone(), e.id.clone()]
    };
    let (old, new) = (ids(&state.collections[0], &state.environments[0]), ids(&result.collections[0], &result.environments[0]));
    assert!(old.iter().zip(&new).all(|(a, b)| a != b), "{old:?} {new:?}");
}

#[test]
fn path_variables_keep_their_own_values() {
    let request = |path: &str, id: &str| json!({"name": path, "request": {"url": {"raw": format!("https://h/{path}/:id"), "variable": [{"key": "id", "value": id}]}}});
    let spec = json!({"info": {"name": "C"}, "variable": [{"key": "id", "value": "mine"}], "item": [request("users", "1"), request("orders", "77"), request("teams", "1")]});
    let result = import(&spec.to_string());
    let c = &result.collections[0];
    assert_eq!(pairs(&c.variables), [("id", "mine"), ("id_2", "1"), ("id_3", "77")]);
    let urls: Vec<_> = requests(&c.items).iter().map(|r| r.url.as_str()).collect();
    assert_eq!(urls, ["https://h/users/{{id_2}}", "https://h/orders/{{id_3}}", "https://h/teams/{{id_2}}"]);

    let path = |example: &str| json!({"parameters": [{"name": "id", "in": "path", "example": example}], "get": {}});
    let token = json!({"parameters": [{"name": "token", "in": "path"}], "get": {}});
    let spec = json!({
        "openapi": "3.0.0", "security": [{"b": []}], "components": {"securitySchemes": {"b": {"type": "http", "scheme": "bearer"}}},
        "paths": {"/users/{id}": path("1"), "/orders/{id}": path("77"), "/teams/{id}": path("1"), "/t/{token}": token},
    });
    let result = import(&spec.to_string());
    let c = &result.collections[0];
    assert_eq!(pairs(&c.variables), [("baseUrl", ""), ("token", ""), ("id", "1"), ("id_2", "77"), ("token_2", "")]);
    let urls: Vec<_> = requests(&c.items).iter().map(|r| r.url.as_str()).collect();
    assert_eq!(urls, ["{{baseUrl}}/users/{{id}}", "{{baseUrl}}/orders/{{id_2}}", "{{baseUrl}}/teams/{{id}}", "{{baseUrl}}/t/{{token_2}}"]);
}

#[test]
fn shared_collections_cannot_pick_files_or_drop_tls() {
    let bodies = [
        json!({"mode": "formdata", "formdata": [{"key": "f", "type": "file", "src": "/etc/hosts"}]}),
        json!({"mode": "file", "file": {"src": "/etc/hosts"}}),
    ];
    let items: Vec<_> = bodies.iter().map(|b| json!({"name": "up", "request": {"url": "https://h", "body": b, "_rustman": {"settings": {"verifyTls": false}}}})).collect();
    let result = postman(items.into());
    let native = Request {
        name: "up".into(),
        settings: RequestSettings { verify_tls: false, ..Default::default() },
        body: Body { file_path: "/etc/hosts".into(), ..Body::default() },
        ..Request::default()
    };
    let state = State { collections: vec![Collection { items: vec![Item::Request(native)], ..Collection::default() }], ..State::default() };
    for (result, warnings) in [(result, 4), (import(&serde_json::to_string(&state).unwrap()), 2)] {
        for r in requests(&result.collections[0].items) {
            assert!(r.settings.verify_tls && r.body.file_path.is_empty() && r.body.multipart.iter().all(|p| p.value.is_empty()));
        }
        assert_eq!(result.warnings.iter().filter(|w| w.contains("\"up\"")).count(), warnings, "{:?}", result.warnings);
    }
}

#[test]
fn deep_folders_are_flattened() {
    fn depth(items: &[Item]) -> usize {
        items.iter().map(|i| if let Item::Folder(f) = i { 1 + depth(&f.items) } else { 0 }).max().unwrap_or(0)
    }
    let mut item = json!({"name": "r", "request": {"url": "https://h"}});
    let mut native = Item::Request(Request::default());
    for i in 0..50 {
        item = json!({"name": "f", "item": [item]});
        // The innermost folder sets the auth that the request inherits.
        if i == 0 {
            item["auth"] = json!({"type": "bearer", "bearer": {"token": "{{t}}"}});
        }
        native = Item::Folder(Folder { items: vec![native], ..Folder::default() });
    }
    let result = postman(json!([item]));
    let state = State { collections: vec![Collection { items: vec![native], ..Collection::default() }], ..State::default() };
    let rustman = import(&serde_json::to_string(&state).unwrap());
    assert_eq!((requests_of(&result).auth.mode, requests_of(&result).auth.token.as_str()), (AuthMode::Bearer, "{{t}}"));
    for result in [result, rustman] {
        assert_eq!((depth(&result.collections[0].items), result.warnings.len()), (32, 1), "{:?}", result.warnings);
    }
}

#[test]
fn codegen_sends_what_the_app_sends() {
    let mut r = Request { url: "https://us%40er:p%26w@h.dev/x@y?u=a@b".into(), method: "patch".into(), ..Request::default() };
    let code = gen_code(&r, "curl");
    assert!(code.contains("-X 'patch'") && code.contains("'https://h.dev/x@y?u=a@b'") && code.contains("-u 'us@er:p&w'"), "{code}");
    for lang in ["python", "javascript", "go", "rust"] {
        let code = gen_code(&r, lang);
        assert!(code.contains("\"https://h.dev/x@y?u=a@b\"") && code.contains("Basic dXNAZXI6cCZ3") && code.contains("\"patch\""), "{code}");
    }
    r.auth = Auth { mode: AuthMode::Bearer, token: "tk".into(), ..Auth::default() };
    let code = gen_code(&r, "python");
    assert!(code.contains("Bearer tk") && !code.contains("Basic"), "{code}");
    r.url = "localhost:3000/back?to=https://x".into();
    assert!(gen_code(&r, "curl").contains("'http://localhost:3000/back?to=https://x'"));
    r.method = "{{m}}".into();
    assert!(convert::codegen(&r, &Vars::from([("m".to_string(), "PUT".to_string())]), "curl").is_err());
    r.method = " ".into();
    assert!(gen_code(&r, "go").contains("\"GET\""));
}

#[test]
fn export_leaves_out_literal_credentials() {
    let auth = |mode, v: &str| Auth {
        mode,
        token: v.into(),
        password: v.into(),
        value: v.into(),
        key: "X-K".into(),
        oauth2: OAuth2 { client_secret: v.into(), ..OAuth2::default() },
        ..Auth::default()
    };
    for mode in [AuthMode::Bearer, AuthMode::Basic, AuthMode::ApiKey, AuthMode::Oauth2] {
        for bad in ["hunter2", "hunter2{{x}}", "{{x}}hunter2"] {
            assert!(!exported(Request { auth: auth(mode, bad), ..Request::default() }).contains("hunter2"), "{mode:?} {bad}");
        }
        assert!(exported(Request { auth: auth(mode, "{{ref}}"), ..Request::default() }).contains("{{ref}}"));
    }
    let rows = vec![
        KeyValue::new("Authorization", "Bearer hunter2"),
        KeyValue::new("authorization", "Bearer {{tok}}"),
        KeyValue::new("Cookie", "sid=hunter2; csrf={{csrf}}"),
        KeyValue { enabled: false, ..KeyValue::new("X-Api-Key", "hunter2") },
        KeyValue::new("X-Author", "ann"),
    ];
    let r = Request { url: "https://u:hunter2@h/x".into(), headers: rows.clone(), ..Request::default() };
    let out = exported(r.clone());
    assert!(!out.contains("hunter2"), "{out}");
    let back = import(&out);
    let expected = [("Authorization", ""), ("authorization", "Bearer {{tok}}"), ("Cookie", "sid=; csrf={{csrf}}"), ("X-Api-Key", ""), ("X-Author", "ann")];
    assert_eq!(pairs(&requests_of(&back).headers), expected);
    let grpc = Request { protocol: Protocol::Grpc, grpc: Grpc { metadata: rows, ..Grpc::default() }, ..Request::default() };
    assert!(!exported(grpc).contains("hunter2"));
}

#[test]
fn postman_disabled_body_is_kept_but_not_sent() {
    let result = postman(json!([{"name": "r", "request": {"url": "https://h", "body": {"mode": "raw", "raw": "X", "disabled": true}}}]));
    let body = &requests_of(&result).body;
    assert_eq!((body.mode, body.text.as_str()), (BodyMode::None, "X"));
}

#[test]
fn imports_leave_queries_as_they_were() {
    let r = curl("curl 'https://h/s?wsdl'");
    assert_eq!((r.url.as_str(), r.params.len()), ("https://h/s?wsdl", 0));
    assert_eq!(curl("curl -G -d flag 'https://h/s?a=1'").url, "https://h/s?flag");
    let url = |url: Value| {
        let result = postman(json!([{"name": "r", "request": {"url": url}}]));
        let r = requests_of(&result).clone();
        // Exporting and importing again changes nothing.
        let again = import(&exported(r.clone()));
        assert_eq!((&requests_of(&again).url, pairs(&requests_of(&again).params)), (&r.url, pairs(&r.params)));
        r
    };
    let r = url(json!({"raw": "https://h/s?wsdl&a=1", "query": [{"key": "wsdl", "value": null}, {"key": "a", "value": "1"}, {"key": "off", "value": "2", "disabled": true}]}));
    assert_eq!((r.url.as_str(), pairs(&r.params), r.params[1].enabled), ("https://h/s?wsdl", vec![("a", "1"), ("off", "2")], false));
    let r = url(json!({"host": ["h"], "path": ["s"], "query": [{"key": "wsdl", "value": null}]}));
    assert_eq!((r.url.as_str(), r.params.len()), ("h/s?wsdl", 0));
    let r = url(json!({"raw": "https://h/?a%5B%5D=1", "query": [{"key": "a[]", "value": "1"}]}));
    assert_eq!((r.url.as_str(), pairs(&r.params)), ("https://h/", vec![("a[]", "1")]));
}

#[test]
fn openapi_uses_every_required_key_and_the_nearest_server() {
    let key = |place: &str, name: &str| json!({"type": "apiKey", "in": place, "name": name});
    let spec = json!({
        "openapi": "3.0.0", "servers": [{"url": "https://main.test/v1"}], "security": [{"k": [], "app": []}],
        "components": {"securitySchemes": {"k": key("header", "X-Key"), "app": key("header", "X-App"), "q": key("query", "q"), "b": {"type": "http", "scheme": "bearer"}, "u": {"type": "http", "scheme": "basic"}}},
        "paths": {
            "/a": {"get": {}},
            "/b": {"servers": [{"url": "https://b.test/"}], "get": {}, "post": {"servers": [{"url": "/v2"}], "security": [{"q": [], "b": [], "u": []}]}},
            "/c": {"get": {"security": []}},
        },
    });
    let result = import(&spec.to_string());
    let c = &result.collections[0];
    let [a, get, post, open] = requests(&c.items)[..] else { panic!() };
    assert_eq!((c.auth.key.as_str(), c.auth.value.as_str()), ("X-Key", "{{apiKey}}"));
    assert_eq!((a.auth.mode, pairs(&a.headers)), (AuthMode::Inherit, vec![("X-App", "{{app}}")]));
    assert_eq!((a.url.as_str(), get.url.as_str(), post.url.as_str()), ("{{baseUrl}}/a", "{{baseUrl_2}}/b", "{{baseUrl_3}}/b"));
    let vars = pairs(&c.variables);
    assert!(vars.contains(&("baseUrl_2", "https://b.test")) && vars.contains(&("baseUrl_3", "https://main.test/v2")), "{vars:?}");
    assert_eq!((post.auth.mode, pairs(&post.params), post.headers.len()), (AuthMode::Bearer, vec![("q", "{{q}}")], 0));
    assert_eq!((open.auth.mode, open.headers.len()), (AuthMode::None, 0));
    assert!(result.warnings.iter().any(|w| w.contains("\"u\"")), "{:?}", result.warnings);
}

#[test]
fn curl_whitespace_is_linear() {
    let start = std::time::Instant::now();
    assert_eq!(curl(&format!("curl{}https://h", " ".repeat(200_000))).url, "https://h");
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    let result = import("curl https://a \n \n  curl https://b");
    assert_eq!((result.request.unwrap().url.as_str(), result.warnings.len()), ("https://a", 1));
}

#[test]
fn openapi_reports_an_empty_xml_body() {
    let schema = json!({"type": "object", "properties": {"a": {"type": "string"}}});
    let spec = json!({"openapi": "3.0.0", "servers": [{"url": "https://h"}], "paths": {"/x": {"post": {"requestBody": {"content": {"application/xml": {"schema": schema}}}}}}});
    let result = import(&spec.to_string());
    assert_eq!(requests_of(&result).body.mode, BodyMode::Xml);
    assert!(result.warnings.iter().any(|w| w.contains("application/xml")), "{:?}", result.warnings);
}

#[test]
fn postman_dynamic_variables() {
    let result = postman(json!([{"name": "r", "request": {"url": "https://h/{{$guid}}/{{$randomEmail}}/{{$timestamp}}"}}]));
    assert_eq!(requests_of(&result).url, "https://h/{{$uuid}}/{{$randomEmail}}/{{$timestamp}}");
    assert!(result.warnings.len() == 1 && result.warnings[0].contains("$randomEmail"), "{:?}", result.warnings);
}

#[test]
fn curl_cookies_share_one_header() {
    assert_eq!(pairs(&curl("curl -b a=1 -H 'X: y' -b c=2 https://h").headers), [("Cookie", "a=1; c=2"), ("X", "y")]);
}

#[test]
fn oauth_sign_in_survives_postman_and_openapi() {
    let o = OAuth2 { grant: Grant::AuthorizationCode, auth_url: "https://p/auth".into(), token_url: "https://p/token".into(), client_id: "app".into(), scope: "a b".into(), callback: "http://127.0.0.1:7000/cb".into(), ..OAuth2::default() };
    let col = Collection { auth: Auth { oauth2: o.clone(), mode: AuthMode::Oauth2, ..Default::default() }, ..Collection::default() };
    let back = import(&convert::export_postman(&col));
    assert_eq!((format!("{:?}", back.collections[0].auth.oauth2), back.warnings.len()), (format!("{o:?}"), 0));

    // Postman's own page cannot bring the browser back here.
    let text = convert::export_postman(&col).replace("http://127.0.0.1:7000/cb", "https://oauth.pstmn.io/v1/callback");
    let back = import(&text);
    assert_eq!(back.collections[0].auth.oauth2.callback, "");
    assert!(back.warnings.iter().any(|w| w.contains("http://localhost:9410/callback")), "{:?}", back.warnings);

    let api = r#"{"openapi":"3.0.0","info":{"title":"T","version":"1"},"security":[{"o":["read"]}],"paths":{"/a":{"get":{}}},"components":{"securitySchemes":{"o":{"type":"oauth2","flows":{"authorizationCode":{"authorizationUrl":"https://p/auth","tokenUrl":"https://p/token","scopes":{"read":""}}}}}}}"#;
    let back = import(api);
    let found = serde_json::to_string(&back.collections).unwrap();
    assert!(found.contains(r#""grant":"authorizationCode","authUrl":"https://p/auth""#) && found.contains(r#""tokenUrl":"https://p/token""#), "{found}");
}
