//! What a call tells the window that made it, `tell go Detail(id)` and `search = ""`: the window is told once the call
//! commits, of what it wrote, wherever and whenever the call ran: at once, once the service it asks answered, or on the
//! node of its domain. A call that refuses tells it nothing; a window whose person may not open the screen is told so;
//! and its browser goes to a screen once, and back from it. The screen a call sends it to is sent at the end of the
//! call's turn, with what the call had the clock do at once.

mod common;
#[path = "../../../conformance/runner/src/port.rs"]
mod port;
#[allow(dead_code, reason = "each test uses a part of it")]
#[path = "../../../conformance/runner/src/service.rs"]
mod service;

use common::{Over, Window, folder, served, started, viewed};
use port::free_port;
use service::{Answer, service};
use skelpy_core::log::event::record;
use skelpy_core::value::Value;
use skelpy_runtime::cluster::{group_domain, node_of};
use skelpy_runtime::world::{Dev, Ids, World};
use skelpy_server::{Options, serve};
use std::time::Duration;

// `opened` is a value of one node of a cluster, so a window of the other has the calls that write it run there; an
// order is on the node of the window that placed it.
fn source() -> String {
    let port = service(|_| {
        std::thread::sleep(Duration::from_millis(200));
        Some(Answer::fine("paid"))
    });
    format!(
        "secret bank = http(\"http://127.0.0.1:{port}\", env(\"PATH\")) keeps nothing
record Order {{
  id: Id
  owner: Id
}}
export shared orders: List[Order] = []
shared opened = 0

effect place() -> Id {{
  allow anyone
  let id = Id.new()
  tell go Detail(id)
  orders[id] <- Order {{ id: id, owner: caller }}
  id
}}

effect open(id: Id) {{
  allow anyone
  opened <- opened + 1
  search = \"opened\"
  tell go Detail(id)
}}

effect pay(bank: secret, id: Id) {{
  allow anyone
  search = \"paying\"
  let said = bank.get(\"/pay\")
  opened <- opened + 1
  search = said
  tell go Detail(id)
}}

effect clear(refuses: Bool) {{
  allow anyone
  opened <- opened + 1
  search = \"\"
  tell focus \"search\"
  if refuses {{
    reject \"it is not cleared\"
  }}
}}

effect leave() {{
  allow anyone
  opened <- opened + 1
  tell back
}}
"
    )
}

const HOME: &str = "<skelpy setup screen home>
  local search = \"typed\"
</skelpy>

<template>
  <input aria-label=\"search\" s-model=\"search\" />
</template>
";
const DETAIL: &str = "<skelpy setup screen>
  import app { orders }
  params(id: Id)
  allow orders[id] is some(held) and held.owner == caller
</skelpy>

<template>
  <h1>{id}</h1>
</template>
";
const VIEWS: [(&str, &str); 2] = [("Home", HOME), ("Detail", DETAIL)];

// What a window is sent of a frame until it is answered and in the time a turn takes after, each said short: the screen
// whole and where its browser goes, what is set of its own, what it is told, and how its call ended.
async fn sent(window: &mut Window, frame: Value) -> Vec<String> {
    let called = frame.field("id").cloned();
    window.send(frame).await;
    let mut answered = called.is_none();
    let mut out = Vec::new();
    loop {
        let wait = Duration::from_millis(if answered { 250 } else { 20_000 });
        let Ok(frame) = tokio::time::timeout(wait, window.next()).await else { return out };
        let frame = frame.expect("a frame");
        let said = |name: &str| frame.field(name).map(Value::show).unwrap_or_default();
        answered |= called.is_some() && frame.field("id") == called.as_ref();
        out.push(match said("k").as_str() {
            "snap" => format!("{} {}", said("nav"), said("path")),
            "patch" => match frame.field("changed").and_then(|changed| changed.field("search")) {
                Some(search) => format!("search {}", search.show()),
                None => continue,
            },
            "tell" => format!("tell {} {}", said("op"), said("arg")),
            "fail" => format!("fail {}{}", said("reject"), said("failure")),
            other => other.to_string(),
        });
    }
}

async fn called(window: &mut Window, effect: &str, args: Vec<Value>) -> Vec<String> {
    let id = format!("{effect}-{:?}", std::time::Instant::now());
    let call = vec![
        ("k", Value::text("call")),
        ("name", Value::text(effect)),
        ("args", Value::List(args.into())),
        ("id", Value::text(id.as_str())),
    ];
    sent(window, record(call)).await
}

// A window of a server at a port, whatever the server: what each call tells it.
fn tells(port: u16, token: Option<&str>) {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut window = Window::open(port, token, None).await;
        // The row that lets the window in is written after the line that sends it there.
        let went = called(&mut window, "place", Vec::new()).await;
        let place = went[0].strip_prefix("push ").expect("it goes there").to_string();
        assert_eq!(went, [format!("push {place}"), "ok".into()]);
        let id = Value::Id(id_of(place.strip_prefix("/Detail/").expect("the order's page")));
        assert_eq!(called(&mut window, "leave", Vec::new()).await, ["back /", "ok"]);
        // A call that refuses changes nothing of the window either.
        assert_eq!(called(&mut window, "clear", vec![Value::Bool(true)]).await, ["fail it is not cleared"]);
        let cleared = called(&mut window, "clear", vec![Value::Bool(false)]).await;
        assert_eq!(cleared, ["search ", "ok", "tell focus search"]);
        let stays = called(&mut window, "open", vec![Value::Id([7; 16])]).await;
        assert_eq!(stays, ["search opened", "ok", "stays"]);
        // Nothing is told while the call waits for the bank, and all of it once it ends.
        let stays = called(&mut window, "pay", vec![Value::Id([7; 16])]).await;
        assert_eq!(stays, ["search paid", "ok", "stays"]);
        for effect in ["open", "pay"] {
            let went = called(&mut window, effect, vec![id.clone()]).await;
            assert_eq!(went, [format!("push {place}"), "ok".into()], "{effect}");
            assert_eq!(sent(&mut window, record(vec![("k", Value::text("back"))])).await, ["back /"], "{effect}");
        }
    });
}

fn id_of(hex: &str) -> [u8; 16] {
    std::array::from_fn(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).expect("two hex digits"))
}

#[test]
fn a_window_is_told_what_its_call_says_once_it_commits() {
    let (port, dir) = served(&source(), &VIEWS, Options::default());
    tells(port, None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_window_is_told_what_its_call_says_on_the_node_of_its_domain() {
    let source = source();
    let holder = node_of(&["a".to_string(), "b".to_string()], group_domain("opened")).to_string();
    let (a, b) = (free_port(), free_port());
    let node = |own: &str| started(viewed(&folder("tells"), &source, &VIEWS), own, (a, b), &Over::Clear, false);
    let ports = [node("a"), node("b")];
    tells(ports[usize::from(holder == "a")], None);
}

// A call that has the clock write at once, and sends its window to the screen that shows what the clock wrote.
const LATER: &str = "export shared stamped = 0

effect stamp() {
  allow caller == clock
  stamped <- stamped + 1
}

effect visit() {
  allow anyone
  after 0.ms stamp()
  tell go Stamp()
}
";
const STAMP: &str = "<skelpy setup screen>
  import app { stamped }
</skelpy>

<template>
  <h1>{stamped}</h1>
</template>
";
const LATER_VIEWS: [(&str, &str); 2] = [("Home", HOME), ("Stamp", STAMP)];

// What a window is sent of its `visit` and in the time a turn takes after the answer: each frame by its kind, a
// screen and a patch with what they say `stamped` is.
fn visited(port: u16) -> Vec<String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut window = Window::open(port, None, None).await;
        let call = vec![
            ("k", Value::text("call")),
            ("name", Value::text("visit")),
            ("args", Value::List(Vec::new().into())),
            ("id", Value::text("visit-1")),
        ];
        window.send(record(call)).await;
        let (mut answered, mut out) = (false, Vec::new());
        loop {
            let wait = Duration::from_millis(if answered { 250 } else { 20_000 });
            let Ok(frame) = tokio::time::timeout(wait, window.next()).await else { return out };
            let frame = frame.expect("a frame");
            let kind = frame.field("k").map(Value::show).unwrap_or_default();
            answered |= kind == "ok";
            let values = frame.field("changed").or_else(|| frame.field("env"));
            out.push(match values.and_then(|values| values.field("stamped")) {
                Some(stamped) => format!("{kind} {}", stamped.show()),
                None => kind,
            });
        }
    })
}

// The screen was sent as the call ended, before the clock wrote, and what the clock wrote came in a frame after it: a
// window drew a screen that lacked it, and put its focus there.
#[test]
fn a_window_a_call_moves_is_sent_its_screen_once_with_what_the_call_had_the_clock_do() {
    let (port, dir) = served(LATER, &LATER_VIEWS, Options::default());
    assert_eq!(visited(port), ["snap 1", "ok"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_window_a_call_moves_under_dev_is_sent_its_screen_once_with_what_the_call_had_the_clock_do() {
    let mut world = World::new(viewed(&folder("tells-later"), LATER, &LATER_VIEWS), Ids::Random);
    world.logs.echo = false;
    world.dev = Dev { causes: true, ..Dev::default() };
    world.start_clock(skelpy_runtime::world::serve::wall_clock);
    let opts = Options { hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() };
    let server = serve(vec![world], opts, None).expect("it listens");
    assert_eq!(visited(server.port), ["snap 1", "ok"]);
}

// Under `skelpy dev` each commit goes to the windows at once, and the screen is still sent once.
#[test]
fn a_window_under_dev_goes_to_a_screen_once() {
    let mut world = World::new(viewed(&folder("tells-dev"), &source(), &VIEWS), Ids::Random);
    world.logs.echo = false;
    world.dev = Dev { causes: true, ..Dev::default() };
    let opts = Options { hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() };
    let server = serve(vec![world], opts, None).expect("it listens");
    tells(server.port, None);
}
