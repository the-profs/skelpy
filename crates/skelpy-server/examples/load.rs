//! Calls through windows' sockets to a server that runs: `cargo run --release -p skelpy-server --example load -- <port>
//! <windows> <calls> <effect>`. Each window sends its calls one after another, each once the one before is answered
//! and saying it heard that answer, as a window does, and the line says how many were answered in a second, and the
//! median and the slowest answer. Every window is a new person from this machine's address, which brings at most 100
//! new people an hour.
//!
//! With `<cores> own` or `<cores> other` after them, for a server on that many cores (`SKELPY_CORES`), each window
//! gives its calls one argument, an `Id` of its own: of a row on the core its device's account is on, so its calls run
//! where it is, or of a row on another, so each is sent to that core. The windows are spread over the cores in turn.

use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::cluster::{account_domain, node_of, row_domain};
use skelpy_runtime::world::serve::{new_token, token_key};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// How long a call may go unanswered before it is said to be lost.
const LOST: Duration = Duration::from_secs(5);

fn frame(fields: Vec<(&str, Value)>) -> Message {
    Message::Binary(codec::encode(&record(fields)).expect("a frame").into())
}

// What a window on a server of several cores is: the token of a device whose account is on a core, and the `Id` of a
// row on that core, or on another.
fn placed(cores: &[String], at: usize, own: bool) -> (String, Value) {
    let core = cores[at % cores.len()].as_str();
    let token = std::iter::repeat_with(new_token)
        .find(|token| node_of(cores, account_domain(&token_key(token))) == core)
        .expect("a token falls on each core");
    let id = std::iter::repeat_with(|| Value::id_of_hex(&new_token()).expect("an id"))
        .find(|id| (node_of(cores, row_domain(id)) == core) == own)
        .expect("an id falls on each core");
    (token, id)
}

async fn window(port: u16, calls: usize, effect: String, placed: Option<(String, Value)>) -> Vec<Duration> {
    let mut request = format!("ws://127.0.0.1:{port}/live").into_client_request().expect("a request");
    request.headers_mut().insert("origin", format!("http://127.0.0.1:{port}").parse().expect("an origin"));
    let args: Vec<Value> = match placed {
        Some((token, id)) => {
            request.headers_mut().insert("cookie", format!("skelpy={token}").parse().expect("a cookie"));
            vec![id]
        }
        None => Vec::new(),
    };
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it connects");
    stream.set_nodelay(true).expect("no delay");
    let (mut ws, _) = tokio_tungstenite::client_async(request, stream).await.expect("the socket opens");
    ws.send(frame(vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))]))
        .await
        .expect("sent");
    let mut took = Vec::with_capacity(calls);
    let mut lost = Vec::new();
    // The answers heard and not said yet: said with the next call, and by themselves after the last.
    let mut heard: Vec<Value> = Vec::new();
    for n in 0..calls {
        let id = format!("c{n}");
        let started = Instant::now();
        ws.send(frame(vec![
            ("k", Value::text("call")),
            ("name", Value::text(effect.as_str())),
            ("args", Value::List(args.clone().into())),
            ("id", Value::text(id.as_str())),
            ("heard", Value::List(std::mem::take(&mut heard).into())),
        ]))
        .await
        .expect("sent");
        // A call not answered in a while is lost, and said so.
        let answered = tokio::time::timeout(LOST, async {
            loop {
                let bytes = match ws.next().await {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    // A ping, which the socket answers, or anything else a window is not sent.
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Text(_) | Message::Frame(_))) => continue,
                    closed => panic!("the socket closed: {closed:?}"),
                };
                let value = codec::decode(&bytes).expect("a value");
                let answered = matches!(value.field("k"), Some(Value::Text(k)) if &**k == "ok" || &**k == "fail");
                if answered && matches!(value.field("id"), Some(Value::Text(said)) if **said == *id) {
                    return;
                }
            }
        })
        .await;
        if answered.is_err() {
            eprintln!("call {id} was not answered in {} s", LOST.as_secs());
            lost.push(id);
            continue;
        }
        took.push(started.elapsed());
        heard.push(Value::text(id.as_str()));
    }
    ws.send(frame(vec![("k", Value::text("heard")), ("heard", Value::List(heard.into()))])).await.expect("sent");
    let _ = ws.close(None).await;
    took
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port: u16 = args.first().and_then(|port| port.parse().ok()).expect("a port");
    let windows: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(50);
    let calls: usize = args.get(2).and_then(|n| n.parse().ok()).unwrap_or(200);
    let effect = args.get(3).cloned().unwrap_or_else(|| "add".into());
    let cores: Vec<String> = match args.get(4).and_then(|n| n.parse::<usize>().ok()) {
        Some(count) => (1..=count).map(|core| format!("core-{core}")).collect(),
        None => Vec::new(),
    };
    let own = args.get(5).is_none_or(|said| said != "other");
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a runtime");
    let started = Instant::now();
    let mut took: Vec<Duration> = runtime.block_on(async {
        let tasks: Vec<_> = (0..windows)
            .map(|at| {
                let placed = (!cores.is_empty()).then(|| placed(&cores, at, own));
                tokio::spawn(window(port, calls, effect.clone(), placed))
            })
            .collect();
        let mut all = Vec::new();
        for task in tasks {
            all.extend(task.await.expect("a window"));
        }
        all
    });
    let elapsed = started.elapsed();
    took.sort_unstable();
    let answered = u32::try_from(windows * calls).map_or(f64::from(u32::MAX), f64::from);
    let rate = answered / elapsed.as_secs_f64();
    println!(
        "{windows} windows, {calls} calls each: {rate:.0} calls a second, median {:.3} ms, slowest {:.3} ms",
        took[took.len() / 2].as_secs_f64() * 1000.0,
        took[took.len() - 1].as_secs_f64() * 1000.0
    );
}
