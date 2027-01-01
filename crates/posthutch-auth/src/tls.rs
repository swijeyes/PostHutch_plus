//! TLS for every mail protocol (IMAP, POP3, SMTP): rustls (ring provider),
//! TLS 1.2 and 1.3 only, and system trust via `rustls-platform-verifier`
//! (full chain, expiry, and host-name validation by the OS). One shared
//! implementation, so there is exactly one trust decision to review.
//!
//! The only alternative to system trust is [`TrustPolicy::Pinned`]: an
//! explicit, per-account SHA-256 fingerprint of the exact leaf certificate
//! the user approved after a visible warning. There is deliberately **no**
//! "accept invalid certificates" switch anywhere in Posthutch+. Even when
//! pinned, the handshake signature is still verified against the pinned
//! certificate's key, so the server must hold its private key.
//!
//! On a validation failure the presented leaf fingerprint is captured and
//! returned in [`TlsError::UntrustedCertificate`] so the UI can show it and
//! offer pinning.
//!
//! The `test-roots` cargo feature adds [`TrustPolicy::SystemWithTestRoots`]
//! (system validation plus a throwaway test CA). It exists only so protocol
//! crates can exercise chain/expiry/host checks in their own tests; it is
//! enabled solely through `[dev-dependencies]` and never in a shipped build.

use std::fmt;
use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

/// TLS setup or handshake failure.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TlsError {
    /// Invalid server host name for TLS/SNI.
    #[error("invalid server host name")]
    InvalidHost,
    /// The handshake did not finish in time.
    #[error("timed out during TLS handshake")]
    Timeout,
    /// The certificate failed system validation (untrusted issuer, expired,
    /// wrong host, ...). `fingerprint` is the presented leaf certificate's
    /// SHA-256 so the UI can offer explicit per-account pinning.
    #[error("server certificate rejected: {reason}")]
    UntrustedCertificate {
        reason: String,
        fingerprint: Option<CertFingerprint>,
    },
    /// A pinned account was presented a different certificate.
    #[error("server certificate does not match the pinned fingerprint")]
    PinMismatch {
        expected: CertFingerprint,
        presented: CertFingerprint,
    },
    /// Any other TLS failure (protocol, configuration, I/O during handshake).
    #[error("TLS error: {0}")]
    Handshake(String),
}

type Result<T> = std::result::Result<T, TlsError>;

/// SHA-256 fingerprint of a DER certificate.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CertFingerprint([u8; 32]);

impl CertFingerprint {
    /// Fingerprint of a DER-encoded certificate.
    #[must_use]
    pub fn of_der(der: &[u8]) -> Self {
        Self(Sha256::digest(der).into())
    }

    /// Parses 64 hex digits, optionally separated by `:` (case-insensitive).
    #[must_use]
    pub fn from_hex(s: &str) -> Option<Self> {
        let hex: Vec<u8> = s.bytes().filter(|&b| b != b':').collect();
        if hex.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (slot, pair) in out.iter_mut().zip(hex.as_chunks::<2>().0) {
            let [hi, lo] = *pair;
            let hi = char::from(hi).to_digit(16)?;
            let lo = char::from(lo).to_digit(16)?;
            *slot = u8::try_from(hi * 16 + lo).ok()?;
        }
        Some(Self(out))
    }

    /// Colon-separated uppercase hex, e.g. `AB:CD:...`.
    #[must_use]
    pub fn to_hex(&self) -> String {
        self.0
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":")
    }
}

impl fmt::Debug for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CertFingerprint({})", self.to_hex())
    }
}

impl fmt::Display for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// How the server certificate is trusted. Per account; never global.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustPolicy {
    /// Full OS validation (chain to a system root, expiry, host name).
    System,
    /// Accept exactly this leaf certificate, which the user explicitly
    /// approved for this account after a visible warning (self-signed or
    /// mismatched host). Nothing else is accepted.
    Pinned(CertFingerprint),
    /// Test-only: system validation plus extra trust anchors (a local test
    /// CA), so chain/expiry/host-name checks can be exercised for real.
    #[cfg(feature = "test-roots")]
    SystemWithTestRoots(Vec<CertificateDer<'static>>),
}

/// The rustls crypto provider (ring).
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Shared slot recording the presented leaf certificate's fingerprint.
type Seen = Arc<Mutex<Option<CertFingerprint>>>;

fn record(seen: &Seen, der: &[u8]) {
    if let Ok(mut g) = seen.lock() {
        *g = Some(CertFingerprint::of_der(der));
    }
}

/// Wraps the platform verifier to capture the leaf fingerprint. All
/// decisions are delegated unchanged.
#[derive(Debug)]
struct RecordingVerifier {
    inner: Arc<dyn ServerCertVerifier>,
    seen: Seen,
}

impl ServerCertVerifier for RecordingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        record(&self.seen, end_entity);
        self.inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// Accepts only the pinned leaf certificate; still verifies handshake
/// signatures with it.
#[derive(Debug)]
struct PinnedVerifier {
    pin: CertFingerprint,
    provider: Arc<CryptoProvider>,
    seen: Seen,
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        record(&self.seen, end_entity);
        if CertFingerprint::of_der(end_entity) == self.pin {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Builds the client config: ring provider, TLS 1.3 + 1.2 only, the chosen
/// verifier, no client auth.
fn client_config(trust: &TrustPolicy, seen: &Seen) -> Result<Arc<ClientConfig>> {
    let provider = provider();
    let tls_err = |e: rustls::Error| TlsError::Handshake(e.to_string());
    let verifier: Arc<dyn ServerCertVerifier> = match trust {
        TrustPolicy::System => Arc::new(RecordingVerifier {
            inner: Arc::new(
                rustls_platform_verifier::Verifier::new(Arc::clone(&provider)).map_err(tls_err)?,
            ),
            seen: Arc::clone(seen),
        }),
        TrustPolicy::Pinned(pin) => Arc::new(PinnedVerifier {
            pin: *pin,
            provider: Arc::clone(&provider),
            seen: Arc::clone(seen),
        }),
        #[cfg(feature = "test-roots")]
        TrustPolicy::SystemWithTestRoots(roots) => Arc::new(RecordingVerifier {
            inner: Arc::new(
                rustls_platform_verifier::Verifier::new_with_extra_roots(
                    roots.iter().cloned(),
                    Arc::clone(&provider),
                )
                .map_err(tls_err)?,
            ),
            seen: Arc::clone(seen),
        }),
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(tls_err)?
        .dangerous() // custom verifier API; both verifiers above are strict
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Validates a host name for TLS/SNI.
pub fn server_name(host: &str) -> Result<ServerName<'static>> {
    if host.is_empty()
        || host.len() > 253
        || host
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(TlsError::InvalidHost);
    }
    ServerName::try_from(host.to_owned()).map_err(|_| TlsError::InvalidHost)
}

/// Performs the TLS handshake over `tcp`, mapping certificate failures to
/// [`TlsError::UntrustedCertificate`] / [`TlsError::PinMismatch`].
pub async fn handshake(
    tcp: TcpStream,
    host: &str,
    trust: &TrustPolicy,
    timeout: std::time::Duration,
) -> Result<TlsStream<TcpStream>> {
    let name = server_name(host)?;
    let seen: Seen = Arc::new(Mutex::new(None));
    let connector = TlsConnector::from(client_config(trust, &seen)?);
    let result = tokio::time::timeout(timeout, connector.connect(name, tcp))
        .await
        .map_err(|_| TlsError::Timeout)?;
    match result {
        Ok(stream) => Ok(stream),
        Err(io) => {
            let presented = seen.lock().ok().and_then(|g| *g);
            Err(map_handshake_error(&io, trust, presented))
        }
    }
}

fn map_handshake_error(
    io: &std::io::Error,
    trust: &TrustPolicy,
    presented: Option<CertFingerprint>,
) -> TlsError {
    let tls = io
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>());
    match tls {
        Some(rustls::Error::InvalidCertificate(cert_err)) => match (trust, presented) {
            (TrustPolicy::Pinned(expected), Some(presented)) => TlsError::PinMismatch {
                expected: *expected,
                presented,
            },
            _ => TlsError::UntrustedCertificate {
                reason: format!("{cert_err:?}"),
                fingerprint: presented,
            },
        },
        Some(other) => TlsError::Handshake(other.to_string()),
        None => TlsError::Handshake(io.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn fingerprint_hex_roundtrip() {
        let fp = CertFingerprint::of_der(b"cert");
        let hex = fp.to_hex();
        assert_eq!(CertFingerprint::from_hex(&hex), Some(fp));
        assert_eq!(
            CertFingerprint::from_hex(&hex.replace(':', "").to_lowercase()),
            Some(fp)
        );
        assert_eq!(CertFingerprint::from_hex("zz"), None);
        assert_eq!(CertFingerprint::from_hex(&"g".repeat(64)), None);
    }

    /// Reads one TLS record from `sock` (header + body).
    async fn read_record(sock: &mut TcpStream) -> Vec<u8> {
        use tokio::io::AsyncReadExt;
        let mut head = [0u8; 5];
        sock.read_exact(&mut head).await.unwrap();
        let len = usize::from(u16::from_be_bytes([head[3], head[4]]));
        let mut body = vec![0u8; len];
        sock.read_exact(&mut body).await.unwrap();
        body
    }

    /// Reads until the peer closes (or errors).
    async fn drain(sock: &mut TcpStream) {
        use tokio::io::AsyncReadExt;
        let mut sink = [0u8; 256];
        while matches!(sock.read(&mut sink).await, Ok(n) if n > 0) {}
    }

    /// The versions a ClientHello offers: its `legacy_version` and the
    /// entries of its `supported_versions` extension.
    fn offered_versions(hello: &[u8]) -> (u16, Vec<u16>) {
        assert_eq!(hello[0], 1, "not a ClientHello");
        let legacy = u16::from_be_bytes([hello[4], hello[5]]);
        let mut i = 4 + 2 + 32;
        i += 1 + usize::from(hello[i]); // session id
        i += 2 + usize::from(u16::from_be_bytes([hello[i], hello[i + 1]])); // suites
        i += 1 + usize::from(hello[i]); // compression
        let end = i + 2 + usize::from(u16::from_be_bytes([hello[i], hello[i + 1]]));
        i += 2;
        let mut supported = Vec::new();
        while i + 4 <= end {
            let ty = u16::from_be_bytes([hello[i], hello[i + 1]]);
            let len = usize::from(u16::from_be_bytes([hello[i + 2], hello[i + 3]]));
            let data = &hello[i + 4..i + 4 + len];
            if ty == 0x002b {
                supported = data[1..]
                    .chunks(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
            }
            i += 4 + len;
        }
        (legacy, supported)
    }

    /// Phase 8 #5: a server that answers with SSLv3, TLS 1.0, or TLS 1.1 is
    /// refused during the handshake (no certificate is involved, so no pin
    /// can rescue it), and the client never offers anything below TLS 1.2.
    #[tokio::test]
    async fn protocol_downgrade_below_tls12_is_refused() {
        use tokio::io::AsyncWriteExt;
        for version in [0x0300_u16, 0x0301, 0x0302] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                let hello = read_record(&mut sock).await;
                // ServerHello: version, random, empty session id,
                // TLS_RSA_WITH_AES_128_CBC_SHA, null compression.
                let [hi, lo] = version.to_be_bytes();
                let mut body = vec![hi, lo];
                body.extend([0x5a; 32]);
                body.extend([0x00, 0x00, 0x2f, 0x00]);
                let mut hs = vec![0x02, 0x00, 0x00, u8::try_from(body.len()).unwrap()];
                hs.extend(body);
                let mut record = vec![0x16, hi, lo, 0x00, u8::try_from(hs.len()).unwrap()];
                record.extend(hs);
                let _ = sock.write_all(&record).await;
                let _ = sock.flush().await;
                // Keep the socket open until the client gives up on its own.
                drain(&mut sock).await;
                hello
            });
            let tcp = TcpStream::connect(addr).await.unwrap();
            let err = handshake(
                tcp,
                "localhost",
                &TrustPolicy::System,
                std::time::Duration::from_secs(5),
            )
            .await
            .map(|_| ())
            .unwrap_err();
            assert!(
                matches!(&err, TlsError::Handshake(m) if m.contains("incompatible")),
                "version {version:#06x}: {err:?}"
            );
            let hello = server.await.unwrap();
            let (legacy, supported) = offered_versions(&hello);
            assert_eq!(legacy, 0x0303, "legacy_version");
            assert!(!supported.is_empty(), "no supported_versions extension");
            assert!(
                supported.iter().all(|v| *v == 0x0303 || *v == 0x0304),
                "offered {supported:04x?}"
            );
        }
        // Same floor with a pinned policy (pins never relax the version).
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _ = read_record(&mut sock).await;
            let record = [
                0x16, 0x03, 0x01, 0x00, 0x2a, 0x02, 0x00, 0x00, 0x26, 0x03, 0x01,
            ]
            .into_iter()
            .chain([0x5a; 32])
            .chain([0x00, 0x00, 0x2f, 0x00])
            .collect::<Vec<u8>>();
            let _ = sock.write_all(&record).await;
            drain(&mut sock).await;
        });
        let tcp = TcpStream::connect(addr).await.unwrap();
        let err = handshake(
            tcp,
            "localhost",
            &TrustPolicy::Pinned(CertFingerprint::of_der(b"pinned")),
            std::time::Duration::from_secs(5),
        )
        .await
        .map(|_| ())
        .unwrap_err();
        assert!(
            matches!(&err, TlsError::Handshake(m) if m.contains("incompatible")),
            "{err:?}"
        );
    }

    #[test]
    fn host_names_are_validated() {
        assert!(server_name("imap.example.com").is_ok());
        assert!(server_name("127.0.0.1").is_ok());
        assert!(server_name("").is_err());
        assert!(server_name("evil.com\r\nX").is_err());
        assert!(server_name("a b").is_err());
    }
}
