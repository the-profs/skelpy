//! A disk that refuses the log while a server runs (docs/reference.md, "The log"): what it refused is answered as not
//! done and shown to nobody, the windows and the pages go on with what the log holds, and the server commits again by
//! itself once the disk takes the log; one whose log does not even read is shown to nobody until it does.

mod common;

use common::Window;
use skelpy_core::check::program::Program;
use skelpy_core::log::event::record;
use skelpy_core::value::Value;
use skelpy_runtime::disk::{Refusal, refuse};
use skelpy_runtime::log::lock::Lock;
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Open, Options, serve};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const PROGRAM: &str = "shared notes: List[Text] = []
shared beats = 0

effect say(note: Text) locks notes {
  allow anyone
  notes <- notes + [note]
}

every 1.s { beat() }

effect beat() {
  allow caller == clock
  beats <- beats + 1
}
";

// Whether the disk is full, for the thread that holds the world: what it writes is refused from when its clock is read,
// which each window that opens does.
static FULL: AtomicBool = AtomicBool::new(false);
// How many times the log is not to read, and how many times it was read again.
static UNREADABLE: AtomicUsize = AtomicUsize::new(0);
static READ: AtomicUsize = AtomicUsize::new(0);

fn wall() -> i64 {
    refuse(FULL.load(Ordering::SeqCst).then_some(Refusal::Room));
    skelpy_runtime::world::serve::wall_clock()
}

fn opened(prog: &Arc<Program>, log: &Path, lock: Option<Arc<Lock>>) -> Result<World, String> {
    let made = World::new(prog.clone(), Ids::Random);
    let mut world = match lock {
        Some(lock) => made.on_locked(log, lock),
        None => made.on_log(log, Duration::ZERO),
    }
    .map_err(|why| why.join("\n"))?;
    world.logs.echo = false;
    world.start_clock(wall);
    Ok(world)
}

fn served() -> (u16, PathBuf) {
    let dir = common::folder("full");
    let prog = common::program(&dir, PROGRAM);
    let log = dir.join("app.sky.log");
    let world = opened(&prog, &log, None).expect("a log");
    let open = Open(Arc::new({
        let log = log.clone();
        move |prog, lock| {
            READ.fetch_add(1, Ordering::SeqCst);
            assert!(lock.is_some(), "the server holds its log all along");
            if UNREADABLE.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1)).is_ok() {
                return Err("the disk does not read".into());
            }
            opened(prog, &log, lock)
        }
    }));
    let opts = Options {
        hostname: Some("127.0.0.1".into()),
        operator_token: "t".into(),
        log: Some(log.clone()),
        open: Some(open),
        ..Options::default()
    };
    let server = serve(world, opts, None).expect("it listens");
    let port = server.port;
    std::thread::spawn(move || server.wait());
    (port, log)
}

fn page(port: u16) -> u16 {
    common::request(port, "GET", "/", &[], b"").0
}

async fn full(port: u16, is: bool) {
    FULL.store(is, Ordering::SeqCst);
    let _ = Window::connect(port, None, None).await;
}

// What waits for the server, off the threads the test's windows are on.
async fn blocking<T: Send + 'static>(what: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(what).await.expect("done")
}

fn said(port: u16, note: &str) -> (u16, String) {
    let args = Value::List(vec![Value::text(note)].into());
    let asked = record(vec![("effect", Value::text("say")), ("args", args)]);
    let body = skelpy_core::value::codec::encode(&asked).expect("a value");
    let (status, _, text) = common::request(port, "POST", "/operator", &[("x-skelpy-operator", "t")], &body);
    (status, String::from_utf8_lossy(&text).into_owned())
}

// The notes the log holds, read as a server that opens it does.
fn kept(log: &Path) -> Vec<String> {
    let dir = log.parent().expect("a folder");
    let world = World::reading(&common::program(dir, PROGRAM), log).expect("it reads");
    world.read("notes").expect("the notes").items().iter().map(Value::show).collect()
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_disk_is_full_shows_what_its_log_holds_and_commits_again_once_there_is_room() {
    let (port, log) = blocking(served).await;
    let mut anna = Window::open(port, None, None).await;
    assert_eq!(anna.call("say", vec![Value::text("one")]).await, "");

    // The window is not closed: it says again where it is, and a call that was not answered is refused.
    full(port, true).await;
    let lost = anna.start("say", vec![Value::text("lost")]).await;
    loop {
        let frame = anna.next().await.expect("it stays open");
        assert_ne!(frame.field("id"), Some(&Value::text(lost.as_str())), "{frame:?}");
        if frame.field("k") == Some(&Value::text("again")) {
            break;
        }
    }
    anna.send(common::hello()).await;
    assert_eq!(anna.call("say", vec![Value::text("two")]).await, "unavailable");
    let held = log.clone();
    blocking(move || {
        assert_eq!(page(port), 200);
        let (status, answer) = said(port, "three");
        assert!(status == 200 && answer.contains("unavailable"), "{status} {answer}");
        // The jobs of the clock wait too, and the log is not read again for each.
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(READ.load(Ordering::SeqCst), 1);
        assert_eq!(kept(&held), ["one"]);
    })
    .await;

    full(port, false).await;
    let held = log.clone();
    blocking(move || {
        until("it commits again", || said(port, "four").1.contains("\"ok\":true"));
        assert_eq!(kept(&held), ["one", "four"]);
    })
    .await;
    // A log that does not read is asked again too, and nothing of the world that holds more than it is shown.
    UNREADABLE.store(1, Ordering::SeqCst);
    full(port, true).await;
    blocking(move || {
        until("a job of the clock is refused", || page(port) == 503);
        assert_eq!(said(port, "five").0, 503);
    })
    .await;
    while anna.next().await.is_some() {}
    blocking(move || until("it is read again", || page(port) == 200)).await;
    full(port, false).await;
    blocking(move || {
        until("it commits again", || said(port, "six").1.contains("\"ok\":true"));
        assert_eq!(kept(&log), ["one", "four", "six"]);
    })
    .await;
}
