//! What one node of a cluster hands another (docs/design/domains.md), on the network of `skelpy test --simulate
//! --nodes`, whose nodes deliver what they sent themselves by the pass a server makes: a message whose effect runs on
//! another node goes there and never to its `else` at home; a key used again with other arguments is refused once,
//! wherever it is; and two equal jobs are two.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::World;
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let tree = DiskTree::new(std::env::temp_dir());
    Arc::new(resolve_program(&read_source(text), &tree, "app.sky", false).0.expect("it compiles"))
}

// Each test of a program holds on two and on three nodes, whatever the seed.
fn holds_on_nodes(text: &str) {
    let prog = compiled(text);
    for nodes in [2, 3] {
        for run in World::simulate_cluster(&prog, 40, 1, nodes).expect("it is placed") {
            if let Some(broken) = run.broken {
                panic!(
                    "{} on {nodes} nodes, seed {}: {}\n{}",
                    run.test,
                    broken.seed,
                    broken.reason,
                    broken.trace.join("\n")
                );
            }
        }
    }
}

// The message to `receive` runs where the account it names is, which for half of the seeds is another node: it was
// refused at home as one of another node's, and sent to its `else`, which gave the amount back while the other node
// took it too.
#[test]
fn a_message_to_another_node_runs_there_and_not_its_else_at_home() {
    holds_on_nodes(
        "record Account {
  id: Id
  balance: Int
}

shared accounts: List[Account] = []

effect open_account() -> Id {
  allow anyone
  let id = Id.new()
  accounts[id] <- Account { id: id, balance: 100 }
  id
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
  }
}

test \"an amount sent arrives, once\" {
  session anna
  session bruno
  let x = open_account() as anna
  let y = open_account() as bruno
  send(x, y, 10) as anna
  send(y, x, 25) as bruno
  expect accounts[x] is some(a) and a.balance == 115
  expect accounts[y] is some(b) and b.balance == 85
}

test \"an amount sent to no account comes back, once\" {
  session anna
  let x = open_account() as anna
  let nowhere = Id.new()
  send(x, nowhere, 10) as anna
  expect accounts[x] is some(a) and a.balance == 100
}
",
    );
}

const ASKS: &str = "record Ask {
  id: Id
  times: Int
}

shared asks: List[Ask] = []
shared total = 0

effect start() -> Id {
  allow anyone
  let id = Id.new()
  asks[id] <- Ask { id: id, times: 0 }
  id
}

effect ask(id: Id, k: Int) {
  allow anyone
  if asks[id] is some(a) {
    asks[id].times <- a.times + 1
    after 0.ms add(k) key 7 else no(id)
  }
}

effect add(k: Int) {
  allow caller == clock
  total <- total + k
}

effect no(id: Id) {
  allow caller == clock
  if asks[id] is some(a) {
    asks[id].times <- 0 - a.times
  }
}

effect plan(id: Id) {
  allow anyone
  if asks[id] is some(a) {
    asks[id].times <- a.times + 1
    after 1.s add(5)
    after 1.s add(5)
  }
}
";

// The second message was answered as a duplicate by the node it went to, handed to it again without end, and its `else`
// never ran.
#[test]
fn a_key_sent_again_with_other_arguments_goes_to_else_once_on_any_node() {
    holds_on_nodes(&format!(
        "{ASKS}
test \"by the node that sent the first\" {{
  session anna
  let id = start() as anna
  ask(id, 1) as anna
  ask(id, 2) as anna
  expect total == 1
  expect asks[id] is some(a) and a.times == 0 - 2
}}

test \"by another node, that only the node of the effect can tell\" {{
  session anna
  session bruno
  let x = start() as anna
  let y = start() as bruno
  ask(x, 1) as anna
  expect total == 1
  ask(y, 2) as bruno
  expect total == 1
  expect asks[y] is some(b) and b.times == 0 - 1
}}
"
    ));
}

// The stop of the second took the message of the first with it.
#[test]
fn two_equal_jobs_sent_to_another_node_both_run() {
    holds_on_nodes(&format!(
        "{ASKS}
test \"two equal jobs\" {{
  session anna
  let id = start() as anna
  plan(id) as anna
  at 5.s {{
    expect total == 10
  }}
}}
"
    ));
}
