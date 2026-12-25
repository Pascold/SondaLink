//! Encryption, and whether the server is the one it says it is.

use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::version::{TLS12, TLS13};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
    SupportedProtocolVersion,
};
use sondalink_core::known_hosts::HostKey;

/// The versions of TLS in the order they are tried, one by one.
///
/// Many servers want every data connection to continue the TLS session of
/// the commands. With 1.3 a session can be continued only as often as the
/// server gives out tickets for it, and ProFTPD gives two: the third list
/// of a folder fails. With 1.2 there is no such limit, and it is as safe
/// with the ciphers of rustls.
pub(crate) const VERSIONS: [&SupportedProtocolVersion; 2] = [&TLS12, &TLS13];

/// The kind of key a certificate is, beside those of SSH servers.
pub(crate) const CERTIFICATE: &str = "X.509";

/// A certificate, and what is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Doubt {
    pub key: HostKey,
    /// The key of a text.
    pub reason: &'static str,
    pub detail: String,
}

/// What a handshake showed.
#[derive(Debug, Default)]
pub(crate) struct Shown {
    pub key: Option<HostKey>,
    /// Why the certificate was refused.
    pub doubt: Option<Doubt>,
}

/// Lets in servers whose certificate comes from a known authority, and the
/// one the user trusts.
#[derive(Debug)]
struct Verifier {
    known: Arc<WebPkiServerVerifier>,
    trusted: Option<String>,
    shown: Arc<Mutex<Shown>>,
}

/// `SHA256:AB:CD…`, as `openssl x509 -fingerprint -sha256` shows it.
fn fingerprint(certificate: &CertificateDer<'_>) -> HostKey {
    let digest = ring::digest::digest(&ring::digest::SHA256, certificate);
    let bytes: Vec<String> = digest.as_ref().iter().map(|b| format!("{b:02X}")).collect();
    HostKey {
        algorithm: CERTIFICATE.into(),
        fingerprint: format!("SHA256:{}", bytes.join(":")),
    }
}

fn reason(error: &rustls::Error) -> &'static str {
    use CertificateError as Wrong;
    match error {
        rustls::Error::InvalidCertificate(wrong) => match wrong {
            Wrong::Expired | Wrong::ExpiredContext { .. } => "connect.certificate_expired",
            Wrong::NotValidYet | Wrong::NotValidYetContext { .. } => "connect.certificate_early",
            Wrong::NotValidForName | Wrong::NotValidForNameContext { .. } => {
                "connect.certificate_name"
            }
            Wrong::UnknownIssuer => "connect.certificate_unknown",
            Wrong::Revoked => "connect.certificate_revoked",
            // Made by `openssl req -x509`, as most of those people make
            // themselves. rustls has no name for it.
            Wrong::Other(other) if other.to_string().contains("CaUsedAsEndEntity") => {
                "connect.certificate_unknown"
            }
            _ => "connect.certificate_other",
        },
        _ => "connect.certificate_other",
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let key = fingerprint(end_entity);
        let is_trusted = self.trusted.as_ref() == Some(&key.fingerprint);
        let result = match is_trusted {
            true => Ok(ServerCertVerified::assertion()),
            false => self.known.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ),
        };
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        shown.key = Some(key.clone());
        shown.doubt = result.as_ref().err().map(|error| Doubt {
            key,
            reason: reason(error),
            detail: error.to_string(),
        });
        result
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.known.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.known.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.known.supported_verify_schemes()
    }
}

/// The settings of one connection, for its commands and its data. They
/// share the TLS sessions.
pub(crate) fn config(
    version: &'static SupportedProtocolVersion,
    trusted: Option<&HostKey>,
) -> Result<(ClientConfig, Arc<Mutex<Shown>>), rustls::Error> {
    // rustls deprecates ring for the lack of a post-quantum key exchange.
    // SSH and everything else here is built on it too.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let known = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .map_err(|error| rustls::Error::General(error.to_string()))?;
    let shown = Arc::new(Mutex::new(Shown::default()));
    let verifier = Verifier {
        known,
        trusted: trusted.map(|key| key.fingerprint.clone()),
        shown: shown.clone(),
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[version])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok((config, shown))
}
