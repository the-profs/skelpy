//! Servers as they run, each a process of its own on its log, asked by the commands an operator runs: two nodes of a
//! cluster with a message between them, one server stopped and started again, and one that gives its log to a new
//! version, alone and as a node.

mod common;
#[path = "../../../conformance/runner/src/port.rs"]
mod port;
#[allow(dead_code, reason = "each test uses a part of it")]
#[path = "../../../conformance/runner/src/service.rs"]
mod service;

use common::{KEY, Program, asked, asked_read, until_says};
use port::free_port;
use service::{Answer, service};
use skelpy_core::value::Value;
use skelpy_runtime::cluster::{node_of, row_domain};
use skelpy_runtime::log::lock::{Lock, holder};
use skelpy_server::hand::OldServer;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const STOCK: &str = "shared stock = 0\n\neffect set_stock(to: Int) -> Int {\n  allow anyone\n  stock <- to\n  to\n}\n";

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

#[test]
fn a_message_between_two_processes_runs_on_the_node_of_its_effect_and_not_its_else() {
    let (a, b) = (Program::new(TRANSFERS), Program::new(TRANSFERS));
    let (at_a, at_b) = (free_port(), free_port());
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
    let port = free_port();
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
    let (ok, said) = shop.run(&["forget", "app.sky", operator]);
    assert!(ok && said.starts_with("forgotten"), "{said}");
    let (_, person) = shop.run(&["person", "app.sky", operator]);
    assert!(!person.contains("Anna"), "{person}");
}

// A service that takes a while to answer each request, and counts them.
fn slow_service(wait: Duration) -> (u16, std::sync::Arc<AtomicUsize>) {
    let count = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let port = service(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(wait);
        Some(Answer::fine("paid"))
    });
    (port, count)
}

// The log was let go of while the service was asked, the answer found no one, and the call, sent again to the new
// version, sent the payment a second time.
#[test]
fn a_service_is_sent_a_payment_once_though_a_new_version_takes_over_meanwhile() {
    let (at, payments) = slow_service(Duration::from_secs(2));
    let shop = Program::new(&format!(
        "secret bank = http(\"http://127.0.0.1:{at}\", env(\"BANK_KEY\")) keeps nothing
shared paid = 0

effect pay(bank: secret, cents: Int) -> Int {{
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
    let port = free_port();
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
    let shop = Program::new(STOCK);
    let port = free_port();
    let _server = shop.serve(port, &[]);
    assert_eq!(shop.call("set_stock", &["5"]), "5");
    let log = shop.0.join("app.sky.log");
    let held = holder(&log).expect("it is held");
    // One that ends, one that gives the log back, as when it does not open for it; and a command that comes while the
    // log is given waits, and is run by the server that has it then. It took the log, and neither server had it again.
    for (stock, gives_back) in [("6", false), ("7", true)] {
        let mut new = OldServer::reach(&held, "app.sky.log").expect("it answers");
        new.let_go().expect("it lets go");
        assert_eq!(holder(&log).expect("no one else takes it").port, None);
        std::thread::scope(|scope| {
            let called = scope.spawn(|| shop.call("set_stock", &[stock]));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!called.is_finished(), "it waits");
            if gives_back {
                new.resume().expect("it goes on");
            }
            drop(new);
            let began = Instant::now();
            assert_eq!(called.join().expect("it ran"), stock);
            assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        });
    }
}

// The program saved while a new version waited for the calls of this one ended the wait of that version, which said the
// calls had not ended in five minutes; and the call that waited was made again, and paid twice.
#[test]
fn a_program_saved_while_a_new_version_waits_does_not_end_it() {
    let (at, payments) = slow_service(Duration::from_secs(3));
    let source = format!(
        "secret bank = http(\"http://127.0.0.1:{at}\", env(\"BANK_KEY\")) keeps nothing
shared paid = 0

effect pay(bank: secret, cents: Int) -> Int {{
  allow caller == operator
  let said = bank.post(\"/payments\", cents)
  paid <- paid + cents
  paid
}}
"
    );
    let shop = Program::new(&source);
    let port = free_port();
    let env = [("BANK_KEY", "k")];
    let old = shop.serve(port, &env);
    std::thread::scope(|scope| {
        let paying = scope.spawn(|| shop.call("pay", &["7"]));
        while payments.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let taking = scope.spawn(|| shop.take_over(port, &env, old));
        std::thread::sleep(Duration::from_millis(300));
        let more = format!("{source}\neffect total() -> Int {{\n  allow anyone\n  paid\n}}\n");
        std::fs::write(shop.0.join("app.sky"), more).expect("saved");
        // The server that waits runs the program as it is saved, before the call has ended.
        let until = Instant::now() + Duration::from_secs(20);
        while !shop.run(&["call", "app.sky", "total"]).0 {
            assert!(Instant::now() < until, "it runs");
        }
        assert_eq!(paying.join().expect("it is answered"), "7");
        let _new = taking.join().expect("it took over");
        while !shop.run(&["call", "app.sky", "total"]).1.contains('7') {
            assert!(Instant::now() < until, "the new version runs it too");
        }
    });
    assert_eq!(payments.load(Ordering::SeqCst), 1);
}

// What a new version is started with was read once the old one had ended: a mistake of it left no server.
#[test]
fn a_new_version_started_with_a_mistake_leaves_the_old_one_running() {
    let shop = Program::new(STOCK);
    let port = free_port();
    let mut old = shop.serve(port, &[]);
    std::fs::write(shop.0.join("sky.operator.json"), "{ \"keys\"").expect("written");
    let missing = [("SKELPY_TLS_CERT", "missing.pem"), ("SKELPY_TLS_KEY", "missing.pem")];
    for env in [&[][..], &missing[..]] {
        let mut new = shop.start(port, env, &["--take-over"]);
        assert!(!new.0.wait().expect("its end").success());
        assert_eq!(shop.call("set_stock", &["5"]), "5");
        assert!(old.0.try_wait().expect("its end").is_none(), "it runs still");
        let _ = std::fs::remove_file(shop.0.join("sky.operator.json"));
    }
}

// The commands of this machine asked the server at the address of the windows, in clear: one that served TLS, or
// listened on another address, was not reached.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_command_reaches_a_server_whatever_it_listens_on() {
    let shop = Program::new(STOCK);
    let port = free_port();
    let _server = shop.start(port, &[], &["--host", "127.0.0.2"]);
    let until = Instant::now() + Duration::from_secs(20);
    while holder(&shop.0.join("app.sky.log")).is_none_or(|held| held.port.is_none()) {
        assert!(Instant::now() < until, "it starts");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(shop.call("set_stock", &["5"]), "5");
}

// A server started while a command wrote to the log said it was open in another process, and ended.
#[test]
fn a_server_waits_for_a_command_that_writes_to_the_log() {
    let shop = Program::new(STOCK);
    assert_eq!(shop.call("set_stock", &["5"]), "5");
    let lock = Lock::take(&shop.0.join("app.sky.log"), Duration::ZERO).expect("the lock");
    let port = free_port();
    let mut server = shop.start(port, &[], &[]);
    std::thread::sleep(Duration::from_millis(400));
    assert!(server.0.try_wait().expect("its end").is_none(), "it waits");
    drop(lock);
    assert_eq!(shop.call("set_stock", &["6"]), "6");
}

// A command that finds the log held by one that does not answer yet, as a server that opens it, waits for it.
#[test]
fn a_command_waits_for_the_one_that_opens_the_log() {
    let shop = Program::new(STOCK);
    assert_eq!(shop.call("set_stock", &["5"]), "5");
    let lock = Lock::take(&shop.0.join("app.sky.log"), Duration::ZERO).expect("the lock");
    std::thread::scope(|scope| {
        let called = scope.spawn(|| shop.call("set_stock", &["6"]));
        std::thread::sleep(Duration::from_millis(400));
        assert!(!called.is_finished(), "it waits");
        drop(lock);
        assert_eq!(called.join().expect("it ran"), "6");
    });
}

// A node gives its log to a new version as any server does, and the other nodes find it where it was: what they send it
// meanwhile waits.
#[test]
fn a_node_of_a_cluster_gives_its_log_to_a_new_version() {
    let (a, b) = (Program::new(TRANSFERS), Program::new(TRANSFERS));
    let (at_a, at_b) = (free_port(), free_port());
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

// A post of `/account`, as the device of a token.
fn account(port: u16, step: &str, token: &str, body: &str) -> (u16, Option<String>, String) {
    let (origin, cookie) = (format!("http://localhost:{port}"), format!("skelpy={token}"));
    let headers = [("origin", origin.as_str()), ("cookie", cookie.as_str())];
    asked(port, "POST", &format!("/account/{step}"), &headers, body.as_bytes())
}

// The other nodes were told of a sign-out from the memory of the one that was asked: a node that was down, and the one
// that was asked stopped before it was back, left the device the person's.
#[test]
fn a_device_signed_out_is_signed_out_on_a_node_that_was_down_though_the_other_stopped_meanwhile() {
    let (a, b) = (Program::new(TRANSFERS), Program::new(TRANSFERS));
    let (at_a, at_b) = (free_port(), free_port());
    let nodes = format!("a=http://127.0.0.1:{at_a},b=http://127.0.0.1:{at_b}");
    let env = |own| [("SKELPY_NODES", nodes.as_str()), ("SKELPY_NODE", own), ("SKELPY_CLUSTER_KEY", KEY)];
    let first_a = a.serve(at_a, &env("a"));
    let first_b = b.serve(at_b, &env("b"));
    // The operator's person, on a device whose account is on a and on one whose account is on b.
    let code = |program: &Program| {
        let (ok, said) = program.run(&["operator", "app.sky", "link"]);
        assert!(ok, "{said}");
        format!("{{\"code\":\"{}\"}}", said.lines().next().expect("a code"))
    };
    let joined = |port: u16, code: &str| account(port, "join", "", code).1.expect("the device's token");
    let (mine, lost) = (joined(at_a, &code(&a)), joined(at_b, &code(&b)));
    let devices = |port: u16, token: &str| account(port, "devices", token, "{}").2.matches("\"device\"").count();
    assert_eq!(devices(at_a, &mine), 2);
    drop(first_b);
    let (status, _, said) = account(at_a, "others", &mine, "{}");
    assert_eq!((status, said.as_str()), (200, "{\"gone\":0,\"waiting\":[\"b\"]}"));
    drop(first_a);
    let _a = a.serve(at_a, &env("a"));
    let _b = b.serve(at_b, &env("b"));
    let until = Instant::now() + Duration::from_secs(20);
    while devices(at_b, &lost) > 0 {
        assert!(Instant::now() < until, "the device is the person's still");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(devices(at_a, &mine), 1);
}

// A forget said the person was forgotten while a node that was down held them still.
#[test]
fn a_forget_says_the_node_that_has_not_forgotten_the_person_yet() {
    let source = "record Person {
  id: Id
  personal name of id: Text
}

shared people: List[Person] = []

effect enter(personal name of caller: Text) {
  allow anyone
  people[caller] <- Person { id: caller, name: name }
}
";
    // The operator's row is on the node its `Id` falls on: the forget is asked there, and the other node is the one
    // that is down.
    let operator = "01000000000000000000000000000000";
    let row = row_domain(&Value::id_of_hex(operator).expect("an id"));
    let (here, there) = if node_of(&["a".to_string(), "b".to_string()], row) == "a" { ("a", "b") } else { ("b", "a") };
    let (holder, other) = (Program::new(source), Program::new(source));
    let (at_holder, at_other) = (free_port(), free_port());
    let nodes = format!("{here}=http://127.0.0.1:{at_holder},{there}=http://127.0.0.1:{at_other}");
    let env = |own| [("SKELPY_NODES", nodes.as_str()), ("SKELPY_NODE", own), ("SKELPY_CLUSTER_KEY", KEY)];
    let _holder = holder.serve(at_holder, &env(here));
    let first = other.serve(at_other, &env(there));
    holder.call("enter", &["Anna"]);
    let forget = || holder.run(&["forget", "app.sky", operator]);
    assert_eq!(forget(), (true, "forgotten\n".into()));
    // Who comes back is someone to forget again.
    holder.call("enter", &["Anna"]);
    drop(first);
    let (ok, said) = forget();
    assert!(ok && said.contains(&format!("node {there} has not yet said it deleted the person")), "{said}");
    let _other = other.serve(at_other, &env(there));
    let until = Instant::now() + Duration::from_secs(20);
    // Nothing of the person is on the node since the forget before.
    while forget().1 != "nothing personal of theirs was here\n" {
        assert!(Instant::now() < until, "the other node forgets once it is back");
    }
}

// A command on the log of a node whose server is stopped wrote to that log alone, so a person forgotten there was kept by
// the other nodes.
#[test]
fn a_command_on_the_log_of_a_stopped_node_is_the_nodes() {
    let source = "record Person {
  id: Id
  personal name of id: Text
}

shared people: List[Person] = []

effect enter(personal name of caller: Text) {
  allow anyone
  people[caller] <- Person { id: caller, name: name }
}
";
    let (a, b) = (Program::new(source), Program::new(source));
    let (at_a, at_b) = (free_port(), free_port());
    let nodes = format!("a=http://127.0.0.1:{at_a},b=http://127.0.0.1:{at_b}");
    let env = |own| [("SKELPY_NODES", nodes.as_str()), ("SKELPY_NODE", own), ("SKELPY_CLUSTER_KEY", KEY)];
    let first_a = a.serve(at_a, &env("a"));
    let _b = b.serve(at_b, &env("b"));
    a.call("enter", &["Anna"]);
    drop(first_a);
    let operator = "01000000000000000000000000000000";
    let forget = ["forget", "app.sky", operator];
    let (ok, said) = a.run(&forget);
    assert!(!ok && said.contains("app.sky.log is the log of a, a node of a cluster: give SKELPY_NODES"), "{said}");
    let (ok, said) = a.run_as(&forget, &env("a"));
    assert!(ok && said.contains("node b has not yet said it deleted the person"), "{said}");
    // The server says it to the other node once it runs.
    let _a = a.serve(at_a, &env("a"));
    let until = Instant::now() + Duration::from_secs(20);
    while !a.run(&["person", "app.sky", operator]).1.contains("\"forgotten\": true") {
        assert!(Instant::now() < until, "b is told: {}", a.run(&["person", "app.sky", operator]).1);
        std::thread::sleep(Duration::from_millis(50));
    }
}

// The message that asks a service to delete a person was known by the person alone, so one who came back and was
// forgotten again was deleted here and not there.
#[test]
fn a_person_forgotten_again_is_deleted_again_where_their_data_was_sent() {
    let (at, asked) = slow_service(Duration::ZERO);
    let shop = Program::new(&format!(
        "secret crm = http(\"http://127.0.0.1:{at}\", env(\"CRM_KEY\")) forget \"/people/{{id}}\"
purpose support \"Answering a person\"

record Person {{
  id: Id
  personal name of id: Text for support
}}

shared people: List[Person] = []

effect enter(crm: secret, personal name of caller: Text) for support {{
  allow anyone
  let said = crm.post(\"/people\", name) for support
  people[caller] <- Person {{ id: caller, name: name }}
}}
"
    ));
    let port = free_port();
    let _server = shop.serve(port, &[("CRM_KEY", "k")]);
    for round in 1..=2 {
        shop.call("enter", &["Anna"]);
        let (ok, said) = shop.run(&["forget", "app.sky", "01000000000000000000000000000000"]);
        assert!(ok, "{said}");
        let until = Instant::now() + Duration::from_secs(20);
        while asked.load(Ordering::SeqCst) < 2 * round {
            assert!(Instant::now() < until, "forget {round} asks the service");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

// The other nodes held a copy of more commits than the log had once it was put back, and took none until it had made
// as many again: they went on with rows that were no more, and then with both.
#[test]
fn a_node_whose_log_was_put_back_from_a_copy_gives_the_others_what_it_holds() {
    let (a, b) = (Program::new(TRANSFERS), Program::new(TRANSFERS));
    let (at_a, at_b) = (free_port(), free_port());
    let nodes = format!("a=http://127.0.0.1:{at_a},b=http://127.0.0.1:{at_b}");
    let env = |own| [("SKELPY_NODES", nodes.as_str()), ("SKELPY_NODE", own), ("SKELPY_CLUSTER_KEY", KEY)];
    let _a = a.serve(at_a, &env("a"));
    let first = b.serve(at_b, &env("b"));
    let rows_at_a = |want: &str| {
        let holder = asked_read(at_a, &a, "state", &["accounts"]);
        holder.matches("\"balance\"").count().to_string() == want
    };
    let until = |want: &str| {
        let until = Instant::now() + Duration::from_secs(20);
        while !rows_at_a(want) {
            assert!(Instant::now() < until, "a does not see {want}: {}", asked_read(at_a, &a, "state", &["accounts"]));
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    for _ in 0..3 {
        b.call("open_account", &[]);
    }
    let copied = b.0.join("copy");
    std::fs::create_dir_all(&copied).expect("a folder");
    let (ok, said) = b.run(&["copy", "app.sky", "copy"]);
    assert!(ok, "{said}");
    for _ in 0..5 {
        b.call("open_account", &[]);
    }
    until("8");
    drop(first);
    let (ok, said) = b.run(&["restore", "app.sky", "copy/app.sky.log"]);
    assert!(ok, "{said}");
    let _b = b.serve(at_b, &env("b"));
    until("3");
    b.call("open_account", &[]);
    until("4");
}
