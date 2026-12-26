//! The `skelpy` command: each of its commands in a module of its own, held by the conformance suite. With a program
//! after its bytes, it is a built server, and serves that program.

// A file's kind is its extension as it is written, the same on every system: `a.SKY` is not a module.
#![allow(clippy::case_sensitive_file_extension_comparisons)]

// What a command prints: said by `skelpy_runtime::said` and not by the macros of the standard library, which stop the
// process with a mistake when its reader has gone.
macro_rules! println {
    ($($line:tt)*) => { skelpy_runtime::said::out(format_args!("{}\n", format_args!($($line)*))) };
}
macro_rules! eprintln {
    ($($line:tt)*) => { skelpy_runtime::said::err(format_args!("{}\n", format_args!($($line)*))) };
}

mod agents;
mod args;
mod bench;
mod build;
mod check;
mod confirm;
mod dev;
mod doc;
mod documentation;
mod explain;
mod fix;
mod form;
mod graph;
mod map;
mod mcp;
mod moving;
mod operate;
mod packages;
mod paths;
mod person;
mod place;
mod processing;
mod programs;
mod promise;
mod reaches;
mod reader;
mod refusing;
mod security;
mod site;
mod status;
mod surface;
mod test;
mod views;
mod watch;
mod why;
mod written;

use args::{COMMANDS, Usage, command, parse_args, usage, usage_of};
use site::Site;
use skelpy_core::errors::suggest::nearest;
use std::process::ExitCode;

/// The version, and the commit it was built from, or `source` for a build that names none.
fn version() -> String {
    format!("{} ({})", skelpy_core::VERSION, option_env!("SKELPY_COMMIT").unwrap_or("source"))
}

/// How a command ends: what it printed is printed, and this is its code.
pub enum End {
    /// Done, with this code.
    Code(u8),
    /// A mistake in how it was called.
    Usage(Usage),
    /// A failure it knows of, said in one line.
    Failed(String),
}

fn main() -> ExitCode {
    let mut words = std::env::args();
    let bin = words.next().unwrap_or_default();
    let argv: Vec<String> = words.collect();
    // A built server is this command with a program after it: it serves that program, and its commands are of it.
    let carried = std::env::current_exe().map_or(Ok(None), |exe| build::carried_by(&exe));
    let name = argv.first().map(String::as_str);
    // A command runs on a thread of the stack a world takes, which the main thread's is not on every system: 1 MiB on
    // Windows.
    let end = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("skelpy".into())
            .stack_size(skelpy_runtime::THREAD_STACK)
            .spawn_scoped(scope, || match carried {
                Ok(Some(carried)) => build::run_carried(carried, &bin, &argv),
                Ok(None) => run(name, &argv),
                Err(why) => End::Failed(why),
            })
            .map_or_else(
                |err| End::Failed(format!("no thread to run on: {err}")),
                |thread| thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            )
    });
    match end {
        End::Code(code) => ExitCode::from(code),
        // A mistake in how a command was called is said with its usage.
        End::Usage(Usage(why)) => {
            eprintln!("skelpy: {why}");
            if let Some(command) = name.and_then(command) {
                eprintln!("\n{}", usage_of("skelpy", command));
            }
            ExitCode::from(2)
        }
        End::Failed(why) => {
            eprintln!("skelpy: {why}");
            ExitCode::from(1)
        }
    }
}

fn run(name: Option<&str>, argv: &[String]) -> End {
    let Some(name) = name else {
        eprintln!("{}", usage(&version()));
        return End::Code(2);
    };
    // `skelpy help test` is `skelpy test --help`.
    let asks = matches!(name, "--help" | "-h" | "help");
    let name = if asks { argv.get(1).map_or("", String::as_str) } else { name };
    if name.is_empty() && asks {
        println!("{}", usage(&version()));
        return End::Code(0);
    }
    if matches!(name, "--version" | "-V" | "version") {
        println!("skelpy {}", version());
        return End::Code(0);
    }
    let Some(found) = command(name) else {
        let near = nearest(name, COMMANDS.iter().map(|one| one.name))
            .map(|near| format!("Did you mean {near}? "))
            .unwrap_or_default();
        return End::Usage(Usage(format!("{name} is not a command. {near}skelpy --help lists them")));
    };
    // Help is asked for before `--`; after it every word is an argument.
    let rest = &argv[1..];
    let before = rest.iter().position(|word| word == "--").map_or(rest, |at| &rest[..at]);
    if asks || before.iter().any(|word| word == "--help" || word == "-h") {
        println!("{}", usage_of("skelpy", found));
        return End::Code(0);
    }
    let parsed = match parse_args("skelpy", found, rest) {
        Ok(parsed) => parsed,
        Err(usage) => return End::Usage(usage),
    };
    // A command of the operator is of a program and its log.
    if site::OPERATED.contains(&name) {
        return match Site::of(&parsed) {
            Ok(site) => site::run(name, &site, &parsed),
            Err(end) => end,
        };
    }
    match name {
        "add" => return packages::add(&parsed),
        "agents" => return agents::run(&parsed),
        "bench" => return bench::run(&parsed),
        "build" => return build::run(&parsed),
        "check" => return check::run(&parsed),
        "dev" => return dev::run(&parsed),
        "doc" => return doc::run(&parsed),
        "explain" => return explain::run(&parsed),
        "graph" => return graph::run(&parsed),
        "install" => return packages::install(&parsed),
        "map" => return map::run(&parsed),
        "mcp" => return mcp::run(&parsed),
        "move" => return moving::run(&parsed),
        "package" => return packages::package(&parsed),
        "place" => return place::run(&parsed),
        "processing" => return processing::run(&parsed),
        "publish" => return packages::publish(&parsed),
        "security" => return security::run(&parsed),
        "surface" => return surface::run(&parsed),
        "test" => return test::run(&parsed),
        _ => {}
    }
    unreachable!("{name} is a command of the list, and each is run above")
}
