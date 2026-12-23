//! The mock server over real sockets.

use std::sync::Arc;

use engine::grpc::call;
use engine::mock::{Mock, Options, Server, serve};
use engine::model::*;
use reqwest::{Client, Method, Response};
use serde_json::{Value, json};

const SPEC: &str = r##"
openapi: 3.0.3
info: {title: Pets, version: "1"}
servers: [{url: "https://example.com/v1"}]
paths:
  /pets/{id}:
    parameters: [{name: id, in: path, required: true, schema: {type: integer}}]
    get:
      responses:
        200:
          description: ok
          content: {application/json: {schema: {$ref: "#/components/schemas/Pet"}}}
        404:
          description: missing
          content:
            application/json:
              examples:
                gone: {value: {error: gone}}
                never: {value: {error: never}}
    delete:
      responses: {204: {description: ok}}
  /pets/mine:
    get:
      responses: {200: {description: ok, content: {application/json: {example: {mine: true}}}}}
  /pets:
    post:
      parameters: [{name: dry, in: query, required: true, schema: {type: boolean}}]
      requestBody: {required: true, content: {application/json: {}}}
      responses: {201: {description: ok}, default: {description: error}}
components:
  schemas:
    Pet:
      allOf:
        - type: object
          properties:
            id: {type: integer, minimum: 5}
            friend: {$ref: "#/components/schemas/Pet"}
        - type: object
          properties:
            kind: {oneOf: [{type: string, enum: [cat, dog]}]}
            born: {type: string, format: date-time}
            tags: {type: array, items: {type: string, maxLength: 3}}
            weight: {type: number, maximum: -2}
"##;

async fn start(name: &str, content: &str) -> (Server, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(name);
    std::fs::write(&file, content).unwrap();
    let mock = Mock::load(vec![file.to_string_lossy().into_owned()]).await.unwrap();
    let server = serve(mock, Options::default(), Arc::new(|_| {})).await.unwrap();
    let url = format!("http://{}", server.addr);
    (server, url)
}

async fn send(method: Method, url: String) -> Response {
    Client::new().request(method, url).send().await.unwrap()
}

async fn get(url: String) -> (u16, Value) {
    let r = send(Method::GET, url).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

#[tokio::test]
async fn openapi() {
    let (_server, url) = start("pets.yaml", SPEC).await;
    let pet = json!({"id": 7, "kind": "cat", "born": "2024-01-01T00:00:00Z", "tags": ["str"], "weight": -2.0});
    assert_eq!(get(format!("{url}/v1/pets/7")).await, (200, pet.clone()));
    // Not a number, so the generated id stays.
    assert_eq!(get(format!("{url}/v1/pets/abc")).await.1["id"], 5);
    assert_eq!(get(format!("{url}/v1/pets/mine")).await.1, json!({"mine": true}));
    assert_eq!(get(format!("{url}/v1/pets/7?__code=404")).await, (404, json!({"error": "gone"})));
    let r = Client::new().get(format!("{url}/v1/pets/7")).header("Prefer", "code=404, example=never").send().await.unwrap();
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"error": "never"}));

    let (status, body) = get(format!("{url}/v1/pet")).await;
    assert_eq!(status, 404);
    assert!(body["similar"].to_string().contains("/v1/pets"));
    let r = send(Method::PUT, format!("{url}/v1/pets/7")).await;
    assert_eq!((r.status().as_u16(), r.headers()["allow"].to_str().unwrap()), (405, "DELETE, GET, HEAD, OPTIONS"));
    let r = send(Method::HEAD, format!("{url}/v1/pets/7")).await;
    assert_eq!((r.status().as_u16(), r.headers()["access-control-allow-origin"].to_str().unwrap()), (200, "*"));
    assert_eq!(send(Method::OPTIONS, format!("{url}/v1/pets")).await.status(), 204);
    let r = send(Method::DELETE, format!("{url}/v1/pets/7")).await;
    assert_eq!((r.status().as_u16(), r.text().await.unwrap().as_str()), (204, ""));

    let post = async |path: &str, body: &str| {
        let r = Client::new().post(format!("{url}{path}")).header("content-type", "application/json").body(body.to_string());
        r.send().await.unwrap().status().as_u16()
    };
    assert_eq!(post("/v1/pets", "{}").await, 400);
    assert_eq!(post("/v1/pets?dry=1", "").await, 400);
    assert_eq!(post("/v1/pets?dry=1", "{").await, 400);
    assert_eq!(post("/v1/pets?dry=1", "{}").await, 201);
    assert_eq!(post("/v1/pets?dry=1", &" ".repeat(11 * 1024 * 1024)).await, 413);
    assert_eq!(post("/v1/pets?dry=1", &format!("{{}}{}", " ".repeat(70 * 1024))).await, 201);

    let routes = get(format!("{url}/__yonder/routes")).await.1;
    assert_eq!(routes.as_array().unwrap().len(), 4);
    let log = get(format!("{url}/__yonder/requests")).await.1;
    let last = log.as_array().unwrap().last().unwrap();
    assert_eq!((last["body"].as_str().unwrap().len(), &last["truncated"]), (64 * 1024, &json!(true)));
    assert_eq!(send(Method::DELETE, format!("{url}/__yonder/requests")).await.status(), 204);
    assert_eq!(get(format!("{url}/__yonder/requests")).await.1, json!([]));
}

#[tokio::test]
async fn swagger() {
    let spec = r##"{"swagger": "2.0", "basePath": "/api", "paths": {"/u/{name}": {"get": {"responses": {"default": {
        "schema": {"$ref": "#/definitions/U"}}}}}},
        "definitions": {"U": {"type": "object", "properties": {"name": {"type": "string"}, "mail": {"type": "string", "format": "email"}}}}}"##;
    let (_server, url) = start("s.json", spec).await;
    assert_eq!(get(format!("{url}/api/u/a%20b")).await, (200, json!({"name": "a b", "mail": "user@example.com"})));
}

#[tokio::test]
async fn postman() {
    let collection = json!({
        "info": {"name": "c", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
        "variable": [{"key": "base", "value": "https://example.com/api"}],
        "item": [{"name": "f", "item": [
            {"name": "one", "request": {"method": "GET", "url": "{{base}}/things/:id"}, "response": [{"name": "ok", "code": 201, "body": "{\"a\": 1}"}]},
            {"name": "two", "request": {"method": "POST", "url": {"raw": "{{host}}/things?x=1"}}},
        ]}],
    });
    let (_server, url) = start("c.json", &collection.to_string()).await;
    assert_eq!(get(format!("{url}/api/things/3")).await, (201, json!({"a": 1})));
    let r = send(Method::POST, format!("{url}/things")).await;
    assert_eq!(r.text().await.unwrap(), "{}");
}

/// Recursive and branching schemas must end.
#[tokio::test]
async fn hostile() {
    let mut properties = serde_json::Map::new();
    for i in 0..50 {
        properties.insert(format!("p{i}"), json!({"type": "array", "minItems": 1000000, "items": {"$ref": "#/components/schemas/A"}}));
        properties.insert(format!("s{i}"), json!({"type": "string", "minLength": 1u64 << 60}));
    }
    let spec = json!({"openapi": "3.0.0", "components": {"schemas": {"A": {"type": "object", "properties": properties}}},
        "paths": {"/": {"get": {"responses": {"200": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/A"}}}}}}}}});
    let (_server, url) = start("h.json", &spec.to_string()).await;
    let r = send(Method::GET, url).await;
    assert!(r.status() == 200 && r.bytes().await.unwrap().len() < 3 << 20);
}

#[tokio::test]
async fn grpc() {
    let proto = r#"syntax = "proto3";
package t;
message M { string name = 1; int64 n = 2; }
service S { rpc One(M) returns (M); rpc Many(M) returns (stream M); rpc Both(stream M) returns (stream M); }
"#;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.proto");
    std::fs::write(&file, proto).unwrap();
    let path = file.to_string_lossy().into_owned();
    let (_server, url) = start("s.proto", proto).await;
    for (method, count) in [("One", 1), ("Many", 3), ("Both", 3)] {
        let mut r = Request { protocol: Protocol::Grpc, url: url.clone(), ..Default::default() };
        r.grpc = Grpc { service: "t.S".into(), method: method.into(), message: if method == "Both" { "[{}]" } else { "{}" }.into(), proto_paths: vec![path.clone()], ..Default::default() };
        r.settings.timeout_ms = 10_000;
        let out = call("run", &r, &Vars::new(), None, Default::default()).await.unwrap();
        assert_eq!((out.code, out.messages.len()), (0, count), "{method}: {}", out.message);
    }
}

#[tokio::test]
async fn reflection_describes_the_mock() {
    let proto = r#"syntax = "proto3"; package r.v1; import "google/protobuf/timestamp.proto";
        message Ask { string name = 1; google.protobuf.Timestamp at = 2; } message Answer { Kind kind = 1; } enum Kind { NONE = 0; }
        service One { rpc Get(Ask) returns (Answer); } service Two { rpc Watch(Ask) returns (stream Answer); }"#;
    let (_server, url) = start("r.proto", proto).await;
    let mut r = Request { protocol: Protocol::Grpc, url: url.clone(), ..Default::default() };
    let services = engine::grpc::describe(&r, &Vars::default(), None).await.unwrap();
    assert_eq!(services.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["r.v1.One", "r.v1.Two"]);
    assert!(services[0].methods[0].sample.contains("name"));
    r.grpc = Grpc { service: "r.v1.Two".into(), method: "Watch".into(), message: r#"{"at": "2026-01-01T00:00:00Z"}"#.into(), ..Default::default() };
    let reply = call("a", &r, &Vars::default(), None, Default::default()).await.unwrap();
    assert_eq!((reply.code, reply.messages.len()), (0, 3));
    // Asking about the schema is not a call to the API.
    let log = get(format!("{url}/__yonder/requests")).await.1;
    assert_eq!(log.as_array().unwrap().len(), 1);
}
