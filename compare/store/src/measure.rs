//! What every store is asked, and how what it answers is counted: the same events, the same notes, the same numbers
//! to read, and one way to time them.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What a run is told.
pub struct Opts {
    /// A folder of its own, which the run makes and may fill.
    pub work: PathBuf,
    /// How long the commits are counted, after `warm` seconds that are not.
    pub seconds: f64,
    pub warm: f64,
    /// How many events the log that is read from holds, and how many of them are read.
    pub events: u64,
    pub reads: usize,
    /// How many notes the person erased wrote, once for each number.
    pub histories: Vec<u64>,
    /// Where PostgreSQL is, and the folder it keeps its files in, when it can be read.
    pub postgres: String,
    pub postgres_data: Option<PathBuf>,
    /// Where KurrentDB is, and the folder it keeps its files in.
    pub kurrent: String,
    pub kurrent_data: Option<PathBuf>,
}

/// How many writers the commits made at once come from, and how many people write notes beside the one erased.
pub const AT_ONCE: usize = 16;
pub const PEOPLE: usize = 10;

/// The generator of SplitMix64: the same numbers on every machine.
pub struct SplitMix(pub u64);

impl SplitMix {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

const KINDS: [&str; 4] = ["temperature", "pressure", "humidity", "wind"];
const WORDS: [&str; 16] = [
    "clear", "haze", "drizzle", "gusts", "calm", "frost", "thaw", "squall", "mist", "sleet", "swell", "dew", "ridge",
    "front", "lull", "shower",
];

/// A reading of a weather station: the event every store is given, about 190 bytes as JSON.
pub struct Reading {
    pub station: i64,
    pub kind: &'static str,
    pub value: i64,
    pub remark: String,
}

/// The reading of a number, the same for every store.
pub fn reading(n: u64) -> Reading {
    let mut mix = SplitMix(n ^ 0xD1B5_4A32_D192_ED03);
    let words: Vec<&str> = (0..16).map(|_| WORDS[(mix.next() % 16) as usize]).collect();
    Reading {
        station: (n % 1000) as i64,
        kind: KINDS[(mix.next() % 4) as usize],
        value: (mix.next() % 100_000) as i64,
        remark: words.join(" "),
    }
}

impl Reading {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({"station": self.station, "kind": self.kind, "value": self.value, "remark": self.remark})
    }
}

/// The notes of one history of one run: each person's hold a marker that nothing else holds, not the notes of
/// another history and not those of an earlier run, so that a file of a store that holds its bytes holds a note
/// written here. A store that is not new, as a server of PostgreSQL that other runs wrote to, is read fairly so.
pub struct Notes(u64);

impl Notes {
    pub fn of(history: u64) -> Notes {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        Notes(SplitMix(now ^ u64::from(std::process::id()).rotate_left(40) ^ history.rotate_left(20)).next())
    }

    /// What only the notes of one person hold, so that their bytes can be looked for in the files of a store.
    pub fn marker(&self, person: usize) -> String {
        format!("kept-by-{:016x}", SplitMix(self.0 ^ person as u64).next())
    }

    /// A note of a person, about 120 bytes, with their marker in it.
    pub fn note(&self, person: usize, n: u64) -> String {
        let mut mix = SplitMix(n.wrapping_mul(31).wrapping_add(person as u64));
        let words: Vec<&str> = (0..10).map(|_| WORDS[(mix.next() % 16) as usize]).collect();
        format!("{} note {n}: {}", self.marker(person), words.join(" "))
    }
}

/// Steps made for `warm` seconds that are not counted and then for `seconds` that are: how many each step says it
/// made, and how long the counted ones took.
pub fn counted(warm: f64, seconds: f64, mut step: impl FnMut() -> u64) -> (u64, f64) {
    let began = Instant::now();
    while began.elapsed().as_secs_f64() < warm {
        step();
    }
    let (began, mut made) = (Instant::now(), 0);
    while began.elapsed().as_secs_f64() < seconds {
        made += step();
    }
    (made, began.elapsed().as_secs_f64())
}

/// The numbers of the events read, the same for every store: each from 1 to `events`.
pub fn numbers(events: u64, reads: usize) -> Vec<u64> {
    let mut mix = SplitMix(0x00C0_FFEE);
    (0..reads).map(|_| 1 + mix.next() % events).collect()
}

/// Each of these events read, and how long each took the second time it was: the first reading of each is not
/// counted, so that what is measured is a store whose pages the machine holds, whatever it held of them when asked.
/// A store that reads its disk is as fast as its disk, which is another measure than this one.
pub fn read_twice(numbers: &[u64], mut read: impl FnMut(u64)) -> Timed {
    for &seq in numbers {
        read(seq);
    }
    let mut each = Vec::with_capacity(numbers.len());
    for &seq in numbers {
        let began = Instant::now();
        read(seq);
        each.push(began.elapsed());
    }
    timed(each)
}

/// What reading took: how many a second, and the time half of them and 99 in 100 took, in microseconds.
pub struct Timed {
    pub per_second: f64,
    pub p50_us: f64,
    pub p99_us: f64,
}

pub fn timed(mut each: Vec<Duration>) -> Timed {
    each.sort();
    let all: f64 = each.iter().map(Duration::as_secs_f64).sum();
    let at = |part: f64| each[((each.len() - 1) as f64 * part) as usize].as_secs_f64() * 1e6;
    Timed { per_second: each.len() as f64 / all, p50_us: at(0.5), p99_us: at(0.99) }
}

/// The bytes of the files under a folder.
pub fn bytes_under(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => bytes_under(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

/// How many files under a folder hold these bytes as they are, or none when the folder cannot be read: what a
/// person's note leaves on a disk, looked for as anyone who holds the disk could.
pub fn files_holding(dir: &Path, bytes: &[u8]) -> Option<u64> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut holding = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            holding += files_holding(&path, bytes)?;
        } else if holds(&path, bytes)? {
            holding += 1;
        }
    }
    Some(holding)
}

// Whether a file holds the bytes, read a megabyte at a time, each piece with the end of the one before.
fn holds(path: &Path, bytes: &[u8]) -> Option<bool> {
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        // A file a store took away while it was looked for holds nothing.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    let mut piece = vec![0u8; 1 << 20];
    let mut kept: Vec<u8> = Vec::new();
    loop {
        let read = file.read(&mut piece).ok()?;
        if read == 0 {
            return Some(false);
        }
        kept.extend_from_slice(&piece[..read]);
        if kept.windows(bytes.len()).any(|window| window == bytes) {
            return Some(true);
        }
        let keep = kept.len().min(bytes.len() - 1);
        kept.drain(..kept.len() - keep);
    }
}

/// A line of what a run measured, as JSON.
pub fn say(system: &str, measure: &str, mut fields: serde_json::Value) {
    let line = fields.as_object_mut().expect("a record");
    line.insert("system".to_string(), system.into());
    line.insert("measure".to_string(), measure.into());
    println!("{fields}");
}

/// Milliseconds since a moment.
pub fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}
