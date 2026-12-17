//! What the tests of the server share: a program made in a folder of its own, and certificates for TLS.

#![allow(dead_code, reason = "each test uses what it needs of these")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A folder of its own for each call, empty: the tests of a file run at once, and each node of a test has its own.
pub fn folder(name: &str) -> PathBuf {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skelpy-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    dir
}

/// A program, its source written as `app.sky` in a folder, compiled.
pub fn program(dir: &Path, source: &str) -> Arc<skelpy_core::check::program::Program> {
    std::fs::write(dir.join("app.sky"), source).expect("written");
    let source = skelpy_core::syntax::lexer::read_source(source);
    let tree = skelpy_runtime::disk::DiskTree::new(dir);
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

/// An authority of certificates of a test's own, and the files of what it signs.
pub struct Authority {
    issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
    /// Its certificate, which a client trusts.
    pub cert: rustls::pki_types::CertificateDer<'static>,
    /// The file of its certificate, in PEM.
    pub file: PathBuf,
}

impl Authority {
    /// A new authority, its certificate written in a folder.
    pub fn new(dir: &Path) -> Authority {
        let key = rcgen::KeyPair::generate().expect("a key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("parameters");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params.distinguished_name.push(rcgen::DnType::CommonName, "the authority of a test");
        params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign, rcgen::KeyUsagePurpose::CrlSign];
        let made = params.self_signed(&key).expect("a certificate");
        let file = dir.join("authority.pem");
        std::fs::write(&file, made.pem()).expect("written");
        Authority { issuer: rcgen::Issuer::new(params, key), cert: made.der().clone(), file }
    }

    /// A certificate for this machine, `localhost` and `127.0.0.1`, signed, written as `cert.pem` and `key.pem` in a
    /// folder: its certificate.
    pub fn sign(&self, dir: &Path) -> rustls::pki_types::CertificateDer<'static> {
        let key = rcgen::KeyPair::generate().expect("a key");
        let params =
            rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()]).expect("parameters");
        let made = params.signed_by(&key, &self.issuer).expect("a certificate");
        std::fs::write(dir.join("cert.pem"), made.pem()).expect("written");
        std::fs::write(dir.join("key.pem"), key.serialize_pem()).expect("written");
        made.der().clone()
    }

    /// A client of TLS that trusts this authority.
    pub fn client(&self) -> tokio_rustls::TlsConnector {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(self.cert.clone()).expect("a root");
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("the versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        tokio_rustls::TlsConnector::from(Arc::new(config))
    }
}
