//! TLS, served to every client when the deployment gives a certificate and its key, `SKELPY_TLS_CERT` and
//! `SKELPY_TLS_KEY`, files of PEM; and spoken to the other nodes of a cluster whose address says https. A certificate
//! renewed on disk is served from the next connection after it, the files looked at at most once a second, so a server
//! is not stopped to change it; one that cannot be read leaves the one before served, and says why. The cryptography is
//! AWS-LC's, its exchange of keys safe after quantum computers too, as the runtime's TLS to a database is.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{DigitallySignedStruct, SignatureScheme};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// How often the files of the certificate are looked at, at most.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// How long a client has to finish its handshake, so one that opens a connection and says nothing holds none.
pub(crate) const HANDSHAKE: Duration = Duration::from_secs(10);

/// The files of the certificate a server serves TLS with: the certificate, with the chain of authorities after it, and
/// its private key.
#[derive(Clone, Debug)]
pub struct TlsFiles {
    /// The certificate and its chain, in PEM.
    pub cert: PathBuf,
    /// Its private key, in PEM.
    pub key: PathBuf,
}

impl TlsFiles {
    /// The files `SKELPY_TLS_CERT` and `SKELPY_TLS_KEY` name, as `var` reads them: none when neither is given.
    ///
    /// # Errors
    /// One given without the other.
    pub fn of_env(var: impl Fn(&str) -> Option<String>) -> Result<Option<TlsFiles>, String> {
        let given = |name: &str| var(name).map(|path| path.trim().to_string()).filter(|path| !path.is_empty());
        match (given("SKELPY_TLS_CERT"), given("SKELPY_TLS_KEY")) {
            (None, None) => Ok(None),
            (Some(cert), Some(key)) => Ok(Some(TlsFiles { cert: cert.into(), key: key.into() })),
            _ => Err("SKELPY_TLS_CERT and SKELPY_TLS_KEY name a certificate and its key: both, or neither".into()),
        }
    }
}

/// The cryptography of every TLS the server speaks.
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// TLS served: what each connection is accepted with, and what this server speaks TLS with to a new version of it on
/// this machine, which reads the same files: it takes the certificate this server serves, whatever name it is for.
pub(crate) struct Served {
    pub(crate) acceptor: tokio_rustls::TlsAcceptor,
    pub(crate) to_self: tokio_rustls::TlsConnector,
    renewed: Arc<Renewed>,
}

impl Served {
    /// TLS served with the certificate in the files.
    ///
    /// # Errors
    /// A certificate or a key that cannot be read, or that are not of each other.
    pub(crate) fn new(files: &TlsFiles) -> Result<Served, String> {
        let provider = provider();
        let stamp = stamp_of(files);
        let current = load(files, &provider)?;
        let renewed = Arc::new(Renewed {
            files: files.clone(),
            provider: provider.clone(),
            current: RwLock::new((current, stamp)),
            looked: Mutex::new(Instant::now()),
            mistake: Mutex::new(None),
        });
        let mut config = rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|why| why.to_string())?
            .with_no_client_auth()
            .with_cert_resolver(renewed.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let to_self = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|why| why.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Same(renewed.clone())))
            .with_no_client_auth();
        Ok(Served {
            acceptor: tokio_rustls::TlsAcceptor::from(Arc::new(config)),
            to_self: tokio_rustls::TlsConnector::from(Arc::new(to_self)),
            renewed,
        })
    }

    /// Why the certificate on disk is not the one served, once for each time its files change.
    pub(crate) fn mistake(&self) -> Option<String> {
        self.renewed.mistake.lock().ok()?.take()
    }
}

// The certificate served, with what its files were when it was read, and when they were last looked at.
#[derive(Debug)]
struct Renewed {
    files: TlsFiles,
    provider: Arc<CryptoProvider>,
    current: RwLock<(Arc<CertifiedKey>, Stamp)>,
    looked: Mutex<Instant>,
    // Why the files as they are now could not be read, until the server's log says it.
    mistake: Mutex<Option<String>>,
}

// What the files of a certificate are on disk: when each was last written, and its length.
type Stamp = Option<(SystemTime, u64, SystemTime, u64)>;

fn stamp_of(files: &TlsFiles) -> Stamp {
    let of = |path: &Path| std::fs::metadata(path).ok().and_then(|meta| Some((meta.modified().ok()?, meta.len())));
    let ((cert_at, cert_len), (key_at, key_len)) = (of(&files.cert)?, of(&files.key)?);
    Some((cert_at, cert_len, key_at, key_len))
}

impl Renewed {
    fn current(&self) -> Arc<CertifiedKey> {
        self.current.read().map_or_else(|held| held.into_inner().0.clone(), |held| held.0.clone())
    }

    // The files looked at again, once a second at most, and the certificate read again when they changed. One that
    // cannot be read, as when the files are being written, leaves the one before served, and is said once.
    fn look(&self) {
        {
            let Ok(mut looked) = self.looked.try_lock() else { return };
            if looked.elapsed() < LOOK_AGAIN {
                return;
            }
            *looked = Instant::now();
        }
        let stamp = stamp_of(&self.files);
        let Ok(held) = self.current.read() else { return };
        if held.1 == stamp {
            return;
        }
        drop(held);
        let read = load(&self.files, &self.provider);
        let Ok(mut held) = self.current.write() else { return };
        match read {
            Ok(renewed) => *held = (renewed, stamp),
            Err(why) => {
                held.1 = stamp;
                if let Ok(mut mistake) = self.mistake.lock() {
                    *mistake = Some(format!("{why}; the certificate before it is served"));
                }
            }
        }
    }
}

impl ResolvesServerCert for Renewed {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.look();
        Some(self.current())
    }
}

// A certificate and its key read from their files, checked to be of each other.
fn load(files: &TlsFiles, provider: &CryptoProvider) -> Result<Arc<CertifiedKey>, String> {
    let (cert, key) = (files.cert.display(), files.key.display());
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(&files.cert)
        .and_then(Iterator::collect)
        .map_err(|why| format!("the certificate in {cert} cannot be read: {why}"))?;
    if chain.is_empty() {
        return Err(format!("{cert} holds no certificate"));
    }
    let private =
        PrivateKeyDer::from_pem_file(&files.key).map_err(|why| format!("the key in {key} cannot be read: {why}"))?;
    let signing = provider
        .key_provider
        .load_private_key(private)
        .map_err(|why| format!("the key in {key} is not one TLS signs with: {why}"))?;
    let certified = CertifiedKey::new(chain, signing);
    certified.keys_match().map_err(|_| format!("the key in {key} is not the key of the certificate in {cert}"))?;
    Ok(Arc::new(certified))
}

/// The authorities a server holds the certificates of the other nodes of a cluster to: the system's, and the ones in a
/// file of PEM, `SKELPY_CLUSTER_CA`, for a cluster whose nodes have certificates of an authority of its own.
pub(crate) fn to_nodes(extra: &[CertificateDer<'static>]) -> Result<rustls::ClientConfig, String> {
    let provider = provider();
    let verifier = rustls_platform_verifier::Verifier::new_with_extra_roots(extra.iter().cloned(), provider.clone())
        .map_err(|why| format!("the authorities this system trusts cannot be read: {why}"))?;
    // The protocol over it, HTTP/1.1, is said by the connector that speaks it.
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|why| why.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth())
}

/// The certificates in a file of PEM.
pub(crate) fn authorities(path: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let read: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(path)
        .and_then(Iterator::collect)
        .map_err(|why| format!("the authorities in {path} cannot be read: {why}"))?;
    if read.is_empty() {
        return Err(format!("{path} holds no certificate"));
    }
    Ok(read)
}

// A verifier that takes the certificate this server serves, and no other: a new version on this machine reads the
// same files.
#[derive(Debug)]
struct Same(Arc<Renewed>);

impl ServerCertVerifier for Same {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let served = self.0.current();
        if served.end_entity_cert().is_ok_and(|served| served.as_ref() == end_entity.as_ref()) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.provider.signature_verification_algorithms.supported_schemes()
    }
}
