//! PostgreSQL over its socket, as a program that uses it would: statements prepared once, each commit waited for
//! (`synchronous_commit` on, as it is installed), and a connection for each writer when several write at once.

use crate::measure::{self, AT_ONCE, Notes, Opts, PEOPLE, files_holding, ms, numbers, read_twice, reading};
use postgres::{Client, NoTls};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const TABLES: &str = "
drop table if exists readings, notes;
create table readings (seq bigserial primary key, station bigint not null, kind text not null, value bigint not null, remark text not null);
create table notes (id bigserial primary key, owner bigint not null, text text not null);
create index notes_owner on notes (owner);";

fn connected(opts: &Opts) -> Client {
    Client::connect(&opts.postgres, NoTls).unwrap_or_else(|why| panic!("PostgreSQL at {}: {why}", opts.postgres))
}

const INSERT: &str = "insert into readings (station, kind, value, remark) values ($1, $2, $3, $4)";

// Rows inserted one commit each, by one connection, until it is told to stop: how many while they were counted.
fn writer(opts: &Opts, from: u64, counting: &AtomicBool, stop: &AtomicBool, made: &AtomicU64) {
    let mut db = connected(opts);
    let insert = db.prepare(INSERT).expect("a statement");
    let mut n = from;
    while !stop.load(Ordering::Relaxed) {
        let event = reading(n);
        db.execute(&insert, &[&event.station, &event.kind, &event.value, &event.remark]).expect("a row");
        if counting.load(Ordering::Relaxed) {
            made.fetch_add(1, Ordering::Relaxed);
        }
        n += 1;
    }
}

/// Commits made durable: one connection that commits each row, and sixteen that do so at once.
pub fn commits(opts: &Opts) {
    for at_once in [1, AT_ONCE] {
        connected(opts).batch_execute(TABLES).expect("its tables");
        let (counting, stop, made) =
            (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let seconds = std::thread::scope(|scope| {
            for writer_at in 0..at_once {
                let (counting, stop, made) = (counting.clone(), stop.clone(), made.clone());
                scope.spawn(move || writer(opts, writer_at as u64 * 10_000_000, &counting, &stop, &made));
            }
            std::thread::sleep(Duration::from_secs_f64(opts.warm));
            let began = Instant::now();
            counting.store(true, Ordering::Relaxed);
            std::thread::sleep(Duration::from_secs_f64(opts.seconds));
            counting.store(false, Ordering::Relaxed);
            let seconds = began.elapsed().as_secs_f64();
            stop.store(true, Ordering::Relaxed);
            seconds
        });
        let made = made.load(Ordering::Relaxed);
        measure::say(
            "postgres",
            "commits",
            serde_json::json!({"at_once": at_once, "commits": made, "seconds": seconds, "per_second": made as f64 / seconds}),
        );
    }
}

/// A table of many events, and some of them read by their numbers.
pub fn read(opts: &Opts) {
    let mut db = connected(opts);
    db.batch_execute(TABLES).expect("its tables");
    let began = Instant::now();
    let mut copy = db.copy_in("copy readings (station, kind, value, remark) from stdin").expect("a copy");
    for n in 0..opts.events {
        let event = reading(n);
        writeln!(copy, "{}\t{}\t{}\t{}", event.station, event.kind, event.value, event.remark).expect("a row");
    }
    copy.finish().expect("the copy ends");
    let build_s = began.elapsed().as_secs_f64();
    let select = db.prepare("select station, kind, value, remark from readings where seq = $1").expect("a statement");
    let took = read_twice(&numbers(opts.events, opts.reads), |seq| {
        let row = db.query_one(&select, &[&(seq as i64)]).unwrap_or_else(|why| panic!("event {seq} reads: {why}"));
        let event: (i64, String, i64, String) = (row.get(0), row.get(1), row.get(2), row.get(3));
        assert!(!event.3.is_empty());
    });
    let bytes: i64 = db.query_one("select pg_total_relation_size('readings')", &[]).expect("a size").get(0);
    measure::say(
        "postgres",
        "read",
        serde_json::json!({
            "events": opts.events, "build_s": build_s, "reads": opts.reads, "per_second": took.per_second,
            "p50_us": took.p50_us, "p99_us": took.p99_us, "bytes": bytes,
        }),
    );
}

/// A person erased: their rows deleted, and then the table vacuumed and the log of the database brought to a
/// checkpoint, which is what an operator can ask of it short of writing the table again.
pub fn erase(opts: &Opts) {
    for &history in &opts.histories {
        let notes = Notes::of(history);
        let mut db = connected(opts);
        db.batch_execute(TABLES).expect("its tables");
        let mut copy = db.copy_in("copy notes (owner, text) from stdin").expect("a copy");
        for n in 0..history {
            for person in 0..PEOPLE {
                writeln!(copy, "{person}\t{}", notes.note(person, n)).expect("a row");
            }
        }
        copy.finish().expect("the copy ends");
        db.batch_execute("checkpoint").expect("a checkpoint");
        let mark = notes.marker(0);
        let scan = |what: &str| {
            let found = opts.postgres_data.as_deref().and_then(|dir| files_holding(dir, mark.as_bytes()));
            if found.is_none() {
                eprintln!("postgres: its files could not be read {what}, so what they hold is not said");
            }
            found
        };
        let before = scan("before the erasure");
        let began = Instant::now();
        db.execute("delete from notes where owner = $1", &[&0i64]).expect("the rows deleted");
        let erase_ms = ms(began);
        let after = scan("after the erasure");
        let began = Instant::now();
        // Each alone: a vacuum does not run with another statement, which would make the two one transaction.
        db.batch_execute("vacuum notes").expect("a vacuum");
        db.batch_execute("checkpoint").expect("a checkpoint");
        let purge_ms = ms(began);
        let purged = scan("after the vacuum");
        let left: i64 = db.query_one("select count(*) from notes", &[]).expect("a count").get(0);
        assert_eq!(left as u64, history * (PEOPLE as u64 - 1), "the notes of the others stay");
        measure::say(
            "postgres",
            "erase",
            serde_json::json!({
                "history": history, "marker": mark, "erase_ms": erase_ms, "purge_ms": purge_ms, "files_before": before,
                "files_after": after, "files_after_purge": purged,
            }),
        );
    }
}
