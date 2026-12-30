//! A server alone on several cores, each a node with a log of its own in the folder of the server's, and a server that
//! hosts several nodes of a cluster, asked by the commands their operator runs: each is one server to them, as it runs
//! and once it is stopped, whichever of its nodes holds what they ask of.

mod common;
#[path = "../../../conformance/runner/src/port.rs"]
mod port;

use common::{KEY, Program, asked_read};
use port::free_port;
use skelpy_core::value::Value;
use skelpy_runtime::cluster::{node_of, row_domain};

// The lanterns of a harbour, each made brighter by its id, and what who saw one wrote beside it.
const HARBOUR: &str = "record Lantern {
  id: Id
  glow: Int
}

record Mark {
  id: Id
  by: Id
  personal words of by: Text
}

shared lanterns: List[Lantern] = []
shared marks: List[Mark] = []

effect brighten(lantern: Id) -> Int {
  allow anyone
  let lit = if lanterns[lantern] is some(found) { found.glow + 1 } else { 1 }
  lanterns[lantern] <- Lantern { id: lantern, glow: lit }
  lit
}

effect glow(lantern: Id) -> Int {
  allow anyone
  if lanterns[lantern] is some(found) { found.glow } else { 0 }
}

effect mark(lantern: Id, personal words of caller: Text) {
  allow anyone
  marks[lantern] <- Mark { id: lantern, by: caller, words: words }
}
";

// The gardens of a town, each an organisation of its keepers, and a count of them all, which reads every garden at
// once: no node of several holds them whole.
const GARDENS: &str = "record Garden {
  id: Id
  name: Text
}

record Keeper {
  id: Id
  person: Id
}

shared gardens: List[Garden] = []
shared keepers: List[Keeper] = []

tenant Garden members Keeper

effect dig(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  gardens[id] <- Garden { id: id, name: name }
  let keeper = Id.new()
  keepers[keeper] <- Keeper { id: keeper, person: caller, garden: id }
  id
}

effect survey() -> Int across tenants locks gardens {
  allow caller == operator
  gardens.count(|garden| garden.name != \"\")
}
";

const TWO: [(&str, &str); 1] = [("SKELPY_CORES", "2")];
const THREE: [(&str, &str); 1] = [("SKELPY_CORES", "3")];

// The operator of this machine, as the commands call.
const OPERATOR: &str = "01000000000000000000000000000000";

// The id of a lantern on each of the nodes of a cluster, in their order: a row is on the node its id falls on.
fn lantern_on_each(nodes: &[&str]) -> Vec<String> {
    let names: Vec<String> = nodes.iter().map(|node| (*node).to_string()).collect();
    let on = |id: &String| node_of(&names, row_domain(&Value::id_of_hex(id).expect("an id"))).to_string();
    let found = nodes.iter().map(|node| (1..u32::MAX).map(|n| format!("{n:032x}")).find(|id| on(id) == *node));
    found.map(|id| id.expect("an id on the node")).collect()
}

// The first words of each line a command says, as many as asked.
fn starts(said: &str, words: usize) -> Vec<String> {
    said.lines().map(|line| line.split(' ').take(words).collect::<Vec<_>>().join(" ")).collect()
}

// A command on the logs of a server that does not run is asked of the core that holds its row, and what a command says
// of the server is read from the logs of them all.
#[test]
fn a_command_on_a_stopped_server_runs_on_the_core_that_holds_its_row() {
    let harbour = Program::new(HARBOUR);
    let lanterns = lantern_on_each(&["core-1", "core-2", "core-3"]);
    // The lantern of the second core is made brighter twice.
    for lantern in [0, 1, 2, 1] {
        let (ok, said) = harbour.run_as(&["call", "app.sky", "brighten", &lanterns[lantern]], &THREE);
        assert!(ok, "{said}");
    }
    // The folder says its cores, which a command is not told again.
    assert_eq!(harbour.call("glow", &[&lanterns[1]]), "2");
    let (_, status) = harbour.run(&["status", "app.sky"]);
    assert!(status.contains("\n4 events, the last at "), "{status}");
    assert!(status.contains(": core-1 1, core-2 2, core-3 1\n"), "{status}");
    // Each event is said by its core and its number there, in the order of their times.
    let (_, why) = harbour.run(&["why", "app.sky", "lanterns"]);
    assert_eq!(starts(&why, 2), ["core-1 #1", "core-2 #1", "core-3 #1", "core-2 #2"], "{why}");
    let (ok, checked) = harbour.run(&["check", "app.sky", "--log", "app.sky.log"]);
    let reads = |core: &str, events: &str| checked.contains(&format!("{core}: the program reads it whole ({events})"));
    assert!(ok && reads("core-1", "1 event") && reads("core-2", "2 events") && reads("core-3", "1 event"), "{checked}");
    // A row does not move: another count of cores is refused, and so are the nodes of a cluster of many.
    let (ok, said) = harbour.run_as(&["call", "app.sky", "glow", &lanterns[0]], &[("SKELPY_CORES", "4")]);
    assert!(!ok && said.contains("app.sky.log was written on 3 cores, and SKELPY_CORES says 4"), "{said}");
    let nodes = [
        ("SKELPY_NODES", "a=http://127.0.0.1:1,b=http://127.0.0.1:2"),
        ("SKELPY_NODE", "a"),
        ("SKELPY_CLUSTER_KEY", KEY),
    ];
    let (ok, said) = harbour.run_as(&["status", "app.sky"], &nodes);
    assert!(!ok && said.contains("app.sky.log was written by a server alone on 3 cores"), "{said}");
    // The log of a server on one core is not opened on several.
    let alone = Program::new(HARBOUR);
    alone.call("brighten", &[&lanterns[0]]);
    let (ok, said) = alone.run_as(&["call", "app.sky", "glow", &lanterns[0]], &TWO);
    assert!(!ok && said.contains("app.sky.log was written on one core, and SKELPY_CORES says 2"), "{said}");
}

// A server on several cores answers its operator as one: a call runs on the core of its row, the status says the events
// of each, an event is named by its core, and a window of any core reads the rows of them all. Started again with
// nothing said of its cores, it runs on as many as wrote its logs.
#[test]
fn a_server_on_several_cores_is_one_server_to_its_operator() {
    let harbour = Program::new(HARBOUR);
    let port = free_port();
    let server = harbour.serve(port, &THREE);
    let lanterns = lantern_on_each(&["core-1", "core-2", "core-3"]);
    for lantern in [0, 1, 2, 1] {
        harbour.call("brighten", &[&lanterns[lantern]]);
    }
    let (_, status) = harbour.run(&["status", "app.sky"]);
    assert!(status.contains("\n4 events, the last at "), "{status}");
    assert!(status.contains(": core-1 1, core-2 2, core-3 1\n"), "{status}");
    let (_, json) = harbour.run(&["status", "app.sky", "--json"]);
    let squeezed: String = json.split_whitespace().collect();
    assert!(squeezed.contains("\"event\":4,") && squeezed.contains("{\"node\":\"core-2\",\"event\":2,"), "{json}");
    let (_, why) = harbour.run(&["why", "app.sky", &format!("lanterns[{}]", lanterns[1])]);
    assert_eq!(starts(&why, 2), ["core-2 #1", "core-2 #2"], "{why}");
    // The last events of them all, each with its node; those after one are asked of the node that numbers it.
    let last = asked_read(port, &harbour, "events", &["", "3"]);
    assert_eq!(last.matches("\"node\":").count(), 3, "{last}");
    let after = asked_read(port, &harbour, "events", &["1"]);
    let whose = "each node of this server numbers its own events: the events after 1 are asked of one of core-1, core-2, core-3";
    assert!(after.contains(whose), "{after}");
    let of_one = asked_read(port, &harbour, "events", &["1", "", "core-2"]);
    assert!(of_one.matches("\"seq\":").count() == 1 && of_one.contains("\"seq\":2,\"node\":\"core-2\""), "{of_one}");
    let unknown = asked_read(port, &harbour, "events", &["", "", "core-9"]);
    assert!(unknown.contains("this server holds no node core-9: its nodes are core-1, core-2, core-3"), "{unknown}");
    let state = asked_read(port, &harbour, "state", &["lanterns"]);
    assert!(lanterns.iter().all(|lantern| state.contains(lantern.as_str())), "{state}");
    drop(server);
    let _again = harbour.serve(port, &[]);
    assert_eq!(harbour.call("glow", &[&lanterns[1]]), "2");
    assert_eq!(harbour.call("brighten", &[&lanterns[2]]), "2");
    let (_, status) = harbour.run(&["status", "app.sky"]);
    assert!(status.contains(": core-1 1, core-2 2, core-3 2\n"), "{status}");
}

// The logs of the cores are copied into one folder, which says the cores as theirs does, and put back log by log. When
// the copy of any lacks an event, the logs that were there are kept together, and a restore of what is kept puts the
// server back as it was.
#[test]
fn the_logs_of_several_cores_are_copied_and_put_back_together() {
    let harbour = Program::new(HARBOUR);
    let port = free_port();
    let server = harbour.serve(port, &TWO);
    let lanterns = lantern_on_each(&["core-1", "core-2"]);
    for lantern in &lanterns {
        harbour.call("brighten", &[lantern]);
    }
    std::fs::create_dir_all(harbour.0.join("copy")).expect("a folder");
    let (ok, said) = harbour.run(&["copy", "app.sky", "copy"]);
    assert!(ok && said.contains(", 2 events, to "), "{said}");
    // Each log has the keys of its own people, which no copy holds.
    assert!(said.contains("core-1/keys, ") && said.contains("core-2/keys, not in the copy"), "{said}");
    let copied = harbour.0.join("copy").join("app.sky.log");
    assert_eq!(std::fs::read_to_string(copied.join("cores")).expect("its cores").trim(), "2");
    assert!(copied.join("core-1").is_dir() && copied.join("core-2").is_dir());
    // The copy lacks an event of the second core alone, and the logs of both are kept.
    harbour.call("brighten", &[&lanterns[1]]);
    drop(server);
    let (ok, said) = harbour.run(&["restore", "app.sky", "copy/app.sky.log"]);
    assert!(ok && said.contains("restored 2 events\n"), "{said}");
    let kept = "the logs that were there are kept in app.sky.log.replaced: skelpy restore app.sky app.sky.log.replaced puts them back";
    assert!(said.contains(kept), "{said}");
    assert_eq!(harbour.call("glow", &[&lanterns[1]]), "1");
    let replaced = harbour.0.join("app.sky.log.replaced");
    assert_eq!(std::fs::read_to_string(replaced.join("cores")).expect("its cores").trim(), "2");
    assert!(replaced.join("core-1").is_dir() && replaced.join("core-2").is_dir());
    // What is kept holds every event of the copy that took its place, so nothing more is kept as it is put back.
    let (ok, said) = harbour.run(&["restore", "app.sky", "app.sky.log.replaced"]);
    assert!(ok && said.contains("restored 3 events\n") && !said.contains("kept"), "{said}");
    assert_eq!(harbour.call("glow", &[&lanterns[1]]), "2");
    // A copy of the log of one node is not put in the place of those of two.
    let alone = Program::new(HARBOUR);
    alone.call("brighten", &[&lanterns[0]]);
    let one = alone.0.join("app.sky.log").display().to_string();
    let (ok, said) = harbour.run(&["restore", "app.sky", &one]);
    let moved = "is a copy of the log of one node, and app.sky.log holds that of the nodes core-1, core-2";
    assert!(!ok && said.contains(moved), "{said}");
}

// The logs of several cores are kept together when the copy of one lacks an event: those of the cores with no event
// too, so that what is kept is the server as it was, and one restore of it puts the server back.
#[test]
fn every_core_is_kept_when_the_copy_of_one_lacks_an_event() {
    let harbour = Program::new(HARBOUR);
    let server = harbour.serve(free_port(), &THREE);
    let cores = ["core-1", "core-2", "core-3"];
    let lantern = &lantern_on_each(&cores)[1];
    harbour.call("brighten", &[lantern]);
    std::fs::create_dir_all(harbour.0.join("copy")).expect("a folder");
    let (ok, said) = harbour.run(&["copy", "app.sky", "copy"]);
    assert!(ok && said.contains(", 1 event, to "), "{said}");
    harbour.call("brighten", &[lantern]);
    drop(server);
    let (ok, said) = harbour.run(&["restore", "app.sky", "copy/app.sky.log"]);
    assert!(ok && said.contains("restored 1 event\n"), "{said}");
    assert!(said.contains("the logs that were there are kept in app.sky.log.replaced: "), "{said}");
    assert_eq!(harbour.call("glow", &[lantern]), "1");
    let replaced = harbour.0.join("app.sky.log.replaced");
    assert_eq!(std::fs::read_to_string(replaced.join("cores")).expect("its cores").trim(), "3");
    for core in cores {
        assert!(replaced.join(core).is_dir(), "the log of {core} is kept");
    }
    let (ok, said) = harbour.run(&["restore", "app.sky", "app.sky.log.replaced"]);
    assert!(ok && said.contains("restored 2 events\n") && !said.contains("kept"), "{said}");
    assert_eq!(harbour.call("glow", &[lantern]), "2");
}

// The copy of each log is made ready before any takes the place of its log: a copy that is not there leaves every log
// as it was, and none is its copy's while another is not.
#[test]
fn no_log_is_put_back_unless_the_copy_of_each_is_ready() {
    let harbour = Program::new(HARBOUR);
    let server = harbour.serve(free_port(), &TWO);
    let lanterns = lantern_on_each(&["core-1", "core-2"]);
    for lantern in &lanterns {
        harbour.call("brighten", &[lantern]);
    }
    std::fs::create_dir_all(harbour.0.join("copy")).expect("a folder");
    let (ok, said) = harbour.run(&["copy", "app.sky", "copy"]);
    assert!(ok, "{said}");
    for lantern in &lanterns {
        harbour.call("brighten", &[lantern]);
    }
    drop(server);
    // A copy that holds the log of one core alone is refused as it is read.
    let made = harbour.0.join("copy").join("app.sky.log");
    std::fs::rename(made.join("core-2"), harbour.0.join("aside")).expect("moved");
    let (ok, said) = harbour.run(&["restore", "app.sky", "copy/app.sky.log"]);
    let lacks =
        "copy/app.sky.log holds no copy of the log of core-2: a copy of the logs of several nodes holds that of each";
    assert!(!ok && said.contains(lacks), "{said}");
    // And one that goes missing later, once the copy of the first log is ready beside it.
    let log = harbour.0.join("app.sky.log");
    let cluster = skelpy_server::Cluster::of_cores(2);
    let logs = skelpy_server::logs_in(Some(&cluster), &log);
    let copies = [made.join("core-1"), made.join("core-2")];
    let refused = skelpy_server::put_back(Some(&cluster), &log, &logs, &copies).expect_err("a copy is not there");
    assert!(refused.starts_with("no file "), "{refused}");
    assert!(!log.join("core-1.restoring").exists(), "the copy that was ready is taken away");
    assert!(!harbour.0.join("app.sky.log.replaced").exists(), "nothing was kept, since nothing was replaced");
    for lantern in &lanterns {
        assert_eq!(harbour.call("glow", &[lantern]), "2");
    }
}

// A program that is not placed on many nodes is refused before the folder of its logs says its cores, so the folder is
// as it was, and the program runs on one core after.
#[test]
fn a_program_that_is_not_placed_on_several_cores_leaves_its_folder_as_it_was() {
    let gardens = Program::new(GARDENS);
    let log = gardens.0.join("app.sky.log");
    let refused = "the program cannot be placed on many nodes: effect survey locks gardens across the organisations";
    let (ok, said) = gardens.run_as(&["call", "app.sky", "survey"], &TWO);
    assert!(!ok && said.contains(refused), "{said}");
    assert!(!log.exists(), "a command wrote in the folder");
    let mut server = gardens.start(free_port(), &TWO, &[]);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while server.0.try_wait().expect("its end").is_none() {
        assert!(std::time::Instant::now() < until, "the server goes on");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!log.exists(), "a server wrote in the folder");
    gardens.call("dig", &["orchard"]);
    assert_eq!(gardens.call("survey", &[]), "1");
    let (ok, said) = gardens.run_as(&["call", "app.sky", "survey"], &TWO);
    assert!(!ok && said.contains("was written on one core, and SKELPY_CORES says 2"), "{said}");
}

// What a person wrote is on the core of each row it is in: it is shown from the logs of them all, and forgotten on each,
// by a command on the logs and by the server as it runs.
#[test]
fn a_person_is_shown_and_forgotten_on_every_core() {
    let harbour = Program::new(HARBOUR);
    let lanterns = lantern_on_each(&["core-1", "core-2", "core-3"]);
    // How many times the words of the person are among what is theirs, in the three rows and the three calls that
    // wrote them, and whether the person is forgotten.
    let theirs = |words: &str| {
        let (ok, person) = harbour.run(&["person", "app.sky", OPERATOR]);
        assert!(ok, "{person}");
        (person.matches(words).count(), person.contains("\"forgotten\": true"))
    };
    for lantern in &lanterns {
        let (ok, said) = harbour.run_as(&["call", "app.sky", "mark", lantern, "seen at dusk"], &THREE);
        assert!(ok, "{said}");
    }
    assert_eq!(theirs("seen at dusk"), (6, false));
    assert_eq!(harbour.run(&["forget", "app.sky", OPERATOR]), (true, "forgotten\n".into()));
    assert_eq!(theirs("seen at dusk"), (0, true));
    // Who comes back is someone to forget again, by the server.
    let port = free_port();
    let _server = harbour.serve(port, &[]);
    for lantern in &lanterns {
        harbour.call("mark", &[lantern, "seen at dawn"]);
    }
    assert_eq!(theirs("seen at dawn"), (6, false));
    assert_eq!(harbour.run(&["forget", "app.sky", OPERATOR]), (true, "forgotten\n".into()));
    assert_eq!(theirs("seen at dawn"), (0, true));
    let (_, status) = harbour.run(&["status", "app.sky"]);
    assert!(status.contains("nothing waits to run"), "{status}");
}

// A call signed with the operator's key, from anywhere, runs on the core that holds its row; one signed with another
// key is told nothing of where it would run, and runs on no core: the server checks it before it sends it on.
#[test]
fn a_call_signed_by_the_operator_is_checked_before_it_is_sent_on_to_the_core_of_its_row() {
    let harbour = Program::new(HARBOUR);
    let secret = "a secret of the operator of the harbour";
    let keys = format!("{{ \"keys\": [{{ \"id\": \"operator\", \"secret\": \"{secret}\", \"active\": true }}] }}");
    std::fs::write(harbour.0.join("sky.operator.json"), keys).expect("written");
    let port = free_port();
    let _server = harbour.serve(port, &THREE);
    let lanterns = lantern_on_each(&["core-1", "core-2", "core-3"]);
    let address = format!("http://127.0.0.1:{port}");
    let signed = |key: &str, lantern: &str| {
        let call = ["call", "app.sky", "brighten", lantern, "--remote", &address];
        harbour.run_as(&call, &[("SKELPY_OPERATOR_KEY", key)])
    };
    for lantern in &lanterns {
        let (ok, said) = signed(secret, lantern);
        assert!(ok && said.ends_with("1\n"), "{said}");
        let (ok, said) = signed("the secret of someone else, as long", lantern);
        assert!(!ok && said.contains("forbidden") && !said.contains("core-"), "{said}");
    }
    for lantern in &lanterns {
        assert_eq!(harbour.call("glow", &[lantern]), "1");
    }
}

// A fresh start empties the log of each core and keeps those that were there together, as a restore does; the server
// runs on as many cores as before. The state at an instant is of one log, and is not shown of several.
#[test]
fn a_fresh_start_empties_the_log_of_each_core_and_keeps_them_together() {
    let harbour = Program::new(HARBOUR);
    let lanterns = lantern_on_each(&["core-1", "core-2"]);
    for lantern in &lanterns {
        let (ok, said) = harbour.run_as(&["call", "app.sky", "brighten", lantern], &TWO);
        assert!(ok, "{said}");
    }
    let (ok, said) = harbour.run(&["dev", "app.sky", "--at", "2026-12-05T10:00:00Z"]);
    let of_one = "app.sky.log holds the logs of the nodes core-1, core-2, and --at shows the log of one";
    assert!(!ok && said.contains(of_one), "{said}");
    let port = free_port();
    let _server = harbour.serve_with(port, &[], &["--fresh"]);
    let (_, status) = harbour.run(&["status", "app.sky"]);
    assert!(status.contains("no event yet"), "{status}");
    assert_eq!(harbour.call("brighten", &[&lanterns[1]]), "1");
    let (_, status) = harbour.run(&["status", "app.sky"]);
    assert!(status.contains(": core-1 0, core-2 1\n"), "{status}");
    let replaced = harbour.0.join("app.sky.log.replaced");
    assert_eq!(std::fs::read_to_string(replaced.join("cores")).expect("its cores").trim(), "2");
    assert!(replaced.join("core-1").is_dir() && replaced.join("core-2").is_dir());
    // Nothing a fresh start made is left among the logs, which the next command reads.
    let mut inside: Vec<String> = std::fs::read_dir(harbour.0.join("app.sky.log"))
        .expect("the folder")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    inside.sort();
    assert_eq!(inside, ["core-1", "core-2", "cores"]);
}

// A server on several cores gives the log of each core to a new version, which goes on on as many.
#[test]
fn a_server_on_several_cores_gives_the_log_of_each_to_a_new_version() {
    let harbour = Program::new(HARBOUR);
    let port = free_port();
    let old = harbour.serve(port, &THREE);
    let lanterns = lantern_on_each(&["core-1", "core-2", "core-3"]);
    for lantern in &lanterns {
        harbour.call("brighten", &[lantern]);
    }
    let _new = harbour.take_over(port, &[], old);
    for lantern in &lanterns {
        assert_eq!(harbour.call("brighten", &[lantern]), "2");
    }
    let (_, status) = harbour.run(&["status", "app.sky"]);
    assert!(status.contains(": core-1 2, core-2 2, core-3 2\n"), "{status}");
}

// A server hosts two nodes of a cluster of three, at one address: the server of the third reaches each by its name, and
// what is asked at the server of the two runs on the one of them that holds the row.
#[test]
fn a_server_that_hosts_two_nodes_of_a_cluster_is_reached_as_each_of_them() {
    let (two, one) = (Program::new(HARBOUR), Program::new(HARBOUR));
    let (at_two, at_one) = (free_port(), free_port());
    let nodes = format!("a=http://127.0.0.1:{at_two},b=http://127.0.0.1:{at_two},c=http://127.0.0.1:{at_one}");
    let env = |own| [("SKELPY_NODES", nodes.as_str()), ("SKELPY_NODE", own), ("SKELPY_CLUSTER_KEY", KEY)];
    let _two = two.serve(at_two, &env("a,b"));
    let _one = one.serve(at_one, &env("c"));
    let lanterns = lantern_on_each(&["a", "b", "c"]);
    // The lantern of each node, made brighter at the server that does not host it.
    assert_eq!(one.call("brighten", &[&lanterns[0]]), "1");
    assert_eq!(one.call("brighten", &[&lanterns[1]]), "1");
    assert_eq!(two.call("brighten", &[&lanterns[2]]), "1");
    // At the server that hosts it, the second node's is not the first's.
    assert_eq!(two.call("brighten", &[&lanterns[1]]), "2");
    let (_, status) = two.run(&["status", "app.sky"]);
    assert!(status.contains("\n3 events, the last at ") && status.contains(": a 1, b 2\n"), "{status}");
    let (_, status) = one.run(&["status", "app.sky"]);
    assert!(status.contains("\n1 event, the last at "), "{status}");
    // Each node keeps its log in a folder of its name, in the folder of the server that hosts several.
    let log = two.0.join("app.sky.log");
    assert!(log.join("a").join("root").exists() && log.join("b").join("root").exists() && !log.join("cores").exists());
    assert!(one.0.join("app.sky.log").join("root").exists());
}
