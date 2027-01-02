//! What a release of Skelpy checks, run by its workflow on each system (`.github/workflows/release.yml`) and by CI on
//! every push:
//!
//! - `skelpy-release check [--tag v0.6.0]` says the version, and with a tag, that the tag is that version and that the
//!   changelog has its section, `## [0.6.0] - <date>`;
//! - `skelpy-release run <command> [<stock server>]` runs what was built as a person who downloaded it would: the
//!   command says the version and the commit it was built at (`SKELPY_COMMIT`, when it was built with one), runs the
//!   tests of every program of the repository, and serves the stock example with `dev`; the stock server, built by
//!   the command when none is given, serves its page and its client alone in a folder, and keeps its log beside itself
//!   across a restart, a window's buy still there;
//! - `skelpy-release gather <folder>` builds the stock server for each system whose command is in the folder, with the
//!   command of this one, as a release publishes them, and writes the sums of every file, `SHA256SUMS`.

#[path = "../../../conformance/runner/src/port.rs"]
mod port;

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use port::free_port;
use sha2::{Digest as _, Sha256};
use skelpy_core::value::Value;
use skelpy_core::value::codec::{decode, encode};
use skelpy_core::value::list::List;
use skelpy_core::value::rec::Rec;
use tungstenite::client::IntoClientRequest as _;
use tungstenite::{Message, WebSocket};

/// The folders of programs whose tests a release runs; `conformance/cases` holds programs that are wrong on purpose.
const PROGRAMS: [&str; 4] = ["examples", "projects", "measure", "compare"];

/// The systems a release publishes the command and the stock server for.
const SYSTEMS: [&str; 5] = ["linux-x64", "linux-arm64", "windows-x64", "darwin-x64", "darwin-arm64"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["check"] => check(None),
        ["check", "--tag", tag] => check(Some(tag)),
        ["run", command] => run(Path::new(command), None),
        ["run", command, stock] => run(Path::new(command), Some(Path::new(stock))),
        ["gather", folder] => gather(Path::new(folder)),
        _ => Err("usage: skelpy-release check [--tag <tag>] | run <command> [<stock server>] | gather <folder>".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("release: {why}");
            ExitCode::FAILURE
        }
    }
}

/// The folder of the repository.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The version every crate of the workspace has, which a release's tag names.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn step(what: &str) {
    println!("\n== {what}");
}

fn check(tag: Option<&str>) -> Result<(), String> {
    step(&format!("version {VERSION}"));
    let Some(tag) = tag else { return Ok(()) };
    if tag != format!("v{VERSION}") {
        return Err(format!("the tag is {tag} and the workspace says {VERSION}"));
    }
    let changelog =
        std::fs::read_to_string(root().join("CHANGELOG.md")).map_err(|err| format!("CHANGELOG.md: {err}"))?;
    let head = format!("## [{VERSION}] - ");
    let dated = changelog.lines().any(|line| {
        line.strip_prefix(&head).is_some_and(|date| {
            date.len() == 10
                && date
                    .bytes()
                    .enumerate()
                    .all(|(at, b)| if at == 4 || at == 7 { b == b'-' } else { b.is_ascii_digit() })
        })
    });
    if !dated {
        return Err(format!("CHANGELOG.md has no section \"## [{VERSION}] - <date>\""));
    }
    println!("{tag} is the version, and the changelog has it");
    Ok(())
}

// What a command prints, and that it ended well.
fn output(command: &Path, args: &[&str], dir: &Path) -> Result<String, String> {
    let out = Command::new(command)
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|err| format!("{}: {err}", command.display()))?;
    if !out.status.success() {
        return Err(format!(
            "{} {} exited {}: {}",
            command.display(),
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

// A command run where its output is seen, that must end well.
fn shown(command: &Path, args: &[&str], dir: &Path) -> Result<(), String> {
    let status = Command::new(command)
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|err| format!("{}: {err}", command.display()))?;
    if !status.success() {
        return Err(format!("{} {} exited {status}", command.display(), args.join(" ")));
    }
    Ok(())
}

// A folder of its own under the system's, removed when it is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Scratch, String> {
        let nanos =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
        let dir = std::env::temp_dir().join(format!("skelpy-release-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// A folder copied whole, as a program is carried.
fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|err| format!("{}: {err}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|err| format!("{}: {err}", from.display()))? {
        let entry = entry.map_err(|err| err.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            copy_folder(&path, &to.join(entry.file_name()))?;
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).map_err(|err| format!("{}: {err}", path.display()))?;
        }
    }
    Ok(())
}

fn run(command: &Path, stock: Option<&Path>) -> Result<(), String> {
    let command = std::fs::canonicalize(command).map_err(|err| format!("{}: {err}", command.display()))?;
    let root = std::fs::canonicalize(root()).map_err(|err| err.to_string())?;
    step("the command says what it is");
    let said = output(&command, &["--version"], &root)?;
    let commit = std::env::var("SKELPY_COMMIT").unwrap_or_else(|_| "source".to_string());
    if !said.contains(VERSION) || !said.contains(&commit) {
        return Err(format!("the command says \"{said}\", without {VERSION} and {commit}"));
    }
    println!("{said}");
    step("every program of the repository");
    for folder in PROGRAMS {
        shown(&command, &["test", folder], &root)?;
    }
    // The stock example in a folder of its own, so what a server writes beside it is written there.
    let example = Scratch::new("stock")?;
    copy_folder(&root.join("examples/stock"), &example.0)?;
    step("the command serves the stock example");
    serves("the command", Command::new(&command).args(["dev", "stock.sky"]).current_dir(&example.0))?;
    let stock = if let Some(stock) = stock {
        stock.to_path_buf()
    } else {
        step("the command builds the stock server for this system");
        shown(&command, &["build", "stock.sky", "--host"], &example.0)?;
        host_server(&example.0.join("dist"))?
    };
    // The stock server goes alone into a folder, because that is how it is downloaded.
    step("the stock server serves its page and its client alone, and keeps its log across a restart");
    let alone = Scratch::new("alone")?;
    let lone = alone.0.join(stock.file_name().ok_or("a server with no name")?);
    std::fs::copy(&stock, &lone).map_err(|err| format!("{}: {err}", stock.display()))?;
    serves("the stock server", Command::new(&lone).current_dir(&alone.0))?;
    keeps(&lone, &alone.0)?;
    println!("\nwhat was built runs");
    Ok(())
}

// The server `build --host` made, the one file of `dist/` named for a system.
fn host_server(dist: &Path) -> Result<PathBuf, String> {
    let entries = std::fs::read_dir(dist).map_err(|err| format!("{}: {err}", dist.display()))?;
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("stock-")))
        .ok_or_else(|| format!("no server in {}", dist.display()))
}

// An answer to a request of HTTP/1.1 on this machine: its status, its headers, and its body.
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn get(port: u16, path: &str) -> Result<Answer, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|err| err.to_string())?;
    write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n")
        .map_err(|err| err.to_string())?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).map_err(|err| err.to_string())?;
    let end = bytes.windows(4).position(|four| four == b"\r\n\r\n").ok_or("an answer with no end to its head")?;
    let head = String::from_utf8_lossy(&bytes[..end]).to_string();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("an answer with no status")?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect::<Vec<_>>();
    let mut body = bytes[end + 4..].to_vec();
    if headers.iter().any(|(name, value)| name == "transfer-encoding" && value.contains("chunked")) {
        body = unchunked(&body);
    }
    Ok(Answer { status, headers, body })
}

// A body sent in chunks, whole.
fn unchunked(mut bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(at) = bytes.windows(2).position(|two| two == b"\r\n") {
        let size = usize::from_str_radix(String::from_utf8_lossy(&bytes[..at]).trim(), 16).unwrap_or(0);
        if size == 0 || bytes.len() < at + 2 + size {
            break;
        }
        out.extend_from_slice(&bytes[at + 2..at + 2 + size]);
        bytes = &bytes[(at + 4 + size).min(bytes.len())..];
    }
    out
}

// A server started on a free port, stopped when it is dropped.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(command: &mut Command, port: u16) -> Result<Server, String> {
    let child = command
        .arg("--port")
        .arg(port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| err.to_string())?;
    let mut server = Server(child);
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until {
        if get(port, "/").is_ok_and(|page| page.status == 200) {
            return Ok(server);
        }
        if let Ok(Some(status)) = server.0.try_wait() {
            let mut said = String::new();
            if let Some(mut stderr) = server.0.stderr.take() {
                let _ = stderr.read_to_string(&mut said);
            }
            return Err(format!("it stopped, {status}: {said}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("it did not answer its page in 20 seconds".to_string())
}

// A server is started and asked for its page and its client, the way a person who downloaded it would.
fn serves(what: &str, command: &mut Command) -> Result<(), String> {
    let port = free_port();
    let _server = start(command, port).map_err(|why| format!("{what} did not serve its page: {why}"))?;
    // The page says where its client is, a compiled one or the one that interprets: a script at an address with the
    // hash of its bytes.
    let page = get(port, "/")?;
    let page = String::from_utf8_lossy(&page.body);
    let tags = page.split("<script").skip(1).filter_map(|rest| rest.split('>').next());
    let script = tags.filter_map(|tag| tag.split("src=\"").nth(1)).find_map(|rest| rest.split('"').next());
    let script = script.ok_or_else(|| format!("{what} serves a page that names no client"))?;
    let runtime = get(port, script)?;
    let script = runtime.headers.iter().any(|(name, kind)| name == "content-type" && kind == "text/javascript");
    if runtime.status != 200 || runtime.body.len() < 1000 || !script {
        return Err(format!("{what} did not serve its client: {} with {} bytes", runtime.status, runtime.body.len()));
    }
    println!("{what} serves its page and its client");
    Ok(())
}

// A built server keeps its log beside itself: started alone in a folder, a window buys once, the server is stopped
// as a crash stops it, and started again, the stock is still one less.
fn keeps(server: &Path, dir: &Path) -> Result<(), String> {
    let before = {
        let port = free_port();
        let _running = start(Command::new(server).current_dir(dir), port)?;
        stock(port, true)?
    };
    let after = {
        let port = free_port();
        let _running = start(Command::new(server).current_dir(dir), port)?;
        stock(port, false)?
    };
    if after != before {
        return Err(format!("the server kept {after} after a restart, and {before} was bought down to"));
    }
    let entries = std::fs::read_dir(dir).map_err(|err| err.to_string())?;
    if !entries.filter_map(Result::ok).any(|entry| entry.file_name().to_string_lossy().ends_with(".sky.log")) {
        return Err("the server wrote no log beside itself".to_string());
    }
    println!("ok   a built server keeps its log: {after} left after a restart");
    Ok(())
}

fn text(s: &str) -> Value {
    Value::text(s)
}

fn frame(fields: Vec<(&str, Value)>) -> Result<Vec<u8>, String> {
    let rec = Rec::sorted(fields.into_iter().map(|(name, value)| (Arc::from(name), value)).collect());
    encode(&Value::Rec(rec)).map_err(|_| "a frame too long".to_string())
}

// The stock a window is shown, after it has bought once when `buy` is set.
fn stock(port: u16, buy: bool) -> Result<i64, String> {
    let page = get(port, "/")?;
    let cookie = page
        .headers
        .iter()
        .find(|(name, _)| name == "set-cookie")
        .and_then(|(_, value)| value.split(';').next())
        .ok_or("the page gave no cookie")?
        .to_string();
    let mut request = format!("ws://localhost:{port}/live").into_client_request().map_err(|err| err.to_string())?;
    let headers = request.headers_mut();
    headers.insert("origin", format!("http://localhost:{port}").parse().map_err(|_| "an origin")?);
    headers.insert("cookie", cookie.parse().map_err(|_| "a cookie")?);
    let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|err| err.to_string())?;
    let (mut socket, _) = tungstenite::client(request, stream).map_err(|err| format!("opening the socket: {err}"))?;
    socket
        .send(Message::Binary(
            frame(vec![("k", text("hello")), ("seq", Value::Int(0)), ("base", Value::Bool(false))])?.into(),
        ))
        .map_err(|err| err.to_string())?;
    let snap = next(&mut socket, "snap")?;
    let mut left = match snap.field("env").and_then(|env| env.field("stock")) {
        Some(Value::Int(n)) => *n,
        _ => return Err("the window was not sent the stock".to_string()),
    };
    if buy {
        let call = frame(vec![
            ("k", text("call")),
            ("id", text("keeps-1")),
            ("name", text("buy")),
            ("args", Value::List(List::default())),
            ("field", text("")),
            ("gen", Value::Int(0)),
        ])?;
        socket.send(Message::Binary(call.into())).map_err(|err| err.to_string())?;
        next(&mut socket, "ok")?;
        left -= 1;
    }
    let _ = socket.close(None);
    Ok(left)
}

// The next frame of a kind a window is sent, the others passed over.
fn next(socket: &mut WebSocket<TcpStream>, kind: &str) -> Result<Value, String> {
    loop {
        match socket.read().map_err(|err| format!("no {kind} came: {err}"))? {
            Message::Binary(bytes) => {
                let value = decode(&bytes).map_err(|_| "a frame that is not a value".to_string())?;
                if value.field("k") == Some(&text(kind)) {
                    return Ok(value);
                }
            }
            Message::Close(_) => return Err(format!("the socket closed before {kind}")),
            _ => {}
        }
    }
}

fn gather(folder: &Path) -> Result<(), String> {
    let folder = std::fs::canonicalize(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
    let host = std::fs::read_dir(&folder)
        .map_err(|err| err.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name == host_command()))
        .ok_or_else(|| format!("no {} in {}", host_command(), folder.display()))?;
    step("the stock server for each system, built by the command of this one");
    let example = Scratch::new("gather")?;
    copy_folder(&root().join("examples/stock"), &example.0)?;
    shown(&host, &["build", "stock.sky", "--runtime", &folder.to_string_lossy()], &example.0)?;
    // Every system has its command and its server, or the release is not whole.
    for system in SYSTEMS {
        let exe = if system.starts_with("windows") { ".exe" } else { "" };
        if !folder.join(format!("skelpy-{system}{exe}")).exists() {
            return Err(format!("no skelpy-{system}{exe} in {}", folder.display()));
        }
        let name = format!("stock-{system}{exe}");
        std::fs::copy(example.0.join("dist").join(&name), folder.join(&name))
            .map_err(|err| format!("{name} was not built: {err}"))?;
    }
    step("the sums of what a person downloads");
    let mut files: Vec<String> = std::fs::read_dir(&folder)
        .map_err(|err| err.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| name.starts_with("skelpy-") || name.starts_with("stock-"))
        .collect();
    files.sort();
    let mut sums = String::new();
    for name in &files {
        let bytes = std::fs::read(folder.join(name)).map_err(|err| format!("{name}: {err}"))?;
        for byte in Sha256::digest(&bytes) {
            let _ = write!(sums, "{byte:02x}");
        }
        let _ = writeln!(sums, "  {name}");
        println!("{name}  {} bytes", bytes.len());
    }
    std::fs::write(folder.join("SHA256SUMS"), sums).map_err(|err| err.to_string())?;
    println!("SHA256SUMS");
    Ok(())
}

// The name a release gives the command of this system.
fn host_command() -> String {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "skelpy-windows-x64.exe",
        ("macos", "aarch64") => "skelpy-darwin-arm64",
        ("macos", _) => "skelpy-darwin-x64",
        (_, "aarch64") => "skelpy-linux-arm64",
        _ => "skelpy-linux-x64",
    }
    .to_string()
}
