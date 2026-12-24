//! A service on this machine that a test asks instead of a real one, and that answers what the test says.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};

/// A request: its method, its path, its headers with their names in lower case, and its body.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// A header, by its name in lower case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(held, _)| held == name).map(|(_, value)| value.as_str())
    }

    // The request a connection carries, read to its last byte: a connection closed with a byte of it unread is reset,
    // and whoever sent it may lose the answer before they read it.
    fn read(stream: &std::net::TcpStream) -> Option<Request> {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let mut words = line.split_whitespace();
        let (method, path) = (words.next()?.to_string(), words.next()?.to_string());
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let Some((name, value)) = line.trim_end().split_once(':') else { break };
            headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
        }
        let mut request = Request { method, path, headers, body: Vec::new() };
        let length = request.header("content-length").map_or(Some(0), |length| length.parse().ok())?;
        request.body = vec![0; length];
        reader.read_exact(&mut request.body).ok()?;
        Some(request)
    }
}

/// What a service answers: a status, a header besides those every answer has, and a body.
pub struct Answer {
    pub status: u16,
    pub header: Option<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    /// A body that went well.
    pub fn fine(body: impl Into<Vec<u8>>) -> Answer {
        Answer { status: 200, header: None, body: body.into() }
    }
}

/// The port of a service that gives each request what `answer` says, or closes its connection when that is nothing.
/// Requests that come together are answered together.
///
/// # Panics
/// When this machine gives no port.
pub fn service(answer: impl Fn(&Request) -> Option<Answer> + Send + Sync + 'static) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    let answer = std::sync::Arc::new(answer);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let answer = answer.clone();
            std::thread::spawn(move || {
                let Some(Answer { status, header, body }) = Request::read(&stream).and_then(|asked| answer(&asked))
                else {
                    return;
                };
                let header = header.map(|(name, value)| format!("{name}: {value}\r\n")).unwrap_or_default();
                let head = format!(
                    "HTTP/1.1 {status} X\r\n{header}content-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
            });
        }
    });
    port
}
