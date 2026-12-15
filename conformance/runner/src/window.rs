//! A window of the server a case started: a person's cookie, from the page as a browser gets it, and the socket a
//! window opens with it, through which it sends frames and is sent them, each a value's bytes (docs/spec/values.md).

use crate::case::Http;
use crate::http;
use std::net::TcpStream;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::{Message, WebSocket};

/// A window, open.
pub struct Window {
    socket: WebSocket<TcpStream>,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
    }
}

/// The cookie the page gives a new person, as a browser gets it before it opens a window.
pub fn new_person(base: &str) -> Result<String, String> {
    let page = http::request(
        base,
        &Http {
            method: "GET".to_string(),
            path: "/".to_string(),
            headers: std::collections::BTreeMap::new(),
            body: None,
            window: None,
        },
    )?;
    cookie_of(&page).ok_or_else(|| "the page gave no cookie".to_string())
}

/// The cookie an answer sets, as `name=value`.
pub fn cookie_of(answer: &http::Answer) -> Option<String> {
    answer
        .headers
        .iter()
        .find(|(name, _)| name == "set-cookie")
        .and_then(|(_, value)| value.split(';').next())
        .map(str::to_string)
}

/// Opens a window of the person a cookie names.
pub fn open(base: &str, cookie: &str) -> Result<Window, String> {
    let host = base.trim_start_matches("http://");
    let mut request = format!("ws://{host}/live").into_client_request().map_err(|err| err.to_string())?;
    let headers = request.headers_mut();
    headers.insert("origin", base.parse().map_err(|_| "an origin that is not a header")?);
    headers.insert("cookie", cookie.parse().map_err(|_| "a cookie that is not a header")?);
    let stream = TcpStream::connect(host.replacen("localhost", "127.0.0.1", 1))
        .map_err(|err| format!("connecting to {host}: {err}"))?;
    let (socket, _) = tungstenite::client(request, stream).map_err(|err| format!("opening the socket: {err}"))?;
    Ok(Window { socket })
}

impl Window {
    /// Sends a frame.
    pub fn send(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.socket.send(Message::Binary(bytes.into())).map_err(|err| format!("sending: {err}"))
    }

    /// The next frame the window is sent, waiting at most `limit`; a socket the server closes is said with its code.
    pub fn next(&mut self, limit: Duration) -> Result<Vec<u8>, String> {
        let until = Instant::now() + limit;
        loop {
            let left =
                until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()).ok_or("no frame came")?;
            self.socket.get_mut().set_read_timeout(Some(left)).map_err(|err| err.to_string())?;
            match self.socket.read() {
                Ok(Message::Binary(bytes)) => return Ok(bytes.to_vec()),
                Ok(Message::Close(frame)) => {
                    return Err(format!(
                        "the server closed the socket, {}",
                        frame.map_or_else(|| "with no code".to_string(), |f| format!("{}", u16::from(f.code)))
                    ));
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(err))
                    if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
                {
                    return Err("no frame came".to_string());
                }
                Err(err) => return Err(format!("reading: {err}")),
            }
        }
    }
}
