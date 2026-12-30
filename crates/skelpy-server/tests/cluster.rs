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

use common::{Authority, KEY, Over, folder, program, started};
use futures_util::StreamExt;
use port::free_port;
use service::{Answer, service};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::cluster::node_of;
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

// A node of the cluster, listening on its port.
fn node(own: &str, a: u16, b: u16) -> u16 {
    node_over(own, a, b, &Over::Clear)
}

fn node_over(own: &str, a: u16, b: u16, over: &Over) -> u16 {
    started(program(&folder("cluster"), PROGRAM), own, (a, b), over, false)
}

// A token whose account is on a node.
fn token_on(node: &str) -> String {
    let names = ["a".to_string(), "b".to_string()];
    loop {
        let token = new_token();
        if node_of(&names, &format!("account:{}", token_key(&token))) == node {
            return token;
        }
    }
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

// Whether a window's socket opens at a node for a device.
fn socket_opens(port: u16, token: &str) -> Result<(), u16> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
        let headers = request.headers_mut();
        headers.insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        headers.insert("cookie", format!("skelpy={token}").parse().expect("a cookie"));
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        match tokio_tungstenite::client_async(request, stream).await {
            Ok((mut ws, _)) => {
                let _ = ws.close(None).await;
                let _ = tokio::time::timeout(Duration::from_millis(100), ws.next()).await;
                Ok(())
            }
            Err(tokio_tungstenite::tungstenite::Error::Http(answer)) => Err(answer.status().as_u16()),
            Err(why) => panic!("the socket failed: {why}"),
        }
    })
}

// The head of a request between nodes, signed as `docs/spec/protocols.md` says.
fn signed(from: &str, key: &str, path: &str, time: i64, word: &str, body: &[u8]) -> String {
    let hash = skelpy_core::value::hex(ring::digest::digest(&ring::digest::SHA256, body).as_ref());
    let text = format!("{from}\0{path}\0{time}\0{word}\0{hash}");
    let tag = ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes()), text.as_bytes());
    let signature = skelpy_core::value::hex(tag.as_ref());
    format!(
        "POST {path} HTTP/1.1\r\nx-skelpy-node: {from}\r\nx-skelpy-time: {time}\r\nx-skelpy-word: {word}\r\nx-skelpy-body: {hash}\r\nx-skelpy-signature: {signature}\r\n"
    )
}

#[test]
fn a_device_whose_account_is_on_the_other_node_is_that_nodes_person() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    node("b", a, b);
    let token = token_on("b");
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
    let token = token_on("b");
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
    assert_eq!(socket_opens(a, &token_on("b")), Err(503));
    socket_opens(a, &token_on("a")).expect("a device whose account is here opens");
    // A device new here is given a token whose account is on this node.
    let (status, _) = request(a, "GET /account HTTP/1.1\r\n", b"");
    assert_eq!(status, 200);
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", a)).expect("it connects");
    write!(stream, "GET / HTTP/1.1\r\nhost: 127.0.0.1:{a}\r\nconnection: close\r\n\r\n").expect("sent");
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    let cookie = answer.split("skelpy=").nth(1).expect("a cookie").split(';').next().expect("a token").to_string();
    let names = ["a".to_string(), "b".to_string()];
    assert_eq!(node_of(&names, &format!("account:{}", token_key(&cookie))), "a");
}

#[test]
fn a_request_between_nodes_is_taken_once_when_another_node_signs_it_with_the_key() {
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    let body = codec::encode(&Value::List(Vec::new().into())).expect("a value");
    let now = skelpy_runtime::world::serve::wall_clock();
    let word = new_token();
    let head = signed("b", KEY, "/cluster/presence", now, &word, &body);
    assert_eq!(request(a, &head, &body).0, 200, "signed by b");
    assert_eq!(request(a, &head, &body).0, 403, "the same request again");
    let head = signed("b", "another key, also at least 32 characters", "/cluster/presence", now, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 403, "signed with another key");
    let head = signed("a", KEY, "/cluster/presence", now, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 403, "from the node itself");
    let head = signed("b", KEY, "/cluster/presence", now - 6 * 60_000, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 403, "from too long ago");
    let head = signed("b", KEY, "/cluster/copy", now, &new_token(), &body);
    let moved = head.replace("POST /cluster/copy", "POST /cluster/presence");
    assert_eq!(request(a, &moved, &body).0, 403, "signed for another route");
}

#[test]
fn a_request_is_signed_as_the_specification_says_and_a_long_body_by_its_hash() {
    // The signature of the same request, worked out by another program from the specification.
    let body: Vec<u8> = (0..200_000u32).map(|i| u8::try_from((i * 7) & 255).expect("a byte")).collect();
    let head = signed("a", KEY, "/cluster/copy", 1_700_000_000_000, &"0123456789abcdef".repeat(2), &body);
    assert!(
        head.contains("x-skelpy-signature: e7e9a8287d2641d708070237df71a76c9ab6cfd260327e6d908e52fed8c52b52\r\n"),
        "{head}"
    );
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    let many: Vec<Value> = (0..20_000).map(|n| Value::text(format!("window {n}").as_str())).collect();
    let body = codec::encode(&Value::List(many.into())).expect("a value");
    let now = skelpy_runtime::world::serve::wall_clock();
    let head = signed("b", KEY, "/cluster/presence", now, &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 200);
    // Another body under the same signature is no node's.
    let head = signed("b", KEY, "/cluster/presence", now, &new_token(), &body);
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
    let known = token_on("b");
    socket_opens(a, &known).expect("a device of b's opens at a");
    let let_in = (0..110).filter(|n| socket_opens(a, &token_on(if n % 2 == 0 { "a" } else { "b" })).is_ok()).count();
    assert_eq!(let_in, 99, "a hundred new people an hour, the first of them one");
    socket_opens(a, &known).expect("a device that has a person is not a new one");
}

// The node of the call's domain stopped once it had committed it: the window was told it failed.
#[test]
fn a_call_a_node_took_and_did_not_answer_is_sent_again_by_its_id_and_answered() {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = asked.clone();
    // The whole program is on b, by its name, or on a: the node that is not one is the one that holds it.
    let holder = node_of(&["a".to_string(), "b".to_string()], "group:opened").to_string();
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
        let mut window = common::Window::open(here, Some(&token_on(other)), None).await;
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
    let holder = node_of(&["a".to_string(), "b".to_string()], "group:opened").to_string();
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
    let holder = node_of(&["a".to_string(), "b".to_string()], "group:opened").to_string();
    let other = if holder == "a" { "b" } else { "a" };
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    node("b", a, b);
    let here = if other == "a" { a } else { b };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut window = common::Window::open(here, Some(&token_on(other)), None).await;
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
    assert_eq!(
        given(nodes, "c", KEY).expect_err("not a node"),
        "SKELPY_NODE names the node this server is, one of a, b"
    );
    assert!(given(nodes, "a", "short").expect_err("too short").starts_with("SKELPY_CLUSTER_KEY"));
    let far = "a=http://127.0.0.1:1,b=http://b.example:2";
    assert!(given(far, "a", KEY).expect_err("plain http away").contains("https only, but on this machine"));
    assert!(given("a,b=http://127.0.0.1:2", "a", KEY).expect_err("no address").contains("has no address"));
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
    let token = token_on("a");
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
    let token = token_on("a");
    let (_, head, _) = common::request(a, "GET", "/", &[("cookie", &format!("skelpy={token}"))], b"");
    assert_eq!(common::token_of(&head), None, "a device it has keeps its token");
}
