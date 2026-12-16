//! The server of a Skelpy program (docs/design/foundation.md, "The parts"): its transports, the identity of who
//! calls, its routes, the operator, the gates, and the hand-over of `--take-over`.
//!
//! One thread holds the world and runs what each request and each window asks of it, one after another
//! (`host`); the network is served by tasks of their own, which read, write, and wait without holding it.

mod host;
mod live;
pub mod page;
mod routes;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use skelpy_runtime::world::World;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// How a server is started.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The program's file, as `dev` names it in the line it says when it starts.
    pub file: Option<String>,
    /// The program's folder: its `app.css`, and the files its views import.
    pub dir: PathBuf,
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
    /// The browser's runtime, served at `/runtime.js`.
    pub runtime: String,
    /// Whether a proxy in front of this server is trusted to say the address and the scheme of who asked,
    /// `SKELPY_TRUST_PROXY=1`.
    pub trust_proxy: bool,
    /// The token the operator's route takes from this machine, written in the log's lock, which only its user reads.
    pub operator_token: String,
}

/// A server listening.
pub struct Server {
    /// The port it listens on.
    pub port: u16,
    runtime: tokio::runtime::Runtime,
}

impl Server {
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
    let listener = std::net::TcpListener::bind(format!("{bind}:{}", opts.port))
        .map_err(|why| format!("port {} cannot be listened on: {why}", opts.port))?;
    let port = listener.local_addr().map_err(|why| why.to_string())?.port();
    listener.set_nonblocking(true).map_err(|why| why.to_string())?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("skelpy-net")
        .build()
        .map_err(|why| why.to_string())?;
    let where_ = match host.as_deref() {
        None | Some("0.0.0.0" | "::") => format!("http://localhost:{port} and every address of this machine"),
        Some("127.0.0.1" | "localhost") => format!("http://localhost:{port}, this machine only"),
        Some(name) if name.contains(':') => format!("http://[{name}]:{port}"),
        Some(name) => format!("http://{name}:{port}"),
    };
    println!(
        "skelpy dev{}{}{} on {where_}",
        opts.file.as_deref().map(|file| format!(" {file}")).unwrap_or_default(),
        if opts.slow { " --slow" } else { "" },
        if opts.at.is_some() { " --at" } else { "" },
    );
    let opts = Arc::new(opts);
    let handle = host::start(world, opts.clone());
    let shared = Arc::new(routes::Shared { handle, opts, warned_plain: AtomicBool::new(false) });
    runtime.spawn(async move {
        let Ok(listener) = tokio::net::TcpListener::from_std(listener) else { return };
        loop {
            let Ok((stream, peer)) = listener.accept().await else { continue };
            let _ = stream.set_nodelay(true);
            let shared = shared.clone();
            tokio::spawn(connection(shared, stream, peer));
        }
    });
    Ok(Server { port, runtime })
}

// A connection, its requests answered one after another, and upgraded when one is a window's socket.
async fn connection(shared: Arc<routes::Shared>, stream: tokio::net::TcpStream, peer: SocketAddr) {
    let service = service_fn(move |req| {
        let shared = shared.clone();
        async move { Ok::<_, std::convert::Infallible>(routes::answer(shared, req, peer).await) }
    });
    let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).with_upgrades().await;
}
