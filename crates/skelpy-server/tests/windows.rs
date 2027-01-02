//! What a window may cost a server, and what it may still do once the server closed it: a window that sends without end
//! or reads nothing holds up no one and is held to what may wait for it; one whose device was signed out, or that sent
//! what no window sends, does nothing more, whatever its client does; a name of another site is no way in; and a built
//! server works its page out once, not for each window.

mod common;

use common::{Window, hello, operator, request, served, token_of};
use futures_util::{SinkExt, StreamExt};
use skelpy_core::log::event::record;
use skelpy_core::package::Tree;
use skelpy_core::value::{Rec, Value, codec};
use skelpy_server::{Files, Options};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

const NOTES: &str = "export shared count = 0
export shared last = \"\"

export effect add(text: Text) {
  allow anyone
  count <- count + 1
  last <- text
}
";
const VIEW: &str = "<skelpy setup screen home>
  import app { count, last }
</skelpy>

<template>
  <p>{count} {last}</p>
</template>
";

fn count(port: u16) -> String {
    operator(
        port,
        &record(vec![("read", Value::text("state")), ("args", Value::List(vec![Value::text("count")].into()))]),
    )
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime")
}

fn count_of(frame: &Value) -> Option<i64> {
    match frame.field("changed").or_else(|| frame.field("env"))?.field("count")? {
        Value::Int(count) => Some(*count),
        _ => None,
    }
}

// A server kept the id of every call for thirty days, as no window said which answers it had heard: its memory and
// each of its checkpoints grew with every call ever made.
#[test]
fn the_id_of_a_call_is_let_go_of_once_its_window_says_it_heard_the_answer() {
    let (port, dir) = served(NOTES, &[("Home", VIEW)], Options::default());
    let counts = |n: i64| assert!(count(port).contains(&format!("\"value\":{n}")), "{}", count(port));
    runtime().block_on(async {
        let mut window = Window::open(port, None, None).await;
        let word = || vec![Value::text("a word")];
        // Sent again, a call whose answer was not heard is answered, and not run again.
        for _ in 0..2 {
            assert_eq!(window.call_as("add", word(), "w-1", &[]).await, "");
        }
        counts(1);
        // Once the window says it heard it, by itself or with another call, the id is of no call the server holds:
        // sent again, which no window does, it is a new one.
        window.heard(&["w-1", "never"]).await;
        assert_eq!(window.call_as("add", word(), "w-1", &[]).await, "");
        counts(2);
        assert_eq!(window.call_as("add", word(), "w-2", &["w-1"]).await, "");
        assert_eq!(window.call_as("add", word(), "w-2", &[]).await, "");
        counts(3);
        assert_eq!(window.call_as("add", word(), "w-1", &[]).await, "");
        counts(4);
        // What says it heard an answer in the message of the call itself has not, and is answered as before.
        assert_eq!(window.call_as("add", word(), "w-3", &["w-3"]).await, "");
        assert_eq!(window.call_as("add", word(), "w-3", &[]).await, "");
        counts(5);
    });
    let _ = std::fs::remove_dir_all(dir);
}

// Every patch waited in the server's memory for a window that read none of them.
#[test]
fn a_window_that_does_not_read_is_kept_no_more_than_a_bound_and_is_sent_its_screen_whole_once_it_reads() {
    let (port, dir) = served(NOTES, &[("Home", VIEW)], Options::default());
    let calls = 1000;
    let text = "x".repeat(50_000);
    runtime().block_on(async {
        let mut idle = Window::open(port, None, Some(64 << 10)).await;
        // Four people, each of whom may send so much in an hour.
        for _ in 0..4 {
            let mut busy = Window::open(port, None, None).await;
            for n in 0..calls / 4 {
                assert_eq!(busy.call("add", vec![Value::text(format!("{n}{text}"))]).await, "");
            }
        }
        // It reads at last: far less than was made for it, and its screen as it is now.
        let (mut read, mut whole, mut seen) = (0, false, 0);
        while seen < calls {
            let frame = idle.next().await.expect("the window is still open");
            read += codec::size(&frame).expect("its size");
            whole |= frame.field("k") == Some(&Value::text("snap"));
            seen = count_of(&frame).unwrap_or(seen);
        }
        let made = text.len() * usize::try_from(calls).expect("a count");
        assert!(whole, "what it was not sent is made good by its screen whole");
        assert!(read < made / 2, "{read} bytes of {made} waited for it");
        // And it is a window as any other again.
        assert_eq!(idle.call("add", vec![Value::text("after")]).await, "");
    });
    let _ = std::fs::remove_dir_all(dir);
}

// The jobs of one window were run without end before the turn wrote, sent, or answered anything.
#[test]
fn a_window_that_sends_without_end_holds_up_no_one() {
    let (port, dir) = served(NOTES, &[("Home", VIEW)], Options::default());
    runtime().block_on(async {
        let flood = Window::open(port, None, None).await;
        let mut other = Window::open(port, None, None).await;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        let flooding = tokio::spawn(async move {
            let (mut sink, mut stream) = flood.into_socket().split();
            let reading = tokio::spawn(async move { while let Some(Ok(_)) = stream.next().await {} });
            let bytes = codec::encode(&hello()).expect("a frame");
            while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
                if sink.send(Message::Binary(bytes.clone().into())).await.is_err() {
                    break;
                }
            }
            reading.abort();
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut slowest = Duration::ZERO;
        for _ in 0..20 {
            let began = Instant::now();
            assert_eq!(other.call("add", vec![Value::text("one")]).await, "");
            slowest = slowest.max(began.elapsed());
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        flooding.await.expect("the flood");
        assert!(slowest < Duration::from_secs(2), "a call of another window took {slowest:?}");
    });
    let _ = std::fs::remove_dir_all(dir);
}

// The socket is cut a moment after the server closed it, though its client did not close.
async fn is_cut(window: &mut Window) {
    let began = Instant::now();
    while window.next().await.is_some() {}
    let mut buffer = [0u8; 1024];
    loop {
        let read = tokio::io::AsyncReadExt::read(window.socket().get_mut(), &mut buffer);
        match tokio::time::timeout(Duration::from_secs(10), read).await.expect("the connection is cut") {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    assert!(began.elapsed() < Duration::from_secs(10));
}

// The server asked the window to close, and went on running what it sent until it did.
#[test]
fn a_device_signed_out_does_nothing_more_whatever_its_client_does() {
    let (port, dir) = served(NOTES, &[("Home", VIEW)], Options::default());
    let origin = format!("http://127.0.0.1:{port}");
    runtime().block_on(async {
        let mut mine = Window::open(port, None, None).await;
        assert_eq!(mine.call("add", vec![Value::text("mine")]).await, "");
        let cookie = format!("skelpy={}", mine.token);
        let own = [("origin", origin.as_str()), ("cookie", cookie.as_str())];
        let (_, _, said) = request(port, "POST", "/account/link", &own, b"");
        let said = String::from_utf8(said).expect("text");
        let code = said.split('"').nth(3).expect("a code");
        let (status, head, _) =
            request(port, "POST", "/account/join", &own[..1], format!("{{\"code\":\"{code}\"}}").as_bytes());
        assert_eq!(status, 200);
        let token = token_of(&head).expect("the other device's token");
        let mut other = Window::open(port, Some(&token), None).await;
        assert_eq!(other.call("add", vec![Value::text("other")]).await, "");
        let (status, _, said) = request(port, "POST", "/account/others", &own, b"{}");
        assert_eq!((status, String::from_utf8_lossy(&said).as_ref()), (200, "{\"gone\":1}"));
        // Its client goes on as if it had not heard.
        let bytes = codec::encode(&record(vec![
            ("k", Value::text("call")),
            ("name", Value::text("add")),
            ("args", Value::List(vec![Value::text("signed out")].into())),
            ("id", Value::text("late")),
        ]))
        .expect("a frame");
        for _ in 0..5 {
            let _ = other.socket().send(Message::Binary(bytes.clone().into())).await;
        }
        is_cut(&mut other).await;
        assert!(count(port).contains("\"value\":2"), "{}", count(port));
        assert_eq!(mine.call("add", vec![Value::text("mine")]).await, "", "the device that asked goes on");
    });
    let _ = std::fs::remove_dir_all(dir);
}

// The windows of everyone were sent a frame at each commit: which effect made it, how large it was, and what it changed.
#[test]
fn a_window_is_sent_nothing_of_a_change_it_is_not_shown() {
    let source = "record Note {
  id: Id
  owner: Id
  text: Text
}
view Line(Note) {
  allow anyone
  id
  text
}
shared notes: List[Note] = []
export flow mine(notes) as Line limit 10 where owner == caller
export effect write(text: Text) {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, owner: caller, text: text }
}
";
    let view = "<skelpy setup screen home>\n  import app { mine }\n</skelpy>\n\n<template>\n  <p s-for=\"note in mine key note.id\">{note.text}</p>\n</template>\n";
    let (port, dir) = served(source, &[("Home", view)], Options::default());
    runtime().block_on(async {
        let (mut mine, mut theirs) = (Window::open(port, None, None).await, Window::open(port, None, None).await);
        for _ in 0..3 {
            assert_eq!(theirs.call("write", vec![Value::text("theirs")]).await, "");
        }
        // The first frame it is sent is of its own note, whichever commit that was.
        mine.start("write", vec![Value::text("mine")]).await;
        let told = mine.next().await.expect("a frame");
        assert_eq!((told.field("k"), told.field("seq")), (Some(&Value::text("patch")), Some(&Value::Int(4))));
        assert!(told.field("effects").is_none() && told.field("bytes").is_none(), "{told:?}");
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_window_that_sent_what_no_window_sends_does_nothing_more() {
    let (port, dir) = served(NOTES, &[("Home", VIEW)], Options::default());
    runtime().block_on(async {
        let mut window = Window::open(port, None, None).await;
        window.socket().send(Message::Binary(vec![0xff, 0xff].into())).await.expect("sent");
        window.start("add", vec![Value::text("after")]).await;
        is_cut(&mut window).await;
    });
    assert!(count(port).contains("\"value\":0"), "{}", count(port));
    let _ = std::fs::remove_dir_all(dir);
}

// Each screen the window asked for with other arguments than it takes stopped the server, when there were too few, or
// was opened with what it does not take.
#[test]
fn a_window_that_asks_for_a_screen_with_what_it_does_not_take_stays_and_its_server_goes_on() {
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
    let (port, dir) = served("shared n = 0\n", &[("Home", home), ("Room", room)], Options::default());
    runtime().block_on(async {
        let mut window = Window::open(port, None, None).await;
        let go = |args: Vec<Value>| {
            record(vec![("k", Value::text("go")), ("name", Value::text("Room")), ("args", Value::List(args.into()))])
        };
        let title = || Value::text("Attic");
        for wrong in [
            vec![],
            vec![title()],
            vec![title(), Value::Int(3), Value::Int(3)],
            vec![Value::Int(3), title()],
            vec![Value::None, Value::Int(3)],
            vec![Value::Forgotten, Value::Int(3)],
        ] {
            let said = format!("{wrong:?}");
            window.send(go(wrong)).await;
            // Nothing of its page changed, and it stays where it is.
            let patch = window.next().await.expect(&said);
            assert_eq!(patch.field("k"), Some(&Value::text("patch")), "{said}");
            assert_eq!(patch.field("screen"), Some(&Value::text("Home")), "{said}");
            let told = window.next().await.expect(&said);
            assert_eq!(told.field("k"), Some(&Value::text("stays")), "{said}");
        }
        window.send(go(vec![title(), Value::Int(3)])).await;
        let opened = window.next().await.expect("the screen");
        assert_eq!(opened.field("path"), Some(&Value::text("/Room/Attic/3")));
    });
    let _ = std::fs::remove_dir_all(dir);
}

// A value a window keeps is one the server reads too: a record it sets is the program's own by then, whatever the window
// said of it, and so is the row that is the same, and one it says in its `hello` as it connects again.
#[test]
fn a_record_a_window_sets_is_the_one_the_program_makes() {
    let source = "export record Crate {
  size: Int
  weight: Int
}
migrate Crate 1 -> 2 (size: Int) { weight: 0 }
record Place {
  id: Id
  holds: Crate
}
view Shown(Place) {
  allow anyone
  holds
}
shared places: List[Place] = []
export flow that_hold(places, wanted: Crate) as Shown limit 10 where holds == wanted
effect fill() {
  allow anyone
  let id = Id.new()
  places[id] <- Place { id: id, holds: Crate { size: 1, weight: 5 } }
}
";
    let view = "<skelpy setup screen home>
  import app { Crate, that_hold }
  local wanted = Crate { size: 0, weight: 0 }
</skelpy>

<template>
  <p s-for=\"place in that_hold(wanted)\">{place.holds.weight}</p>
</template>
";
    let (port, dir) = served(source, &[("Home", view)], Options::default());
    // The crate the place holds, as a window sends it: its fields in another order, saying this of its record.
    let sent = |says: Option<i64>| {
        let fields = vec![("weight".into(), Value::Int(5)), ("size".into(), Value::Int(1))];
        Value::Rec(Rec::new(fields, says.map(|version| ("Crate".into(), version))))
    };
    // How many rows a frame says: all of them, or those that came.
    let rows = |frame: &Value, holder: &str| {
        let rows = frame.field(holder)?.field("that_hold")?;
        Some(rows.field("upsert").unwrap_or(rows).items().len())
    };
    runtime().block_on(async {
        let mut window = Window::open(port, None, None).await;
        assert_eq!(window.call("fill", Vec::new()).await, "");
        for says in [Some(1), None, Some(2), Some(9)] {
            let mut window = Window::open(port, None, None).await;
            let assign = vec![
                ("k", Value::text("assign")),
                ("at", Value::text("/")),
                ("name", Value::text("wanted")),
                ("value", sent(says)),
            ];
            window.send(record(assign)).await;
            let patch = window.next().await.expect("a patch");
            assert_eq!(rows(&patch, "changed"), Some(1), "set saying {says:?}: {patch:?}");
            let kept = record(vec![("wanted", sent(says))]);
            let again =
                vec![("k", Value::text("hello")), ("seq", Value::Int(0)), ("path", Value::text("/")), ("kept", kept)];
            let mut window = Window::connect(port, None, None).await;
            window.send(record(again)).await;
            let snap = window.next().await.expect("its screen");
            assert_eq!(rows(&snap, "env"), Some(1), "kept saying {says:?}: {snap:?}");
        }
    });
    let _ = std::fs::remove_dir_all(dir);
}

// A page of any site whose name was given this machine's address asked `skelpy dev` as its own page does, its origin
// and the host it asked being the same name.
#[test]
fn a_name_of_another_site_that_leads_to_this_machine_is_no_way_in() {
    let (port, dir) = served(NOTES, &[("Home", VIEW)], Options::default());
    let asked = |port: u16, host: &str| request(port, "GET", "/", &[("host", host)], b"").0;
    assert_eq!(asked(port, &format!("evil.example:{port}")), 403);
    assert_eq!(asked(port, &format!("localhost:{port}")), 200);
    // A built server is reached by the name its owner gives it, and a proxy that is trusted says which it takes.
    let (built, other) = served(NOTES, &[("Home", VIEW)], Options { embedded: true, ..Options::default() });
    assert_eq!(asked(built, "app.example"), 200);
    let (behind, third) = served(NOTES, &[("Home", VIEW)], Options { trust_proxy: true, ..Options::default() });
    assert_eq!(asked(behind, "app.example"), 200);
    for dir in [dir, other, third] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

// The files of a program, which count how often its stylesheet is read.
struct Counted(AtomicUsize);

impl Tree for Counted {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        Ok((path == "app.css").then(|| {
            self.0.fetch_add(1, Ordering::Relaxed);
            "body { color: teal }".to_string()
        }))
    }

    fn list(&self, _: &str) -> Vec<String> {
        Vec::new()
    }

    fn bytes(&self, _: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }

    fn at(&self, _: &str) -> Option<Box<dyn Tree>> {
        None
    }
}

// A built server read its stylesheet, wrote its page, and hashed both with its runtime for every window that opened and
// every page it was asked for, though it carries its files and they are what they were.
#[test]
fn a_built_server_works_its_page_out_once_and_dev_reads_it_as_it_is_now() {
    for built in [true, false] {
        let files = Arc::new(Counted(AtomicUsize::new(0)));
        let opts = Options { embedded: built, files: Files(files.clone()), ..Options::default() };
        let (port, dir) = served(NOTES, &[("Home", VIEW)], opts);
        let host = format!("localhost:{port}");
        let asked = |path: &str| request(port, "GET", path, &[("host", &host)], b"");
        let first = asked("/");
        runtime().block_on(async {
            for _ in 0..3 {
                Window::open(port, None, None).await;
            }
        });
        let (again, sheet) = (asked("/"), asked("/app.css"));
        assert_eq!((first.0, sheet.0, String::from_utf8_lossy(&sheet.2).as_ref()), (200, 200, "body { color: teal }"));
        assert!(String::from_utf8_lossy(&first.2).contains("href=\"/app.css\""), "the page loads the stylesheet");
        assert_eq!(first.2, again.2);
        // Two pages, three windows, and the stylesheet.
        assert_eq!(files.0.load(Ordering::Relaxed), if built { 1 } else { 6 });
        let _ = std::fs::remove_dir_all(dir);
    }
}

// A body too large was read as one that held no code, and answered so.
#[test]
fn a_post_too_large_is_said_to_be() {
    let (port, dir) = served(NOTES, &[("Home", VIEW)], Options::default());
    let origin = format!("http://127.0.0.1:{port}");
    let (status, _, _) = request(port, "POST", "/account/join", &[("origin", &origin)], &vec![b' '; 5000]);
    assert_eq!(status, 413);
    let _ = std::fs::remove_dir_all(dir);
}
