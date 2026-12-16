//! What the clients of databases share: the address of a server, the connection to it, base64, and the reading of the
//! bytes a server sends.

use std::fmt::Write as _;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// How long a connection is waited for, and how long the server is waited for an answer.
const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_mins(1);

/// A connection to the server of an address, which answers in time or fails: each place the name of its host gives is
/// tried in turn, as `localhost` may be `::1` and `127.0.0.1` and the server listen on one of them.
///
/// # Errors
/// A host that is not found, or a server that is not there or did not answer in time, as the first build says it.
pub fn dial(address: &Address) -> Result<TcpStream, String> {
    let places: Vec<_> =
        (address.host.as_str(), address.port).to_socket_addrs().map_err(|err| err.to_string())?.collect();
    if places.is_empty() {
        return Err(format!("{} is not found", address.host));
    }
    let stream = places
        .iter()
        .find_map(|place| TcpStream::connect_timeout(place, CONNECT).ok())
        .ok_or_else(|| "Failed to connect".to_string())?;
    stream.set_read_timeout(Some(ANSWER)).map_err(|err| err.to_string())?;
    stream.set_nodelay(true).map_err(|err| err.to_string())?;
    Ok(stream)
}

/// A server's address as a program's secret gives it, `postgres://user:password@host:5432/name?sslmode=require`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// Who connects.
    pub user: String,
    /// Their password, empty when none.
    pub password: String,
    /// The host.
    pub host: String,
    /// The port.
    pub port: u16,
    /// The database.
    pub database: String,
    /// What the address asks of the connection after `?`, each a name and a value.
    pub options: Vec<(String, String)>,
}

impl Address {
    /// An address read, with the port a scheme has when none is said.
    ///
    /// # Errors
    /// An address of another scheme, or one that does not read.
    pub fn parse(text: &str, schemes: &[&str], port: u16) -> Result<Address, String> {
        let (scheme, rest) =
            text.split_once("://").ok_or_else(|| "the address of the database is not a URL".to_string())?;
        if !schemes.contains(&scheme) {
            return Err(format!("the address of the database is {scheme}://, where {}:// is asked for", schemes[0]));
        }
        let (rest, query) = rest.split_once('?').map_or((rest, ""), |(rest, query)| (rest, query));
        let (authority, database) = rest.split_once('/').map_or((rest, ""), |(authority, path)| (authority, path));
        let (credentials, host) = authority.rsplit_once('@').map_or(("", authority), |(who, host)| (who, host));
        let (user, password) =
            credentials.split_once(':').map_or((credentials, ""), |(user, password)| (user, password));
        let (host, port) = match host.rsplit_once(':') {
            Some((host, number)) if !host.ends_with(']') || host.starts_with('[') => {
                (host, number.parse::<u16>().map_err(|_| format!("{number} is not a port"))?)
            }
            _ => (host, port),
        };
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let options = query
            .split('&')
            .filter(|part| !part.is_empty())
            .map(|part| {
                let (name, value) = part.split_once('=').unwrap_or((part, ""));
                (decode(name), decode(value))
            })
            .collect();
        Ok(Address {
            user: decode(user),
            password: decode(password),
            host: if host.is_empty() { "localhost".into() } else { decode(host) },
            port,
            database: decode(database),
            options,
        })
    }

    /// What the address asks of an option, `sslmode`.
    #[must_use]
    pub fn option(&self, name: &str) -> Option<&str> {
        self.options.iter().find(|(held, _)| held == name).map(|(_, value)| value.as_str())
    }
}

// A part of a URL with its `%xx` read.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 2 < bytes.len() + 1
            && let Some(byte) = text.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Bytes in base64, with its padding.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for at in 0..4 {
            if at <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * at)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The bytes of base64; none when it is not base64.
#[must_use]
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|c| *c != b'=') {
        let value = u32::try_from(ALPHABET.iter().position(|letter| *letter == c)?).ok()?;
        held = (held << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((held >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

/// Bytes in hex, small letters.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The bytes a message of a server holds, read from the start.
pub struct Reader<'b> {
    bytes: &'b [u8],
    at: usize,
}

impl<'b> Reader<'b> {
    /// A reader of a message's body.
    #[must_use]
    pub fn new(bytes: &'b [u8]) -> Reader<'b> {
        Reader { bytes, at: 0 }
    }

    /// The next byte.
    ///
    /// # Errors
    /// A message that ends before it.
    pub fn byte(&mut self) -> Result<u8, String> {
        let byte = *self.bytes.get(self.at).ok_or_else(short)?;
        self.at += 1;
        Ok(byte)
    }

    /// The next `n` bytes.
    ///
    /// # Errors
    /// A message that ends before them.
    pub fn take(&mut self, n: usize) -> Result<&'b [u8], String> {
        let end = self.at.checked_add(n).filter(|end| *end <= self.bytes.len()).ok_or_else(short)?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    /// The bytes up to a zero, which is passed over.
    ///
    /// # Errors
    /// A message with no zero after them.
    pub fn until_zero(&mut self) -> Result<&'b [u8], String> {
        let end = self.bytes[self.at..].iter().position(|byte| *byte == 0).ok_or_else(short)? + self.at;
        let taken = &self.bytes[self.at..end];
        self.at = end + 1;
        Ok(taken)
    }

    /// What is left.
    #[must_use]
    pub fn rest(&mut self) -> &'b [u8] {
        let rest = &self.bytes[self.at..];
        self.at = self.bytes.len();
        rest
    }

    /// Whether nothing is left.
    #[must_use]
    pub fn done(&self) -> bool {
        self.at >= self.bytes.len()
    }
}

fn short() -> String {
    "the server sent a message shorter than it says".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_there_and_back() {
        for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(unbase64(&base64(text.as_bytes())).as_deref(), Some(text.as_bytes()));
        }
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fo"), "Zm8=");
    }

    #[test]
    fn an_address_is_read_with_its_parts() {
        let address = Address::parse(
            "postgres://postgres:sk%40y@127.0.0.1:5433/shop?sslmode=require",
            &["postgres", "postgresql"],
            5432,
        )
        .expect("it reads");
        assert_eq!(
            (
                address.user.as_str(),
                address.password.as_str(),
                address.host.as_str(),
                address.port,
                address.database.as_str()
            ),
            ("postgres", "sk@y", "127.0.0.1", 5433, "shop")
        );
        assert_eq!(address.option("sslmode"), Some("require"));
        assert_eq!(Address::parse("mysql://root@db/x", &["mysql"], 3306).expect("it reads").port, 3306);
    }
}
