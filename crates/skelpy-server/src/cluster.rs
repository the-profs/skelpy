//! A server that hosts nodes of a cluster (docs/design/domains.md): the list of nodes from the operator, the routes
//! where it takes what another node sends, the loop that hands a node's own messages to the nodes of their effects'
//! domains with its copy and its windows, and the accounts of devices, each on the node its token's hash falls on. Every
//! request between two servers is signed with the key of the cluster, its head alone, which holds the hash of its body,
//! so nothing of the body of a request no node sent is read. A server hosts one node, or several, each on a thread of
//! its own, as a server alone given `SKELPY_CORES` hosts them all: what one of its nodes asks of another is asked on
//! that one's thread, with no request and nothing to sign.

use crate::connection::{HEAD_WAIT, read_within};
use crate::host::{Ended, Handle, Host};
use crate::nodes::Cluster;
use crate::page::CLUSTER_BYTES;
use crate::routes::{Answer, Core, Shared, json, stopped, text, unread};
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::{Method, Request, StatusCode};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use skelpy_core::hash::{Hash, same, sha256_hex};
use skelpy_core::log::event::{Crossing, crossing_of, crossing_value, record};
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec};
use skelpy_runtime::cluster::{Node, account_domain, node_of};
use skelpy_runtime::world::serve::{GateAway, Joined, code_key, is_token, new_token, token_key, wall_clock};
use skelpy_runtime::world::{Elsewhere, Outcome, Shown, Tell, Together, UpTo, Whole};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The routes of one node of a cluster to another.
pub(crate) const ACCEPT: &str = "/cluster/accept";
const COPY: &str = "/cluster/copy";
const CALL: &str = "/cluster/call";
const ACCOUNT: &str = "/cluster/account";
const JOIN: &str = "/cluster/join";
const DEVICES: &str = "/cluster/devices";
const PRESENCE: &str = "/cluster/presence";
const GATE: &str = "/cluster/gate";
const HEARD: &str = "/cluster/heard";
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
/// How long the other nodes are waited for to sign a person's devices out, or to forget a person, and the services to
/// delete one, before the operator or the person is told which did not; those are asked again after it too, until they do.
pub(crate) const OTHERS_WAIT: Duration = Duration::from_secs(5);
/// How long a message another node took but could not run waits before it is handed to it again, twice as long each
/// time up to the last: held, as what it writes is by a call, or for an effect that node does not have yet.
const HELD_MS: u64 = 100;
const HELD_MS_MOST: u64 = 2_000;
/// How long a call is sent again to a node that cannot be reached and never got it, as one that is started again or
/// gives its log to a new version, before the call fails: the node is down.
const REACH_WAIT: Duration = Duration::from_secs(5);
/// How long after a call sent to a node was not answered it is sent again, twice as long each time up to a second.
const CALL_AGAIN: Duration = Duration::from_millis(50);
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
    use skelpy_core::syntax::ast;
    let queue = prog.effects().find(|one| one.name == effect).map_or(bounds::WAIT_MS_MOST, ast::Effect::wait_ms);
    let ask = prog.secrets().filter_map(ast::Secret::ask_ms).max();
    let ms = u64::try_from(bounds::call_ms(queue, ask)).unwrap_or(u64::MAX);
    Duration::from_millis(ms).saturating_add(ANSWER_WAIT)
}

/// The nodes a server hosts: all of what each holds as it last gave it, and, said once, when they have all started,
/// their threads. A server serves until its process ends, and so do they.
pub(crate) struct Here {
    together: Together,
    cores: std::sync::OnceLock<Vec<Beside>>,
}

// A node hosted: its name, the thread of its world and its way to the others, and whether it was told that another
// gave something it has not taken yet.
struct Beside {
    name: String,
    core: Core,
    told: AtomicBool,
}

impl Here {
    /// The nodes a server of a cluster hosts, none started yet; of a server alone, none.
    pub(crate) fn new(cluster: Option<&Cluster>) -> Here {
        let hosted = cluster.map_or(&[][..], |cluster| &cluster.hosted[..]);
        let whole = cluster.is_some_and(|cluster| cluster.hosted.len() == cluster.nodes.len());
        Here { together: Together::new(hosted, whole), cores: std::sync::OnceLock::new() }
    }

    /// The nodes hosted, said once.
    pub(crate) fn host(&self, cores: Vec<(String, Core)>) {
        let beside = |(name, core)| Beside { name, core, told: AtomicBool::new(false) };
        let _ = self.cores.set(cores.into_iter().map(beside).collect());
    }

    fn all(&self) -> &[Beside] {
        self.cores.get().map_or(&[], Vec::as_slice)
    }

    fn core(&self, node: &str) -> Option<&Core> {
        self.all().iter().find(|beside| beside.name == node).map(|beside| &beside.core)
    }
}

/// A node's way to the other nodes: the cluster, its own name, the nodes its server hosts beside it, one pool of
/// connections kept open to the others, the words of the requests it took, and what wakes those who wait for a copy or
/// for something to send.
pub(crate) struct Link {
    cluster: Cluster,
    pub(crate) own: String,
    here: Arc<Here>,
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    used: Mutex<Words>,
    /// Bumped each time a copy of another node is taken in, for a call that waits for one.
    copied: tokio::sync::watch::Sender<u64>,
    /// Woken by a commit, so what it sends goes at once.
    pub(crate) kick: tokio::sync::Notify,
    // The sign-outs whose count is waited for, by the key of the message that tells each node: the node, and where its
    // count goes.
    signing_out: Mutex<HashMap<String, (String, Counts)>>,
    // What the sender holds between its passes.
    sending: Mutex<Sending>,
}

// The answer of a node that is asked, when it comes.
type Asked<'a> = std::pin::Pin<Box<dyn Future<Output = Result<Bytes, Silent>> + Send + 'a>>;

// Where the nodes that signed a person's devices out are told, each with how many it did.
type Counts = tokio::sync::mpsc::UnboundedSender<(String, usize)>;

/// Why a node gave no answer to a request: what it was, and whether the node may have got the request, and then may
/// have done what it asks.
pub(crate) struct Silent {
    why: String,
    maybe_done: bool,
}

// The single-use words of the requests a node took, with when each may be forgotten, oldest first.
#[derive(Default)]
struct Words {
    seen: HashSet<String>,
    order: VecDeque<(i64, String)>,
}

impl Link {
    /// The way of a node this server hosts to the other nodes, over TLS to those whose address says https, and on
    /// their threads to those hosted `here`.
    ///
    /// # Errors
    /// When the authorities the system trusts cannot be read.
    pub(crate) fn new(cluster: Cluster, own: &str, here: Arc<Here>) -> Result<Link, String> {
        let mut connector = HttpConnector::new();
        connector.set_nodelay(true);
        connector.enforce_http(false);
        let tls = crate::tls::to_nodes(&cluster.authorities)?;
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(connector);
        // A connection is let go of before the other node, which closes one that asks nothing (`HEAD_WAIT`).
        let client = Client::builder(TokioExecutor::new()).pool_idle_timeout(HEAD_WAIT / 2).build(connector);
        Ok(Link {
            cluster,
            own: own.to_string(),
            here,
            client,
            used: Mutex::new(Words::default()),
            copied: tokio::sync::watch::Sender::new(0),
            kick: tokio::sync::Notify::new(),
            signing_out: Mutex::default(),
            sending: Mutex::default(),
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

    // The other nodes of the cluster, on this server and on others.
    fn others(&self) -> impl Iterator<Item = &Node> {
        self.cluster.nodes.iter().filter(|node| node.name != self.own)
    }

    /// All of what this node holds given to the nodes hosted beside it, as it is: each is told, once until it takes
    /// what the others gave, so a node that commits many times while another is busy tells it once.
    pub(crate) fn give(&self, whole: Whole) {
        self.here.together.give(&self.own, whole);
        for beside in self.here.all() {
            if beside.name != self.own && !beside.told.swap(true, Ordering::AcqRel) {
                beside.core.handle.tell(Host::take_beside);
            }
        }
    }

    /// What the nodes this server hosts hold, each as it last gave it, for this node to take, once each gave: it is
    /// told again of what is given from now on.
    pub(crate) fn shown(&self) -> Option<Arc<Shown>> {
        if let Some(own) = self.here.all().iter().find(|beside| beside.name == self.own) {
            own.told.store(false, Ordering::Release);
        }
        self.here.together.shown()
    }

    /// The thread of the world of a node hosted beside this one.
    pub(crate) fn beside(&self, node: &str) -> Option<&Handle> {
        self.here.core(node).map(|core| &core.handle)
    }

    /// Those waiting for a copy of another node are woken: one was taken in.
    pub(crate) fn copied(&self) {
        self.copied.send_modify(|bumped| *bumped += 1);
    }

    /// Whether this node's server hosts a node.
    pub(crate) fn hosts(&self, node: &str) -> bool {
        self.cluster.hosted.iter().any(|hosted| hosted == node)
    }

    /// Whether another server sends this one what its nodes say.
    pub(crate) fn networked(&self) -> bool {
        self.cluster.networked()
    }

    /// The node a device's account is on, by the hash of its token.
    pub(crate) fn account_node(&self, key: &str) -> String {
        node_of(&self.cluster.names(), account_domain(key)).to_string()
    }

    // The signature of a request: an HMAC-SHA256 with the key, of the sending node's name, the node it is for, the
    // route, its time, its word, and the hash of its body, a zero between each two.
    fn sign(&self, (from, to): (&str, &str), path: &str, time: &str, word: &str, body: &str) -> String {
        let signed = [from, to, path, time, word, body].join("\0");
        skelpy_core::value::hex(&Hash::Sha256.keyed(self.cluster.key.as_bytes(), signed.as_bytes()))
    }

    /// A request to another node, signed: the body of its answer, or why there was none, within `ANSWER_WAIT`.
    pub(crate) async fn to_node(&self, node: &str, path: &str, body: impl Into<Bytes>) -> Result<Bytes, Silent> {
        self.to_node_within(node, path, body.into(), ANSWER_WAIT).await
    }

    /// A request to another node, whose answer is waited for as long as `wait`: asked on its thread when this server
    /// hosts it, and else sent to its server, signed. What a node is asked may ask another in turn, so the answer is
    /// one of a kind that is said here, and does not follow from what is asked.
    fn to_node_within<'a>(&'a self, node: &'a str, path: &'a str, body: Bytes, wait: Duration) -> Asked<'a> {
        match self.here.core(node) {
            Some(core) => Box::pin(self.to_core(core, node, path, body, wait)),
            None => Box::pin(self.to_server(node, path, body, wait)),
        }
    }

    // A request to a node this server hosts, taken on its thread as one another server sends is.
    async fn to_core(&self, core: &Core, node: &str, path: &str, body: Bytes, wait: Duration) -> Result<Bytes, Silent> {
        let unsent = |why: String| Silent { why, maybe_done: false };
        let (Some(link), Ok(value)) = (&core.link, codec::decode(&body)) else {
            return Err(unsent(format!("node {node} takes nothing of the others")));
        };
        let asked = taken(link, &core.handle, &self.own, path, value);
        let late = || Silent { why: format!("node {node} did not answer"), maybe_done: true };
        let answer = tokio::time::timeout(wait, asked).await.map_err(|_| late())?;
        let status = answer.status();
        if !status.is_success() {
            return Err(unsent(format!("node {node} answered {}", status.as_u16())));
        }
        let Ok(body) = answer.into_body().collect().await;
        Ok(body.to_bytes())
    }

    // A request to a node of another server, signed.
    async fn to_server(&self, node: &str, path: &str, body: Bytes, wait: Duration) -> Result<Bytes, Silent> {
        let unsent = |why: String| Silent { why, maybe_done: false };
        let late = || Silent { why: format!("node {node} did not answer"), maybe_done: true };
        let url = self
            .cluster
            .nodes
            .iter()
            .find(|one| one.name == node)
            .map(|one| one.url.trim_end_matches('/').to_string())
            .ok_or_else(|| unsent(format!("node {node} is not in the list of nodes")))?;
        let time = wall_clock().to_string();
        let word = new_token();
        let hash = sha256_hex(&body);
        let signature = self.sign((&self.own, node), path, &time, &word, &hash);
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("{url}{path}"))
            .header("x-skelpy-node", &self.own)
            .header("x-skelpy-to", node)
            .header("x-skelpy-time", time)
            .header("x-skelpy-word", word)
            .header("x-skelpy-body", hash)
            .header("x-skelpy-signature", signature)
            .header("content-type", "application/octet-stream")
            .body(Full::new(body))
            .map_err(|why| unsent(why.to_string()))?;
        let asked = async {
            let res = self
                .client
                .request(req)
                .await
                .map_err(|why| Silent { why: why.to_string(), maybe_done: !why.is_connect() })?;
            let status = res.status();
            let read = res.into_body().collect().await;
            let body = read.map_err(|why| Silent { why: why.to_string(), maybe_done: true })?.to_bytes();
            if status.is_success() {
                return Ok(body);
            }
            // A node that refuses a request, or stops as it gives its log to a new version, did not do what it asks.
            Err(unsent(format!("node {node} answered {}", status.as_u16())))
        };
        tokio::time::timeout(wait, asked).await.unwrap_or_else(|_| Err(late()))
    }

    // A call sent to the node of its domain, and again when it was not answered, under the id by which that node runs it
    // once: as long as the call may take, `wait`, when the node may have got it, as one that stopped once it committed
    // did, and else for a moment, when it is not there. So a call is said to have failed only when it did, or when the
    // node did not come back in all that time.
    async fn call_node(&self, node: &str, body: Bytes, wait: Duration) -> Result<Bytes, Silent> {
        let began = tokio::time::Instant::now();
        let (mut maybe_done, mut pause) = (false, CALL_AGAIN);
        loop {
            let left = wait.saturating_sub(began.elapsed());
            let silent = match self.to_node_within(node, CALL, body.clone(), left).await {
                Ok(answer) => return Ok(answer),
                Err(silent) => silent,
            };
            maybe_done |= silent.maybe_done;
            let until = if maybe_done { wait } else { REACH_WAIT.min(wait) };
            if began.elapsed() + pause >= until {
                return Err(Silent { maybe_done, ..silent });
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_secs(1));
        }
    }

    // A request of a node of another server, for this node: signed with the key by the node it names, which is in the
    // list and not hosted here, within the time two clocks may differ, with a word not used before; or refused, with
    // nothing said of why, before any of its body is read. The body is the value it carries, and has the hash that was
    // signed.
    async fn read_signed(&self, req: Request<Incoming>) -> Result<(String, Value), Answer> {
        if req.method() != Method::POST {
            return Err(text(StatusCode::METHOD_NOT_ALLOWED, ""));
        }
        let header =
            |name: &str| req.headers().get(name).and_then(|value| value.to_str().ok()).unwrap_or("").to_string();
        let (from, signature, time, word) =
            (header("x-skelpy-node"), header("x-skelpy-signature"), header("x-skelpy-time"), header("x-skelpy-word"));
        let hash = header("x-skelpy-body");
        let known = self.cluster.networked()
            && self.cluster.nodes.iter().any(|node| node.name == from)
            && !self.cluster.hosted.contains(&from);
        let want = self.sign((&from, &self.own), req.uri().path(), &time, &word, &hash);
        let signed = same(want.as_bytes(), signature.as_bytes());
        if !known || !signed {
            return Err(text(StatusCode::FORBIDDEN, ""));
        }
        let now = wall_clock();
        let in_time = time.parse::<i64>().is_ok_and(|at| (now - at).abs() <= SKEW_MS);
        if !in_time || !is_token(&word) || !self.fresh_word(format!("{from}\0{word}"), now) {
            return Err(text(StatusCode::FORBIDDEN, ""));
        }
        let body = read_within(req.into_body(), CLUSTER_BYTES, ANSWER_WAIT).await.map_err(unread)?;
        if sha256_hex(&body) != hash {
            return Err(text(StatusCode::FORBIDDEN, ""));
        }
        codec::decode(&body).map(|value| (from, value)).map_err(|_| text(StatusCode::BAD_REQUEST, ""))
    }

    // Once this node's copy of another holds a commit, or after two seconds, when the copy is late.
    async fn copy_holds(&self, handle: &Handle, node: &str, commit: UpTo) {
        let until = tokio::time::Instant::now() + COPY_WAIT;
        let mut copied = self.copied.subscribe();
        loop {
            let node = node.to_string();
            let held = handle.ask(move |host| host.world.copy_up_to(&node)).await;
            if held.is_none_or(|held| held.holds(commit)) {
                return;
            }
            if tokio::time::timeout_at(until, copied.changed()).await.is_err() {
                return;
            }
        }
    }

    /// The answers heard of calls this node sent to others, each its node, who made it, and its id: each node is told of
    /// its own, and lets go of their ids. A node that is not reached keeps them their thirty days.
    pub(crate) fn say_heard(self: &Arc<Self>, net: &tokio::runtime::Handle, heard: Vec<(String, Value, String)>) {
        let mut of_node: BTreeMap<String, Vec<(Value, String)>> = BTreeMap::new();
        for (node, caller, id) in heard {
            of_node.entry(node).or_default().push((caller, id));
        }
        for (node, calls) in of_node {
            // A node hosted beside this one is told on its thread.
            if let Some(beside) = self.beside(&node) {
                beside.tell(move |host| heard_here(host, &calls));
                continue;
            }
            let said =
                |(caller, id): (Value, String)| record(vec![("caller", caller), ("id", Value::text(id.as_str()))]);
            let calls: Vec<Value> = calls.into_iter().map(said).collect();
            let Ok(body) = codec::encode(&record(vec![("calls", Value::List(calls.into()))])) else { continue };
            let link = self.clone();
            net.spawn(async move {
                let _ = link.to_node(&node, HEARD, body).await;
            });
        }
    }

    /// A call sent to the node of its domain: the outcome there, once this node's copy holds the commit it made, so the
    /// window that made it sees what it did, and what the call told that window.
    pub(crate) async fn forward(
        self: &Arc<Self>,
        handle: &Handle,
        effect: &str,
        away: Elsewhere,
        args: Vec<Value>,
        id: &str,
    ) -> (Outcome, Vec<Tell>) {
        // A call its window gave no id, as one of the operator, is given one here, so it runs once though it is sent again;
        // and this node, which then sends it no more, says it heard the answer, as a window says of its own.
        let made = id.is_empty().then(new_token);
        let id = made.clone().unwrap_or_else(|| id.to_string());
        let caller = made.as_ref().map(|_| away.caller.clone());
        let asked = record(vec![
            ("effect", Value::text(effect)),
            ("caller", away.caller),
            ("args", Value::List(args.into())),
            ("callId", Value::text(id.as_str())),
            ("tenant", away.tenant.unwrap_or(Value::None)),
        ]);
        let node = away.node;
        let wait = {
            let effect = effect.to_string();
            handle.ask(move |host| call_wait(host.world.program(), &effect)).await
        };
        let unavailable = || (Outcome::Failed("unavailable".into()), Vec::new());
        let Some(wait) = wait else { return unavailable() };
        let answer = match codec::encode(&asked) {
            Ok(body) => self.call_node(&node, body.into(), wait).await,
            Err(_) => Err(Silent { why: "the call is too large".into(), maybe_done: false }),
        };
        let answer = match answer.map(|bytes| codec::decode(&bytes)) {
            Ok(Ok(answer)) => answer,
            unanswered => {
                let (why, maybe_done) = match unanswered {
                    Err(silent) => (silent.why, silent.maybe_done),
                    Ok(_) => ("its answer does not read".into(), true),
                };
                let done = if maybe_done { ", and may have run it" } else { ", and did not run it" };
                let said = format!("node {node}, where {effect} runs, did not answer{done}: {why}");
                handle.tell(move |host| host.world.server_log(said));
                return unavailable();
            }
        };
        if let Some(caller) = caller {
            self.say_heard(&tokio::runtime::Handle::current(), vec![(node.clone(), caller, id)]);
        }
        if let (Some(Value::Int(opened)), Some(Value::Int(seq))) = (answer.field("opened"), answer.field("seq")) {
            self.copy_holds(handle, &node, UpTo { opened: *opened, seq: *seq }).await;
        }
        let said = |name: &str| match answer.field(name) {
            Some(Value::Text(said)) if !said.is_empty() => Some(said.to_string()),
            _ => None,
        };
        if matches!(answer.field("ok"), Some(Value::Bool(true))) {
            let told = answer.field("told").map(tells_of).unwrap_or_default();
            return (Outcome::Done(answer.field("result").cloned().unwrap_or(Value::None)), told);
        }
        let outcome = match (said("failure"), said("reject")) {
            (Some(failure), _) => Outcome::Failed(failure),
            (None, Some(reject)) => Outcome::Rejected(reject),
            (None, None) => Outcome::Failed(String::new()),
        };
        (outcome, Vec::new())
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

    /// The person of a device whose account is on another node made known here, as that node says it: whether the device
    /// has one, which that node makes when it is new and `make` says so; and none when that node does not answer, so the
    /// window waits and asks again. A device whose account is on this node has one when this node knows it.
    pub(crate) async fn resolve_account(&self, handle: &Handle, token: &str, make: bool) -> Option<bool> {
        let key = token_key(token);
        let here = {
            let (key, token) = (key.clone(), token.to_string());
            handle.ask(move |host| host.world.account_home(&key).ok_or_else(|| host.world.person_of(&token).is_some()))
        };
        let home = match here.await? {
            Ok(home) => home,
            Err(known) => return Some(known),
        };
        let asked = record(vec![("key", Value::text(key.as_str())), ("make", Value::Bool(make))]);
        let answer = self.to_node(&home, ACCOUNT, codec::encode(&asked).unwrap_or_default()).await;
        let id = match answer.ok().and_then(|bytes| codec::decode(&bytes).ok()) {
            Some(Value::Some(id)) => Value::clone(&id),
            Some(_) => return Some(false),
            None => {
                let said = format!("node {home}, which holds the account of a device, did not answer");
                handle.tell(move |host| host.world.server_log(said));
                return None;
            }
        };
        let token = token.to_string();
        handle.ask(move |host| host.world.know_account(&token, id)).await?;
        Some(true)
    }

    /// A code of `/account`, given at this node: the token of the new device, unknown when there is no such code, busy
    /// when the address gave too many, and none of these when a node that is asked does not answer. The codes an
    /// address gives are counted at one node, whichever node it gives them at, so it may give no more of them in a
    /// cluster than on a server alone.
    pub(crate) async fn join(&self, handle: &Handle, code: String, address: String) -> Option<Joined> {
        let counts = {
            let address = address.clone();
            handle.ask(move |host| host.world.address_home(&address)).await?
        };
        let taken = match counts {
            None => self.take_code(handle, code, address).await?,
            Some(node) => {
                let asked =
                    record(vec![("code", Value::text(code.as_str())), ("address", Value::text(address.as_str()))]);
                self.ask_code(&node, &asked).await?
            }
        };
        match taken {
            Taken::Person(id) => handle.ask(move |host| Joined::Token(host.world.new_device(id))).await,
            Taken::Unknown => Some(Joined::Unknown),
            Taken::Busy => Some(Joined::Busy),
        }
    }

    // On the node that counts the codes an address gives: the person a code was made for, asked of the node it is on.
    async fn take_code(&self, handle: &Handle, code: String, address: String) -> Option<Taken> {
        let home = {
            let (key, address) = (code_key(&code), address.clone());
            handle.ask(move |host| host.world.try_code(&address).then(|| host.world.account_home(&key))).await?
        };
        let taken = match home {
            None => Some(Taken::Busy),
            Some(None) => handle.ask(move |host| host.world.take_code(&code)).await.map(Taken::of),
            Some(Some(node)) => self.ask_code(&node, &record(vec![("code", Value::text(code.as_str()))])).await,
        };
        // One that was there, and one whose node did not answer, is not one that is not there.
        if !matches!(taken, Some(Taken::Unknown | Taken::Busy)) {
            handle.tell(move |host| host.world.found_code(&address));
        }
        taken
    }

    // What another node says of a code: none when it does not answer.
    async fn ask_code(&self, node: &str, asked: &Value) -> Option<Taken> {
        let answer = self.to_node(node, JOIN, codec::encode(asked).ok()?).await.ok()?;
        Some(match codec::decode(&answer).ok()? {
            Value::Text(_) => Taken::Busy,
            Value::Some(id) => Taken::Person(Value::clone(&id)),
            _ => Taken::Unknown,
        })
    }

    /// What every other node says of a person's devices; a node that does not answer says nothing.
    pub(crate) async fn devices_elsewhere(&self, id: &Value) -> Vec<(String, Option<i64>)> {
        let Ok(asked) = codec::encode(&record(vec![("id", id.clone())])) else { return Vec::new() };
        let asking = self.others().map(|node| self.to_node(&node.name, DEVICES, asked.clone()));
        let mut out = Vec::new();
        for answer in futures_util::future::join_all(asking).await.into_iter().flatten() {
            let Some(Json::List(devices)) = std::str::from_utf8(&answer).ok().and_then(|text| parse_json(text).ok())
            else {
                continue;
            };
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
    /// went here and on the nodes that said so within five seconds, and the nodes that did not. Each is told by a message
    /// of this node's log, handed to it until it takes it, so one that is down, or this one stopped meanwhile, leaves no
    /// device the person's.
    pub(crate) async fn sign_out_everywhere(
        self: &Arc<Self>,
        handle: &Handle,
        id: Value,
        keep: Option<String>,
        only: Option<String>,
    ) -> SignedOut {
        let (counts, mut counted) = tokio::sync::mpsc::unbounded_channel::<(String, usize)>();
        let link = self.clone();
        let told = handle
            .ask(move |host| {
                let before = host.world.seq();
                let (gone, told) = host.world.sign_out_everywhere(&id, keep.as_deref(), only.as_deref());
                // A window of a device that was signed out is closed now, and comes back as a stranger.
                host.close_signed_out();
                // What each node answers is waited for from before the message can go.
                if let Ok(mut waiting) = link.signing_out.lock() {
                    waiting.extend(told.iter().map(|(node, key)| (key.clone(), (node.clone(), counts.clone()))));
                }
                if host.world.seq() != before {
                    host.committed();
                }
                (gone, told)
            })
            .await;
        let Some((mut gone, told)) = told else { return SignedOut::default() };
        let mut waiting: Vec<String> = told.iter().map(|(node, _)| node.clone()).collect();
        let until = tokio::time::Instant::now() + OTHERS_WAIT;
        while !waiting.is_empty()
            && let Ok(Some((node, count))) = tokio::time::timeout_at(until, counted.recv()).await
        {
            gone += count;
            waiting.retain(|one| *one != node);
        }
        if let Ok(mut held) = self.signing_out.lock() {
            for (_, key) in told {
                held.remove(&key);
            }
        }
        SignedOut { gone, waiting }
    }

    // A request came from a node: one that did not answer before is there again, and what waited to be sent to it goes
    // now, as a sign-out or a forget it was down for.
    fn heard(&self, from: &str) {
        let Ok(mut state) = self.sending.lock() else { return };
        if state.wait_until.remove(from).is_some_and(|until| until > Instant::now()) {
            state.backoff.remove(from);
            self.kick.notify_one();
        }
    }

    // A node said how many devices it signed out, for the message of a key: told to who waits for the count.
    fn signed_out(&self, key: &str, count: usize) {
        if let Ok(mut held) = self.signing_out.lock()
            && let Some((node, counts)) = held.remove(key)
        {
            let _ = counts.send((node, count));
        }
    }
}

/// How many devices of a person were signed out, and the nodes that have not said they did, which are told until they do.
#[derive(Default)]
pub(crate) struct SignedOut {
    pub(crate) gone: usize,
    pub(crate) waiting: Vec<String>,
}

// What a code given at `/account` came to: the person it was made for; none, when there is no such code, or it ran out;
// or its address gave too many that were not there.
#[derive(Clone, Debug)]
enum Taken {
    Person(Value),
    Unknown,
    Busy,
}

impl Taken {
    fn of(person: Option<Value>) -> Taken {
        person.map_or(Taken::Unknown, Taken::Person)
    }
}

/// What a node of another server sends one this server hosts, which the request names: read once it is found signed,
/// and taken as what a node hosted here sends is.
pub(crate) async fn route(shared: &Arc<Shared>, req: Request<Incoming>) -> Answer {
    let path = req.uri().path().to_string();
    let to = req.headers().get("x-skelpy-to").and_then(|value| value.to_str().ok()).unwrap_or("");
    let core = shared.cores.iter().find(|core| core.link.as_ref().is_some_and(|link| link.own == to));
    let Some((core, link)) = core.and_then(|core| Some((core, core.link.as_ref()?))) else {
        return text(StatusCode::FORBIDDEN, "");
    };
    let (from, value) = match link.read_signed(req).await {
        Ok(got) => got,
        Err(refused) => {
            if refused.status() == StatusCode::FORBIDDEN {
                core.handle.tell(|host| {
                    host.world.server_log(
                        "refused a request as of a node: the key of the cluster does not sign it, or its clock is far from this one's, or it was sent before",
                    );
                });
            }
            return refused;
        }
    };
    taken(link, &core.handle, &from, &path, value).await
}

/// What another node sends: a message it hands this one, answered with what this node did with it, done, duplicate,
/// held, or retry; a copy of its state, answered with the number of its commit this node's copy holds; its windows; a
/// call of a domain this node holds, run as the person who made it and answered with its outcome and the number of the
/// commit it made; the calls it sent here whose answers were heard, whose ids are let go of; and what the accounts of
/// devices on this node are asked.
async fn taken(link: &Arc<Link>, handle: &Handle, from: &str, path: &str, value: Value) -> Answer {
    link.heard(from);
    let from = from.to_string();
    let bad = || text(StatusCode::BAD_REQUEST, "");
    let given = |name: &str| match value.field(name) {
        Some(Value::Text(said)) => Some(said.to_string()),
        _ => None,
    };
    match path {
        ACCOUNT | JOIN | DEVICES => accounts(link, handle, path, &value).await,
        ACCEPT => {
            let (Some(group), Some(job)) = (given("group").filter(|group| !group.is_empty()), value.field("job"))
            else {
                return bad();
            };
            let job = crossing_of(job);
            let result = handle.ask(move |host| accepted(host, &job, &group)).await;
            result.map_or_else(stopped, plain)
        }
        COPY => {
            let up_to = handle
                .ask(move |host| {
                    let up_to = host.world.apply_copy(&from, &value);
                    host.broadcast(None);
                    up_to
                })
                .await;
            link.copied();
            up_to.map_or_else(stopped, |up_to| plain(up_to.to_string()))
        }
        PRESENCE => {
            let told = handle.ask(move |host| host.world.apply_presence(&from, &value)).await;
            told.map_or_else(stopped, |()| plain(String::new()))
        }
        GATE => {
            let (Some(gate), Some(effect), Some(Value::List(args)), Some(key)) =
                (given("gate"), given("effect"), value.field("args"), given("key"))
            else {
                return bad();
            };
            let node = link.own.clone();
            let away = GateAway { node, gate, effect, args: args.iter().cloned().collect(), key };
            let Some(answered) = handle.ask(move |host| host.gate_from(away)).await else { return stopped() };
            let Ok((Ended { outcome, .. }, duplicate, _)) = answered.await else { return stopped() };
            ended(&outcome, vec![("duplicate", Value::Bool(duplicate))])
        }
        HEARD => {
            let calls: Vec<(Value, String)> = value
                .field("calls")
                .map(|calls| {
                    let call = |call: &Value| match (call.field("caller"), call.field("id")) {
                        (Some(caller), Some(Value::Text(id))) => Some((caller.clone(), id.to_string())),
                        _ => None,
                    };
                    calls.items().iter().filter_map(call).collect()
                })
                .unwrap_or_default();
            handle.tell(move |host| heard_here(host, &calls));
            plain(String::new())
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
            let (answer, answered) = crate::host::answering();
            let asked = handle.ask(move |host| {
                host.node_call(&effect, caller, args, id.as_deref(), tenant.as_ref(), answer);
            });
            let (Some(()), Ok(Ended { outcome, up_to, told })) = (asked.await, answered.await) else {
                return stopped();
            };
            let also =
                vec![("opened", Value::Int(up_to.opened)), ("seq", Value::Int(up_to.seq)), ("told", told_value(told))];
            ended(&outcome, also)
        }
        _ => text(StatusCode::NOT_FOUND, ""),
    }
}

// The answers of calls another node sent here were heard by who made them: their ids are let go of.
fn heard_here(host: &mut Host, calls: &[(Value, String)]) {
    for (caller, id) in calls {
        host.world.heard_by(caller, [id.as_str()]);
    }
}

// A job another node sent, done here: how it ended, and for a sign-out how many devices it took, which is what this node
// held of the person's before and does not after.
fn accepted(host: &mut Host, job: &Crossing, group: &str) -> String {
    let before = host.world.seq();
    let signs_out = job.args.first().filter(|_| job.kind == "signout").cloned();
    let devices = |host: &Host| signs_out.as_ref().map(|id| host.world.devices_of(id).len());
    let held = devices(host);
    let result = host.world.accept(job, group);
    if host.world.seq() != before {
        host.committed();
    }
    host.answer_woken();
    match held.zip(devices(host)) {
        Some((before, after)) => {
            host.close_signed_out();
            format!("{result} {}", before.saturating_sub(after))
        }
        None => result.to_string(),
    }
}

// What a call tells the window that made it, for the node that window is on.
fn told_value(told: Vec<Tell>) -> Value {
    let one = |tell: Tell| {
        record(vec![
            ("op", Value::text(tell.op.as_str())),
            ("arg", Value::text(tell.arg.as_str())),
            ("args", Value::List(tell.args.into())),
            ("tenant", tell.tenant.unwrap_or(Value::None)),
        ])
    };
    Value::List(told.into_iter().map(one).collect::<Vec<_>>().into())
}

// The same as the other node said it; which window hears it is said where it lands.
fn tells_of(told: &Value) -> Vec<Tell> {
    let text = |tell: &Value, name: &str| match tell.field(name) {
        Some(Value::Text(text)) => text.to_string(),
        _ => String::new(),
    };
    let one = |tell: &Value| Tell {
        op: text(tell, "op"),
        arg: text(tell, "arg"),
        args: tell.field("args").map(|args| args.items().to_vec()).unwrap_or_default(),
        who: "".into(),
        tenant: tell.field("tenant").filter(|tenant| !matches!(tenant, Value::None)).cloned(),
    };
    told.items().iter().map(one).collect()
}

// How a call ended, for the node that sent it: whether it was done, its failure or its reject, its result, and what
// else that node is told.
fn ended(outcome: &Outcome, also: Vec<(&str, Value)>) -> Answer {
    let (failure, reject) = match outcome {
        Outcome::Failed(failure) => (failure.as_str(), ""),
        Outcome::Rejected(reject) => ("", reject.as_str()),
        Outcome::Waiting => ("busy", ""),
        Outcome::Done(_) => ("", ""),
    };
    let mut fields = vec![
        ("ok", Value::Bool(outcome.ok())),
        ("failure", Value::text(failure)),
        ("reject", Value::text(reject)),
        ("result", if let Outcome::Done(result) = outcome { result.clone() } else { Value::None }),
    ];
    fields.extend(also);
    codec::encode(&record(fields)).map_or_else(|_| text(StatusCode::BAD_REQUEST, ""), octets)
}

// What another node asks of the accounts of devices on this node, each on the node its token's hash falls on: the
// person of a device, none when it is new and is not to be made one; the person a code of `/account` was made for, once;
// and the devices of a person this node holds or saw.
async fn accounts(link: &Link, handle: &Handle, path: &str, value: &Value) -> Answer {
    let bad = || text(StatusCode::BAD_REQUEST, "");
    let given = |name: &str| match value.field(name) {
        Some(Value::Text(said)) => Some(said.to_string()),
        _ => None,
    };
    match path {
        ACCOUNT => {
            let Some(key) = given("key") else { return bad() };
            let make = matches!(value.field("make"), Some(Value::Bool(true)));
            let found = handle
                .ask(move |host| {
                    // An account is on this node alone; one asked of another is a list of nodes that differs.
                    if host.world.account_home(&key).is_some() {
                        return None;
                    }
                    Some(if make {
                        Some(host.world.account_of_key(&key))
                    } else {
                        host.world.known_account(&key).cloned()
                    })
                })
                .await;
            let Some(found) = found else { return stopped() };
            let Some(id) = found else { return bad() };
            codec::encode(&id.map_or(Value::None, |id| Value::Some(Arc::new(id)))).map_or_else(|_| bad(), octets)
        }
        JOIN => {
            let Some(code) = given("code") else { return bad() };
            // With the address that gave it, this node counts for the address, and asks the node the code is on;
            // without, that is this one.
            let taken = match given("address") {
                Some(address) => link.take_code(handle, code, address).await,
                None => handle.ask(move |host| host.world.take_code(&code)).await.map(Taken::of),
            };
            let answer = match taken {
                Some(Taken::Person(id)) => Value::Some(Arc::new(id)),
                Some(Taken::Busy) => Value::text("busy"),
                Some(Taken::Unknown) => Value::None,
                None => return stopped(),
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

// What the sender holds between its passes: the requests on their way, and for each other node, how long it waits after
// not answering, what its copy of this one holds, as it last said, and what it was last told of this node's windows,
// with when, since a node started again knows none and is told again within ten seconds.
#[derive(Default)]
struct Sending {
    // The id of each request on its way, with the node it goes to.
    flying: HashMap<String, String>,
    wait_until: HashMap<String, Instant>,
    backoff: HashMap<String, u64>,
    theirs: HashMap<String, UpTo>,
    // The messages the other node could not run for now, each until when it waits to be handed again, and how long.
    held: HashMap<String, (Instant, u64)>,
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
/// answer is tried again, longer each time, up to 10 s, or as soon as it asks something of this one. Every five
/// seconds, the windows of a node gone quiet leave the presence of the windows here.
pub(crate) fn start_sender(link: Arc<Link>, handle: Handle) {
    let quiet = handle.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(QUIET);
        every.tick().await;
        loop {
            every.tick().await;
            let told = quiet
                .ask(|host: &mut Host| {
                    let screens = host.world.expire_presence();
                    host.world.presence_moved(&screens);
                })
                .await;
            if told.is_none() {
                return;
            }
        }
    });
    tokio::spawn(async move {
        loop {
            if !pass(&link, &handle).await {
                return;
            }
            let _ = tokio::time::timeout(PASS, link.kick.notified()).await;
        }
    });
}

// One pass of the sender: false once the world's thread has ended.
async fn pass(link: &Arc<Link>, handle: &Handle) -> bool {
    // What the other nodes' copies hold, for those a copy is not on its way to; and how many messages may go to each,
    // of those not on their way.
    let (theirs, mut room, flying) = {
        let Ok(mut state) = link.sending.lock() else { return false };
        // A node hosted beside this one takes what this one holds as it is, and is sent no copy.
        let theirs: Vec<(String, UpTo)> = link
            .others()
            .filter(|node| !link.hosts(&node.name))
            .filter(|node| state.may_send(&format!("copy:{}", node.name), &node.name))
            .map(|node| (node.name.clone(), state.theirs.get(&node.name).copied().unwrap_or_default()))
            .collect();
        let room: HashMap<String, usize> =
            link.others().map(|node| (node.name.clone(), state.room(&node.name))).collect();
        let now = Instant::now();
        // One no longer held, which was not asked again for as long, is gone from the outbox.
        state.held.retain(|_, (until, _)| *until + Duration::from_millis(2 * HELD_MS_MOST) > now);
        let held = state.held.iter().filter(|(_, (until, _))| *until > now).map(|(id, _)| id);
        let flying: HashSet<String> =
            state.flying.keys().filter(|id| id.starts_with(MESSAGE)).chain(held).cloned().collect();
        (theirs, room, flying)
    };
    let Some((heads, copies, summary)) = handle
        .ask(move |host: &mut Host| {
            let mut wanted = |job: &Crossing, node: &str| {
                let Some(left) = room.get_mut(node).filter(|left| **left > 0) else { return false };
                let wanted = !flying.contains(&message_id(job));
                *left -= usize::from(wanted);
                wanted
            };
            let heads: Vec<(String, String, Crossing)> = host
                .world
                .remote_heads(&mut wanted)
                .into_iter()
                .map(|(job, node)| (host.world.hand_group(&job), node.to_string(), job))
                .collect();
            let copies: Vec<(String, Value)> = theirs
                .into_iter()
                .filter_map(|(node, held)| host.world.copy_for(held).map(|copy| (node, copy)))
                .collect();
            (heads, copies, host.world.presence_summary())
        })
        .await
    else {
        return false;
    };
    for (group, node, job) in heads {
        hand_message(link, handle, &group, node, job);
    }
    for (node, copy) in copies {
        let id = format!("copy:{node}");
        let held_by = node.clone();
        let Ok(body) = codec::encode(&copy) else { continue };
        attempt(link, handle, id, node, COPY, body, move |_, answer| {
            let held: UpTo = std::str::from_utf8(&answer).ok()?.parse().ok()?;
            Some(Box::new(move |state: &mut Sending| {
                // A node whose copy went back started again, and knows nothing of this node's windows either.
                if state.theirs.get(&held_by).is_some_and(|before| !held.holds(*before)) {
                    state.told.remove(&held_by);
                }
                state.theirs.insert(held_by, held);
            }))
        });
    }
    let Ok(windows) = codec::encode(&summary) else { return true };
    for node in link.others() {
        let id = format!("presence:{}", node.name);
        {
            let Ok(state) = link.sending.lock() else { return false };
            let same =
                state.told.get(&node.name).is_some_and(|(said, at)| *said == windows && at.elapsed() < PRESENCE_AGAIN);
            if same || !state.may_send(&id, &node.name) {
                continue;
            }
        }
        let (told_to, said) = (node.name.clone(), windows.clone());
        attempt(link, handle, id, node.name.clone(), PRESENCE, windows.clone(), move |_, _| {
            Some(Box::new(move |state: &mut Sending| {
                state.told.insert(told_to, (said, Instant::now()));
            }))
        });
    }
    true
}

// A message handed to the node of its effect's domain, which is settled here by what that node did with it: one it took
// is done, and one it could not run now waits, longer each time.
fn hand_message(link: &Arc<Link>, handle: &Handle, group: &str, node: String, job: Crossing) {
    let id = message_id(&job);
    let sent = record(vec![("group", Value::text(group)), ("job", crossing_value(&job))]);
    let Ok(body) = codec::encode(&sent) else { return };
    let (kicked, held_id) = (link.clone(), id.clone());
    attempt(link, handle, id, node, ACCEPT, body, move |handle, answer| {
        let said = std::str::from_utf8(&answer).unwrap_or("");
        let (word, count) = said.split_once(' ').unwrap_or((said, ""));
        if let Ok(count) = count.parse() {
            kicked.signed_out(&job.key, count);
        }
        let result: &'static str = match word {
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
        let waits = matches!(result, "held" | "retry");
        Some(Box::new(move |state: &mut Sending| {
            let before = state.held.remove(&held_id).map_or(HELD_MS / 2, |(_, wait)| wait);
            if waits {
                let wait = (before * 2).min(HELD_MS_MOST);
                state.held.insert(held_id, (Instant::now() + Duration::from_millis(wait), wait));
            }
        }))
    });
}

// What a request sent changes of the sender's state once it is answered.
type Then = Option<Box<dyn FnOnce(&mut Sending) + Send>>;

// A request to a node, unless one with the same id is on its way or the node is waited for: when it fails, the node is
// tried again later, twice as long each time.
fn attempt(
    link: &Arc<Link>,
    handle: &Handle,
    id: String,
    node: String,
    path: &'static str,
    body: Vec<u8>,
    answered: impl FnOnce(&Handle, Bytes) -> Then + Send + 'static,
) {
    {
        let Ok(mut state) = link.sending.lock() else { return };
        if !state.may_send(&id, &node) {
            return;
        }
        state.flying.insert(id.clone(), node.clone());
    }
    let (link, handle) = (link.clone(), handle.clone());
    tokio::spawn(async move {
        let sent = link.to_node(&node, path, body).await;
        let then = sent.as_ref().ok().map(|answer| answered(&handle, answer.clone()));
        let Ok(mut state) = link.sending.lock() else { return };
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

#[cfg(test)]
mod tests {
    use super::*;

    // A node that was down was tried again up to ten seconds after it was back, and the devices signed out meanwhile
    // were the person's there until then.
    #[test]
    fn a_node_that_asks_something_is_there_again() {
        let given = |name: &str| {
            Some(match name {
                "SKELPY_NODES" => "a=http://127.0.0.1:1,b=http://127.0.0.1:2".to_string(),
                "SKELPY_NODE" => "a".to_string(),
                "SKELPY_CLUSTER_KEY" => "a key of the cluster, at least 32 characters".to_string(),
                _ => return None,
            })
        };
        let cluster = Cluster::of_env(given).expect("it reads").expect("a cluster");
        let link = Link::new(cluster, "a", Arc::new(Here::new(None))).expect("a link");
        let answers = || link.sending.lock().expect("the sender's").answers("b");
        {
            let mut state = link.sending.lock().expect("the sender's");
            state.backoff.insert("b".into(), BACKOFF_MS);
            state.wait_until.insert("b".into(), Instant::now() + Duration::from_millis(BACKOFF_MS));
        }
        assert!(!answers());
        link.heard("b");
        assert!(answers());
        assert!(
            !link.sending.lock().expect("the sender's").backoff.contains_key("b"),
            "and is tried at once when late"
        );
    }
}
