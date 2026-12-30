//! What a window holds is what the server says, however the two lose and find each other: a window whose socket opened
//! before it said where it was, a program swapped under its windows, a tab hidden while its socket was closed, and a
//! device that is another person's since. Each window here is the session a browser runs.

mod common;

use common::{Window, folder, hello, program};
use futures_util::{SinkExt, StreamExt};
use skelpy_client::session::{Happened, Session};
use skelpy_core::value::{Value, codec};
use skelpy_runtime::log::lock::Lock;
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, Server, serve};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

const SHOP: &str = "record Order {
  id: Id
  title: Text
}
record Line {
  id: Id
  order: Id
}
export view Row(Order) {
  allow anyone
  id
  title
}
export view LineRow(Line) {
  allow anyone
  id
  order
}
export shared orders: List[Order] = []
export shared lines: List[Line] = []
export shared stock: Map[Text, Int] = [:]
export shared start = 5
export flow all(orders) as Row limit 100 sort title
export flow lines_of(lines, o: Id) as LineRow limit 5 where order == o
export effect add(title: Text) {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, title: title }
}
export effect put(title: Text) {
  allow anyone
  stock[title] <- 1
}
export effect clear() locks orders {
  allow anyone
  orders <- []
}
";
const VIEW: &str = "<skelpy setup screen home>
  import app
  local q = \"\"
</skelpy>

<template>
  <main>
    <p>{app.start} {presence.count} {q}</p>
    <p s-for=\"p in app.stock.entries()\">{p.0}</p>
    <p s-for=\"o in app.all key o.id\">{o.title}<i s-for=\"l in app.lines_of(o.id) key l.id\">{l.id}</i></p>
  </main>
</template>
";

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime")
}

// The program on its log: on the lock of the server that runs it, or taken.
fn opened(dir: &Path, source: &str, lock: Option<Arc<Lock>>) -> World {
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("written");
    std::fs::write(dir.join("Home.skyview"), VIEW).expect("written");
    let (world, log) = (World::new(program(dir, source), Ids::Random), dir.join("app.sky.log"));
    let on = match lock {
        Some(lock) => world.on_locked(&log, lock),
        None => world.on_log(&log, Duration::from_secs(10)),
    };
    let mut world = on.expect("a log");
    world.logs.echo = false;
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    world
}

fn served() -> (Server, PathBuf) {
    let dir = folder("held");
    let opts = Options {
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        log: Some(dir.join("app.sky.log")),
        ..Options::default()
    };
    (serve(vec![opened(&dir, SHOP, None)], opts, None).expect("it listens"), dir)
}

// A row and an entry of another person's.
async fn worked(other: &mut Window, title: &str) {
    for effect in ["add", "put"] {
        assert_eq!(other.call(effect, vec![Value::text(title)]).await, "");
    }
}

// The program written anew, while its windows are open.
async fn swapped(server: &Server, dir: &Path, source: String) {
    let (running, dir) = (server.running(), dir.to_path_buf());
    let swap = tokio::task::spawn_blocking(move || running.swap(move |lock| Ok(opened(&dir, &source, lock))));
    swap.await.expect("the swap").expect("it is swapped");
}

// A window's browser, over a socket that can be cut and opened again.
struct Browser {
    session: Session,
    ws: WebSocketStream<tokio::net::TcpStream>,
    token: String,
    // The kinds of the screens and patches it was sent since it last said where it is.
    kinds: Vec<String>,
}

impl Browser {
    async fn open(port: u16) -> Browser {
        let window = Window::open(port, None, None).await;
        let token = window.token.clone();
        let mut browser =
            Browser { session: Session::new(&[], &token), ws: window.into_socket(), token, kinds: Vec::new() };
        browser.greet().await;
        browser
    }

    // The socket, opened again as a device's: the server has it, and it has not said where it is.
    async fn connect(&mut self, port: u16, token: &str) {
        self.session.closed();
        self.ws = Window::connect(port, Some(token), None).await.into_socket();
    }

    async fn say(&mut self) {
        for message in self.session.take_sent() {
            self.ws.send(Message::Binary(message.into())).await.expect("sent");
        }
    }

    // It says where it is, and is sent its screen or what changed.
    async fn greet(&mut self) {
        self.kinds.clear();
        self.session.opened("/", &[], &[]);
        self.say().await;
        while self.kinds.is_empty() {
            assert!(self.next(Duration::from_secs(20)).await, "an answer");
        }
    }

    // The next frame it is sent, taken as a browser takes it: false when none came.
    async fn next(&mut self, within: Duration) -> bool {
        let Ok(message) = tokio::time::timeout(within, self.ws.next()).await else { return false };
        let Some(Ok(Message::Binary(bytes))) = message else { panic!("the socket ended") };
        if let Some(Value::Text(kind)) = codec::decode(&bytes).expect("a value").field("k") {
            self.kinds.extend(["snap", "patch"].contains(&&**kind).then(|| kind.to_string()));
        }
        for happened in self.session.receive(&bytes) {
            match happened {
                Happened::Again => {
                    self.kinds.clear();
                    self.session.opened("/", &[], &[]);
                }
                Happened::Log { level: "warn" | "error", line } => panic!("{line}"),
                _ => {}
            }
        }
        self.say().await;
        true
    }

    // All it is sent, until nothing comes.
    async fn settle(&mut self) {
        while self.next(Duration::from_millis(300)).await {}
    }

    // What it holds, but for who it is.
    fn holds(&self) -> Vec<(String, String)> {
        let mut held: Vec<(String, String)> = self
            .session
            .env
            .iter()
            .filter(|(name, _)| *name != "caller")
            .map(|(name, v)| (name.clone(), v.show()))
            .collect();
        held.sort();
        held
    }
}

// Its window was sent what changed from the moment its socket opened, and the server took it to hold the rest.
#[test]
fn a_window_that_connects_again_while_others_work_is_sent_all_it_missed() {
    let (server, dir) = served();
    runtime().block_on(async {
        let mut other = Window::open(server.port, None, None).await;
        worked(&mut other, "a").await;
        let mut browser = Browser::open(server.port).await;
        let token = browser.token.clone();
        browser.connect(server.port, &token).await;
        for title in ["b", "c"] {
            worked(&mut other, title).await;
        }
        browser.greet().await;
        assert_eq!(browser.kinds, ["patch"]);
        worked(&mut other, "d").await;
        browser.settle().await;
        assert_eq!(browser.session.env["all"].items().len(), 4);
        // Of the orders taken away while it was gone it keeps no lines.
        browser.connect(server.port, &token).await;
        assert_eq!(other.call("clear", Vec::new()).await, "");
        browser.greet().await;
        browser.settle().await;
        let mut fresh = Browser::open(server.port).await;
        fresh.settle().await;
        browser.settle().await;
        assert_eq!(browser.holds(), fresh.holds());
        assert!(!browser.session.env.keys().any(|name| name.contains('=')));
        // Another person's window, on the same page, holds nothing of the one before.
        let another = other.token.clone();
        browser.connect(server.port, &another).await;
        browser.greet().await;
        assert_eq!(browser.kinds, ["snap"]);
    });
    let _ = std::fs::remove_dir_all(dir);
}

// A window took what the program before sent it for what this one sends, unless the nodes of a screen changed.
#[test]
fn a_window_of_a_program_swapped_for_another_holds_what_that_one_sends() {
    let (server, dir) = served();
    runtime().block_on(async {
        let mut browser = Browser::open(server.port).await;
        let mut other = Window::open(server.port, None, None).await;
        for title in ["a", "b"] {
            worked(&mut other, title).await;
        }
        browser.settle().await;
        // The same program, and one whose effect alone differs: what it holds is good.
        for source in [SHOP.to_string(), SHOP.replace("stock[title] <- 1", "stock[title] <- 2")] {
            swapped(&server, &dir, source).await;
            browser.settle().await;
            assert!(!browser.kinds.contains(&"snap".to_string()), "{:?}", browser.kinds);
        }
        for (from, to) in [
            ("sort title", "sort title desc"),
            ("limit 100 sort", "limit 100 where title == \"a\" sort"),
            ("start = 5", "start = 7"),
            ("  allow anyone\n  id\n  title", "  allow caller == operator\n  id\n  title"),
        ] {
            swapped(&server, &dir, SHOP.replace(from, to)).await;
            browser.settle().await;
            let mut fresh = Browser::open(server.port).await;
            fresh.settle().await;
            browser.settle().await;
            assert_eq!(browser.holds(), fresh.holds(), "{to}");
        }
    });
    let _ = std::fs::remove_dir_all(dir);
}

// A tab hidden before a swap, or while its socket was closed, was there for the others again.
#[test]
fn a_hidden_tab_is_not_there_for_the_others_when_it_connects_again() {
    let (server, dir) = served();
    runtime().block_on(async {
        let mut browser = Browser::open(server.port).await;
        let mut hidden = Browser::open(server.port).await;
        let there = |browser: &Browser| browser.session.env["presence"].field("count").cloned();
        browser.settle().await;
        assert_eq!(there(&browser), Some(Value::Int(2)));
        let token = hidden.token.clone();
        hidden.connect(server.port, &token).await;
        hidden.session.visible(false);
        hidden.greet().await;
        browser.settle().await;
        assert_eq!(there(&browser), Some(Value::Int(1)));
        swapped(&server, &dir, SHOP.to_string()).await;
        hidden.settle().await;
        browser.settle().await;
        assert_eq!(there(&browser), Some(Value::Int(1)));
        hidden.session.visible(true);
        hidden.say().await;
        browser.settle().await;
        assert_eq!(there(&browser), Some(Value::Int(2)));
    });
    let _ = std::fs::remove_dir_all(dir);
}

// A window that sends before it says where it is is read once it does.
#[test]
fn what_a_window_sends_before_it_says_where_it_is_is_not_run() {
    let (server, dir) = served();
    runtime().block_on(async {
        let mut early = Window::connect(server.port, None, None).await;
        early.start("add", vec![Value::text("early")]).await;
        early.send(hello()).await;
        let screen = early.next().await.expect("its screen");
        assert_eq!(screen.field("env").and_then(|env| env.field("all")).map(|rows| rows.items().len()), Some(0));
        assert_eq!(early.call("add", vec![Value::text("then")]).await, "");
    });
    let _ = std::fs::remove_dir_all(dir);
}
