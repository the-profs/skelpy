//! SQLite in the process, as a program that holds it would: its log beside it and every commit waited for
//! (`journal_mode = wal`, `synchronous = full`), statements prepared once, and the writes that wait made in one
//! transaction.

use crate::measure::{self, AT_ONCE, Notes, Opts, PEOPLE, counted, files_holding, ms, numbers, read_twice, reading};
use rusqlite::{Connection, params};
use std::path::Path;
use std::time::Instant;

const TABLES: &str = "
create table readings (seq integer primary key, station integer not null, kind text not null, value integer not null, remark text not null);
create table notes (id integer primary key, owner integer not null, text text not null);
create index notes_owner on notes (owner);";

fn opened(dir: &Path) -> Connection {
    std::fs::create_dir_all(dir).expect("a folder");
    let db = Connection::open(dir.join("store.db")).expect("a file of SQLite");
    db.execute_batch("pragma journal_mode = wal; pragma synchronous = full;").expect("its settings");
    db.execute_batch(TABLES).expect("its tables");
    db
}

const INSERT: &str = "insert into readings (station, kind, value, remark) values (?1, ?2, ?3, ?4)";

fn insert(db: &Connection, n: u64) {
    let event = reading(n);
    db.prepare_cached(INSERT)
        .and_then(|mut insert| insert.execute(params![event.station, event.kind, event.value, event.remark]))
        .expect("a row");
}

/// Commits made durable: one at a time, each a transaction of its own, and sixteen in one transaction, as one
/// writer makes those that wait.
pub fn commits(opts: &Opts) {
    for at_once in [1, AT_ONCE] {
        let mut db = opened(&opts.work.join(format!("commits-{at_once}")));
        let mut next = 0u64;
        let (made, seconds) = counted(opts.warm, opts.seconds, || {
            let from = next;
            next += at_once as u64;
            if at_once == 1 {
                insert(&db, from);
            } else {
                let tx = db.transaction().expect("a transaction");
                (from..next).for_each(|n| insert(&tx, n));
                tx.commit().expect("a commit");
            }
            at_once as u64
        });
        measure::say(
            "sqlite",
            "commits",
            serde_json::json!({"at_once": at_once, "commits": made, "seconds": seconds, "per_second": made as f64 / seconds}),
        );
    }
}

/// A table of many events, and some of them read by their numbers.
pub fn read(opts: &Opts) {
    let dir = opts.work.join("read");
    let mut db = opened(&dir);
    let began = Instant::now();
    let mut next = 0u64;
    while next < opts.events {
        let until = (next + 10_000).min(opts.events);
        let tx = db.transaction().expect("a transaction");
        (next..until).for_each(|n| insert(&tx, n));
        tx.commit().expect("a commit");
        next = until;
    }
    let build_s = began.elapsed().as_secs_f64();
    let mut select =
        db.prepare("select station, kind, value, remark from readings where seq = ?1").expect("a statement");
    let took = read_twice(&numbers(opts.events, opts.reads), |seq| {
        let event: (i64, String, i64, String) = select
            .query_row(params![seq as i64], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
            .unwrap_or_else(|why| panic!("event {seq} reads: {why}"));
        assert!(!event.3.is_empty());
    });
    drop(select);
    measure::say(
        "sqlite",
        "read",
        serde_json::json!({
            "events": opts.events, "build_s": build_s, "reads": opts.reads, "per_second": took.per_second,
            "p50_us": took.p50_us, "p99_us": took.p99_us, "bytes": measure::bytes_under(&dir),
        }),
    );
}

/// A person erased: their rows deleted, with `secure_delete` on so that the pages they were in are written over,
/// and then the log beside the file, which still holds those pages as they were, taken away.
pub fn erase(opts: &Opts) {
    for &history in &opts.histories {
        let notes = Notes::of(history);
        let dir = opts.work.join(format!("erase-{history}"));
        let mut db = opened(&dir);
        db.execute_batch("pragma secure_delete = on;").expect("its settings");
        let tx = db.transaction().expect("a transaction");
        for n in 0..history {
            for person in 0..PEOPLE {
                tx.prepare_cached("insert into notes (owner, text) values (?1, ?2)")
                    .and_then(|mut insert| insert.execute(params![person as i64, notes.note(person, n)]))
                    .expect("a row");
            }
        }
        tx.commit().expect("a commit");
        let mark = notes.marker(0);
        let before = files_holding(&dir, mark.as_bytes());
        let began = Instant::now();
        db.execute("delete from notes where owner = ?1", params![0i64]).expect("the rows deleted");
        let erase_ms = ms(began);
        let after = files_holding(&dir, mark.as_bytes());
        let began = Instant::now();
        db.execute_batch("pragma wal_checkpoint(truncate);").expect("the log taken away");
        let purge_ms = ms(began);
        let purged = files_holding(&dir, mark.as_bytes());
        let left: i64 = db.query_row("select count(*) from notes", [], |row| row.get(0)).expect("a count");
        assert_eq!(left as u64, history * (PEOPLE as u64 - 1), "the notes of the others stay");
        measure::say(
            "sqlite",
            "erase",
            serde_json::json!({
                "history": history, "marker": mark, "erase_ms": erase_ms, "purge_ms": purge_ms, "files_before": before,
                "files_after": after, "files_after_purge": purged,
            }),
        );
    }
}
