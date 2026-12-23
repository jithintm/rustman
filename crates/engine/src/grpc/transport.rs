//! Address, TLS, metadata and a codec that passes encoded bytes straight through.
use std::error::Error;

use base64::{Engine, alphabet, engine};
use prost::bytes::{Buf, BufMut, Bytes};
use tokio_stream::Stream;
use tonic::codec::{Codec, CompressionEncoding, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::metadata::{AsciiMetadataKey, BinaryMetadataKey, KeyAndValueRef, MetadataMap, MetadataValue};
use tonic::transport::{Channel, ClientTlsConfig, Endpoint};
use tonic::{Response, Status, Streaming};

use crate::model::*;

const MAX_MESSAGE: usize = 64 << 20;
/// A server that is up answers well within this. Long calls have the timeout in the request settings.
const CONNECT: std::time::Duration = std::time::Duration::from_secs(10);

pub struct Client {
    grpc: tonic::client::Grpc<Channel>,
    metadata: MetadataMap,
}

impl Client {
    pub async fn connect(req: &Request, vars: &Vars, identity: Option<Vec<u8>>) -> Result<Client, String> {
        let metadata = metadata(req, vars)?;
        let (uri, tls, host) = target(req, vars)?;
        let mut endpoint = Endpoint::from_shared(uri.clone())
            .and_then(|e| e.user_agent("yonder"))
            .map_err(|e| format!("Invalid address {uri}: {}", chain(&e)))?;
        if tls {
            let mut config = ClientTlsConfig::new();
            // The URI keeps the brackets of an IPv6 literal, which is not a valid TLS name.
            if let Some(ip) = host.strip_prefix('[').and_then(|h| h.split_once(']')) {
                config = config.domain_name(ip.0);
            }
            if let Some(pem) = identity {
                config = config.identity(tonic::transport::Identity::from_pem(&pem, &pem));
            }
            endpoint = if req.settings.verify_tls {
                endpoint.tls_config(config.with_native_roots()).map_err(|e| format!("Cannot set up TLS: {}", chain(&e)))?
            } else {
                insecure(endpoint, config)?
            };
        }
        let connected = tokio::time::timeout(CONNECT, endpoint.connect()).await.map_err(|_| format!("{host} did not answer within {} seconds. Check the address, and that the server is running.", CONNECT.as_secs()))?;
        let channel = connected.map_err(|e| match chain(&e) {
            // The reply to the TLS greeting was not TLS.
            why if why.contains("InvalidContentType") => format!("{host} does not use TLS. Turn TLS off and try again."),
            why => format!("Cannot connect to {uri}: {why}"),
        })?;
        let grpc = tonic::client::Grpc::new(channel)
            .max_decoding_message_size(MAX_MESSAGE)
            .accept_compressed(CompressionEncoding::Gzip);
        Ok(Client { grpc, metadata })
    }

    /// Every call kind is a stream on the wire. The outer error is local, the inner one is a status.
    pub async fn stream(
        &mut self,
        path: &str,
        messages: impl Stream<Item = Vec<u8>> + Send + 'static,
    ) -> Result<Result<Response<Streaming<Bytes>>, Status>, String> {
        self.grpc.ready().await.map_err(|e| format!("The connection failed: {}", chain(&e)))?;
        let path = path.parse().map_err(|e| format!("Invalid method path {path}: {e}"))?;
        let mut request = tonic::Request::new(messages);
        *request.metadata_mut() = self.metadata.clone();
        Ok(self.grpc.streaming(request, path, Raw).await)
    }
}

/// (URI for tonic, TLS, host:port). tonic picks TLS from the scheme, so TLS always means https.
fn target(req: &Request, vars: &Vars) -> Result<(String, bool, String), String> {
    let url = substitute(&req.url, vars);
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let tls = match scheme.to_ascii_lowercase().as_str() {
        "https" | "grpcs" => true,
        "http" | "grpc" | "" => req.grpc.tls,
        other => return Err(format!("Unsupported address scheme {other}://. Use grpc://, grpcs://, http:// or https://")),
    };
    let host = rest.trim_end_matches('/');
    if host.is_empty() {
        return Err("Enter the server address, for example localhost:50051".into());
    }
    if host.contains("{{") {
        return Err(format!("The address has an unknown variable: {host}"));
    }
    if host.contains(['/', '?', '#']) {
        return Err(format!("A gRPC address is host:port without a path, not {host}"));
    }
    Ok((format!("{}://{host}", if tls { "https" } else { "http" }), tls, host.into()))
}

fn insecure(endpoint: Endpoint, config: ClientTlsConfig) -> Result<Endpoint, String> {
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::crypto::{WebPkiSupportedAlgorithms, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, SignatureScheme};

    /// Accepts any certificate, but still checks that the peer holds its key.
    #[derive(Debug)]
    struct AnyCert(WebPkiSupportedAlgorithms);
    impl ServerCertVerifier for AnyCert {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls12_signature(message, cert, dss, &self.0)
        }
        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls13_signature(message, cert, dss, &self.0)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.supported_schemes()
        }
    }

    let verifier = AnyCert(aws_lc_rs::default_provider().signature_verification_algorithms);
    endpoint
        .tls_config_with_verifier(config, std::sync::Arc::new(verifier))
        .map_err(|e| format!("Cannot set up TLS: {}", chain(&e)))
}

/// Explicit metadata wins over the auth tab.
fn metadata(req: &Request, vars: &Vars) -> Result<MetadataMap, String> {
    let mut map = MetadataMap::new();
    for kv in req.grpc.metadata.iter().filter(|kv| kv.enabled) {
        add(&mut map, &substitute(&kv.key, vars), &substitute(&kv.value, vars))?;
    }
    let auth = &req.auth;
    let sub = |s: &str| substitute(s, vars);
    let (key, value) = match auth.mode {
        AuthMode::Inherit | AuthMode::None => return Ok(map),
        AuthMode::Bearer => ("authorization".into(), format!("Bearer {}", sub(&auth.token))),
        AuthMode::Basic => {
            let pair = format!("{}:{}", sub(&auth.username), sub(&auth.password));
            ("authorization".into(), format!("Basic {}", engine::general_purpose::STANDARD.encode(pair)))
        }
        AuthMode::ApiKey if auth.place == KeyPlace::Header => (sub(&auth.key), sub(&auth.value)),
        AuthMode::ApiKey => return Err("gRPC has no query string. Send the API key as a header".into()),
        AuthMode::Oauth2 => return Err("The OAuth token was not fetched".into()),
    };
    if !map.contains_key(key.trim().to_ascii_lowercase().as_str()) {
        add(&mut map, &key, &value)?;
    }
    Ok(map)
}

fn add(map: &mut MetadataMap, key: &str, value: &str) -> Result<(), String> {
    let key = key.trim().to_ascii_lowercase();
    if key.is_empty() {
        return Ok(());
    }
    let bad_key = |_| format!("Invalid metadata key: {key}");
    if key.ends_with("-bin") {
        let config = engine::GeneralPurposeConfig::new().with_decode_padding_mode(engine::DecodePaddingMode::Indifferent);
        let bytes = engine::GeneralPurpose::new(&alphabet::STANDARD, config)
            .decode(value.trim())
            .map_err(|e| format!("Metadata {key} must be base64: {e}"))?;
        map.append_bin(BinaryMetadataKey::from_bytes(key.as_bytes()).map_err(bad_key)?, MetadataValue::from_bytes(&bytes));
    } else {
        let value = value.parse().map_err(|_| format!("Metadata {key} has characters that cannot be sent"))?;
        map.append(AsciiMetadataKey::from_bytes(key.as_bytes()).map_err(bad_key)?, value);
    }
    Ok(())
}

/// Binary values stay base64, as on the wire.
pub fn pairs(map: &MetadataMap) -> Vec<(String, String)> {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    map.iter()
        .map(|kv| match kv {
            KeyAndValueRef::Ascii(k, v) => (k.to_string(), text(v.as_bytes())),
            KeyAndValueRef::Binary(k, v) => (k.to_string(), text(v.as_encoded_bytes())),
        })
        .collect()
}

pub fn chain(error: &(dyn Error + 'static)) -> String {
    let mut out = match error.downcast_ref::<Status>() {
        Some(status) => status.message().to_string(),
        None => error.to_string(),
    };
    let mut source = error.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !out.contains(&text) {
            out = format!("{out}: {text}");
        }
        source = cause.source();
    }
    out
}

#[derive(Clone, Copy)]
struct Raw;
impl Codec for Raw {
    type Encode = Vec<u8>;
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
    type Item = Vec<u8>;
    type Error = Status;
    fn encode(&mut self, item: Vec<u8>, dst: &mut EncodeBuf<'_>) -> Result<(), Status> {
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
