use std::{sync::Arc, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use futures_util::{SinkExt, StreamExt};
use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use tokio::sync::mpsc;
use tokio_tungstenite::{
    Connector, connect_async_tls_with_config,
    tungstenite::{
        Error, Message,
        client::IntoClientRequest,
        http::{HeaderValue, header},
        protocol::{CloseFrame, frame::coding::CloseCode},
    },
};
use tokio_util::sync::CancellationToken;

use crate::{Sink, http, model::*};

/// Used only when the user turns TLS verification off.
#[derive(Debug)]
struct AcceptAny(CryptoProvider);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn insecure() -> Result<Connector, String> {
    let provider = aws_lc_rs::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider.clone()))
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("Could not set up TLS: {e}."))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
        .with_no_client_auth();
    Ok(Connector::Rustls(Arc::new(config)))
}

fn connect_error(e: Error, host: &str) -> String {
    match e {
        Error::Http(response) => format!("{host} refused the WebSocket connection with HTTP {}. Check the URL and authorization.", response.status()),
        Error::Io(e) => format!("Could not connect to {host} ({e}). Check the address, the network and that the server is running."),
        Error::Tls(e) => format!("The secure (TLS) connection to {host} failed ({e})."),
        e => format!("The WebSocket handshake with {host} failed ({e})."),
    }
}

/// Runs until either side closes or `cancel` fires. Text sent on `outgoing` goes to the server.
pub async fn run(jar: &http::Http, id: &str, req: &Request, vars: &Vars, mut outgoing: mpsc::UnboundedReceiver<String>, cancel: CancellationToken, sink: Sink) -> Result<(), String> {
    let emit = |kind: &str, event: &str, data: String| {
        sink(StreamEvent { id: id.into(), kind: kind.into(), event: event.into(), data, at: http::now_ms() });
    };
    http::install_tls_provider();
    let mut resolved = http::resolve(req, vars, true)?;
    let host = resolved.url.host_str().unwrap_or("the server").to_string();
    let timeout = req.settings.timeout_ms;
    if req.settings.use_cookies {
        jar.add_cookies(&mut resolved.headers, &resolved.url);
    }

    let handshake = async {
        if let Some(oauth) = &resolved.oauth {
            let client = http::new_client(req.settings.verify_tls)?;
            let (token, _) = http::fetch_token(&client, oauth).await?;
            let value = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| "The OAuth token is not a valid header value.".to_string())?;
            resolved.headers.insert(header::AUTHORIZATION, value);
        }
        let mut request = resolved.url.as_str().into_client_request().map_err(|e| connect_error(e, &host))?;
        for name in resolved.headers.keys() {
            request.headers_mut().remove(name);
            for value in resolved.headers.get_all(name) {
                request.headers_mut().append(name, value.clone());
            }
        }
        let connector = if req.settings.verify_tls { None } else { Some(insecure()?) };
        connect_async_tls_with_config(request, None, false, connector).await.map_err(|e| connect_error(e, &host))
    };
    let (mut socket, response) = http::guard(handshake, &cancel, http::deadline(timeout), timeout).await?;
    if req.settings.use_cookies {
        jar.keep_cookies(response.headers(), &resolved.url);
    }
    emit("open", "", response.status().to_string());

    let mut can_send = true;
    // 1006: the connection dropped without a closing handshake.
    let mut closed = "1006".to_string();
    let describe = |frame: Option<CloseFrame>| match frame {
        Some(f) => format!("{} {}", u16::from(f.code), f.reason.as_str()).trim_end().to_string(),
        None => "1005".into(),
    };
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let goodbye = async {
                    let _ = socket.close(Some(CloseFrame { code: CloseCode::Normal, reason: "".into() })).await;
                    while let Some(Ok(_)) = socket.next().await {}
                };
                let _ = tokio::time::timeout(Duration::from_secs(1), goodbye).await;
                closed = "1000".into();
                break;
            }
            text = outgoing.recv(), if can_send => match text {
                Some(text) => {
                    let text = substitute(&text, vars);
                    let sent = tokio::select! {
                        _ = cancel.cancelled() => continue,
                        sent = socket.send(Message::text(text.clone())) => sent,
                    };
                    match sent {
                        Ok(()) => emit("sent", "", text),
                        Err(e) => emit("error", "", format!("The message was not sent ({e}).")),
                    }
                }
                None => can_send = false,
            },
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => emit("message", "", text.as_str().into()),
                Some(Ok(Message::Binary(bytes))) => emit("message", "binary", BASE64.encode(&bytes)),
                Some(Ok(Message::Close(frame))) => {
                    closed = describe(frame);
                    // Reading flushes our reply. A server may then leave the socket open or reset it.
                    let drain = async { while let Some(Ok(_)) = socket.next().await {} };
                    let _ = tokio::time::timeout(Duration::from_secs(1), drain).await;
                    break;
                }
                // Pings are answered by tungstenite.
                Some(Ok(_)) => {}
                Some(Err(Error::ConnectionClosed)) | None => break,
                Some(Err(e)) => {
                    emit("error", "", format!("The connection to {host} failed ({e})."));
                    break;
                }
            },
        }
    }
    emit("close", "", closed);
    Ok(())
}
