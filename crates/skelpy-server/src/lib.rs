//! The server of a Skelpy program (docs/design/foundation.md, "The parts"): its transports, the identity of who
//! calls, its routes, the operator, the gates, and the hand-over of `--take-over`.
//!
//! One thread holds the world and runs what each request and each window asks of it, one after another
//! (`host`); the network is served by tasks of their own, which read, write, and wait without holding it.

mod cluster;
pub mod hand;
mod host;
mod live;
pub mod page;
mod routes;
mod tls;

pub use cluster::Cluster;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use skelpy_core::package::{MapTree, Tree};
use skelpy_runtime::world::World;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize};
pub use tls::TlsFiles;

/// How a server is started.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The program's file, as `dev` names it in the line it says when it starts.
    pub file: Option<String>,
    /// What the server reads beside the program: its `app.css`, and the files its views import, from its folder, or
    /// from what a built server carries.
    pub files: Files,
    /// The log, when the world keeps one: a server with none has no operator's route from this machine.
    pub log: Option<PathBuf>,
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
    /// The cluster this server is a node of, when it is one.
    pub cluster: Option<Cluster>,
    /// The certificate TLS is served with, when the deployment gives one.
    pub tls: Option<TlsFiles>,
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

/// The program a server runs, for `skelpy dev`, which swaps it as it is written.
#[derive(Clone)]
pub struct Running {
    handle: host::Handle,
    holder: Arc<str>,
}

impl Running {
    /// The program swapped for the one `open` opens the log with, the windows staying as they are.
    ///
    /// # Errors
    /// Why the log was not opened with it, and the program before goes on.
    pub fn swap(&self, open: impl FnOnce() -> Result<World, String> + Send + 'static) -> Result<(), String> {
        let holder = self.holder.clone();
        self.done(move |host| host.swap(open, &holder)).unwrap_or_else(|| Err("the server stops".into()))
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

/// A world served: its thread started, and the server listening, which says where on its first line.
///
/// # Errors
/// When the address cannot be listened on.
pub fn serve(world: World, opts: Options) -> Result<Server, String> {
    let host = opts.hostname.clone();
    let bind = match host.as_deref() {
        None => "0.0.0.0".to_string(),
        Some(name) if name.contains(':') => format!("[{name}]"),
        Some("localhost") => "127.0.0.1".to_string(),
        Some(name) => name.to_string(),
    };
    let listener = listen(&format!("{bind}:{}", opts.port), opts.port)?;
    let port = listener.local_addr().map_err(|why| why.to_string())?.port();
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
    let (where_, reach) = addresses(host.as_deref(), port, if tls.is_some() { "https" } else { "http" });
    // The log's holder says where the operator's route answers on this machine, with the token it takes, and the port
    // on which this server gives the log to a new version.
    let holder = format!(
        "{{\"pid\":{},\"port\":{port},\"token\":\"{}\"{}}}",
        std::process::id(),
        opts.operator_token,
        control_port.map(|control| format!(",\"control\":{control}")).unwrap_or_default()
    );
    world.announce(&holder)?;
    // A built server is named by itself, and `skelpy dev` by the program it serves while it is written.
    println!(
        "{}{}{}{} on {where_}",
        if opts.embedded { "skelpy" } else { "skelpy dev" },
        opts.file.as_deref().map(|file| format!(" {file}")).unwrap_or_default(),
        if opts.slow { " --slow" } else { "" },
        if opts.at.is_some() { " --at" } else { "" },
    );
    let link = match opts.cluster.clone() {
        Some(cluster) => {
            let call_wait = world.program().longest_outside_wait_ms();
            Some(Arc::new(cluster::Link::new(cluster, call_wait)?))
        }
        None => None,
    };
    let opts = Arc::new(opts);
    let handle = host::start(world, opts.clone(), runtime.handle().clone(), link.clone());
    // A node hands its messages to the nodes of their effects' domains; a world shown at an instant runs nothing.
    if let Some(link) = &link
        && opts.at.is_none()
    {
        let _entered = runtime.enter();
        cluster::start_sender(link.clone(), handle.clone());
    }
    let running = Running { handle: handle.clone(), holder: holder.as_str().into() };
    let shared = Arc::new(routes::Shared {
        handle,
        opts,
        warned_plain: AtomicBool::new(false),
        hand: tokio::sync::watch::Sender::new(hand::Hand::Serving),
        stop: std::sync::Mutex::new(None),
        passing: AtomicUsize::new(0),
        reach,
        holder,
        cluster: link,
        tls,
    });
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let accepting = shared.clone();
    let listening = runtime.spawn(async move {
        let Ok(listener) = tokio::net::TcpListener::from_std(listener) else { return };
        tokio::pin!(stopped);
        loop {
            tokio::select! {
                _ = &mut stopped => return,
                accepted = listener.accept() => {
                    let Ok((stream, peer)) = accepted else { continue };
                    let _ = stream.set_nodelay(true);
                    tokio::spawn(connection(accepting.clone(), stream, peer));
                }
            }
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
        Some("127.0.0.1" | "localhost") => format!("{scheme}://localhost:{port}, this machine only"),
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

// A connection, over TLS when the server serves it, its requests answered one after another, and upgraded when one is
// a window's socket. A client that does not finish its handshake in time is let go.
async fn connection(shared: Arc<routes::Shared>, stream: tokio::net::TcpStream, peer: SocketAddr) {
    match shared.tls.clone() {
        Some(tls) => {
            let Ok(Ok(stream)) = tokio::time::timeout(tls::HANDSHAKE, tls.acceptor.accept(stream)).await else {
                return;
            };
            answer_on(shared, stream, peer).await;
        }
        None => answer_on(shared, stream, peer).await,
    }
}

async fn answer_on<S>(shared: Arc<routes::Shared>, stream: S, peer: SocketAddr)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service = service_fn(move |req| {
        let shared = shared.clone();
        async move { Ok::<_, std::convert::Infallible>(routes::answer(shared, req, peer).await) }
    });
    let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).with_upgrades().await;
}
