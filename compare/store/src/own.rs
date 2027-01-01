//! The store of Skelpy, asked as a server asks it: a program whose effects write, the commits of a turn held and
//! written together with one wait for the disk, and the log read by the numbers of its events.

use crate::measure::{self, AT_ONCE, Notes, Opts, PEOPLE, counted, files_holding, ms, numbers, read_twice, reading};
use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::log::store::{Reading, Store};
use skelpy_runtime::world::{Ids, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const SOURCE: &str = include_str!("../store.sky");

// The program, read as a server reads one.
fn program(work: &Path) -> Arc<Program> {
    let dir = work.join("program");
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("a file");
    std::fs::write(dir.join("app.sky"), SOURCE).expect("a file");
    let source = skelpy_core::syntax::lexer::read_source(SOURCE);
    let tree = skelpy_runtime::disk::DiskTree::new(PathBuf::from(&dir));
    let read = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false);
    Arc::new(read.0.unwrap_or_else(|err| panic!("the program compiles: {err:?}")))
}

// A world on a log of its own, as a server holds one: the slow work of the log on threads of its own, room made
// ahead, and the commits of a turn held until they are written together.
fn world(prog: &Arc<Program>, log: &Path) -> World {
    let mut world = World::open(prog, log, Ids::Random).unwrap_or_else(|why| panic!("the log opens: {why:?}"));
    world.logs.echo = false;
    world.log_off_world();
    world.hold_commits();
    world
}

// A turn: its calls, and then the one write that makes them durable, before which a server answers none.
fn turn(world: &mut World, calls: impl Iterator<Item = (&'static str, String, Vec<Value>)>) -> u64 {
    let mut made = 0;
    for (effect, who, args) in calls {
        let outcome = world.call(effect, &who, args, None);
        assert!(outcome.ok(), "{effect} as {who}: {outcome:?}");
        made += 1;
    }
    world.write_held().expect("the turn is written");
    made
}

fn read_station(n: u64) -> (&'static str, String, Vec<Value>) {
    let event = reading(n);
    let args = vec![
        Value::Int(event.station),
        Value::text(event.kind),
        Value::Int(event.value),
        Value::text(event.remark.as_str()),
    ];
    // A thousand devices send them, so none sends more than a person may in an hour.
    ("read_station", format!("device{}", n % 1000), args)
}

// What a log holds, without the room a server makes ahead of its writes, the file `ahead` and what of the file of
// the last segment is past its frames: the bytes of its events, and those of all of it, with what finds an event,
// the two checkpoints of the state, and the keys.
fn held(log: &Path, written: u64) -> (u64, u64) {
    let (mut events, mut room) = (0, 0);
    let mut last: Option<(PathBuf, u64)> = None;
    for part in ["segments", "archive"] {
        let Ok(entries) = std::fs::read_dir(log.join(part)) else { continue };
        for entry in entries.flatten() {
            let (path, bytes) = (entry.path(), entry.metadata().map_or(0, |meta| meta.len()));
            if path.file_name().is_some_and(|name| name == "ahead") {
                room += bytes;
            } else if path.extension().is_some_and(|kind| kind == "seg") {
                events += bytes;
                if part == "segments" && last.as_ref().is_none_or(|(held, _)| path > *held) {
                    last = Some((path, bytes));
                }
            }
        }
    }
    let spare = last.map_or(0, |(_, bytes)| bytes.saturating_sub(written));
    (events - spare, measure::bytes_under(log) - room - spare)
}

/// Commits made durable: one at a time, and as many at once as a server's turn would hold.
pub fn commits(opts: &Opts) {
    for at_once in [1, AT_ONCE] {
        let work = opts.work.join(format!("commits-{at_once}"));
        let prog = program(&work);
        let mut world = world(&prog, &work.join("app.sky.log"));
        let mut next = 0u64;
        let (made, seconds) = counted(opts.warm, opts.seconds, || {
            let from = next;
            next += at_once as u64;
            turn(&mut world, (from..next).map(read_station))
        });
        measure::say(
            "skelpy",
            "commits",
            serde_json::json!({"at_once": at_once, "commits": made, "seconds": seconds, "per_second": made as f64 / seconds}),
        );
    }
}

/// A log of many events, and some of them read by their numbers.
pub fn read(opts: &Opts) {
    let work = opts.work.join("read");
    let prog = program(&work);
    let log = work.join("app.sky.log");
    let began = Instant::now();
    {
        let mut world = world(&prog, &log);
        let mut next = 0u64;
        while next < opts.events {
            let until = (next + 64).min(opts.events);
            turn(&mut world, (next..until).map(read_station));
            next = until;
        }
    }
    let build_s = began.elapsed().as_secs_f64();
    // Opened as the server whose log it is opens it, which is what reads an old event to answer a call again.
    let (store, opened) =
        Store::open(&log, Reading::FromCheckpoint).unwrap_or_else(|why| panic!("the log reads: {why}"));
    assert!(opened.last_seq() as u64 >= opts.events, "the log holds {} events", opened.last_seq());
    let took = read_twice(&numbers(opts.events, opts.reads), |seq| {
        let event = store.event(seq).unwrap_or_else(|why| panic!("event {seq} reads: {why}"));
        assert!(event.is_some(), "event {seq} is in the log");
    });
    let (events, all) = held(&log, store.written());
    measure::say(
        "skelpy",
        "read",
        serde_json::json!({
            "events": opts.events, "build_s": build_s, "reads": opts.reads, "per_second": took.per_second,
            "p50_us": took.p50_us, "p99_us": took.p99_us, "bytes": all, "bytes_events": events,
        }),
    );
}

/// A person erased, after they wrote as many notes as each history says, beside others who wrote as many.
pub fn erase(opts: &Opts) {
    for &history in &opts.histories {
        let notes = Notes::of(history);
        let work = opts.work.join(format!("erase-{history}"));
        let prog = program(&work);
        let log = work.join("app.sky.log");
        let mut world = world(&prog, &log);
        // Eight notes of each person a turn, so the log is made in a time that can be waited for.
        let mut next = 0u64;
        while next < history {
            let until = (next + 8).min(history);
            let written = (next..until).flat_map(|n| (0..PEOPLE).map(move |person| (person, n)));
            turn(
                &mut world,
                written.map(|(person, n)| {
                    ("write", format!("person{person}"), vec![Value::text(notes.note(person, n).as_str())])
                }),
            );
            next = until;
        }
        let mark = notes.marker(0);
        let before = files_holding(&log, mark.as_bytes());
        let began = Instant::now();
        turn(&mut world, std::iter::once(("forget_me", "person0".to_string(), Vec::new())));
        let erase_ms = ms(began);
        let after = files_holding(&log, mark.as_bytes());
        // What a server that starts again reads of the log: nothing of the person's, and all of the others'.
        drop(world);
        let again = World::open(&prog, &log, Ids::Random).unwrap_or_else(|why| panic!("the log opens again: {why:?}"));
        let kept = format!("{:?}", again.read("notes").expect("the notes"));
        assert!(!kept.contains(&mark), "the log gives back a note of the person erased");
        assert!(kept.contains(&notes.marker(1)), "the log gives back no note of another person");
        measure::say(
            "skelpy",
            "erase",
            serde_json::json!({
                "history": history, "marker": mark, "erase_ms": erase_ms, "purge_ms": null, "files_before": before,
                "files_after": after, "files_after_purge": after,
            }),
        );
    }
}
