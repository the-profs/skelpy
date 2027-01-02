//! What the server answers on each route (docs/spec/protocols.md, "The routes"): the page and what it loads, a window's
//! socket, the page of the person of a device and its posts, the operator, and the gates. Each answer is the first
//! build's, byte for byte, with its headers.

use crate::Options;
use crate::cluster::{self, Link, OTHERS_WAIT, SignedOut};
use crate::compiled::{self, Packed};
use crate::connection::{Unread, read_whole, source_of};
use crate::hand::{self, Hand};
use crate::host::{Ended, Handle};
use crate::live;
use crate::nodes::copies_in;
use crate::page::{
    self, ACCOUNT_BYTES, ACCOUNT_PAGE, KEPT_ASKED, KEPT_PAGE_HEADERS, OPERATOR_BYTES, PAGE_HEADERS, PAGE_SAID,
    asset_headers, cookie_token, same_origin, session_cookie,
};
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderValue, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use skelpy_core::bounds::MESSAGE_BYTES;
use skelpy_core::hash::sha256_hex;
use skelpy_core::url::decode_component;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec};
use skelpy_runtime::log::lock::Handing;
use skelpy_runtime::log::restore::Replaced;
use skelpy_runtime::world::Outcome;
use skelpy_runtime::world::operator::{READS, Stamp, asked_of, operator_joined, read_name};
use skelpy_runtime::world::serve::{Joined, token_key};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

/// An answer.
pub(crate) type Answer = Response<Full<Bytes>>;

/// What every request of a server shares: the way to the world, how it was started, and whether it said once that its
/// cookie cannot be `Secure` over plain http.
pub(crate) struct Shared {
    /// The nodes this server hosts: one, unless it is given several.
    pub(crate) cores: Vec<Core>,
    /// The one a new device is given a token of next, each in turn, so the windows are spread among them.
    pub(crate) next: AtomicUsize,
    pub(crate) opts: Arc<Options>,
    pub(crate) warned_plain: AtomicBool,
    /// Where the server stands in handing its log to a new version.
    pub(crate) hand: tokio::sync::watch::Sender<Hand>,
    /// How to stop listening, and the task that listens, which ends when it has.
    pub(crate) stop: std::sync::Mutex<Option<(tokio::sync::oneshot::Sender<()>, tokio::task::JoinHandle<()>)>>,
    /// The requests not answered yet.
    pub(crate) answering: AtomicUsize,
    /// Where the new version listens: this server's own address, or this machine's when it listens on every one.
    pub(crate) reach: String,
    /// The log of the first node hosted, whose lock says where this server is asked.
    pub(crate) log: Option<std::path::PathBuf>,
    /// The logs given to a new version, each with which of the nodes hosted it is of, until that one is done or this
    /// server takes them back.
    pub(crate) given: std::sync::Mutex<Vec<(usize, Handing)>>,
    /// TLS, when the server serves it.
    pub(crate) tls: Option<Arc<crate::tls::Served>>,
    /// The files the views import that a built server holds compressed, by their addresses, each from when it was
    /// first asked for: what is at an address never changes there.
    pub(crate) assets: std::sync::Mutex<std::collections::HashMap<String, Packed>>,
}

/// A node this server hosts: the thread of its world, and, when the program runs on many nodes, its way to the others.
#[derive(Clone)]
pub(crate) struct Core {
    pub(crate) handle: Handle,
    pub(crate) link: Option<Arc<Link>>,
}

impl Shared {
    /// The first of the nodes hosted, for what any of them answers alike: the program, its page, what an operator asks,
    /// and what the server says in its log.
    pub(crate) fn first(&self) -> &Core {
        &self.cores[0]
    }

    /// The node the windows of a device are on: the one its account is on, when this server hosts it, so nothing is
    /// asked of another to know its person; and else one of those hosted, the same each time.
    pub(crate) fn core_of(&self, token: &str) -> &Core {
        let Some(link) = self.first().link.as_ref().filter(|_| self.cores.len() > 1) else { return self.first() };
        let key = token_key(token);
        let home = link.account_node(&key);
        let hosts = |core: &&Core| core.link.as_ref().is_some_and(|link| link.own == home);
        self.cores.iter().find(hosts).unwrap_or_else(|| {
            let spread = key.bytes().fold(0usize, |sum, byte| sum.wrapping_mul(31).wrapping_add(usize::from(byte)));
            &self.cores[spread % self.cores.len()]
        })
    }

    // The node a new device is given a token of, whose account is then on it.
    fn next_core(&self) -> &Core {
        &self.cores[self.next.fetch_add(1, Ordering::Relaxed) % self.cores.len()]
    }

    // Whether another server sends this one what its nodes say.
    fn takes_nodes(&self) -> bool {
        self.first().link.as_ref().is_some_and(|link| link.networked())
    }
}

// A request counted among those not answered yet, until it is.
struct Answering<'s>(&'s AtomicUsize);

impl<'s> Answering<'s> {
    fn new(count: &'s AtomicUsize) -> Answering<'s> {
        count.fetch_add(1, Ordering::SeqCst);
        Answering(count)
    }
}

impl Drop for Answering<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

// What an answer says of a request the world did not run, as the server gave its log to a new version meanwhile: it is
// sent on to that one, when it may be.
#[derive(Clone, Copy)]
struct NotRun;

/// The answer to a request, from the address of its socket.
pub(crate) async fn answer(shared: Arc<Shared>, req: Request<Incoming>, peer: SocketAddr) -> Answer {
    let _answering = Answering::new(&shared.answering);
    // While the log is handed to a new version, what comes waits; once it took the log, it is sent on to it.
    if !hand::settled(&shared.hand).await {
        return hand::pass_on(&shared, req).await;
    }
    // What a request says besides its body is kept until it is answered: one that was being read as the log was let go
    // of is sent on too. What another node sends is not: that node sends it again.
    let kept = |body: Bytes| {
        let mut again = Request::new(body);
        *again.method_mut() = req.method().clone();
        *again.uri_mut() = req.uri().clone();
        *again.headers_mut() = req.headers().clone();
        again
    };
    let path = req.uri().path();
    let most = if *req.method() != Method::POST || (shared.takes_nodes() && path.starts_with(cluster::ROUTES)) {
        None
    } else if path.strip_prefix(page::GATES).is_some_and(|rest| rest.starts_with('/')) {
        Some(MESSAGE_BYTES)
    } else if path == page::OPERATOR {
        Some(OPERATOR_BYTES)
    } else if path.strip_prefix(page::ACCOUNT).is_some_and(|rest| rest.starts_with('/')) {
        Some(ACCOUNT_BYTES)
    } else {
        None
    };
    let (again, answer) = match most {
        Some(most) => {
            let again = kept(Bytes::new());
            let body = match read_whole(req.into_body(), most).await {
                Ok(body) => body,
                Err(why) => return unread(why),
            };
            let again = again.map(|_| body);
            let answer = posted(&shared, &again, peer).await;
            (again, answer)
        }
        None => (kept(Bytes::new()), read_or_opened(&shared, req, peer).await),
    };
    if answer.extensions().get::<NotRun>().is_some() && !hand::settled(&shared.hand).await {
        if again.uri().path() == page::LIVE {
            return hand::restarts();
        }
        return hand::send_on(&shared, again).await;
    }
    answer
}

// A post of a route that takes one, its body read: a gate's message, the operator, or the person of a device.
async fn posted(shared: &Arc<Shared>, req: &Request<Bytes>, peer: SocketAddr) -> Answer {
    if let Some(refused) = refused_name(shared, req) {
        return refused;
    }
    let path = req.uri().path();
    if path == page::OPERATOR {
        return operator(shared, req, peer).await;
    }
    if let Some(gate) = path.strip_prefix(page::GATES).and_then(|rest| rest.strip_prefix('/')) {
        return deliver(shared, req, decode_component(gate).unwrap_or_default()).await;
    }
    let step = path.strip_prefix(page::ACCOUNT).and_then(|rest| rest.strip_prefix('/')).unwrap_or("");
    account(shared, req, peer, step).await
}

// `skelpy dev` is reached by a browser that opens any site too: one whose name was given this machine's address is no
// page of this server's, though its origin and the host it asks are the same.
fn refused_name<B>(shared: &Shared, req: &Request<B>) -> Option<Answer> {
    let refused = !shared.opts.embedded
        && !shared.opts.trust_proxy
        && page::rebound(header(req, "host"), shared.opts.hostname.as_deref());
    refused.then(|| {
        text(
            StatusCode::FORBIDDEN,
            "skelpy dev answers to localhost, to an address, or to the name --host gives it; behind a proxy, set SKELPY_TRUST_PROXY=1",
        )
    })
}

// What another node of the cluster sends, a window's socket, and what is read.
async fn read_or_opened(shared: &Arc<Shared>, mut req: Request<Incoming>, peer: SocketAddr) -> Answer {
    if let Some(refused) = refused_name(shared, &req) {
        return refused;
    }
    let path = req.uri().path().to_string();
    let method = req.method().clone();
    // What another node of the cluster sends: a message, a copy of its state, its windows, a call of a domain this one
    // holds, or what the accounts here are asked. The windows here are told what it changed.
    if shared.takes_nodes() && path.starts_with(cluster::ROUTES) {
        return cluster::route(shared, req).await;
    }
    if path == page::LIVE {
        return live_socket(shared, &mut req, peer).await;
    }
    if path == page::ACCOUNT && method == Method::GET {
        let Some((token, fresh)) = device(shared, &req).await else { return stopped() };
        let page = Packed::plain(ACCOUNT_PAGE.to_string());
        return page_answer(&req, &page, fresh.then(|| session_cookie(&token, secure(shared, &req))));
    }
    // What is left is read, the page, its runtime, its look, and its files: a request that would change something here
    // is not one the server knows.
    if method != Method::GET && method != Method::HEAD {
        let mut answer = text(StatusCode::METHOD_NOT_ALLOWED, "not allowed");
        answer.headers_mut().insert("allow", HeaderValue::from_static("GET, HEAD"));
        return answer;
    }
    read(shared, &req, path).await
}

// What is read: the runtime, a file a view imports, a stylesheet, a screen, and else the page.
async fn read(shared: &Arc<Shared>, req: &Request<Incoming>, path: String) -> Answer {
    if path == page::RUNTIME {
        return runtime_answer(req, &page::RUNTIME_JS, "text/javascript");
    }
    if path == page::MODULE {
        return runtime_answer(req, &page::RUNTIME_WASM, "application/wasm");
    }
    if path == page::ZONES_AT {
        return runtime_answer(req, &page::ZONES, "text/plain");
    }
    // The runtime of another build, which a page read before this one may still name: not the page, which is no script.
    if path.starts_with("/runtime.") {
        return text(StatusCode::NOT_FOUND, "not found");
    }
    // A file a view imports, at an address with the hash of its bytes: served while it still has them.
    if path.starts_with(&format!("{}/", page::ASSETS)) {
        let packed = shared.assets.lock().ok().and_then(|held| held.get(&path).cloned());
        if let Some(packed) = packed {
            return packed_answer(req, &packed, &asset_headers(&path));
        }
        let files = shared.opts.files.clone();
        let asked = path.clone();
        let read = shared.first().handle.ask(move |host| host.world.program().assets.get(&asked).cloned());
        let file = read.await.flatten();
        let bytes = file.and_then(|file| files.0.bytes(&file).ok().flatten());
        let Some(bytes) = bytes.filter(|bytes| path.contains(&format!(".{}.", &sha256_hex(bytes)[..12]))) else {
            return text(StatusCode::NOT_FOUND, "not found");
        };
        // A built server compresses a text once, the first time it is asked for, and not where requests are answered.
        if shared.opts.embedded && page::asset_packs(&path) {
            let Ok(packed) = tokio::task::spawn_blocking(move || Packed::of(&bytes)).await else {
                return stopped();
            };
            if let Ok(mut held) = shared.assets.lock() {
                held.insert(path.clone(), packed.clone());
            }
            return packed_answer(req, &packed, &asset_headers(&path));
        }
        return with_headers(Response::new(Full::new(Bytes::from(bytes))), &asset_headers(&path));
    }
    // What the page holds at the address: a stylesheet, a module of its compiled screens, or the page itself, as it
    // is asked at the address of that screen.
    let held = shared.first().handle.ask({
        let path = path.clone();
        move |host| {
            let page = host.page();
            if let Some((_, sheet)) = page.sheets.iter().find(|(href, _)| *href == path) {
                return Held::Sheet(sheet.clone());
            }
            if compiled::is_module(&path) {
                let module = decode_component(&path)
                    .and_then(|path| page.compiled.as_ref().and_then(|compiled| compiled.module(&path)))
                    .map(|(module, kind)| (module.clone(), kind));
                return module.map_or(Held::Nothing, |(module, kind)| Held::Module(module, kind));
            }
            Held::Page(page.html_at(host.world.screen_at(&path).as_deref()).clone())
        }
    });
    let html = match held.await {
        Some(Held::Sheet(sheet)) => {
            return packed_answer(req, &sheet, &[("content-type", "text/css"), ("cache-control", "no-store")]);
        }
        Some(Held::Module(module, kind)) => return kept_answer(req, &module, kind),
        // The module of a page of another version, which a page names that a browser kept and showed without asking:
        // that page is loaded again.
        Some(Held::Nothing) if compiled::is_front(&path) => {
            let stale = Response::new(Full::new(Bytes::from_static(compiled::STALE_FRONT.as_bytes())));
            let headers = [
                ("content-type", "text/javascript"),
                ("cache-control", "no-store"),
                ("x-content-type-options", "nosniff"),
            ];
            return with_headers(stale, &headers);
        }
        // Another module of another version, which a page read before this one may still name: not the page.
        Some(Held::Nothing) => return text(StatusCode::NOT_FOUND, "not found"),
        Some(Held::Page(html)) => html,
        None => return stopped(),
    };
    if let Some(screen) = path.strip_prefix(page::SCREENS).and_then(|rest| rest.strip_prefix('/')) {
        let Some(name) = decode_component(screen.strip_suffix(".bin").unwrap_or(screen)) else {
            return text(StatusCode::BAD_REQUEST, "bad request");
        };
        let payload = shared
            .first()
            .handle
            .ask(move |host| host.world.program().screens.contains(&name).then(|| host.world.screen_payload(&name)))
            .await
            .flatten();
        let Some(bytes) = payload.and_then(|payload| codec::encode(&payload).ok()) else {
            return text(StatusCode::NOT_FOUND, "no such screen");
        };
        return with_headers(
            Response::new(Full::new(Bytes::from(bytes))),
            &[("content-type", "application/octet-stream")],
        );
    }
    let Some((token, fresh)) = device(shared, req).await else { return stopped() };
    page_answer(req, &html, fresh.then(|| session_cookie(&token, secure(shared, req))))
}

// What a page holds at an address.
enum Held {
    Sheet(Packed),
    Module(Packed, &'static str),
    Page(Packed),
    Nothing,
}

// A message of another system through a gate: signed with the gate's secret, run once for each key, and answered so its
// sender knows whether to send it again: 200 when it ran, was taken before, or was refused for good; 403 when it is not
// signed so; 400 when it does not say what to call; 503 when it may be sent again later.
async fn deliver(shared: &Arc<Shared>, req: &Request<Bytes>, gate: String) -> Answer {
    let signature = header(req, "x-skelpy-signature").unwrap_or("").to_string();
    let body = String::from_utf8_lossy(req.body()).into_owned();
    let core = shared.first();
    let Some(delivered) = core.handle.ask(move |host| host.deliver(&gate, &body, &signature)).await else {
        return stopped();
    };
    match (delivered, &core.link) {
        (Ok(answered), _) => {
            let Ok((Ended { outcome, .. }, duplicate, why)) = answered.await else { return stopped() };
            gate_answer(&outcome, duplicate, why.as_deref())
        }
        // On a node of a cluster, a message whose effect's domain another node holds is taken there, once for its key.
        (Err(away), Some(link)) => {
            let (outcome, duplicate, why) = link.forward_gate(&core.handle, away).await;
            gate_answer(&outcome, duplicate, why.as_deref())
        }
        (Err(_), None) => stopped(),
    }
}

// A window's socket: from a page of this server only, within the share of sockets its address and its person hold.
async fn live_socket(shared: &Arc<Shared>, req: &mut Request<Incoming>, peer: SocketAddr) -> Answer {
    if !same_origin(header(req, "origin"), header(req, "host")) {
        return text(StatusCode::FORBIDDEN, "origin");
    }
    let Some((token, fresh)) = device(shared, req).await else { return stopped() };
    let address = address_of(shared, req, peer);
    // The window is of the node its device's account is on, when this server hosts it.
    let core = shared.core_of(&token);
    // On a node of a cluster, whether the device has a person, asked of the node of its account, which makes one only once
    // the device is let in: a cookie made up is a person new to the cluster, and counted as one of its address.
    let Some(known) = account_known(core, &token, false).await else { return no_node() };
    let admitted = {
        let (token, address) = (token.clone(), address.clone());
        core.handle.ask(move |host| host.world.admit(&address, &token)).await
    };
    let Some(admitted) = admitted else { return stopped() };
    if !admitted {
        return text(StatusCode::TOO_MANY_REQUESTS, "quota");
    }
    if !fresh && !known && account_known(core, &token, true).await.is_none() {
        core.handle.tell(move |host| host.world.leave(&address, &token));
        return no_node();
    }
    let upgrade = header(req, "upgrade").is_some_and(|word| word.eq_ignore_ascii_case("websocket"));
    let version = header(req, SEC_WEBSOCKET_VERSION.as_str()) == Some("13");
    let Some(key) = req.headers().get(SEC_WEBSOCKET_KEY).filter(|_| upgrade && version).cloned() else {
        let (token, address) = (token.clone(), address.clone());
        core.handle.tell(move |host| host.world.leave(&address, &token));
        return text(StatusCode::BAD_REQUEST, "upgrade failed");
    };
    let cookie = fresh.then(|| session_cookie(&token, secure(shared, req)));
    // The version of the page, which the socket of a page that holds it says after the `?` of its address; no more
    // of it is kept than a version is long.
    let page = req.uri().query().filter(|said| !said.is_empty()).map(|said| said.chars().take(PAGE_SAID).collect());
    let upgrading = hyper::upgrade::on(req);
    let handle = core.handle.clone();
    let slow = shared.opts.slow;
    tokio::spawn(async move {
        let Ok(upgraded) = upgrading.await else {
            handle.tell(move |host| host.world.leave(&address, &token));
            return;
        };
        let config =
            WebSocketConfig::default().max_message_size(Some(MESSAGE_BYTES)).max_frame_size(Some(MESSAGE_BYTES));
        let ws = WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, Some(config)).await;
        live::run(ws, handle, token, address, page, slow).await;
    });
    let mut answer = Response::new(Full::new(Bytes::new()));
    *answer.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let headers = answer.headers_mut();
    headers.insert("upgrade", HeaderValue::from_static("websocket"));
    headers.insert("connection", HeaderValue::from_static("Upgrade"));
    if let Ok(accept) = HeaderValue::from_str(&derive_accept_key(key.as_bytes())) {
        headers.insert(SEC_WEBSOCKET_ACCEPT, accept);
    }
    if let Some(cookie) = cookie.and_then(|cookie| HeaderValue::from_str(&cookie).ok()) {
        headers.insert("set-cookie", cookie);
    }
    answer
}

// The operator's route: a call signed with an operator key, from anywhere; anything else from this machine, with the
// token in the log's lock, which only its user can read.
async fn operator(shared: &Arc<Shared>, req: &Request<Bytes>, peer: SocketAddr) -> Answer {
    let given = header(req, "x-skelpy-operator");
    let Ok(asked) = codec::decode(req.body()) else { return text(StatusCode::BAD_REQUEST, "bad request") };
    let stamp = asked.field("stamp").and_then(Stamp::of);
    let local = peer.ip().is_loopback()
        && shared.opts.log.is_some()
        && given.is_some_and(|given| given == shared.opts.operator_token);
    if stamp.is_none() && !local {
        shared.first().handle.tell(|host| {
            host.world
                .server_log("refused a request of an operator, with neither a signature nor this machine's token");
        });
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    // A read of an agent: on this machine with the token, and from another with a stamp that signs the read and its
    // arguments, as a call's signs the effect.
    if let Some(read) = asked.field("read") {
        return operator_read(shared, &asked, read, stamp, local).await;
    }
    // What is not a call of an effect, a copy of the log, or a code for the operator's window is asked only from this
    // machine. A stamp signs an effect and its arguments, and is checked when the effect runs; it signs nothing else,
    // so it opens nothing else.
    let op = asked.field("op");
    if op.is_some() && !local {
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    if let Some(Value::Text(op)) = op
        && let Some(answer) = operator_op(shared, op, &asked).await
    {
        return answer;
    }
    let (Some(Value::Text(effect)), Some(Value::List(args))) = (asked.field("effect"), asked.field("args")) else {
        return text(StatusCode::BAD_REQUEST, "bad request");
    };
    let (effect, args) = (effect.to_string(), args.iter().cloned().collect::<Vec<_>>());
    // The organisation the call runs in, in a program with a tenant, which a stamp signs too.
    let place = asked.field("in").filter(|place| matches!(place, Value::Id(_))).cloned();
    // On a node of a cluster, a call of a domain another node holds runs there: sent on when it came from this machine,
    // or when this server hosts that node, and otherwise answered with the node, which a signed call is sent to. Its
    // stamp is checked first, by the node that takes what the operator asks, which keeps the words its keys used: so
    // one that signs nothing is told nothing of where a call runs, and the node a call is sent on to takes it as this
    // machine's.
    let core = shared.first();
    let mut stamp = stamp;
    if let Some(link) = &core.link {
        let routed = {
            let (effect, args, place, stamp) = (effect.clone(), args.clone(), place.clone(), stamp.take());
            core.handle.ask(move |host| {
                let signed = stamp.is_none_or(|stamp| host.world.verify_stamp(&effect, &args, &stamp, place.as_ref()));
                signed.then(|| host.world.operator_route(&effect, &args, place.as_ref()))
            })
        };
        let away = match routed.await {
            None => return stopped(),
            Some(None) => return operator_answer(&Outcome::Failed("forbidden".into()), None),
            Some(Some(away)) => away,
        };
        if let Some(away) = away {
            if !local && !link.hosts(&away.node) {
                let failure = format!("elsewhere: {effect} runs on node {}", away.node);
                return json(
                    StatusCode::OK,
                    &Json::Object(vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(failure))]),
                );
            }
            let (outcome, _) = link.forward(&core.handle, &effect, away, args, "").await;
            return operator_answer(&outcome, None);
        }
    }
    let forgets = (effect == "forget").then(|| args.first().cloned()).flatten();
    // What the logs of this server hold of a person, before they are forgotten: each node it hosts says of its own.
    let mut held = false;
    for other in shared.cores.iter().skip(1) {
        if let Some(person) = forgets.clone() {
            held |= other.handle.ask(move |host| host.world.holds_data_of(&person)).await.unwrap_or(false);
        }
    }
    let person = forgets.clone();
    let Some((held_here, answered)) = core
        .handle
        .ask(move |host| {
            let held = person.is_some_and(|person| host.world.holds_data_of(&person));
            (held, host.operator_call(&effect, args, place.as_ref(), stamp.as_ref()))
        })
        .await
    else {
        return stopped();
    };
    let Ok(Ended { outcome, .. }) = answered.await else { return stopped() };
    let forgot = match forgets {
        Some(person) if outcome.ok() => Some((held || held_here, still_erasing(&core.handle, person).await)),
        _ => None,
    };
    operator_answer(&outcome, forgot)
}

// Who has not said they deleted a person this server forgot, a service or a node, once each that answers had the time
// to.
async fn still_erasing(handle: &Handle, id: Value) -> Vec<String> {
    const LOOK: Duration = Duration::from_millis(20);
    let until = tokio::time::Instant::now() + OTHERS_WAIT;
    loop {
        let id = id.clone();
        let waiting = handle.ask(move |host| host.world.erasing(&id)).await.unwrap_or_default();
        if waiting.is_empty() || tokio::time::Instant::now() > until {
            return waiting;
        }
        tokio::time::sleep(LOOK).await;
    }
}

// How a call of the operator ended, as JSON. A forget says whether this log held anything of the person, and who has not
// yet deleted them, which the server asks until they do.
fn operator_answer(outcome: &Outcome, forgot: Option<(bool, Vec<String>)>) -> Answer {
    let mut body: Vec<(String, Json)> = vec![("ok".into(), Json::Bool(outcome.ok()))];
    match outcome {
        Outcome::Done(result) => body.push(("result".into(), Json::Text(result.result_text()))),
        Outcome::Failed(failure) => body.push(("failure".into(), Json::Text(failure.clone()))),
        Outcome::Rejected(reject) => body.push(("reject".into(), Json::Text(reject.clone()))),
        Outcome::Waiting => body.push(("failure".into(), Json::Text("busy".into()))),
    }
    if let Some((held, erasing)) = forgot {
        body.push(("held".into(), Json::Bool(held)));
        body.push(("erasing".into(), Json::List(erasing.into_iter().map(Json::Text).collect())));
    }
    json(StatusCode::OK, &Json::Object(body))
}

// What the operator asks of the server from this machine that is not a call: a code for the operator's window, the
// operator's devices signed out, or a copy of the log. None for what is not one of these.
async fn operator_op(shared: &Arc<Shared>, op: &str, asked: &Value) -> Option<Answer> {
    let first = shared.first();
    match op {
        "operator-link" => {
            let Some(code) = first.handle.ask(|host| host.world.operator_code()).await else { return Some(stopped()) };
            Some(json(
                StatusCode::OK,
                &Json::Object(vec![
                    ("ok".into(), Json::Bool(true)),
                    ("code".into(), Json::Text(code)),
                    ("minutes".into(), Json::Int(5)),
                ]),
            ))
        }
        "operator-unlink" => {
            let SignedOut { gone, waiting } = match &first.link {
                // On a node of a cluster, the operator's devices are signed out on every node.
                Some(link) => {
                    let Some(id) = first.handle.ask(|host| host.world.operator_id().clone()).await else {
                        return Some(stopped());
                    };
                    link.sign_out_everywhere(&first.handle, id, None, None).await
                }
                None => first
                    .handle
                    .ask(|host| {
                        let gone = host.world.unlink_operator();
                        // A window that was the operator is closed now, and comes back as a stranger.
                        host.close_signed_out();
                        SignedOut { gone, waiting: Vec::new() }
                    })
                    .await
                    .unwrap_or_default(),
            };
            let mut body = vec![("ok".into(), Json::Bool(true)), ("gone".into(), Json::Int(count(gone)))];
            body.extend(waiting_nodes(waiting));
            Some(json(StatusCode::OK, &Json::Object(body)))
        }
        "copy" => {
            let (Some(Value::Text(dest)), Some(log)) = (asked.field("dest"), &shared.opts.log) else {
                return Some(text(StatusCode::BAD_REQUEST, "bad request"));
            };
            Some(match copied(shared, log, dest).await {
                Some(Ok(body)) => json(StatusCode::OK, &Json::Object(body)),
                Some(Err(why)) => json(
                    StatusCode::OK,
                    &Json::Object(vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(why))]),
                ),
                None => stopped(),
            })
        }
        _ => None,
    }
}

// A copy of the log made as the server runs, as its answer says it: the bytes and where it is, and what it took the
// place of. Of a server that hosts several nodes, a copy of the log of each, in a folder that holds them by their
// names: the bytes of them all, the folder, and under `nodes` what each took the place of. None when the server gave
// its logs to a new version.
async fn copied(
    shared: &Arc<Shared>,
    log: &std::path::Path,
    dest: &str,
) -> Option<Result<Vec<(String, Json)>, String>> {
    let (path, each) = match copies_in(shared.opts.cluster.as_ref(), log, dest) {
        Ok(found) => found,
        Err(why) => return Some(Err(why)),
    };
    let kept = |replaced: Option<Replaced>| {
        let Replaced { path, last } = replaced?;
        let kept = ("kept".to_string(), Json::Text(path.display().to_string()));
        Some([kept].into_iter().chain(last.map(|last| ("kept_to".to_string(), Json::Int(last)))))
    };
    let (mut bytes, mut path, mut nodes) = (0, path, Vec::new());
    let mut body = vec![("ok".into(), Json::Bool(true))];
    let several = each.len() > 1;
    for (core, dest) in shared.cores.iter().zip(each) {
        let copied = match core.handle.ask(move |host| host.world.copy_log(&dest)).await? {
            Ok(copied) => copied,
            Err(why) => return Some(Err(why)),
        };
        bytes += i64::try_from(copied.bytes).unwrap_or(i64::MAX);
        if several {
            let node = core.link.as_ref().map(|link| link.own.clone()).unwrap_or_default();
            let said = [("node".to_string(), Json::Text(node)), ("path".to_string(), Json::Text(copied.path))];
            nodes.push(Json::Object(said.into_iter().chain(kept(copied.replaced).into_iter().flatten()).collect()));
        } else {
            // The one log says where its copy is: in a folder that was there, under its own name.
            path = copied.path;
            body.extend(kept(copied.replaced).into_iter().flatten());
        }
    }
    body.splice(1..1, [("bytes".into(), Json::Int(bytes)), ("path".into(), Json::Text(path))]);
    if several {
        body.push(("nodes".into(), Json::List(nodes)));
    }
    Some(Ok(body))
}

// A read of an agent, answered as JSON: by each node this server hosts that the read is asked of, as one server.
async fn operator_read(shared: &Arc<Shared>, asked: &Value, read: &Value, stamp: Option<Stamp>, local: bool) -> Answer {
    let which = match read {
        Value::Text(read) if READS.contains(&&**read) => Some(read.to_string()),
        _ => None,
    };
    let words: Option<Vec<String>> = match asked.field("args") {
        Some(Value::List(args)) => args
            .iter()
            .map(|arg| match arg {
                Value::Text(word) => Some(word.to_string()),
                _ => None,
            })
            .collect(),
        _ => None,
    };
    let (Some(which), Some(words)) = (which, words) else {
        let failure = format!("a read is one of {}, with texts for its arguments", READS.join(", "));
        return json(
            StatusCode::BAD_REQUEST,
            &Json::Object(vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(failure))]),
        );
    };
    let refused = |why: String| {
        json(
            StatusCode::BAD_REQUEST,
            &Json::Object(vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(why))]),
        )
    };
    // A stamp is checked by the node that takes what the operator asks, which keeps the words its keys used.
    if !local {
        let (name, signed) =
            (read_name(&which), words.iter().map(|word| Value::text(word.as_str())).collect::<Vec<_>>());
        let checked = shared
            .first()
            .handle
            .ask(move |host| stamp.is_some_and(|stamp| host.world.verify_stamp(&name, &signed, &stamp, None)));
        match checked.await {
            None => return stopped(),
            Some(false) => return text(StatusCode::FORBIDDEN, "forbidden"),
            Some(true) => {}
        }
    }
    // A node is said by its name where the server hosts several, each with a log of its own.
    let own = |core: &Core| core.link.as_ref().map(|link| link.own.clone());
    let nodes: Vec<Option<String>> = shared.cores.iter().map(own).collect();
    let of = match asked_of(&which, &words, &nodes) {
        Ok(of) => of,
        Err(why) => return refused(why),
    };
    let (mut held, mut said) = (Vec::new(), None);
    for at in of {
        let others = nodes.iter().enumerate().filter(|(other, _)| *other != at);
        let beside: Vec<String> = others.filter_map(|(_, node)| node.clone()).collect();
        let (which, words) = (which.clone(), words.clone());
        let asked = shared.cores[at].handle.ask(move |host| {
            let world = &host.world;
            let by = (world.shared_program().clone(), world.named(), host.opts.named.clone());
            (world.operator_held(&which, &words, &beside), by)
        });
        let Some((part, by)) = asked.await else { return stopped() };
        match part {
            Ok(part) => held.push((nodes[at].clone().filter(|_| nodes.len() > 1), part)),
            Err(why) => return refused(why),
        }
        said.get_or_insert(by);
    }
    let Some((prog, named, serves)) = said else { return stopped() };
    match operator_joined(&prog, &named, &which, &words, held) {
        Ok(mut value) => {
            // No world knows what it is served as.
            if which == "status"
                && let Json::Object(fields) = &mut value
            {
                fields.insert(0, ("serves".into(), Json::Text(serves)));
            }
            json(StatusCode::OK, &Json::Object(vec![("ok".into(), Json::Bool(true)), ("value".into(), value)]))
        }
        Err(why) => refused(why),
    }
}

// The nodes that have not said yet that they signed a person's devices out, when there are any.
fn waiting_nodes(waiting: Vec<String>) -> Option<(String, Json)> {
    (!waiting.is_empty()).then(|| ("waiting".into(), Json::List(waiting.into_iter().map(Json::Text).collect())))
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

// A post of `/account`, from a page of this server only: a code for another device, a code typed, the person's devices,
// and the others signed out.
async fn account(shared: &Arc<Shared>, req: &Request<Bytes>, peer: SocketAddr, step: &str) -> Answer {
    if !same_origin(header(req, "origin"), header(req, "host")) {
        return text(StatusCode::FORBIDDEN, "origin");
    }
    let Some((token, _)) = device(shared, req).await else { return stopped() };
    let address = address_of(shared, req, peer);
    let secure = secure(shared, req);
    // What it says, as JSON, none when it is not JSON.
    let body = std::str::from_utf8(req.body()).ok().and_then(|text| parse_json(text).ok());
    let home = shared.core_of(&token);
    if account_known(home, &token, false).await.is_none() {
        return no_node();
    }
    match step {
        "link" => {
            let code = home.handle.ask(move |host| host.world.link_code(&token)).await.flatten();
            match code {
                Some(code) => json(
                    StatusCode::OK,
                    &Json::Object(vec![("code".into(), Json::Text(code)), ("minutes".into(), Json::Int(5))]),
                ),
                None => text(StatusCode::CONFLICT, "open the app first"),
            }
        }
        "join" => {
            let code = match body.as_ref().and_then(|body| field(body, "code")) {
                Some(Json::Text(code)) => code.clone(),
                _ => String::new(),
            };
            let joined = match &home.link {
                // On a node of a cluster, a code is taken on the node it is on.
                Some(link) => match link.join(&home.handle, code, address).await {
                    Some(joined) => Some(joined),
                    None => {
                        return text(
                            StatusCode::SERVICE_UNAVAILABLE,
                            "a node that is asked for this code does not answer",
                        );
                    }
                },
                None => home.handle.ask(move |host| host.world.join(&code, &address)).await,
            };
            match joined {
                Some(Joined::Token(token)) => {
                    let mut answer = text(StatusCode::OK, "joined");
                    let headers = answer.headers_mut();
                    if let Ok(cookie) = HeaderValue::from_str(&session_cookie(&token, secure)) {
                        headers.insert("set-cookie", cookie);
                    }
                    headers.insert("cache-control", HeaderValue::from_static("no-store"));
                    answer
                }
                Some(Joined::Busy) => text(StatusCode::TOO_MANY_REQUESTS, "wait"),
                Some(Joined::Unknown) => text(StatusCode::NOT_FOUND, "no such code"),
                None => stopped(),
            }
        }
        "devices" => devices(home, token).await,
        "others" => {
            // One device the list names, or every other one.
            let device = match body.as_ref().and_then(|body| field(body, "device")) {
                Some(Json::Text(device)) => Some(device.clone()),
                _ => None,
            };
            sign_out_others(home, token, device).await
        }
        _ => text(StatusCode::NOT_FOUND, "not found"),
    }
}

// The person's devices, this one first; on a node of a cluster, with what the other nodes say of them.
async fn devices(core: &Core, token: String) -> Answer {
    // On a node of a cluster, with what the other nodes say of the person's devices.
    let others = match &core.link {
        Some(link) => {
            let asked = token.clone();
            match core.handle.ask(move |host| host.world.person_of(&asked)).await.flatten() {
                Some(person) => link.devices_elsewhere(&person).await,
                None => Vec::new(),
            }
        }
        None => Vec::new(),
    };
    let devices = core.handle.ask(move |host| host.world.devices(&token, &others)).await.unwrap_or_default();
    let listed = devices
        .into_iter()
        .map(|device| {
            Json::Object(vec![
                ("device".into(), Json::Text(device.device)),
                ("current".into(), Json::Bool(device.current)),
                ("seen".into(), device.seen.map_or(Json::Null, Json::Int)),
            ])
        })
        .collect();
    let mut answer = json(StatusCode::OK, &Json::Object(vec![("devices".into(), Json::List(listed))]));
    answer.headers_mut().insert("cache-control", HeaderValue::from_static("no-store"));
    answer
}

// The person's other devices signed out, or the one `device` names; on a node of a cluster, on every node.
async fn sign_out_others(core: &Core, token: String, device: Option<String>) -> Answer {
    if let Some(link) = &core.link {
        let asked = token.clone();
        let person = core.handle.ask(move |host| host.world.person_of(&asked)).await.flatten();
        let SignedOut { gone, waiting } = match person {
            Some(person) => link.sign_out_everywhere(&core.handle, person, Some(token_key(&token)), device).await,
            None => SignedOut::default(),
        };
        let mut body = vec![("gone".into(), Json::Int(count(gone)))];
        body.extend(waiting_nodes(waiting));
        return json(StatusCode::OK, &Json::Object(body));
    }
    let gone = core
        .handle
        .ask(move |host| {
            let gone = host.world.sign_out_others(&token, device.as_deref());
            // A window of a device that was signed out is closed now, and comes back as a stranger.
            host.close_signed_out();
            gone
        })
        .await
        .unwrap_or(0);
    json(StatusCode::OK, &Json::Object(vec![("gone".into(), Json::Int(i64::try_from(gone).unwrap_or(i64::MAX)))]))
}

// How a gate's message ended, for its sender.
fn gate_answer(outcome: &Outcome, duplicate: bool, why: Option<&str>) -> Answer {
    let (status, body) = match outcome {
        Outcome::Done(result) => {
            let said = if duplicate {
                ("duplicate".to_string(), Json::Bool(true))
            } else {
                ("result".to_string(), Json::Text(result.result_text()))
            };
            (StatusCode::OK, vec![("ok".to_string(), Json::Bool(true)), said])
        }
        Outcome::Rejected(reject) => {
            (StatusCode::OK, vec![("ok".into(), Json::Bool(false)), ("reject".into(), Json::Text(reject.clone()))])
        }
        Outcome::Failed(failure) if failure == "forbidden" => {
            (StatusCode::FORBIDDEN, vec![("ok".into(), Json::Bool(false))])
        }
        // What is wrong with the message is said, and it is wrong whenever it is sent; an effect that stopped as it ran,
        // or a log that takes no more, may be mended, and the message then sent again, since its key was not taken.
        Outcome::Failed(failure) => (
            if failure == "unavailable" && why.is_some() {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            },
            vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(why.unwrap_or(failure).to_string()))],
        ),
        Outcome::Waiting => (
            StatusCode::SERVICE_UNAVAILABLE,
            vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text("busy".into()))],
        ),
    };
    let mut answer = json(status, &Json::Object(body));
    if status == StatusCode::SERVICE_UNAVAILABLE {
        answer.headers_mut().insert("retry-after", HeaderValue::from_static("1"));
    }
    answer
}

// Whether a device has a person, which on a node of a cluster the node of its account is asked, and makes when `make`
// says so: none when that node does not answer.
async fn account_known(core: &Core, token: &str, make: bool) -> Option<bool> {
    match &core.link {
        Some(link) => link.resolve_account(&core.handle, token, make).await,
        None => Some(true),
    }
}

fn no_node() -> Answer {
    text(StatusCode::SERVICE_UNAVAILABLE, "the node of this account does not answer")
}

// The device of a request: the token of its cookie, or a new one, of a node this server hosts, and whether it is new;
// none when the world did not run it.
async fn device<B>(shared: &Arc<Shared>, req: &Request<B>) -> Option<(String, bool)> {
    match cookie_token(header(req, "cookie")) {
        Some(token) => Some((token.to_string(), false)),
        None => Some((shared.next_core().handle.ask(|host| host.world.fresh_token()).await?, true)),
    }
}

// Whether a request came over https: to this server, when it serves TLS, or to a proxy this server trusts, which says
// so in `x-forwarded-proto`. A browser does not send a `Secure` cookie back over plain http, so one set on a plain
// connection would make every request a stranger's; and a server reached by a name over plain http says once that its
// cookie cannot be `Secure` there.
fn secure<B>(shared: &Shared, req: &Request<B>) -> bool {
    let forwarded = header(req, "x-forwarded-proto").and_then(|said| said.rsplit(',').next()).map(str::trim);
    let secure = shared.tls.is_some()
        || (shared.opts.trust_proxy && forwarded.is_some_and(|proto| proto.eq_ignore_ascii_case("https")));
    let host = header(req, "host");
    if !secure && !page::loopback(host) && !shared.warned_plain.swap(true, Ordering::Relaxed) {
        let line = format!(
            "{} is served over plain http, so its session cookie is not Secure. Serve it over https, or behind a proxy that does with SKELPY_TRUST_PROXY=1.",
            host.unwrap_or("")
        );
        shared.first().handle.tell(move |host| host.world.server_log(line));
    }
    secure
}

// The address that quotas and the limit on wrong codes are kept for. A header that anyone can send says nothing about
// who sent it, so it is read only when a proxy that the operator trusts has written it.
fn address_of<B>(shared: &Shared, req: &Request<B>, peer: SocketAddr) -> String {
    if shared.opts.trust_proxy
        && let Some(forwarded) = header(req, "x-forwarded-for").and_then(|said| said.rsplit(',').next()).map(str::trim)
        && !forwarded.is_empty()
    {
        return forwarded.parse().map_or_else(|_| forwarded.to_string(), |address| source_of(address).to_string());
    }
    source_of(peer.ip()).to_string()
}

fn header<'r, B>(req: &'r Request<B>, name: &str) -> Option<&'r str> {
    req.headers().get(name).and_then(|value| value.to_str().ok())
}

/// The answer to a request whose body was not read.
pub(crate) fn unread(why: Unread) -> Answer {
    match why {
        Unread::TooLarge => text(StatusCode::PAYLOAD_TOO_LARGE, "too large"),
        Unread::Cut => text(StatusCode::REQUEST_TIMEOUT, "the body did not come whole"),
    }
}

fn field<'j>(json: &'j Json, name: &str) -> Option<&'j Json> {
    match json {
        Json::Object(fields) => fields.iter().find(|(held, _)| held == name).map(|(_, value)| value),
        _ => None,
    }
}

// A file of the browser's runtime, compressed as the browser takes it: Brotli, gzip, or as it is. Its address holds
// the hash of its bytes, so a browser keeps it and does not ask again.
fn runtime_answer(req: &Request<Incoming>, file: &page::Runtime, kind: &'static str) -> Answer {
    kept_answer(req, &Packed::built(file.plain, file.brotli, file.gzip), kind)
}

// What is at an address with the hash of its bytes: kept by a browser for as long as the address is asked for.
fn kept_answer(req: &Request<Incoming>, file: &Packed, kind: &'static str) -> Answer {
    let headers = [
        ("content-type", kind),
        ("cache-control", "public, max-age=31536000, immutable"),
        ("x-content-type-options", "nosniff"),
    ];
    packed_answer(req, file, &headers)
}

// What a server holds compressed, in the encoding the one who asks takes.
fn packed_answer(req: &Request<Incoming>, file: &Packed, headers: &[(&'static str, &'static str)]) -> Answer {
    let (bytes, encoding, _) = file.taken(header(req, "accept-encoding").unwrap_or(""));
    let mut answer = with_headers(Response::new(Full::new(bytes)), headers);
    if file.encoded() {
        answer.headers_mut().insert("vary", HeaderValue::from_static("accept-encoding"));
    }
    if let Some(encoding) = encoding {
        answer.headers_mut().insert("content-encoding", HeaderValue::from_static(encoding));
    }
    answer
}

fn with_headers(mut answer: Answer, headers: &[(&'static str, &'static str)]) -> Answer {
    for (name, value) in headers {
        answer.headers_mut().insert(*name, HeaderValue::from_static(value));
    }
    answer
}

// A page, with its cookie for a device that is new. A page that has tags is kept by the browser, which says the tag
// of what it holds when it asks again, `If-None-Match`: one that holds these bytes is told so, 304, and is not sent
// them. A device that is given its cookie is sent the page with it, whatever it holds.
fn page_answer(req: &Request<Incoming>, html: &Packed, cookie: Option<String>) -> Answer {
    let (_, _, tag) = html.taken(header(req, "accept-encoding").unwrap_or(""));
    let holds = |tag: &HeaderValue| {
        let named = |held: &str| held == "*" || held.strip_prefix("W/").unwrap_or(held).as_bytes() == tag.as_bytes();
        header(req, "if-none-match").is_some_and(|held| held.split(',').any(|held| named(held.trim())))
    };
    let mut answer = match tag {
        Some(tag) if cookie.is_none() && holds(tag) => {
            let mut answer = with_headers(Response::new(Full::new(Bytes::new())), &[("cache-control", KEPT_ASKED)]);
            *answer.status_mut() = StatusCode::NOT_MODIFIED;
            answer.headers_mut().insert("vary", HeaderValue::from_static("accept-encoding"));
            answer
        }
        Some(_) => packed_answer(req, html, &KEPT_PAGE_HEADERS),
        None => packed_answer(req, html, &PAGE_HEADERS),
    };
    if let Some(tag) = tag {
        answer.headers_mut().insert("etag", tag.clone());
    }
    if let Some(cookie) = cookie.and_then(|cookie| HeaderValue::from_str(&cookie).ok()) {
        answer.headers_mut().insert("set-cookie", cookie);
    }
    answer
}

/// A text, as the first build answers one.
pub(crate) fn text(status: StatusCode, body: &'static str) -> Answer {
    let mut answer = with_headers(
        Response::new(Full::new(Bytes::from_static(body.as_bytes()))),
        &[("content-type", "text/plain;charset=utf-8")],
    );
    *answer.status_mut() = status;
    answer
}

/// JSON, as the first build answers it.
pub(crate) fn json(status: StatusCode, body: &Json) -> Answer {
    let mut answer = with_headers(
        Response::new(Full::new(Bytes::from(body.line()))),
        &[("content-type", "application/json;charset=utf-8")],
    );
    *answer.status_mut() = status;
    answer
}

/// The answer to a request the world did not run, as the server gave its log to a new version.
pub(crate) fn stopped() -> Answer {
    let mut answer = text(StatusCode::SERVICE_UNAVAILABLE, "the server stops, or its disk refused the log");
    answer.extensions_mut().insert(NotRun);
    answer
}
