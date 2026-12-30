//! The log handed to a new version (docs/design/updates.md): on a port of this machine that only the log's user can
//! learn, the new version asks this server to let go of the log, which it does once the calls that asked other systems
//! have ended and it is on disk; to take it back, when the new one could not open it; and to be done, when it could,
//! after which this server stops listening, sends on to the new one what came meanwhile, closes the windows so they
//! connect to it, and ends. The new version asks it all on one connection, which its end closes: when it closes before
//! the new version is done, this server takes the log back. Between the two, no other process takes the log. The
//! operator's route is answered on this port too, so a command of this machine reaches the server whichever address it
//! listens on, and whether or not it serves TLS. A server that hosts several nodes hands the log of each, and has let
//! go once it let go of them all.

use crate::connection::{HEAD_WAIT, read_within};
use crate::host::Host;
use crate::page::{CLUSTER_BYTES, OPERATOR};
use crate::routes::{Answer, Shared, text};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::HeaderValue;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use skelpy_runtime::log::lock::{Handing, Holder, serving};
use std::io::{BufRead as _, Read as _, Write as _};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

/// How long the new version waits for a step besides the letting go, and a server that ends for what it still answers.
const HAND_OVER: Duration = Duration::from_secs(30);

/// How long a server that is asked to let go of its log waits for the calls that asked other systems to end, and goes
/// on after when they did not: it serves meanwhile, so only the new version waits.
const LET_GO: Duration = Duration::from_mins(5);

/// How often a server looks whether the log is free, when it takes it back from a process that still ends.
const LOOK: Duration = Duration::from_millis(10);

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

// What a connection of the control port did: nothing yet, asked for the log and went on, or asked as a version of
// skelpy before the steps shared one connection does, a connection for each.
const NOTHING: u8 = 0;
const LET_GO_OF: u8 = 1;
const LET_GO_ALONE: u8 = 2;

/// The control port, on this machine only.
pub(crate) async fn control(shared: Arc<Shared>, listener: tokio::net::TcpListener) {
    loop {
        let Ok((stream, peer)) = listener.accept().await else {
            tokio::time::sleep(LOOK).await;
            continue;
        };
        let shared = shared.clone();
        tokio::spawn(async move {
            let did = Arc::new(AtomicU8::new(NOTHING));
            let (asked, doing) = (shared.clone(), did.clone());
            let service = service_fn(move |req: Request<Incoming>| {
                let (shared, did) = (asked.clone(), doing.clone());
                async move {
                    Ok::<_, std::convert::Infallible>(if req.uri().path() == OPERATOR {
                        crate::routes::answer(shared, req, peer).await
                    } else {
                        step(&shared, &did, &req).await
                    })
                }
            });
            let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
            // The one that asked for the log is gone: this server goes on when it had not said it is done. What it asked
            // last has run once this has.
            ran(&shared).await;
            match did.load(Ordering::SeqCst) {
                LET_GO_OF => take_back(&shared).await,
                LET_GO_ALONE => {
                    tokio::time::sleep(HAND_OVER).await;
                    take_back(&shared).await;
                }
                _ => {}
            }
        });
    }
}

// The logs given to a new version, each with which of the nodes hosted it is of, until that one is done or this server
// takes them back.
fn given(shared: &Shared) -> MutexGuard<'_, Vec<(usize, Handing)>> {
    shared.given.lock().unwrap_or_else(PoisonError::into_inner)
}

// Once every node hosted has run what it was told so far.
async fn ran(shared: &Shared) {
    for core in &shared.cores {
        let _ = core.handle.ask_always(|_| ()).await;
    }
}

// The logs taken back from a new version that gave them back, or ended before it said it was done, each once no process
// holds it. A log that was written meanwhile, or does not open, leaves this server without it, and it ends, to be
// started again on it.
async fn take_back(shared: &Arc<Shared>) {
    loop {
        let handing = given(shared).pop();
        // Another step takes them back already.
        let Some((at, handing)) = handing else { break };
        match handing.take_back() {
            Ok(Ok(lock)) => {
                shared.cores[at].handle.tell_always(move |host| {
                    if let Err(why) = host.resume(lock) {
                        stop(&why);
                    }
                });
                continue;
            }
            Ok(Err(handing)) => given(shared).push((at, handing)),
            Err(why) => stop(&why.to_string()),
        }
        tokio::time::sleep(LOOK).await;
    }
    // Each node has its log again once it ran what it was told, and the server serves.
    ran(shared).await;
    shared.hand.send_if_modified(|hand| {
        let handing = *hand == Hand::Handing;
        if handing {
            *hand = Hand::Serving;
        }
        handing
    });
    settled(&shared.hand).await;
}

/// A server that let go of its log and cannot have it again ends.
pub(crate) fn stop(why: &str) -> ! {
    eprintln!("the log could not be taken back, so this server stops: {why}");
    std::process::exit(1)
}

// A server that prepares to let go of its log goes on when the one that asked goes away before it did.
struct Asked<'s> {
    shared: &'s Shared,
    refused: bool,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        if !self.refused {
            for core in &self.shared.cores {
                core.handle.tell_always(Host::stay);
            }
        }
    }
}

// A step of handing the log over, each asked by the new version with the token of the lock.
async fn step(shared: &Arc<Shared>, did: &Arc<AtomicU8>, req: &Request<Incoming>) -> Answer {
    let header = |name: &str| req.headers().get(name).and_then(|value| value.to_str().ok());
    if req.method() != Method::POST || header("x-skelpy-operator") != Some(shared.opts.operator_token.as_str()) {
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    let now = *shared.hand.borrow();
    match req.uri().path() {
        "/let-go" => {
            let alone = header("connection").is_some_and(|word| word.eq_ignore_ascii_case("close"));
            let stops = || text(StatusCode::SERVICE_UNAVAILABLE, "the server stops");
            let (ready, mut readied) = tokio::sync::mpsc::unbounded_channel::<()>();
            // What the log is let go of for is no more once this is dropped: with the connection, or when it is late.
            let mut asked = Asked { shared, refused: false };
            for (at, core) in shared.cores.iter().enumerate() {
                let ready = ready.clone();
                let told = Box::new(move || {
                    let _ = ready.send(());
                });
                match core.handle.ask_always(move |host| host.prepare_to_leave(told)).await {
                    Some(true) => {}
                    Some(false) => {
                        // Another asked for it before, and is not kept from having it.
                        asked.refused = at == 0;
                        return text(StatusCode::CONFLICT, "already handing over");
                    }
                    None => return stops(),
                }
            }
            drop(ready);
            // Each node serves until none waits for another system, so they let go of their logs together, and what one
            // asks of another is answered until then.
            let until = tokio::time::Instant::now() + LET_GO;
            for _ in &shared.cores {
                match tokio::time::timeout_at(until, readied.recv()).await {
                    Ok(Some(())) => {}
                    Ok(None) => return stops(),
                    Err(_) => {
                        return text(
                            StatusCode::SERVICE_UNAVAILABLE,
                            "the calls that wait for other systems did not end in 5 minutes; it goes on, try again",
                        );
                    }
                }
            }
            // What comes from now on is held, until the new version says whether it took the logs; and the logs given
            // are taken back when the one that asked goes away before it says so.
            shared.hand.send_replace(Hand::Handing);
            did.store(if alone { LET_GO_ALONE } else { LET_GO_OF }, Ordering::SeqCst);
            for (at, core) in shared.cores.iter().enumerate() {
                let hand = shared.clone();
                // Said by the node itself, so a log it gave is known though no one waits for it any more.
                let let_go = move |host: &mut Host| host.let_go().map(|handing| given(&hand).push((at, handing)));
                match core.handle.ask_always(let_go).await {
                    Some(Ok(())) => {}
                    Some(Err(why)) => {
                        let line = format!("the log could not be let go of: {why}");
                        core.handle.tell_always(move |host| host.world.server_log(line));
                        // A node that let go of its log before this one could not takes it back.
                        take_back(shared).await;
                        return text(StatusCode::INTERNAL_SERVER_ERROR, "its disk refused; it goes on");
                    }
                    None => return stops(),
                }
            }
            text(StatusCode::OK, "ok")
        }
        "/resume" if now == Hand::Handing => {
            take_back(shared).await;
            text(StatusCode::OK, "ok")
        }
        "/done" if now == Hand::Handing => {
            // It stops listening before it answers, so the new one listens on the port once it is told.
            if let Some(stop) = shared.stop.lock().ok().and_then(|mut stop| stop.take()) {
                let (stopped, listening) = stop;
                let _ = stopped.send(());
                let _ = listening.await;
            }
            shared.hand.send_replace(Hand::Done);
            // The new one holds the log, and any command may ask it from now on.
            given(shared).clear();
            // Each window connects again, to the new version, and sends again what it had not been answered; and what was
            // held is let go of, each request then sent on.
            for core in &shared.cores {
                core.handle.tell_always(Host::done);
            }
            tokio::spawn(end(shared.clone()));
            text(StatusCode::OK, "ok")
        }
        "/resume" | "/done" => text(StatusCode::CONFLICT, "not handing over"),
        _ => text(StatusCode::NOT_FOUND, "no such step"),
    }
}

// The server that gave its log away ends once what it still answers is answered, within the time a request may take, and
// a moment after, so a reply on its way leaves; and once each window has answered its close, or two seconds on, so no
// window finds its connection cut instead.
async fn end(shared: Arc<Shared>) {
    tokio::time::sleep(Duration::from_millis(200)).await;
    let answered = async {
        while shared.answering.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let _ = tokio::time::timeout(HEAD_WAIT, answered).await;
    let closed = async {
        while super::live::OPEN.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), closed).await;
    std::process::exit(0);
}

/// The answer to a request that reaches a server whose log a new version took, and cannot be sent on to it.
pub(crate) fn restarts() -> Answer {
    let mut answer = text(StatusCode::SERVICE_UNAVAILABLE, "the server restarts");
    answer.headers_mut().insert("retry-after", HeaderValue::from_static("1"));
    answer
}

/// What came while this server handed its log over, sent to the new one on the same port, its body read when it is not
/// yet. A window's socket is told to connect again; it does, to the new one.
pub(crate) async fn pass_on(shared: &Shared, req: Request<Incoming>) -> Answer {
    let upgrade = req.headers().get("upgrade").and_then(|value| value.to_str().ok());
    if upgrade.is_some_and(|word| word.eq_ignore_ascii_case("websocket")) {
        return restarts();
    }
    let (parts, body) = req.into_parts();
    match read_within(body, CLUSTER_BYTES, HAND_OVER).await {
        Ok(body) => send_on(shared, Request::from_parts(parts, body)).await,
        Err(why) => crate::routes::unread(why),
    }
}

/// A request whose body was read, sent to the new version: its answer. The operator's goes to its own port on this
/// machine, where the token it holds, which the new version took over, is taken.
pub(crate) async fn send_on(shared: &Shared, req: Request<Bytes>) -> Answer {
    let operator = req.uri().path() == OPERATOR;
    let sent = async {
        let reach = if operator {
            let log = shared.log.clone()?;
            let held = tokio::task::spawn_blocking(move || serving(&log, HAND_OVER)).await.ok()??;
            format!("127.0.0.1:{}", held.control?)
        } else {
            shared.reach.clone()
        };
        // The new one listens a moment after this one stopped.
        let stream = loop {
            match tokio::net::TcpStream::connect(&reach).await {
                Ok(stream) => break stream,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        };
        // Over TLS when this server serves it: the new version serves the same certificate.
        let mut sender = if let Some(tls) = shared.tls.as_ref().filter(|_| !operator) {
            let name = rustls::pki_types::ServerName::try_from("localhost").ok()?;
            sending(tls.to_self.connect(name, stream).await.ok()?).await?
        } else {
            sending(stream).await?
        };
        let answer = sender.send_request(req.map(Full::new)).await.ok()?;
        let (parts, body) = answer.into_parts();
        let body = body.collect().await.ok()?.to_bytes();
        Some(Response::from_parts(parts, Full::new(body)))
    };
    tokio::time::timeout(HAND_OVER, sent).await.ok().flatten().unwrap_or_else(restarts)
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

/// The server that holds a log, asked for it by a new version: one connection to its control port, with the token of its
/// lock. The server takes its log back when the connection closes before it was told that the new version is done.
pub struct OldServer {
    stream: std::io::BufReader<std::net::TcpStream>,
    control: u16,
    token: String,
    // The server and its log, as they are said.
    who: String,
}

// Why a server did not answer a step: it took too long, or it ended, or closed the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unanswered {
    Late,
    Gone,
}

impl OldServer {
    /// The way to the server that holds a log, by what it says of itself.
    ///
    /// # Errors
    /// One that does not say where it is asked for its log, or does not answer.
    pub fn reach(held: &Holder, log: &str) -> Result<OldServer, String> {
        let (Some(control), Some(token)) = (held.control, held.token.clone()) else {
            return Err(format!(
                "{log} is held by process {}, which does not say where to ask it for the log: stop it, and start this one",
                held.pid
            ));
        };
        let who = format!("process {}, which holds {log},", held.pid);
        let stream = std::net::TcpStream::connect(("127.0.0.1", control))
            .map_err(|why| format!("{who} did not answer: {why}"))?;
        Ok(OldServer { stream: std::io::BufReader::new(stream), control, token, who })
    }

    /// The log let go of, once the calls that wait for other systems have ended, which may take minutes.
    ///
    /// # Errors
    /// When it did not let go of it, and goes on.
    pub fn let_go(&mut self) -> Result<(), String> {
        self.asked("let-go", "let go of it")
    }

    /// The log given back, which this process holds no more: the server goes on with it.
    ///
    /// # Errors
    /// When it does not answer.
    pub fn resume(&mut self) -> Result<(), String> {
        self.asked("resume", "take it back")
    }

    /// The server told that this process has the log, and is ready to serve it: it listens no more, and ends. One that
    /// ended by itself since it let go of the log listens no more either.
    ///
    /// # Errors
    /// When it does not answer.
    pub fn done(&mut self) -> Result<(), String> {
        match self.ask("done") {
            Err(Unanswered::Gone) => Ok(()),
            answer => self.said(answer, "end"),
        }
    }

    fn asked(&mut self, step: &str, does: &str) -> Result<(), String> {
        let answer = self.ask(step);
        self.said(answer, does)
    }

    fn said(&self, answer: Result<(u16, String), Unanswered>, does: &str) -> Result<(), String> {
        match answer {
            Ok((200..=299, _)) => Ok(()),
            Ok((_, said)) => Err(format!("{} did not {does}: {said}", self.who)),
            Err(Unanswered::Late) => Err(format!("{} did not answer in time", self.who)),
            Err(Unanswered::Gone) => Err(format!("{} ended before it answered", self.who)),
        }
    }

    // A step asked of it, `let-go`, `resume`, or `done`: its status and what it said, or why it did not answer.
    fn ask(&mut self, step: &str) -> Result<(u16, String), Unanswered> {
        let wait = if step == "let-go" { LET_GO + HAND_OVER } else { HAND_OVER };
        self.exchange(step, wait).map_err(|why| match why.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => Unanswered::Late,
            _ => Unanswered::Gone,
        })
    }

    fn exchange(&mut self, step: &str, wait: Duration) -> std::io::Result<(u16, String)> {
        let unread = || std::io::Error::from(std::io::ErrorKind::InvalidData);
        self.stream.get_ref().set_read_timeout(Some(wait))?;
        let request = format!(
            "POST /{step} HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nx-skelpy-operator: {}\r\ncontent-length: 0\r\n\r\n",
            self.control, self.token
        );
        self.stream.get_mut().write_all(request.as_bytes())?;
        let (mut status, mut length) = (None, 0);
        loop {
            let mut line = String::new();
            if self.stream.read_line(&mut line)? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            match (status, line.split_once(':')) {
                (None, _) => {
                    let said = line.split(' ').nth(1).and_then(|said| said.parse().ok());
                    status = Some(said.ok_or_else(unread)?);
                }
                (Some(_), Some((name, value))) if name.eq_ignore_ascii_case("content-length") => {
                    length = value.trim().parse().map_err(|_| unread())?;
                }
                _ => {}
            }
        }
        let mut body = vec![0; length];
        self.stream.read_exact(&mut body)?;
        Ok((status.ok_or_else(unread)?, String::from_utf8_lossy(&body).into_owned()))
    }
}
