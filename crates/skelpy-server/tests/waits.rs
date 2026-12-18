//! A call that asks another system waits for it off the world (docs/foundation-roadmap.md, step B8): while one
//! window's call waits for a slow service, another window's call runs and is answered, and the first is answered once
//! the service is; and while a job of the clock waits for it, the windows' calls run.

use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, serve};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// How long the service takes to answer.
const SLOW: Duration = Duration::from_millis(600);

// A service on this machine that answers each request after a while, with the path it was asked.
fn slow_service() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().expect("the stream"));
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                        break;
                    }
                }
                std::thread::sleep(SLOW);
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{path}",
                    path.len()
                );
            });
        }
    });
    address
}

fn world(address: &str) -> World {
    let source = format!(
        "secret svc = http(\"{address}\", env(\"PATH\")) keeps nothing\nshared count = 0\n\neffect slow() -> Text {{\n  allow anyone\n  svc.get(\"/slow\")\n}}\n\neffect kick() {{\n  allow anyone\n  after 0.ms ping()\n}}\n\neffect ping() -> Text {{\n  allow caller == clock\n  svc.get(\"/job\")\n}}\n\neffect quick() {{\n  allow anyone\n  count <- count + 1\n}}\n"
    );
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let mut world = World::new(std::sync::Arc::new(prog), Ids::Seeded(1));
    world.logs.echo = false;
    world
}

fn frame(fields: Vec<(&str, Value)>) -> Message {
    Message::Binary(codec::encode(&record(fields)).expect("a frame").into())
}

#[test]
fn a_call_that_waits_for_a_service_holds_no_other() {
    let server = serve(
        world(&slow_service()),
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
    )
    .expect("it listens");
    let port = server.port;
    let client = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    client.block_on(async move {
        let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
        ws.send(frame(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
            .await
            .expect("sent");
        let call = |name: &str, id: &str| -> Message {
            frame(vec![
                ("k", Value::text("call")),
                ("name", Value::text(name)),
                ("args", Value::List(Vec::new().into())),
                ("id", Value::text(id)),
            ])
        };
        let started = Instant::now();
        ws.send(call("slow", "c1")).await.expect("sent");
        ws.send(call("quick", "c2")).await.expect("sent");
        // The answers, in the order they come, each with when.
        let mut answers: Vec<(String, String, Duration)> = Vec::new();
        while answers.len() < 2 {
            let Some(Ok(Message::Binary(bytes))) = ws.next().await else { panic!("the socket closed") };
            let value = codec::decode(&bytes).expect("a value");
            if matches!(value.field("k"), Some(Value::Text(k)) if &**k == "ok" || &**k == "fail") {
                let text = |name: &str| value.field(name).map(Value::show).unwrap_or_default();
                answers.push((text("id"), text("k"), started.elapsed()));
            }
        }
        assert_eq!(answers[0].0, "c2", "the quick call is answered first: {answers:?}");
        assert!(answers[0].2 < SLOW, "and before the service answers the slow one: {answers:?}");
        assert_eq!((answers[1].0.as_str(), answers[1].1.as_str()), ("c1", "ok"), "the slow call ends: {answers:?}");
        assert!(answers[1].2 >= SLOW, "once the service answered: {answers:?}");
    });
    drop(server);
}

#[test]
fn a_job_of_the_clock_that_waits_for_a_service_holds_no_call() {
    let mut world = world(&slow_service());
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    let server = serve(
        world,
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
    )
    .expect("it listens");
    let port = server.port;
    let client = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    client.block_on(async move {
        let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
        ws.send(frame(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
            .await
            .expect("sent");
        let call = |name: &str, id: &str| -> Message {
            frame(vec![
                ("k", Value::text("call")),
                ("name", Value::text(name)),
                ("args", Value::List(Vec::new().into())),
                ("id", Value::text(id)),
            ])
        };
        // The job runs at once, and asks the slow service; the calls after it are answered meanwhile.
        ws.send(call("kick", "k")).await.expect("sent");
        let started = Instant::now();
        let mut answered = Vec::new();
        for n in 0..3 {
            ws.send(call("quick", &format!("q{n}"))).await.expect("sent");
            loop {
                let Some(Ok(Message::Binary(bytes))) = ws.next().await else { panic!("the socket closed") };
                let value = codec::decode(&bytes).expect("a value");
                if matches!(value.field("k"), Some(Value::Text(k)) if &**k == "ok")
                    && matches!(value.field("id"), Some(Value::Text(id)) if id.starts_with('q'))
                {
                    answered.push(started.elapsed());
                    break;
                }
            }
        }
        assert!(answered.iter().all(|took| *took < SLOW), "the calls are answered while the job waits: {answered:?}");
    });
    drop(server);
}

// A program whose effect asks the service at an address and then writes what it answered.
fn asking(address: &str) -> std::sync::Arc<skelpy_core::check::program::Program> {
    let source = format!(
        "secret svc = http(\"{address}\", env(\"PATH\")) keeps nothing\nshared count = 0\nshared last = \"\"\n\neffect fetch() {{\n  allow anyone\n  let said = svc.get(\"/slow\")\n  last <- said\n  count <- count + 10\n}}\n\neffect quick() {{\n  allow anyone\n  count <- count + 1\n}}\n"
    );
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    std::sync::Arc::new(prog)
}

#[test]
fn a_call_that_asks_a_service_and_then_writes_waits_off_the_world_and_commits_once_with_the_answer() {
    let base = std::env::temp_dir().join(format!("skelpy-waits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = asking(&slow_service());
    let mut world = World::open(&prog, &path, Ids::Seeded(1)).expect("made");
    world.logs.echo = false;
    let server = serve(
        world,
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
    )
    .expect("it listens");
    let port = server.port;
    let client = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    client.block_on(async move {
        let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
        ws.send(frame(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
            .await
            .expect("sent");
        let call = |name: &str, id: &str| -> Message {
            frame(vec![
                ("k", Value::text("call")),
                ("name", Value::text(name)),
                ("args", Value::List(Vec::new().into())),
                ("id", Value::text(id)),
            ])
        };
        let started = Instant::now();
        ws.send(call("fetch", "c1")).await.expect("sent");
        ws.send(call("quick", "c2")).await.expect("sent");
        // The answers, in the order they come, each with when.
        let mut answers: Vec<(String, String, Duration)> = Vec::new();
        while answers.len() < 2 {
            let Some(Ok(Message::Binary(bytes))) = ws.next().await else { panic!("the socket closed") };
            let value = codec::decode(&bytes).expect("a value");
            if matches!(value.field("k"), Some(Value::Text(k)) if &**k == "ok" || &**k == "fail") {
                let text = |name: &str| value.field(name).map(Value::show).unwrap_or_default();
                answers.push((text("id"), text("k"), started.elapsed()));
            }
        }
        assert_eq!(answers[0].0, "c2", "the quick call runs while the other waits: {answers:?}");
        assert!(answers[0].2 < SLOW, "and is answered before the service is: {answers:?}");
        assert_eq!(
            (answers[1].0.as_str(), answers[1].1.as_str()),
            ("c1", "ok"),
            "the call that asked ends: {answers:?}"
        );
        assert!(answers[1].2 >= SLOW, "once the service answered: {answers:?}");
    });
    // What the server committed, read from its store as it stands, without its lock.
    let read = World::reading(&prog, &path).expect("the store reads");
    assert_eq!(read.read("last"), Some(&Value::text("/slow")), "the answer was written");
    assert_eq!(read.read("count"), Some(&Value::Int(11)), "after the write of the call that ran meanwhile");
    let events = read.history().expect("the history reads");
    let names: Vec<&str> = events.iter().map(|event| event.name.as_str()).collect();
    assert_eq!(names, ["quick", "fetch"], "the call that waited commits once, after the other");
    assert_eq!(events[0].answers, Value::None, "a call that asked nothing keeps no answer");
    let kept = events[1].answers.items().to_vec();
    assert_eq!(kept, [record(vec![("from", Value::text("svc")), ("answer", Value::text("/slow"))])]);
    assert!(events[1].writes.field("last").is_some() && events[1].writes.field("count").is_some());
    drop(server);
    let _ = std::fs::remove_dir_all(&base);
}
