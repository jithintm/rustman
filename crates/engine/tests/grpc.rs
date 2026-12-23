//! gRPC engine against an in-process server with a dynamic codec and hand-rolled reflection.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engine::grpc::{call, describe};
use engine::model::*;
use prost::Message;
use prost::bytes::{Buf, BufMut, Bytes};
use prost_reflect::{DescriptorPool, DynamicMessage, Value};
use serde_json::{Value as Json, json};
use tokio_stream::{Stream, StreamExt};
use tokio_util::sync::CancellationToken;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::codegen::{BoxFuture, Service, http};
use tonic::server::{NamedService, StreamingService};
use tonic::transport::server::TcpIncoming;
use tonic::{Code, Response, Status, Streaming};

/// Self-signed, for localhost, used only by these tests.
const CERT: &str = "-----BEGIN CERTIFICATE-----
MIIBcTCCARegAwIBAgIUDTInk68RXD5bmvrC5KPhX0DzkGIwCgYIKoZIzj0EAwIw
FDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTIyMzA2Mjg1OFoYDzIxMjYxMTI5
MDYyODU4WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjO
PQMBBwNCAARXdqlK2Ur5eFN7hPSInMeszGc7HnnQ9sCk8UUBh3Xyea1TWf0sErMM
iY6DP/q12l8cg48Wv0y3QU6YwfZN1Z0vo0UwQzAdBgNVHQ4EFgQUBT7Oj1m4fFfr
mK+BU7Dof4RRbqwwFAYDVR0RBA0wC4IJbG9jYWxob3N0MAwGA1UdEwEB/wQCMAAw
CgYIKoZIzj0EAwIDSAAwRQIhALaSdETQSixODm0IOPAfD3qAsneBrJPw3BtpWCad
udcJAiAgj/VkElIITUI74AgNk2ZXXPuRJ97H3p9WY1Ut5mx+Hw==
-----END CERTIFICATE-----
";
const KEY: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgg76aB3qxAQoyOtu1
XmR+b014cDkVZ78ATdOSmEsc4nihRANCAARXdqlK2Ur5eFN7hPSInMeszGc7HnnQ
9sCk8UUBh3Xyea1TWf0sErMMiY6DP/q12l8cg48Wv0y3QU6YwfZN1Z0v
-----END PRIVATE KEY-----
";

const TYPES: &str = r#"syntax = "proto3";
package common;
message Tag { string label = 4; }
enum Color { COLOR_NONE = 0; RED = 3; }
"#;

const SERVICE: &str = r#"syntax = "proto3";
package test.v1;
import "common/types.proto";
import "google/protobuf/timestamp.proto";
import "google/protobuf/any.proto";
import "google/protobuf/struct.proto";
message Nested { string name = 8; repeated Nested children = 2; }
message Echo {
  string zeta = 5;
  int32 alpha = 2;
  int64 big = 9;
  Nested nested = 7;
  repeated common.Tag tags = 3;
  map<string, int32> counts = 1;
  common.Color color = 4;
  optional string maybe = 6;
  oneof pick { string first = 10; string second = 11; }
  google.protobuf.Timestamp at = 12;
  google.protobuf.Any any = 13;
  bytes raw = 14;
  double ratio = 15;
  uint64 huge = 16;
  google.protobuf.Value free = 17;
  repeated google.protobuf.Any many = 18;
}
service Greeter {
  rpc Unary(Echo) returns (Echo);
  rpc Server(Echo) returns (stream Echo);
  rpc Client(stream Echo) returns (Echo);
  rpc Bidi(stream Echo) returns (stream Echo);
  rpc Partial(Echo) returns (stream Echo);
  rpc Watch(Echo) returns (stream Echo);
  rpc Deny(Echo) returns (Echo);
  rpc Slow(Echo) returns (Echo);
  rpc Garbage(Echo) returns (Echo);
  rpc Empty(Echo) returns (Echo);
  rpc Large(Echo) returns (Echo);
  rpc Mixed(Echo) returns (stream Echo);
}
"#;

const REFLECTION: &str = r#"syntax = "proto3";
package r;
message Request { string host = 1; oneof q { string file_by_filename = 3; string file_containing_symbol = 4; string list_services = 7; } }
message Response { oneof a { Files file_descriptor_response = 4; List list_services_response = 6; Error error_response = 7; } }
message Files { repeated bytes file_descriptor_proto = 1; }
message List { repeated Name service = 1; }
message Name { string name = 1; }
message Error { int32 error_code = 1; string error_message = 2; }
"#;

/// Writes the service's .proto files; the imported one lives in a subdirectory.
fn protos() -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("common")).unwrap();
    let types = dir.path().join("common/types.proto");
    let service = dir.path().join("service.proto");
    std::fs::write(&types, TYPES).unwrap();
    std::fs::write(&service, SERVICE).unwrap();
    let path = |p: std::path::PathBuf| p.to_str().unwrap().to_string();
    (dir, path(service), path(types))
}

#[derive(Clone, Copy)]
struct Opts {
    v1: bool,
    v1alpha: bool,
    broken: bool,
}
const BOTH: Opts = Opts { v1: true, v1alpha: true, broken: false };

#[derive(Clone)]
struct Shared {
    pool: DescriptorPool,
    reflection: DescriptorPool,
    broken: bool,
    /// Raw bytes of every request message received.
    seen: Arc<Mutex<Vec<Vec<u8>>>>,
}

#[derive(Clone, Copy)]
struct Raw;
impl Codec for Raw {
    type Encode = Bytes;
    type Decode = Bytes;
    type Encoder = Raw;
    type Decoder = Raw;
    fn encoder(&mut self) -> Raw {
        Raw
    }
    fn decoder(&mut self) -> Raw {
        Raw
    }
}
impl Encoder for Raw {
    type Item = Bytes;
    type Error = Status;
    fn encode(&mut self, item: Bytes, dst: &mut EncodeBuf<'_>) -> Result<(), Status> {
        dst.put_slice(&item);
        Ok(())
    }
}
impl Decoder for Raw {
    type Item = Bytes;
    type Error = Status;
    fn decode(&mut self, src: &mut DecodeBuf<'_>) -> Result<Option<Bytes>, Status> {
        Ok(Some(src.copy_to_bytes(src.remaining())))
    }
}

const GARBAGE: &[u8] = &[0x0a, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];

type Replies = std::pin::Pin<Box<dyn Stream<Item = Result<Bytes, Status>> + Send>>;

struct Handler {
    path: String,
    shared: Shared,
}
impl StreamingService<Bytes> for Handler {
    type Response = Bytes;
    type ResponseStream = Replies;
    type Future = BoxFuture<Response<Replies>, Status>;
    fn call(&mut self, request: tonic::Request<Streaming<Bytes>>) -> Self::Future {
        let (path, shared) = (self.path.clone(), self.shared.clone());
        Box::pin(async move { handle(&path, shared, request).await })
    }
}

fn boxed(items: Vec<Result<Bytes, Status>>) -> Replies {
    Box::pin(tokio_stream::iter(items))
}

async fn handle(path: &str, shared: Shared, request: tonic::Request<Streaming<Bytes>>) -> Result<Response<Replies>, Status> {
    let metadata = request.metadata().clone();
    let mut input = request.into_inner();
    if path.ends_with("ServerReflectionInfo") {
        return Ok(Response::new(Box::pin(input.map(move |m| m.map(|m| reflect(&shared, m))))));
    }
    let mut messages = vec![];
    while let Some(m) = input.message().await? {
        shared.seen.lock().unwrap().push(m.to_vec());
        messages.push(m);
    }
    let first = messages.first().cloned().unwrap_or_default();
    let mut response = match path.rsplit('/').next().unwrap() {
        "Unary" => boxed(vec![Ok(first)]),
        "Server" => boxed(vec![Ok(first.clone()), Ok(first.clone()), Ok(first)]),
        "Client" => {
            let mut reply = DynamicMessage::new(shared.pool.get_message_by_name("test.v1.Echo").unwrap());
            reply.set_field_by_name("alpha", Value::I32(messages.len() as i32));
            boxed(vec![Ok(reply.encode_to_vec().into())])
        }
        "Bidi" => boxed(messages.into_iter().map(Ok).collect()),
        "Partial" => boxed(vec![Ok(first), Err(Status::not_found("ran out"))]),
        "Deny" => return Err(Status::permission_denied("not you")),
        "Slow" => std::future::pending().await,
        "Watch" => Box::pin(tokio_stream::iter(vec![Ok(first.clone()), Ok(first)]).chain(tokio_stream::pending())),
        "Garbage" => boxed(vec![Ok(Bytes::from_static(GARBAGE))]),
        "Mixed" => boxed(vec![Ok(first.clone()), Ok(Bytes::from_static(GARBAGE)), Ok(first)]),
        "Large" => {
            let mut reply = DynamicMessage::new(shared.pool.get_message_by_name("test.v1.Echo").unwrap());
            reply.set_field_by_name("raw", Value::Bytes(vec![0; 50 << 20].into()));
            boxed(vec![Ok(reply.encode_to_vec().into())])
        }
        "Empty" => boxed(vec![Ok(Bytes::new())]),
        _ => return Err(Status::unimplemented("no such method")),
    };
    let mut out = Response::new(std::mem::replace(&mut response, boxed(vec![])));
    *out.metadata_mut() = metadata;
    Ok(out)
}

fn reflect(shared: &Shared, bytes: Bytes) -> Bytes {
    let kind = |n: &str| shared.reflection.get_message_by_name(n).unwrap();
    let request = DynamicMessage::decode(kind("r.Request"), bytes).unwrap();
    let text = |n: &str| request.has_field_by_name(n).then(|| request.get_field_by_name(n).unwrap().as_str().unwrap().to_string());
    let mut response = DynamicMessage::new(kind("r.Response"));
    let file = if let Some(name) = text("file_by_filename") {
        // Like servers that do not register the well-known types.
        shared.pool.get_file_by_name(&name).filter(|f| !f.name().starts_with("google/"))
    } else if let Some(symbol) = text("file_containing_symbol") {
        shared.pool.get_service_by_name(&symbol).map(|s| s.parent_file())
    } else {
        let mut names = vec!["test.v1.Greeter", "grpc.reflection.v1.ServerReflection"];
        if shared.broken {
            names.push("test.v1.Broken");
        }
        let names = names.into_iter().map(|n| {
            let mut m = DynamicMessage::new(kind("r.Name"));
            m.set_field_by_name("name", Value::String(n.into()));
            Value::Message(m)
        });
        let mut list = DynamicMessage::new(kind("r.List"));
        list.set_field_by_name("service", Value::List(names.collect()));
        response.set_field_by_name("list_services_response", Value::Message(list));
        return response.encode_to_vec().into();
    };
    match file {
        Some(f) => {
            let mut files = DynamicMessage::new(kind("r.Files"));
            let bytes = Value::Bytes(f.file_descriptor_proto().encode_to_vec().into());
            files.set_field_by_name("file_descriptor_proto", Value::List(vec![bytes]));
            response.set_field_by_name("file_descriptor_response", Value::Message(files));
        }
        None => {
            let mut error = DynamicMessage::new(kind("r.Error"));
            error.set_field_by_name("error_code", Value::I32(5));
            error.set_field_by_name("error_message", Value::String("symbol not found".into()));
            response.set_field_by_name("error_response", Value::Message(error));
        }
    }
    response.encode_to_vec().into()
}

#[derive(Clone)]
struct Named<const N: usize>(Shared);
impl<const N: usize> NamedService for Named<N> {
    const NAME: &'static str =
        ["test.v1.Greeter", "grpc.reflection.v1.ServerReflection", "grpc.reflection.v1alpha.ServerReflection"][N];
}
impl<const N: usize> Service<http::Request<tonic::body::Body>> for Named<N> {
    type Response = http::Response<tonic::body::Body>;
    type Error = std::convert::Infallible;
    type Future = BoxFuture<Self::Response, Self::Error>;
    fn poll_ready(&mut self, _: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn call(&mut self, request: http::Request<tonic::body::Body>) -> Self::Future {
        let handler = Handler { path: request.uri().path().into(), shared: self.0.clone() };
        Box::pin(async move { Ok(tonic::server::Grpc::new(Raw).streaming(handler, request).await) })
    }
}

struct TestServer {
    address: String,
    seen: Arc<Mutex<Vec<Vec<u8>>>>,
}

async fn serve(opts: Opts, tls: bool) -> TestServer {
    let (dir, service, _) = protos();
    std::fs::write(dir.path().join("r.proto"), REFLECTION).unwrap();
    let shared = Shared {
        pool: protox::compile([service], [dir.path()]).map(|set| DescriptorPool::from_file_descriptor_set(set).unwrap()).unwrap(),
        reflection: DescriptorPool::from_file_descriptor_set(protox::compile([dir.path().join("r.proto")], [dir.path()]).unwrap()).unwrap(),
        broken: opts.broken,
        seen: Default::default(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let mut builder = tonic::transport::Server::builder();
    if tls {
        let identity = tonic::transport::Identity::from_pem(CERT, KEY);
        builder = builder.tls_config(tonic::transport::ServerTlsConfig::new().identity(identity)).unwrap();
    }
    let router = builder
        .add_service(Named::<0>(shared.clone()))
        .add_optional_service(opts.v1.then(|| Named::<1>(shared.clone())))
        .add_optional_service(opts.v1alpha.then(|| Named::<2>(shared.clone())));
    tokio::spawn(router.serve_with_incoming(TcpIncoming::from(listener)));
    TestServer { address, seen: shared.seen }
}

fn request(address: &str, method: &str, message: &str) -> Request {
    let mut r = Request { protocol: Protocol::Grpc, url: address.into(), ..Default::default() };
    r.grpc = Grpc { service: "test.v1.Greeter".into(), method: method.into(), message: message.into(), ..Default::default() };
    r.settings.timeout_ms = 10_000;
    r
}

async fn send(r: &Request) -> Result<GrpcResponse, String> {
    call("run", r, &Vars::new(), None, CancellationToken::new()).await
}

fn parsed(response: &GrpcResponse, i: usize) -> Json {
    serde_json::from_str(&response.messages[i]).unwrap()
}

#[tokio::test]
async fn encodes_by_field_number_and_round_trips_every_shape() {
    let server = serve(BOTH, false).await;
    let ordered = send(&request(&server.address, "Unary", r#"{"zeta":"z","alpha":1}"#)).await.unwrap();
    assert_eq!(server.seen.lock().unwrap()[0], [0x10, 0x01, 0x2a, 0x01, b'z']);
    assert_eq!((ordered.code, ordered.code_name.as_str(), ordered.id.as_str()), (0, "OK", "run"));

    let message = r#"{"big":"9007199254740993","nested":{"name":"n","children":[{"name":"c"}]},
        "tags":[{"label":"a"},{"label":"b"}],"counts":{"x":1},"color":"RED","second":"s","at":"2024-01-02T03:04:05Z",
        "any":{"@type":"type.googleapis.com/common.Tag","label":"in"},"raw":"AP8=","ratio":1.50,"alpha":1e3,
        "huge":18446744073709551615,"free":{"k":[1.0,null]}}"#;
    let reply = send(&request(&server.address, "Unary", message)).await.unwrap();
    let got = parsed(&reply, 0);
    assert_eq!(got["big"], "9007199254740993");
    assert_eq!(got["huge"], "18446744073709551615");
    assert_eq!(got["nested"]["children"][0]["name"], "c");
    assert_eq!(got["tags"][1]["label"], "b");
    assert_eq!((&got["counts"]["x"], &got["color"], &got["second"]), (&json!(1), &json!("RED"), &json!("s")));
    assert_eq!((got["ratio"].as_f64(), got["alpha"].as_i64()), (Some(1.5), Some(1000)));
    assert_eq!(got["any"]["label"], "in");
    assert_eq!(got["at"], "2024-01-02T03:04:05Z");
    assert_eq!(got["raw"], "AP8=");
    // Defaults are shown; unset optional and oneof members are not.
    assert_eq!(got["zeta"], "");
    assert!(got.get("maybe").is_none() && got.get("first").is_none(), "{got}");
}

#[tokio::test]
async fn bad_messages_are_refused_with_the_reason() {
    let server = serve(BOTH, false).await;
    for (method, message, want) in [
        ("Unary", r#"{"nope":1}"#, "nope"),
        ("Unary", r#"{"huge":18446744073709551616}"#, "test.v1.Echo"),
        ("Unary", r#"{"alpha":1.5}"#, "integer"),
        ("Unary", r#"{"first":"a","second":"b"}"#, "oneof"),
        ("Unary", "[{}]", "not an array"),
        ("Unary", "{", "not valid JSON"),
        ("Client", r#"[{},{"alpha":"x"}]"#, "Message 2"),
        ("Nothing", "{}", "Unknown method Nothing"),
    ] {
        let error = send(&request(&server.address, method, message)).await.unwrap_err();
        assert!(error.contains(want), "{message}: {error}");
    }
    assert!(server.seen.lock().unwrap().is_empty());
    let mut r = request(&server.address, "Unary", "{}");
    r.grpc.service = "test.v1.Missing".into();
    assert!(send(&r).await.unwrap_err().contains("test.v1.Missing"));
}

#[tokio::test]
async fn streams_in_both_directions() {
    let server = serve(BOTH, false).await;
    let out = send(&request(&server.address, "Server", r#"{"alpha":7}"#)).await.unwrap();
    assert_eq!(out.messages.len(), 3);
    let out = send(&request(&server.address, "Client", "[{},{},{}]")).await.unwrap();
    assert_eq!(parsed(&out, 0)["alpha"], 3);
    let out = send(&request(&server.address, "Bidi", r#"[{"alpha":1},{"alpha":2}]"#)).await.unwrap();
    assert_eq!((out.messages.len(), parsed(&out, 1)["alpha"].clone()), (2, json!(2)));
    let out = send(&request(&server.address, "Bidi", "")).await.unwrap();
    assert_eq!((out.code, out.messages.len()), (0, 0));
    let out = send(&request(&server.address, "Empty", "")).await.unwrap();
    assert_eq!((out.code, parsed(&out, 0)["alpha"].clone()), (0, json!(0)));
}

#[tokio::test]
async fn statuses_are_responses_and_bad_bytes_are_errors() {
    let server = serve(BOTH, false).await;
    let out = send(&request(&server.address, "Partial", "{}")).await.unwrap();
    assert_eq!((out.code, out.code_name.as_str(), out.message.as_str()), (5, "NOT_FOUND", "ran out"));
    assert_eq!(out.messages.len(), 1);
    let out = send(&request(&server.address, "Deny", "{}")).await.unwrap();
    assert_eq!((out.code, out.code_name.as_str(), out.message.as_str()), (Code::PermissionDenied as i32, "PERMISSION_DENIED", "not you"));
    let error = send(&request(&server.address, "Garbage", "{}")).await.unwrap_err();
    assert!(error.contains("not a valid test.v1.Echo"), "{error}");
    let out = send(&request(&server.address, "Mixed", "{}")).await.unwrap();
    assert_eq!((out.code, out.messages.len()), (0, 3));
    assert!(parsed(&out, 1)["error"].as_str().unwrap().contains("not a valid"));
}

#[tokio::test]
async fn a_large_unary_reply_is_not_cut_off() {
    let server = serve(BOTH, false).await;
    let out = send(&request(&server.address, "Large", "{}")).await.unwrap();
    assert_eq!((out.code, out.messages.len()), (0, 1));
    assert!(out.messages[0].len() > 64 << 20);
}

#[tokio::test]
async fn substitutes_and_sends_metadata_and_auth() {
    let server = serve(BOTH, false).await;
    let vars: Vars = [("host", server.address.as_str()), ("t", "secret"), ("n", "5")].map(|(k, v)| (k.into(), v.into())).into();
    let mut r = request("grpc://{{host}}/", "Unary", r#"{"alpha":{{n}}}"#);
    r.grpc.metadata = vec![KeyValue::new("X-Token", "{{t}}"), KeyValue::new("x-blob-bin", "AP8"), KeyValue::new("x-off", "1")];
    r.grpc.metadata[2].enabled = false;
    r.auth = Auth { mode: AuthMode::Bearer, token: "{{t}}".into(), ..Default::default() };
    let out = call("run", &r, &vars, None, CancellationToken::new()).await.unwrap();
    let header = |k: &str| out.headers.iter().find(|h| h.0 == k).map(|h| h.1.as_str());
    assert_eq!(parsed(&out, 0)["alpha"], 5);
    assert_eq!(header("x-token"), Some("secret"));
    assert_eq!(header("authorization"), Some("Bearer secret"));
    assert_eq!(header("x-blob-bin").map(|v| v.trim_end_matches('=')), Some("AP8"));
    assert_eq!(header("x-off"), None);

    r.auth = Auth { mode: AuthMode::Basic, username: "u".into(), password: "p".into(), ..Default::default() };
    let out = call("run", &r, &vars, None, CancellationToken::new()).await.unwrap();
    assert!(out.headers.contains(&("authorization".into(), "Basic dTpw".into())));
    r.auth = Auth { mode: AuthMode::ApiKey, key: "X-Api-Key".into(), value: "k".into(), ..Default::default() };
    let out = call("run", &r, &vars, None, CancellationToken::new()).await.unwrap();
    assert!(out.headers.contains(&("x-api-key".into(), "k".into())));
    r.grpc.metadata = vec![KeyValue::new("x-blob-bin", "!!")];
    assert!(call("run", &r, &vars, None, CancellationToken::new()).await.unwrap_err().contains("base64"));
}

fn check_schema(services: &[GrpcService]) {
    assert_eq!(services.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["test.v1.Greeter"]);
    let methods = &services[0].methods;
    let names: Vec<_> = methods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Unary", "Server", "Client", "Bidi", "Partial", "Watch", "Deny", "Slow", "Garbage", "Empty", "Large", "Mixed"]);
    let flags: Vec<_> = methods[..4].iter().map(|m| (m.client_streaming, m.server_streaming)).collect();
    assert_eq!(flags, [(false, false), (false, true), (true, false), (true, true)]);
    let sample: Json = serde_json::from_str(&methods[0].sample).unwrap();
    assert_eq!((&sample["color"], &sample["big"], &sample["first"]), (&json!("COLOR_NONE"), &json!("0"), &json!("")));
    assert!(sample.get("second").is_none());
    assert_eq!(sample["counts"], json!({"key": 0}));
    assert_eq!(sample["tags"], json!([{"label": ""}]));
    assert_eq!(sample["nested"], json!({"name": "", "children": [{}]}));
    assert_eq!((&sample["any"], &sample["many"]), (&Json::Null, &json!([])));
    assert_eq!(sample["at"], "1970-01-01T00:00:00Z");
    assert!(methods[2].sample.starts_with('['));
}

#[tokio::test]
async fn describes_by_reflection_and_samples_are_sendable() {
    // v1 alone, then v1alpha alone (the fallback).
    for opts in [Opts { v1alpha: false, ..BOTH }, Opts { v1: false, ..BOTH }] {
        let server = serve(opts, false).await;
        let services = describe(&request(&server.address, "", ""), &Vars::new(), None).await.unwrap();
        check_schema(&services);
        for method in &services[0].methods[..3] {
            send(&request(&server.address, &method.name, &method.sample)).await.unwrap();
        }
    }
}

#[tokio::test]
async fn reflection_failures_are_reported() {
    let server = serve(Opts { broken: true, ..BOTH }, false).await;
    let error = describe(&request(&server.address, "", ""), &Vars::new(), None).await.unwrap_err();
    assert!(error.contains("test.v1.Broken") && error.contains("symbol not found"), "{error}");
    // A broken neighbour does not block calls to a good service.
    send(&request(&server.address, "Unary", "{}")).await.unwrap();

    let server = serve(Opts { v1: false, v1alpha: false, broken: false }, false).await;
    let error = describe(&request(&server.address, "", ""), &Vars::new(), None).await.unwrap_err();
    assert!(error.contains("does not support reflection"), "{error}");
}

#[tokio::test]
async fn proto_files_with_imports() {
    let server = serve(Opts { v1: false, v1alpha: false, broken: false }, false).await;
    let (dir, service, types) = protos();
    // The imported file may also be selected, in either order.
    for paths in [vec![service.clone()], vec![service.clone(), types.clone()], vec![types.clone(), service.clone()]] {
        let mut r = request(&server.address, "Unary", r#"{"tags":[{"label":"q"}]}"#);
        r.grpc.proto_paths = paths;
        check_schema(&describe(&r, &Vars::new(), None).await.unwrap());
        assert_eq!(parsed(&send(&r).await.unwrap(), 0)["tags"][0]["label"], "q");
    }
    let bad = dir.path().join("bad.proto");
    std::fs::write(&bad, "syntax = \"proto3\";\nmessage {").unwrap();
    let mut r = request("localhost:1", "Unary", "{}");
    r.grpc.proto_paths = vec![bad.to_str().unwrap().into()];
    let error = describe(&r, &Vars::new(), None).await.unwrap_err();
    assert!(error.contains("bad.proto"), "{error}");
}

#[tokio::test]
async fn cancel_and_timeout_stop_promptly() {
    let server = serve(BOTH, false).await;
    let token = CancellationToken::new();
    let canceller = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        canceller.cancel();
    });
    let start = Instant::now();
    let mut r = request(&server.address, "Slow", "{}");
    r.settings.timeout_ms = 0;
    assert_eq!(call("run", &r, &Vars::new(), None, token).await.unwrap_err(), "Cancelled");
    r.settings.timeout_ms = 300;
    assert_eq!(send(&r).await.unwrap_err(), "Timed out after 300 ms");
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn tls_is_never_downgraded() {
    let server = serve(BOTH, false).await;
    for url in ["https", "grpcs", "HTTPS"].map(|s| format!("{s}://{}", server.address)) {
        let error = send(&request(&url, "Unary", "{}")).await.unwrap_err();
        assert_eq!(error, format!("{} does not use TLS. Turn TLS off and try again.", server.address));
    }
    let mut r = request(&format!("http://{}", server.address), "Unary", "{}");
    r.grpc.tls = true;
    assert!(send(&r).await.is_err());
    assert!(server.seen.lock().unwrap().is_empty());
    assert!(send(&request("ftp://x", "Unary", "{}")).await.unwrap_err().contains("scheme"));
}

#[tokio::test]
async fn untrusted_certificates_need_verification_off() {
    let server = serve(BOTH, true).await;
    let mut r = request(&format!("https://{}", server.address), "Unary", "{}");
    let error = send(&r).await.unwrap_err();
    assert!(error.contains("certificate"), "{error}");
    r.settings.verify_tls = false;
    assert_eq!(send(&r).await.unwrap().code, 0);
}

#[tokio::test]
async fn an_open_stream_keeps_its_messages_when_it_is_stopped() {
    let server = serve(BOTH, false).await;
    let mut r = request(&server.address, "Watch", r#"{"alpha": 1}"#);
    r.settings.timeout_ms = 500;
    let late = send(&r).await.unwrap();
    assert_eq!((late.messages.len(), late.code_name.as_str()), (2, "DEADLINE_EXCEEDED"));
    r.settings.timeout_ms = 0;
    let token = CancellationToken::new();
    let canceller = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        canceller.cancel();
    });
    let stopped = call("run", &r, &Vars::new(), None, token).await.unwrap();
    assert_eq!((stopped.messages.len(), stopped.code_name.as_str()), (2, "CANCELLED"));
}
