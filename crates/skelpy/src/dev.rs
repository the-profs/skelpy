//! `skelpy dev`: a program served while it is written, on this machine, its log beside it.

use crate::End;
use crate::args::{Kind, Parsed, Usage, flag_value};
use crate::check::{compiled, entry_of};
use skelpy_runtime::world::serve::{new_token, wall_clock};
use skelpy_runtime::world::{Dev, Ids, World};
use skelpy_server::{Options, page, serve};
use std::path::Path;
use std::sync::Arc;

/// Runs `skelpy dev`.
pub fn run(args: &Parsed) -> End {
    for flag in ["--at", "--take-over"] {
        if args.has(flag) {
            eprintln!(
                "skelpy: dev {flag} is not in the build in Rust yet; the command is `bun src/serve/cli.ts dev {flag}`"
            );
            return End::Code(2);
        }
    }
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let port = match port_of(args) {
        Ok(port) => port,
        Err(usage) => return End::Usage(usage),
    };
    let prog = match compiled(&file, false) {
        Ok(prog) => Arc::new(prog),
        Err(end) => return end,
    };
    let log = format!("{file}.log");
    let mut world = match World::open(&prog, Path::new(&log), Ids::Random) {
        Ok(world) => world,
        Err(why) => return End::Failed(why.join("\n")),
    };
    let slow = args.has("--slow");
    world.dev = Dev { causes: true, audits: true, slow };
    let dir = Path::new(&file).parent().map(Path::to_path_buf).filter(|dir| !dir.as_os_str().is_empty());
    let dir = dir.unwrap_or_else(|| ".".into());
    // A path of the program's data, an SQLite file, is read beside its log, which `dev` keeps beside the program.
    world.outside.data_dir.clone_from(&dir);
    world.start_clock(wall_clock);
    let opts = Options {
        file: Some(file),
        dir,
        log: Some(log.into()),
        slow,
        at: None,
        port,
        hostname: Some(args.value("--host").unwrap_or("127.0.0.1").to_string()),
        embedded: false,
        runtime: page::RUNTIME_JS.to_string(),
        trust_proxy: std::env::var("SKELPY_TRUST_PROXY").is_ok_and(|said| said == "1"),
        operator_token: new_token(),
    };
    match serve(world, opts) {
        Ok(server) => server.wait(),
        Err(why) => End::Failed(why),
    }
}

// The port: `--port`, or `PORT`, or 4173.
fn port_of(args: &Parsed) -> Result<u16, Usage> {
    let given = match args.value("--port") {
        Some(port) => port.to_string(),
        None => match std::env::var("PORT") {
            Ok(port) if !port.is_empty() => flag_value("PORT", Kind::Port, &port)?,
            _ => return Ok(4173),
        },
    };
    Ok(given.parse().unwrap_or(4173))
}
