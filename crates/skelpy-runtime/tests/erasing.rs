//! A person deleted where their data was sent (docs/reference.md, "Models and services"): a forget asks each service that
//! says how to delete them, and they are forgotten once each has said it did. What waits to be asked is in the log, and
//! is asked again by the server that opens it next, also one a build named as a write to a database.

use skelpy_core::check::program::Program;
use skelpy_core::log::event::{Crossing, crossing_of, crossing_value};
use skelpy_core::log::rename::rename_sent;
use skelpy_core::value::Value;
use skelpy_runtime::outside::{Answer, Ask, Fault, Written};
use skelpy_runtime::world::{Ids, World};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const START: i64 = 1_766_488_320_000;

// The wall clock of this test's thread.
thread_local! {
    static WALL: Cell<i64> = const { Cell::new(START) };
}

fn wall() -> i64 {
    WALL.get()
}

// Nothing listens at the address: the tests answer each ask themselves.
fn program(service: &str) -> Arc<Program> {
    let text = format!(
        r#"purpose support "Answering a person's questions"
{service}
record Note {{
  id: Id
  personal body of id: Text for support
}}
shared notes: List[Note] = []
effect write(personal body of caller: Text) for support {{
  allow anyone
  notes[caller] <- Note {{ id: caller, body: body }}
}}
effect pass(SERVICE: secret) for support {{
  allow anyone
  if notes[caller] is some(note) {{ let said = SERVICE.post("/notes", note.body) for support }}
}}
"#
    );
    let name = service.split(' ').nth(1).expect("a name");
    let source = skelpy_core::syntax::lexer::read_source(&text.replace("SERVICE", name));
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0;
    Arc::new(prog.unwrap_or_else(|why| panic!("it compiles: {why:?}")))
}

const MAIL: &str = r#"secret mail = http("http://127.0.0.1:9", env("PATH")) forget "/people/{id}""#;
const POST: &str = r#"secret post = http("http://127.0.0.1:9", env("PATH")) forget "/people/{id}" was mail"#;

// A folder of a test, gone when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(what: &str) -> Folder {
        let base = std::env::temp_dir().join(format!("skelpy-erasing-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("a folder");
        Folder(base)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn served(prog: &Arc<Program>, log: &Path) -> World {
    let mut world = World::open(prog, log, Ids::Seeded(4)).unwrap_or_else(|why| panic!("{why:?}"));
    world.logs.echo = false;
    world.ask_off_world();
    world.start_clock(wall);
    world
}

// The clock moved on, and what is due run: the tickets and the paths of the deletes it asks, which are all it asks.
fn deletes(world: &mut World, ms: i64) -> Vec<(u64, String)> {
    WALL.set(WALL.get() + ms);
    world.tick().expect("the clock moves");
    let path = |(ticket, ask)| match ask {
        Ask::Delete { path, .. } => (ticket, path),
        _ => panic!("a delete of a service"),
    };
    world.take_asks().into_iter().map(path).collect()
}

fn forget(world: &mut World, who: &Value) {
    let outcome = world.operator_call("forget", vec![who.clone()], None, None, None);
    assert!(outcome.ok(), "{outcome:?}");
}

#[test]
fn a_person_is_forgotten_once_the_service_says_it_deleted_them_whatever_opens_the_log_meanwhile() {
    let folder = Folder::new("asked");
    let (prog, log) = (program(MAIL), folder.0.join("app.log"));
    let mut world = served(&prog, &log);
    let anna = world.session("anna", None);
    assert!(world.call("write", "anna", vec![Value::text("mine")], None).ok());
    assert!(world.holds_data_of(&anna));

    forget(&mut world, &anna);
    let path = format!("/people/{}", anna.key());
    let (ticket, asked) = deletes(&mut world, 0).pop().expect("it is asked at once");
    assert_eq!(asked, path);
    assert_eq!((world.forgotten(&anna), world.erasing(&anna)), (false, vec!["mail".to_string()]));
    assert!(!world.holds_data_of(&anna));
    world.answered(ticket, Ok(Answer::Written(Err(Fault::for_now("the service answered 503")))));
    assert!(!world.forgotten(&anna));
    // Its log opened again, from its last event and from its checkpoint.
    for closes in [false, true, true] {
        if closes {
            world.close_log();
        }
        drop(world);
        world = served(&prog, &log);
        assert_eq!((world.forgotten(&anna), world.erasing(&anna)), (false, vec!["mail".to_string()]), "{closes}");
        let asked = deletes(&mut world, 10_000);
        assert_eq!(
            asked.iter().map(|(_, asked)| asked).collect::<Vec<_>>(),
            [&path],
            "{closes}: {:?}",
            world.logs.lines
        );
    }
    // Under the name the service has now.
    world.close_log();
    drop(world);
    let mut world = served(&program(POST), &log);
    assert_eq!(world.erasing(&anna), ["post"]);
    let (ticket, asked) = deletes(&mut world, 10_000).pop().expect("it is asked");
    assert_eq!(asked, path);
    world.answered(ticket, Ok(Answer::Written(Ok(Written::Done))));
    assert_eq!((world.forgotten(&anna), world.erasing(&anna)), (true, Vec::new()));
    let said = format!("post deleted {}, who is forgotten", anna.short().expect("an Id"));
    assert_eq!(world.logs.lines.last(), Some(&said));
}

#[test]
fn a_forget_of_someone_the_log_holds_nothing_of_asks_the_services_and_one_asked_twice_is_named_once() {
    let folder = Folder::new("nothing");
    let mut world = served(&program(MAIL), &folder.0.join("app.log"));
    let who = Value::id_of_hex("00112233445566778899aabbccddeeff").expect("an Id");
    assert!(!world.holds_data_of(&who));
    forget(&mut world, &who);
    forget(&mut world, &who);
    assert_eq!(world.erasing(&who), ["mail"]);
    for (ticket, _) in deletes(&mut world, 0) {
        world.answered(ticket, Ok(Answer::Written(Ok(Written::Done))));
    }
    for (ticket, _) in deletes(&mut world, 10_000) {
        world.answered(ticket, Ok(Answer::Written(Ok(Written::Done))));
    }
    assert!(world.forgotten(&who), "{:?}", world.logs.lines);
}

// The build before named every ask it read back from a checkpoint a write, `mail.exec`, which no connection took, so the
// person was never deleted there. The key says what it is.
#[test]
fn an_ask_to_delete_a_person_that_a_log_calls_a_write_is_read_as_what_it_is() {
    let prog = program(MAIL);
    let key = "mail.forget|00112233445566778899aabbccddeeff:1:2";
    assert_eq!(rename_sent(&prog.renames, "mail", key), "mail.forget");
    assert_eq!(rename_sent(&prog.renames, "ledger", "ledger.exec|a.forget|b"), "ledger.exec");
    assert_eq!(rename_sent(&prog.renames, "ledger", ""), "ledger.exec");
    let named = |name: &str| {
        let said = [("name", name), ("key", key), ("kind", "exec"), ("db", "mail"), ("sql", "/people/00")];
        let said = skelpy_core::log::event::record(said.map(|(field, text)| (field, Value::text(text))).to_vec());
        crossing_of(&crossing_value(&crossing_of(&said)))
    };
    assert_eq!(named("mail.forget").erases(), Some("mail"));
    assert_eq!(Crossing::erases(&named("mail.exec")), None);
}
