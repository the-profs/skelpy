//! The server of a Skelpy program (docs/design/foundation.md, "The parts"): its transports, the identity of who
//! calls, its routes, the operator, the gates, and the hand-over of `--take-over`.
//!
//! One thread holds the world and runs what each request and each window asks of it, one after another
//! (`host`); the network is served by tasks of their own, which read, write, and wait without holding it. A server
//! that hosts several nodes of its program has a world and a thread for each (`cluster`).

mod cluster;
mod compiled;
mod connection;
pub mod hand;
mod host;
mod live;
mod nodes;
pub mod page;
mod routes;
mod tls;

use hand::OldServer;
pub use nodes::{Cluster, Kept, Logs, asked_at, copies_in, logs_in, put_back};
use skelpy_core::check::program::Program;
use skelpy_core::package::{MapTree, Tree};
use skelpy_runtime::log::lock::Lock;
use skelpy_runtime::world::World;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize};
pub use tls::TlsFiles;

/// How a server is started.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// What is served, as the line it says when it starts names it: `skelpy dev app.sky`, or a built server's program and
    /// its version, `notes 0.1.0`.
    pub named: String,
    /// What the server reads beside the program: its `app.css`, and the files its views import, from its folder, or
    /// from what a built server carries.
    pub files: Files,
    /// The log, when the world keeps one: a server with none has no operator's route from this machine. A server that
    /// hosts several nodes keeps the log of each in a folder of its name inside it (`Cluster::log_of`).
    pub log: Option<PathBuf>,
    /// How the log of a node is opened with a program: again with the one that runs, after a write the disk refused.
    pub open: Option<Open>,
    /// Whether the windows are sent frames as a slow network would, `--slow`.
    pub slow: bool,
    /// The instant the world is shown as it was at, `--at`: a world not running, whose clock does not start.
    pub at: Option<i64>,
    /// The port to listen on; 0 for any free one.
    pub port: u16,
    /// The address to listen on: every one when none.
    pub hostname: Option<String>,
    /// Whether this is a built server, which says no cause and asks no window for an audit.
    pub embedded: bool,
    /// Whether a proxy in front of this server is trusted to say the address and the scheme of who asked,
    /// `SKELPY_TRUST_PROXY=1`.
    pub trust_proxy: bool,
    /// The token the operator's route takes from this machine, written in the log's lock, which only its user reads.
    pub operator_token: String,
    /// The cluster this server hosts nodes of, when its program runs on many.
    pub cluster: Option<Cluster>,
    /// The certificate TLS is served with, when the deployment gives one.
    pub tls: Option<TlsFiles>,
}

/// How a program is opened on the log of a node the server hosts, by which of them it is, given the log's lock when
/// this process holds it.
#[derive(Clone)]
pub struct Open(pub Arc<Opening>);

/// What `Open` holds.
pub type Opening = dyn Fn(&Arc<Program>, Option<Arc<Lock>>, usize) -> Result<World, String> + Send + Sync;

impl Options {
    /// The nodes this server hosts, each by its name when the program runs on many: one with none, on a server alone.
    #[must_use]
    pub fn hosted(&self) -> Vec<Option<&str>> {
        match &self.cluster {
            Some(cluster) => cluster.hosted().iter().map(|name| Some(name.as_str())).collect(),
            None => vec![None],
        }
    }

    /// Where one of the nodes this server hosts keeps its log, when the server keeps one.
    #[must_use]
    pub fn log_of(&self, at: usize) -> Option<PathBuf> {
        let log = self.log.as_ref()?;
        Some(match &self.cluster {
            Some(cluster) => cluster.log_of(log, cluster.hosted().get(at)?),
            None => log.clone(),
        })
    }
}

impl std::fmt::Debug for Open {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Open")
    }
}

/// The files beside a program, as a server reads them: a folder on the disk, or the files a built server carries.
#[derive(Clone)]
pub struct Files(pub Arc<dyn Tree + Send + Sync>);

impl Default for Files {
    fn default() -> Files {
        Files(Arc::new(MapTree::default()))
    }
}

impl std::fmt::Debug for Files {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Files")
    }
}

/// A server listening.
pub struct Server {
    /// The port it listens on.
    pub port: u16,
    runtime: tokio::runtime::Runtime,
    running: Running,
}

/// The program a server runs, for `skelpy dev`, which swaps it as it is written: a server of one node.
#[derive(Clone)]
pub struct Running {
    handle: host::Handle,
}

impl Running {
    /// The program swapped for the one `open` opens the log with, given its lock when the server keeps one, the windows
    /// staying as they are.
    ///
    /// # Errors
    /// Why the log was not opened with it, and the program before goes on.
    pub fn swap(
        &self,
        open: impl FnOnce(Option<Arc<Lock>>) -> Result<World, String> + Send + 'static,
    ) -> Result<(), String> {
        self.done(move |host| host.swap(open)).unwrap_or_else(|| Err("the server stops".into()))
    }

    /// What is wrong with the program as it is written now, said in every window until it is said to be nothing.
    pub fn mistaken(&self, said: String) {
        self.handle.tell(move |host| host.mistaken(said));
    }

    /// Each window asked to say again where it is, which has it load a page whose stylesheet changed.
    pub fn say_again(&self) {
        self.handle.tell(host::Host::say_again);
    }

    // A job of the world waited for on a thread that is not the network's.
    fn done<R: Send + 'static>(&self, job: impl FnOnce(&mut host::Host) -> R + Send + 'static) -> Option<R> {
        let (answer, answered) = std::sync::mpsc::channel();
        self.handle.tell(move |host| {
            let _ = answer.send(job(host));
        });
        answered.recv().ok()
    }
}

impl Server {
    /// The program it runs.
    #[must_use]
    pub fn running(&self) -> Running {
        self.running.clone()
    }

    /// Serves until the process ends.
    pub fn wait(self) -> ! {
        self.runtime.block_on(std::future::pending::<()>());
        unreachable!("a server serves until the process ends")
    }
}

// The way of each node a server hosts to the others: on their threads to those hosted here.
fn ways(
    opts: &Options,
    names: &[Option<String>],
    here: &Arc<cluster::Here>,
) -> Result<Vec<Option<Arc<cluster::Link>>>, String> {
    let mut links = Vec::new();
    for name in names {
        links.push(match (&opts.cluster, name) {
            (Some(cluster), Some(name)) => Some(Arc::new(cluster::Link::new(cluster.clone(), name, here.clone())?)),
            _ => None,
        });
    }
    Ok(links)
}

// The nodes a server hosts begin, once each has its way to the others: each gives the others what it holds, as it does
// after each turn that commits, and hands its messages to the nodes of their effects' domains, unless it is a world
// shown at an instant, which runs nothing.
fn begin(cores: &[routes::Core], runs: bool, runtime: &tokio::runtime::Runtime) {
    for core in cores {
        core.handle.tell_always(host::Host::meet);
    }
    for core in cores {
        if let Some(link) = &core.link
            && runs
        {
            let _entered = runtime.enter();
            cluster::start_sender(link.clone(), core.handle.clone());
        }
    }
}

/// The worlds of the nodes a server hosts served, one unless its options say several, in their order: the thread of
/// each started, and the server listening, which says where on its first line; in place of the server that gave its
/// logs to this one, `old`, when there is one, which is told so once nothing but its port is left to have.
///
/// # Errors
/// When the address cannot be listened on, or what the server is started with does not hold.
pub fn serve(mut worlds: Vec<World>, opts: Options, old: Option<OldServer>) -> Result<Server, String> {
    let names: Vec<Option<String>> = opts.hosted().into_iter().map(|name| name.map(str::to_string)).collect();
    if worlds.len() != names.len() {
        return Err(format!("the server hosts {} nodes, and was given {} worlds", names.len(), worlds.len()));
    }
    // The nodes hosted count at one door the sockets of an address and of a person, and the people an address brings.
    if let Some((first, others)) = worlds.split_first_mut() {
        for world in others {
            world.at_door(first.door());
        }
    }
    let host = opts.hostname.clone();
    let bind = match host.as_deref() {
        None => "0.0.0.0".to_string(),
        Some(name) if name.contains(':') => format!("[{name}]"),
        Some("localhost") => "127.0.0.1".to_string(),
        Some(name) => name.to_string(),
    };
    // The port on which a new version asks this server for its log, on this machine only, for a server that keeps one.
    let control = match (&opts.log, opts.at) {
        (Some(_), None) => Some(listen("127.0.0.1:0", 0)?),
        _ => None,
    };
    let control_port = match &control {
        Some(control) => Some(control.local_addr().map_err(|why| why.to_string())?.port()),
        None => None,
    };
    let tls = match &opts.tls {
        Some(files) => Some(Arc::new(tls::Served::new(files)?)),
        None => None,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("skelpy-net")
        .thread_stack_size(skelpy_runtime::THREAD_STACK)
        .build()
        .map_err(|why| why.to_string())?;
    let here = Arc::new(cluster::Here::new(opts.cluster.as_ref()));
    let links = ways(&opts, &names, &here)?;
    if let Some(mut old) = old {
        old.done()?;
    }
    let listener = listen(&format!("{bind}:{}", opts.port), opts.port)?;
    let port = listener.local_addr().map_err(|why| why.to_string())?.port();
    let (where_, reach) = addresses(host.as_deref(), port, if tls.is_some() { "https" } else { "http" });
    // The log's holder says where the operator's route answers on this machine, with the token it takes, and the port
    // on which this server gives the log to a new version.
    let holder = format!(
        "{{\"pid\":{},\"port\":{port},\"token\":\"{}\"{}}}",
        std::process::id(),
        opts.operator_token,
        control_port.map(|control| format!(",\"control\":{control}")).unwrap_or_default()
    );
    for world in &worlds {
        world.announce(&holder)?;
    }
    skelpy_runtime::said::out(format_args!(
        "{}{}{} on {where_}\n",
        opts.named,
        if opts.slow { " --slow" } else { "" },
        if opts.at.is_some() { " --at" } else { "" },
    ));
    let opts = Arc::new(opts);
    let mut cores = Vec::new();
    for (at, (world, link)) in worlds.into_iter().zip(links).enumerate() {
        let handle = host::start(world, opts.clone(), holder.clone(), runtime.handle().clone(), link.clone(), at);
        cores.push(routes::Core { handle, link });
    }
    here.host(names.iter().flatten().cloned().zip(cores.iter().cloned()).collect());
    begin(&cores, opts.at.is_none(), &runtime);
    let running = Running { handle: cores[0].handle.clone() };
    let shared = Arc::new(routes::Shared {
        cores,
        next: AtomicUsize::new(0),
        log: opts.log_of(0),
        opts,
        warned_plain: AtomicBool::new(false),
        hand: tokio::sync::watch::Sender::new(hand::Hand::Serving),
        stop: std::sync::Mutex::new(None),
        answering: AtomicUsize::new(0),
        reach,
        given: std::sync::Mutex::default(),
        tls,
        assets: std::sync::Mutex::default(),
    });
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let accepting = shared.clone();
    let listening = runtime.spawn(async move {
        if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
            connection::accept(accepting, listener, stopped).await;
        }
    });
    if let Ok(mut held) = shared.stop.lock() {
        *held = Some((stop, listening));
    }
    if let Some(control) = control {
        let shared = shared.clone();
        runtime.spawn(async move {
            if let Ok(control) = tokio::net::TcpListener::from_std(control) {
                hand::control(shared, control).await;
            }
        });
    }
    Ok(Server { port, runtime, running })
}

// Where a server listens, as it says it on its first line, and as the new version that takes its log over reaches it:
// its own address, or this machine's when it listens on every one.
fn addresses(host: Option<&str>, port: u16, scheme: &str) -> (String, String) {
    let where_ = match host {
        None | Some("0.0.0.0" | "::") => format!("{scheme}://localhost:{port} and every address of this machine"),
        Some("127.0.0.1" | "localhost") => format!("{scheme}://localhost:{port} for this machine only"),
        Some(name) if name.contains(':') => format!("{scheme}://[{name}]:{port}"),
        Some(name) => format!("{scheme}://{name}:{port}"),
    };
    let reach = match host {
        None | Some("0.0.0.0" | "::") => format!("127.0.0.1:{port}"),
        Some(name) if name.contains(':') => format!("[{name}]:{port}"),
        Some(name) => format!("{name}:{port}"),
    };
    (where_, reach)
}

// A socket listening at an address: a port another server just let go of is asked for again for a moment, as a new
// version that takes over listens once the old one stopped.
fn listen(address: &str, port: u16) -> Result<std::net::TcpListener, String> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        match std::net::TcpListener::bind(address) {
            Ok(listener) => {
                listener.set_nonblocking(true).map_err(|why| why.to_string())?;
                return Ok(listener);
            }
            Err(why) if why.kind() == std::io::ErrorKind::AddrInUse && std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(why) => return Err(format!("port {port} cannot be listened on: {why}")),
        }
    }
}
