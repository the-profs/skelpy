//! The log handed to a new version (docs/design/updates.md): on a port of this machine that only the log's user can
//! learn, the new version asks this server to let go of the log, once the calls running have ended and it is on disk;
//! to take it back, when the new one could not open it; and to be done, when it could, after which this server stops
//! listening, sends on to the new one what came meanwhile, closes the windows so they connect to it, and ends.

use crate::connection::read_within;
use crate::page::CLUSTER_BYTES;
use crate::routes::{Answer, Shared, text};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::HeaderValue;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::watch;

/// How long a server that hands its log over waits for its calls to end, and the new one for its answer.
pub const HAND_OVER: Duration = Duration::from_secs(30);

/// Where a server stands in handing its log over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hand {
    /// It serves.
    Serving,
    /// It let go of the log, and waits to be told whether the new version took it: what comes is held.
    Handing,
    /// The new version took it: what comes is sent on to it.
    Done,
}

/// A request, once the server is not handing its log over: none when it was handed, and the request is to be sent on.
pub(crate) async fn settled(hand: &watch::Sender<Hand>) -> bool {
    let mut seen = hand.subscribe();
    loop {
        match *seen.borrow_and_update() {
            Hand::Serving => return true,
            Hand::Done => return false,
            Hand::Handing => {}
        }
        if seen.changed().await.is_err() {
            return true;
        }
    }
}

/// The control port, on this machine only.
pub(crate) async fn control(shared: Arc<Shared>, listener: tokio::net::TcpListener) {
    loop {
        let Ok((stream, _)) = listener.accept().await else { continue };
        let shared = shared.clone();
        tokio::spawn(async move {
            let service = service_fn(move |req| {
                let shared = shared.clone();
                async move { Ok::<_, std::convert::Infallible>(step(&shared, req).await) }
            });
            let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
        });
    }
}

// A step of handing the log over, each asked by the new version with the token of the lock.
async fn step(shared: &Arc<Shared>, req: Request<Incoming>) -> Answer {
    let token = req.headers().get("x-skelpy-operator").and_then(|value| value.to_str().ok());
    if req.method() != hyper::Method::POST || token != Some(shared.opts.operator_token.as_str()) {
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    let now = *shared.hand.borrow();
    match req.uri().path() {
        "/let-go" => {
            if now != Hand::Serving {
                return text(StatusCode::CONFLICT, "already handing over");
            }
            shared.hand.send_replace(Hand::Handing);
            // What runs ends first, and the log is on disk before it is let go of.
            if shared.handle.ask(super::host::Host::let_go).await.is_none() {
                return text(StatusCode::SERVICE_UNAVAILABLE, "the server stops");
            }
            text(StatusCode::OK, "ok")
        }
        "/resume" if now == Hand::Handing => {
            let log = shared.opts.log.clone().unwrap_or_default();
            let announce = shared.holder.clone();
            match shared.handle.ask(move |host| host.resume(&log, &announce)).await {
                Some(Ok(())) => {
                    shared.hand.send_replace(Hand::Serving);
                    text(StatusCode::OK, "ok")
                }
                Some(Err(why)) => {
                    let mut answer = Response::new(Full::new(Bytes::from(why)));
                    *answer.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
                    answer
                }
                None => text(StatusCode::SERVICE_UNAVAILABLE, "the server stops"),
            }
        }
        "/done" if now == Hand::Handing => {
            // It stops listening before it answers, so the new one listens on the port once it is told.
            if let Some(stop) = shared.stop.lock().ok().and_then(|mut stop| stop.take()) {
                let (stopped, listening) = stop;
                let _ = stopped.send(());
                let _ = listening.await;
            }
            shared.hand.send_replace(Hand::Done);
            // Each window connects again, to the new version, and sends again what it had not been answered.
            shared.handle.tell(|host| host.close_all(1012, "the server restarts"));
            // It ends once what it held has been sent on, and a moment after, so a reply on its way leaves; and once
            // each window has answered its close, or two seconds on, so no window finds its connection cut instead.
            let passing = shared.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                while passing.passing.load(Ordering::SeqCst) > 0 {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                let until = tokio::time::Instant::now() + Duration::from_secs(2);
                while super::live::OPEN.load(Ordering::SeqCst) > 0 && tokio::time::Instant::now() < until {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                std::process::exit(0);
            });
            text(StatusCode::OK, "ok")
        }
        "/resume" | "/done" => text(StatusCode::CONFLICT, "not handing over"),
        _ => text(StatusCode::NOT_FOUND, "no such step"),
    }
}

/// What came while this server handed its log over, sent to the new one on the same port. A window's socket is told to
/// connect again; it does, to the new one.
pub(crate) async fn pass_on(shared: &Arc<Shared>, req: Request<Incoming>) -> Answer {
    let restarts = || {
        let mut answer = text(StatusCode::SERVICE_UNAVAILABLE, "the server restarts");
        answer.headers_mut().insert("retry-after", HeaderValue::from_static("1"));
        answer
    };
    let upgrade = req.headers().get("upgrade").and_then(|value| value.to_str().ok());
    if upgrade.is_some_and(|word| word.eq_ignore_ascii_case("websocket")) {
        return restarts();
    }
    shared.passing.fetch_add(1, Ordering::SeqCst);
    let answer = send_on(shared, req).await.unwrap_or_else(restarts);
    shared.passing.fetch_sub(1, Ordering::SeqCst);
    answer
}

async fn send_on(shared: &Arc<Shared>, req: Request<Incoming>) -> Option<Answer> {
    let (parts, body) = req.into_parts();
    let body = read_within(body, CLUSTER_BYTES, HAND_OVER).await.ok()?;
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        // The new one listens a moment after this one stopped.
        let Ok(stream) = tokio::net::TcpStream::connect(&shared.reach).await else {
            if tokio::time::Instant::now() > until {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            continue;
        };
        // Over TLS when this server serves it: the new version serves the same certificate.
        let mut sender = if let Some(tls) = &shared.tls {
            let name = rustls::pki_types::ServerName::try_from("localhost").ok()?;
            sending(tls.to_self.connect(name, stream).await.ok()?).await?
        } else {
            sending(stream).await?
        };
        let mut forward = Request::builder().method(parts.method.clone()).uri(parts.uri.clone());
        for (name, value) in &parts.headers {
            forward = forward.header(name, value);
        }
        let forward = forward.body(Full::new(body.clone())).ok()?;
        let answer = sender.send_request(forward).await.ok()?;
        let (parts, body) = answer.into_parts();
        let body = body.collect().await.ok()?.to_bytes();
        return Some(Response::from_parts(parts, Full::new(body)));
    }
}

// A connection to send requests on.
async fn sending<S>(stream: S) -> Option<hyper::client::conn::http1::SendRequest<Full<Bytes>>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.ok()?;
    tokio::spawn(connection);
    Some(sender)
}

/// A step asked of the server that holds a log, on its control port, with the token of its lock: its status and what it
/// said, or none when it did not answer.
#[must_use]
pub fn ask_holder(control: u16, token: &str, step: &str) -> Option<(u16, String)> {
    use std::io::{Read as _, Write as _};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", control)).ok()?;
    stream.set_read_timeout(Some(HAND_OVER)).ok()?;
    let request = format!(
        "POST /{step} HTTP/1.1\r\nhost: 127.0.0.1:{control}\r\nx-skelpy-operator: {token}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    let answer = String::from_utf8_lossy(&answer);
    let (head, body) = answer.split_once("\r\n\r\n")?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some((status, body.to_string()))
}
