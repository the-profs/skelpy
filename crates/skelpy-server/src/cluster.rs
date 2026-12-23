//! A server that is one node of a cluster (docs/design/domains.md): the list of nodes from the operator, the routes
//! where it takes what another node sends, the loop that hands its own messages to the nodes of their effects' domains
//! with its copy and its windows, and the accounts of devices, each on the node its token's hash falls on. Every request
//! between nodes is signed with the key of the cluster, as the first build signs it, so a node of either build is a
//! node of the same cluster.

use crate::host::{Ended, Handle, Host};
use crate::page::CLUSTER_BYTES;
use crate::routes::{Answer, Shared, json, text};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::{Method, Request, StatusCode};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use skelpy_core::log::event::{Crossing, crossing_of, crossing_value, record};
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec};
use skelpy_runtime::cluster::{Node, Placed, parse_nodes};
use skelpy_runtime::world::serve::{GateAway, Joined, Taken, code_key, new_token, token_key, wall_clock};
use skelpy_runtime::world::{Elsewhere, Outcome};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The routes of one node of a cluster to another.
pub(crate) const ACCEPT: &str = "/cluster/accept";
const COPY: &str = "/cluster/copy";
const CALL: &str = "/cluster/call";
const ACCOUNT: &str = "/cluster/account";
const JOIN: &str = "/cluster/join";
const DEVICES: &str = "/cluster/devices";
const SIGNOUT: &str = "/cluster/signout";
const PRESENCE: &str = "/cluster/presence";
const GATE: &str = "/cluster/gate";
/// Where the routes between nodes are.
pub(crate) const ROUTES: &str = "/cluster/";

/// How far apart the clocks of two nodes may be, and how long a request is taken: one older, or from later, is refused,
/// and one seen before within it is too, so a request caught on the way cannot be sent again.
const SKEW_MS: i64 = 5 * 60_000;
/// How often a node looks for what to send the others, at the latest; a commit sends at once.
const PASS: Duration = Duration::from_millis(100);
/// The longest a node waits before it tries again a node that did not answer, twice as long each time.
const BACKOFF_MS: u64 = 10_000;
/// How many messages a node hands another at once; the others wait in its outbox, in their order.
const MESSAGES_AT_ONCE: usize = 64;
/// How often a node says its windows when they are as they were, so a node started again knows them.
const PRESENCE_AGAIN: Duration = Duration::from_secs(10);
/// How often a node lets go of the windows of nodes gone quiet.
const QUIET: Duration = Duration::from_secs(5);
/// How long a call sent to the node of its domain waits for the copy of what it committed, before it is answered.
const COPY_WAIT: Duration = Duration::from_secs(2);
/// How long a person's devices are signed out on the other nodes before the count is given; the nodes that did not
/// answer are asked again, after the answer too, until they do.
const SIGN_OUT_WAIT: Duration = Duration::from_secs(5);
/// How long a node waits for another's answer before it takes the other as not answering, as when it is down: 30 s, a
/// copy whole included. A node that takes a request and never answers then holds nothing up for good. A call sent to
/// the node of its domain is waited for as long as it may take there, and this besides (`call_wait`).
const ANSWER_WAIT: Duration = Duration::from_secs(30);

/// How long a node waits for the answer of a call it sent to the node of its domain: the longest the call may take
/// there, as the program says it (`skelpy_core::bounds::call_ms`), and `ANSWER_WAIT` besides. The call waits behind
/// another as long as its effect says; when the program reaches a model, a service, or a database over the network, it
/// may ask as often as a call may, each ask as long as the slowest of them takes with every attempt, and wait behind
/// another again after each. So the node there is never taken as not answering while the call still runs, which would
/// answer the window `unavailable` for a call that commits; and a node that is down is still found, at that bound.
///
/// A node could instead answer at once and send the outcome later, but the window that made the call waits for it all
/// the same, and a node that stops after it answered would leave it waiting without bound: the request held open is the
/// one way the sender learns that the other node went away, and a bound worked out from the program keeps it short for a
/// program that asks nothing, a second and the 30 s, where it was two minutes for every program.
fn call_wait(prog: &skelpy_core::check::program::Program, effect: &str) -> Duration {
    use skelpy_core::bounds;
    use skelpy_core::syntax::ast::{self, Source};
    let queue = prog.effects().find(|one| one.name == effect).map_or(bounds::WAIT_MS_MOST, ast::Effect::wait_ms);
    let ask = prog
        .secrets()
        .filter_map(|secret| match secret.source {
            Source::Model | Source::Http => Some(bounds::ask_ms(secret.wait_ms())),
            Source::Postgres | Source::Mysql | Source::Sqlite => Some(bounds::DATABASE_ASK_MS),
            _ => None,
        })
        .max();
    let ms = u64::try_from(bounds::call_ms(queue, ask)).unwrap_or(u64::MAX);
    Duration::from_millis(ms).saturating_add(ANSWER_WAIT)
}

/// The cluster a server is a node of: its own name, the list of nodes, and the key their requests are signed with.
#[derive(Clone)]
pub struct Cluster {
    own: String,
    nodes: Vec<Node>,
    key: String,
    /// The authorities the nodes' certificates are held to beside the system's, `SKELPY_CLUSTER_CA`.
    authorities: Vec<rustls::pki_types::CertificateDer<'static>>,
}

impl std::fmt::Debug for Cluster {
    // The key is not said.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cluster").field("own", &self.own).field("nodes", &self.nodes).finish_non_exhaustive()
    }
}

impl Cluster {
    /// The cluster a server is a node of, from `SKELPY_NODES`, `SKELPY_NODE`, and `SKELPY_CLUSTER_KEY`, as `var` reads
    /// them: none when no list is given. A node's address is https, but on this machine; the key is long enough not to
    /// be guessed. The nodes' certificates are held to the authorities the system trusts, and to those in the file
    /// `SKELPY_CLUSTER_CA` names, for a cluster with an authority of its own.
    ///
    /// # Errors
    /// A list that is not one, a node this server is not, a key too short, an address in clear to another machine, or
    /// authorities that cannot be read.
    pub fn of_env(var: impl Fn(&str) -> Option<String>) -> Result<Option<Cluster>, String> {
        let Some(list) = var("SKELPY_NODES").map(|list| list.trim().to_string()).filter(|list| !list.is_empty()) else {
            return Ok(None);
        };
        let nodes = parse_nodes(&list)?;
        let own = var("SKELPY_NODE").map(|own| own.trim().to_string()).unwrap_or_default();
        if !nodes.iter().any(|node| node.name == own) {
            let names: Vec<&str> = nodes.iter().map(|node| node.name.as_str()).collect();
            return Err(format!("SKELPY_NODE names the node this server is, one of {}", names.join(", ")));
        }
        let key = var("SKELPY_CLUSTER_KEY").unwrap_or_default();
        if key.chars().count() < 32 {
            return Err(
                "SKELPY_CLUSTER_KEY is the key the nodes sign their messages with, at least 32 characters".into()
            );
        }
        for node in &nodes {
            let Some((scheme, host)) = address_of(&node.url) else {
                return Err(format!("node {} has no address: {}=https://host:port", node.name, node.name));
            };
            let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
            if scheme != "https" && !local {
                return Err(format!(
                    "node {} is reached over {scheme}:, and a message between nodes carries people's values: https only, but on this machine",
                    node.name
                ));
            }
        }
        let authorities =
            match var("SKELPY_CLUSTER_CA").map(|path| path.trim().to_string()).filter(|path| !path.is_empty()) {
                Some(path) => crate::tls::authorities(&path)?,
                None => Vec::new(),
            };
        Ok(Some(Cluster { own, nodes, key, authorities }))
    }

    /// Where the program's domains are, from this node.
    ///
    /// # Errors
    /// A program that cannot be placed on many nodes, with why.
    pub fn placed(&self, prog: &skelpy_core::check::program::Program) -> Result<Placed, String> {
        let names: Vec<String> = self.nodes.iter().map(|node| node.name.clone()).collect();
        Placed::new(prog, &self.own, &names)
    }

    fn others(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|node| node.name != self.own)
    }
}

// The scheme and the host of an address, `http://127.0.0.1:4173`.
fn address_of(url: &str) -> Option<(String, String)> {
    let uri: hyper::Uri = url.parse().ok()?;
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    let host = uri.host()?.to_ascii_lowercase();
    (scheme == "http" || scheme == "https").then_some((scheme, host))
}

/// A server's way to the other nodes: the cluster, one pool of connections kept open to them all, the words of the
/// requests it took, and what wakes those who wait for a copy or for something to send.
pub(crate) struct Link {
    cluster: Cluster,
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    used: Mutex<Words>,
    /// Bumped each time a copy of another node is taken in, for a call that waits for one.
    copied: tokio::sync::watch::Sender<u64>,
    /// Woken by a commit, so what it sends goes at once.
    pub(crate) kick: tokio::sync::Notify,
}

// The single-use words of the requests a node took, with when each may be forgotten, oldest first.
#[derive(Default)]
struct Words {
    seen: HashSet<String>,
    order: VecDeque<(i64, String)>,
}

impl Link {
    /// The way to the other nodes, over TLS to those whose address says https. How long a call sent to another node is
    /// waited for is worked out for each call from the program the server runs, so the longest wait of the program,
    /// which this was once given, is not read.
    ///
    /// # Errors
    /// When the authorities the system trusts cannot be read.
    pub(crate) fn new(cluster: Cluster, _longest_wait_ms: i64) -> Result<Link, String> {
        let mut connector = HttpConnector::new();
        connector.set_nodelay(true);
        connector.enforce_http(false);
        let tls = crate::tls::to_nodes(&cluster.authorities)?;
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(connector);
        let client = Client::builder(TokioExecutor::new()).pool_idle_timeout(Duration::from_secs(90)).build(connector);
        Ok(Link {
            cluster,
            client,
            used: Mutex::new(Words::default()),
            copied: tokio::sync::watch::Sender::new(0),
            kick: tokio::sync::Notify::new(),
        })
    }

    // Whether a word is new, and from now on not.
    fn fresh_word(&self, word: String, now: i64) -> bool {
        let Ok(mut used) = self.used.lock() else { return false };
        while used.order.front().is_some_and(|(until, _)| *until <= now) {
            if let Some((_, gone)) = used.order.pop_front() {
                used.seen.remove(&gone);
            }
        }
        if used.seen.contains(&word) {
            return false;
        }
        used.seen.insert(word.clone());
        used.order.push_back((now + 2 * SKEW_MS, word));
        true
    }

    // The signature of a request: an HMAC-SHA256 with the key, of the sending node's name, a zero, and what it signs,
    // the route, its time, its word, and its body in base64, each after a zero; written as it is read, so a copy whole
    // is not held twice.
    fn sign(&self, from: &str, path: &str, time: &str, word: &str, body: &[u8]) -> String {
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, self.cluster.key.as_bytes());
        let mut mac = ring::hmac::Context::with_key(&key);
        for part in [from, "\0", path, "\0", time, "\0", word, "\0"] {
            mac.update(part.as_bytes());
        }
        // Base64 in pieces of a length three divides, each its own whole.
        for piece in body.chunks(3 << 14) {
            mac.update(skelpy_core::value::base64(piece).as_bytes());
        }
        skelpy_core::value::hex(mac.sign().as_ref())
    }

    /// A request to another node, signed: the body of its answer, or why there was none, within `ANSWER_WAIT`.
    pub(crate) async fn to_node(&self, node: &str, path: &str, body: Vec<u8>) -> Result<Bytes, String> {
        self.to_node_within(node, path, body, ANSWER_WAIT).await
    }

    /// A request to another node, signed, whose answer is waited for as long as `wait`.
    async fn to_node_within(&self, node: &str, path: &str, body: Vec<u8>, wait: Duration) -> Result<Bytes, String> {
        let url = self
            .cluster
            .nodes
            .iter()
            .find(|one| one.name == node)
            .map(|one| one.url.trim_end_matches('/').to_string())
            .ok_or_else(|| format!("node {node} is not in the list of nodes"))?;
        let time = wall_clock().to_string();
        let word = new_token();
        let signature = self.sign(&self.cluster.own, path, &time, &word, &body);
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("{url}{path}"))
            .header("x-skelpy-node", &self.cluster.own)
            .header("x-skelpy-time", time)
            .header("x-skelpy-word", word)
            .header("x-skelpy-signature", signature)
            .header("content-type", "application/octet-stream")
            .body(Full::new(Bytes::from(body)))
            .map_err(|why| why.to_string())?;
        let asked = async {
            let res = self.client.request(req).await.map_err(|why| why.to_string())?;
            let status = res.status();
            let body = res.into_body().collect().await.map_err(|why| why.to_string())?.to_bytes();
            if status.is_success() { Ok(body) } else { Err(format!("node {node} answered {}", status.as_u16())) }
        };
        tokio::time::timeout(wait, asked).await.unwrap_or_else(|_| Err(format!("node {node} did not answer")))
    }

    // A request of another node: signed with the key by the node it names, which is in the list and not this one, within
    // the time two clocks may differ, with a word not used before; or refused, with nothing said of why. The body is
    // the value it carries.
    async fn read_signed(&self, req: Request<Incoming>) -> Result<(String, Value), Answer> {
        if req.method() != Method::POST {
            return Err(text(StatusCode::METHOD_NOT_ALLOWED, ""));
        }
        let header =
            |name: &str| req.headers().get(name).and_then(|value| value.to_str().ok()).unwrap_or("").to_string();
        let (from, signature, time, word) =
            (header("x-skelpy-node"), header("x-skelpy-signature"), header("x-skelpy-time"), header("x-skelpy-word"));
        let path = req.uri().path().to_string();
        let declared = header("content-length").parse::<usize>().unwrap_or(0);
        if declared > CLUSTER_BYTES {
            return Err(text(StatusCode::PAYLOAD_TOO_LARGE, ""));
        }
        let Ok(body) =
            Limited::new(req.into_body(), CLUSTER_BYTES).collect().await.map(http_body_util::Collected::to_bytes)
        else {
            return Err(text(StatusCode::PAYLOAD_TOO_LARGE, ""));
        };
        let known = self.cluster.others().any(|node| node.name == from);
        let want = self.sign(&from, &path, &time, &word, &body);
        let signed = same(want.as_bytes(), signature.as_bytes());
        if !known || !signed {
            return Err(text(StatusCode::FORBIDDEN, ""));
        }
        let now = wall_clock();
        let in_time = time.parse::<i64>().is_ok_and(|at| (now - at).abs() <= SKEW_MS);
        let word_ok = word.len() == 32 && word.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        if !in_time || !word_ok || !self.fresh_word(format!("{from}\0{word}"), now) {
            return Err(text(StatusCode::FORBIDDEN, ""));
        }
        codec::decode(&body).map(|value| (from, value)).map_err(|_| text(StatusCode::BAD_REQUEST, ""))
    }

    // Once this node's copy of another holds a commit, or after two seconds, when the copy is late.
    async fn copy_holds(&self, handle: &Handle, node: &str, seq: i64) {
        let until = tokio::time::Instant::now() + COPY_WAIT;
        let mut copied = self.copied.subscribe();
        loop {
            let node = node.to_string();
            let held = handle.ask(move |host| host.world.copy_seq(&node)).await.unwrap_or(i64::MAX);
            if held >= seq {
                return;
            }
            if tokio::time::timeout_at(until, copied.changed()).await.is_err() {
                return;
            }
        }
    }

    /// A call sent to the node of its domain: the outcome there, once this node's copy holds the commit it made, so the
    /// window that made it sees what it did.
    pub(crate) async fn forward(
        &self,
        handle: &Handle,
        effect: &str,
        away: Elsewhere,
        args: Vec<Value>,
        id: &str,
    ) -> Outcome {
        let asked = record(vec![
            ("effect", Value::text(effect)),
            ("caller", away.caller),
            ("args", Value::List(args.into())),
            ("callId", Value::text(id)),
            ("tenant", away.tenant.unwrap_or(Value::None)),
        ]);
        let node = away.node;
        let wait = {
            let effect = effect.to_string();
            handle.ask(move |host| call_wait(host.world.program(), &effect)).await
        };
        let Some(wait) = wait else { return Outcome::Failed("unavailable".into()) };
        let answer = match codec::encode(&asked) {
            Ok(body) => {
                self.to_node_within(&node, CALL, body, wait).await.ok().and_then(|bytes| codec::decode(&bytes).ok())
            }
            Err(_) => None,
        };
        let Some(answer) = answer else {
            let said = format!("node {node}, where {effect} runs, did not answer");
            handle.tell(move |host| host.world.server_log(said));
            return Outcome::Failed("unavailable".into());
        };
        if let Some(Value::Int(seq)) = answer.field("seq") {
            self.copy_holds(handle, &node, *seq).await;
        }
        let said = |name: &str| match answer.field(name) {
            Some(Value::Text(said)) if !said.is_empty() => Some(said.to_string()),
            _ => None,
        };
        if matches!(answer.field("ok"), Some(Value::Bool(true))) {
            return Outcome::Done(answer.field("result").cloned().unwrap_or(Value::None));
        }
        match (said("failure"), said("reject")) {
            (Some(failure), _) => Outcome::Failed(failure),
            (None, Some(reject)) => Outcome::Rejected(reject),
            (None, None) => Outcome::Failed(String::new()),
        }
    }

    /// A gate's message sent on to the node of its effect's domain: how it ended there, whether it was taken before by
    /// its key, and, when that node does not answer, a failure its sender sends again later.
    pub(crate) async fn forward_gate(&self, handle: &Handle, away: GateAway) -> (Outcome, bool, Option<String>) {
        let asked = record(vec![
            ("gate", Value::text(away.gate.as_str())),
            ("effect", Value::text(away.effect.as_str())),
            ("args", Value::List(away.args.into())),
            ("key", Value::text(away.key.as_str())),
        ]);
        let answer = match codec::encode(&asked) {
            Ok(body) => self.to_node(&away.node, GATE, body).await.ok().and_then(|bytes| codec::decode(&bytes).ok()),
            Err(_) => None,
        };
        let Some(answer) = answer else {
            let said = format!("node {}, where {} runs, did not answer", away.node, away.effect);
            handle.tell(move |host| host.world.server_log(said));
            let why = format!("node {}, which holds what {} changes, does not answer", away.node, away.effect);
            return (Outcome::Failed("elsewhere".into()), false, Some(why));
        };
        let said = |name: &str| match answer.field(name) {
            Some(Value::Text(said)) if !said.is_empty() => Some(said.to_string()),
            _ => None,
        };
        if matches!(answer.field("ok"), Some(Value::Bool(true))) {
            let duplicate = matches!(answer.field("duplicate"), Some(Value::Bool(true)));
            return (Outcome::Done(answer.field("result").cloned().unwrap_or(Value::None)), duplicate, None);
        }
        match said("reject") {
            Some(reject) => (Outcome::Rejected(reject), false, None),
            None => (Outcome::Failed(said("failure").unwrap_or_else(|| "elsewhere".into())), false, None),
        }
    }

    /// On a node of a cluster, whether the person of a device whose account is on another node is known here: asked of
    /// that node when it is not, and false when that node does not answer, so the window waits and asks again.
    pub(crate) async fn resolve_account(&self, handle: &Handle, token: &str) -> bool {
        let key = token_key(token);
        let home = {
            let key = key.clone();
            handle.ask(move |host| host.world.account_home(&key)).await.flatten()
        };
        let Some(home) = home else { return true };
        let asked = codec::encode(&record(vec![("key", Value::text(key.as_str()))])).unwrap_or_default();
        let Some(id) = self.to_node(&home, ACCOUNT, asked).await.ok().and_then(|bytes| codec::decode(&bytes).ok())
        else {
            let said = format!("node {home}, which holds the account of a device, did not answer");
            handle.tell(move |host| host.world.server_log(said));
            return false;
        };
        let token = token.to_string();
        handle.ask(move |host| host.world.know_account(&token, id)).await;
        true
    }

    /// A code of `/account`, given at this node, taken on the node it is on: the token of the new device, none when
    /// there is no such code, busy when the address gave too many, and none of these when that node does not answer.
    pub(crate) async fn join(&self, handle: &Handle, code: String, address: String) -> Option<Joined> {
        let home = {
            let key = code_key(&code);
            handle.ask(move |host| host.world.account_home(&key)).await?
        };
        let Some(home) = home else { return handle.ask(move |host| host.world.join(&code, &address)).await };
        let asked = record(vec![("code", Value::text(code.as_str())), ("address", Value::text(address.as_str()))]);
        let answer = self.to_node(&home, JOIN, codec::encode(&asked).ok()?).await.ok()?;
        match codec::decode(&answer).ok()? {
            Value::Text(_) => Some(Joined::Busy),
            Value::Some(id) => {
                let id = Value::clone(&id);
                handle.ask(move |host| Joined::Token(host.world.new_device(id))).await
            }
            _ => Some(Joined::Unknown),
        }
    }

    /// What every other node says of a person's devices; a node that does not answer says nothing.
    pub(crate) async fn devices_elsewhere(&self, id: &Value) -> Vec<(String, Option<i64>)> {
        let Ok(asked) = codec::encode(&record(vec![("id", id.clone())])) else { return Vec::new() };
        let asking = self.cluster.others().map(|node| self.to_node(&node.name, DEVICES, asked.clone()));
        let mut out = Vec::new();
        for answer in futures_util::future::join_all(asking).await.into_iter().flatten() {
            let Some(Json::List(devices)) = std::str::from_utf8(&answer).ok().and_then(parse_json) else { continue };
            for device in devices {
                let Json::Object(fields) = device else { continue };
                let field = |name: &str| fields.iter().find(|(held, _)| held == name).map(|(_, value)| value);
                let Some(Json::Text(key)) = field("device") else { continue };
                let seen = match field("seen") {
                    Some(Json::Int(seen)) => Some(*seen),
                    _ => None,
                };
                out.push((key.clone(), seen));
            }
        }
        out
    }

    /// A person's devices signed out on every node, but the one `keep` names, or only the one `only` names: how many
    /// went here and on the nodes that answered within five seconds. A node that does not answer is asked again, after
    /// the answer too, until it does, since a device it holds is still the person there.
    pub(crate) async fn sign_out_everywhere(
        self: &Arc<Self>,
        handle: &Handle,
        id: Value,
        keep: Option<String>,
        only: Option<String>,
    ) -> usize {
        let asked = record(vec![
            ("id", id.clone()),
            ("keep", keep.as_deref().map_or(Value::None, Value::text)),
            ("only", only.as_deref().map_or(Value::None, Value::text)),
        ]);
        let here = handle
            .ask(move |host| {
                let gone = host.world.sign_out(&id, keep.as_deref(), only.as_deref()).len();
                // A window of a device that was signed out is closed now, and comes back as a stranger.
                host.close_signed_out();
                gone
            })
            .await
            .unwrap_or(0);
        let Ok(body) = codec::encode(&asked) else { return here };
        let (counts, mut counted) = tokio::sync::mpsc::unbounded_channel::<usize>();
        let mut asking = 0;
        for node in self.cluster.others() {
            asking += 1;
            let (link, node, body, counts) = (self.clone(), node.name.clone(), body.clone(), counts.clone());
            tokio::spawn(async move {
                let mut wait = 100;
                loop {
                    if let Ok(answer) = link.to_node(&node, SIGNOUT, body.clone()).await {
                        let gone = std::str::from_utf8(&answer).ok().and_then(|said| said.trim().parse().ok());
                        let _ = counts.send(gone.unwrap_or(0));
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    wait = (wait * 2).min(BACKOFF_MS);
                }
            });
        }
        let mut total = here;
        let until = tokio::time::Instant::now() + SIGN_OUT_WAIT;
        while asking > 0 {
            match tokio::time::timeout_at(until, counted.recv()).await {
                Ok(Some(gone)) => {
                    total += gone;
                    asking -= 1;
                }
                _ => break,
            }
        }
        total
    }
}

/// What another node sends: a message it hands this one, answered with what this node did with it, done, duplicate,
/// held, or retry; a copy of its state, answered with the number of its commit this node's copy holds; its windows; a
/// call of a domain this node holds, run as the person who made it and answered with its outcome and the number of the
/// commit it made; and what the accounts of devices on this node are asked.
pub(crate) async fn route(shared: &Arc<Shared>, link: &Arc<Link>, req: Request<Incoming>) -> Answer {
    let path = req.uri().path().to_string();
    let (from, value) = match link.read_signed(req).await {
        Ok(got) => got,
        Err(refused) => return refused,
    };
    let handle = &shared.handle;
    let bad = || text(StatusCode::BAD_REQUEST, "");
    let given = |name: &str| match value.field(name) {
        Some(Value::Text(said)) => Some(said.to_string()),
        _ => None,
    };
    match path.as_str() {
        ACCOUNT | JOIN | DEVICES | SIGNOUT => accounts(handle, &path, &from, &value).await,
        ACCEPT => {
            let (Some(group), Some(job)) = (given("group").filter(|group| !group.is_empty()), value.field("job"))
            else {
                return bad();
            };
            let job = crossing_of(job);
            let result = handle
                .ask(move |host| {
                    let before = host.world.seq();
                    let result = host.world.accept(&job, &group);
                    if host.world.seq() != before {
                        host.committed();
                    }
                    host.answer_woken();
                    result
                })
                .await;
            result.map_or_else(stopped, |result| plain(result.to_string()))
        }
        COPY => {
            let seq = handle
                .ask(move |host| {
                    let seq = host.world.apply_copy(&from, &value);
                    host.broadcast(false, None);
                    seq
                })
                .await;
            link.copied.send_modify(|bumped| *bumped += 1);
            seq.map_or_else(stopped, |seq| plain(seq.to_string()))
        }
        PRESENCE => {
            let told = handle
                .ask(move |host| {
                    host.world.apply_presence(&from, &value);
                    host.broadcast(false, None);
                })
                .await;
            told.map_or_else(stopped, |()| plain(String::new()))
        }
        GATE => {
            let (Some(gate), Some(effect), Some(Value::List(args)), Some(key)) =
                (given("gate"), given("effect"), value.field("args"), given("key"))
            else {
                return bad();
            };
            let node = link.cluster.own.clone();
            let away = GateAway { node, gate, effect, args: args.iter().cloned().collect(), key };
            let Some(answered) = handle.ask(move |host| host.gate_from(away)).await else { return stopped() };
            let Ok((Ended { outcome, .. }, duplicate, _)) = answered.await else { return stopped() };
            ended(&outcome, ("duplicate", Value::Bool(duplicate)))
        }
        CALL => {
            let (Some(effect), Some(caller), Some(Value::List(args))) =
                (given("effect"), value.field("caller").cloned(), value.field("args"))
            else {
                return bad();
            };
            let args: Vec<Value> = args.iter().cloned().collect();
            let id = given("callId").filter(|id| !id.is_empty());
            let tenant = value.field("tenant").filter(|tenant| !matches!(tenant, Value::None)).cloned();
            let Some(answered) =
                handle.ask(move |host| host.node_call(&effect, caller, args, id.as_deref(), tenant.as_ref())).await
            else {
                return stopped();
            };
            let Ok(Ended { outcome, seq, .. }) = answered.await else { return stopped() };
            ended(&outcome, ("seq", Value::Int(seq)))
        }
        _ => text(StatusCode::NOT_FOUND, ""),
    }
}

// How a call ended, for the node that sent it: whether it was done, its failure or its reject, its result, and what
// else that node is told.
fn ended(outcome: &Outcome, also: (&str, Value)) -> Answer {
    let (failure, reject) = match outcome {
        Outcome::Failed(failure) => (failure.as_str(), ""),
        Outcome::Rejected(reject) => ("", reject.as_str()),
        Outcome::Waiting => ("busy", ""),
        Outcome::Done(_) => ("", ""),
    };
    let answer = record(vec![
        ("ok", Value::Bool(outcome.ok())),
        ("failure", Value::text(failure)),
        ("reject", Value::text(reject)),
        ("result", if let Outcome::Done(result) = outcome { result.clone() } else { Value::None }),
        also,
    ]);
    codec::encode(&answer).map_or_else(|_| text(StatusCode::BAD_REQUEST, ""), octets)
}

// Whether two signatures are the same, in a time that does not say where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && std::hint::black_box(a.iter().zip(b).fold(0u8, |differ, (x, y)| differ | (x ^ y))) == 0
}

// What another node asks of the accounts of devices on this node, each on the node its token's hash falls on: the
// person of a device, made when new; the person a code of `/account` was made for, once; the devices of a person this
// node holds or saw; and the devices of a person signed out, whose windows here are closed.
async fn accounts(handle: &Handle, path: &str, from: &str, value: &Value) -> Answer {
    let bad = || text(StatusCode::BAD_REQUEST, "");
    let given = |name: &str| match value.field(name) {
        Some(Value::Text(said)) => Some(said.to_string()),
        _ => None,
    };
    match path {
        ACCOUNT => {
            let Some(key) = given("key") else { return bad() };
            let id = handle
                .ask(move |host| host.world.account_home(&key).is_none().then(|| host.world.account_of_key(&key)))
                .await
                .flatten();
            id.and_then(|id| codec::encode(&id).ok()).map_or_else(bad, octets)
        }
        JOIN => {
            let (Some(code), Some(address)) = (given("code"), given("address")) else { return bad() };
            let address = format!("{from}:{address}");
            let taken = handle.ask(move |host| host.world.take_code(&code, &address)).await;
            let answer = match taken {
                Some(Taken::Person(id)) => Value::Some(Arc::new(id)),
                Some(Taken::Busy) => Value::text("busy"),
                Some(Taken::Unknown) | None => Value::None,
            };
            codec::encode(&answer).map_or_else(|_| bad(), octets)
        }
        DEVICES => {
            let Some(id) = value.field("id").cloned() else { return bad() };
            let devices = handle.ask(move |host| host.world.devices_of(&id)).await.unwrap_or_default();
            let listed = devices
                .into_iter()
                .map(|(device, seen)| {
                    Json::Object(vec![
                        ("device".into(), Json::Text(device)),
                        ("seen".into(), seen.map_or(Json::Null, Json::Int)),
                    ])
                })
                .collect();
            json(StatusCode::OK, &Json::List(listed))
        }
        SIGNOUT => {
            let Some(id) = value.field("id").cloned() else { return bad() };
            let (keep, only) = (given("keep"), given("only"));
            let gone = handle
                .ask(move |host| {
                    let gone = host.world.sign_out(&id, keep.as_deref(), only.as_deref()).len();
                    host.close_signed_out();
                    gone
                })
                .await
                .unwrap_or(0);
            json(StatusCode::OK, &Json::Int(i64::try_from(gone).unwrap_or(i64::MAX)))
        }
        _ => text(StatusCode::NOT_FOUND, ""),
    }
}

fn octets(bytes: Vec<u8>) -> Answer {
    hyper::Response::new(Full::new(Bytes::from(bytes)))
}

fn plain(said: String) -> Answer {
    let mut answer = hyper::Response::new(Full::new(Bytes::from(said)));
    answer.headers_mut().insert("content-type", hyper::header::HeaderValue::from_static("text/plain;charset=utf-8"));
    answer
}

fn stopped() -> Answer {
    text(StatusCode::SERVICE_UNAVAILABLE, "the server stops")
}

// What the sender holds between its passes: the requests on their way, and for each other node, how long it waits after
// not answering, what its copy of this one holds, as it last said, and what it was last told of this node's windows,
// with when, since a node started again knows none and is told again within ten seconds.
#[derive(Default)]
struct Sending {
    // The id of each request on its way, with the node it goes to.
    flying: HashMap<String, String>,
    wait_until: HashMap<String, Instant>,
    backoff: HashMap<String, u64>,
    theirs: HashMap<String, i64>,
    told: HashMap<String, (Vec<u8>, Instant)>,
}

impl Sending {
    fn may_send(&self, id: &str, node: &str) -> bool {
        !self.flying.contains_key(id) && self.answers(node)
    }

    // Whether a node is not waited for after it did not answer.
    fn answers(&self, node: &str) -> bool {
        self.wait_until.get(node).is_none_or(|until| *until <= Instant::now())
    }

    // How many more messages may go to a node now.
    fn room(&self, node: &str) -> usize {
        if !self.answers(node) {
            return 0;
        }
        let flying = self.flying.iter().filter(|(id, to)| *to == node && id.starts_with(MESSAGE)).count();
        MESSAGES_AT_ONCE.saturating_sub(flying)
    }
}

// What the id of a message on its way starts with, and its id.
const MESSAGE: &str = "job:";

fn message_id(job: &Crossing) -> String {
    format!("{MESSAGE}{}:{}:{}", job.intent, job.ord, job.key)
}

/// The loop that hands this node's messages to the nodes of their effects' domains, each first of its intention, one at
/// a time, its copy to every other node after each commit, and its windows when they changed; a node that does not
/// answer is tried again, longer each time, up to 10 s. Every five seconds, the windows of a node gone quiet leave the
/// presence of the windows here.
pub(crate) fn start_sender(link: Arc<Link>, handle: Handle) {
    let sending = Arc::new(Mutex::new(Sending::default()));
    let quiet = handle.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(QUIET);
        every.tick().await;
        loop {
            every.tick().await;
            let told = quiet
                .ask(|host: &mut Host| {
                    let screens = host.world.expire_presence();
                    if !screens.is_empty() {
                        host.world.presence_moved(&screens);
                        for screen in &screens {
                            host.broadcast(false, Some(screen));
                        }
                    }
                })
                .await;
            if told.is_none() {
                return;
            }
        }
    });
    tokio::spawn(async move {
        loop {
            if !pass(&link, &handle, &sending).await {
                return;
            }
            let _ = tokio::time::timeout(PASS, link.kick.notified()).await;
        }
    });
}

// One pass of the sender: false once the world's thread has ended.
async fn pass(link: &Arc<Link>, handle: &Handle, sending: &Arc<Mutex<Sending>>) -> bool {
    // What the other nodes' copies hold, for those a copy is not on its way to; and how many messages may go to each,
    // of those not on their way.
    let (since, mut room, flying) = {
        let Ok(state) = sending.lock() else { return false };
        let since: Vec<(String, i64)> = link
            .cluster
            .others()
            .filter(|node| state.may_send(&format!("copy:{}", node.name), &node.name))
            .map(|node| (node.name.clone(), state.theirs.get(&node.name).copied().unwrap_or(0)))
            .collect();
        let room: HashMap<String, usize> =
            link.cluster.others().map(|node| (node.name.clone(), state.room(&node.name))).collect();
        let flying: HashSet<String> = state.flying.keys().filter(|id| id.starts_with(MESSAGE)).cloned().collect();
        (since, room, flying)
    };
    let Some((heads, copies, summary)) = handle
        .ask(move |host: &mut Host| {
            let mut wanted = |job: &Crossing, node: &str| {
                let Some(left) = room.get_mut(node).filter(|left| **left > 0) else { return false };
                let wanted = !flying.contains(&message_id(job));
                *left -= usize::from(wanted);
                wanted
            };
            let heads: Vec<(Value, String, String, Crossing)> = host
                .world
                .remote_heads(&mut wanted)
                .into_iter()
                .map(|(job, node)| (crossing_value(&job), host.world.hand_group(&job), node.to_string(), job))
                .collect();
            let copies: Vec<(String, Value)> = since
                .into_iter()
                .filter_map(|(node, since)| host.world.copy_for(since).map(|copy| (node, copy)))
                .collect();
            (heads, copies, host.world.presence_summary())
        })
        .await
    else {
        return false;
    };
    for (value, group, node, job) in heads {
        let id = message_id(&job);
        let Ok(body) = codec::encode(&record(vec![("group", Value::text(group.as_str())), ("job", value)])) else {
            continue;
        };
        let kicked = link.clone();
        attempt(link, handle, sending, id, node, ACCEPT, body, move |handle, answer| {
            let result: &'static str = match std::str::from_utf8(&answer).unwrap_or("") {
                "done" => "done",
                "duplicate" => "duplicate",
                "held" => "held",
                _ => "retry",
            };
            let link = kicked.clone();
            handle.tell(move |host| {
                let before = host.world.seq();
                host.world.settle_handed(&job, result);
                // The next message of its intention may go now, and does not wait for the next pass.
                if host.world.seq() != before {
                    link.kick.notify_one();
                }
            });
            None
        });
    }
    for (node, copy) in copies {
        let id = format!("copy:{node}");
        let held_by = node.clone();
        let Ok(body) = codec::encode(&copy) else { continue };
        attempt(link, handle, sending, id, node, COPY, body, move |_, answer| {
            let held: i64 = std::str::from_utf8(&answer).ok().and_then(|said| said.trim().parse().ok())?;
            Some(Box::new(move |state: &mut Sending| {
                // A node whose copy went back started again, and knows nothing of this node's windows either.
                if held < state.theirs.get(&held_by).copied().unwrap_or(0) {
                    state.told.remove(&held_by);
                }
                state.theirs.insert(held_by, held);
            }))
        });
    }
    let Ok(windows) = codec::encode(&summary) else { return true };
    for node in link.cluster.others() {
        let id = format!("presence:{}", node.name);
        {
            let Ok(state) = sending.lock() else { return false };
            let same =
                state.told.get(&node.name).is_some_and(|(said, at)| *said == windows && at.elapsed() < PRESENCE_AGAIN);
            if same || !state.may_send(&id, &node.name) {
                continue;
            }
        }
        let (told_to, said) = (node.name.clone(), windows.clone());
        attempt(link, handle, sending, id, node.name.clone(), PRESENCE, windows.clone(), move |_, _| {
            Some(Box::new(move |state: &mut Sending| {
                state.told.insert(told_to, (said, Instant::now()));
            }))
        });
    }
    true
}

// What a request sent changes of the sender's state once it is answered.
type Then = Option<Box<dyn FnOnce(&mut Sending) + Send>>;

// A request to a node, unless one with the same id is on its way or the node is waited for: when it fails, the node is
// tried again later, twice as long each time.
#[expect(clippy::too_many_arguments, reason = "what a request is, where it goes, and what follows its answer")]
fn attempt(
    link: &Arc<Link>,
    handle: &Handle,
    sending: &Arc<Mutex<Sending>>,
    id: String,
    node: String,
    path: &'static str,
    body: Vec<u8>,
    answered: impl FnOnce(&Handle, Bytes) -> Then + Send + 'static,
) {
    {
        let Ok(mut state) = sending.lock() else { return };
        if !state.may_send(&id, &node) {
            return;
        }
        state.flying.insert(id.clone(), node.clone());
    }
    let (link, handle, sending) = (link.clone(), handle.clone(), sending.clone());
    tokio::spawn(async move {
        let sent = link.to_node(&node, path, body).await;
        let then = sent.as_ref().ok().map(|answer| answered(&handle, answer.clone()));
        let Ok(mut state) = sending.lock() else { return };
        state.flying.remove(&id);
        if sent.is_ok() {
            state.backoff.remove(&node);
            if let Some(Some(then)) = then {
                then(&mut state);
            }
        } else {
            let wait = (state.backoff.get(&node).copied().unwrap_or(100) * 2).min(BACKOFF_MS);
            state.backoff.insert(node.clone(), wait);
            state.wait_until.insert(node, Instant::now() + Duration::from_millis(wait));
        }
    });
}
