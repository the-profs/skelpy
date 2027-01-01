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
use skelpy_runtime::world::{Ids, Outcome, Tests, World};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let tree = DiskTree::new(std::env::temp_dir());
    Arc::new(resolve_program(&read_source(text), &tree, "app.sky", false).0.expect("it compiles"))
}

// Each test of a program holds on two and on three nodes, whatever the seed.
fn holds_on_nodes(text: &str) {
    let prog = compiled(text);
    let tests = Tests::of(&prog);
    for run in tests.simulate(40, 1) {
        assert_eq!(run.broken, None, "{} on one server", run.test);
    }
    for nodes in [2, 3] {
        for run in tests.simulate_cluster(40, 1, nodes).expect("it is placed") {
            if let Some(broken) = run.broken {
                panic!(
                    "{} on {nodes} nodes, seed {}: {}\n{}",
                    run.test,
                    broken.seed,
                    broken.stopped.why,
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

#[test]
fn a_message_that_says_else_nothing_is_done_once_refused_on_any_node() {
    holds_on_nodes(&format!(
        "{}
test \"another under its key, and one its effect refuses\" {{
  session anna
  session bruno
  let x = start() as anna
  let y = start() as bruno
  ask(x, 1) as anna
  expect total == 1
  ask(y, 2) as bruno
  ask(x, 3) as anna
  expect total == 1
  expect asks[x] is some(a) and a.times == 2
  expect asks[y] is some(b) and b.times == 1
  expect after_it == 3
}}
",
        ASKS.replace(
            "    after 0.ms add(k) key 7 else no(id)\n",
            "    after 0.ms add(k) key 7 else nothing\n    let one = Id.new()\n    after 0.ms refused() key one else nothing\n    after 0.ms went() key one else nothing\n"
        ) + "
shared after_it = 0

effect refused() {
  allow caller == clock
  reject \"no\"
}

effect went() {
  allow caller == clock
  after_it <- after_it + 1
}
"
    ));
}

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
    let (mut a, b) = two_nodes("node-ties", TIES, &[("Home.skyview", &home), ("One.skyview", one)]);
    // What `make` writes in one transaction is one group, which one of the two nodes holds.
    a.session("dora", None);
    let away = a.route_of("make", "dora", &[Value::None], None).is_some();
    let (mut holder, name, mut other) = if away { (b, "b", a) } else { (a, "a", b) };
    holder.session("anna", None);
    let (bruno, _) = (other.session("bruno", None), other.session("carla", None));
    let made = holder.call("make", "anna", vec![bruno], None);
    let skelpy_runtime::world::Outcome::Done(project) = made else { panic!("{made:?}") };
    copied(&holder, name, &mut other);
    assert!(other.go("bruno", "One", vec![project.clone()], true, None).expect("asked"), "one it ties goes in");
    assert!(!other.go("carla", "One", vec![project], true, None).expect("asked"), "and no one else");
}

const PARCELS: &str = "secret post = http(\"http://127.0.0.1:9\", env(\"PATH\")) keeps nothing
record Parcel {
  id: Id
  said: Text
}
shared parcels: List[Parcel] = []
effect make() -> Id {
  allow anyone
  let id = Id.new()
  parcels[id] <- Parcel { id: id, said: \"\" }
  id
}
effect send(id: Id) {
  allow anyone
  after 0.ms ship(id)
}
effect ship(post: secret, id: Id) locks parcels[id] {
  allow caller == clock
  let said = post.post(\"/parcels\", id)
  if said == \"none\" { reject \"no parcel\" }
  parcels[id].said <- said
}
";

// The one message a node has for the other, handed to it: what that node said of it.
fn handed(from: &mut World, to: &mut World) -> &'static str {
    let heads = from.remote_heads(|_, _| true);
    let [(job, _)] = heads.as_slice() else { panic!("{} messages", heads.len()) };
    let result = to.accept(job, &from.hand_group(job));
    from.settle_handed(job, result)
}

// A job whose service cannot be reached from the node of its rows waits where it was sent, longer each time, as one that
// runs where it was sent does: it was handed over again at once, and again.
#[test]
fn a_job_that_could_not_run_on_another_node_waits_longer_each_time() {
    use skelpy_runtime::outside::{Again, Answer, Fault};
    let (mut a, mut b) = two_nodes("nodes_later", PARCELS, &[]);
    for node in [&mut a, &mut b] {
        node.ask_off_world();
        node.session("anna", None);
    }
    let Outcome::Done(id) = b.call("make", "anna", Vec::new(), None) else { panic!("made") };
    assert!(a.call("send", "anna", vec![id], None).ok());
    a.advance(1).expect("the clock moves");
    for wait in [2_000, 4_000, 8_000] {
        assert_eq!(handed(&mut a, &mut b), "held");
        let asks = b.take_asks();
        assert_eq!(asks.len(), 1);
        b.answered(asks[0].0, Err(Fault { why: "not reached".into(), again: Again::Helps }));
        assert_eq!(handed(&mut a, &mut b), "retry");
        a.advance(wait - 1).expect("the clock moves");
        assert!(a.remote_heads(|_, _| true).is_empty(), "it waits {wait} ms");
        a.advance(1).expect("the clock moves");
    }
    assert_eq!(handed(&mut a, &mut b), "held");
    let asks = b.take_asks();
    b.answered(asks[0].0, Ok(Answer::Text("p1".into())));
    assert_eq!(handed(&mut a, &mut b), "duplicate");
    assert!(a.remote_heads(|_, _| true).is_empty());
}

// A job without a key whose effect asks a service runs on the node of its rows, which holds it while the service is
// asked and asks once however often it is sent; and one the effect refuses is done there, as where it was sent, and is
// not sent again and again.
#[test]
fn a_job_that_asks_a_service_runs_once_on_the_node_of_its_rows() {
    use skelpy_runtime::outside::{Again, Answer, Fault};
    let (mut a, mut b) = two_nodes("nodes_ask", PARCELS, &[]);
    for node in [&mut a, &mut b] {
        node.ask_off_world();
        node.session("anna", None);
    }
    let answers = [
        Ok(Answer::Text("p1".into())),
        Ok(Answer::Text("none".into())),
        Err(Fault { why: "timeout".into(), again: Again::Repeats }),
    ];
    for (at, answer) in answers.into_iter().enumerate() {
        let Outcome::Done(id) = b.call("make", "anna", Vec::new(), None) else { panic!("made") };
        assert!(a.call("send", "anna", vec![id.clone()], None).ok());
        a.advance(1).expect("the clock moves");
        assert_eq!(handed(&mut a, &mut b), "held");
        assert_eq!(handed(&mut a, &mut b), "held");
        let asks = b.take_asks();
        assert_eq!(asks.len(), 1);
        b.answered(asks[0].0, answer);
        assert_eq!(handed(&mut a, &mut b), "duplicate", "answer {at}: {:?}", b.logs.lines);
        assert!(a.remote_heads(|_, _| true).is_empty() && b.take_asks().is_empty());
        let Some(Value::List(rows)) = b.read("parcels") else { panic!("rows") };
        let said = rows.iter().find(|row| row.field("id") == Some(&id)).and_then(|row| row.field("said"));
        assert_eq!(said, Some(&Value::text(if at == 0 { "p1" } else { "" })));
    }
}

// What a test says its state starts from is in no event: a server that stopped before anything was written came back
// with what the program starts from, and the test ended in what neither of the two starts makes.
#[test]
fn what_a_test_starts_from_is_there_after_a_stop_of_the_server() {
    holds_on_nodes(
        r#"
        record Box { id: Id, weight: Int }
        shared stock = 5
        shared boxes: List[Box] = []
        effect take() locks stock { allow anyone  stock <- stock - 1 }
        effect add(weight: Int) locks boxes { allow anyone  boxes <- boxes + [Box { id: Id.new(), weight: weight }] }
        test "a number" {
          stock = 9
          take() as anna
          take() as anna
          expect stock == 7
        }
        test "the rows of a list" {
          boxes = [Box { id: Id.new(), weight: 3 }, Box { id: Id.new(), weight: 4 }]
          add(5) as anna
          expect boxes.sum(|box| box.weight) == 12
        }
        "#,
    );
}

const LOCKERS: &str = "record Locker { id: Id, owner: Id, label: Text, personal code of owner: Text }
view Door(Locker) { allow anyone id label code }
shared lockers: List[Locker] = []
export shared taken = 0
export flow doors(lockers) as Door limit 9 sort label
effect take(owner: Id, label: Text, code: Text) {
  allow anyone
  let id = Id.new()
  lockers[id] <- Locker { id: id, owner: owner, label: label, code: code }
  taken <- taken + 1
}
effect leave() {
  allow anyone
  forget caller
}
";

// A forget another node asked for is an event of the clock here. Under `skelpy dev` the patch of it says its name, what
// it changed and what its event costs, and no cause: not the effect before it, nor the person who called that one, nor
// what that one wrote over.
#[test]
fn a_forget_another_node_asked_for_says_no_cause_of_the_effect_before_it() {
    let home = "<skelpy setup screen home>\n  import app\n</skelpy>\n<template>\n  <main><p>{app.taken}</p><i s-for=\"d in app.doors key d.id\">{d.label} {d.code}</i></main>\n</template>\n";
    let (mut a, b) = two_nodes("node-forget-cause", LOCKERS, &[("Home.skyview", home)]);
    a.session("dora", None);
    let away = a.route_of("take", "dora", &[Value::None, Value::text(""), Value::text("")], None).is_some();
    let (mut holder, mut other) = if away { (b, a) } else { (a, b) };
    holder.dev.causes = true;
    let anna = other.session("anna", None);
    holder.session("bruno", None);
    holder.snapshot("bruno", true).expect("the screen");
    let text = |word: &str| Value::text(word);
    // What a patch says of the change it comes from, and the code of the one locker as this window is sent it.
    let said = |patch: &Value| -> ([Vec<String>; 3], i64, Option<Value>) {
        let texts = |of: &str| patch.field(of).unwrap().items().iter().map(Value::show).collect();
        let Some(Value::Int(bytes)) = patch.field("bytes") else { panic!("{patch:?}") };
        let doors = patch.field("changed").unwrap().field("doors").unwrap().field("upsert").unwrap();
        (
            ["effects", "fields", "flows"].map(texts),
            *bytes,
            doors.items().get(0).and_then(|door| door.field("code")).cloned(),
        )
    };
    let names = |of: [&[&str]; 3]| of.map(|names| names.iter().map(|name| (*name).to_string()).collect::<Vec<_>>());
    assert!(holder.call("take", "bruno", vec![anna, text("north"), text("4471")], None).ok());
    let told = holder.snapshot("bruno", false).expect("a patch");
    let (of_take, cost, code) = said(&told);
    assert_eq!((of_take, code), (names([&["take"], &["taken"], &["doors"]]), Some(Value::Sealed)));
    let cause = told.field("cause").expect("a person called it");
    assert_eq!((cause.field("by"), cause.field("changes").unwrap().items().len()), (Some(&text("you")), 1));
    assert!(other.call("leave", "anna", Vec::new(), None).ok());
    assert_eq!(handed(&mut other, &mut holder), "done");
    let told = holder.snapshot("bruno", false).expect("a patch");
    let (of_forget, its_cost, code) = said(&told);
    assert_eq!((of_forget, code), (names([&["forget"], &[], &["doors"]]), Some(Value::Forgotten)));
    assert!(told.field("cause").is_none() && its_cost < cost, "{told:?}");
}
