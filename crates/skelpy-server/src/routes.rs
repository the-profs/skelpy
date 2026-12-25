//! What the server answers on each route (docs/spec/protocols.md, "The routes"): the page and what it loads, a window's
//! socket, the page of the person of a device and its posts, the operator, and the gates. Each answer is the first
//! build's, byte for byte, with its headers.

use crate::Options;
use crate::cluster::{self, Link, OTHERS_WAIT, SignedOut};
use crate::connection::{Unread, read_whole, source_of};
use crate::hand::{self, Hand};
use crate::host::{Ended, Handle};
use crate::live;
use crate::page::{
    self, ACCOUNT_BYTES, ACCOUNT_PAGE, OPERATOR_BYTES, PAGE_HEADERS, asset_headers, cookie_token, same_origin,
    session_cookie,
};
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderValue, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use skelpy_core::bounds::MESSAGE_BYTES;
use skelpy_core::url::decode_component;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec};
use skelpy_runtime::log::lock::Handing;
use skelpy_runtime::log::restore::Replaced;
use skelpy_runtime::world::operator::{READS, Stamp, read_name};
use skelpy_runtime::world::serve::{Joined, token_key};
use skelpy_runtime::world::{Copied, Outcome};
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
    pub(crate) handle: Handle,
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
    /// The log given to a new version, until that one is done or this server takes it back.
    pub(crate) given: std::sync::Mutex<Option<Handing>>,
    /// On a node of a cluster, the way to the others.
    pub(crate) cluster: Option<Arc<Link>>,
    /// TLS, when the server serves it.
    pub(crate) tls: Option<Arc<crate::tls::Served>>,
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
    let most = if *req.method() != Method::POST || (shared.cluster.is_some() && path.starts_with(cluster::ROUTES)) {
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
    if let Some(link) = &shared.cluster
        && path.starts_with(cluster::ROUTES)
    {
        return cluster::route(shared, link, req).await;
    }
    if path == page::LIVE {
        return live_socket(shared, &mut req, peer).await;
    }
    if path == page::ACCOUNT && method == Method::GET {
        let Some((token, fresh)) = device(shared, &req).await else { return stopped() };
        return page_answer(ACCOUNT_PAGE.to_string(), fresh.then(|| session_cookie(&token, secure(shared, &req))));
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
        return runtime_answer(req, &page::RUNTIME_JS, "text/javascript", "no-store");
    }
    if path == page::MODULE {
        return runtime_answer(req, &page::RUNTIME_WASM, "application/wasm", "public, max-age=31536000, immutable");
    }
    if path == page::ZONES_AT {
        return runtime_answer(req, &page::ZONES, "text/plain", "public, max-age=31536000, immutable");
    }
    // A file a view imports, at an address with the hash of its bytes: served while it still has them.
    if path.starts_with(&format!("{}/", page::ASSETS)) {
        let files = shared.opts.files.clone();
        let asked = path.clone();
        let file = shared.handle.ask(move |host| host.world.program().assets.get(&asked).cloned()).await.flatten();
        let bytes = file.and_then(|file| files.0.bytes(&file).ok().flatten());
        let Some(bytes) = bytes.filter(|bytes| path.contains(&format!(".{}.", &sha256_hex(bytes)[..12]))) else {
            return text(StatusCode::NOT_FOUND, "not found");
        };
        return with_headers(Response::new(Full::new(Bytes::from(bytes))), &asset_headers(&path));
    }
    let Some((sheet, html)) = shared
        .handle
        .ask({
            let path = path.clone();
            move |host| {
                let sheet = host.sheets().into_iter().find(|sheet| sheet.href == path).map(|sheet| sheet.text);
                let html = sheet.is_none().then(|| host.page_html());
                (sheet, html)
            }
        })
        .await
    else {
        return stopped();
    };
    if let Some(sheet) = sheet {
        return with_headers(
            Response::new(Full::new(Bytes::from(sheet))),
            &[("content-type", "text/css"), ("cache-control", "no-store")],
        );
    }
    if let Some(screen) = path.strip_prefix(page::SCREENS).and_then(|rest| rest.strip_prefix('/')) {
        let Some(name) = decode_component(screen.strip_suffix(".bin").unwrap_or(screen)) else {
            return text(StatusCode::BAD_REQUEST, "bad request");
        };
        let payload = shared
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
    page_answer(html.unwrap_or_default(), fresh.then(|| session_cookie(&token, secure(shared, req))))
}

// A message of another system through a gate: signed with the gate's secret, run once for each key, and answered so its
// sender knows whether to send it again: 200 when it ran, was taken before, or was refused for good; 403 when it is not
// signed so; 400 when it does not say what to call; 503 when it may be sent again later.
async fn deliver(shared: &Arc<Shared>, req: &Request<Bytes>, gate: String) -> Answer {
    let signature = header(req, "x-skelpy-signature").unwrap_or("").to_string();
    let body = String::from_utf8_lossy(req.body()).into_owned();
    let Some(delivered) = shared.handle.ask(move |host| host.deliver(&gate, &body, &signature)).await else {
        return stopped();
    };
    match (delivered, &shared.cluster) {
        (Ok(answered), _) => {
            let Ok((Ended { outcome, .. }, duplicate, why)) = answered.await else { return stopped() };
            gate_answer(&outcome, duplicate, why.as_deref())
        }
        // On a node of a cluster, a message whose effect's domain another node holds is taken there, once for its key.
        (Err(away), Some(link)) => {
            let (outcome, duplicate, why) = link.forward_gate(&shared.handle, away).await;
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
    // On a node of a cluster, whether the device has a person, asked of the node of its account, which makes one only once
    // the device is let in: a cookie made up is a person new to the cluster, and counted as one of its address.
    let Some(known) = account_known(shared, &token, false).await else { return no_node() };
    let admitted = {
        let (token, address) = (token.clone(), address.clone());
        shared.handle.ask(move |host| host.world.admit(&address, &token)).await
    };
    let Some(admitted) = admitted else { return stopped() };
    if !admitted {
        return text(StatusCode::TOO_MANY_REQUESTS, "quota");
    }
    if !fresh && !known && account_known(shared, &token, true).await.is_none() {
        shared.handle.tell(move |host| host.world.leave(&address, &token));
        return no_node();
    }
    let upgrade = header(req, "upgrade").is_some_and(|word| word.eq_ignore_ascii_case("websocket"));
    let version = header(req, SEC_WEBSOCKET_VERSION.as_str()) == Some("13");
    let Some(key) = req.headers().get(SEC_WEBSOCKET_KEY).filter(|_| upgrade && version).cloned() else {
        let (token, address) = (token.clone(), address.clone());
        shared.handle.tell(move |host| host.world.leave(&address, &token));
        return text(StatusCode::BAD_REQUEST, "upgrade failed");
    };
    let cookie = fresh.then(|| session_cookie(&token, secure(shared, req)));
    let upgrading = hyper::upgrade::on(req);
    let handle = shared.handle.clone();
    let slow = shared.opts.slow;
    tokio::spawn(async move {
        let Ok(upgraded) = upgrading.await else {
            handle.tell(move |host| host.world.leave(&address, &token));
            return;
        };
        let config =
            WebSocketConfig::default().max_message_size(Some(MESSAGE_BYTES)).max_frame_size(Some(MESSAGE_BYTES));
        let ws = WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, Some(config)).await;
        live::run(ws, handle, token, address, slow).await;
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
        shared.handle.tell(|host| {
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
    // and otherwise answered with the node, which a signed call is sent to.
    if let Some(link) = &shared.cluster {
        let away = {
            let (effect, args, place) = (effect.clone(), args.clone(), place.clone());
            shared.handle.ask(move |host| host.world.operator_route(&effect, &args, place.as_ref())).await.flatten()
        };
        if let Some(away) = away {
            if !local {
                let failure = format!("elsewhere: {effect} runs on node {}", away.node);
                return json(
                    StatusCode::OK,
                    &Json::Object(vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(failure))]),
                );
            }
            let (outcome, _) = link.forward(&shared.handle, &effect, away, args, "").await;
            return operator_answer(&outcome, None);
        }
    }
    let forgets = (effect == "forget").then(|| args.first().cloned()).flatten();
    let person = forgets.clone();
    let Some((held, answered)) = shared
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
        Some(person) if outcome.ok() => Some((held, still_erasing(&shared.handle, person).await)),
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
    match op {
        "operator-link" => {
            let Some(code) = shared.handle.ask(|host| host.world.operator_code()).await else { return Some(stopped()) };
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
            let SignedOut { gone, waiting } = match &shared.cluster {
                // On a node of a cluster, the operator's devices are signed out on every node.
                Some(link) => {
                    let Some(id) = shared.handle.ask(|host| host.world.operator_id().clone()).await else {
                        return Some(stopped());
                    };
                    link.sign_out_everywhere(&shared.handle, id, None, None).await
                }
                None => shared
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
        "copy" if shared.opts.log.is_some() => {
            let Some(Value::Text(dest)) = asked.field("dest") else {
                return Some(text(StatusCode::BAD_REQUEST, "bad request"));
            };
            let dest = dest.to_string();
            let copied = shared.handle.ask(move |host| host.world.copy_log(&dest)).await;
            let body = match copied {
                Some(Ok(Copied { bytes, path, replaced })) => {
                    let mut body = vec![
                        ("ok".into(), Json::Bool(true)),
                        ("bytes".into(), Json::Int(i64::try_from(bytes).unwrap_or(i64::MAX))),
                        ("path".into(), Json::Text(path)),
                    ];
                    if let Some(Replaced { path, last }) = replaced {
                        body.push(("kept".into(), Json::Text(path.display().to_string())));
                        body.extend(last.map(|last| ("kept_to".into(), Json::Int(last))));
                    }
                    body
                }
                Some(Err(why)) => vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(why))],
                None => return Some(stopped()),
            };
            Some(json(StatusCode::OK, &Json::Object(body)))
        }
        _ => None,
    }
}

// A read of an agent, answered as JSON.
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
    let answered = shared
        .handle
        .ask(move |host| {
            let signed: Vec<Value> = words.iter().map(|word| Value::text(word.as_str())).collect();
            if !local && !stamp.is_some_and(|stamp| host.world.verify_stamp(&read_name(&which), &signed, &stamp, None))
            {
                return None;
            }
            let mut read = host.world.operator_read(&which, &words);
            // The world does not know what it is served as.
            if which == "status"
                && let Ok(Json::Object(fields)) = &mut read
            {
                fields.insert(0, ("serves".into(), Json::Text(host.opts.named.clone())));
            }
            Some(read)
        })
        .await;
    match answered {
        None => stopped(),
        Some(None) => text(StatusCode::FORBIDDEN, "forbidden"),
        Some(Some(Ok(value))) => {
            json(StatusCode::OK, &Json::Object(vec![("ok".into(), Json::Bool(true)), ("value".into(), value)]))
        }
        Some(Some(Err(why))) => json(
            StatusCode::BAD_REQUEST,
            &Json::Object(vec![("ok".into(), Json::Bool(false)), ("failure".into(), Json::Text(why))]),
        ),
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
    if account_known(shared, &token, false).await.is_none() {
        return no_node();
    }
    match step {
        "link" => {
            let code = shared.handle.ask(move |host| host.world.link_code(&token)).await.flatten();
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
            let joined = match &shared.cluster {
                // On a node of a cluster, a code is taken on the node it is on.
                Some(link) => match link.join(&shared.handle, code, address).await {
                    Some(joined) => Some(joined),
                    None => {
                        return text(
                            StatusCode::SERVICE_UNAVAILABLE,
                            "a node that is asked for this code does not answer",
                        );
                    }
                },
                None => shared.handle.ask(move |host| host.world.join(&code, &address)).await,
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
        "devices" => devices(shared, token).await,
        "others" => {
            // One device the list names, or every other one.
            let device = match body.as_ref().and_then(|body| field(body, "device")) {
                Some(Json::Text(device)) => Some(device.clone()),
                _ => None,
            };
            sign_out_others(shared, token, device).await
        }
        _ => text(StatusCode::NOT_FOUND, "not found"),
    }
}

// The person's devices, this one first; on a node of a cluster, with what the other nodes say of them.
async fn devices(shared: &Arc<Shared>, token: String) -> Answer {
    // On a node of a cluster, with what the other nodes say of the person's devices.
    let others = match &shared.cluster {
        Some(link) => {
            let asked = token.clone();
            match shared.handle.ask(move |host| host.world.person_of(&asked)).await.flatten() {
                Some(person) => link.devices_elsewhere(&person).await,
                None => Vec::new(),
            }
        }
        None => Vec::new(),
    };
    let devices = shared.handle.ask(move |host| host.world.devices(&token, &others)).await.unwrap_or_default();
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
async fn sign_out_others(shared: &Arc<Shared>, token: String, device: Option<String>) -> Answer {
    if let Some(link) = &shared.cluster {
        let asked = token.clone();
        let person = shared.handle.ask(move |host| host.world.person_of(&asked)).await.flatten();
        let SignedOut { gone, waiting } = match person {
            Some(person) => link.sign_out_everywhere(&shared.handle, person, Some(token_key(&token)), device).await,
            None => SignedOut::default(),
        };
        let mut body = vec![("gone".into(), Json::Int(count(gone)))];
        body.extend(waiting_nodes(waiting));
        return json(StatusCode::OK, &Json::Object(body));
    }
    let gone = shared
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
async fn account_known(shared: &Arc<Shared>, token: &str, make: bool) -> Option<bool> {
    match &shared.cluster {
        Some(link) => link.resolve_account(&shared.handle, token, make).await,
        None => Some(true),
    }
}

fn no_node() -> Answer {
    text(StatusCode::SERVICE_UNAVAILABLE, "the node of this account does not answer")
}

// The device of a request: the token of its cookie, or a new one, and whether it is new; none when the world did not
// run it.
async fn device<B>(shared: &Arc<Shared>, req: &Request<B>) -> Option<(String, bool)> {
    match cookie_token(header(req, "cookie")) {
        Some(token) => Some((token.to_string(), false)),
        None => Some((shared.handle.ask(|host| host.world.fresh_token()).await?, true)),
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
        shared.handle.tell(move |host| host.world.server_log(line));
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

fn sha256_hex(bytes: &[u8]) -> String {
    skelpy_core::value::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

// A file of the browser's runtime, compressed as the browser takes it: Brotli, gzip, or as it is.
fn runtime_answer(req: &Request<Incoming>, file: &page::Runtime, kind: &'static str, cache: &'static str) -> Answer {
    let accepted = req.headers().get("accept-encoding").and_then(|value| value.to_str().ok()).unwrap_or("");
    let (bytes, encoding) = if page::takes(accepted, "br") {
        (file.brotli, Some("br"))
    } else if page::takes(accepted, "gzip") {
        (file.gzip, Some("gzip"))
    } else {
        (file.plain, None)
    };
    let mut answer = with_headers(
        Response::new(Full::new(Bytes::from_static(bytes))),
        &[
            ("content-type", kind),
            ("cache-control", cache),
            ("vary", "accept-encoding"),
            ("x-content-type-options", "nosniff"),
        ],
    );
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

fn page_answer(html: String, cookie: Option<String>) -> Answer {
    let mut answer = with_headers(Response::new(Full::new(Bytes::from(html))), &PAGE_HEADERS);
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
