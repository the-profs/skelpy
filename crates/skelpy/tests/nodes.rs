//! Servers as they run, each a process of its own on its log, asked by the commands an operator runs: two nodes of a
//! cluster with a message between them, one server stopped and started again, and one that gives its log to a new
//! version, alone and as a node.

use skelpy_server::hand::OldServer;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

// A program in a folder of its own, removed with it.
struct Program(PathBuf);

impl Program {
    fn new(source: &str) -> Program {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("skelpy-nodes-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        std::fs::write(dir.join("app.sky"), source).expect("written");
        Program(dir)
    }

    // What a command says of it, and whether it did it.
    fn run(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).current_dir(&self.0).output().expect("it runs");
        (
            out.status.success(),
            format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)),
        )
    }

    // A call of the operator that is done: what it gives back.
    fn call(&self, effect: &str, args: &[&str]) -> String {
        let words: Vec<&str> = ["call", effect, "app.sky"].into_iter().chain(args.iter().copied()).collect();
        let (ok, said) = self.run(&words);
        assert!(ok, "{effect} {args:?}: {said}");
        said.lines().nth(1).unwrap_or("").to_string()
    }

    // A server of it, once it answers.
    fn serve(&self, port: u16, env: &[(&str, &str)]) -> Server {
        let server = self.start(port, env, &[]);
        let until = Instant::now() + Duration::from_secs(20);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < until, "the server does not listen");
            std::thread::sleep(Duration::from_millis(20));
        }
        server
    }
}

impl Program {
    // A server of it started, with what else it is told.
    fn start(&self, port: u16, env: &[(&str, &str)], flags: &[&str]) -> Server {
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

    // A new version that takes the place of a server, once that one has ended.
    fn take_over(&self, port: u16, env: &[(&str, &str)], mut old: Server) -> Server {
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

// A server that runs, stopped when the test is done with it.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// Ports nothing listens on, for now, each another.
fn free_ports<const N: usize>() -> [u16; N] {
    let held: Vec<std::net::TcpListener> =
        (0..N).map(|_| std::net::TcpListener::bind("127.0.0.1:0").expect("a port")).collect();
    std::array::from_fn(|at| held[at].local_addr().expect("its address").port())
}

// Waits until what a node says of a value is what it should be, a moment after a message crosses.
fn until_says(node: &Program, effect: &str, arg: &str, want: &str) {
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

const TRANSFERS: &str = "record Account {
  id: Id
  balance: Int
  refunds: Int
}

shared accounts: List[Account] = []

effect open_account() -> Id {
  allow anyone
  let id = Id.new()
  accounts[id] <- Account { id: id, balance: 100, refunds: 0 }
  id
}

effect balance(of: Id) -> Int {
  allow anyone
  if accounts[of] is some(a) { a.balance } else { 0 }
}

effect refunds(of: Id) -> Int {
  allow anyone
  if accounts[of] is some(a) { a.refunds } else { 0 }
}

effect send(from: Id, to: Id, amount: Int) {
  allow anyone
  if accounts[from] is some(a) {
    accounts[from].balance <- a.balance - amount
    let k = Id.new()
    after 0.ms receive(to, amount) key k else refund(from, amount)
  }
}

effect receive(to: Id, amount: Int) {
  allow caller == clock
  if accounts[to] is some(t) {
    accounts[to].balance <- t.balance + amount
  } else {
    reject \"no such account\"
  }
}

effect refund(from: Id, amount: Int) {
  allow caller == clock
  if accounts[from] is some(a) {
    accounts[from].balance <- a.balance + amount
    accounts[from].refunds <- a.refunds + 1
  }
}
";

const KEY: &str = "a key of the cluster, at least 32 characters";

#[test]
fn a_message_between_two_processes_runs_on_the_node_of_its_effect_and_not_its_else() {
    let (a, b) = (Program::new(TRANSFERS), Program::new(TRANSFERS));
    let [at_a, at_b] = free_ports();
    let nodes = format!("a=http://127.0.0.1:{at_a},b=http://127.0.0.1:{at_b}");
    let env = |own| [("SKELPY_NODES", nodes.as_str()), ("SKELPY_NODE", own), ("SKELPY_CLUSTER_KEY", KEY)];
    let _a = a.serve(at_a, &env("a"));
    let _b = b.serve(at_b, &env("b"));
    // Each account is on the node it is made at.
    let (x, y) = (a.call("open_account", &[]), b.call("open_account", &[]));
    a.call("send", &[&x, &y, "10"]);
    until_says(&b, "balance", &y, "110");
    b.call("send", &[&y, &x, "25"]);
    until_says(&a, "balance", &x, "115");
    // What the sender did meanwhile is what it says at last: nothing came back to it.
    assert_eq!((a.call("refunds", &[&x]), b.call("refunds", &[&y])), ("0".into(), "0".into()));
    assert_eq!(b.call("balance", &[&y]), "85");
}

// A server gives those who wait for an answer numbers of its own, from one at each start: they were kept as the ids of
// the calls, so the first call of the operator after a restart was answered with what the first before it gave.
#[test]
fn what_the_operator_asks_after_a_restart_runs() {
    let shop = Program::new(
        "record Person {
  id: Id
  personal name of id: Text
}

shared stock = 0
shared people: List[Person] = []

effect set_stock(to: Int) -> Int {
  allow caller == operator
  stock <- to
  to
}

effect enter(personal name of caller: Text) {
  allow anyone
  people[caller] <- Person { id: caller, name: name }
}
",
    );
    let [port] = free_ports();
    let first = shop.serve(port, &[]);
    assert_eq!(shop.call("set_stock", &["5"]), "5");
    shop.call("enter", &["Anna"]);
    drop(first);
    let second = shop.serve(port, &[]);
    assert_eq!(shop.call("set_stock", &["9"]), "9");
    let (_, why) = shop.run(&["why", "app.sky", "stock"]);
    assert_eq!(why.lines().count(), 2, "both calls are in the log: {why}");
    drop(second);
    let _third = shop.serve(port, &[]);
    let operator = "01000000000000000000000000000000";
    let (ok, said) = shop.run(&["forget", operator, "app.sky"]);
    assert!(ok && said.starts_with("forgotten"), "{said}");
    let (_, person) = shop.run(&["person", operator, "app.sky"]);
    assert!(!person.contains("Anna"), "{person}");
}

// A service that takes a while to answer each request, and counts them.
fn service(wait: Duration) -> (u16, std::sync::Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    let count = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, counted) = (stream.expect("a connection"), counted.clone());
            std::thread::spawn(move || {
                let mut head = [0u8; 4096];
                let _ = stream.read(&mut head);
                counted.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(wait);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 4\r\nconnection: close\r\n\r\npaid");
            });
        }
    });
    (port, count)
}

// The log was let go of while the service was asked, the answer found no one, and the call, sent again to the new
// version, sent the payment a second time.
#[test]
fn a_service_is_sent_a_payment_once_though_a_new_version_takes_over_meanwhile() {
    let (at, payments) = service(Duration::from_secs(2));
    let shop = Program::new(&format!(
        "secret bank = http(\"http://127.0.0.1:{at}\", env(\"BANK_KEY\")) keeps nothing
shared paid = 0

effect pay(cents: Int) -> Int {{
  allow caller == operator
  let said = bank.post(\"/payments\", cents)
  paid <- paid + cents
  paid
}}

effect total() -> Int {{
  allow anyone
  paid
}}
"
    ));
    let [port] = free_ports();
    let env = [("BANK_KEY", "k")];
    let old = shop.serve(port, &env);
    std::thread::scope(|scope| {
        let paying = scope.spawn(|| shop.call("pay", &["7"]));
        while payments.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _new = shop.take_over(port, &env, old);
        assert_eq!(paying.join().expect("it is answered"), "7");
        assert_eq!(shop.call("total", &[]), "7");
        // One that was sent as the old one waited is run by the new one, and is answered.
        assert_eq!(shop.call("pay", &["1"]), "8");
    });
    assert_eq!(payments.load(Ordering::SeqCst), 2);
}

// A new version that ended before it said it had the log left the old one waiting for it, and every window with it.
#[test]
fn a_server_takes_its_log_back_from_a_new_version_that_ended() {
    let shop = Program::new(
        "shared stock = 0\n\neffect set_stock(to: Int) -> Int {\n  allow anyone\n  stock <- to\n  to\n}\n",
    );
    let [port] = free_ports();
    let _server = shop.serve(port, &[]);
    assert_eq!(shop.call("set_stock", &["5"]), "5");
    let held = skelpy_runtime::log::lock::holder(&shop.0.join("app.sky.log")).expect("it is held");
    let mut new = OldServer::reach(held.control.expect("a port"), &held.token.expect("a token")).expect("it answers");
    assert_eq!(new.ask("let-go").map(|(status, _)| status), Some(200));
    assert!(skelpy_runtime::log::lock::holder(&shop.0.join("app.sky.log")).is_none(), "the log is free");
    drop(new);
    let began = Instant::now();
    assert_eq!(shop.call("set_stock", &["6"]), "6");
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

// A node gives its log to a new version as any server does, and the other nodes find it where it was: what they send it
// meanwhile waits.
#[test]
fn a_node_of_a_cluster_gives_its_log_to_a_new_version() {
    let (a, b) = (Program::new(TRANSFERS), Program::new(TRANSFERS));
    let [at_a, at_b] = free_ports();
    let nodes = format!("a=http://127.0.0.1:{at_a},b=http://127.0.0.1:{at_b}");
    let env = |own| [("SKELPY_NODES", nodes.as_str()), ("SKELPY_NODE", own), ("SKELPY_CLUSTER_KEY", KEY)];
    let _a = a.serve(at_a, &env("a"));
    let old = b.serve(at_b, &env("b"));
    let (x, y) = (a.call("open_account", &[]), b.call("open_account", &[]));
    let mut sent = 0;
    std::thread::scope(|scope| {
        let taking = scope.spawn(|| b.take_over(at_b, &env("b"), old));
        while !taking.is_finished() {
            a.call("send", &[&x, &y, "1"]);
            sent += 1;
        }
        let _new = taking.join().expect("it took over");
        a.call("send", &[&x, &y, "1"]);
        until_says(&b, "balance", &y, &(100 + sent + 1).to_string());
        // A call of what b holds, made at a, runs there.
        until_says(&a, "balance", &y, &(100 + sent + 1).to_string());
        assert_eq!(a.call("refunds", &[&x]), "0");
    });
}
