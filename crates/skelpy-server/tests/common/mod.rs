//! What the tests of the server share: a program made in a folder of its own, a server of it, a window of it, and
//! certificates for TLS.

#![allow(dead_code, reason = "each test uses what it needs of these")]

use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::cluster::{account_domain, node_of, row_domain};
use skelpy_runtime::world::serve::{new_token, token_key};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Cluster, Options, TlsFiles, serve};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// A folder of its own for each call, empty, among what the build makes: the tests of a file run at once, and each node
/// of a test has its own.
pub fn folder(name: &str) -> PathBuf {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{n}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    dir
}

/// A program, its source written as `app.sky` in a folder, compiled.
pub fn program(dir: &Path, source: &str) -> Arc<skelpy_core::check::program::Program> {
    std::fs::write(dir.join("app.sky"), source).expect("written");
    let source = skelpy_core::syntax::lexer::read_source(source);
    let tree = skelpy_runtime::disk::DiskTree::new(dir);
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

/// An authority of certificates of a test's own, and the files of what it signs.
pub struct Authority {
    issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
    /// Its certificate, which a client trusts.
    pub cert: rustls::pki_types::CertificateDer<'static>,
    /// The file of its certificate, in PEM.
    pub file: PathBuf,
}

impl Authority {
    /// A new authority, its certificate written in a folder.
    pub fn new(dir: &Path) -> Authority {
        let key = rcgen::KeyPair::generate().expect("a key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("parameters");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params.distinguished_name.push(rcgen::DnType::CommonName, "the authority of a test");
        params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign, rcgen::KeyUsagePurpose::CrlSign];
        let made = params.self_signed(&key).expect("a certificate");
        let file = dir.join("authority.pem");
        std::fs::write(&file, made.pem()).expect("written");
        Authority { issuer: rcgen::Issuer::new(params, key), cert: made.der().clone(), file }
    }

    /// A certificate for this machine, `localhost` and `127.0.0.1`, signed, written as `cert.pem` and `key.pem` in a
    /// folder: its certificate.
    pub fn sign(&self, dir: &Path) -> rustls::pki_types::CertificateDer<'static> {
        let key = rcgen::KeyPair::generate().expect("a key");
        let params =
            rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()]).expect("parameters");
        let made = params.signed_by(&key, &self.issuer).expect("a certificate");
        std::fs::write(dir.join("cert.pem"), made.pem()).expect("written");
        std::fs::write(dir.join("key.pem"), key.serialize_pem()).expect("written");
        made.der().clone()
    }

    /// A client of TLS that trusts this authority.
    pub fn client(&self) -> tokio_rustls::TlsConnector {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(self.cert.clone()).expect("a root");
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("the versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        tokio_rustls::TlsConnector::from(Arc::new(config))
    }
}

/// A program with views, each named without what its file ends in, written in a folder and compiled. A name with a
/// dot in it is a file a view imports, written as it is named.
pub fn viewed(dir: &Path, source: &str, views: &[(&str, &str)]) -> Arc<skelpy_core::check::program::Program> {
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("written");
    for (name, text) in views {
        let file = if name.contains('.') { (*name).to_string() } else { format!("{name}.skyview") };
        std::fs::write(dir.join(file), text).expect("written");
    }
    program(dir, source)
}

/// A server of a program with views, in a folder of its own, its log beside it: its port and the folder. It serves
/// until the test ends.
pub fn served(source: &str, views: &[(&str, &str)], opts: Options) -> (u16, PathBuf) {
    let dir = folder("served");
    let prog = viewed(&dir, source, views);
    let log = dir.join("app.sky.log");
    let mut world = World::open(&prog, &log, Ids::Random).expect("a log");
    world.logs.echo = false;
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    let opts = Options { hostname: Some("127.0.0.1".into()), operator_token: "t".into(), log: Some(log), ..opts };
    let server = serve(vec![world], opts, None).expect("it listens");
    let port = server.port;
    std::thread::spawn(move || server.wait());
    (port, dir)
}

/// The key the nodes of a test share.
pub const KEY: &str = "a key of the cluster, at least 32 characters";

/// How the nodes of a test reach each other: in clear, or over TLS with the certificates an authority of the test's
/// own signed.
#[derive(Clone)]
pub enum Over {
    Clear,
    Tls(PathBuf),
}

/// A node, `a` or `b`, of a cluster of two on this machine, each listening on its port: the port of this one. With
/// `operated`, it takes what the operator asks on this machine, as a node that keeps a log does.
pub fn started(
    prog: Arc<skelpy_core::check::program::Program>,
    own: &str,
    (a, b): (u16, u16),
    over: &Over,
    operated: bool,
) -> u16 {
    let scheme = if matches!(over, Over::Clear) { "http" } else { "https" };
    let nodes = format!("a={scheme}://127.0.0.1:{a},b={scheme}://127.0.0.1:{b}");
    let var = |name: &str| match (name, over) {
        ("SKELPY_NODES", _) => Some(nodes.clone()),
        ("SKELPY_NODE", _) => Some(own.to_string()),
        ("SKELPY_CLUSTER_KEY", _) => Some(KEY.to_string()),
        ("SKELPY_CLUSTER_CA", Over::Tls(dir)) => Some(dir.join("authority.pem").display().to_string()),
        _ => None,
    };
    let cluster = Cluster::of_env(var).expect("a cluster").expect("one is given");
    let placed = Arc::new(cluster.placed(&prog, own).expect("it can be placed"));
    let mut world = World::on_node(prog, Ids::Random, placed, None, None);
    world.logs.echo = false;
    let tls = match over {
        Over::Clear => None,
        Over::Tls(dir) => Some(TlsFiles { cert: dir.join("cert.pem"), key: dir.join("key.pem") }),
    };
    let opts = Options {
        port: if own == "a" { a } else { b },
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        cluster: Some(cluster),
        tls,
        log: operated.then(|| folder("operated").join("app.sky.log")),
        ..Options::default()
    };
    let server = serve(vec![world], opts, None).expect("it listens");
    let port = server.port;
    std::thread::spawn(move || server.wait());
    port
}

/// A server alone on so many cores, in this process, which keeps no log: its port.
pub fn on_cores(prog: &Arc<skelpy_core::check::program::Program>, cores: usize) -> u16 {
    let cluster = Cluster::of_cores(cores);
    let worlds = cluster.hosted().iter().map(|own| {
        let placed = Arc::new(cluster.placed(prog, own).expect("it can be placed"));
        let mut world = World::on_node(prog.clone(), Ids::Random, placed, None, None);
        world.logs.echo = false;
        world
    });
    let opts = Options {
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        cluster: Some(cluster.clone()),
        ..Options::default()
    };
    let server = serve(worlds.collect(), opts, None).expect("it listens");
    let port = server.port;
    std::thread::spawn(move || server.wait());
    port
}

/// A token whose account is on one of the nodes of a cluster.
pub fn token_on(nodes: &[&str], node: &str) -> String {
    let names: Vec<String> = nodes.iter().map(|name| (*name).to_string()).collect();
    loop {
        let token = new_token();
        if node_of(&names, account_domain(&token_key(&token))) == node {
            return token;
        }
    }
}

/// The ids of rows on one of the nodes of a cluster, as many as asked: a row is on the node its id falls on.
pub fn rows_on(nodes: &[&str], node: &str, count: usize) -> Vec<Value> {
    let names: Vec<String> = nodes.iter().map(|name| (*name).to_string()).collect();
    let ids = (1..u32::MAX).filter_map(|n| Value::id_of_hex(&format!("{n:032x}")));
    ids.filter(|id| node_of(&names, row_domain(id)) == node).take(count).collect()
}

/// The id of a row on one of the nodes of a cluster.
pub fn row_on(nodes: &[&str], node: &str) -> Value {
    rows_on(nodes, node, 1).pop().expect("an id on the node")
}

/// Whether a window's socket opens at a server for a device: the status it is refused with when it does not.
pub fn socket_opens(port: u16, token: &str) -> Result<(), u16> {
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

/// A request and its answer: its status, its head, and its body.
pub fn request(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> (u16, String, Vec<u8>) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("it connects");
    stream.set_read_timeout(Some(Duration::from_secs(20))).expect("a timeout");
    let mut head = format!("{method} {path} HTTP/1.1\r\nconnection: close\r\ncontent-length: {}\r\n", body.len());
    let own = format!("127.0.0.1:{port}");
    let host = [("host", own.as_str())].into_iter().filter(|_| !headers.iter().any(|(name, _)| *name == "host"));
    for (name, value) in host.chain(headers.iter().copied()) {
        for part in [name, ": ", value, "\r\n"] {
            head.push_str(part);
        }
    }
    stream.write_all(format!("{head}\r\n").as_bytes()).expect("sent");
    stream.write_all(body).expect("sent");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("read");
    let split = answer.windows(4).position(|four| four == b"\r\n\r\n").expect("a head");
    let head = String::from_utf8_lossy(&answer[..split]).into_owned();
    let status = head.split(' ').nth(1).expect("a status").parse().expect("a number");
    (status, head, answer[split + 4..].to_vec())
}

/// What the operator asks of a server on this machine: the JSON it answers.
pub fn operator(port: u16, asked: &Value) -> String {
    let body = codec::encode(asked).expect("a value");
    let (status, _, said) = request(port, "POST", "/operator", &[("x-skelpy-operator", "t")], &body);
    let said = String::from_utf8(said).expect("text");
    assert_eq!(status, 200, "{said}");
    said
}

/// The person's cookie an answer sets: its token.
pub fn token_of(head: &str) -> Option<String> {
    let after = &head[head.find("skelpy=")? + "skelpy=".len()..];
    Some(after.chars().take_while(char::is_ascii_hexdigit).collect())
}

/// A window's socket as a test drives it.
pub struct Window {
    ws: WebSocketStream<tokio::net::TcpStream>,
    /// Its person's token.
    pub token: String,
    calls: usize,
}

impl Window {
    /// A window opened, as a new person's or as the person of a token, its screen sent. `reads` is as much as the
    /// system keeps for it unread, when it is said.
    pub async fn open(port: u16, token: Option<&str>, reads: Option<u32>) -> Window {
        let mut window = Window::connect(port, token, reads).await;
        window.send(hello()).await;
        window.next().await.expect("its screen");
        window
    }

    /// The socket of a window opened, which has not said where it is.
    pub async fn connect(port: u16, token: Option<&str>, reads: Option<u32>) -> Window {
        Window::connect_at(port, "/live", token, reads).await
    }

    /// The socket of a window opened at an address, as a page opens it that says its version after the `?` of it.
    pub async fn connect_at(port: u16, at: &str, token: Option<&str>, reads: Option<u32>) -> Window {
        let mut request = format!("ws://127.0.0.1:{port}{at}").into_client_request().expect("a request");
        let headers = request.headers_mut();
        headers.insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        if let Some(token) = token {
            headers.insert("cookie", format!("skelpy={token}").parse().expect("a cookie"));
        }
        let socket = tokio::net::TcpSocket::new_v4().expect("a socket");
        if let Some(reads) = reads {
            socket.set_recv_buffer_size(reads).expect("a size");
        }
        let stream = socket.connect(std::net::SocketAddr::from(([127, 0, 0, 1], port))).await.expect("it connects");
        let (ws, answer) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
        let given = answer.headers().get("set-cookie").and_then(|cookie| cookie.to_str().ok()).and_then(token_of);
        let token = given.or_else(|| token.map(str::to_string)).expect("a token");
        Window { ws, token, calls: 0 }
    }

    /// A frame sent.
    pub async fn send(&mut self, frame: Value) {
        self.ws.send(Message::Binary(codec::encode(&frame).expect("a frame").into())).await.expect("sent");
    }

    /// The next frame it is sent, or none once the server closed it.
    pub async fn next(&mut self) -> Option<Value> {
        loop {
            match tokio::time::timeout(Duration::from_secs(20), self.ws.next()).await.expect("a frame in time")? {
                Ok(Message::Binary(bytes)) => return Some(codec::decode(&bytes).expect("a value")),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    /// A call of an effect, and what its answer says: empty when it was done.
    pub async fn call(&mut self, effect: &str, args: Vec<Value>) -> String {
        let id = self.start(effect, args).await;
        self.answer(&id).await
    }

    // What the answer of a call says, by the call's id.
    async fn answer(&mut self, id: &str) -> String {
        loop {
            let frame = self.next().await.expect("an answer");
            if frame.field("id") == Some(&Value::text(id)) {
                return match frame.field("failure").or_else(|| frame.field("reject")) {
                    Some(Value::Text(said)) => said.to_string(),
                    _ => String::new(),
                };
            }
        }
    }

    /// A call sent, and not waited for: its id.
    pub async fn start(&mut self, effect: &str, args: Vec<Value>) -> String {
        self.calls += 1;
        // Two windows of one person make two calls.
        let id = format!("{}-{}", &self.token[..8], self.calls);
        self.send(call_frame(effect, args, &id)).await;
        id
    }

    /// A call under an id the test gives, as a window sends again one it was not answered, and what its answer says.
    /// With it the window says which answers it heard, as a window does with anything it says.
    pub async fn call_as(&mut self, effect: &str, args: Vec<Value>, id: &str, heard: &[&str]) -> String {
        let mut frame = vec![("heard".into(), heard_value(heard))];
        if let Value::Rec(call) = call_frame(effect, args, id) {
            frame.extend(call.iter().map(|(name, value)| (name.clone(), value.clone())));
        }
        self.send(Value::Rec(skelpy_core::value::Rec::sorted(frame))).await;
        self.answer(id).await
    }

    /// The window says which answers it heard, by themselves.
    pub async fn heard(&mut self, heard: &[&str]) {
        self.send(record(vec![("k", Value::text("heard")), ("heard", heard_value(heard))])).await;
    }

    /// Its socket alone.
    pub fn into_socket(self) -> WebSocketStream<tokio::net::TcpStream> {
        self.ws
    }

    /// Its socket, to do with it what no window does.
    pub fn socket(&mut self) -> &mut WebSocketStream<tokio::net::TcpStream> {
        &mut self.ws
    }
}

fn call_frame(effect: &str, args: Vec<Value>, id: &str) -> Value {
    record(vec![
        ("k", Value::text("call")),
        ("name", Value::text(effect)),
        ("args", Value::List(args.into())),
        ("id", Value::text(id)),
    ])
}

fn heard_value(heard: &[&str]) -> Value {
    Value::List(heard.iter().map(|id| Value::text(*id)).collect::<Vec<_>>().into())
}

/// The first frame of a window.
pub fn hello() -> Value {
    record(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))])
}
