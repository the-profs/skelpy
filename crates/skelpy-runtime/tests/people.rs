//! What the world keeps of the people whose values a program holds (docs/design/personal.md): what the log keeps of a
//! call, over every effect it runs and each person it wrote of; the calls and the jobs that wait when a person is
//! forgotten; what a `declassify` lets out; who is seen in a presence; and a log an earlier build wrote, written again
//! whatever step a stop cut.

#[path = "common/files.rs"]
mod files;

use files::on_disk;
use skelpy_core::check::program::Program;
use skelpy_core::log::event::event_value;
use skelpy_core::value::personal::DAY;
use skelpy_core::value::{Personal, Value};
use skelpy_runtime::disk::{Refusal, refuse, steps};
use skelpy_runtime::log::keys::{Keys, lock_value, open_value};
use skelpy_runtime::outside::{Answer, Ask};
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

// The program of a folder with its screens beside it: a folder of its own, as the tests of a file run at once.
fn with_screens(text: &str, screens: &[(&str, &str)]) -> Arc<Program> {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let base = folder(&format!("screens-{}", MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(base.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).expect("made");
    std::fs::write(base.join("app.sky"), text).expect("made");
    for (name, page) in screens {
        std::fs::write(base.join(name), page).expect("made");
    }
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(base.clone());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let _ = std::fs::remove_dir_all(&base);
    Arc::new(prog)
}

fn world(text: &str) -> World {
    let mut world = World::new(compiled(text), Ids::Seeded(5));
    world.logs.echo = false;
    world
}

fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-people-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

fn person(name: &str) -> Value {
    let mut id = [0u8; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    Value::Id(id)
}

fn line(who: &str, text: &str) -> Value {
    skelpy_core::log::event::record(vec![("text", Value::text(text)), ("who", person(who))])
}

// The events of a world that say a text.
fn saying(world: &World, text: &str) -> usize {
    world.log().iter().filter(|event| event_value(event).show().contains(text)).count()
}

const COMPANIES: &str = "record Company {
  id: Id
  name: Text
}
record Member {
  id: Id
  person: Id
}
export shared companies: List[Company] = []
export shared members: List[Member] = []
tenant Company members Member
export effect open_company(name: Text) -> Id outside tenant {
  allow anyone
  let company = Id.new()
  companies[company] <- Company { id: company, name: name }
  let member = Id.new()
  members[member] <- Member { id: member, person: caller, company: company }
  company
}
export effect invite(who: Id) {
  allow anyone
  let member = Id.new()
  members[member] <- Member { id: member, person: who }
}
";

const START: &str = "<skelpy setup screen home>
  outside tenant
  import app { open_company }
</skelpy>

<template>
  <main><button type=\"button\" @click=\"open_company('a')\">open</button></main>
</template>
";

const BOARD: &str = "<skelpy setup screen>
  presence typing = \"\"
  presence room = \"\" across
  local draft = \"\"
</skelpy>

<template>
  <main>
    <p>{presence.count}</p>
    <p s-for=\"text in presence.typing\">{text}</p>
    <p s-for=\"text in presence.room\">{text}</p>
    <label>draft <input s-model=\"draft\" /></label>
    <button type=\"button\" @click=\"typing = draft\">type</button>
    <button type=\"button\" @click=\"room = draft\">say</button>
  </main>
</template>
";

#[test]
fn a_presence_shows_no_window_of_another_organisation() {
    let mut world =
        World::new(with_screens(COMPANIES, &[("Start.skyview", START), ("Board.skyview", BOARD)]), Ids::Seeded(5));
    world.logs.echo = false;
    let mut companies = Vec::new();
    for who in ["anna", "bruno"] {
        world.session(who, None);
        let made = world.call("open_company", who, vec![Value::text(who)], None);
        let Outcome::Done(company) = made else { panic!("{made:?}") };
        assert!(world.go(who, "Board", Vec::new(), false, Some(company.clone())).expect("the screen"));
        companies.push(company);
    }
    let carla = world.session("carla", None);
    assert!(world.call("invite", "anna", vec![carla], None).ok());
    assert!(world.go("carla", "Board", Vec::new(), false, Some(companies[0].clone())).expect("the screen"));
    world.set_local("anna", "typing", Value::text("typed by anna"));
    world.set_local("anna", "room", Value::text("said by anna"));
    let mut seen = |who: &str| world.snapshot(who, true).expect("a snapshot").show();
    let (colleague, stranger) = (seen("carla"), seen("bruno"));
    assert!(colleague.contains("typed by anna") && colleague.contains("said by anna"), "{colleague}");
    assert!(!stranger.contains("by anna"), "{stranger}");
    assert!(colleague.contains("count: 2") && stranger.contains("count: 1"), "{colleague}\n{stranger}");
}

const NOTEBOOK: &str = "record Team {
  id: Id
  name: Text
}
record Member {
  id: Id
  person: Id
  team: Id
}
record Note {
  author: Id
  personal text of author: Text
}
record Page {
  id: Id
  team: Id
  owner: Id
  personal kept of owner: List[Note]
  shown: List[Note]
}
shared teams: List[Team] = []
shared members: List[Member] = []
shared pages: List[Page] = []
relation people of Team in members by team
export effect join(team: Id, person: Id) {
  allow anyone
  let id = Id.new()
  members[id] <- Member { id: id, person: person, team: team }
}
export effect write(team: Id, owner: Id, kept: Text, shown: Text) {
  allow anyone
  let id = Id.new()
  let theirs = [Note { author: caller, text: kept }]
  pages[id] <- Page { id: id, team: team, owner: owner, kept: theirs, shown: [Note { author: caller, text: shown }] }
}
view PageView(Page) {
  allow anyone
  id
  kept
  shown to team.people
}
export flow all(pages) as PageView limit 5
";

const BOOK: &str = "<skelpy setup screen home>
  import app { all }
</skelpy>

<template>
  <main>
    <p s-for=\"page in all key page.id\"><b s-if=\"page.shown is some(notes)\">{notes.length()}</b>{page.kept.length()}</p>
  </main>
</template>
";

#[test]
fn a_window_that_receives_a_person_s_value_receives_nothing_of_another_s_within_it() {
    let mut world = World::new(with_screens(NOTEBOOK, &[("Book.skyview", BOOK)]), Ids::Seeded(5));
    world.logs.echo = false;
    let team = person("team");
    let ids: Vec<Value> = ["anna", "bruno", "carla"].iter().map(|who| world.session(who, None)).collect();
    // Anna writes into a page of bruno's, which the people of the team are shown a part of: bruno and she herself.
    for who in &ids[..2] {
        assert!(world.call("join", "carla", vec![team.clone(), who.clone()], None).ok());
    }
    let given = vec![team, ids[1].clone(), Value::text("kept for bruno"), Value::text("shown to the team")];
    assert!(world.call("write", "anna", given, None).ok());
    let mut seen = |who: &str| world.snapshot(who, true).expect("a snapshot").show();
    let (writer, owner, stranger) = (seen("anna"), seen("bruno"), seen("carla"));
    assert!(writer.contains("shown to the team") && !writer.contains("kept for bruno"), "{writer}");
    assert!(owner.contains("author") && !owner.contains("shown to the team"), "{owner}");
    assert!(!owner.contains("kept for bruno") && !stranger.contains("author"), "{owner}\n{stranger}");
}

#[test]
fn a_person_s_value_within_another_s_is_sealed_in_the_log_with_the_key_of_each() {
    let of = |who: &str, value: Value| {
        Value::Personal(Arc::new(Personal { subject: person(who), value, until: None, readers: Vec::new() }))
    };
    let holds = |first: Value| of("bruno", Value::List(vec![first, Value::text("by bruno")].into()));
    let value = holds(of("anna", Value::text("by anna")));
    let mut keys = Keys::new();
    let kept = lock_value(&value, &mut keys, 1);
    assert_eq!(open_value(&kept, &keys, 1).expect("it opens"), value);
    keys.drop_people(&[person("anna").key()]);
    assert_eq!(open_value(&kept, &keys, 1).expect("it opens"), holds(Value::Forgotten));
    keys.drop_people(&[person("bruno").key()]);
    assert_eq!(open_value(&kept, &keys, 1).expect("it opens"), Value::Forgotten);
}

const IMPORT: &str = "record Person {
  id: Id
  personal name of id: Text
}
record Line {
  text: Text
  who: Id
}
shared people: List[Person] = []
shared n = 0

effect file(who: Id, name: Text) {
  allow anyone
  people[who] <- Person { id: who, name: name }
}

effect by_other_name(who: Id, full: Text) -> Text {
  allow anyone
  file(who, full)
  \"kept {full}\"
}

effect import_people(lines: List[Line]) locks people {
  allow anyone
  people <- lines.map(|l| Person { id: l.who, name: l.text })
}

effect written_and_dropped(who: Id, name: Text) {
  allow anyone
  people[who] <- Person { id: who, name: name }
  n <- n + 1
  drop people[who]
}

effect plain(what: Text) {
  allow anyone
  n <- n + 1
}

effect let_go(who: Id) {
  allow anyone
  forget who
}
";

#[test]
fn what_a_call_was_given_is_kept_as_the_people_s_it_wrote_of_and_goes_with_any_of_them() {
    let mut world = world(IMPORT);
    let lines = Value::List(vec![line("anna", "Annabella"), line("bruno", "Brunello")].into());
    assert!(world.call("import_people", "carla", vec![lines], None).ok());
    assert_eq!((saying(&world, "Annabella"), saying(&world, "Brunello")), (1, 1));
    assert!(world.call("let_go", "carla", vec![person("bruno")], None).ok());
    let import = event_value(&world.log()[0]);
    // The argument was both people's, so it is gone; what was written of the other stays theirs.
    assert_eq!(import.field("args").map(Value::show), Some("[forgotten]".into()));
    assert_eq!((saying(&world, "Annabella"), saying(&world, "Brunello")), (1, 0));
    assert!(world.call("let_go", "carla", vec![person("anna")], None).ok());
    assert_eq!(saying(&world, "Annabella"), 0);
}

#[test]
fn a_call_that_files_a_value_through_another_effect_or_drops_it_again_leaves_none_of_it() {
    for effect in ["by_other_name", "written_and_dropped"] {
        let mut world = world(IMPORT);
        assert!(world.call(effect, "carla", vec![person("anna"), Value::text("Annabella")], None).ok());
        assert!(world.call("let_go", "carla", vec![person("anna")], None).ok());
        assert_eq!(saying(&world, "Annabella"), 0, "{effect}");
    }
    let mut world = world(IMPORT);
    assert!(world.call("plain", "carla", vec![Value::text("a word")], None).ok());
    assert_eq!(world.log()[0].args.items().get(0), Some(&Value::text("a word")), "a call of no one's keeps it plain");
}

#[test]
fn a_call_sent_again_after_a_restart_is_answered_and_says_nothing_of_a_person_forgotten() {
    let base = folder("again");
    let path = base.join("app.log");
    let prog = compiled(IMPORT);
    let open = || {
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
        world.logs.echo = false;
        world.session("carla", Some(person("carla")));
        world
    };
    let args = || vec![person("anna"), Value::text("Annabella")];
    let send = |world: &mut World| world.window_call("by_other_name", "carla", args(), Some("c1")).0;
    let mut world = open();
    assert_eq!(send(&mut world), Outcome::Done(Value::text("kept Annabella")));
    drop(world);
    assert!(!on_disk(&path, "Annabella"), "it is sealed");
    let mut world = open();
    let before = world.seq();
    assert_eq!(send(&mut world), Outcome::Done(Value::text("kept Annabella")));
    assert_eq!(world.seq(), before, "it does not run again");
    assert!(world.call("let_go", "carla", vec![person("anna")], None).ok());
    assert_eq!(send(&mut world), Outcome::Done(Value::Forgotten));
    drop(world);
    let _ = std::fs::remove_dir_all(base);
}

const LOGBOOK: &str = "record Entry {
  id: Id
  keeper: Id
  personal text of keeper: Text
}

shared entries = []

effect enter(personal text of caller: Text) {
  allow anyone
  let id = Id.new()
  entries[id] <- Entry { id: id, keeper: caller, text: text }
}

effect forget_me() {
  allow anyone
  forget caller
}
";

// A person is cleared from each row that holds a value of theirs and from each event that wrote one, and nobody else
// is: whether their rows are a good part of a list, which is then read whole, or a few of it, which are found one
// after another, and whether their places are a good part of those in the log or a few. A row of theirs that is the
// only one, and one among hundreds of another's, are cleared alike, and the world that opens the log again holds what
// the one that forgot does.
#[test]
fn a_person_in_many_rows_or_in_a_few_is_cleared_from_each_and_nobody_else_is() {
    for (theirs, others) in [(60usize, 60usize), (3, 400), (1, 0), (200, 3), (1, 70)] {
        let base = folder(&format!("many-{theirs}-{others}"));
        let path = base.join("app.log");
        let prog = compiled(LOGBOOK);
        // Each is the same person to the world that opens the log again.
        let open = || {
            let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
            world.logs.echo = false;
            world.session("ada", Some(person("ada")));
            world.session("ben", Some(person("ben")));
            world
        };
        let mut world = open();
        for n in 0..theirs.max(others) {
            if n < theirs {
                assert!(world.call("enter", "ada", vec![Value::text(format!("a tide of ada {n}"))], None).ok());
            }
            if n < others {
                assert!(world.call("enter", "ben", vec![Value::text(format!("a tide of ben {n}"))], None).ok());
            }
        }
        assert_eq!((saying(&world, "of ada"), saying(&world, "of ben")), (theirs, others));
        assert!(world.call("forget_me", "ada", Vec::new(), None).ok());
        let held = |world: &World| {
            let entries = world.read("entries").expect("the entries").items();
            let forgotten = entries.iter().filter(|entry| entry.field("text") == Some(&Value::Forgotten)).count();
            let kept = entries
                .iter()
                .filter(|entry| entry.field("text").is_some_and(|text| text.reveal().show().contains("of ben")));
            (entries.len(), forgotten, kept.count(), saying(world, "of ada"), saying(world, "of ben"))
        };
        let expected = (theirs + others, theirs, others, 0, others);
        assert_eq!(held(&world), expected, "{theirs} rows of the person among {others}");
        drop(world);
        assert!(!on_disk(&path, "of ada") && !on_disk(&path, "of ben"), "what is a person's is sealed");
        let mut again = open();
        assert_eq!(held(&again), expected, "{theirs} rows of the person among {others}, read again");
        // The one who is left is forgotten in their turn, where they were the many or the few.
        assert!(again.call("forget_me", "ben", Vec::new(), None).ok());
        assert_eq!(held(&again), (theirs + others, theirs + others, 0, 0, 0));
        drop(again);
        let _ = std::fs::remove_dir_all(base);
    }
}

const KEPT: &str = "record Note {
  id: Id
  personal text of id: Text keep 1.day
}
shared notes: List[Note] = []
effect write(text: Text) {
  allow anyone
  notes[caller] <- Note { id: caller, text: text }
}
effect send(personal text of caller: Text) {
  allow anyone
  after 0.ms file(caller, text)
}
effect file(who: Id, personal text of who: Text) {
  allow caller == clock
  notes[who] <- Note { id: who, text: text }
}
";

#[test]
fn what_a_call_or_a_message_carries_of_a_value_kept_for_a_time_is_kept_no_longer() {
    let base = folder("kept");
    let path = base.join("app.log");
    let prog = compiled(KEPT);
    let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
    world.logs.echo = false;
    assert!(world.call("write", "anna", vec![Value::text("Annabella")], None).ok());
    assert!(world.call("send", "bruno", vec![Value::text("Brunello")], None).ok());
    world.advance(1).expect("the clock moves");
    world.advance(3 * DAY).expect("the clock moves");
    let anna = world.log()[0].caller.key();
    // Nor does the server that runs hold them any longer: its events are those that one that opens the log reads.
    let held = |world: &World| world.log().iter().map(event_value).collect::<Vec<Value>>();
    let running = held(&world);
    assert!(!format!("{running:?}").contains("Annabella") && !format!("{running:?}").contains("Brunello"));
    drop(world);
    assert_eq!(running, held(&World::open(&prog, &path, Ids::Seeded(5)).expect("opened")));
    let keys = skelpy_runtime::log::keyfile::KeyFile::open(&path.join("keys")).expect("the keys");
    // What is left is the key of what the caller of `send` was given, which no field it writes keeps for a time.
    let left = keys.keys().subjects();
    assert!(left.iter().all(|subject| !subject.contains('@') && **subject != *anna), "{left:?}");
    World::reading(&prog, &path).expect("the log reads");
    let _ = std::fs::remove_dir_all(base);
}

const MESSAGES: &str = "shared n = 0
shared ran = 0
shared said = \"\"
effect ship(id: Int) {
  allow anyone
  ran <- ran + 1
}
effect order(id: Int, note: Text) {
  allow anyone
  n <- n + 1
  said <- note
  after 0.ms ship(id) key id else lost(id)
}
effect lost(id: Int) {
  allow caller == clock
  n <- n - 1
}
effect later(id: Int) {
  allow anyone
  after 1.day ship(id)
}
effect many(ids: List[Int]) {
  allow anyone
  after 0.ms spread(0)
}
effect spread(at: Int) {
  allow caller == clock
  n <- n + 1
  if at < 150 {
    after 1.ms spread(at + 1)
    after 1.day ship(at)
  }
}
";

#[test]
fn a_call_that_names_a_message_sent_before_writes_unless_it_is_the_call_that_sent_it() {
    let base = folder("named");
    let path = base.join("app.log");
    let prog = compiled(MESSAGES);
    let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
    world.logs.echo = false;
    let ship = |world: &mut World, note: &str| {
        assert!(world.call("order", "anna", vec![Value::Int(7), Value::text(note)], None).ok());
        (world.read("n").cloned(), world.read("said").cloned(), world.read("ran").cloned())
    };
    let is = |n: i64, said: &str| (Some(Value::Int(n)), Some(Value::text(said)), Some(Value::Int(1)));
    assert_eq!(ship(&mut world, "one"), is(1, "one"));
    assert_eq!(ship(&mut world, "one"), is(1, "one"), "the same call made again is the one it was");
    assert_eq!(ship(&mut world, "two"), is(2, "two"), "another writes, and the message is not sent again");
    assert_eq!(ship(&mut world, "two"), is(2, "two"));
    drop(world);
    let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
    world.logs.echo = false;
    assert_eq!(ship(&mut world, "two"), is(2, "two"), "a restart knows it");
    assert_eq!(ship(&mut world, "one"), is(3, "one"), "what it wrote first is written again");
    drop(world);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn the_jobs_the_clock_sends_are_not_counted_against_a_caller() {
    let mut world = world(MESSAGES);
    assert!(world.call("many", "anna", vec![Value::List(Vec::new().into())], None).ok());
    world.advance(1000).expect("the clock moves");
    assert_eq!(world.read("n"), Some(&Value::Int(151)));
    assert_eq!(world.jobs_waiting(), 150);
}

#[test]
fn a_job_is_done_by_its_own_event_and_not_by_a_call_of_the_same_effect_made_by_hand() {
    let base = folder("job");
    let path = base.join("app.log");
    let prog = compiled(MESSAGES);
    let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
    world.logs.echo = false;
    for _ in 0..2 {
        assert!(world.call("later", "anna", vec![Value::Int(7)], None).ok());
    }
    drop(world);
    // Due while nothing ran, and called by hand before the clock is: neither job is taken for done.
    let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
    world.logs.echo = false;
    world.advance(DAY - 5000).expect("the clock moves");
    for _ in 0..9 {
        assert!(world.call("ship", "bruno", vec![Value::Int(7)], None).ok());
    }
    drop(world);
    let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
    world.logs.echo = false;
    assert_eq!(world.jobs_waiting(), 2);
    world.advance(DAY).expect("the clock moves");
    assert_eq!((world.read("ran"), world.jobs_waiting()), (Some(&Value::Int(11)), 0));
    drop(world);
    let world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
    assert_eq!(world.jobs_waiting(), 0, "each is done after a restart too");
    drop(world);
    let _ = std::fs::remove_dir_all(base);
}

const ASKING: &str = "purpose care \"Care\"
record Person {
  id: Id
  personal bio of id: Text for care
}
shared people: List[Person] = []
shared last = \"\"
secret crm = http(\"http://127.0.0.1:9\", env(\"PATH\")) forget \"/people/{id}\"
effect ask(crm: secret, personal bio of caller: Text) for care {
  allow anyone
  let said = crm.post(\"/slow\", bio) for care
  people[caller] <- Person { id: caller, bio: bio }
}
effect kick(id: Int) {
  allow anyone
  after 0.ms job(id)
}
effect halt(id: Int) {
  allow anyone
  stop job(id)
}
effect job(crm: secret, id: Int) {
  allow caller == clock
  let said = crm.get(\"/job\")
  last <- said
}
effect leave() {
  allow anyone
  forget caller
}
";

#[test]
fn a_forget_ends_the_calls_of_the_person_that_wait_and_a_service_deletes_them_after_what_was_on_its_way() {
    let mut world = world(ASKING);
    world.ask_off_world();
    let anna = world.session("anna", None);
    let (first, _) = world.window_call("ask", "anna", vec![Value::text("Annabella")], Some("c1"));
    assert!(matches!(first, Outcome::Waiting), "{first:?}");
    let asks = world.take_asks();
    assert!(world.call("leave", "anna", Vec::new(), None).ok());
    let woken = world.take_woken();
    assert!(woken.iter().any(|one| one.id == "c1" && !one.outcome.ok()), "the call ended: {woken:?}");
    assert!(world.take_asks().is_empty(), "the service is not asked to delete them while the post is on its way");
    world.answered(asks[0].0, Ok(Answer::Text("fine".into())));
    assert!(world.read("people").is_some_and(|people| people.items().is_empty()), "the answer brings no one back");
    let deletes = world.take_asks();
    assert!(matches!(deletes.as_slice(), [(_, Ask::Delete { .. })]), "it is asked once the post arrived");
    assert_eq!(saying(&world, "Annabella"), 0);
    let _ = anna;
}

#[test]
fn a_job_stopped_while_it_waits_for_a_service_does_not_go_on_with_its_answer() {
    let mut world = world(ASKING);
    world.ask_off_world();
    assert!(world.call("kick", "anna", vec![Value::Int(1)], None).ok());
    world.advance(1).expect("the clock moves");
    let asks = world.take_asks();
    assert_eq!(asks.len(), 1);
    assert!(world.call("halt", "anna", vec![Value::Int(1)], None).ok());
    assert_eq!(world.jobs_waiting(), 0);
    world.answered(asks[0].0, Ok(Answer::Text("late".into())));
    assert_eq!(world.read("last"), Some(&Value::text("")));
}

const RELEASED: &str = "record Person {
  id: Id
  personal salary of id: Int
}
shared people: List[Person] = []
shared total = 0
shared other = 0
effect join(salary: Int) {
  allow anyone
  people[caller] <- Person { id: caller, salary: salary }
}
effect publish() locks people {
  allow anyone
  total <- declassify(people.sum(|p| p.salary))
}
effect publish_most() locks people {
  allow anyone
  other <- declassify(people.filter(|p| p.salary < 900).sum(|p| p.salary))
}
effect publish_count() locks people {
  allow anyone
  other <- declassify(people.count(|p| p.salary > 0))
}
";

fn joined(salaries: &[i64]) -> World {
    let mut world = world(RELEASED);
    for (at, salary) in salaries.iter().enumerate() {
        assert!(world.call("join", &format!("p{at}"), vec![Value::Int(*salary)], None).ok());
    }
    world
}

#[test]
fn a_release_is_held_to_every_release_of_its_collection_whatever_it_adds_up() {
    let too_few = Outcome::Failed("too_few".into());
    let mut world = joined(&[900, 850, 800, 820, 810, 805, 840]);
    assert!(world.call("publish", "carla", Vec::new(), None).ok());
    // A minute on the wall, with no event since.
    world.advance(62_000).expect("the clock moves");
    assert_eq!(world.call("publish_most", "carla", Vec::new(), None), too_few, "it differs by one person");
    // The same rows added up otherwise differ by none.
    let counted = world.call("publish_count", "carla", Vec::new(), None);
    assert!(counted.ok(), "{counted:?}");
}

#[test]
fn a_total_that_one_row_makes_most_of_is_not_released() {
    let mut world = joined(&[48231, 1, 2, 3, 4, 5]);
    assert_eq!(world.call("publish", "carla", Vec::new(), None), Outcome::Failed("too_few".into()));
}

// The case of the conformance suite that holds a log the build 0.6.0 wrote.
fn old_log() -> (Arc<Program>, PathBuf) {
    let case = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases/flows/logs/plain");
    let text = std::fs::read_to_string(case.join("app.sky")).expect("the program");
    (compiled(&text), case.join("app.sky.log"))
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("a folder").flatten() {
        let into = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &into);
        } else {
            std::fs::copy(entry.path(), &into).expect("a copy");
        }
    }
}

#[test]
fn a_log_of_an_earlier_build_is_written_again_once_whatever_step_a_stop_cut() {
    let (prog, old) = old_log();
    let base = folder("upgrade");
    let open = |path: &Path| -> Result<World, Vec<String>> {
        let mut world = World::open(&prog, path, Ids::Seeded(5))?;
        world.logs.echo = false;
        Ok(world)
    };
    let whole = base.join("whole.log");
    copy_tree(&old, &whole);
    refuse(None);
    let world = open(&whole).expect("it opens");
    let (shared, jobs) = (world.read("people").cloned(), world.jobs_waiting());
    assert!(world.logs.lines.iter().any(|said| said.contains("7 events an earlier version wrote")));
    drop(world);
    let all = steps();
    assert!(all > 0);
    for step in 1..=all {
        for refusal in [Refusal::From(step), Refusal::Only(step)] {
            let at = base.join(format!("{refusal:?}.log"));
            copy_tree(&old, &at);
            refuse(Some(refusal));
            let _ = open(&at);
            refuse(None);
            let mut world = open(&at).unwrap_or_else(|why| panic!("{refusal:?} of {all}: {why:?}"));
            assert_eq!((world.read("people").cloned(), world.jobs_waiting()), (shared.clone(), jobs), "{refusal:?}");
            for text in ["Annabellissima", "Brunissimus", "Carlissimus", "Dorissima"] {
                assert!(!on_disk(&at, text), "{refusal:?}: {text} is there as it was");
            }
            assert!(world.call("plain", "anna", vec![Value::text("on")], None).ok());
            drop(world);
            let again = open(&at).expect("it opens again");
            assert!(!again.logs.lines.iter().any(|said| said.contains("sealed now")), "it is written again once");
            drop(again);
            std::fs::remove_dir_all(&at).expect("a removal");
        }
    }
    let _ = std::fs::remove_dir_all(base);
}
