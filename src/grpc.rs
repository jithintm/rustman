use std::sync::mpsc;
use crate::model::{GrpcMethodInfo, GrpcServiceInfo};

pub struct GrpcResponse {
    pub body: String,
    pub duration_ms: u128,
}

pub struct GrpcClient {
    runtime: tokio::runtime::Runtime,
}

impl Default for GrpcClient {
    fn default() -> Self {
        Self {
            runtime: tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime"),
        }
    }
}

impl GrpcClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reflect(
        &self,
        addr: String,
        tx: mpsc::Sender<Result<Vec<GrpcServiceInfo>, String>>,
    ) {
        self.runtime.spawn(async move {
            let result = async_reflect(addr).await;
            let _ = tx.send(result);
        });
    }

    pub fn import_proto(
        &self,
        proto_text: String,
        tx: mpsc::Sender<Result<Vec<GrpcServiceInfo>, String>>,
    ) {
        let result = parse_proto_text(&proto_text);
        let _ = tx.send(result);
    }

    pub fn call(
        &self,
        addr: String,
        service: String,
        method: String,
        message_json: String,
        tx: mpsc::Sender<Result<GrpcResponse, String>>,
    ) {
        self.runtime.spawn(async move {
            let result = async_call(addr, service, method, message_json).await;
            let _ = tx.send(result);
        });
    }
}

// ── Embedded reflection proto types ─────────────────────────────────────────

mod pb {
    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ServerReflectionRequest {
        #[prost(string, tag = "1")]
        pub host: ::prost::alloc::string::String,
        #[prost(oneof = "server_reflection_request::MessageRequest", tags = "3, 4, 6, 7")]
        pub message_request: ::core::option::Option<server_reflection_request::MessageRequest>,
    }

    pub mod server_reflection_request {
        #[derive(Clone, PartialEq, ::prost::Oneof)]
        pub enum MessageRequest {
            #[prost(string, tag = "3")]
            FileByFilename(::prost::alloc::string::String),
            #[prost(string, tag = "4")]
            FileContainingSymbol(::prost::alloc::string::String),
            #[prost(string, tag = "6")]
            AllExtensionNumbersOfType(::prost::alloc::string::String),
            #[prost(string, tag = "7")]
            ListServices(::prost::alloc::string::String),
        }
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ServerReflectionResponse {
        #[prost(string, tag = "1")]
        pub valid_host: ::prost::alloc::string::String,
        #[prost(message, optional, tag = "2")]
        pub original_request: ::core::option::Option<ServerReflectionRequest>,
        #[prost(oneof = "server_reflection_response::MessageResponse", tags = "4, 6, 7")]
        pub message_response: ::core::option::Option<server_reflection_response::MessageResponse>,
    }

    pub mod server_reflection_response {
        #[derive(Clone, PartialEq, ::prost::Oneof)]
        pub enum MessageResponse {
            #[prost(message, tag = "4")]
            FileDescriptorResponse(super::FileDescriptorResponse),
            #[prost(message, tag = "6")]
            ListServicesResponse(super::ListServiceResponse),
            #[prost(message, tag = "7")]
            ErrorResponse(super::ErrorResponse),
        }
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct FileDescriptorResponse {
        #[prost(bytes = "vec", repeated, tag = "1")]
        pub file_descriptor_proto: ::prost::alloc::vec::Vec<::prost::alloc::vec::Vec<u8>>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ListServiceResponse {
        #[prost(message, repeated, tag = "1")]
        pub service: ::prost::alloc::vec::Vec<ServiceResponse>,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ServiceResponse {
        #[prost(string, tag = "1")]
        pub name: ::prost::alloc::string::String,
    }

    #[derive(Clone, PartialEq, ::prost::Message)]
    pub struct ErrorResponse {
        #[prost(int32, tag = "1")]
        pub error_code: i32,
        #[prost(string, tag = "2")]
        pub error_message: ::prost::alloc::string::String,
    }
}

// ── gRPC reflection ──────────────────────────────────────────────────────────

async fn async_reflect(addr: String) -> Result<Vec<GrpcServiceInfo>, String> {
    let endpoint = addr_to_endpoint(&addr)?;
    let channel = endpoint.connect().await.map_err(|e| e.to_string())?;

    let service_names = list_services(channel.clone()).await?;
    let mut services = vec![];

    for svc_name in &service_names {
        if svc_name.contains("ServerReflection") { continue; }
        match get_service_info(channel.clone(), svc_name).await {
            Ok(info) => services.push(info),
            Err(_) => {}
        }
    }

    Ok(services)
}

async fn list_services(channel: tonic::transport::Channel) -> Result<Vec<String>, String> {
    use tonic::client::Grpc;
    use tonic::codec::ProstCodec;
    use pb::server_reflection_request::MessageRequest;

    let mut grpc = Grpc::new(channel);
    grpc.ready().await.map_err(|e| e.to_string())?;

    let req_msg = pb::ServerReflectionRequest {
        host: String::new(),
        message_request: Some(MessageRequest::ListServices(String::new())),
    };

    let codec: ProstCodec<pb::ServerReflectionRequest, pb::ServerReflectionResponse> =
        ProstCodec::default();

    let path = tonic::codegen::http::uri::PathAndQuery::from_static(
        "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo",
    );

    let stream = tokio_stream::iter(vec![req_msg]);
    let request = tonic::Request::new(stream);
    let mut resp_stream = grpc
        .streaming(request, path, codec)
        .await
        .map_err(|e| e.to_string())?
        .into_inner();

    let mut names = vec![];
    while let Some(resp) = resp_stream.message().await.map_err(|e| e.to_string())? {
        use pb::server_reflection_response::MessageResponse;
        if let Some(MessageResponse::ListServicesResponse(svc_resp)) = resp.message_response {
            for s in svc_resp.service {
                if !s.name.is_empty() {
                    names.push(s.name);
                }
            }
        }
    }

    Ok(names)
}

async fn get_service_info(
    channel: tonic::transport::Channel,
    service_name: &str,
) -> Result<GrpcServiceInfo, String> {
    use tonic::client::Grpc;
    use tonic::codec::ProstCodec;
    use pb::server_reflection_request::MessageRequest;
    use prost::Message;

    let mut grpc = Grpc::new(channel);
    grpc.ready().await.map_err(|e| e.to_string())?;

    let req_msg = pb::ServerReflectionRequest {
        host: String::new(),
        message_request: Some(MessageRequest::FileContainingSymbol(service_name.to_string())),
    };

    let codec: ProstCodec<pb::ServerReflectionRequest, pb::ServerReflectionResponse> =
        ProstCodec::default();

    let path = tonic::codegen::http::uri::PathAndQuery::from_static(
        "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo",
    );

    let stream = tokio_stream::iter(vec![req_msg]);
    let request = tonic::Request::new(stream);
    let mut resp_stream = grpc
        .streaming(request, path, codec)
        .await
        .map_err(|e| e.to_string())?
        .into_inner();

    while let Some(resp) = resp_stream.message().await.map_err(|e| e.to_string())? {
        use pb::server_reflection_response::MessageResponse;
        if let Some(MessageResponse::FileDescriptorResponse(fd_resp)) = resp.message_response {
            for fd_bytes in fd_resp.file_descriptor_proto {
                if let Ok(fd) = prost_types::FileDescriptorProto::decode(fd_bytes.as_slice()) {
                    let pkg = fd.package().to_string();
                    for svc in &fd.service {
                        let full_name = if pkg.is_empty() {
                            svc.name().to_string()
                        } else {
                            format!("{}.{}", pkg, svc.name())
                        };
                        if full_name != service_name && svc.name() != service_name.rsplit('.').next().unwrap_or("") {
                            continue;
                        }
                        let methods = svc
                            .method
                            .iter()
                            .map(|m| {
                                let input = m.input_type().trim_start_matches('.').to_string();
                                let output = m.output_type().trim_start_matches('.').to_string();
                                let sample = generate_sample_json(&input, &fd);
                                GrpcMethodInfo {
                                    name: m.name().to_string(),
                                    input_type: input,
                                    output_type: output,
                                    sample_json: sample,
                                }
                            })
                            .collect();
                        return Ok(GrpcServiceInfo { name: full_name, methods });
                    }
                }
            }
        }
    }

    Err(format!("No descriptor found for {service_name}"))
}

fn generate_sample_json(type_name: &str, fd: &prost_types::FileDescriptorProto) -> String {
    let short = type_name.split('.').last().unwrap_or(type_name);
    let pkg = fd.package();
    let candidates = [short, type_name.trim_start_matches(&format!("{pkg}."))]
        .iter()
        .flat_map(|n| fd.message_type.iter().filter(|m| m.name() == *n))
        .next();

    let Some(msg) = candidates else {
        return "{}".to_string();
    };

    let mut fields = serde_json::Map::new();
    for field in &msg.field {
        use prost_types::field_descriptor_proto::{Label, Type};
        let val = match field.r#type() {
            Type::String => serde_json::Value::String(String::new()),
            Type::Bool => serde_json::Value::Bool(false),
            Type::Double | Type::Float => {
                serde_json::Value::Number(serde_json::Number::from_f64(0.0).unwrap())
            }
            Type::Message => serde_json::Value::Object(serde_json::Map::new()),
            Type::Bytes => serde_json::Value::String(String::new()),
            _ => serde_json::Value::Number(0.into()),
        };
        let entry = if field.label() == Label::Repeated {
            serde_json::Value::Array(vec![val])
        } else {
            val
        };
        fields.insert(field.name().to_string(), entry);
    }

    serde_json::to_string_pretty(&serde_json::Value::Object(fields)).unwrap_or_else(|_| "{}".to_string())
}

// ── Proto text file parsing ──────────────────────────────────────────────────

fn parse_proto_text(proto: &str) -> Result<Vec<GrpcServiceInfo>, String> {
    let mut services: Vec<GrpcServiceInfo> = vec![];
    let mut package = String::new();

    // Collect messages: name → fields (name, type, field_num)
    let mut messages: Vec<(String, Vec<(String, String)>)> = vec![];

    let mut lines = proto.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();

        if trimmed.starts_with("package ") {
            package = trimmed
                .trim_start_matches("package ")
                .trim_end_matches(';')
                .trim()
                .to_string();
            continue;
        }

        if trimmed.starts_with("service ") {
            let svc_name = trimmed
                .trim_start_matches("service ")
                .split('{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            let full_name = if package.is_empty() {
                svc_name.clone()
            } else {
                format!("{package}.{svc_name}")
            };
            let mut methods = vec![];

            for inner in lines.by_ref() {
                let t = inner.trim();
                if t == "}" { break; }
                if t.starts_with("rpc ") {
                    if let Some(m) = parse_rpc_line(t, &package) {
                        methods.push(m);
                    }
                }
            }

            services.push(GrpcServiceInfo { name: full_name, methods });
            continue;
        }

        if trimmed.starts_with("message ") {
            let msg_name = trimmed
                .trim_start_matches("message ")
                .split('{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            let mut fields = vec![];
            let mut depth = 1i32;

            for inner in lines.by_ref() {
                let t = inner.trim();
                if t.contains('{') { depth += 1; }
                if t.contains('}') {
                    depth -= 1;
                    if depth == 0 { break; }
                }
                // Simple field parse: "type name = num;"
                if depth == 1 {
                    let parts: Vec<&str> = t.split_whitespace().collect();
                    if parts.len() >= 3 {
                        let ftype = parts[0].to_string();
                        let fname = parts[1].to_string();
                        if !fname.starts_with('{') && !ftype.starts_with("//") {
                            fields.push((fname, ftype));
                        }
                    }
                }
            }

            messages.push((msg_name, fields));
        }
    }

    // Fill in sample JSON for each method using the parsed messages
    for svc in &mut services {
        for method in &mut svc.methods {
            let short_input = method.input_type.split('.').last().unwrap_or(&method.input_type);
            if let Some((_, fields)) = messages.iter().find(|(n, _)| n == short_input) {
                let mut map = serde_json::Map::new();
                for (fname, ftype) in fields {
                    let val = proto_type_to_sample_json(ftype);
                    map.insert(fname.clone(), val);
                }
                method.sample_json = serde_json::to_string_pretty(&serde_json::Value::Object(map))
                    .unwrap_or_else(|_| "{}".to_string());
            }
        }
    }

    if services.is_empty() {
        return Err("No services found in proto file. Make sure it contains 'service { rpc ... }' definitions.".to_string());
    }

    Ok(services)
}

fn parse_rpc_line(line: &str, package: &str) -> Option<GrpcMethodInfo> {
    // "rpc MethodName (InputType) returns (OutputType);"
    let rest = line.trim_start_matches("rpc ").trim();
    let (method_name, rest) = rest.split_once('(')?;
    let method_name = method_name.trim().to_string();
    let (input_part, rest) = rest.split_once(')')?;
    let input_type = qualify(input_part.trim(), package);
    let after_returns = rest
        .trim()
        .trim_start_matches("returns")
        .trim()
        .trim_start_matches('(');
    let output_type = qualify(
        after_returns.split(')').next().unwrap_or("").trim(),
        package,
    );
    Some(GrpcMethodInfo {
        name: method_name,
        input_type,
        output_type,
        sample_json: "{}".to_string(),
    })
}

fn qualify(type_name: &str, package: &str) -> String {
    if type_name.contains('.') || package.is_empty() {
        type_name.to_string()
    } else {
        format!("{package}.{type_name}")
    }
}

fn proto_type_to_sample_json(t: &str) -> serde_json::Value {
    match t {
        "string" => serde_json::Value::String(String::new()),
        "bool" => serde_json::Value::Bool(false),
        "float" | "double" => serde_json::Value::Number(serde_json::Number::from_f64(0.0).unwrap()),
        "bytes" => serde_json::Value::String(String::new()),
        "repeated" => serde_json::Value::Array(vec![]),
        t if t.starts_with("int") || t.starts_with("uint") || t.starts_with("sint")
            || t.starts_with("fixed") || t.starts_with("sfixed") =>
        {
            serde_json::Value::Number(0.into())
        }
        _ => serde_json::Value::Object(serde_json::Map::new()),
    }
}

// ── gRPC call ────────────────────────────────────────────────────────────────

async fn async_call(
    addr: String,
    service: String,
    method_name: String,
    message_json: String,
) -> Result<GrpcResponse, String> {
    let start = std::time::Instant::now();
    let endpoint = addr_to_endpoint(&addr)?;
    let channel = endpoint.connect().await.map_err(|e| e.to_string())?;

    // Encode the JSON as a simple raw protobuf message (best-effort).
    // For now we send empty bytes and return the JSON as a transcoding attempt.
    let json_val: serde_json::Value =
        serde_json::from_str(&message_json).map_err(|e| format!("Invalid JSON: {e}"))?;
    let proto_bytes = encode_json_to_proto(&json_val);

    let path_str = format!("/{}/{method_name}", service);
    let path = path_str
        .parse::<tonic::codegen::http::uri::PathAndQuery>()
        .map_err(|e| e.to_string())?;

    // Use a raw bytes codec
    let codec = RawBytesCodec;
    let mut grpc = tonic::client::Grpc::new(channel);
    grpc.ready().await.map_err(|e| e.to_string())?;
    let request = tonic::Request::new(proto_bytes);
    let resp = grpc
        .unary(request, path, codec)
        .await
        .map_err(|e| e.to_string())?
        .into_inner();

    let body = decode_proto_to_json(&resp);
    let duration_ms = start.elapsed().as_millis();
    Ok(GrpcResponse { body, duration_ms })
}

fn addr_to_endpoint(addr: &str) -> Result<tonic::transport::Endpoint, String> {
    let uri = if addr.starts_with("http://") || addr.starts_with("https://") {
        addr.to_string()
    } else {
        format!("http://{addr}")
    };
    tonic::transport::Endpoint::from_shared(uri).map_err(|e| e.to_string())
}

// ── Simple protobuf encoder/decoder for basic field types ────────────────────

fn encode_json_to_proto(val: &serde_json::Value) -> Vec<u8> {
    let mut buf = vec![];
    if let Some(obj) = val.as_object() {
        // We don't have a schema so we'll encode fields by order with auto field numbers.
        // This works when the server uses matching field order (not spec-compliant in general).
        for (idx, (_, v)) in obj.iter().enumerate() {
            let field_num = (idx + 1) as u32;
            encode_json_field(&mut buf, field_num, v);
        }
    }
    buf
}

fn encode_json_field(buf: &mut Vec<u8>, field_num: u32, val: &serde_json::Value) {
    match val {
        serde_json::Value::String(s) => {
            write_varint(buf, ((field_num << 3) | 2) as u64);
            write_varint(buf, s.len() as u64);
            buf.extend_from_slice(s.as_bytes());
        }
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                write_varint(buf, (field_num << 3) as u64);
                write_varint(buf, i as u64);
            }
        }
        serde_json::Value::Bool(b) => {
            write_varint(buf, (field_num << 3) as u64);
            write_varint(buf, if *b { 1 } else { 0 });
        }
        serde_json::Value::Object(_) => {
            let nested = encode_json_to_proto(val);
            write_varint(buf, ((field_num << 3) | 2) as u64);
            write_varint(buf, nested.len() as u64);
            buf.extend_from_slice(&nested);
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                encode_json_field(buf, field_num, item);
            }
        }
        serde_json::Value::Null => {}
    }
}

fn write_varint(buf: &mut Vec<u8>, mut val: u64) {
    loop {
        let byte = (val & 0x7f) as u8;
        val >>= 7;
        if val == 0 {
            buf.push(byte);
            break;
        }
        buf.push(byte | 0x80);
    }
}

fn decode_proto_to_json(bytes: &[u8]) -> String {
    // Best-effort decode: treat all length-delimited fields as strings
    let mut fields = serde_json::Map::new();
    let mut pos = 0usize;

    while pos < bytes.len() {
        let Some((tag, n)) = read_varint(bytes, pos) else { break };
        pos += n;
        let field_num = tag >> 3;
        let wire_type = tag & 0x7;

        match wire_type {
            0 => {
                // varint
                if let Some((val, n)) = read_varint(bytes, pos) {
                    pos += n;
                    fields.insert(field_num.to_string(), serde_json::Value::Number(val.into()));
                } else { break; }
            }
            1 => {
                // 64-bit
                if pos + 8 <= bytes.len() {
                    let val = u64::from_le_bytes(bytes[pos..pos+8].try_into().unwrap());
                    fields.insert(field_num.to_string(), serde_json::Value::Number(val.into()));
                    pos += 8;
                } else { break; }
            }
            2 => {
                // length-delimited
                let Some((len, n)) = read_varint(bytes, pos) else { break };
                pos += n;
                let len = len as usize;
                if pos + len > bytes.len() { break; }
                let data = &bytes[pos..pos+len];
                pos += len;
                match std::str::from_utf8(data) {
                    Ok(s) => { fields.insert(field_num.to_string(), serde_json::Value::String(s.to_string())); }
                    Err(_) => {
                        // Try to decode as a nested message
                        let nested = decode_proto_to_json(data);
                        if nested != "{}" {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&nested) {
                                fields.insert(field_num.to_string(), v);
                            }
                        }
                    }
                }
            }
            5 => {
                // 32-bit
                if pos + 4 <= bytes.len() {
                    let val = u32::from_le_bytes(bytes[pos..pos+4].try_into().unwrap());
                    fields.insert(field_num.to_string(), serde_json::Value::Number(val.into()));
                    pos += 4;
                } else { break; }
            }
            _ => break,
        }
    }

    serde_json::to_string_pretty(&serde_json::Value::Object(fields))
        .unwrap_or_else(|_| "{}".to_string())
}

fn read_varint(bytes: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut val = 0u64;
    let mut shift = 0u32;
    let start = pos;
    loop {
        if pos >= bytes.len() { return None; }
        let byte = bytes[pos] as u64;
        pos += 1;
        val |= (byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 { break; }
        if shift >= 64 { return None; }
    }
    Some((val, pos - start))
}

// ── Raw bytes codec for unary gRPC calls ────────────────────────────────────

struct RawBytesCodec;

impl tonic::codec::Codec for RawBytesCodec {
    type Encode = Vec<u8>;
    type Decode = Vec<u8>;
    type Encoder = RawEncoder;
    type Decoder = RawDecoder;

    fn encoder(&mut self) -> Self::Encoder { RawEncoder }
    fn decoder(&mut self) -> Self::Decoder { RawDecoder }
}

struct RawEncoder;

impl tonic::codec::Encoder for RawEncoder {
    type Item = Vec<u8>;
    type Error = tonic::Status;

    fn encode(
        &mut self,
        item: Self::Item,
        dst: &mut tonic::codec::EncodeBuf<'_>,
    ) -> Result<(), Self::Error> {
        use prost::bytes::BufMut;
        dst.put_slice(&item);
        Ok(())
    }
}

struct RawDecoder;

impl tonic::codec::Decoder for RawDecoder {
    type Item = Vec<u8>;
    type Error = tonic::Status;

    fn decode(
        &mut self,
        src: &mut tonic::codec::DecodeBuf<'_>,
    ) -> Result<Option<Self::Item>, Self::Error> {
        use prost::bytes::Buf;
        let len = src.remaining();
        if len == 0 { return Ok(None); }
        let mut buf = vec![0u8; len];
        src.copy_to_slice(&mut buf);
        Ok(Some(buf))
    }
}
