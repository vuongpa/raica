use std::{
    error::Error as StdError,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use raica_domain::{CertificateFault, Error, Refusal, Result, SslMode};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{CryptoProvider, ring, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime, pem::PemObject},
};

use crate::paths::expand_home;

#[derive(Debug)]
enum Check {
    Nothing,
    Chain(Arc<WebPkiServerVerifier>),
    ChainAndName(Arc<WebPkiServerVerifier>),
}

#[derive(Debug)]
struct Verifier {
    check: Check,
    provider: Arc<CryptoProvider>,
    handshake: Arc<AtomicBool>,
}

fn name_only(error: &rustls::Error) -> bool {
    matches!(
        error,
        rustls::Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. }
        )
    )
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        self.handshake.store(true, Ordering::SeqCst);
        let (verifier, names) = match &self.check {
            Check::Nothing => return Ok(ServerCertVerified::assertion()),
            Check::Chain(verifier) => (verifier, false),
            Check::ChainAndName(verifier) => (verifier, true),
        };
        match verifier.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Err(error) if !names && name_only(&error) => Ok(ServerCertVerified::assertion()),
            checked => checked,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn file_error(path: &str, reason: impl std::fmt::Display) -> Error {
    Error::Refused(Refusal::CertificateFile {
        path: path.to_string(),
        reason: reason.to_string(),
    })
}

fn certificates_in(path: &str) -> Result<Vec<CertificateDer<'static>>> {
    let file = expand_home(path);
    let certificates = CertificateDer::pem_file_iter(&file)
        .and_then(Iterator::collect::<std::result::Result<Vec<_>, _>>)
        .map_err(|error| file_error(path, error))?;
    if certificates.is_empty() {
        return Err(file_error(path, "no PEM certificate found"));
    }
    Ok(certificates)
}

pub(crate) fn root_certificates(
    mode: SslMode,
    root_cert: &str,
) -> Result<Vec<CertificateDer<'static>>> {
    let root_cert = root_cert.trim();
    if root_cert.is_empty() {
        if mode == SslMode::VerifyCa {
            return Err(Error::Refused(Refusal::MissingRootCertificate));
        }
        let mut system = rustls_native_certs::load_native_certs().certs;
        system.retain(|certificate| RootCertStore::empty().add(certificate.clone()).is_ok());
        return Ok(system);
    }
    let certificates = certificates_in(root_cert)?;
    for certificate in &certificates {
        RootCertStore::empty()
            .add(certificate.clone())
            .map_err(|error| file_error(root_cert, error))?;
    }
    Ok(certificates)
}

fn trusted_roots(mode: SslMode, root_cert: &str) -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(root_certificates(mode, root_cert)?);
    Ok(roots)
}

#[expect(deprecated)]
pub(crate) fn install_crypto_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = ring::default_provider().install_default();
    });
}

#[expect(deprecated)]
pub(crate) fn client_config(
    mode: SslMode,
    root_cert: &str,
    handshake: Arc<AtomicBool>,
) -> Result<ClientConfig> {
    let provider = Arc::new(ring::default_provider());
    let failed = |error: rustls::Error| Error::Connection(error.to_string());
    let check = if mode.verifies() {
        let roots = Arc::new(trusted_roots(mode, root_cert)?);
        let verifier = WebPkiServerVerifier::builder_with_provider(roots, provider.clone())
            .build()
            .map_err(|error| Error::Connection(error.to_string()))?;
        match mode {
            SslMode::VerifyCa => Check::Chain(verifier),
            _ => Check::ChainAndName(verifier),
        }
    } else {
        Check::Nothing
    };
    Ok(ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(failed)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Verifier {
            check,
            provider,
            handshake,
        }))
        .with_no_client_auth())
}

fn fault(error: &CertificateError) -> CertificateFault {
    match error {
        CertificateError::UnknownIssuer | CertificateError::BadSignature => {
            CertificateFault::UnknownIssuer
        }
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            CertificateFault::NameMismatch
        }
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
            CertificateFault::Expired
        }
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
            CertificateFault::NotYetValid
        }
        CertificateError::Revoked => CertificateFault::Revoked,
        other => CertificateFault::Invalid(other.to_string()),
    }
}

pub(crate) fn rejection(error: &(dyn StdError + 'static), host: &str) -> Option<Error> {
    if let Some(rustls::Error::InvalidCertificate(reason)) = error.downcast_ref::<rustls::Error>() {
        return Some(Error::Refused(Refusal::Certificate {
            host: host.to_string(),
            fault: fault(reason),
        }));
    }
    if let Some(wrapped) = error.downcast_ref::<io::Error>()
        && let Some(inner) = wrapped.get_ref()
        && let Some(found) = rejection(inner, host)
    {
        return Some(found);
    }
    error.source().and_then(|cause| rejection(cause, host))
}
