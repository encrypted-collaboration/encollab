use std::sync::{Arc, Mutex};

use rcgen::{
    BasicConstraints, CertificateParams, CertificateSigningRequestParams, DnType,
    ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, SanType,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::WebPkiClientVerifier;
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, ServerConfig, SignatureScheme};
use subtle::ConstantTimeEq;

use crate::error::{CryptoError, Result};
use crate::ids::{DeviceId, UserId};

/// Install the aws-lc-rs CryptoProvider (which enables TLS 1.3 X25519MLKEM768 PQ-hybrid key exchange).
pub fn ensure_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// Server-owned internal CA used to issue both the server TLS cert and zero-PII mTLS client certs.
pub struct ClusterCa {
    pub ca_cert_pem: String,
    pub ca_key_pem: String,
}

pub struct IssuedCert {
    pub cert_pem: String,
    pub key_pem: String,
}

impl ClusterCa {
    pub fn generate() -> Result<Self> {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        params
            .distinguished_name
            .push(DnType::CommonName, "encollab-cluster-ca");
        let key_pair =
            KeyPair::generate().map_err(|e| CryptoError::Tls(format!("ca keygen: {e}")))?;
        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| CryptoError::Tls(format!("ca self_signed: {e}")))?;
        Ok(Self {
            ca_cert_pem: cert.pem(),
            ca_key_pem: key_pair.serialize_pem(),
        })
    }

    pub fn issue_server_cert(&self, dns_names: &[String]) -> Result<IssuedCert> {
        let ca_key = KeyPair::from_pem(&self.ca_key_pem)
            .map_err(|e| CryptoError::Tls(format!("ca key parse: {e}")))?;
        let ca_params = CertificateParams::from_ca_cert_pem(&self.ca_cert_pem)
            .map_err(|e| CryptoError::Tls(format!("ca cert parse: {e}")))?;
        let ca_cert = ca_params
            .self_signed(&ca_key)
            .map_err(|e| CryptoError::Tls(format!("ca rebuild: {e}")))?;

        let mut params = CertificateParams::new(dns_names.to_vec())
            .map_err(|e| CryptoError::Tls(format!("server cert params: {e}")))?;
        params
            .distinguished_name
            .push(DnType::CommonName, "encollab-server");
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];

        let key =
            KeyPair::generate().map_err(|e| CryptoError::Tls(format!("server keygen: {e}")))?;
        let cert = params
            .signed_by(&key, &ca_cert, &ca_key)
            .map_err(|e| CryptoError::Tls(format!("server sign: {e}")))?;
        Ok(IssuedCert {
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
        })
    }

    /// Issue a zero-PII mTLS client certificate containing ONLY UserId and DeviceId.
    pub fn issue_device_cert(&self, user_id: &UserId, device_id: &DeviceId) -> Result<IssuedCert> {
        let ca_key = KeyPair::from_pem(&self.ca_key_pem)
            .map_err(|e| CryptoError::Tls(format!("ca key parse: {e}")))?;
        let ca_params = CertificateParams::from_ca_cert_pem(&self.ca_cert_pem)
            .map_err(|e| CryptoError::Tls(format!("ca cert parse: {e}")))?;
        let ca_cert = ca_params
            .self_signed(&ca_key)
            .map_err(|e| CryptoError::Tls(format!("ca rebuild: {e}")))?;

        let uri = format!("urn:encollab:user:{}:device:{}", user_id, device_id);
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, &uri);
        params.subject_alt_names = vec![SanType::URI(
            uri.as_str()
                .try_into()
                .map_err(|e| CryptoError::Tls(format!("san uri: {e}")))?,
        )];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];

        let key =
            KeyPair::generate().map_err(|e| CryptoError::Tls(format!("client keygen: {e}")))?;
        let cert = params
            .signed_by(&key, &ca_cert, &ca_key)
            .map_err(|e| CryptoError::Tls(format!("client sign: {e}")))?;
        Ok(IssuedCert {
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
        })
    }

    /// Certify a client-generated mTLS public key. CSR identity fields are ignored;
    /// the issued certificate carries only the UserId and DeviceId already on the SigChain.
    pub fn issue_device_cert_from_csr(
        &self,
        user_id: &UserId,
        device_id: &DeviceId,
        csr_pem: &str,
    ) -> Result<String> {
        if csr_pem.trim().is_empty() {
            return Err(CryptoError::Tls("missing client CSR".into()));
        }
        let csr = CertificateSigningRequestParams::from_pem(csr_pem)
            .map_err(|e| CryptoError::Tls(format!("csr parse: {e}")))?;
        let ca_key = KeyPair::from_pem(&self.ca_key_pem)
            .map_err(|e| CryptoError::Tls(format!("ca key parse: {e}")))?;
        let ca_params = CertificateParams::from_ca_cert_pem(&self.ca_cert_pem)
            .map_err(|e| CryptoError::Tls(format!("ca cert parse: {e}")))?;
        let ca_cert = ca_params
            .self_signed(&ca_key)
            .map_err(|e| CryptoError::Tls(format!("ca rebuild: {e}")))?;

        let uri = format!("urn:encollab:user:{}:device:{}", user_id, device_id);
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, &uri);
        params.subject_alt_names = vec![SanType::URI(
            uri.as_str()
                .try_into()
                .map_err(|e| CryptoError::Tls(format!("san uri: {e}")))?,
        )];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let cert = params
            .signed_by(&csr.public_key, &ca_cert, &ca_key)
            .map_err(|e| CryptoError::Tls(format!("csr sign: {e}")))?;
        Ok(cert.pem())
    }
}

/// Generate a client-held mTLS key and CSR. The private key never leaves the client.
pub fn generate_client_mtls_csr() -> Result<(String, String)> {
    let key = KeyPair::generate().map_err(|e| CryptoError::Tls(format!("client keygen: {e}")))?;
    let mut params = CertificateParams::default();
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
    let csr = params
        .serialize_request(&key)
        .map_err(|e| CryptoError::Tls(format!("csr serialize: {e}")))?;
    let csr_pem = csr
        .pem()
        .map_err(|e| CryptoError::Tls(format!("csr pem: {e}")))?;
    Ok((csr_pem, key.serialize_pem()))
}

/// Extract `(UserId, DeviceId)` from a verified client X.509 certificate DER.
pub fn extract_identity_from_cert_der(der: &[u8]) -> Result<(UserId, DeviceId)> {
    let (_, cert) = x509_parser::parse_x509_certificate(der)
        .map_err(|e| CryptoError::Tls(format!("x509 parse: {e}")))?;
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for name in &san.value.general_names {
            if let x509_parser::extensions::GeneralName::URI(uri) = name {
                if let Some((uid, did)) = parse_identity_uri(uri) {
                    return Ok((uid, did));
                }
            }
        }
    }
    for cn in cert.subject().iter_common_name() {
        if let Ok(s) = cn.as_str() {
            if let Some((uid, did)) = parse_identity_uri(s) {
                return Ok((uid, did));
            }
        }
    }
    Err(CryptoError::Tls(
        "client certificate missing encollab identity URI".into(),
    ))
}

fn parse_identity_uri(uri: &str) -> Option<(UserId, DeviceId)> {
    let rest = uri.strip_prefix("urn:encollab:user:")?;
    let (u_str, d_str) = rest.split_once(":device:")?;
    let uid = UserId::decode(u_str).ok()?;
    let did = DeviceId::decode(d_str).ok()?;
    Some((uid, did))
}

pub fn parse_certs_pem(pem: &str) -> Result<Vec<CertificateDer<'static>>> {
    let mut reader = std::io::BufReader::new(pem.as_bytes());
    rustls_pemfile::certs(&mut reader)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| CryptoError::Tls(format!("parse cert pem: {e}")))
}

pub fn parse_private_key_pem(pem: &str) -> Result<PrivateKeyDer<'static>> {
    let mut reader = std::io::BufReader::new(pem.as_bytes());
    let key = rustls_pemfile::private_key(&mut reader)
        .map_err(|e| CryptoError::Tls(format!("parse key pem: {e}")))?
        .ok_or_else(|| CryptoError::Tls("no private key found in PEM".into()))?;
    Ok(key)
}

/// Build a rustls `ServerConfig` enforcing TLS 1.3 (with X25519MLKEM768) and optional client certs
/// (unauthenticated TLS is needed for OPRF registration; authenticated endpoints require valid mTLS cert).
pub fn build_server_tls_config(
    ca_cert_pem: &str,
    server_cert_pem: &str,
    server_key_pem: &str,
) -> Result<Arc<ServerConfig>> {
    ensure_crypto_provider();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let ca_certs = parse_certs_pem(ca_cert_pem)?;
    let mut roots = RootCertStore::empty();
    for c in ca_certs {
        roots
            .add(c)
            .map_err(|e| CryptoError::Tls(format!("add ca root: {e}")))?;
    }
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .allow_unauthenticated()
        .build()
        .map_err(|e| CryptoError::Tls(format!("client verifier: {e}")))?;

    let server_certs = parse_certs_pem(server_cert_pem)?;
    let server_key = parse_private_key_pem(server_key_pem)?;

    let mut cfg = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| CryptoError::Tls(format!("tls13 versions: {e}")))?
        .with_client_cert_verifier(verifier)
        .with_single_cert(server_certs, server_key)
        .map_err(|e| CryptoError::Tls(format!("server tls config: {e}")))?;
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(cfg))
}

/// QUIC/HTTP/3 variant of [`build_server_tls_config`]: same TLS 1.3 + mTLS policy, ALPN `h3`.
/// 0-RTT is disabled so early data cannot bypass the handshake or mTLS identity checks.
pub fn build_server_quic_tls_config(
    ca_cert_pem: &str,
    server_cert_pem: &str,
    server_key_pem: &str,
) -> Result<Arc<ServerConfig>> {
    let mut cfg = (*build_server_tls_config(ca_cert_pem, server_cert_pem, server_key_pem)?).clone();
    cfg.alpn_protocols = vec![b"h3".to_vec()];
    cfg.max_early_data_size = 0;
    Ok(Arc::new(cfg))
}

/// Server trust mode for client TLS 1.3 connections.
pub enum ServerTrust<'a> {
    /// Traditional verification against an out-of-band CA certificate PEM.
    CaPem(&'a str),
    /// Direct pinning of the server's exact leaf certificate DER (no CA required).
    PinnedLeafCertDer(&'a [u8]),
    /// Initial bootstrap mode (no CA required): accepts the leaf certificate while
    /// still verifying TLS handshake signatures, capturing its exact DER bytes so
    /// the OPRF channel-binding proof locks registration to that exact server cert.
    BootstrapCapture(Arc<Mutex<Option<Vec<u8>>>>),
}

#[derive(Debug)]
struct LeafPinOrCaptureVerifier {
    mode: LeafVerifierMode,
    supported_algs: WebPkiSupportedAlgorithms,
}

#[derive(Debug)]
enum LeafVerifierMode {
    Pin(Vec<u8>),
    Capture(Arc<Mutex<Option<Vec<u8>>>>),
}

impl ServerCertVerifier for LeafPinOrCaptureVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        match &self.mode {
            LeafVerifierMode::Pin(expected_der) => {
                if expected_der.len() == end_entity.as_ref().len()
                    && bool::from(expected_der.as_slice().ct_eq(end_entity.as_ref()))
                {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(rustls::Error::General(
                        "server TLS leaf certificate does not match pinned certificate".into(),
                    ))
                }
            }
            LeafVerifierMode::Capture(slot) => {
                *slot.lock().unwrap() = Some(end_entity.as_ref().to_vec());
                Ok(ServerCertVerified::assertion())
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.supported_algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.supported_algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.supported_algs.supported_schemes()
    }
}

/// Compute the canonical BLAKE3 hash of the first certificate DER in a PEM string.
pub fn cert_pem_leaf_hash(pem: &str) -> Result<[u8; 32]> {
    let certs = parse_certs_pem(pem)?;
    let leaf = certs
        .first()
        .ok_or_else(|| CryptoError::Tls("empty certificate PEM".into()))?;
    Ok(*blake3::hash(leaf.as_ref()).as_bytes())
}

/// Encode a single DER certificate as standard PEM.
pub fn cert_der_to_pem(der: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = String::with_capacity((der.len() + 2) / 3 * 4);
    for chunk in der.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        b64.push(TBL[((n >> 18) & 63) as usize] as char);
        b64.push(TBL[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            b64.push(TBL[((n >> 6) & 63) as usize] as char);
        } else {
            b64.push('=');
        }
        if chunk.len() > 2 {
            b64.push(TBL[(n & 63) as usize] as char);
        } else {
            b64.push('=');
        }
    }
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap());
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

/// Build a rustls `ClientConfig` pinning the cluster CA (and optionally presenting a device mTLS cert).
pub fn build_client_tls_config(
    ca_cert_pem: &str,
    client_cert_and_key: Option<(&str, &str)>,
) -> Result<Arc<ClientConfig>> {
    build_client_tls_config_with_trust(ServerTrust::CaPem(ca_cert_pem), client_cert_and_key)
}

/// Build a rustls `ClientConfig` with configurable server trust (CA, pinned leaf cert, or OPRF bootstrap capture).
pub fn build_client_tls_config_with_trust(
    trust: ServerTrust<'_>,
    client_cert_and_key: Option<(&str, &str)>,
) -> Result<Arc<ClientConfig>> {
    ensure_crypto_provider();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());

    let builder_base = ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| CryptoError::Tls(format!("tls13 versions: {e}")))?;

    let wants_auth = match trust {
        ServerTrust::CaPem(ca_cert_pem) => {
            let ca_certs = parse_certs_pem(ca_cert_pem)?;
            let mut roots = RootCertStore::empty();
            for c in ca_certs {
                roots
                    .add(c)
                    .map_err(|e| CryptoError::Tls(format!("add ca root: {e}")))?;
            }
            builder_base.with_root_certificates(roots)
        }
        ServerTrust::PinnedLeafCertDer(der) => {
            let verifier = Arc::new(LeafPinOrCaptureVerifier {
                mode: LeafVerifierMode::Pin(der.to_vec()),
                supported_algs: provider.signature_verification_algorithms,
            });
            builder_base
                .dangerous()
                .with_custom_certificate_verifier(verifier)
        }
        ServerTrust::BootstrapCapture(slot) => {
            let verifier = Arc::new(LeafPinOrCaptureVerifier {
                mode: LeafVerifierMode::Capture(slot),
                supported_algs: provider.signature_verification_algorithms,
            });
            builder_base
                .dangerous()
                .with_custom_certificate_verifier(verifier)
        }
    };

    let mut cfg = match client_cert_and_key {
        Some((cert_pem, key_pem)) => {
            let certs = parse_certs_pem(cert_pem)?;
            let key = parse_private_key_pem(key_pem)?;
            wants_auth
                .with_client_auth_cert(certs, key)
                .map_err(|e| CryptoError::Tls(format!("client auth cert: {e}")))?
        }
        None => wants_auth.with_no_client_auth(),
    };
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(cfg))
}

/// QUIC/HTTP/3 variant of a TCP client TLS config: same pinning/mTLS policy, ALPN `h3`.
pub fn quic_client_tls_config(base: &ClientConfig) -> Arc<ClientConfig> {
    let mut cfg = base.clone();
    cfg.alpn_protocols = vec![b"h3".to_vec()];
    cfg.enable_early_data = false;
    Arc::new(cfg)
}

pub fn pkcs8_from_der(der: Vec<u8>) -> PrivateKeyDer<'static> {
    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der))
}
