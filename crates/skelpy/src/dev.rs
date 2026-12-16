//! `skelpy dev`: a program served while it is written, on this machine, its log beside it.

use crate::End;
use crate::args::{Kind, Parsed, Usage, flag_value};
use crate::check::{compiled, entry_of};
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::zones::{known_zone, read_instant};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::log::lock::holder;
use skelpy_runtime::world::operator::OperatorKey;
use skelpy_runtime::world::serve::{new_token, wall_clock};
use skelpy_runtime::world::{Dev, Ids, World};
use skelpy_server::hand::ask_holder;
use skelpy_server::{Cluster, Files, Options, TlsFiles, page, serve};
use std::path::Path;
use std::sync::Arc;

/// Runs `skelpy dev`.
pub fn run(args: &Parsed) -> End {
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
    // `--at`: the state as it was at an instant, read from the log without taking it, and a world that runs nothing.
    if let Some(text) = args.value("--at") {
        let Some(at) = read_instant(text, &local_zone()) else {
            return End::Usage(Usage(format!(
                "--at takes an instant such as 2026-12-05T10:00:00Z, and {text} is not one"
            )));
        };
        // A program with no log yet is shown as it starts.
        let read = if Path::new(&log).exists() {
            World::reading(&prog, Path::new(&log))
        } else {
            Ok(World::new(prog.clone(), Ids::Random))
        };
        let mut world = match read {
            Ok(world) => world,
            Err(why) => return End::Failed(why.join("\n")),
        };
        if let Err(why) = world.rewind(at) {
            return End::Failed(why);
        }
        world.dev = Dev { causes: true, audits: true, slow: args.has("--slow") };
        // A world shown as it was at an instant runs nothing, so it is no node of a cluster: it sends and takes nothing.
        let opts = Options {
            file: Some(file.clone()),
            files: Files(Arc::new(DiskTree::new(folder_of(&file)))),
            slow: args.has("--slow"),
            at: Some(at),
            port,
            hostname: Some(args.value("--host").unwrap_or("127.0.0.1").to_string()),
            runtime: page::RUNTIME_JS.to_string(),
            operator_token,
            ..Options::default()
        };
        return served(world, opts);
    }
    let dir = folder_of(&file);
    let opts = Options {
        file: Some(file.clone()),
        files: Files(Arc::new(DiskTree::new(&dir))),
        log: Some(log.into()),
        slow: args.has("--slow"),
        port,
        hostname: Some(args.value("--host").unwrap_or("127.0.0.1").to_string()),
        runtime: page::RUNTIME_JS.to_string(),
        operator_token,
        ..Options::default()
    };
    // A path of the program's data, an SQLite file, is read beside its log, which `dev` keeps beside the program; and
    // the operator's keys, `{ "keys": [{ "id", "secret", "active" }] }`, for `skelpy call --remote`, are beside it too.
    // They are never in the program a server carries.
    let started =
        Started { data: dir.clone(), keys: dir.join("sky.operator.json"), take_over: args.has("--take-over") };
    launch(&prog, opts, &started)
}

/// What a server that runs is started with besides its options: the folder of its data, the file of the operator's
/// keys, and whether it takes the place of the server that holds its log.
pub struct Started {
    pub data: std::path::PathBuf,
    pub keys: std::path::PathBuf,
    pub take_over: bool,
}

/// A program served on its log, as `skelpy dev` and a built server start one: a node of the cluster the environment
/// names, or the server that takes over the log, or the one that opens it; with its clock started, until the process
/// ends.
pub fn launch(prog: &Arc<skelpy_core::check::program::Program>, mut opts: Options, started: &Started) -> End {
    let log = opts.log.clone().map(|log| log.to_string_lossy().into_owned()).unwrap_or_default();
    // The cluster this server is a node of, from the environment the operator gives it.
    let cluster = match Cluster::of_env(|name| std::env::var(name).ok()) {
        Ok(cluster) => cluster,
        Err(why) => return End::Failed(why),
    };
    let opened = match &cluster {
        Some(_) if started.take_over => Err(
            "a node of a cluster does not take over another's log yet: its nodes are updated one by one, stopped and started"
                .to_string(),
        ),
        Some(cluster) => open_node(prog, &log, cluster),
        None if started.take_over => take_over(prog, &log, opts.port),
        None => open(prog, &log),
    };
    let mut world = match opened {
        Ok(world) => world,
        Err(why) => return End::Failed(why),
    };
    // A built server is embedded, and says no cause: what a patch says of who called is for the one who writes.
    world.dev = Dev { causes: !opts.embedded, audits: !opts.embedded, slow: opts.slow };
    world.outside.data_dir.clone_from(&started.data);
    match operator_keys(&started.keys) {
        Ok(keys) => world.set_operator_keys(keys),
        Err(why) => return End::Failed(why),
    }
    world.start_clock(wall_clock);
    opts.cluster = cluster;
    served(world, opts)
}

// The folder of a program's file, `.` for one named alone.
fn folder_of(file: &str) -> std::path::PathBuf {
    Path::new(file)
        .parent()
        .map(Path::to_path_buf)
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| ".".into())
}

// The world served, with TLS when the deployment gives a certificate, until the process ends.
fn served(world: World, mut opts: Options) -> End {
    opts.tls = match TlsFiles::of_env(|name| std::env::var(name).ok()) {
        Ok(tls) => tls,
        Err(why) => return End::Failed(why),
    };
    opts.trust_proxy = std::env::var("SKELPY_TRUST_PROXY").is_ok_and(|said| said == "1");
    match serve(world, opts) {
        Ok(server) => server.wait(),
        Err(why) => End::Failed(why),
    }
}

// The zone of this machine, by its name, as the system says it: `TZ`, or where `/etc/localtime` leads; UTC else.
fn local_zone() -> String {
    if let Ok(zone) = std::env::var("TZ")
        && known_zone(zone.trim_start_matches(':'))
    {
        return zone.trim_start_matches(':').to_string();
    }
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|target| target.to_string_lossy().split_once("zoneinfo/").map(|(_, zone)| zone.to_string()))
        .filter(|zone| known_zone(zone))
        .unwrap_or_else(|| "UTC".into())
}

/// The port: `--port`, or `PORT`, or 4173.
///
/// # Errors
/// A `PORT` that is not a port.
pub fn port_of(args: &Parsed) -> Result<u16, Usage> {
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

// A node of a cluster on its log, whose rows are checked against the list of nodes: a node does not move rows.
fn open_node(prog: &Arc<skelpy_core::check::program::Program>, log: &str, cluster: &Cluster) -> Result<World, String> {
    let placed = Arc::new(cluster.placed(prog)?);
    let world = World::open_node(prog, Path::new(log), Ids::Random, placed).map_err(|why| why.join("\n"))?;
    match world.misplaced() {
        Some(away) => {
            Err(format!("{away}: a node does not move rows, so give it the list of nodes the log was written with"))
        }
        None => Ok(world),
    }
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
