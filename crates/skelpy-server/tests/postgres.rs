//! A server's write through the outbox to PostgreSQL is sent off the world, when `SKELPY_TEST_POSTGRES` names one, as
//! CI starts one: each write is done once by its key, its `then` runs when the database answered, and a window is sent
//! what that changed.

use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::outside::Written;
use skelpy_runtime::outside::postgres::Postgres;
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, serve};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const WRITES: i64 = 5;

fn frame(fields: Vec<(&str, Value)>) -> Message {
    Message::Binary(codec::encode(&record(fields)).expect("a frame").into())
}

#[test]
fn a_write_through_the_outbox_is_sent_off_the_world_and_its_then_runs() {
    let Some(url) = std::env::var("SKELPY_TEST_POSTGRES").ok().filter(|url| !url.is_empty()) else { return };
    let schema = format!("skelpy_server_{}", std::process::id());
    let mut db = Postgres::new(&url).expect("the address reads");
    for (key, sql) in [
        ("schema", format!("create schema {schema}")),
        ("table", format!("create table {schema}.writes (n bigint primary key)")),
    ] {
        assert_eq!(db.exec(&sql, &[], &format!("{schema}-{key}"), "h"), Ok(Written::Done));
    }
    // A program of one view that shows how many writes were done, in a folder of its own.
    let dir = std::env::temp_dir().join(format!("skelpy-server-pg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("sky.json"), r#"{ "name": "writes", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("written");
    std::fs::write(
        dir.join("Home.skyview"),
        "<skelpy setup screen home>\n  import app { done }\n</skelpy>\n\n<template>\n  <p>{done}</p>\n</template>\n",
    )
    .expect("written");
    let source = format!(
        "secret shop = postgres(env(\"SKELPY_TEST_POSTGRES\"))\n\nexport shared done = 0\n\nexport effect add(shop: secret, n: Int) {{\n  allow anyone\n  after 0.ms shop.exec(\"insert into {schema}.writes (n) values ($1)\", n) key n then added(n) else lost(n)\n}}\n\neffect added(n: Int) {{\n  allow caller == clock\n  done <- done + 1\n}}\n\neffect lost(n: Int) {{\n  allow caller == clock\n  done <- done - 1000\n}}\n"
    );
    std::fs::write(dir.join("app.sky"), &source).expect("written");
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(&dir);
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let mut world = World::new(std::sync::Arc::new(prog), Ids::Seeded(1));
    world.logs.echo = false;
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    let server = serve(
        vec![world],
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() },
        None,
    )
    .expect("it listens");
    let port = server.port;
    let client = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let done = client.block_on(async move {
        let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
        let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
        ws.send(frame(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
            .await
            .expect("sent");
        // Each write's key is the number it writes, which the database keeps beside its writes across runs: a run's own.
        let base = i64::from(std::process::id()) * 1000;
        for n in 1..=WRITES {
            ws.send(frame(vec![
                ("k", Value::text("call")),
                ("name", Value::text("add")),
                ("args", Value::List(vec![Value::Int(base + n)].into())),
                ("id", Value::text(format!("c{n}").as_str())),
            ]))
            .await
            .expect("sent");
        }
        // Each write's `then` reaches the window, once the database answered it.
        let until = Instant::now() + Duration::from_secs(20);
        let mut done = 0;
        while done != WRITES && Instant::now() < until {
            let Ok(Some(Ok(Message::Binary(bytes)))) = tokio::time::timeout(Duration::from_secs(20), ws.next()).await
            else {
                break;
            };
            let value = codec::decode(&bytes).expect("a value");
            let changed = value.field("changed").or_else(|| value.field("env"));
            if let Some(Value::Int(now)) = changed.and_then(|changed| changed.field("done")) {
                done = *now;
            }
        }
        done
    });
    let rows = db.read(&format!("select n from {schema}.writes"), &[], 100).expect("it reads");
    assert_eq!(
        db.exec(&format!("drop schema {schema} cascade"), &[], &format!("{schema}-drop"), "h"),
        Ok(Written::Done)
    );
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rows.len(), usize::try_from(WRITES).expect("a count"), "each write is in the database once");
    assert_eq!(done, WRITES, "and each one's then ran, and the window was sent it");
}
