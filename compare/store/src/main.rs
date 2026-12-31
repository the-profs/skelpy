//! The stores side by side (docs/compare.md): the log of Skelpy beside PostgreSQL, SQLite, and KurrentDB, each asked
//! the same three things, with the same promise that what is answered is on the disk.
//!
//! ```sh
//! skelpy-stores run <skelpy|sqlite|postgres|kurrent> <commits|read|erase> --work <folder> [what is asked]
//! skelpy-stores table <results.jsonl>
//! ```
//!
//! `commits` counts the events made durable in a second, by one writer that waits for each and by sixteen at once;
//! `read` makes a log of `--events` events and reads `--reads` of them by their numbers, one at a time; `erase` has
//! ten people write `--history` notes each, erases one of them, and looks in the files of the store for what a note
//! of theirs holds. A run says each thing it measured as a line of JSON.

mod kurrent;
mod measure;
mod own;
mod postgres;
mod sqlite;
mod table;

use measure::Opts;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: skelpy-stores run <skelpy|sqlite|postgres|kurrent> <commits|read|erase> --work <folder> \
[--seconds 5] [--warm 2] [--events 1000000] [--reads 20000] [--history 1000,10000,100000] [--postgres <url>] \
[--postgres-data <folder>] [--kurrent <url>] [--kurrent-data <folder>]\n       skelpy-stores table <results.jsonl>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("table") if args.len() == 2 => table::print(&PathBuf::from(&args[1])),
        Some("run") if args.len() >= 3 => run(&args[1], &args[2], &args[3..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run(system: &str, measure: &str, rest: &[String]) -> ExitCode {
    let mut opts = Opts {
        work: PathBuf::new(),
        seconds: 5.0,
        warm: 2.0,
        events: 1_000_000,
        reads: 20_000,
        histories: vec![1000, 10_000, 100_000],
        postgres: "postgres://postgres:postgres@127.0.0.1:5432/skelpy_stores".to_string(),
        postgres_data: None,
        kurrent: "kurrentdb://127.0.0.1:2113?tls=false".to_string(),
        kurrent_data: None,
    };
    let mut flags = rest.chunks_exact(2);
    for flag in &mut flags {
        let (name, value) = (flag[0].as_str(), flag[1].as_str());
        let number = || value.parse::<f64>().unwrap_or_else(|_| panic!("{name} takes a number, and {value} is none"));
        match name {
            "--work" => opts.work = PathBuf::from(value),
            "--seconds" => opts.seconds = number(),
            "--warm" => opts.warm = number(),
            "--events" => opts.events = number() as u64,
            "--reads" => opts.reads = number() as usize,
            "--history" => opts.histories = value.split(',').map(|n| n.parse().expect("a number of notes")).collect(),
            "--postgres" => opts.postgres = value.to_string(),
            "--postgres-data" => opts.postgres_data = Some(PathBuf::from(value)),
            "--kurrent" => opts.kurrent = value.to_string(),
            "--kurrent-data" => opts.kurrent_data = Some(PathBuf::from(value)),
            _ => {
                eprintln!("{name} is no flag\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if !flags.remainder().is_empty() || opts.work.as_os_str().is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    std::fs::create_dir_all(&opts.work).expect("the folder of the run");
    let tokio = || tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a runtime");
    match (system, measure) {
        ("skelpy", "commits") => own::commits(&opts),
        ("skelpy", "read") => own::read(&opts),
        ("skelpy", "erase") => own::erase(&opts),
        ("sqlite", "commits") => sqlite::commits(&opts),
        ("sqlite", "read") => sqlite::read(&opts),
        ("sqlite", "erase") => sqlite::erase(&opts),
        ("postgres", "commits") => postgres::commits(&opts),
        ("postgres", "read") => postgres::read(&opts),
        ("postgres", "erase") => postgres::erase(&opts),
        ("kurrent", "commits") => tokio().block_on(kurrent::commits(&opts)),
        ("kurrent", "read") => tokio().block_on(kurrent::read(&opts)),
        ("kurrent", "erase") => tokio().block_on(kurrent::erase(&opts)),
        _ => {
            eprintln!("{system} {measure} is nothing this runs\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
