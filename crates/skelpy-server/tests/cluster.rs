//! Two nodes of a cluster in one process: a device whose account is on the other node is that node's person here, asked
//! once; a node that does not answer keeps such a device out rather than making it a stranger; and a request between
//! nodes is taken only when it is signed with the cluster's key by another node, once.

mod common;

use common::{Authority, folder, program};
use futures_util::StreamExt;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::cluster::node_of;
use skelpy_runtime::world::serve::{new_token, token_key};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Cluster, Options, TlsFiles, serve};
use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const KEY: &str = "a key of the cluster, at least 32 characters";
const PROGRAM: &str = "shared opened = 0\n\neffect count_open() {\n  allow anyone\n  opened <- opened + 1\n}\n";

// A port nothing listens on, for now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").expect("a port").local_addr().expect("its address").port()
}

// How the nodes of a test reach each other: in clear, or over TLS with the certificates an authority of the test's
// own signed.
#[derive(Clone)]
enum Over {
    Clear,
    Tls(std::path::PathBuf),
}

fn cluster(own: &str, a: u16, b: u16, over: &Over) -> Cluster {
    let scheme = if matches!(over, Over::Clear) { "http" } else { "https" };
    let nodes = format!("a={scheme}://127.0.0.1:{a},b={scheme}://127.0.0.1:{b}");
    let var = |name: &str| match (name, over) {
        ("SKELPY_NODES", _) => Some(nodes.clone()),
        ("SKELPY_NODE", _) => Some(own.to_string()),
        ("SKELPY_CLUSTER_KEY", _) => Some(KEY.to_string()),
        ("SKELPY_CLUSTER_CA", Over::Tls(dir)) => Some(dir.join("authority.pem").display().to_string()),
        _ => None,
    };
    Cluster::of_env(var).expect("a cluster").expect("one is given")
}

// A node of the cluster, listening on its port.
fn node(own: &str, a: u16, b: u16) -> u16 {
    node_over(own, a, b, &Over::Clear)
}

fn node_over(own: &str, a: u16, b: u16, over: &Over) -> u16 {
    let prog = program(&folder("cluster"), PROGRAM);
    let cluster = cluster(own, a, b, over);
    let placed = Arc::new(cluster.placed(&prog).expect("it can be placed"));
    let mut world = World::on_node(prog, Ids::Random, placed, None, None);
    world.logs.echo = false;
    let port = if own == "a" { a } else { b };
    let tls = match over {
        Over::Clear => None,
        Over::Tls(dir) => Some(TlsFiles { cert: dir.join("cert.pem"), key: dir.join("key.pem") }),
    };
    let opts = Options {
        port,
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        cluster: Some(cluster),
        tls,
        ..Options::default()
    };
    let server = serve(world, opts).expect("it listens");
    let port = server.port;
    std::thread::spawn(move || server.wait());
    port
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

// A request between nodes as the first build signs it.
fn signed(from: &str, key: &str, path: &str, time: i64, word: &str, body: &[u8]) -> String {
    let text = format!("{from}\0{path}\0{time}\0{word}\0{}", skelpy_core::value::base64(body));
    let tag = ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes()), text.as_bytes());
    let signature = skelpy_core::value::hex(tag.as_ref());
    format!(
        "POST {path} HTTP/1.1\r\nx-skelpy-node: {from}\r\nx-skelpy-time: {time}\r\nx-skelpy-word: {word}\r\nx-skelpy-signature: {signature}\r\n"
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
fn a_request_is_signed_as_the_first_build_signs_it_and_a_long_body_is_signed_whole() {
    // The first build's signature of the same request, from `signMessage` in its `src/runtime/cluster.ts`.
    let body: Vec<u8> = (0..200_000u32).map(|i| u8::try_from((i * 7) & 255).expect("a byte")).collect();
    let head = signed("a", KEY, "/cluster/copy", 1_700_000_000_000, &"0123456789abcdef".repeat(2), &body);
    assert!(head.contains("x-skelpy-signature: 6482e61ba1429ed7a4b79fc6980b5f9e2b8643c0be9abd0771f51a7184fa4eb7\r\n"));
    // A body longer than a piece the server signs at once.
    let (a, b) = (free_port(), free_port());
    node("a", a, b);
    let many: Vec<Value> = (0..20_000).map(|n| Value::text(format!("window {n}").as_str())).collect();
    let body = codec::encode(&Value::List(many.into())).expect("a value");
    assert!(body.len() > 3 << 14);
    let head = signed("b", KEY, "/cluster/presence", skelpy_runtime::world::serve::wall_clock(), &new_token(), &body);
    assert_eq!(request(a, &head, &body).0, 200);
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
