//! Proxy and client certificates.
use std::{io::Write, path::Path, process::{Command, Stdio}};

use reqwest::{Client, ClientBuilder, Identity, NoProxy, Proxy, redirect};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use url::Url;

use crate::{http::{causes, install_tls_provider}, model::*};

impl Network {
    /// The first certificate meant for this server.
    pub fn certificate(&self, url: &Url) -> Option<&Certificate> {
        if !matches!(url.scheme(), "https" | "wss" | "grpcs") {
            return None;
        }
        let host = url.host_str()?.to_ascii_lowercase();
        let port = url.port().or(url.port_or_known_default()).unwrap_or(443).to_string();
        self.certificates.iter().filter(|c| c.enabled && !c.host.trim().is_empty()).find(|c| {
            let want = c.host.trim().to_ascii_lowercase();
            let want = want.trim_start_matches("https://").trim_end_matches('/');
            let (name, only) = match want.rsplit_once(':') {
                Some((name, digits)) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && !name.contains(':') => (name, Some(digits)),
                _ => (want, None),
            };
            let same = match name.strip_prefix("*.") {
                Some(parent) => host.strip_suffix(parent).is_some_and(|sub| sub.len() > 1 && sub.ends_with('.')),
                None => name.trim_matches(['[', ']']) == host.trim_matches(['[', ']']),
            };
            same && only.is_none_or(|p| p == port)
        })
    }

    pub(crate) fn proxied(&self, builder: ClientBuilder) -> Result<ClientBuilder, String> {
        Ok(match self.proxy {
            ProxyMode::System => builder,
            ProxyMode::None => builder.no_proxy(),
            ProxyMode::Custom => {
                let address = self.proxy_url.trim();
                if address.is_empty() {
                    return Err("Enter the proxy address in Settings, or choose another proxy option.".into());
                }
                let address = if address.contains("://") { address.to_string() } else { format!("http://{address}") };
                let mut proxy = Proxy::all(&address).map_err(|_| "The proxy address in Settings is not valid. It looks like proxy.example.com:8080.".to_string())?;
                if !self.proxy_user.is_empty() {
                    proxy = proxy.basic_auth(&self.proxy_user, &self.proxy_password);
                }
                builder.proxy(proxy.no_proxy(NoProxy::from_string(&self.proxy_bypass)))
            }
        })
    }
    pub(crate) fn client(&self, verify_tls: bool, certificate: Option<&Certificate>) -> Result<Client, String> {
        install_tls_provider();
        let mut builder = self.proxied(Client::builder())?.redirect(redirect::Policy::none()).tls_danger_accept_invalid_certs(!verify_tls);
        if let Some(c) = certificate {
            builder = builder.identity(Identity::from_pem(&pem(c)?).map_err(|e| unusable(c, &causes(&e)))?);
        }
        builder.build().map_err(|e| format!("Could not set up the HTTP client: {}", causes(&e)))
    }
}

fn unusable(c: &Certificate, why: &str) -> String {
    format!("The client certificate for {} cannot be used: {why}.", c.host.trim())
}

/// Certificate and key together, as readable PEM. macOS comes with openssl, which reads the protected formats.
pub fn pem(c: &Certificate) -> Result<Vec<u8>, String> {
    let read = |path: &str| std::fs::read(path).map_err(|e| unusable(c, &format!("{path} could not be read ({e})")));
    let cert = c.cert_path.trim();
    if cert.is_empty() {
        return Err(unusable(c, "no file is chosen"));
    }
    let extension = Path::new(cert).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let mut out = if matches!(extension.as_str(), "p12" | "pfx") {
        read(cert)?;
        openssl(c, &["pkcs12", "-in", cert, "-nodes", "-passin", "stdin"])?
    } else {
        read(cert)?
    };
    let key = c.key_path.trim();
    let protected = |bytes: &[u8]| String::from_utf8_lossy(bytes).contains("ENCRYPTED");
    if !key.is_empty() {
        let text = read(key)?;
        out.push(b'\n');
        out.extend(if protected(&text) { openssl(c, &["pkey", "-in", key, "-passin", "stdin"])? } else { text });
    } else if protected(&out) {
        let text = openssl(c, &["pkey", "-in", cert, "-passin", "stdin"])?;
        out.push(b'\n');
        out.extend(text);
    }
    if CertificateDer::pem_slice_iter(&out).next().is_none_or(|c| c.is_err()) {
        return Err(unusable(c, "the file has no certificate in PEM format"));
    }
    if PrivateKeyDer::from_pem_slice(&out).is_err() {
        return Err(unusable(c, "it has no private key. Choose the key file too"));
    }
    // An encrypted copy of the key may still be there, and confuses some readers.
    let certs = CertificateDer::pem_slice_iter(&out).flatten().map(|c| block("CERTIFICATE", &c));
    let key = PrivateKeyDer::from_pem_slice(&out).map_err(|e| e.to_string())?;
    let kind = match key {
        PrivateKeyDer::Pkcs1(_) => "RSA PRIVATE KEY",
        PrivateKeyDer::Sec1(_) => "EC PRIVATE KEY",
        _ => "PRIVATE KEY",
    };
    Ok((certs.collect::<String>() + &block(kind, key.secret_der())).into_bytes())
}
fn block(kind: &str, der: &[u8]) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let text = STANDARD.encode(der);
    let lines: Vec<_> = text.as_bytes().chunks(64).map(|l| String::from_utf8_lossy(l)).collect();
    format!("-----BEGIN {kind}-----\n{}\n-----END {kind}-----\n", lines.join("\n"))
}
/// The passphrase goes through stdin, where other programs cannot see it.
fn openssl(c: &Certificate, args: &[&str]) -> Result<Vec<u8>, String> {
    let failed = |e: std::io::Error| unusable(c, &format!("openssl did not run ({e})"));
    let mut child = Command::new("/usr/bin/openssl").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(format!("{}\n", c.passphrase).as_bytes());
    }
    let out = child.wait_with_output().map_err(failed)?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let why = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
    Err(unusable(c, if ["mac verify", "password", "bad decrypt"].iter().any(|w| why.contains(w)) { "the passphrase is wrong" } else { "the file could not be read" }))
}

/// For WebSocket, which does not go through reqwest.
pub(crate) fn tls_config(verifier: Option<std::sync::Arc<dyn rustls::client::danger::ServerCertVerifier>>, identity: Option<&[u8]>) -> Result<rustls::ClientConfig, String> {
    let failed = |e: rustls::Error| format!("Could not set up TLS: {e}.");
    let builder = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider())).with_safe_default_protocol_versions().map_err(failed)?;
    let builder = match verifier {
        Some(v) => builder.dangerous().with_custom_certificate_verifier(v),
        None => {
            let mut roots = rustls::RootCertStore::empty();
            roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
            builder.with_root_certificates(roots)
        }
    };
    let Some(pem) = identity else { return Ok(builder.with_no_client_auth()) };
    let certs = CertificateDer::pem_slice_iter(pem).flatten().collect();
    let key = PrivateKeyDer::from_pem_slice(pem).map_err(|e| format!("The client certificate cannot be used: {e}."))?;
    builder.with_client_auth_cert(certs, key).map_err(|e| format!("The client certificate cannot be used: {e}."))
}
