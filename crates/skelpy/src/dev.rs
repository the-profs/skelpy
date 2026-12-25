//! `skelpy dev`: a program served while it is written, on this machine, its log beside it.

use crate::End;
use crate::args::{Kind, Parsed, Usage, flag_value};
use crate::check::{Wrong, as_written, entry_given, folder_of};
use crate::operate::OPENS;
use crate::site::refused;
use crate::watch::{Seen, Watched};
use skelpy_core::check::program::Program;
use skelpy_core::package::Tree;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::zones::{Zone, read_instant};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::log::lock::{Lock, serving};
use skelpy_runtime::log::restore::restore;
use skelpy_runtime::world::operator::OperatorKey;
use skelpy_runtime::world::serve::{new_token, wall_clock};
use skelpy_runtime::world::{Dev, Ids, World};
use skelpy_server::hand::OldServer;
use skelpy_server::{Cluster, Files, Open, Options, Running, TlsFiles, serve};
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
        if let Err(why) = emptied(&prog, &log) {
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
        let open = Open(Arc::new({
            let (log, slow) = (log.clone(), args.has("--slow"));
            move |prog, _| world_at(prog, &log, at, slow)
        }));
        let world = match (open.0)(&prog, None) {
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
        return served(world, opts, None, Some(Watch { file, seen: tree.seen(), check: None, open }));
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
// place of: its people's keys stay the log's.
fn emptied(prog: &Arc<Program>, log: &str) -> Result<(), String> {
    if !Path::new(log).exists() {
        return Ok(());
    }
    let empty = format!("{log}.empty");
    let away = || match std::fs::remove_dir_all(&empty) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(format!("{empty}: {why}")),
        _ => Ok(()),
    };
    away()?;
    drop(opened(prog, &empty, None, Taking::Free, None)?);
    let replaced = restore(Path::new(log), Path::new(&empty));
    away()?;
    if let Some(replaced) = replaced? {
        eprintln!("skelpy dev: the log is empty; the one that was there is kept in {}", replaced.path.display());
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
                running.swap(move |lock| (open.0)(&prog, lock))?;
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

/// A program served on its log, as `skelpy dev` and a built server start one: a node of the cluster the environment
/// names, or the server that takes over the log, or the one that opens it; with its clock started, until the process
/// ends.
pub fn launch(prog: &Arc<Program>, mut opts: Options, started: Started) -> End {
    let log = opts.log.clone().map(|log| log.to_string_lossy().into_owned()).unwrap_or_default();
    // The cluster this server is a node of, from the environment the operator gives it.
    let cluster = match Cluster::of_env(|name| std::env::var(name).ok()) {
        Ok(cluster) => cluster,
        Err(why) => return End::Failed(why),
    };
    // What the server is started with is read before a server that runs is asked for the log, so a mistake of it leaves
    // that one running.
    let keys = match operator_keys(&started.keys) {
        Ok(keys) => keys,
        Err(why) => return End::Failed(why),
    };
    let begun = if started.take_over {
        take_over(prog, &log, &mut opts, cluster.as_ref())
    } else {
        opened(prog, &log, cluster.as_ref(), Taking::Free, Some(wall_clock)).map(|world| (world, None))
    };
    let (world, old) = match begun {
        Ok(begun) => begun,
        Err(why) => {
            // The program does not read the log, which one that is still being written may do without.
            let unread = started.watched.is_some() && World::reading(prog, Path::new(&log)).is_err();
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
    let mut world = ready(world, keys);
    world.say_unset();
    // Opened again with the program as it changes, and with the one that runs once the disk refused a write.
    let open = Open(Arc::new({
        let (log, cluster) = (log.clone(), cluster.clone());
        move |prog, lock| {
            let keys = operator_keys(&started.keys)?;
            let taking = lock.map_or(Taking::Free, Taking::Held);
            Ok(ready(opened(prog, &log, cluster.as_ref(), taking, Some(wall_clock))?, keys))
        }
    }));
    opts.open = Some(open.clone());
    if cluster.is_some() && started.watched.is_some() {
        eprintln!(
            "skelpy dev: a node of a cluster runs the program it was started with: stop it and start it to run another"
        );
    }
    let watch = started.watched.filter(|_| cluster.is_none()).map(|(file, seen)| Watch {
        file,
        seen,
        // What the log holds that the program would lose is said before the one that runs closes the log.
        check: Some(Box::new(move |prog| {
            World::reading(prog, Path::new(&log)).map(|_| ()).map_err(|why| refused(prog, &log, why).join("\n"))
        })),
        open,
    });
    opts.cluster = cluster;
    served(world, opts, old, watch)
}

// The world served, with TLS when the deployment gives a certificate, until the process ends, in place of the server
// that gave it its log, its program watched when it is written meanwhile.
fn served(world: World, mut opts: Options, old: Option<OldServer>, watch: Option<Watch>) -> End {
    opts.tls = match TlsFiles::of_env(|name| std::env::var(name).ok()) {
        Ok(tls) => tls,
        Err(why) => return End::Failed(why),
    };
    opts.trust_proxy = std::env::var("SKELPY_TRUST_PROXY").is_ok_and(|said| said == "1");
    let server = match serve(world, opts, old) {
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
    cluster: Option<&Cluster>,
    taking: Taking,
    clock: Option<fn() -> i64>,
) -> Result<World, String> {
    let mut made = match cluster {
        Some(cluster) => World::on_node(prog.clone(), Ids::Random, Arc::new(cluster.placed(prog)?), None, None),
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

// A new version that takes the place of the server that holds the log (docs/design/updates.md): checked against the
// log as it is, given the log by the old one once that one has answered what it was asked, and on the same port. A
// version that would lose something of the log stops before the old one knows of it, and one that cannot open the log
// gives it back, so the old one goes on, as it does when this process ends before the old one is told, by `serve`, that
// it is done. It keeps the token of the old one, so a request of this machine's operator the old one sends on to it is
// taken. With no server holding the log, it starts as any server does.
fn take_over(
    prog: &Arc<Program>,
    log: &str,
    opts: &mut Options,
    cluster: Option<&Cluster>,
) -> Result<(World, Option<OldServer>), String> {
    let Some(held) = serving(Path::new(log), OPENS) else {
        return opened(prog, log, cluster, Taking::Free, Some(wall_clock)).map(|world| (world, None));
    };
    let Some(port) = held.port else {
        return Err(format!("{log} is open in process {}; try again when it is done", held.pid));
    };
    if port != opts.port {
        return Err(format!("the server that holds {log} listens on port {port}: take over on that port"));
    }
    // What the log holds that this version would lose, said before anything is asked of the old one.
    World::reading(prog, Path::new(log)).map_err(|why| refused(prog, log, why).join("\n"))?;
    let mut old = OldServer::reach(&held, log)?;
    old.let_go()?;
    match opened(prog, log, cluster, Taking::Given, Some(wall_clock)) {
        Ok(mut world) => {
            world.server_log(format!(
                "this server took the log over from process {}, at event {}",
                held.pid,
                world.seq()
            ));
            opts.operator_token = held.token.unwrap_or_default();
            Ok((world, Some(old)))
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
