//! A server that says no cause, as a built one, sends the commits of a turn to its windows as one patch: under many
//! windows calling at once, each window is sent fewer patches than there were commits, each of its calls is answered
//! after a patch that holds what the call committed, and the last patch each window has holds every commit.

use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, serve};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const WINDOWS: usize = 20;
const CALLS: usize = 30;

fn frame(fields: Vec<(&str, Value)>) -> Message {
    Message::Binary(codec::encode(&record(fields)).expect("a frame").into())
}

// What a window was sent of `count`, by the seq of each patch, and whether each answer came after a patch at or past the
// commit of its call.
async fn window(port: u16) -> (usize, i64, bool) {
    let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
    request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
    let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
    ws.send(frame(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
        .await
        .expect("sent");
    let (mut patches, mut count, mut seen_seq, mut ordered) = (0, 0, 0, true);
    for n in 0..CALLS {
        let id = format!("c{n}");
        ws.send(frame(vec![
            ("k", Value::text("call")),
            ("name", Value::text("add")),
            ("args", Value::List(Vec::new().into())),
            ("id", Value::text(id.as_str())),
        ]))
        .await
        .expect("sent");
        let committed_before = seen_seq;
        loop {
            let Some(Ok(Message::Binary(bytes))) = ws.next().await else { panic!("the socket closed") };
            let value = codec::decode(&bytes).expect("a value");
            match value.field("k") {
                Some(Value::Text(k)) if &**k == "patch" || &**k == "snap" => {
                    if let Some(Value::Int(seq)) = value.field("seq") {
                        seen_seq = *seq;
                    }
                    let changed = value.field("changed").or_else(|| value.field("env"));
                    if let Some(Value::Int(now)) = changed.and_then(|changed| changed.field("count")) {
                        count = *now;
                    }
                    if &**k == "patch" {
                        patches += 1;
                    }
                }
                Some(Value::Text(k))
                    if &**k == "ok" && matches!(value.field("id"), Some(Value::Text(said)) if **said == *id) =>
                {
                    // The call committed past every commit the window had seen, so a patch at least that far came first.
                    ordered &= seen_seq > committed_before;
                    break;
                }
                _ => {}
            }
        }
    }
    // What the other windows still commit reaches this one too.
    while count < i64::try_from(WINDOWS * CALLS).unwrap_or(i64::MAX) {
        let Ok(Some(Ok(Message::Binary(bytes)))) =
            tokio::time::timeout(std::time::Duration::from_secs(10), ws.next()).await
        else {
            break;
        };
        let value = codec::decode(&bytes).expect("a value");
        if let Some(Value::Int(now)) = value.field("changed").and_then(|changed| changed.field("count")) {
            count = *now;
            patches += 1;
        }
    }
    (patches, count, ordered)
}

#[test]
fn a_turn_of_commits_goes_to_each_window_as_one_patch() {
    // A program of one view that shows the count, in a folder of its own.
    let dir = std::env::temp_dir().join(format!("skelpy-turns-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("sky.json"), r#"{ "name": "count", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("written");
    std::fs::write(
        dir.join("Home.skyview"),
        "<skelpy setup screen home>\n  import app { count }\n</skelpy>\n\n<template>\n  <p>{count}</p>\n</template>\n",
    )
    .expect("written");
    let source = "export shared count = 0\n\nexport effect add() {\n  allow anyone\n  count <- count + 1\n}\n";
    std::fs::write(dir.join("app.sky"), source).expect("written");
    let source = skelpy_core::syntax::lexer::read_source(source);
    let tree = skelpy_runtime::disk::DiskTree::new(&dir);
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let mut world = World::new(std::sync::Arc::new(prog), Ids::Seeded(1));
    world.logs.echo = false;
    let server = serve(
        vec![world],
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
        None,
    )
    .expect("it listens");
    let port = server.port;
    let client = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a runtime");
    let seen = client.block_on(async move {
        let tasks: Vec<_> = (0..WINDOWS).map(|_| tokio::spawn(window(port))).collect();
        let mut seen = Vec::new();
        for task in tasks {
            seen.push(task.await.expect("a window"));
        }
        seen
    });
    let total = i64::try_from(WINDOWS * CALLS).expect("a count");
    for (patches, count, ordered) in &seen {
        assert_eq!(*count, total, "each window ends with every commit: {seen:?}");
        assert!(ordered, "each call is answered after a patch that holds it: {seen:?}");
        assert!(*patches < WINDOWS * CALLS, "and is sent fewer patches than there were commits: {seen:?}");
    }
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}
