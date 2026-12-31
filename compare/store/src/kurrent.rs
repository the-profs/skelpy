//! KurrentDB, which was EventStoreDB, over gRPC with its own client, as a program that uses it would: a stream for
//! each station and for each person, each append answered once the node has it on its disk, and a stream of a person
//! deleted for good and the database scavenged.

use crate::measure::{self, AT_ONCE, Notes, Opts, PEOPLE, files_holding, ms, numbers, reading, timed};
use kurrentdb::{Client, EventData, ReadStreamOptions, StreamPosition};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

fn connected(opts: &Opts) -> Client {
    let settings =
        opts.kurrent.parse().unwrap_or_else(|why| panic!("{} is no address of KurrentDB: {why}", opts.kurrent));
    Client::new(settings).expect("a client of KurrentDB")
}

fn event(n: u64) -> EventData {
    EventData::json("reading", &reading(n).json()).expect("an event")
}

// Events appended one at a time, each waited for, until told to stop: how many while they were counted.
async fn writer(
    client: Client,
    run: String,
    from: u64,
    counting: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    made: Arc<AtomicU64>,
) {
    let mut n = from;
    while !stop.load(Ordering::Relaxed) {
        let stream = format!("{run}-station-{}", n % 1000);
        client.append_to_stream(stream, &Default::default(), event(n)).await.expect("an append");
        if counting.load(Ordering::Relaxed) {
            made.fetch_add(1, Ordering::Relaxed);
        }
        n += 1;
    }
}

/// Commits made durable: one writer that waits for each append, and sixteen that do so at once.
pub async fn commits(opts: &Opts) {
    let client = connected(opts);
    for at_once in [1, AT_ONCE] {
        let (counting, stop, made) =
            (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let run = format!("commits{at_once}-{}", std::process::id());
        let writers: Vec<_> = (0..at_once)
            .map(|at| {
                tokio::spawn(writer(
                    client.clone(),
                    run.clone(),
                    at as u64 * 10_000_000,
                    counting.clone(),
                    stop.clone(),
                    made.clone(),
                ))
            })
            .collect();
        tokio::time::sleep(Duration::from_secs_f64(opts.warm)).await;
        let began = Instant::now();
        counting.store(true, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_secs_f64(opts.seconds)).await;
        counting.store(false, Ordering::Relaxed);
        let seconds = began.elapsed().as_secs_f64();
        stop.store(true, Ordering::Relaxed);
        for writer in writers {
            writer.await.expect("a writer");
        }
        let made = made.load(Ordering::Relaxed);
        measure::say(
            "kurrent",
            "commits",
            serde_json::json!({"at_once": at_once, "commits": made, "seconds": seconds, "per_second": made as f64 / seconds}),
        );
    }
}

/// A stream of many events, and some of them read by their numbers.
pub async fn read(opts: &Opts) {
    let client = connected(opts);
    let stream = format!("readings-{}", std::process::id());
    let began = Instant::now();
    let mut next = 0u64;
    while next < opts.events {
        let until = (next + 1000).min(opts.events);
        let events: Vec<EventData> = (next..until).map(event).collect();
        client.append_to_stream(stream.as_str(), &Default::default(), events).await.expect("an append");
        next = until;
    }
    let build_s = began.elapsed().as_secs_f64();
    // Each event is read twice and the second time counted, as `measure::read_twice` does for the stores that are
    // asked without waiting.
    let numbers = numbers(opts.events, opts.reads);
    let mut each = Vec::with_capacity(numbers.len());
    for counted in [false, true] {
        for &seq in &numbers {
            // The first event of a stream is its number 0.
            let options = ReadStreamOptions::default().position(StreamPosition::Position(seq - 1)).max_count(1);
            let began = Instant::now();
            let mut reading = client.read_stream(stream.as_str(), &options).await.expect("a read");
            let found =
                reading.next().await.unwrap_or_else(|why| panic!("event {seq} reads: {why}")).expect("the event");
            let event: serde_json::Value = found.get_original_event().as_json().expect("its JSON");
            if counted {
                each.push(began.elapsed());
            }
            assert!(event["remark"].is_string());
        }
    }
    let took = timed(each);
    let bytes = opts.kurrent_data.as_deref().map(measure::bytes_under);
    measure::say(
        "kurrent",
        "read",
        serde_json::json!({
            "events": opts.events, "build_s": build_s, "reads": opts.reads, "per_second": took.per_second,
            "p50_us": took.p50_us, "p99_us": took.p99_us, "bytes": bytes,
        }),
    );
}

// What the node answers on its HTTP interface, asked with curl, which is told not to go through a proxy.
fn asked(opts: &Opts, method: &str, path: &str) -> String {
    let address = opts.kurrent.split("//").nth(1).and_then(|rest| rest.split('?').next()).expect("an address");
    let answer = std::process::Command::new("curl")
        .args(["-sS", "-X", method, "-d", "", "--noproxy", "127.0.0.1,localhost"])
        .arg(format!("http://{address}{path}"))
        .output()
        .expect("curl");
    String::from_utf8_lossy(&answer.stdout).into_owned()
}

// The node asked to scavenge, and waited for until it says that scavenge ended: it is asked every 20 milliseconds,
// so that is how closely the time of a scavenge is known.
async fn scavenged(opts: &Opts) {
    let begun = asked(opts, "POST", "/admin/scavenge");
    let id = begun
        .trim()
        .strip_prefix("ScavengeId: ")
        .unwrap_or_else(|| panic!("the node takes no scavenge: {begun}"))
        .to_string();
    let began = Instant::now();
    loop {
        let last = asked(opts, "GET", "/admin/scavenge/last");
        if last.contains(&id) && last.contains("ScavengeResult:") && !last.contains("ScavengeResult: InProgress") {
            assert!(last.contains("ScavengeResult: Success"), "the scavenge ends well: {last}");
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(900), "the scavenge does not end");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A person erased: their stream deleted for good, and then the database scavenged, which is what takes the events
/// of a deleted stream out of the files that are full.
pub async fn erase(opts: &Opts) {
    let client = connected(opts);
    for &history in &opts.histories {
        let notes = Notes::of(history);
        let run = format!("notes{history}-{}", std::process::id());
        for person in 0..PEOPLE {
            let stream = format!("{run}-person-{person}");
            let mut next = 0u64;
            while next < history {
                let until = (next + 1000).min(history);
                let events: Vec<EventData> = (next..until)
                    .map(|n| {
                        EventData::json("note", &serde_json::json!({"text": notes.note(person, n)})).expect("an event")
                    })
                    .collect();
                client.append_to_stream(stream.as_str(), &Default::default(), events).await.expect("an append");
                next = until;
            }
        }
        let mark = notes.marker(0);
        let scan = || opts.kurrent_data.as_deref().and_then(|dir| files_holding(dir, mark.as_bytes()));
        let before = scan();
        let began = Instant::now();
        client.tombstone_stream(format!("{run}-person-0"), &Default::default()).await.expect("the stream deleted");
        let erase_ms = ms(began);
        let after = scan();
        let began = Instant::now();
        scavenged(opts).await;
        let purge_ms = ms(began);
        let purged = scan();
        let options = ReadStreamOptions::default().max_count(1);
        let other = client.read_stream(format!("{run}-person-1"), &options).await.expect("a read").next().await;
        assert!(matches!(other, Ok(Some(_))), "the notes of the others stay");
        measure::say(
            "kurrent",
            "erase",
            serde_json::json!({
                "history": history, "marker": mark, "erase_ms": erase_ms, "purge_ms": purge_ms, "files_before": before,
                "files_after": after, "files_after_purge": purged,
            }),
        );
    }
}
