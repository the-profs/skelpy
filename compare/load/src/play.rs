//! What the checks and the loads of every program share: the devices of a run, what a row of a page says, what a call
//! was to be answered, and a load's frame, which warms a server, measures it for a while, and writes what it found.

use crate::measure::{Took, cost};
use crate::window::{Answer, Device, Target};
use skelpy_core::value::json::Json;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a check waits for a page to show what it should.
pub const SOON: Duration = Duration::from_secs(10);
/// How long a check watches a page that should not change.
pub const A_WHILE: Duration = Duration::from_millis(400);

/// The microseconds since 1970, which no two runs share.
pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_micros()).unwrap_or(u64::MAX)
}

/// A text that sorts before that of every moment before this one, on this run or another: a row named by it is among
/// the first of a page that shows its rows by their names.
pub fn first_by_name() -> String {
    format!("{:016}", 9_999_999_999_999_999 - now())
}

/// The devices of a run, each a new one: its token is of the run and of its number, and so is its address.
pub struct People {
    run: u64,
    next: AtomicU64,
}

impl People {
    /// Those of a run that starts now.
    pub fn new() -> People {
        People { run: now(), next: AtomicU64::new(1) }
    }

    /// The next device.
    pub fn next(&self) -> Device {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        let address = format!("10.{}.{}.{}", (n >> 16) & 255, (n >> 8) & 255, n & 255);
        Device { token: format!("{:016x}{n:016x}", self.run), address }
    }
}

/// The text a row says under a name.
pub fn text(row: &Json, name: &str) -> Option<String> {
    match row.get(name)? {
        Json::Text(text) => Some(text.clone()),
        _ => None,
    }
}

/// The whole number a row says under a name.
pub fn whole(row: &Json, name: &str) -> Option<i64> {
    match row.get(name)? {
        Json::Int(n) => Some(*n),
        _ => None,
    }
}

/// A call that was to be done.
///
/// # Errors
/// One that was refused, or failed.
pub fn done(answer: Answer) -> Result<(), String> {
    match answer {
        Answer::Ok(_) => Ok(()),
        other => Err(format!("the call was answered {other:?}")),
    }
}

/// A call that was to be done and to give an `Id`.
///
/// # Errors
/// One that was refused, failed, or gave nothing.
pub fn made(answer: Answer) -> Result<String, String> {
    match answer {
        Answer::Ok(Some(id)) if !id.is_empty() => Ok(id),
        other => Err(format!("the call was answered {other:?}")),
    }
}

/// A call that was to be answered so.
///
/// # Errors
/// One that was answered otherwise.
pub fn answered(answer: &Answer, like: &Answer) -> Result<(), String> {
    if answer == like { Ok(()) } else { Err(format!("the call was answered {answer:?}, not {like:?}")) }
}

/// A call the program was to refuse with these words.
///
/// # Errors
/// One that was answered otherwise.
pub fn refused(answer: &Answer, words: &str) -> Result<(), String> {
    answered(answer, &Answer::Reject(words.into()))
}

/// What is asked of a load.
pub struct Asked {
    /// How many people are at the program's pages at once, each gone once it is done and another in its place.
    pub visitors: usize,
    /// How many pages stay open all the while and only watch.
    pub watchers: usize,
    /// How long the load runs before it is measured.
    pub warm: Duration,
    /// How long it is measured.
    pub time: Duration,
    /// What the visitors' choices are drawn from.
    pub seed: u64,
    /// One visit in so many does the first of what a program has only some visits do, and none when it is 0.
    pub some: u64,
    /// One visit in so many asks to be forgotten, and none when it is 0.
    pub forgets: u64,
    /// The processes of the stack, whose cost is read with those that descend from them.
    pub pids: Vec<u32>,
    /// A command of the shell that prints how many rows the other system of a program holds, the registry of the
    /// courses, read where it is kept and not through the server: none when it is not looked at.
    pub registry: Option<String>,
}

/// Where a load is: before it is measured, while it is, and once it is over.
#[derive(Default)]
pub struct Phase(AtomicU8);

impl Phase {
    /// Whether what is done now is counted.
    pub fn measured(&self) -> bool {
        self.0.load(Ordering::Relaxed) == 1
    }

    /// Whether the visitors are to leave.
    pub fn over(&self) -> bool {
        self.0.load(Ordering::Relaxed) == 2
    }
}

/// What the visitors of a load did while it was measured.
#[derive(Default)]
pub struct Tally {
    /// The visits done.
    pub visits: u64,
    /// The visits that came to an end no visit should.
    pub failed: u64,
    /// How long each step of a visit took, by its name.
    pub steps: Vec<(&'static str, Took)>,
    /// What the first visit that failed said.
    pub wrong: Option<String>,
}

impl Tally {
    /// One more step of a name.
    pub fn step(&mut self, name: &'static str, took: Duration) {
        if let Some((_, held)) = self.steps.iter_mut().find(|(held, _)| *held == name) {
            held.add(took);
        } else {
            let mut held = Took::default();
            held.add(took);
            self.steps.push((name, held));
        }
    }

    /// What another visitor did, with this.
    pub fn take(&mut self, other: Tally) {
        self.visits += other.visits;
        self.failed += other.failed;
        for (name, took) in other.steps {
            match self.steps.iter_mut().find(|(held, _)| *held == name) {
                Some((_, held)) => held.take(took),
                None => self.steps.push((name, took)),
            }
        }
        if self.wrong.is_none() {
            self.wrong = other.wrong;
        }
    }
}

/// What a load measured of the stack and of itself.
pub struct Measured {
    seconds: f64,
    cpu: f64,
    memory: u64,
    own_cpu: f64,
}

/// A load warmed and then measured: its phase moves, and the visitors leave when this is done.
pub async fn measure(asked: &Asked, phase: &Phase) -> Measured {
    tokio::time::sleep(asked.warm).await;
    let own = [std::process::id()];
    let (before, own_before, start) = (cost(&asked.pids), cost(&own), Instant::now());
    phase.0.store(1, Ordering::Relaxed);
    let mut memory = before.memory;
    while start.elapsed() < asked.time {
        tokio::time::sleep(Duration::from_secs(1).min(asked.time.saturating_sub(start.elapsed()))).await;
        memory = memory.max(cost(&asked.pids).memory);
    }
    let (after, own_after, seconds) = (cost(&asked.pids), cost(&own), start.elapsed().as_secs_f64());
    phase.0.store(2, Ordering::Relaxed);
    Measured { seconds, cpu: after.cpu - before.cpu, memory, own_cpu: own_after.cpu - own_before.cpu }
}

fn rounded(value: f64, places: i32) -> f64 {
    (value * 10f64.powi(places)).round() / 10f64.powi(places)
}

fn count(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

// A count as a number that has a part: the counts of a run are far below those a float no longer says to the unit.
#[allow(clippy::cast_precision_loss)]
fn real(n: u64) -> f64 {
    n as f64
}

/// What a load found, one object: the visits done in a second, how long each step took, what the processes of the
/// stack cost, what the program adds of its own, and whether the server kept what the program promises.
pub fn report(
    project: &str,
    target: &Target,
    asked: &Asked,
    measured: &Measured,
    mut all: Tally,
    more: Vec<(&str, u64)>,
    kept: bool,
) -> Json {
    let visits = real(all.visits.max(1));
    let time = |value: Option<f64>| value.map_or(Json::Null, |ms| Json::Number(rounded(ms, 3)));
    let steps = all.steps.iter_mut().map(|(name, took)| {
        let fields = vec![
            ("count".to_string(), count(took.count() as u64)),
            ("p50_ms".to_string(), time(took.at(50))),
            ("p99_ms".to_string(), time(took.at(99))),
            ("max_ms".to_string(), time(took.at(100))),
        ];
        ((*name).to_string(), Json::Object(fields))
    });
    let steps = Json::Object(steps.collect());
    let mut fields = vec![
        ("project".to_string(), Json::Text(project.into())),
        ("stack".to_string(), Json::Text(target.stack.name().into())),
        ("visitors".to_string(), count(asked.visitors as u64)),
        ("watchers".to_string(), count(asked.watchers as u64)),
        ("seconds".to_string(), Json::Number(rounded(measured.seconds, 2))),
        ("visits".to_string(), count(all.visits)),
        ("visits_a_second".to_string(), Json::Number(rounded(real(all.visits) / measured.seconds, 1))),
        ("steps".to_string(), steps),
        ("cpu_seconds".to_string(), Json::Number(rounded(measured.cpu, 2))),
        ("cpu_ms_a_visit".to_string(), Json::Number(rounded(measured.cpu * 1000.0 / visits, 3))),
        ("memory_mb".to_string(), Json::Number(rounded(real(measured.memory) / 1_048_576.0, 1))),
        ("load_cpu_seconds".to_string(), Json::Number(rounded(measured.own_cpu, 2))),
    ];
    fields.extend(more.into_iter().map(|(name, n)| (name.to_string(), count(n))));
    fields.extend([
        ("failed".to_string(), count(all.failed)),
        ("kept".to_string(), Json::Bool(kept && all.failed == 0)),
        ("wrong".to_string(), all.wrong.map_or(Json::Null, Json::Text)),
    ]);
    Json::Object(fields)
}
