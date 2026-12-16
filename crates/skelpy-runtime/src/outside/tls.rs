//! TLS to a database, as its address asks with `sslmode`, the modes of PostgreSQL's own client, which both builds read
//! for MySQL too: `disable`, the default, speaks in clear; `allow` and `prefer` speak TLS when the server offers it;
//! `require` speaks only TLS; `verify-ca` holds the server's certificate to an authority it trusts; and `verify-full`
//! also to the name of the host. The authority is the system's, or the one `sslrootcert` names, which raises `require`
//! to `verify-full`. MySQL's own names, `required` and `verify_identity`, are read as the same modes. The cryptography
//! is AWS-LC's, its exchange of keys safe after quantum computers too.

use super::wire::Address;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{ClientConnection, WebPkiServerVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;

/// How much a connection asks of TLS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    /// In clear.
    Disable,
    /// TLS when the server offers it, with any certificate.
    Prefer,
    /// Only TLS, with any certificate.
    Require,
    /// Only TLS, with a certificate of an authority trusted.
    VerifyCa,
    /// Only TLS, with a certificate of an authority trusted, for the host.
    VerifyFull,
}

/// What an address asks of TLS: its mode, and the file of the authorities it trusts when not the system's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tls {
    /// The mode.
    pub mode: Mode,
    /// The authorities, in PEM.
    pub roots: Option<PathBuf>,
}

// The names the address may give the mode by, as the first build reads them.
const MODE_NAMES: [&str; 5] = ["sslmode", "ssl-mode", "ssl_mode", "ssl", "tls"];

impl Tls {
    /// What an address asks of TLS.
    ///
    /// # Errors
    /// A mode that is none of the six.
    pub fn of(address: &Address) -> Result<Tls, String> {
        let named = MODE_NAMES.iter().find_map(|name| address.option(name));
        let mode = match named.map(|mode| mode.to_ascii_lowercase().replace('_', "-")).as_deref() {
            None | Some("disable" | "disabled") => Mode::Disable,
            Some("allow" | "prefer" | "preferred") => Mode::Prefer,
            Some("require" | "required") => Mode::Require,
            Some("verify-ca") => Mode::VerifyCa,
            Some("verify-full" | "verify-identity") => Mode::VerifyFull,
            Some(_) => {
                return Err(format!(
                    "The argument 'sslmode' must be one of: disable, allow, prefer, require, verify-ca, verify-full. Received '{}'",
                    named.unwrap_or_default()
                ));
            }
        };
        let roots = address.option("sslrootcert").filter(|path| !path.is_empty()).map(PathBuf::from);
        // An authority named is one to hold the server to.
        let mode = if roots.is_some() && mode < Mode::VerifyCa { Mode::VerifyFull } else { mode };
        Ok(Tls { mode, roots })
    }
}

/// A connection to a server, in clear or in TLS.
pub enum Stream {
    /// In clear.
    Plain(TcpStream),
    /// In TLS.
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Stream {
    /// Whether what goes through it is sealed.
    #[must_use]
    pub fn sealed(&self) -> bool {
        matches!(self, Stream::Tls(_))
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.read(buf),
            Stream::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.write(buf),
            Stream::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(stream) => stream.flush(),
            Stream::Tls(stream) => stream.flush(),
        }
    }
}

/// The text of a server that does not speak TLS, to a connection that asks for it, as the first build says it.
pub const NOT_OFFERED: &str = "Server does not support SSL";

/// A connection in clear made one in TLS to a host, its handshake done, so a certificate that is not trusted fails
/// here and not at the first statement.
///
/// # Errors
/// A file of authorities that does not read, or a handshake that fails, said as the first build says it.
pub fn seal(stream: TcpStream, host: &str, tls: &Tls) -> Result<Stream, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = verifier(tls, &provider)?;
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| err.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_string()).map_err(|_| format!("{host} is not a name of a host"))?;
    let mut conn = ClientConnection::new(Arc::new(config), name).map_err(|err| said(&err))?;
    let mut stream = stream;
    while conn.is_handshaking() {
        conn.complete_io(&mut stream).map_err(|err| {
            err.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()).map_or_else(|| err.to_string(), said)
        })?;
    }
    Ok(Stream::Tls(Box::new(StreamOwned::new(conn, stream))))
}

// What a handshake that failed says, in the words of the first build for a certificate not trusted.
fn said(err: &rustls::Error) -> String {
    match err {
        rustls::Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => "Hostname/IP does not match certificate's altnames".into(),
        rustls::Error::InvalidCertificate(CertificateError::Expired | CertificateError::ExpiredContext { .. }) => {
            "certificate has expired".into()
        }
        rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer) => {
            "unable to verify the first certificate".into()
        }
        // What `Named` said of a chain to no authority trusted.
        rustls::Error::General(text) => text.clone(),
        other => other.to_string(),
    }
}

// The verifier of a mode: any certificate, or the chain to an authority, of the file or the system, and the name too.
fn verifier(tls: &Tls, provider: &Arc<CryptoProvider>) -> Result<Arc<dyn ServerCertVerifier>, String> {
    if tls.mode < Mode::VerifyCa {
        return Ok(Arc::new(Any(provider.clone())));
    }
    let checked: Arc<dyn ServerCertVerifier> = match &tls.roots {
        Some(path) => {
            let shown = path.display();
            let mut roots = RootCertStore::empty();
            for cert in CertificateDer::pem_file_iter(path).map_err(|err| format!("{shown} does not read: {err}"))? {
                roots.add(cert.map_err(|err| format!("{shown} does not read: {err}"))?).map_err(|err| said(&err))?;
            }
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()
                .map_err(|err| err.to_string())?
        }
        None => Arc::new(rustls_platform_verifier::Verifier::new(provider.clone()).map_err(|err| said(&err))?),
    };
    let checked: Arc<dyn ServerCertVerifier> = Arc::new(Named(checked));
    Ok(if tls.mode == Mode::VerifyCa { Arc::new(ChainOnly(checked)) } else { checked })
}

// A verifier that takes any certificate, as `require` asks: the connection is sealed, and the server is not known. The
// signature of the handshake is still checked, so the server holds the key of the certificate it gave.
#[derive(Debug)]
struct Any(Arc<CryptoProvider>);

impl ServerCertVerifier for Any {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

// A verifier that holds the certificate to its authority and not to the name of the host, as `verify-ca` asks.
#[derive(Debug)]
struct ChainOnly(Arc<dyn ServerCertVerifier>);

impl ServerCertVerifier for ChainOnly {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.0.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now) {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            checked => checked,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

// A verifier that says a chain to no authority trusted as the first build does, by what the server sent: a certificate
// that signed itself, one that signed itself among those that came with it, others that lead to no authority, or the
// server's alone.
#[derive(Debug)]
struct Named(Arc<dyn ServerCertVerifier>);

impl ServerCertVerifier for Named {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.0.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now) {
            Err(rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer)) => {
                let text = if self_signed(end_entity) {
                    "self signed certificate"
                } else if intermediates.iter().any(|cert| self_signed(cert)) {
                    "self signed certificate in certificate chain"
                } else if intermediates.is_empty() {
                    "unable to verify the first certificate"
                } else {
                    "unable to get local issuer certificate"
                };
                Err(rustls::Error::General(text.into()))
            }
            checked => checked,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

// Whether a certificate names itself as its issuer: its issuer and its subject the same bytes (RFC 5280, 4.1).
fn self_signed(cert: &CertificateDer<'_>) -> bool {
    names(cert.as_ref()).is_some_and(|(issuer, subject)| issuer == subject)
}

// The issuer and the subject of a certificate in DER, each whole with its tag and length.
fn names(der: &[u8]) -> Option<(&[u8], &[u8])> {
    let (_, certificate, _) = element(der)?;
    let (_, tbs, _) = element(certificate)?;
    let mut rest = tbs;
    // The version, when it is there, is the element tagged [0].
    if rest.first() == Some(&0xa0) {
        rest = element(rest)?.2;
    }
    // The serial number, the algorithm of the signature, the issuer, the validity, and the subject.
    rest = element(rest)?.2;
    rest = element(rest)?.2;
    let (issuer, _, after) = element(rest)?;
    let after = element(after)?.2;
    let (subject, _, _) = element(after)?;
    Some((issuer, subject))
}

// The first element of DER: the whole of it, what it holds, and what follows it.
fn element(der: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let first = *der.get(1)?;
    let (length, head) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 {
            return None;
        }
        let bytes = der.get(2..2 + count)?;
        (bytes.iter().fold(0usize, |length, byte| (length << 8) | usize::from(*byte)), 2 + count)
    };
    let end = head.checked_add(length)?;
    Some((der.get(..end)?, der.get(head..end)?, der.get(end..)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_is_read_by_any_of_its_names_and_an_authority_raises_it() {
        let tls =
            |query: &str| Tls::of(&Address::parse(&format!("postgres://h/d?{query}"), &["postgres"], 5432).unwrap());
        assert_eq!(tls("").map(|tls| tls.mode), Ok(Mode::Disable));
        assert_eq!(tls("ssl-mode=PREFERRED").map(|tls| tls.mode), Ok(Mode::Prefer));
        assert_eq!(tls("sslmode=verify_identity").map(|tls| tls.mode), Ok(Mode::VerifyFull));
        assert_eq!(tls("sslmode=disable&sslrootcert=/ca.pem").map(|tls| tls.mode), Ok(Mode::VerifyFull));
        assert_eq!(tls("sslmode=verify-ca&sslrootcert=/ca.pem").map(|tls| tls.mode), Ok(Mode::VerifyCa));
        assert!(tls("sslmode=true").is_err());
    }

    #[test]
    fn a_certificate_that_signed_itself_is_known_by_its_names() {
        // An authority, and a certificate it signed, as openssl writes them.
        const AUTHORITY: &str = "-----BEGIN CERTIFICATE-----
MIIBhzCCAS2gAwIBAgIUMo8wYzkUDDYL5nYUB+SxSDNU40QwCgYIKoZIzj0EAwIw
GTEXMBUGA1UEAwwOU2tlbHB5IFRlc3QgQ0EwHhcNMjYxMjE2MTExNjU5WhcNMzYx
MjEzMTExNjU5WjAZMRcwFQYDVQQDDA5Ta2VscHkgVGVzdCBDQTBZMBMGByqGSM49
AgEGCCqGSM49AwEHA0IABJ4gkpxpxUf3mY2HtYvb7Lmp+x7Uffa5hx31DELWVNJb
HzuHxeL/CxZ8eYvXP5Bzz1GVv8c0PtbkPBf/FtU8l4mjUzBRMB0GA1UdDgQWBBQS
QOXLTwf6KZs2ikC5vzh+hBaTpTAfBgNVHSMEGDAWgBQSQOXLTwf6KZs2ikC5vzh+
hBaTpTAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0gAMEUCIQCxz0E+5ZTr
ySLMyuqFciXDu/F9uEn9bN9TauZP0dP2HAIgdoEDBCdZNYrkjt9jczWILkxHXdLd
tv+KNsd0+0uz+ds=
-----END CERTIFICATE-----";
        const SIGNED: &str = "-----BEGIN CERTIFICATE-----
MIIBLDCB0wIUap2mNXKion4gNW4AxmeVGyI+wrYwCgYIKoZIzj0EAwIwGTEXMBUG
A1UEAwwOU2tlbHB5IFRlc3QgQ0EwHhcNMjYxMjE2MTExNjU5WhcNMzYxMjEzMTEx
NjU5WjAZMRcwFQYDVQQDDA5kYi5za2VscHkudGVzdDBZMBMGByqGSM49AgEGCCqG
SM49AwEHA0IABA1mqbzfI0eMeCkWNzeji3t2EmQiNx5CGNkC6fQMwhH/6/yJs3jg
lZ/j3QQTXtQ5Z6CW+R/DkTG8iLFe4DRR/eowCgYIKoZIzj0EAwIDSAAwRQIhAMk8
k8IpnfITLagobzdkIZX49Yx6u7UYNAx5a1G5OF6aAiAp5Z/xM6DonWukyVdQ0coH
V0giWR5mIUofRSP9Ko34DQ==
-----END CERTIFICATE-----";
        let der = |pem: &str| CertificateDer::from_pem_slice(pem.as_bytes()).expect("it reads");
        assert!(self_signed(&der(AUTHORITY)));
        assert!(!self_signed(&der(SIGNED)));
        assert!(!self_signed(&CertificateDer::from(vec![0x30, 0x03, 0x02, 0x01])));
    }
}
