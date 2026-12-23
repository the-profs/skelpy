//! Servers as they run, each a process of its own on its log: two nodes of a cluster with a message between them, and
//! one server stopped and started again, both asked by the commands an operator runs.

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
        let child = Command::new(env!("CARGO_BIN_EXE_skelpy"))
            .args(["dev", "app.sky", "--port", &port.to_string()])
            .envs(env.iter().copied())
            .current_dir(&self.0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("it starts");
        let server = Server(child);
        let until = Instant::now() + Duration::from_secs(20);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < until, "the server does not listen");
            std::thread::sleep(Duration::from_millis(20));
        }
        server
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
