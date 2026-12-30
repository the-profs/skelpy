//! Two nodes of a cluster in one process: a device whose account is on the other node is that node's person here, asked
//! once; a node that does not answer keeps such a device out rather than making it a stranger; and a request between
//! nodes is taken only when it is signed with the cluster's key by another node, once. The codes of `/account` an
//! address gives are counted for the cluster, and a cookie that holds no token of a server is no device.

mod common;
#[path = "../../../conformance/runner/src/port.rs"]
mod port;
#[allow(dead_code, reason = "each test uses a part of it")]
#[path = "../../../conformance/runner/src/service.rs"]
mod service;

use common::{
    Authority, KEY, Over, Window, folder, on_cores, program, row_on, rows_on, socket_opens, started, token_on, viewed,
};
use port::free_port;
use service::{Answer, service};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::cluster::{account_domain, group_domain, node_of};
use skelpy_runtime::world::serve::{new_token, token_key};
use skelpy_server::Cluster;
use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const PROGRAM: &str = "shared opened = 0

effect count_open() {
  allow anyone
  opened <- opened + 1
}

effect open_once() {
  allow anyone
  if opened > 0 {
    reject \"open\"
  }
  opened <- 1
}
";

// The nodes of the cluster.
const NODES: [&str; 2] = ["a", "b"];

// A node of the cluster, listening on its port.
fn node(own: &str, a: u16, b: u16) -> u16 {
    node_over(own, a, b, &Over::Clear)
}

fn node_over(own: &str, a: u16, b: u16, over: &Over) -> u16 {
    started(program(&folder("cluster"), PROGRAM), own, (a, b), over, false)
}

// A request and its answer, its status and its body.
fn request(port: u16, head: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("it connects");
    stream.set_read_timeout(Some(Duration::from_secs(10))).expect("a timeout");
    let head = format!("{head}host: 127.0.0.1:{port}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
    stream.write_all(head.as_bytes()).expect("sent");
    stream.write_all(body).expect("sent");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("read");
    let split = answer.windows(4).position(|four| four == b"\r\n\r\n").expect("a head");
    let status =
        String::from_utf8_lossy(&answer[..split]).split(' ').nth(1).expect("a status").parse().expect("a number");
    (status, answer[split + 4..].to_vec())
}

// The head of a request between nodes, signed as `docs/spec/protocols.md` says.
fn signed((from, to): (&str, &str), key: &str, path: &str, time: i64, word: &str, body: &[u8]) -> String {
    let hash = skelpy_core::value::hex(ring::digest::digest(&ring::digest::SHA256, body).as_ref());
    let text = format!("{from}\0{to}\0{path}\0{time}\0{word}\0{hash}");
    let tag = ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes()), text.as_bytes());
    let signature = skelpy_core::value::hex(tag.as_ref());
    format!(
        "POST {path} HTTP/1.1\r\nx-skelpy-node: {from}\r\nx-skelpy-to: {to}\r\nx-skelpy-time: {time}\r\nx-skelpy-word: {word}\r\nx-skelpy-body: {hash}\r\nx-skelpy-signature: {signature}\r\n"
    )
}

#[test]
fn a_device_whose_account_is_on_the_other_node_is_that_nodes_person() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    node("b", a, b);
    let token = token_on(&NODES, "b");
    socket_opens(a, &token).expect("the window opens at a");
    // The devices of the person, at a: the one asking, which b holds the account of and a has seen.
    let head = format!("POST /account/devices HTTP/1.1\r\norigin: http://127.0.0.1:{a}\r\ncookie: skelpy={token}\r\n");
    let (status, body) = request(a, &head, b"");
    assert_eq!(status, 200);
    let said = String::from_utf8(body).expect("text");
    assert!(said.contains(&format!("\"device\":\"{}\"", token_key(&token))), "{said}");
    assert!(said.contains("\"current\":true"), "{said}");
    assert_eq!(said.matches("\"device\"").count(), 1, "{said}");
}

#[test]
fn nodes_on_other_machines_speak_tls_to_each_other_holding_certificates_to_the_clusters_authority() {
    let dir = folder("cluster-tls");
    let authority = Authority::new(&dir);
    authority.sign(&dir);
    let (a, b) = (free_port(), free_port());
    let over = Over::Tls(dir);
    node_over("a", a, b, &over);
    node_over("b", a, b, &over);
    // A device whose account is on b opens a window at a, which asks b over TLS.
    let token = token_on(&NODES, "b");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let opened = runtime.block_on(async {
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", a)).await.expect("it connects");
        let name = rustls::pki_types::ServerName::try_from("localhost").expect("a name");
        let stream = authority.client().connect(name, stream).await.expect("the handshake");
        let mut request = format!("wss://localhost:{a}/live").into_client_request().expect("a request");
        let headers = request.headers_mut();
        headers.insert("origin", format!("https://localhost:{a}").parse().expect("an origin"));
        headers.insert("cookie", format!("skelpy={token}").parse().expect("a cookie"));
        tokio_tungstenite::client_async(request, stream).await.map(|_| ())
    });
    opened.expect("the window opens at a, its account asked of b over TLS");
}

#[test]
fn a_node_that_does_not_answer_keeps_its_devices_out_and_new_ones_are_placed_here() {
    // Nothing listens at b.
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    assert_eq!(socket_opens(a, &token_on(&NODES, "b")), Err(503));
    socket_opens(a, &token_on(&NODES, "a")).expect("a device whose account is here opens");
    // A device new here is given a token whose account is on this node.
    let (status, _) = request(a, "GET /account HTTP/1.1\r\n", b"");
    assert_eq!(status, 200);
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", a)).expect("it connects");
    write!(stream, "GET / HTTP/1.1\r\nhost: 127.0.0.1:{a}\r\nconnection: close\r\n\r\n").expect("sent");
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    let cookie = answer.split("skelpy=").nth(1).expect("a cookie").split(';').next().expect("a token").to_string();
    let names = ["a".to_string(), "b".to_string()];
    assert_eq!(node_of(&names, account_domain(&token_key(&cookie))), "a");
}

#[test]
fn a_request_between_nodes_is_taken_once_when_another_node_signs_it_with_the_key() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    let body = codec::encode(&Value::List(Vec::new().into())).expect("a value");
    let now = skelpy_runtime::world::serve::wall_clock();
    let word = new_token();
    let to_a = ("b", "a");
    let head = signed(to_a, KEY, "/cluster/presence", now, &word, &body);
    assert_eq!(request(a, &head, &body).0, 200, "signed by b");
    assert_eq!(request(a, &head, &body).0, 403, "the same request again");
    let head = signed(to_a, "another key, also at least 32 characters", "/cluster/presence", now, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 403, "signed with another key");
    let head = signed(("a", "a"), KEY, "/cluster/presence", now, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 403, "from the node itself");
    let head = signed(to_a, KEY, "/cluster/presence", now - 6 * 60_000, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 403, "from too long ago");
    let head = signed(to_a, KEY, "/cluster/copy", now, &new_token(), &body);
    let moved = head.replace("POST /cluster/copy", "POST /cluster/presence");
    assert_eq!(request(a, &moved, &body).0, 403, "signed for another route");
    // What is signed says which node it is for: one for another node is not taken, by the server that hosts that one
    // or by another it was sent to instead.
    let head = signed(("b", "c"), KEY, "/cluster/presence", now, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 403, "for a node this server does not host");
    let moved = head.replace("x-skelpy-to: c", "x-skelpy-to: a");
    assert_eq!(request(a, &moved, &body).0, 403, "signed for another node");
    let unsaid = signed(to_a, KEY, "/cluster/presence", now, &new_token(), &body).replace("x-skelpy-to: a\r\n", "");
    assert_eq!(request(a, &unsaid, &body).0, 403, "for no node");
}

#[test]
fn a_request_is_signed_as_the_specification_says_and_a_long_body_by_its_hash() {
    // The signature of the same request, worked out by another program from the specification.
    let body: Vec<u8> = (0..200_000u32).map(|i| u8::try_from((i * 7) & 255).expect("a byte")).collect();
    let head = signed(("a", "b"), KEY, "/cluster/copy", 1_700_000_000_000, &"0123456789abcdef".repeat(2), &body);
    assert!(
        head.contains("x-skelpy-signature: dc92b2b85a2a5cab81e9a5a1b2a3d4fc0b896240fe4cca6b0439bdeecc664b21\r\n"),
        "{head}"
    );
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    let many: Vec<Value> = (0..20_000).map(|n| Value::text(format!("window {n}").as_str())).collect();
    let body = codec::encode(&Value::List(many.into())).expect("a value");
    let now = skelpy_runtime::world::serve::wall_clock();
    let head = signed(("b", "a"), KEY, "/cluster/presence", now, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 200);
    // Another body under the same signature is no node's.
    let head = signed(("b", "a"), KEY, "/cluster/presence", now, &new_token(), &body);
    let mut other = body.clone();
    *other.last_mut().expect("a byte") ^= 1;
    assert_eq!(request(a, &head, &other).0, 403);
}

// The whole body of a request, 256 MiB of it at most, was read and held before its signature was looked at.
#[test]
fn nothing_of_a_body_no_node_signed_is_read() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", a)).expect("it connects");
    stream.set_read_timeout(Some(Duration::from_secs(5))).expect("a timeout");
    write!(
        stream,
        "POST /cluster/copy HTTP/1.1\r\nhost: 127.0.0.1:{a}\r\ncontent-length: 268435456\r\n\r\nthe first of it"
    )
    .expect("sent");
    let mut answer = [0u8; 12];
    stream.read_exact(&mut answer).expect("answered before the body came");
    assert_eq!(&answer, b"HTTP/1.1 403");
}

// A made-up cookie made its person at the node of its account before the address was asked how many it had brought, so
// it was no new person, and any number came.
#[test]
fn an_address_brings_a_node_as_many_new_people_as_a_server_alone() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    node("b", a, b);
    let known = token_on(&NODES, "b");
    socket_opens(a, &known).expect("a device of b's opens at a");
    let let_in =
        (0..110).filter(|n| socket_opens(a, &token_on(&NODES, if n % 2 == 0 { "a" } else { "b" })).is_ok()).count();
    assert_eq!(let_in, 99, "a hundred new people an hour, the first of them one");
    socket_opens(a, &known).expect("a device that has a person is not a new one");
}

// The node of the call's domain stopped once it had committed it: the window was told it failed.
#[test]
fn a_call_a_node_took_and_did_not_answer_is_sent_again_by_its_id_and_answered() {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = asked.clone();
    // The whole program is on b, by its name, or on a: the node that is not one is the one that holds it.
    let holder = node_of(&["a".to_string(), "b".to_string()], group_domain("opened")).to_string();
    let other = if holder == "a" { "b" } else { "a" };
    // A node of the cluster that is not one: it takes each request, and answers the third.
    let there = service(move |request| {
        if request.path != "/cluster/call" {
            return None;
        }
        let call = codec::decode(&request.body).expect("a call");
        let mut asked = seen.lock().expect("unpoisoned");
        asked.push(call.field("callId").cloned());
        // It is taken twice with no answer.
        (asked.len() > 2).then(|| {
            let answer = codec::encode(&record(vec![
                ("ok", Value::Bool(true)),
                ("failure", Value::text("")),
                ("reject", Value::text("")),
                ("result", Value::None),
                ("opened", Value::Int(0)),
                ("seq", Value::Int(0)),
            ]));
            Answer::fine(answer.expect("an answer"))
        })
    });
    let here = free_port();
    if holder == "a" {
        node(other, there, here)
    } else {
        node(other, here, there)
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let answer = runtime.block_on(async {
        let mut window = Window::open(here, Some(&token_on(&NODES, other)), None).await;
        window.call("count_open", Vec::new()).await
    });
    assert_eq!(answer, "", "it is done");
    let asked = asked.lock().expect("unpoisoned");
    assert_eq!(asked.len(), 3);
    assert!(
        asked.iter().all(|id| id == &asked[0] && matches!(id, Some(Value::Text(id)) if !id.is_empty())),
        "{asked:?}"
    );
}

// A call of the operator that runs on another node is given an id by the node that took it, which sends it again by it
// until it is answered: that node kept the id thirty days, as nothing said the answer had come.
#[test]
fn a_node_that_gave_a_call_its_id_says_it_heard_the_answer() {
    let said = Arc::new(std::sync::Mutex::new((Vec::new(), Vec::new())));
    let seen = said.clone();
    let holder = node_of(&["a".to_string(), "b".to_string()], group_domain("opened")).to_string();
    let other = if holder == "a" { "b" } else { "a" };
    let there = service(move |request| {
        let mut said = seen.lock().expect("unpoisoned");
        let body = codec::decode(&request.body).ok()?;
        match request.path.as_str() {
            "/cluster/call" => {
                said.0.push(body.field("callId").cloned());
                let answer = codec::encode(&record(vec![
                    ("ok", Value::Bool(true)),
                    ("failure", Value::text("")),
                    ("reject", Value::text("")),
                    ("result", Value::None),
                    ("opened", Value::Int(0)),
                    ("seq", Value::Int(0)),
                ]));
                Some(Answer::fine(answer.expect("an answer")))
            }
            "/cluster/heard" => {
                said.1.extend(body.field("calls").map(|calls| calls.items().to_vec()).unwrap_or_default());
                Some(Answer::fine(Vec::new()))
            }
            _ => None,
        }
    });
    let here = free_port();
    let ports = if holder == "a" { (there, here) } else { (here, there) };
    started(program(&folder("cluster"), PROGRAM), other, ports, &Over::Clear, true);
    let call = record(vec![("effect", Value::text("count_open")), ("args", Value::List(Vec::new().into()))]);
    let answer = common::operator(here, &call);
    assert!(answer.contains("\"ok\":true"), "{answer}");
    let began = std::time::Instant::now();
    while said.lock().expect("unpoisoned").1.is_empty() && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let said = said.lock().expect("unpoisoned");
    let (calls, heard) = (&said.0, &said.1);
    assert!(matches!(calls.as_slice(), [Some(Value::Text(id))] if !id.is_empty()), "{calls:?}");
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0].field("id"), calls[0].as_ref());
    assert!(matches!(heard[0].field("caller"), Some(Value::Id(_))), "{heard:?}");
}

// The node a call ran on kept its id for thirty days whatever the window heard, as nothing told it: the window is of
// another node.
#[test]
fn the_node_a_call_ran_on_is_told_its_window_heard_the_answer_and_lets_go_of_its_id() {
    let holder = node_of(&["a".to_string(), "b".to_string()], group_domain("opened")).to_string();
    let other = if holder == "a" { "b" } else { "a" };
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    node("b", a, b);
    let here = if other == "a" { a } else { b };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut window = Window::open(here, Some(&token_on(&NODES, other)), None).await;
        // It runs on the node that holds the program, once, though it is sent again.
        for _ in 0..2 {
            assert_eq!(window.call_as("open_once", Vec::new(), "w-1", &[]).await, "");
        }
        // The window heard the answer, and its node tells the other: there the id is of no call any more, so sent
        // again, which no window does, it is a new call, and is refused as one made twice is.
        window.heard(&["w-1"]).await;
        let mut said = String::new();
        for _ in 0..400 {
            said = window.call_as("open_once", Vec::new(), "w-1", &[]).await;
            if !said.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(said, "open");
    });
}

#[test]
fn the_list_of_nodes_is_checked_before_a_node_starts() {
    let given = |nodes: &str, own: &str, key: &str| {
        let (nodes, own, key) = (nodes.to_string(), own.to_string(), key.to_string());
        Cluster::of_env(move |name| match name {
            "SKELPY_NODES" => Some(nodes.clone()),
            "SKELPY_NODE" => Some(own.clone()),
            "SKELPY_CLUSTER_KEY" => Some(key.clone()),
            _ => None,
        })
    };
    assert!(Cluster::of_env(|_| None).expect("none is fine").is_none());
    let nodes = "a=http://127.0.0.1:1,b=http://127.0.0.1:2";
    let names = "SKELPY_NODE names the node this server is, or those it hosts with a comma between, each once, of a, b";
    assert_eq!(given(nodes, "c", KEY).expect_err("not a node"), names);
    assert_eq!(given(nodes, "a,a", KEY).expect_err("twice"), names);
    assert_eq!(given(nodes, "", KEY).expect_err("none"), names);
    let both = given(nodes, "b, a", KEY).expect("both hosted").expect("a cluster");
    assert_eq!(both.hosted(), ["b", "a"]);
    // A server alone on several cores is the cluster of that many nodes, which it hosts all; one core is no cluster.
    let cores = |cores: &'static str, nodes: Option<&'static str>| {
        Cluster::of_env(move |name| match name {
            "SKELPY_CORES" => Some(cores.to_string()),
            "SKELPY_NODES" => nodes.map(str::to_string),
            _ => None,
        })
    };
    assert_eq!(cores("3", None).expect("three cores").expect("a cluster").hosted(), ["core-1", "core-2", "core-3"]);
    assert!(cores("1", None).expect("one core").is_none());
    for not in ["0", "65", "four", "-2"] {
        let why = cores(not, None).expect_err("not a count");
        assert_eq!(
            why,
            format!("SKELPY_CORES is how many cores the server runs its domains on, 1 to 64, and {not} is not")
        );
    }
    assert!(cores("2", Some(nodes)).expect_err("with a list").starts_with("SKELPY_CORES is of a server alone"));
    assert!(given(nodes, "a", "short").expect_err("too short").starts_with("SKELPY_CLUSTER_KEY"));
    let far = "a=http://127.0.0.1:1,b=http://b.example:2";
    assert!(given(far, "a", KEY).expect_err("plain http away").contains("https only, but on this machine"));
    assert!(given("a,b=http://127.0.0.1:2", "a", KEY).expect_err("no address").contains("has no address"));
}

// A row does not move from a node to another, so a server goes on with the nodes its logs were written by: the folder
// of the logs of a server alone says its cores, and a log the server would leave unread is said before it starts.
#[test]
fn a_server_goes_on_with_the_nodes_its_logs_were_written_by() {
    let dir = folder("logs");
    let log = dir.join("app.sky.log");
    let hosted = |log: &std::path::Path, vars: &[(&str, &str)]| {
        let said = |name: &str| vars.iter().find(|(var, _)| *var == name).map(|(_, said)| (*said).to_string());
        Cluster::of_log(said, log).map(|cluster| cluster.map(|cluster| cluster.hosted().to_vec()))
    };
    let two = Some(vec!["core-1".to_string(), "core-2".to_string()]);
    // Before there is a log the environment says the cores, and asking writes nothing.
    assert_eq!(hosted(&log, &[]), Ok(None));
    assert_eq!(hosted(&log, &[("SKELPY_CORES", "2")]), Ok(two.clone()));
    assert!(!log.exists());
    // Once the folder says them, the server is not told again, and is not told otherwise.
    let cluster = Cluster::of_cores(2);
    cluster.keep(&log).expect("the folder says its cores");
    assert_eq!(hosted(&log, &[]), Ok(two.clone()));
    assert_eq!(hosted(&log, &[("SKELPY_CORES", "2")]), Ok(two.clone()));
    let other = hosted(&log, &[("SKELPY_CORES", "3")]).expect_err("another count");
    assert!(other.contains("was written on 2 cores, and SKELPY_CORES says 3"), "{other}");
    let nodes = [
        ("SKELPY_NODES", "a=http://127.0.0.1:1,b=http://127.0.0.1:2"),
        ("SKELPY_NODE", "a"),
        ("SKELPY_CLUSTER_KEY", KEY),
    ];
    let many = hosted(&log, &nodes).expect_err("a server of many");
    assert!(
        many.contains("was written by a server alone on 2 cores, and SKELPY_NODES makes this one a server of many"),
        "{many}"
    );
    // The log of each core is in a folder of its name; what a restore keeps beside one, under its name and
    // `.replaced`, is named as no node, and is the log of none.
    let holds = |name: &str| std::fs::create_dir_all(log.join(name).join("segments")).expect("a log");
    for name in ["core-1", "core-2", "core-2.replaced"] {
        holds(name);
    }
    assert_eq!(hosted(&log, &[]), Ok(two));
    assert_eq!(skelpy_server::asked_at(&log), log.join("core-1"));
    let logs = skelpy_server::logs_in(Some(&cluster), &log);
    assert_eq!(
        logs,
        [(Some("core-1".to_string()), log.join("core-1")), (Some("core-2".to_string()), log.join("core-2"))]
    );
    // A copy of them goes in a folder that says the cores as theirs does: in a folder of something else, under the
    // name of their own, and not in the place of the log of one node.
    let to = dir.join("copies");
    std::fs::create_dir_all(&to).expect("a folder");
    let (copy, each) = skelpy_server::copies_in(Some(&cluster), &log, &to.to_string_lossy()).expect("a place");
    let made = to.join("app.sky.log");
    assert_eq!(std::path::Path::new(&copy), made);
    assert_eq!(each, [made.join("core-1").to_string_lossy(), made.join("core-2").to_string_lossy()]);
    assert_eq!(std::fs::read_to_string(made.join("cores")).expect("its cores"), "2\n");
    let again = skelpy_server::copies_in(Some(&cluster), &log, &made.to_string_lossy()).expect("the same place");
    assert_eq!(std::path::Path::new(&again.0), made);
    // A folder that holds the log of something else is a folder of something else, and no copy of these logs.
    let shelf = dir.join("shelf");
    std::fs::create_dir_all(shelf.join("other").join("segments")).expect("another log");
    let (beside, _) = skelpy_server::copies_in(Some(&cluster), &log, &shelf.to_string_lossy()).expect("a place");
    assert_eq!(std::path::Path::new(&beside), shelf.join("app.sky.log"));
    assert!(!shelf.join("cores").exists());
    let alone = dir.join("alone.log");
    std::fs::create_dir_all(alone.join("segments")).expect("a log");
    let taken = skelpy_server::copies_in(Some(&cluster), &log, &alone.to_string_lossy()).expect_err("the log of one");
    assert!(
        taken.ends_with(
            "holds the log of one node, and this is a copy of the logs of core-1, core-2: it does not take its place"
        ),
        "{taken}"
    );
    // A log the server does not open would seem lost.
    holds("core-3");
    let unread = hosted(&log, &[]).expect_err("a log left unread");
    let start = "holds the logs of the nodes core-3, and this server hosts core-1, core-2: start it with the nodes its logs were written by";
    assert!(unread.ends_with(start), "{unread}");
    std::fs::write(log.join("cores"), "many\n").expect("written");
    let unsaid = hosted(&log, &[]).expect_err("no count");
    assert!(unsaid.ends_with("cores does not say on how many cores the logs beside it were written"), "{unsaid}");
    // The log of a server on one core is the folder itself, and is not opened on several; a node of a cluster of many
    // keeps its own there.
    assert_eq!(skelpy_server::asked_at(&alone), alone);
    assert_eq!(hosted(&alone, &[]), Ok(None));
    let one = hosted(&alone, &[("SKELPY_CORES", "2")]).expect_err("one core wrote it");
    assert!(one.contains("was written on one core, and SKELPY_CORES says 2"), "{one}");
    assert_eq!(hosted(&alone, &nodes), Ok(Some(vec!["a".to_string()])));
    let both = [nodes[0], ("SKELPY_NODE", "a,b"), nodes[2]];
    let several = hosted(&alone, &both).expect_err("the log of one node");
    assert!(several.contains("holds the log of a server of one node, and this one hosts a, b"), "{several}");
    // What a log keeps of itself in its own folder is the log of no node: as it was before a changed program wrote
    // in it, and a copy that a stop left taking its place, in a log that has nothing else yet too.
    for kept in ["before", "before.tmp", "restored"] {
        std::fs::create_dir_all(alone.join(kept).join("segments")).expect("a log in the log");
    }
    assert_eq!(hosted(&alone, &[]), Ok(None));
    assert_eq!(skelpy_server::asked_at(&alone), alone);
    assert_eq!(skelpy_server::logs_in(None, &alone), [(None, alone.clone())]);
    let begun = dir.join("begun.log");
    std::fs::create_dir_all(begun.join("restored").join("segments")).expect("a copy on its way in");
    assert_eq!(hosted(&begun, &[]), Ok(None));
    assert_eq!(skelpy_server::asked_at(&begun), begun);
    // So a node hosted with others, whose log is in a folder of its name, is not named as one of those.
    for name in ["before", "keys", "cores"] {
        let list = format!("a=http://127.0.0.1:1,{name}=http://127.0.0.1:2");
        let named = [("SKELPY_NODES", list.as_str()), ("SKELPY_NODE", name), nodes[2]];
        assert_eq!(hosted(&dir.join("none.log"), &named), Ok(Some(vec![name.to_string()])));
        let with = format!("a,{name}");
        let named = [named[0], ("SKELPY_NODE", with.as_str()), nodes[2]];
        let taken = hosted(&dir.join("none.log"), &named).expect_err("a name a log keeps");
        assert!(taken.starts_with(&format!("node {name} is not hosted with others")), "{taken}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

// Each node counted the codes given for those that fell on it, by the node they were given at: an address had as many
// tries as there are pairs of nodes, times ten.
#[test]
fn an_address_gives_ten_codes_that_are_not_there_in_a_cluster_too() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    node("b", a, b);
    let mut answers = std::collections::BTreeMap::new();
    for n in 0..40 {
        let (port, code) = (if n % 2 == 0 { a } else { b }, format!("{{\"code\":\"AAAAA-AAA{n:02}\"}}"));
        let head = format!("POST /account/join HTTP/1.1\r\norigin: http://127.0.0.1:{port}\r\n");
        *answers.entry(request(port, &head, code.as_bytes()).0).or_insert(0) += 1;
    }
    assert_eq!(answers.into_iter().collect::<Vec<_>>(), [(404, 10), (429, 30)]);
}

// A code that is there is taken wherever it is given, and is not one of the ten.
#[test]
fn a_code_is_taken_at_any_node_and_is_not_counted_against_its_address() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    node("b", a, b);
    // A device with a person, whose code makes another device that person.
    let token = token_on(&NODES, "a");
    socket_opens(a, &token).expect("the window opens");
    for n in 0..12 {
        let (at, other) = if n % 2 == 0 { (a, b) } else { (b, a) };
        let head =
            format!("POST /account/link HTTP/1.1\r\norigin: http://127.0.0.1:{at}\r\ncookie: skelpy={token}\r\n");
        let (_, said) = request(at, &head, b"");
        let said = String::from_utf8(said).expect("text");
        let code = said.split("\"code\":\"").nth(1).and_then(|rest| rest.split('"').next()).expect("a code");
        let head = format!("POST /account/join HTTP/1.1\r\norigin: http://127.0.0.1:{other}\r\n");
        let (status, _) = request(other, &head, format!("{{\"code\":\"{code}\"}}").as_bytes());
        assert_eq!(status, 200, "code {n}");
    }
}

#[test]
fn a_cookie_that_holds_no_token_is_no_device() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    for cookie in ["../../x", "ABABABABABABABABABABABABABABABAB"] {
        let (_, head, _) = common::request(a, "GET", "/", &[("cookie", &format!("skelpy={cookie}"))], b"");
        assert!(common::token_of(&head).is_some_and(|token| token.len() == 32), "{cookie}: a new device: {head}");
    }
    let token = token_on(&NODES, "a");
    let (_, head, _) = common::request(a, "GET", "/", &[("cookie", &format!("skelpy={token}"))], b"");
    assert_eq!(common::token_of(&head), None, "a device it has keeps its token");
}

// The kites of a sky, each raised by its id, which a window lists.
const KITES: &str = "export record Kite {
  id: Id
  height: Int
}

export view Flown(Kite) {
  allow anyone
  id
  height
}

export shared kites: List[Kite] = []

export flow sky(kites) as Flown limit 100 sort height

export effect raise(kite: Id) {
  allow anyone
  let high = if kites[kite] is some(found) { found.height + 1 } else { 1 }
  kites[kite] <- Kite { id: kite, height: high }
}
";
const SKY: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <p s-for=\"k in app.sky key k.id\">{k.height}</p>
</template>
";

// The cores of a server alone on two.
const CORES: [&str; 2] = ["core-1", "core-2"];

// Whether a frame holds an id, wherever in it.
fn holds(frame: &Value, id: &Value) -> bool {
    let (Value::Id(id), Ok(bytes)) = (id, codec::encode(frame)) else { return false };
    bytes.windows(id.len()).any(|part| part == id)
}

// A window is on the core of its device's account, and a row on the core its id falls on: a call of one core's window
// runs on the other, and the windows of both are sent the row, as a window opened later on any is.
#[test]
fn the_windows_of_a_server_on_several_cores_are_sent_the_rows_of_every_core() {
    let dir = folder("cores");
    let port = on_cores(&viewed(&dir, KITES, &[("Home", SKY)]), 2);
    let runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut first = Window::open(port, Some(&token_on(&CORES, "core-1")), None).await;
        let mut second = Window::open(port, Some(&token_on(&CORES, "core-2")), None).await;
        let (near, far) = (row_on(&CORES, "core-1"), row_on(&CORES, "core-2"));
        // Each raises the kite that is on the other's core.
        first.start("raise", vec![far.clone()]).await;
        second.start("raise", vec![near.clone()]).await;
        for window in [&mut first, &mut second] {
            let (mut of_near, mut of_far) = (false, false);
            while !(of_near && of_far) {
                let frame = window.next().await.expect("a frame");
                of_near |= holds(&frame, &near);
                of_far |= holds(&frame, &far);
            }
        }
        let mut later = Window::connect(port, None, None).await;
        later.send(common::hello()).await;
        let screen = later.next().await.expect("its screen");
        assert!(holds(&screen, &near) && holds(&screen, &far), "{screen:?}");
    });
    let _ = std::fs::remove_dir_all(dir);
}

// A window's calls for another core go one after another, each once the one before it is answered. Those that
// waited when the window closed were let go of with it, though the server had taken them: on one core each ran as it
// came.
#[test]
fn the_calls_a_window_made_for_another_core_run_though_it_closes() {
    let dir = folder("cores-closed");
    let port = on_cores(&viewed(&dir, KITES, &[("Home", SKY)]), 2);
    let far = rows_on(&CORES, "core-2", 8);
    let runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let token = token_on(&CORES, "core-1");
        let mut window = Window::open(port, Some(&token), None).await;
        for kite in &far {
            window.start("raise", vec![kite.clone()]).await;
        }
        drop(window);
        // Each kite is raised, as a window opened later sees.
        let end = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            let mut later = Window::connect(port, Some(&token), None).await;
            later.send(common::hello()).await;
            let screen = later.next().await.expect("its screen");
            let raised = far.iter().filter(|kite| holds(&screen, kite)).count();
            if raised == far.len() {
                break;
            }
            assert!(std::time::Instant::now() < end, "{raised} of {} kites were raised", far.len());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    let _ = std::fs::remove_dir_all(dir);
}

// Each core counted the new people of an address for itself, so an address brought as many times a server's share as
// the server had cores.
#[test]
fn an_address_brings_a_server_on_several_cores_as_many_new_people_as_a_server_on_one() {
    let port = on_cores(&program(&folder("cores"), PROGRAM), 2);
    let let_in = (0..110).filter(|n| socket_opens(port, &token_on(&CORES, CORES[n % 2])).is_ok()).count();
    assert_eq!(let_in, 100, "a hundred new people an hour, whichever core each is on");
}
