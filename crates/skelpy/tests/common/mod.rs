//! What the tests of servers as they run share: a program in a folder of its own, the commands an operator runs on it,
//! a server of it that is a process of its own, and what is asked of that server as a browser or the operator asks it.

#![allow(dead_code, reason = "each file of tests uses a part of it")]

use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::log::lock::holder;
use skelpy_server::asked_at;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The key the nodes of a test's cluster share.
pub const KEY: &str = "a key of the cluster, at least 32 characters";

/// A program in a folder of its own, removed with it.
pub struct Program(pub PathBuf);

impl Program {
    /// A program of a source, written as `app.sky`.
    pub fn new(source: &str) -> Program {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("skelpy-nodes-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        std::fs::write(dir.join("app.sky"), source).expect("written");
        Program(dir)
    }

    /// What a command says of it, and whether it did it.
    pub fn run(&self, args: &[&str]) -> (bool, String) {
        self.run_as(args, &[])
    }

    /// The same, as one node of a cluster runs it.
    pub fn run_as(&self, args: &[&str], env: &[(&str, &str)]) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_skelpy"));
        let out = command.args(args).envs(env.iter().copied()).current_dir(&self.0).output().expect("it runs");
        (
            out.status.success(),
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)),
        )
    }

    /// A call of the operator that is done: what it gives back.
    pub fn call(&self, effect: &str, args: &[&str]) -> String {
        let words: Vec<&str> = ["call", "app.sky", effect].into_iter().chain(args.iter().copied()).collect();
        let (ok, said) = self.run(&words);
        assert!(ok, "{effect} {args:?}: {said}");
        said.lines().nth(1).unwrap_or("").to_string()
    }

    /// A server of it, once it answers.
    pub fn serve(&self, port: u16, env: &[(&str, &str)]) -> Server {
        self.serve_with(port, env, &[])
    }

    /// A server of it started with what else it is told, once it answers.
    pub fn serve_with(&self, port: u16, env: &[(&str, &str)], flags: &[&str]) -> Server {
        let server = self.start(port, env, flags);
        let until = Instant::now() + Duration::from_secs(20);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < until, "the server does not listen");
            std::thread::sleep(Duration::from_millis(20));
        }
        server
    }
}

impl Program {
    /// A server of it started, with what else it is told.
    pub fn start(&self, port: u16, env: &[(&str, &str)], flags: &[&str]) -> Server {
        let child = Command::new(env!("CARGO_BIN_EXE_skelpy"))
            .args(["dev", "app.sky", "--port", &port.to_string()])
            .args(flags)
            .envs(env.iter().copied())
            .current_dir(&self.0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("it starts");
        Server(child)
    }

    /// A new version that takes the place of a server, once that one has ended.
    pub fn take_over(&self, port: u16, env: &[(&str, &str)], mut old: Server) -> Server {
        let new = self.start(port, env, &["--take-over"]);
        let until = Instant::now() + Duration::from_secs(30);
        while old.0.try_wait().expect("its end").is_none() {
            assert!(Instant::now() < until, "the old server goes on");
            std::thread::sleep(Duration::from_millis(20));
        }
        new
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A server that runs, stopped when the test is done with it.
pub struct Server(pub Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits until what a node says of a value is what it should be, a moment after a message crosses.
pub fn until_says(node: &Program, effect: &str, arg: &str, want: &str) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let said = node.call(effect, &[arg]);
        if said == want {
            return;
        }
        assert!(Instant::now() < until, "{effect} {arg} says {said}, not {want}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A post, or what else, to a server: its status, the cookie it sets, and its body.
pub fn asked(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (u16, Option<String>, String) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("it connects");
    stream.set_read_timeout(Some(Duration::from_secs(20))).expect("a timeout");
    let mut head = format!("{method} {path} HTTP/1.1\r\nhost: localhost:{port}\r\nconnection: close\r\n");
    for (name, value) in headers {
        for part in [name, ": ", value, "\r\n"] {
            head.push_str(part);
        }
    }
    let length = body.len();
    write!(stream, "{head}content-length: {length}\r\n\r\n").expect("sent");
    stream.write_all(body).expect("sent");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    let (head, body) = answer.split_once("\r\n\r\n").expect("a head");
    let cookie = head.split("skelpy=").nth(1).and_then(|rest| rest.split(';').next()).map(str::to_string);
    (head.split(' ').nth(1).expect("a status").parse().expect("a number"), cookie, body.to_string())
}

/// What the operator's route of a server answers a read of an agent, as text: the server is found as a command finds
/// it, by the lock of its log, or of the first of its logs when it hosts several nodes.
pub fn asked_read(port: u16, program: &Program, read: &str, args: &[&str]) -> String {
    let held = holder(&asked_at(&program.0.join("app.sky.log"))).expect("it is held");
    let args = Value::List(args.iter().map(|arg| Value::text(*arg)).collect::<Vec<_>>().into());
    let body = codec::encode(&record(vec![("read", Value::text(read)), ("args", args)])).expect("a read");
    asked(port, "POST", "/operator", &[("x-skelpy-operator", &held.token.expect("a token"))], &body).2
}
