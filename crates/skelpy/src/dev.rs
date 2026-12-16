//! `skelpy dev`: a program served while it is written, on this machine, its log beside it.

use crate::End;
use crate::args::{Kind, Parsed, Usage, flag_value};
use crate::check::{compiled, entry_of};
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::log::lock::holder;
use skelpy_runtime::world::operator::OperatorKey;
use skelpy_runtime::world::serve::{new_token, wall_clock};
use skelpy_runtime::world::{Dev, Ids, World};
use skelpy_server::hand::ask_holder;
use skelpy_server::{Options, page, serve};
use std::path::Path;
use std::sync::Arc;

/// Runs `skelpy dev`.
pub fn run(args: &Parsed) -> End {
    if args.has("--at") {
        eprintln!("skelpy: dev --at is not in the build in Rust yet; the command is `bun src/serve/cli.ts dev --at`");
        return End::Code(2);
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
    let operator_token = new_token();
    let opened = if args.has("--take-over") { take_over(&prog, &log, port) } else { open(&prog, &log) };
    let mut world = match opened {
        Ok(world) => world,
        Err(why) => return End::Failed(why),
    };
    let slow = args.has("--slow");
    world.dev = Dev { causes: true, audits: true, slow };
    let dir = Path::new(&file).parent().map(Path::to_path_buf).filter(|dir| !dir.as_os_str().is_empty());
    let dir = dir.unwrap_or_else(|| ".".into());
    // A path of the program's data, an SQLite file, is read beside its log, which `dev` keeps beside the program.
    world.outside.data_dir.clone_from(&dir);
    // The operator's keys, `{ "keys": [{ "id", "secret", "active" }] }`, for `skelpy call --remote`, beside the program.
    // They are never in the program a server carries.
    match operator_keys(&dir.join("sky.operator.json")) {
        Ok(keys) => world.set_operator_keys(keys),
        Err(why) => return End::Failed(why),
    }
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
        operator_token,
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

fn open(prog: &Arc<skelpy_core::check::program::Program>, log: &str) -> Result<World, String> {
    World::open(prog, Path::new(log), Ids::Random).map_err(|why| why.join("\n"))
}

// A new version that takes the place of the server that holds the log (docs/design/updates.md): checked against the
// log as it is, given the log by the old one once that one has answered what it was asked, and on the same port. A
// version that would lose something of the log stops before the old one knows of it, and one that cannot open the log
// gives it back, so the old one goes on. With no server holding the log, it starts as any server does.
fn take_over(prog: &Arc<skelpy_core::check::program::Program>, log: &str, port: u16) -> Result<World, String> {
    let Some(held) = holder(Path::new(log)) else { return open(prog, log) };
    let pid = held.pid;
    let (Some(control), Some(token), Some(held_port)) = (held.control, held.token, held.port) else {
        return Err(format!(
            "{log} is held by process {pid}, which was started by a version of skelpy that does not hand its log over: stop it, and start this one"
        ));
    };
    if port != held_port {
        return Err(format!("the server that holds {log} listens on port {held_port}: take over on that port"));
    }
    // What the log holds that this version would lose, said before anything is asked of the old one.
    World::reading(prog, Path::new(log)).map_err(|why| why.join("\n"))?;
    let ask = |step: &str| -> Result<(), String> {
        match ask_holder(control, &token, step) {
            None => Err(format!("process {pid}, which holds {log}, did not answer")),
            Some((200..=299, _)) => Ok(()),
            Some((_, said)) => {
                let did = if step == "let-go" { "let go of it" } else { step };
                Err(format!("process {pid}, which holds {log}, did not {did}: {said}"))
            }
        }
    };
    ask("let-go")?;
    let world = match open(prog, log) {
        Ok(world) => world,
        Err(why) => {
            ask("resume")?;
            return Err(why);
        }
    };
    ask("done")?;
    Ok(world)
}

// The operator's keys in a file, when it is there.
fn operator_keys(path: &Path) -> Result<Vec<OperatorKey>, String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(Vec::new()) };
    let shown = path.display();
    let Some(Json::Object(fields)) = parse_json(&text) else { return Err(format!("{shown} is not JSON")) };
    let Some((_, Json::List(keys))) = fields.into_iter().find(|(name, _)| name == "keys") else {
        return Ok(Vec::new());
    };
    Ok(keys
        .into_iter()
        .filter_map(|key| {
            let Json::Object(fields) = key else { return None };
            let text = |name: &str| match fields.iter().find(|(held, _)| held == name) {
                Some((_, Json::Text(text))) => text.clone(),
                _ => String::new(),
            };
            let active = matches!(fields.iter().find(|(held, _)| held == "active"), Some((_, Json::Bool(true))));
            Some(OperatorKey { id: text("id"), secret: text("secret"), active })
        })
        .collect())
}
