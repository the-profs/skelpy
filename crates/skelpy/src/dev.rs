//! `skelpy dev`: a program served while it is written, on this machine, its log beside it.

use crate::End;
use crate::args::{Kind, Parsed, Usage, flag_value};
use crate::check::{Wrong, as_written, entry_given, folder_of};
use crate::operate::{OPENS, logs_of};
use crate::site::refused;
use crate::watch::{Seen, Watched};
use skelpy_core::check::program::Program;
use skelpy_core::package::Tree;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::zones::{Zone, read_instant};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::log::lock::{Lock, serving};
use skelpy_runtime::world::operator::OperatorKey;
use skelpy_runtime::world::serve::{new_token, wall_clock};
use skelpy_runtime::world::{Dev, Ids, World};
use skelpy_server::hand::OldServer;
use skelpy_server::{Cluster, Files, Kept, Open, Options, Running, TlsFiles, put_back, serve};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Runs `skelpy dev`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_given(args) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let port = match port_of(args) {
        Ok(port) => port,
        Err(usage) => return End::Usage(usage),
    };
    let tree = Watched::new(&folder_of(&file));
    let (prog, unused) = match as_written(&tree, &file) {
        Ok((prog, unused)) => (Arc::new(prog), unused),
        Err(wrong) => return wrong.ends(),
    };
    say_unused(unused);
    // The program's own look, which the server reads as it is served.
    let _ = tree.read(LOOK);
    let log = format!("{file}.log");
    let operator_token = new_token();
    if args.has("--fresh") {
        if let Some(other) =
            ["--at", "--take-over"].into_iter().find(|flag| args.has(flag) || args.value(flag).is_some())
        {
            return End::Usage(Usage(format!(
                "--fresh starts with an empty log, and {other} with the one that is there"
            )));
        }
        if let Err(why) = emptied(&prog, Path::new(&log)) {
            return End::Failed(why);
        }
    }
    // `--at`: the state as it was at an instant, read from the log without taking it, and a world that runs nothing.
    if let Some(text) = args.value("--at") {
        let Some(at) = read_instant(text, local_zone()) else {
            return End::Usage(Usage(format!(
                "--at takes an instant such as 2026-12-05T10:00:00Z, and {text} is not one"
            )));
        };
        // The state at an instant is folded from one log, and a server that hosts several nodes keeps one for each.
        match logs_of(Path::new(&log)) {
            Ok((_, logs)) if logs.len() > 1 => {
                let nodes: Vec<String> = logs.into_iter().filter_map(|(node, _)| node).collect();
                return End::Failed(format!(
                    "{log} holds the logs of the nodes {}, and --at shows the log of one: skelpy why says what changed a value in them all, and when",
                    nodes.join(", ")
                ));
            }
            Ok(_) => {}
            Err(why) => return End::Failed(why),
        }
        let open = Open(Arc::new({
            let (log, slow) = (log.clone(), args.has("--slow"));
            move |prog, _, _| world_at(prog, &log, at, slow)
        }));
        let world = match (open.0)(&prog, None, 0) {
            Ok(world) => world,
            Err(why) => return End::Failed(why),
        };
        // A world shown as it was at an instant runs nothing, so it is no node of a cluster: it sends and takes nothing.
        let opts = Options {
            named: format!("skelpy dev {file}"),
            files: Files(Arc::new(DiskTree::new(folder_of(&file)))),
            slow: args.has("--slow"),
            at: Some(at),
            port,
            hostname: Some(args.value("--host").unwrap_or("127.0.0.1").to_string()),
            operator_token,
            ..Options::default()
        };
        return served(vec![world], opts, None, Some(Watch { file, seen: tree.seen(), check: None, open }));
    }
    let dir = folder_of(&file);
    let opts = Options {
        named: format!("skelpy dev {file}"),
        files: Files(Arc::new(DiskTree::new(&dir))),
        log: Some(log.into()),
        slow: args.has("--slow"),
        port,
        hostname: Some(args.value("--host").unwrap_or("127.0.0.1").to_string()),
        operator_token,
        ..Options::default()
    };
    // A path of the program's data, an SQLite file, is read beside its log, which `dev` keeps beside the program; and
    // the operator's keys, `{ "keys": [{ "id", "secret", "active" }] }`, for `skelpy call --remote`, are beside it too.
    // They are never in the program a server carries.
    let started = Started {
        data: dir.clone(),
        keys: dir.join("sky.operator.json"),
        take_over: args.has("--take-over"),
        watched: Some((file, tree.seen())),
    };
    launch(&prog, opts, started)
}

// An empty log in the place of the one that is there, which is kept beside it, as a restore keeps the log it takes the
// place of: its people's keys stay the log's. A folder that holds the logs of several nodes, as a server on several
// cores keeps them, has each emptied, and they are kept together, as a restore keeps them.
fn emptied(prog: &Arc<Program>, log: &Path) -> Result<(), String> {
    if !log.exists() {
        return Ok(());
    }
    let (cluster, logs) = logs_of(log)?;
    let empties: Vec<std::path::PathBuf> =
        logs.iter().map(|(_, log)| Path::new(&format!("{}.empty", log.display())).to_path_buf()).collect();
    let away = || {
        empties.iter().try_for_each(|empty| match std::fs::remove_dir_all(empty) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {why}", empty.display())),
            _ => Ok(()),
        })
    };
    away()?;
    for empty in &empties {
        drop(opened(prog, &empty.to_string_lossy(), None, Taking::Free, None)?);
    }
    let kept = put_back(cluster.as_ref(), log, &logs, &empties);
    away()?;
    match kept? {
        Kept::Nothing => {}
        Kept::Log(kept) => {
            eprintln!("skelpy dev: the log is empty; the one that was there is kept in {}", kept.path.display());
        }
        Kept::Logs(kept) => {
            eprintln!("skelpy dev: the logs are empty; those that were there are kept in {}", kept.display());
        }
    }
    Ok(())
}

// The stylesheet of a program, beside it.
const LOOK: &str = "app.css";

// A world of a program as its log was at an instant, read without taking the log; a program with no log yet is shown as
// it starts.
fn world_at(prog: &Arc<Program>, log: &str, at: i64, slow: bool) -> Result<World, String> {
    let mut world = if Path::new(log).exists() {
        World::reading(prog, Path::new(log)).map_err(|why| why.join("\n"))?
    } else {
        World::new(prog.clone(), Ids::Random)
    };
    world.rewind(at)?;
    world.dev = Dev { causes: true, audits: true, slow };
    Ok(world)
}

// What a change of a program is held to before the one that runs closes the log.
type Check = Box<dyn Fn(&Arc<Program>) -> Result<(), String> + Send>;

// A program watched while it is served: its file, what it was read from, what a change of it is held to, and how it is
// opened.
struct Watch {
    file: String,
    seen: Seen,
    check: Option<Check>,
    open: Open,
}

// The imports that nothing uses yet, which the program runs with: `check` and `build` refuse them.
fn say_unused(unused: Option<String>) {
    if let Some(said) = unused {
        eprintln!("{said}\nskelpy dev: the program runs with this, and skelpy build refuses it");
    }
}

// How often the files are looked at, and how long a change is left to settle, as an editor that saves many files or a
// tool that writes them one after another.
const LOOKED_EVERY: Duration = Duration::from_millis(200);
const SETTLED: Duration = Duration::from_millis(50);

impl Watch {
    // The program swapped each time what its files hold changes: one with a mistake is said, on the terminal and in the
    // windows, and the one before goes on until it is mended.
    fn follow(mut self, running: &Running) {
        let look = folder_of(&self.file).join(LOOK);
        // What the program that runs was read from, which one written back as it was is again.
        let mut runs = self.seen.clone();
        let mut wrong = false;
        loop {
            let began = Instant::now();
            let holds = self.seen.holds();
            // Looking at the files of a large program takes no more than a small part of the time.
            std::thread::sleep(if holds { LOOKED_EVERY.max(began.elapsed() * 20) } else { SETTLED });
            if holds {
                continue;
            }
            let tree = Watched::new(&folder_of(&self.file));
            let made = as_written(&tree, &self.file);
            let _ = tree.read(LOOK);
            self.seen = tree.seen();
            let done = made.map_err(Wrong::said).and_then(|(prog, unused)| {
                let prog = Arc::new(prog);
                say_unused(unused);
                if runs.same_but(&self.seen, &look) {
                    return Ok(None);
                }
                if let Some(check) = &self.check {
                    check(&prog)?;
                }
                let open = self.open.clone();
                running.swap(move |lock| (open.0)(&prog, lock, 0))?;
                Ok(Some(()))
            });
            match done {
                Ok(swapped) => {
                    let restyled = runs.held(&look) != self.seen.held(&look);
                    runs = self.seen.clone();
                    if swapped.is_some() {
                        println!("skelpy dev: {} changed, and runs as it is written", self.file);
                    } else {
                        if wrong {
                            println!("skelpy dev: {} is as it runs", self.file);
                            running.mistaken(String::new());
                        }
                        if restyled {
                            running.say_again();
                        }
                    }
                    wrong = false;
                }
                Err(said) => {
                    eprintln!("{said}\nskelpy dev: the program before goes on until this is mended");
                    running.mistaken(said);
                    wrong = true;
                }
            }
        }
    }
}

/// What a server that runs is started with besides its options: the folder of its data, the file of the operator's
/// keys, whether it takes the place of the server that holds its log, and, for `skelpy dev`, the program's file and
/// what it was read from, which is watched.
pub struct Started {
    pub data: std::path::PathBuf,
    pub keys: std::path::PathBuf,
    pub take_over: bool,
    pub watched: Option<(String, Seen)>,
}

/// A program served on its log, as `skelpy dev` and a built server start one: the nodes of the cluster the environment
/// names that this server hosts, each on its log, or the server that takes over the log, or the one that opens it; with
/// its clock started, until the process ends.
pub fn launch(prog: &Arc<Program>, mut opts: Options, started: Started) -> End {
    let log = opts.log.clone().unwrap_or_default();
    // The cluster this server hosts nodes of, from the environment the operator gives it and the folder of its log.
    let cluster = Cluster::of_log(|name| std::env::var(name).ok(), &log);
    // A server alone on several cores says so in the folder, before it writes the first of its logs there.
    let kept = cluster.and_then(|cluster| match &cluster {
        Some(held) => held.begin(prog, &log).map(|()| cluster),
        None => Ok(cluster),
    });
    opts.cluster = match kept {
        Ok(cluster) => cluster,
        Err(why) => return End::Failed(why),
    };
    let nodes = opts.hosted().len();
    // What the server is started with is read before a server that runs is asked for the log, so a mistake of it leaves
    // that one running.
    let keys = match operator_keys(&started.keys) {
        Ok(keys) => keys,
        Err(why) => return End::Failed(why),
    };
    let begun = if started.take_over {
        take_over(prog, &mut opts)
    } else {
        let free = (0..nodes).map(|at| node_opened(prog, &log, opts.cluster.as_ref(), at, Taking::Free));
        free.collect::<Result<Vec<World>, String>>().map(|worlds| (worlds, None))
    };
    let (worlds, old) = match begun {
        Ok(begun) => begun,
        Err(why) => {
            // The program does not read the log, which one that is still being written may do without.
            let unread = started.watched.is_some()
                && (0..nodes).filter_map(|at| opts.log_of(at)).any(|log| World::reading(prog, &log).is_err());
            let other = "\nskelpy dev --fresh starts with an empty log, and keeps this one beside it";
            return End::Failed(why + if unread { other } else { "" });
        }
    };
    // A built server is embedded, and says no cause: what a patch says of who called is for the one who writes.
    let dev = Dev { causes: !opts.embedded, audits: !opts.embedded, slow: opts.slow };
    let ready = {
        let data = started.data;
        move |mut world: World, keys: Vec<OperatorKey>| -> World {
            world.dev = dev;
            world.outside.data_dir.clone_from(&data);
            world.set_operator_keys(keys);
            world.start_clock(wall_clock);
            world
        }
    };
    let mut worlds: Vec<World> = worlds.into_iter().map(|world| ready(world, keys.clone())).collect();
    // What the program needs of its environment and is not given is the same for each of its nodes, and said once.
    if let Some(world) = worlds.first_mut() {
        world.say_unset();
    }
    // Opened again with the program as it changes, and with the one that runs once the disk refused a write.
    let open = Open(Arc::new({
        let (log, cluster) = (log.clone(), opts.cluster.clone());
        move |prog, lock, at| {
            let keys = operator_keys(&started.keys)?;
            let taking = lock.map_or(Taking::Free, Taking::Held);
            Ok(ready(node_opened(prog, &log, cluster.as_ref(), at, taking)?, keys))
        }
    }));
    opts.open = Some(open.clone());
    if opts.cluster.is_some() && started.watched.is_some() {
        eprintln!(
            "skelpy dev: the nodes of a cluster, as the cores of a server, run the program they were started with: stop it and start it to run another"
        );
    }
    let watch = started.watched.filter(|_| opts.cluster.is_none()).map(|(file, seen)| Watch {
        file,
        seen,
        // What the log holds that the program would lose is said before the one that runs closes the log.
        check: Some(Box::new(move |prog| {
            let shown = log.to_string_lossy();
            World::reading(prog, &log).map(|_| ()).map_err(|why| refused(prog, &shown, why).join("\n"))
        })),
        open,
    });
    served(worlds, opts, old, watch)
}

// The worlds of the nodes a server hosts served, with TLS when the deployment gives a certificate, until the process
// ends, in place of the server that gave it its logs, its program watched when it is written meanwhile.
fn served(worlds: Vec<World>, mut opts: Options, old: Option<OldServer>, watch: Option<Watch>) -> End {
    opts.tls = match TlsFiles::of_env(|name| std::env::var(name).ok()) {
        Ok(tls) => tls,
        Err(why) => return End::Failed(why),
    };
    opts.trust_proxy = std::env::var("SKELPY_TRUST_PROXY").is_ok_and(|said| said == "1");
    let server = match serve(worlds, opts, old) {
        Ok(server) => server,
        Err(why) => return End::Failed(why),
    };
    if let Some(watch) = watch {
        let running = server.running();
        let watching = std::thread::Builder::new().name("skelpy-watch".into()).stack_size(skelpy_runtime::THREAD_STACK);
        if let Err(why) = watching.spawn(move || watch.follow(&running)) {
            return End::Failed(format!("no thread to watch the program on: {why}"));
        }
    }
    server.wait()
}

// The zone of this machine, by its name, as the system says it: `TZ`, or where `/etc/localtime` leads; UTC else.
fn local_zone() -> Zone {
    if let Ok(zone) = std::env::var("TZ")
        && let Some(zone) = Zone::of(zone.trim_start_matches(':'))
    {
        return zone;
    }
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|target| target.to_string_lossy().split_once("zoneinfo/").and_then(|(_, zone)| Zone::of(zone)))
        .unwrap_or(Zone::UTC)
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

// How a server has the lock of its log.
pub(crate) enum Taking {
    /// It takes it, once a command that writes to the log is done.
    Free,
    /// The server that held it gave it to this one.
    Given,
    /// It holds it, as one that swaps its program does.
    Held(Arc<Lock>),
}

/// A program opened on its log, as a node of a cluster when it is one, whose rows are checked against the list of nodes:
/// a node does not move rows. A server gives its clock.
pub(crate) fn opened(
    prog: &Arc<Program>,
    log: &str,
    node: Option<(&Cluster, &str)>,
    taking: Taking,
    clock: Option<fn() -> i64>,
) -> Result<World, String> {
    let mut made = match node {
        Some((cluster, own)) => {
            World::on_node(prog.clone(), Ids::Random, Arc::new(cluster.placed(prog, own)?), None, None)
        }
        None => World::new(prog.clone(), Ids::Random),
    };
    // What a server says of its log as it opens it has its time.
    made.logs.clock = clock;
    let path = Path::new(log);
    let world = match taking {
        Taking::Free => made.on_log(path, OPENS),
        Taking::Given => made.on_given(path, OPENS),
        Taking::Held(lock) => made.on_locked(path, lock),
    };
    let world = world.map_err(|why| refused(prog, log, why).join("\n"))?;
    match world.misplaced() {
        Some(away) => {
            Err(format!("{away}: a node does not move rows, so give it the list of nodes the log was written with"))
        }
        None => Ok(world),
    }
}

// The world of one of the nodes a server hosts, by which of them it is, opened on its log in the folder of the
// server's; of the server itself, when it is no node of a cluster.
fn node_opened(
    prog: &Arc<Program>,
    log: &Path,
    cluster: Option<&Cluster>,
    at: usize,
    taking: Taking,
) -> Result<World, String> {
    let node = match cluster {
        Some(cluster) => {
            let own = cluster.hosted().get(at).ok_or_else(|| format!("the server hosts no node {at}"))?;
            Some((cluster, own.as_str()))
        }
        None => None,
    };
    let log = node.map_or_else(|| log.to_path_buf(), |(cluster, own)| cluster.log_of(log, own));
    opened(prog, &log.to_string_lossy(), node, taking, Some(wall_clock))
}

// A new version that takes the place of the server that holds the log (docs/design/updates.md): checked against the
// log as it is, given the log by the old one once that one has answered what it was asked, and on the same port. A
// version that would lose something of the log stops before the old one knows of it, and one that cannot open the log
// gives it back, so the old one goes on, as it does when this process ends before the old one is told, by `serve`, that
// it is done. It keeps the token of the old one, so a request of this machine's operator the old one sends on to it is
// taken. With no server holding the log, it starts as any server does. A server that hosts several nodes is given the
// log of each, by the server that hosts them, which says of itself in the lock of each.
fn take_over(prog: &Arc<Program>, opts: &mut Options) -> Result<(Vec<World>, Option<OldServer>), String> {
    let folder = opts.log.clone().unwrap_or_default();
    let logs: Vec<std::path::PathBuf> = (0..opts.hosted().len()).filter_map(|at| opts.log_of(at)).collect();
    let all = |taking: fn() -> Taking| {
        let worlds = (0..logs.len()).map(|at| node_opened(prog, &folder, opts.cluster.as_ref(), at, taking()));
        worlds.collect::<Result<Vec<World>, String>>()
    };
    let Some((first, held)) = logs.first().and_then(|log| Some((log, serving(log, OPENS)?))) else {
        return all(|| Taking::Free).map(|worlds| (worlds, None));
    };
    let shown = first.display();
    let Some(port) = held.port else {
        return Err(format!("{shown} is open in process {}; try again when it is done", held.pid));
    };
    if port != opts.port {
        return Err(format!("the server that holds {shown} listens on port {port}: take over on that port"));
    }
    // What a log holds that this version would lose, said before anything is asked of the old one.
    for log in &logs {
        World::reading(prog, log).map_err(|why| refused(prog, &log.to_string_lossy(), why).join("\n"))?;
    }
    let mut old = OldServer::reach(&held, &first.to_string_lossy())?;
    old.let_go()?;
    // A log that does not open leaves this process with none of them, before the old one is told to take them back.
    match all(|| Taking::Given) {
        Ok(mut worlds) => {
            for world in &mut worlds {
                world.server_log(format!(
                    "this server took the log over from process {}, at event {}",
                    held.pid,
                    world.seq()
                ));
            }
            opts.operator_token = held.token.unwrap_or_default();
            Ok((worlds, Some(old)))
        }
        Err(why) => {
            old.resume()?;
            Err(why)
        }
    }
}

// The operator's keys in a file, when it is there.
fn operator_keys(path: &Path) -> Result<Vec<OperatorKey>, String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(Vec::new()) };
    let shown = path.display();
    let Json::Object(fields) = parse_json(&text).map_err(|why| format!("{shown} is {why}"))? else {
        return Err(format!("{shown} does not hold an object"));
    };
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
