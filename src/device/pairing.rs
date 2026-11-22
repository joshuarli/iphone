// Adapted from jkcoxson/idevice (MIT) pairing_file.rs and sni.rs. The upstream
// verifier accepts every server certificate; here peer identity is pinned to
// the device certificate in the existing pair record, and real handshake
// signature verification is delegated to rustls' WebPKI verifier.
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use plist::Value;
use rustls::{
    ClientConfig, DigitallySignedStruct,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
};

pub struct PairRecord {
    pub device_certificate: CertificateDer<'static>,
    pub host_certificate: CertificateDer<'static>,
    pub host_private_key: Vec<u8>,
    pub root_certificate: CertificateDer<'static>,
    pub host_id: String,
    pub system_buid: String,
    pub escrow_bag: Option<Vec<u8>>,
    pub udid: Option<String>,
}

fn as_pem(data: &[u8], label: &str) -> Vec<u8> {
    if data.windows(11).any(|w| w == b"-----BEGIN-") || data.starts_with(b"-----BEGIN ") {
        return data.to_vec();
    }
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "-----BEGIN {label}-----");
    let encoded = base64_standard(data);
    for chunk in encoded.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap());
        out.push('\n');
    }
    let _ = writeln!(out, "-----END {label}-----");
    out.into_bytes()
}

fn base64_standard(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8)
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

impl PairRecord {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let root: Value = plist::from_bytes(bytes).context("decoding pair record plist")?;
        let dict = root.as_dictionary().context("pair record is not a dictionary")?;
        let data = |key: &str| -> Result<Vec<u8>> {
            dict.get(key)
                .and_then(Value::as_data)
                .with_context(|| format!("pair record is missing {key}"))
                .map(|d| d.to_vec())
        };
        let string = |key: &str| -> Result<String> {
            dict.get(key)
                .and_then(Value::as_string)
                .with_context(|| format!("pair record is missing {key}"))
                .map(str::to_owned)
        };
        let cert = |key: &str| -> Result<CertificateDer<'static>> {
            let pem = as_pem(&data(key)?, "CERTIFICATE");
            CertificateDer::from_pem_slice(&pem)
                .with_context(|| format!("invalid {key} in pair record"))
        };
        let host_private_key = data("HostPrivateKey")?;
        ensure!(
            host_private_key.starts_with(b"-----BEGIN "),
            "host private key in pair record is not PEM"
        );
        Ok(Self {
            device_certificate: cert("DeviceCertificate")?,
            host_certificate: cert("HostCertificate")?,
            host_private_key,
            root_certificate: cert("RootCertificate")?,
            host_id: string("HostID")?,
            system_buid: string("SystemBUID")?,
            escrow_bag: dict.get("EscrowBag").and_then(Value::as_data).map(|d| d.to_vec()),
            udid: dict.get("UDID").and_then(Value::as_string).map(str::to_owned),
        })
    }

    pub fn client_config(&self) -> Result<Arc<ClientConfig>> {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(self.root_certificate.clone())
            .context("adding paired root certificate")?;
        let inner = WebPkiServerVerifier::builder(Arc::new(roots.clone()))
            .build()
            .context("building WebPKI verifier")?;
        let key = PrivateKeyDer::from_pem_slice(&self.host_private_key)
            .context("decoding host private key")?;
        let mut config = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_client_auth_cert(vec![self.host_certificate.clone()], key)
            .context("installing client authentication certificate")?;
        config.dangerous().set_certificate_verifier(Arc::new(PairedDeviceVerifier {
            expected: self.device_certificate.clone().into_owned(),
            inner,
        }));
        Ok(Arc::new(config))
    }
}

#[derive(Debug)]
struct PairedDeviceVerifier {
    expected: CertificateDer<'static>,
    inner: Arc<WebPkiServerVerifier>,
}

impl ServerCertVerifier for PairedDeviceVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        // The device certificate is pinned by the existing host trust
        // relationship. No hostname is asserted by iOS pairing certificates.
        if end_entity.as_ref() == self.expected.as_ref() {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_bare_base64_as_pem() {
        let pem = as_pem(b"abc", "CERTIFICATE");
        let text = std::str::from_utf8(&pem).unwrap();
        assert!(text.starts_with("-----BEGIN CERTIFICATE-----\n"));
        assert!(text.contains("YWJj"));
        assert!(text.trim_end().ends_with("-----END CERTIFICATE-----"));
        assert_eq!(as_pem(&pem, "CERTIFICATE"), pem);
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_standard(b""), "");
        assert_eq!(base64_standard(b"f"), "Zg==");
        assert_eq!(base64_standard(b"fo"), "Zm8=");
        assert_eq!(base64_standard(b"foo"), "Zm9v");
        assert_eq!(base64_standard(b"foob"), "Zm9vYg==");
    }
}
