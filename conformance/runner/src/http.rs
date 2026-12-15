//! A request to the server a case started, over HTTP/1.1 on a socket of this machine, with nothing between: the case
//! sees the status, the headers, and the body as the server wrote them.

use crate::case::Http;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// What the server answered.
pub struct Answer {
    /// Its status.
    pub status: u16,
    /// Its headers, each name in small letters.
    pub headers: Vec<(String, String)>,
    /// Its body, whole.
    pub body: Vec<u8>,
}

/// Sends the request to the server at `base` and reads its answer whole.
pub fn request(base: &str, http: &Http) -> Result<Answer, String> {
    let host = base.trim_start_matches("http://").trim_end_matches('/');
    let target = host.replacen("localhost", "127.0.0.1", 1);
    let mut stream = TcpStream::connect(&target).map_err(|err| format!("connecting to {target}: {err}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(30))).map_err(|err| err.to_string())?;
    let body = http.body.clone().unwrap_or_default();
    let mut head = format!("{} {} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n", http.method, http.path);
    // `{{base}}` in a header is the server's address, as a window's origin is.
    for (name, value) in &http.headers {
        let _ = write!(head, "{name}: {}\r\n", value.replace("{{base}}", base));
    }
    if http.body.is_some() || !matches!(http.method.as_str(), "GET" | "HEAD") {
        let _ = write!(head, "content-length: {}\r\n", body.len());
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body.as_bytes()))
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|err| format!("reading the answer: {err}"))?;
    parse(&raw)
}

fn parse(raw: &[u8]) -> Result<Answer, String> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("an answer without the end of its head")?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("no status in {status_line:?}"))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let rest = &raw[end + 4..];
    let chunked =
        headers.iter().any(|(name, value)| name == "transfer-encoding" && value.eq_ignore_ascii_case("chunked"));
    let body = if chunked { unchunked(rest)? } else { rest.to_vec() };
    Ok(Answer { status, headers, body })
}

// A body sent in chunks, each its size in hex, its bytes, and a line's end, to a chunk of size 0.
fn unchunked(mut rest: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let line = rest.windows(2).position(|w| w == b"\r\n").ok_or("a chunk without its size")?;
        let size_text = String::from_utf8_lossy(&rest[..line]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| format!("a chunk's size {size_text:?}"))?;
        rest = &rest[line + 2..];
        if size == 0 {
            return Ok(body);
        }
        if rest.len() < size + 2 {
            return Err("a chunk cut short".to_string());
        }
        body.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_with_its_length_or_in_chunks() {
        let plain = parse(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\nok").unwrap();
        assert_eq!((plain.status, plain.body.as_slice()), (200, b"ok".as_slice()));
        assert_eq!(plain.headers[0], ("content-type".to_string(), "text/plain".to_string()));
        let chunks =
            parse(b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nnot\r\n6\r\n found\r\n0\r\n\r\n")
                .unwrap();
        assert_eq!((chunks.status, chunks.body.as_slice()), (404, b"not found".as_slice()));
    }
}
