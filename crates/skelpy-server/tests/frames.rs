//! What any socket may send: frames made at random from a seed, of every kind a window sends and of none, with fields
//! of every kind of value and of none, and requests of any method to any path, to a server of an example and to one of
//! a program whose screen reads the arguments it takes. Whatever comes, the server goes on: a window opened after them
//! is sent its screen, a call of it commits, and the page is served.

mod common;

use common::{folder, viewed};
use futures_util::{SinkExt, StreamExt};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::record;
use skelpy_core::value::{Currency, Locked, Personal, Rec, Value, codec};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, serve};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

// A generator of numbers from a seed, the same on every machine.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).expect("a place")
    }

    fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }
}

// Each kind of frame a window sends, with what the server reads of it, and some that are none.
const KINDS: [(&str, &[&str]); 14] = [
    ("hello", &["seq", "base", "path", "trail", "languages", "kept", "scrolls", "drawn", "page", "modules", "hidden"]),
    ("go", &["name", "args", "in"]),
    ("visit", &["path", "trail", "back"]),
    ("back", &[]),
    ("call", &["name", "args", "id", "field", "gen"]),
    ("assign", &["at", "name", "value"]),
    ("scroll", &["at", "flow", "offset", "turn"]),
    ("audit", &["lines"]),
    ("suspend", &[]),
    ("resume", &["seq"]),
    ("heard", &["heard"]),
    ("", &[]),
    ("k", &[]),
    ("snap", &[]),
];
const FIELDS: [&str; 21] = [
    "k",
    "name",
    "args",
    "id",
    "field",
    "gen",
    "seq",
    "base",
    "page",
    "path",
    "trail",
    "back",
    "in",
    "flow",
    "offset",
    "lines",
    "value",
    "languages",
    "drawn",
    "set",
    "heard",
];
const WORDS: [&str; 17] = [
    "Home",
    "book",
    "forget_me",
    "tonight",
    "/",
    "/Home",
    "/Room/0",
    "/../../etc/passwd",
    "/Home/%zz",
    "name",
    "seats",
    "note",
    "tables",
    "",
    "é漢字\u{0}",
    "x/y/z",
    "c1",
];

fn text(draw: &mut Draw) -> Value {
    match draw.below(4) {
        0 => Value::text("x".repeat(draw.below(70_000)).as_str()),
        1 => Value::text(format!("{}/{}", draw.pick(&WORDS), draw.next()).as_str()),
        _ => Value::text(draw.pick(&WORDS)),
    }
}

fn value(draw: &mut Draw, depth: usize) -> Value {
    let leaf = depth > 3;
    match draw.below(if leaf { 9 } else { 16 }) {
        0 => Value::None,
        1 => Value::Bool(draw.below(2) == 0),
        2 => Value::Int(*[0, 1, -1, 2, 12, 13, i64::MAX, i64::MIN, 1 << 40].get(draw.below(9)).expect("a number")),
        3 | 4 => text(draw),
        5 => Value::Id(std::array::from_fn(|_| u8::try_from(draw.below(3)).expect("a byte"))),
        6 => Value::Money { amount: i64::MAX, currency: Currency::of("EUR").expect("a currency") },
        7 => Value::Forgotten,
        8 => Value::Sealed,
        9 | 10 => Value::List((0..draw.below(4)).map(|_| value(draw, depth + 1)).collect::<Vec<_>>().into()),
        11 | 12 => {
            let fields = (0..draw.below(4)).map(|_| (draw.pick(&FIELDS).into(), value(draw, depth + 1))).collect();
            Value::Rec(Rec::sorted(fields))
        }
        13 => Value::Some(Arc::new(value(draw, depth + 1))),
        14 => Value::Personal(Arc::new(Personal {
            subject: Value::Id([1; 16]),
            value: value(draw, depth + 1),
            until: None,
            readers: Vec::new(),
        })),
        _ => Value::Locked(Arc::new(Locked { subject: Value::Id([2; 16]), sealed: vec![0; 40], until: Some(-1) })),
    }
}

// A frame a socket may send: of a kind a window sends, with most of the fields the server reads of it, each of any kind
// of value, and some more. What it names is often one of `names`, which the program has.
fn frame(draw: &mut Draw, names: &[&str]) -> Message {
    if draw.below(40) == 0 {
        // Bytes that are not a value.
        return Message::Binary((0..draw.below(64)).map(|_| u8::try_from(draw.below(256)).expect("a byte")).collect());
    }
    let (kind, reads) = KINDS[draw.below(KINDS.len())];
    let mut fields: Vec<(&str, Value)> = vec![("k", Value::text(kind))];
    for name in reads {
        match draw.below(4) {
            0 => {}
            // A name or a list, which the server goes on with further than with what is neither.
            1 | 2 if *name == "args" => {
                let args = (0..draw.below(4)).map(|_| value(draw, 1)).collect::<Vec<_>>();
                fields.push((name, Value::List(args.into())));
            }
            1 | 2 if matches!(*name, "name" | "flow") => fields.push((name, Value::text(draw.pick(names)))),
            1 | 2 if matches!(*name, "path" | "at") => fields.push((name, Value::text(draw.pick(&WORDS)))),
            _ => fields.push((name, value(draw, 0))),
        }
    }
    for _ in 0..draw.below(3) {
        let name = draw.pick(&FIELDS);
        if name != "k" && fields.iter().all(|(said, _)| *said != name) {
            fields.push((name, value(draw, 0)));
        }
    }
    Message::Binary(codec::encode(&record(fields)).expect("a frame").into())
}

fn hello() -> Message {
    Message::Binary(
        codec::encode(&record(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
            .expect("a frame")
            .into(),
    )
}

#[test]
fn a_server_goes_on_whatever_its_sockets_send() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bistro");
    let source = std::fs::read_to_string(root.join("bistro.sky")).expect("the example");
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(&root);
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "bistro.sky", false).0.expect("it compiles");
    let booked = vec![Value::text("Anna"), Value::Int(2), Value::text("")];
    goes_on(&Arc::new(prog), &["Home", "book", "forget_me", "tonight"], "book", booked);
}

#[test]
fn a_server_whose_screen_reads_its_arguments_goes_on_whatever_its_sockets_send() {
    let source = "shared seats = 0
export effect add(more: Int) {
  allow more > 0
  seats <- seats + more
}
";
    let home = "<skelpy setup screen home>\n</skelpy>\n\n<template>\n  <p>home</p>\n</template>\n";
    let room = "<skelpy setup screen>
  params(title: Text, seats: Int)
  allow seats > 0
  local left = seats - 1
</skelpy>

<template>
  <p>{title} {left}</p>
</template>
";
    let dir = folder("frames");
    let prog = viewed(&dir, source, &[("Home", home), ("Room", room)]);
    goes_on(&prog, &["Home", "Room", "add"], "add", vec![Value::Int(2)]);
    let _ = std::fs::remove_dir_all(dir);
}

// A program served, sent what any socket may send, and then asked by a window for its screen and for a call, and by a
// browser for its page.
fn goes_on(prog: &Arc<Program>, names: &[&str], effect: &str, args: Vec<Value>) {
    let mut world = World::new(Arc::clone(prog), Ids::Seeded(1));
    world.logs.echo = false;
    let server = serve(
        vec![world],
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
        None,
    )
    .expect("it listens");
    let port = server.port;
    let client = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let open = move || async move {
        let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        tokio_tungstenite::client_async(request, stream).await.expect("the socket opens").0
    };
    let (snapped, answered, page) = client.block_on(async move {
        for seed in 1..=12u64 {
            let mut draw = Draw(0x9E37_79B9_7F4A_7C15 ^ seed);
            let mut ws = open().await;
            let _ = ws.send(hello()).await;
            for _ in 0..250 {
                if ws.send(frame(&mut draw, names)).await.is_err() {
                    // The server closed a socket that sent what no window sends: another one goes on.
                    ws = open().await;
                    let _ = ws.send(hello()).await;
                }
            }
            // What the server sent is read, so it is not held for a socket that does not read.
            while let Ok(Some(Ok(_))) = tokio::time::timeout(Duration::from_millis(50), ws.next()).await {}
        }
        // Requests made at random too: of any method, to any path, with any cookie, origin, and body.
        let mut draw = Draw(0x2545_F491_4F6C_DD1D);
        for _ in 0..200 {
            let method = draw.pick(&["GET", "POST", "HEAD", "PUT", "DELETE", "OPTIONS", "BREW"]);
            let path = draw.pick(&[
                "/", "/Home", "/Home/%ff%fe", "/account", "/operator", "/live", "/gate/x", "/cluster/call", "/.skelpy/x",
                skelpy_server::page::RUNTIME, "//", "/%2e%2e/%2e%2e/etc/passwd", "/a?b=%zz&&", "/\u{7f}",
            ]);
            let length = draw.below(5000);
            let body: Vec<u8> = (0..length).map(|_| u8::try_from(draw.below(256)).expect("a byte")).collect();
            let head = format!(
                "{method} {path} HTTP/1.1\r\nhost: 127.0.0.1\r\ncookie: skelpy={}\r\norigin: {}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n",
                draw.pick(&WORDS),
                draw.pick(&["http://127.0.0.1", "null", "%%", "http://evil.example"]),
            );
            let Ok(mut http) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else { continue };
            let _ = tokio::io::AsyncWriteExt::write_all(&mut http, &[head.as_bytes(), &body].concat()).await;
            let mut answer = Vec::new();
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                tokio::io::AsyncReadExt::read_to_end(&mut http, &mut answer),
            )
            .await;
        }
        // A window opened after all of it: it is sent its screen, and a call of it commits.
        let mut ws = open().await;
        ws.send(hello()).await.expect("sent");
        let call = record(vec![
            ("k", Value::text("call")),
            ("name", Value::text(effect)),
            ("args", Value::List(args.into())),
            ("id", Value::text("last")),
        ]);
        ws.send(Message::Binary(codec::encode(&call).expect("a frame").into())).await.expect("sent");
        let (mut snapped, mut answered) = (false, false);
        while !(snapped && answered) {
            let Ok(Some(Ok(Message::Binary(bytes)))) = tokio::time::timeout(Duration::from_secs(10), ws.next()).await
            else {
                break;
            };
            let said = codec::decode(&bytes).expect("a value");
            let kind = |k: &str| matches!(said.field("k"), Some(Value::Text(said)) if &**said == k);
            snapped |= kind("snap");
            answered |= kind("ok") && said.field("id") == Some(&Value::text("last"));
        }
        let mut http = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        tokio::io::AsyncWriteExt::write_all(&mut http, b"GET / HTTP/1.1\r\nhost: 127.0.0.1\r\nconnection: close\r\n\r\n")
            .await
            .expect("asked");
        let mut answer = Vec::new();
        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            tokio::io::AsyncReadExt::read_to_end(&mut http, &mut answer),
        )
        .await;
        (snapped, answered, String::from_utf8_lossy(&answer).lines().next().unwrap_or_default().to_string())
    });
    drop(server);
    assert!(snapped, "a window opened after is sent its screen");
    assert!(answered, "and a call of it commits");
    assert_eq!(page, "HTTP/1.1 200 OK");
}
