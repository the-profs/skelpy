//! The `skelpy` command of the new base. Until the switch (docs/foundation-roadmap.md, step B12) the released command
//! is the TypeScript build in `src/`; this one grows step by step, held by the conformance suite. A command it does not
//! run yet says so, and exits 2.

// A file's kind is its extension as it is written, the same on every system: `a.SKY` is not a module.
#![allow(clippy::case_sensitive_file_extension_comparisons)]

mod agents;
mod args;
mod check;
mod confirm;
mod dev;
mod explain;
mod fix;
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
mod security;
mod surface;
mod test;
mod views;
mod why;

use args::{COMMANDS, Usage, command, parse_args, usage, usage_of};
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
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let name = argv.first().map(String::as_str);
    let end = run(name, &argv);
    match end {
        End::Code(code) => ExitCode::from(code),
        // A mistake in how a command was called is said with its usage.
        End::Usage(Usage(why)) => {
            eprintln!("skelpy: {why}");
            if let Some(command) = name.and_then(command) {
                eprintln!("\n{}", usage_of(command));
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
    if matches!(name, "--help" | "-h" | "help") {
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
    if before.iter().any(|word| word == "--help" || word == "-h") {
        println!("{}", usage_of(found));
        return End::Code(0);
    }
    let parsed = match parse_args(found, rest) {
        Ok(parsed) => parsed,
        Err(usage) => return End::Usage(usage),
    };
    match name {
        "add" => return packages::add(&parsed),
        "agents" => return agents::run(&parsed),
        "check" => return check::run(&parsed),
        "call" => return operate::call(&parsed),
        "copy" => return operate::copy(&parsed),
        "dev" => return dev::run(&parsed),
        "explain" => return explain::run(&parsed),
        "forget" => return operate::forget(&parsed),
        "graph" => return graph::run(&parsed),
        "install" => return packages::install(&parsed),
        "map" => return map::run(&parsed),
        "mcp" => return mcp::run(&parsed),
        "move" => return moving::run(&parsed),
        "operator" => return operate::operator(&parsed),
        "package" => return packages::package(&parsed),
        "why" => return why::run(&parsed),
        "person" => return person::run(&parsed),
        "place" => return place::run(&parsed),
        "processing" => return processing::run(&parsed),
        "publish" => return packages::publish(&parsed),
        "restore" => return operate::restore(&parsed),
        "security" => return security::run(&parsed),
        "surface" => return surface::run(&parsed),
        "test" => return test::run(&parsed),
        _ => {}
    }
    eprintln!("skelpy: {name} is not in the build in Rust yet; the command is `bun src/serve/cli.ts {name}`");
    End::Code(2)
}
