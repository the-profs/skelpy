//! An input that calls as it is typed sends a call with each turn of typing: the server runs only the last, once the
//! typing pauses, and answers the earlier ones at once as done with nothing, so the window waits for none of them.

use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, serve};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

fn frame(fields: Vec<(&str, Value)>) -> Message {
    Message::Binary(codec::encode(&record(fields)).expect("a frame").into())
}

#[test]
fn only_the_last_call_typed_runs_and_the_earlier_are_answered_at_once() {
    let dir = std::env::temp_dir().join(format!("skelpy-live-{}", std::process::id()));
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
    let client = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let (answers, count) = client.block_on(async move {
        let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
        ws.send(frame(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
            .await
            .expect("sent");
        for typed in 1..=3 {
            ws.send(frame(vec![
                ("k", Value::text("call")),
                ("name", Value::text("add")),
                ("args", Value::List(Vec::new().into())),
                ("id", Value::text(format!("c{typed}").as_str())),
                ("field", Value::text("q")),
                ("gen", Value::Int(typed)),
            ]))
            .await
            .expect("sent");
        }
        let (mut answers, mut count) = (Vec::new(), 0);
        while answers.len() < 3 {
            let Ok(Some(Ok(Message::Binary(bytes)))) = tokio::time::timeout(Duration::from_secs(5), ws.next()).await
            else {
                break;
            };
            let value = codec::decode(&bytes).expect("a value");
            if let Some(Value::Int(now)) = value.field("changed").and_then(|changed| changed.field("count")) {
                count = *now;
            }
            if matches!(value.field("k"), Some(Value::Text(k)) if &**k == "ok")
                && let Some(Value::Text(id)) = value.field("id")
            {
                answers.push(id.to_string());
            }
        }
        (answers, count)
    });
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(answers, vec!["c1", "c2", "c3"], "the earlier calls are answered first, and the last once it ran");
    assert_eq!(count, 1, "and only the last ran");
}
