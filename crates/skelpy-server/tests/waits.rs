//! A call that asks another system waits for it off the world (docs/foundation-roadmap.md, step B8): while one
//! window's call waits for a slow service, another window's call runs and is answered, and the first is answered once
//! the service is; while a job of the clock waits for it, the windows' calls run; and the calls that wait go on in the
//! program that `skelpy dev` swaps for the one they were made in.

mod common;
#[allow(dead_code, reason = "each test uses a part of it")]
#[path = "../../../conformance/runner/src/service.rs"]
mod service;

use futures_util::{SinkExt, StreamExt};
use service::{Answer, service};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, serve};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// How long the service takes to answer.
const SLOW: Duration = Duration::from_millis(600);

// A service on this machine that answers each request after a while, with the path it was asked: its address, and how
// many requests came.
fn slow_service() -> (String, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let port = service(move |asked| {
        counted.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(SLOW);
        Some(Answer::fine(asked.path.as_str()))
    });
    (format!("http://127.0.0.1:{port}"), count)
}

fn world(address: &str) -> World {
    let source = format!(
        "secret svc = http(\"{address}\", env(\"PATH\")) keeps nothing\nshared count = 0\n\neffect slow(svc: secret) -> Text {{\n  allow anyone\n  svc.get(\"/slow\")\n}}\n\neffect kick() {{\n  allow anyone\n  after 0.ms ping()\n}}\n\neffect ping(svc: secret) -> Text {{\n  allow caller == clock\n  svc.get(\"/job\")\n}}\n\neffect quick() {{\n  allow anyone\n  count <- count + 1\n}}\n"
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
        vec![world(&slow_service().0)],
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
        None,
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
    let mut world = world(&slow_service().0);
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    let server = serve(
        vec![world],
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
        None,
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

// A program whose effects ask the service for two paths, neither by what the other answers, and for each of six.
fn several(address: &str) -> World {
    let source = format!(
        "secret svc = http(\"{address}\", env(\"PATH\")) keeps nothing\n\neffect pair(svc: secret) -> Text {{\n  allow anyone\n  let rain = svc.get(\"/rain\")\n  let soil = svc.get(\"/soil\")\n  \"{{rain}} {{soil}}\"\n}}\n\neffect row(svc: secret) -> Text {{\n  allow anyone\n  let read = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\"].map(|bed| svc.get(\"/{{bed}}\"))\n  read.join(\" \")\n}}\n"
    );
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let mut world = World::new(std::sync::Arc::new(prog), Ids::Seeded(1));
    world.logs.echo = false;
    world
}

// What a call asks that does not read each other's answers is asked at once (docs/foundation-roadmap.md, step E2): the
// call waits as long as the slowest takes, and not the sum of them.
#[test]
fn a_call_waits_for_the_slowest_of_what_it_asks_together_and_not_for_their_sum() {
    let (address, count) = slow_service();
    let server = serve(
        vec![several(&address)],
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
        None,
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
        for (name, asks, sum) in [("pair", 2, 2), ("row", 8, 6)] {
            let started = Instant::now();
            ws.send(frame(vec![
                ("k", Value::text("call")),
                ("name", Value::text(name)),
                ("args", Value::List(Vec::new().into())),
                ("id", Value::text(name)),
            ]))
            .await
            .expect("sent");
            let (answer, took) = loop {
                let Some(Ok(Message::Binary(bytes))) = ws.next().await else { panic!("the socket closed") };
                let value = codec::decode(&bytes).expect("a value");
                if matches!(value.field("k"), Some(Value::Text(k)) if &**k == "ok" || &**k == "fail") {
                    break (value, started.elapsed());
                }
            };
            assert_eq!(answer.field("k"), Some(&Value::text("ok")), "{name}: {}", answer.show());
            assert!(took >= SLOW, "{name} waits for the service: {took:?}");
            assert!(took < SLOW * 2, "{name} waits once, where one after another takes {:?}: {took:?}", SLOW * sum);
            assert_eq!(count.load(Ordering::SeqCst), asks, "each is asked once");
        }
    });
    drop(server);
}

// A program whose effect asks the service at an address and then writes what it answered.
fn asking(address: &str) -> std::sync::Arc<skelpy_core::check::program::Program> {
    let source = format!(
        "secret svc = http(\"{address}\", env(\"PATH\")) keeps nothing\nshared count = 0\nshared last = \"\"\n\neffect fetch(svc: secret) {{\n  allow anyone\n  let said = svc.get(\"/slow\")\n  last <- said\n  count <- count + 10\n}}\n\neffect quick() {{\n  allow anyone\n  count <- count + 1\n}}\n"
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
    let prog = asking(&slow_service().0);
    let mut world = World::open(&prog, &path, Ids::Seeded(1)).expect("made");
    world.logs.echo = false;
    let server = serve(
        vec![world],
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
        None,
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

// A program whose calls and jobs ask the service at an address, and write how much each counts.
fn paying(address: &str, each: i64) -> Arc<skelpy_core::check::program::Program> {
    let source = format!(
        "secret svc = http(\"{address}\", env(\"PATH\")) keeps nothing
shared count = 0
shared jobs = 0

effect fetch(svc: secret) -> Text {{
  allow anyone
  let said = svc.get(\"/fetch\")
  count <- count + {each}
  said
}}

effect kick() {{
  allow anyone
  after 0.ms ping()
}}

effect ping(svc: secret) {{
  allow caller == clock
  let said = svc.get(\"/job\")
  jobs <- jobs + said.length()
}}
"
    );
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

// A value a server holds, asked as an agent asks it.
fn held(port: u16, name: &str) -> String {
    let asked = record(vec![("read", Value::text("state")), ("args", Value::List(vec![Value::text(name)].into()))]);
    common::operator(port, &asked)
}

// The log was let go of between two programs, so a command that came then took it, and the server never had it again;
// and the calls that waited went with the program before: a service was asked twice, and the operator was refused.
#[test]
fn a_program_is_swapped_under_the_lock_of_its_log_and_the_calls_that_wait_go_on_in_it() {
    use skelpy_runtime::log::lock::{Held, Lock, holder};
    let (address, asks) = slow_service();
    let path = common::folder("swapped").join("app.sky.log");
    let mut world = World::open(&paying(&address, 1), &path, Ids::Random).expect("made");
    world.logs.echo = false;
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    let opts = Options {
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        log: Some(path.clone()),
        ..Options::default()
    };
    let server = serve(vec![world], opts, None).expect("it listens");
    let (port, running) = (server.port, server.running());
    let call = |effect: &'static str| {
        let asked = record(vec![("effect", Value::text(effect)), ("args", Value::List(Vec::new().into()))]);
        move || common::operator(port, &asked)
    };
    let swap = |to: Arc<skelpy_core::check::program::Program>| {
        let path = path.clone();
        running.swap(move |lock| {
            let held = holder(&path).expect("it is held");
            assert_eq!(held.port, Some(port), "a command that comes now asks this server");
            assert!(matches!(Lock::take(&path, Duration::ZERO), Err(Held::By(_))));
            let mut world =
                World::new(to, Ids::Random).on_locked(&path, lock.expect("the lock")).map_err(|why| why.join("\n"))?;
            world.logs.echo = false;
            world.start_clock(skelpy_runtime::world::serve::wall_clock);
            Ok(world)
        })
    };
    call("kick")();
    let answered = std::thread::spawn(call("fetch"));
    let until = Instant::now() + Duration::from_secs(20);
    while asks.load(Ordering::SeqCst) < 2 {
        assert!(Instant::now() < until, "both are asked");
        std::thread::sleep(Duration::from_millis(5));
    }
    // One that does not open leaves the program before, and what waits.
    let refused = running.swap(|_| Err("no".into()));
    assert_eq!(refused, Err("no".to_string()));
    swap(paying(&address, 100)).expect("swapped");
    let said = answered.join().expect("it is answered");
    assert!(said.contains("\"ok\":true") && said.contains("/fetch"), "{said}");
    while !held(port, "jobs").contains("\"value\":4") {
        assert!(Instant::now() < until, "the job ends: {}", held(port, "jobs"));
        std::thread::sleep(Duration::from_millis(5));
    }
    // Each ran once, in the program as it is now, and the service was asked once for each.
    assert!(held(port, "count").contains("\"value\":100"), "{}", held(port, "count"));
    assert_eq!(asks.load(Ordering::SeqCst), 2);
    // Of a service the program now says is another, that other is asked.
    let (other, others) = slow_service();
    let answered = std::thread::spawn(call("fetch"));
    while asks.load(Ordering::SeqCst) < 3 {
        std::thread::sleep(Duration::from_millis(5));
    }
    swap(paying(&other, 1)).expect("swapped");
    assert!(answered.join().expect("it is answered").contains("\"ok\":true"));
    assert_eq!((asks.load(Ordering::SeqCst), others.load(Ordering::SeqCst)), (3, 1));
    assert!(held(port, "count").contains("\"value\":101"), "{}", held(port, "count"));
}
