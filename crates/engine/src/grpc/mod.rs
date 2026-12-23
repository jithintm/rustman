//! Descriptor-driven gRPC: schemas come from .proto files or server reflection.
pub(crate) mod json;
pub(crate) mod schema;
mod transport;

use std::{future::Future, time::Duration, time::Instant};

use prost::bytes::Bytes;
use prost_reflect::{DynamicMessage, MethodDescriptor, ServiceDescriptor};
use tokio_util::sync::CancellationToken;
use tonic::{Code, Status};

use crate::model::*;
use transport::{Client, chain, pairs};

/// Replies are collected in memory, so an endless stream has to stop somewhere.
const MAX_REPLY_BYTES: usize = 64 << 20;

/// Services from reflection, or from `req.grpc.proto_paths` when that is not empty.
pub async fn describe(req: &Request, vars: &Vars, identity: Option<Vec<u8>>) -> Result<Vec<GrpcService>, String> {
    // Nothing can cancel this, so "no timeout" still ends.
    let limit = if req.settings.timeout_ms == 0 { 30_000 } else { req.settings.timeout_ms };
    timed(limit, async {
        let pool = match proto_paths(req, vars) {
            paths if paths.is_empty() => schema::reflect(&mut Client::connect(req, vars, identity).await?, None).await?,
            paths => schema::compile(paths).await?,
        };
        let mut services: Vec<_> = pool.services().filter(|s| !schema::is_reflection(s.full_name())).map(|s| service(&s)).collect();
        services.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(services)
    })
    .await
}

pub async fn call(id: &str, req: &Request, vars: &Vars, identity: Option<Vec<u8>>, cancel: CancellationToken) -> Result<GrpcResponse, String> {
    let start = Instant::now();
    let mut out = GrpcResponse { id: id.into(), code_name: code_name(Code::Ok).into(), ..Default::default() };
    let mut answered = false;
    let ms = req.settings.timeout_ms;
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(("Cancelled".to_string(), Status::cancelled("You stopped the call"))),
        result = timed(ms, async { Ok(run(req, vars, identity, &mut out, &mut answered).await) }) => match result {
            Ok(done) => Ok(done),
            Err(late) => Err((late.clone(), Status::deadline_exceeded(late))),
        },
    };
    match result {
        Ok(done) => done?,
        // What arrived before the end is worth keeping.
        Err((_, status)) if answered => fail(&mut out, &status),
        Err((message, _)) => return Err(message),
    }
    out.total_ms = start.elapsed().as_millis() as u64;
    Ok(out)
}

async fn timed<T>(ms: u64, work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    if ms == 0 {
        return work.await;
    }
    tokio::time::timeout(Duration::from_millis(ms), work).await.unwrap_or_else(|_| Err(format!("Timed out after {ms} ms")))
}

fn proto_paths(req: &Request, vars: &Vars) -> Vec<String> {
    req.grpc.proto_paths.iter().map(|p| substitute(p, vars).trim().to_string()).filter(|p| !p.is_empty()).collect()
}

fn service(s: &ServiceDescriptor) -> GrpcService {
    let methods = s.methods().map(|m| GrpcMethod {
        name: m.name().into(),
        input_type: m.input().full_name().into(),
        output_type: m.output().full_name().into(),
        client_streaming: m.is_client_streaming(),
        server_streaming: m.is_server_streaming(),
        sample: json::sample(&m.input(), m.is_client_streaming()),
    });
    GrpcService { name: s.full_name().into(), methods: methods.collect() }
}

async fn run(req: &Request, vars: &Vars, identity: Option<Vec<u8>>, out: &mut GrpcResponse, answered: &mut bool) -> Result<(), String> {
    let (service, method) = (req.grpc.service.trim(), req.grpc.method.trim());
    if service.is_empty() || method.is_empty() {
        return Err("Choose a service and a method".into());
    }
    let text = substitute(&req.grpc.message, vars);
    let paths = proto_paths(req, vars);

    // With local files, mistakes in the request are reported before touching the network.
    let (mut client, method, messages) = if paths.is_empty() {
        let mut client = Client::connect(req, vars, identity).await?;
        let pool = schema::reflect(&mut client, Some(service)).await?;
        let method = find(&pool, service, method)?;
        let messages = json::encode(&method, &text)?;
        (client, method, messages)
    } else {
        let method = find(&schema::compile(paths).await?, service, method)?;
        let messages = json::encode(&method, &text)?;
        (Client::connect(req, vars, identity).await?, method, messages)
    };

    let path = format!("/{service}/{}", method.name());
    match client.stream(&path, tokio_stream::iter(messages)).await? {
        Err(status) if std::error::Error::source(&status).is_some() => {
            return Err(format!("The call failed: {}", chain(&status)));
        }
        Err(status) => fail(out, &status),
        Ok(response) => {
            out.headers = pairs(response.metadata());
            *answered = true;
            receive(out, &method, response.into_inner()).await?;
        }
    }
    Ok(())
}

fn find(pool: &prost_reflect::DescriptorPool, service: &str, method: &str) -> Result<MethodDescriptor, String> {
    let s = pool.get_service_by_name(service).ok_or_else(|| {
        let known: Vec<_> = pool.services().map(|s| s.full_name().to_string()).collect();
        format!("Unknown service {service}. Known services: {}", known.join(", "))
    })?;
    s.methods().find(|m| m.name() == method).ok_or_else(|| {
        let known: Vec<_> = s.methods().map(|m| m.name().to_string()).collect();
        format!("Unknown method {method} in {service}. Known methods: {}", known.join(", "))
    })
}

async fn receive(out: &mut GrpcResponse, method: &MethodDescriptor, mut stream: tonic::Streaming<Bytes>) -> Result<(), String> {
    let mut size = 0;
    loop {
        match stream.message().await {
            Ok(Some(bytes)) => {
                if method.is_server_streaming() && size > MAX_REPLY_BYTES {
                    fail(out, &Status::resource_exhausted("Yonder stopped reading after 64 MB of replies"));
                    return Ok(());
                }
                size += bytes.len().max(64);
                let output = method.output();
                out.messages.push(match DynamicMessage::decode(output.clone(), bytes.clone()) {
                    Ok(message) => json::show(&message, &bytes),
                    Err(e) => {
                        let error = format!("The server sent a reply that is not a valid {}: {e}", output.full_name());
                        // With nothing to keep, this is simply a failed call.
                        if out.messages.is_empty() {
                            return Err(error);
                        }
                        json::unreadable(&error, &bytes)
                    }
                });
            }
            Ok(None) => break,
            Err(status) => {
                fail(out, &status);
                return Ok(());
            }
        }
    }
    if let Some(trailers) = stream.trailers().await.map_err(|s| format!("The call failed: {}", chain(&s)))? {
        out.trailers = pairs(&trailers);
    }
    if out.messages.is_empty() && !method.is_server_streaming() {
        return Err("The server reported success but sent no reply message".into());
    }
    Ok(())
}

fn fail(out: &mut GrpcResponse, status: &Status) {
    out.code = status.code() as i32;
    out.code_name = code_name(status.code()).into();
    out.message = match std::error::Error::source(status) {
        Some(_) => chain(status),
        None => status.message().into(),
    };
    out.trailers = pairs(status.metadata());
}

fn code_name(code: Code) -> &'static str {
    const NAMES: [&str; 17] = [
        "OK", "CANCELLED", "UNKNOWN", "INVALID_ARGUMENT", "DEADLINE_EXCEEDED", "NOT_FOUND", "ALREADY_EXISTS",
        "PERMISSION_DENIED", "RESOURCE_EXHAUSTED", "FAILED_PRECONDITION", "ABORTED", "OUT_OF_RANGE", "UNIMPLEMENTED",
        "INTERNAL", "UNAVAILABLE", "DATA_LOSS", "UNAUTHENTICATED",
    ];
    NAMES.get(code as usize).copied().unwrap_or("UNKNOWN")
}
