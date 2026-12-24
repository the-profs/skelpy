//! What one node of a cluster hands another (docs/design/domains.md), on the network of `skelpy test --simulate
//! --nodes`, whose nodes deliver what they sent themselves by the pass a server makes: a message whose effect runs on
//! another node goes there and never to its `else` at home; a key used again with other arguments is refused once,
//! wherever it is; and two equal jobs are two. And what a window at a node is let in by: the rows of every node, and
//! not those of its own alone.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::Value;
use skelpy_runtime::cluster::Placed;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Ids, World};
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

const TEAMS: &str = "record Company {
  id: Id
  name: Text
}
record Membership {
  id: Id
  person: Id
}
record Project {
  id: Id
  name: Text
}
tenant Company members Membership
shared companies: List[Company] = []
shared memberships: List[Membership] = []
shared projects: List[Project] = []

view ProjectRow(Project) {
  allow anyone
  id
  name
}
export flow all_projects(projects) as ProjectRow limit 50 sort name

effect found(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  let m = Id.new()
  companies[id] <- Company { id: id, name: name }
  memberships[m] <- Membership { id: m, person: caller, company: id }
  id
}
effect hire(who: Id) locks memberships {
  allow anyone
  let id = Id.new()
  memberships[id] <- Membership { id: id, person: who }
}
effect nothing() {
  allow anyone
}
";

const TIES: &str = "record Project {
  id: Id
  name: Text
}
record Tie {
  id: Id
  person: Id
  project: Id
}
shared projects: List[Project] = []
shared ties: List[Tie] = []
relation members of Project in ties by project

effect make(who: Id) -> Id {
  allow anyone
  let id = Id.new()
  let t = Id.new()
  projects[id] <- Project { id: id, name: \"one\" }
  ties[t] <- Tie { id: t, person: who, project: id }
  id
}
";

// Two nodes of a program with its views, none with a log, whose windows are people of their own.
fn two_nodes(name: &str, source: &str, views: &[(&str, &str)]) -> (World, World) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("the package");
    for (view, text) in views {
        std::fs::write(dir.join(view), text).expect("the view");
    }
    let prog =
        Arc::new(resolve_program(&read_source(source), &DiskTree::new(&dir), "app.sky", false).0.expect("it compiles"));
    let names = vec!["a".to_string(), "b".to_string()];
    let node = |name: &str, seed: u32| {
        let placed = Arc::new(Placed::new(&prog, name, &names).expect("placed"));
        let mut world = World::on_node(prog.clone(), Ids::Seeded(seed), placed, None, None);
        world.logs.echo = false;
        world
    };
    (node("a", 5), node("b", 6))
}

fn copied(from: &World, name: &str, to: &mut World) {
    let copy = from.copy_for(to.copy_up_to(name)).expect("a copy");
    to.apply_copy(name, &copy);
}

const HOME: &str =
    "<skelpy setup screen home OUTSIDE>\n</skelpy>\n<template>\n  <main><h1>Home</h1></main>\n</template>\n";

#[test]
fn a_window_enters_an_organisation_whose_rows_another_node_holds() {
    let projects = "<skelpy setup screen>\n  import app\n  presence typing = false\n</skelpy>\n<template>\n  <main><h1>Projects</h1><p>{presence.count}</p><ul><li s-for=\"p in app.all_projects key p.id\">{p.name}</li></ul></main>\n</template>\n";
    let home = HOME.replace(" OUTSIDE", "").replace("home>", "home>\n  outside tenant");
    let (mut a, mut b) = two_nodes("node-teams", TEAMS, &[("Home.skyview", &home), ("Projects.skyview", projects)]);
    a.session("anna", None);
    let (bruno, _) = (b.session("bruno", None), b.session("carla", None));
    let skelpy_runtime::world::Outcome::Done(company) = a.call("found", "anna", vec![Value::text("Acme")], None) else {
        panic!("made")
    };
    assert!(a.go("anna", "Projects", Vec::new(), true, Some(company.clone())).expect("asked"));
    assert!(a.call("hire", "anna", vec![bruno], None).ok());
    assert!(
        !b.go("bruno", "Projects", Vec::new(), true, Some(company.clone())).expect("asked"),
        "the copy is not here"
    );
    copied(&a, "a", &mut b);
    assert!(b.go("bruno", "Projects", Vec::new(), true, Some(company.clone())).expect("asked"), "a member goes in");
    assert!(!b.go("carla", "Projects", Vec::new(), true, Some(company)).expect("asked"), "and no one else");
    // A call in it runs where its members are, one that touches none of its rows too.
    let away = b.route_of("nothing", "bruno", &[], None).expect("it runs on the organisation's node");
    assert_eq!(away.node, "a");
}

#[test]
fn a_screen_whose_allow_reads_a_relation_opens_at_a_node_that_does_not_hold_the_rows() {
    let one = "<skelpy setup screen>\n  params(id: Id)\n  allow caller in id.members\n</skelpy>\n<template>\n  <main><h1>One</h1></main>\n</template>\n";
    let home = HOME.replace(" OUTSIDE", "");
    let (mut a, mut b) = two_nodes("node-ties", TIES, &[("Home.skyview", &home), ("One.skyview", one)]);
    // What `make` writes in one transaction is one group, which falls on b.
    b.session("anna", None);
    let (bruno, _) = (a.session("bruno", None), a.session("carla", None));
    let made = b.call("make", "anna", vec![bruno], None);
    let skelpy_runtime::world::Outcome::Done(project) = made else { panic!("{made:?}") };
    copied(&b, "b", &mut a);
    assert!(a.go("bruno", "One", vec![project.clone()], true, None).expect("asked"), "one it ties goes in");
    assert!(!a.go("carla", "One", vec![project], true, None).expect("asked"), "and no one else");
}
