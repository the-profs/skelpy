//! The comparison of docs/compare.md: a program of `projects/` served by any of the stacks it is written in, checked
//! and loaded through its windows by the same code.
//!
//! `skelpy-compare look <stack> <port>` opens a window of a new device and prints the screen it is sent.
//! `skelpy-compare check <program> <stack> <port> <operator>` runs the checks of the program against a server, and
//! says which it does not pass. The operator of a port is the key it was started with; of Skelpy, the file of the
//! server and the folder of its data.
//! `skelpy-compare load <program> <stack> <port> <operator> [--visitors n] [--watchers n] [--seconds n] [--warm n]
//! [--some n] [--forgets n] [--threads n] [--seed n] [--pids pid,pid] [--registry command]` plays the program's load against a server and
//! prints what it measured, one line of JSON: the processes named, with those that descend from them, are the
//! stack's, whose cost it reads.
//! `skelpy-compare table <file>...` writes the tables of the runs the lines of the files hold: for each program, by
//! stack and by how many visit at once, the middle one of the runs of each, a step's time as the half and the
//! ninety-nine in a hundred.

mod booking;
mod courses;
mod host;
mod measure;
mod phoenix;
mod plain;
mod play;
mod skelpy;
mod table;
mod teams;
mod window;

use skelpy_core::value::json::Json;
use std::path::PathBuf;
use std::time::Duration;
use window::{Device, Operator, Stack, Target, Window};

const USAGE: &str = "usage: skelpy-compare <look | check <program> | load <program>> <skelpy | node | phoenix | axum> \
                     <port> <key | server data> [--visitors n] [--watchers n] [--seconds n] [--warm n] [--some n] \
                     [--forgets n] [--threads n] [--seed n] [--pids pid,pid] [--registry command], where a program is booking, teams, or \
                     courses; or skelpy-compare table <file>...";

/// The programs of `projects/`.
#[derive(Clone, Copy)]
enum Program {
    Booking,
    Teams,
    Courses,
}

impl Program {
    fn named(name: &str) -> Result<Program, String> {
        match name {
            "booking" => Ok(Program::Booking),
            "teams" => Ok(Program::Teams),
            "courses" => Ok(Program::Courses),
            _ => Err(format!("{name} is no program. {USAGE}")),
        }
    }
}

// The server the words of a command name: its stack and its port, and how its operator is reached, by the key the
// ports are started with or, of Skelpy, by the server's file and the folder of its data.
fn target(words: &[String]) -> Result<Target, String> {
    let [stack, port, rest @ ..] = words else { return Err(USAGE.into()) };
    let stack = Stack::named(stack).ok_or_else(|| format!("{stack} is no stack. {USAGE}"))?;
    let port = port.parse().map_err(|_| format!("{port} is no port. {USAGE}"))?;
    let operator = match (stack, rest) {
        (Stack::Skelpy, [server, data, ..]) => {
            Operator::Server { server: PathBuf::from(server), data: PathBuf::from(data) }
        }
        (_, [key, ..]) => Operator::Key(key.clone()),
        _ => Operator::Key(String::new()),
    };
    Ok(Target { stack, port, operator })
}

async fn look(target: &Target) -> Result<(), String> {
    let device = Device { token: "0123456789abcdef0123456789abcdef".into(), address: "10.0.0.1".into() };
    let window = Window::open(target, &device, false).await?;
    for name in window.screen.names() {
        println!("{name}: {}", window.screen.get(name).unwrap_or(&Json::Null).line());
    }
    window.close().await;
    Ok(())
}

async fn check(program: Program, target: &Target) -> Result<(), String> {
    let checks = match program {
        Program::Booking => booking::checks(target).await?,
        Program::Teams => teams::checks(target).await?,
        Program::Courses => courses::checks(target).await?,
    };
    let mut wrong = 0;
    for (name, found) in &checks {
        match found {
            Ok(()) => println!("ok    {name}"),
            Err(why) => {
                wrong += 1;
                println!("WRONG {name}: {why}");
            }
        }
    }
    if wrong == 0 { Ok(()) } else { Err(format!("{wrong} of {} checks are not passed", checks.len())) }
}

// The number an option was given, or the one it has when it is not said.
fn option(options: &[String], name: &str, or: u64) -> Result<u64, String> {
    match options.iter().position(|word| word == name) {
        None => Ok(or),
        Some(at) => options.get(at + 1).and_then(|n| n.parse().ok()).ok_or_else(|| format!("{name} takes a number")),
    }
}

async fn load(program: Program, target: &Target, options: &[String]) -> Result<(), String> {
    let pids = match options.iter().position(|word| word == "--pids") {
        None => Vec::new(),
        Some(at) => {
            let said = options.get(at + 1).ok_or("--pids takes the processes of the stack")?;
            said.split(',')
                .map(|pid| pid.parse().map_err(|_| format!("{pid} is no process")))
                .collect::<Result<_, _>>()?
        }
    };
    let asked = play::Asked {
        visitors: usize::try_from(option(options, "--visitors", 32)?).map_err(|err| err.to_string())?,
        watchers: usize::try_from(option(options, "--watchers", 0)?).map_err(|err| err.to_string())?,
        warm: Duration::from_secs(option(options, "--warm", 3)?),
        time: Duration::from_secs(option(options, "--seconds", 10)?),
        seed: option(options, "--seed", 1)?,
        some: option(options, "--some", 8)?,
        forgets: option(options, "--forgets", 0)?,
        pids,
        registry: match options.iter().position(|word| word == "--registry") {
            None => None,
            Some(at) => Some(options.get(at + 1).ok_or("--registry takes a command that prints a number")?.clone()),
        },
    };
    let found = match program {
        Program::Booking => booking::load(target, &asked).await?,
        Program::Teams => teams::load(target, &asked).await?,
        Program::Courses => courses::load(target, &asked).await?,
    };
    println!("{}", found.line());
    Ok(())
}

fn main() -> std::process::ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let options: Vec<String> = words.iter().skip_while(|word| !word.starts_with("--")).cloned().collect();
    let words: Vec<String> = words.into_iter().take_while(|word| !word.starts_with("--")).collect();
    let threads = option(&options, "--threads", 2).ok().and_then(|n| usize::try_from(n).ok()).unwrap_or(2);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads.max(1))
        .enable_all()
        .build()
        .expect("a runtime");
    let done = match words.split_first() {
        Some((command, rest)) if command == "look" => target(rest).and_then(|target| runtime.block_on(look(&target))),
        Some((command, files)) if command == "table" && !files.is_empty() => {
            table::tables(files).map(|tables| print!("{tables}"))
        }
        Some((command, [program, rest @ ..])) if command == "check" => Program::named(program)
            .and_then(|program| Ok((program, target(rest)?)))
            .and_then(|(program, target)| runtime.block_on(check(program, &target))),
        Some((command, [program, rest @ ..])) if command == "load" => Program::named(program)
            .and_then(|program| Ok((program, target(rest)?)))
            .and_then(|(program, target)| runtime.block_on(load(program, &target, &options))),
        _ => Err(USAGE.into()),
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("skelpy-compare: {why}");
            std::process::ExitCode::FAILURE
        }
    }
}
