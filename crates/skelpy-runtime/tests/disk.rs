//! A world on its store does what a world in memory does, and its store holds it: each program of the record of what
//! the first build does (conformance/spec/world.jsonl) replayed on a world opened on a store, held to the record as the
//! world in memory is, and then opened again from the store, which gives the world that the one in memory gives when
//! it starts again from its log: the same state, the same events, the same messages and jobs that wait, and the same
//! people forgotten; and looked at, as `check --log` reads it, the same.

mod common;

use skelpy_core::check::program::Program;
use skelpy_core::log::event::event_value;
use skelpy_core::value::Value;
use skelpy_runtime::disk::{Refusal, refuse, steps};
use skelpy_runtime::world::{Ids, World};

// What a world is, as a start again from its log reads it: each shared value, each event, what waits, and who was
// forgotten. The time a clock moved to with no event after it is not in the log, and neither is an identity handed to
// a window and to nothing else, which the server keeps with the window's account: they are not compared.
fn summary(prog: &Program, world: &World) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in prog.shared.keys() {
        out.push((format!("shared {name}"), world.read(name).map_or_else(|| "missing".into(), Value::show)));
    }
    for event in world.history().expect("the history reads") {
        out.push((format!("event {}", event.seq), event_value(&event).show()));
    }
    let root = world.root();
    out.push(("seq".into(), root.seq.to_string()));
    out.push(("forgotten".into(), root.forgotten.names().join(",")));
    out.push(("waiting".into(), world.waiting().iter().map(Value::show).collect::<Vec<_>>().join(";")));
    out
}

#[test]
fn a_world_on_its_store_is_the_world_in_memory_and_opens_again_as_it_was() {
    let base = std::env::temp_dir().join(format!("skelpy-disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder for the stores");
    let mut wrong: Vec<String> = Vec::new();
    let programs = common::recorded();
    for (at, recorded) in programs.iter().enumerate() {
        let path = base.join(format!("{at}.log"));
        let mut world = World::open(&recorded.prog, &path, Ids::Seeded(recorded.seed))
            .unwrap_or_else(|why| panic!("{}: the store is made: {why:?}", recorded.file));
        world.logs.echo = false;
        world.dev.causes = recorded.seed % 2 == 1;
        // A checkpoint as often as the bytes let it, so opening again reads one.
        world.checkpoint_every(1);
        if let Some(why) = common::replay(&mut world, recorded) {
            wrong.push(format!("on its store: {why}"));
            continue;
        }
        // A log has one writer: the world lets go of it before it is opened again.
        let restarted = world.restarted();
        drop(world);
        let again = match World::open(&recorded.prog, &path, Ids::Seeded(recorded.seed)) {
            Ok(again) => again,
            Err(why) => {
                wrong.push(format!("{}: the store does not open again: {why:?}", recorded.file));
                continue;
            }
        };
        // What only looks at the store, as `check --log` does, reads it the same.
        match World::reading(&recorded.prog, &path) {
            Ok(looked) if summary(&recorded.prog, &looked) == summary(&recorded.prog, &again) => {}
            Ok(_) => wrong.push(format!("{}: looked at, the store reads otherwise than opened", recorded.file)),
            Err(why) => wrong.push(format!("{}: looked at, the store does not read: {why:?}", recorded.file)),
        }
        let (want, got) = (summary(&recorded.prog, &restarted), summary(&recorded.prog, &again));
        if want != got {
            let first = want.iter().zip(&got).find(|(a, b)| a != b);
            wrong.push(format!(
                "{}: opened again, it differs from the world started again in memory: {first:?} ({} and {} parts)",
                recorded.file,
                want.len(),
                got.len()
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(
        wrong.is_empty(),
        "{} programs differ:\n{}",
        wrong.len(),
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}

const NOTES: &str = "record Note {\n  id: Id\n  personal body of id: Text\n}\n\nshared notes: List[Note] = []\n\neffect keep(personal body of caller: Text) {\n  allow anyone\n  notes[caller] <- Note { id: caller, body: body }\n}\n\neffect forget_me() {\n  allow anyone\n  forget caller\n}\n";

fn notes() -> std::sync::Arc<Program> {
    compiled(NOTES, &std::env::temp_dir())
}

// A program, its views read from a folder.
fn compiled(text: &str, dir: &std::path::Path) -> std::sync::Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(dir);
    std::sync::Arc::new(
        skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"),
    )
}

// The key of a subject in the file of a store, as its bytes, and the event it says.
fn key_of(path: &std::path::Path, subject: &str) -> Option<([u8; 32], i64)> {
    let keys = skelpy_runtime::log::keyfile::KeyFile::open(&path.join("keys")).expect("the keys");
    let hex = keys.keys().get(subject)?;
    let mut bytes = [0u8; 32];
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * at..2 * at + 2], 16).expect("hex");
    }
    Some((bytes, keys.keys().from(subject)))
}

// A key put in the file of a store, as a stop, or a copy of the file put back, leaves it there.
fn put_key(path: &std::path::Path, subject: &str, key: &[u8; 32], from: i64) {
    let mut keys = skelpy_runtime::log::keyfile::KeyFile::open(&path.join("keys")).expect("the keys");
    keys.insert(subject, key, from).expect("put back");
    keys.sync().expect("on disk");
}

// The subjects of the keys a store holds.
fn subjects(path: &std::path::Path) -> Vec<String> {
    let keys = skelpy_runtime::log::keyfile::KeyFile::open(&path.join("keys")).expect("the keys");
    let mut out: Vec<String> = keys.keys().subjects().into_iter().map(str::to_string).collect();
    out.sort();
    out
}

#[test]
fn a_person_s_value_is_sealed_in_the_store_and_a_forget_deletes_their_key_and_clears_their_events() {
    let base = std::env::temp_dir().join(format!("skelpy-forget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    let anna = world.session("anna", None);
    world.session("bruno", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    assert!(world.call("keep", "bruno", vec![Value::text("bruno's note")], None).ok());
    // Each person has a key, and no frame holds their text as it is.
    assert_eq!(subjects(&path).len(), 2);
    let (hers, made) = key_of(&path, &anna.key()).expect("anna's key");
    let segments = std::fs::read_dir(path.join("segments")).expect("segments");
    let bytes: Vec<u8> = segments.flatten().flat_map(|entry| std::fs::read(entry.path()).expect("a segment")).collect();
    assert!(!bytes.windows(11).any(|window| window == b"anna's note"), "a person's value is sealed");
    assert!(world.call("forget_me", "anna", Vec::new(), None).ok());
    assert_eq!(subjects(&path), vec![world.session("bruno", None).key()], "anna's key is deleted, bruno's kept");
    // A log has one writer: the world lets go of it before it is opened again, and no other process opens it meanwhile.
    let restarted = world.restarted();
    let held = World::open(&prog, &path, Ids::Seeded(7)).err().unwrap_or_default();
    assert_eq!(held, vec![format!("{} is open in process {}", path.display(), std::process::id())]);
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    assert_eq!(summary(&prog, &again), summary(&prog, &restarted));
    assert!(again.root().forgotten.contains(&anna.key()), "the root says anna was forgotten");
    // A stop between the log and the keys: the forget is in the log, and her key is not yet deleted. Opening deletes
    // it before anything is opened with it, as the event of the forget says whose it is and nothing else does: the
    // key as it was, one the event of the forget itself would have made, and one that does not say when it was made,
    // as a build before format 6 left it. What was sealed with it reads to nobody, opened or only looked at.
    let forgot = again.log().last().map_or(0, |event| event.seq);
    drop(again);
    let reads = |world: &World| format!("{:?}", world.history().expect("the history reads")).contains("anna's note");
    // A build before this one kept the forgets it had begun in a file of their own, which nothing reads any more.
    std::fs::write(path.join("forgets"), b"SKF1").expect("a file an earlier build left");
    for from in [made, forgot, 0] {
        put_key(&path, &anna.key(), &hers, from);
        assert!(!reads(&World::reading(&prog, &path).expect("it reads")), "looked at, her key left there: {from}");
        let opened = World::open(&prog, &path, Ids::Seeded(7)).expect("opens");
        assert!(!reads(&opened), "a forget the log holds is done when it opens: {from}");
        assert!(!subjects(&path).contains(&anna.key()), "and its keys are deleted: {from}");
    }
    assert!(!path.join("forgets").exists(), "a forget writes its event and deletes its keys, and no file beside");
    // A folder of that name is the log of a node named so, and stays.
    std::fs::create_dir(path.join("forgets")).expect("a folder");
    std::fs::write(path.join("forgets").join("root"), b"a node's").expect("a file");
    drop(World::open(&prog, &path, Ids::Seeded(7)).expect("opens"));
    assert_eq!(std::fs::read(path.join("forgets").join("root")).ok().as_deref(), Some(&b"a node's"[..]));
    std::fs::remove_dir_all(path.join("forgets")).expect("taken away");
    // She comes back, and is given a key of the event she comes back in: opening the log again leaves it be, with
    // the key from before her forget put back beside it or not.
    let mut again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens");
    again.logs.echo = false;
    assert!(again.call("keep", "anna", vec![Value::text("anna, back")], Some(anna.clone())).ok());
    drop(again);
    let (back, since) = key_of(&path, &anna.key()).expect("her key since she came back");
    assert!(since > forgot && back != hers, "a key of her own, made after her forget");
    // The log opened again finds her in its events, after her forget: her key is as it was written, whatever is
    // committed next.
    let mut again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens");
    again.logs.echo = false;
    assert!(again.call("keep", "bruno", vec![Value::text("bruno's next note")], None).ok());
    drop(again);
    let again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens");
    let history = format!("{:?}", again.history().expect("the history reads"));
    assert!(history.contains("anna, back") && !history.contains("anna's note"), "{history}");
    assert_eq!(key_of(&path, &anna.key()), Some((back, since)), "the key of one who came back stays");
    let _ = std::fs::remove_dir_all(&base);
}

// A forget is an event of the log, and the root names the people forgotten when it is next written: as the first
// checkpoint after it is there, and when the log is opened, whichever comes first. Until then the events after the
// root say them, which is what opening the log reads.
#[test]
fn the_root_names_whom_the_log_forgot_once_a_checkpoint_is_there_or_the_log_is_opened() {
    let base = std::env::temp_dir().join(format!("skelpy-root-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = notes();
    let named = |path: &std::path::Path| {
        let root = skelpy_runtime::log::store::read_root(path).expect("the root");
        skelpy_runtime::log::lost::forgot(&root, None, &[]).names()
    };
    let mut world = World::open(&prog, &path, Ids::Seeded(17)).expect("made");
    world.logs.echo = false;
    let anna = world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
    assert!(named(&path).is_empty(), "the forget wrote its event, and no root");
    assert!(world.root().forgotten.contains(&anna.key()), "and the world knows whom it forgot");
    // Opened again, the log says it in its root.
    drop(world);
    let mut world = World::open(&prog, &path, Ids::Seeded(17)).expect("opens");
    world.logs.echo = false;
    assert_eq!(named(&path), [anna.key()]);
    // With the event of her forget, which is what tells a key from before it from one she is given after.
    let root = skelpy_runtime::log::store::read_root(&path).expect("the root");
    let forgot = world.log().last().map_or(0, |event| event.seq);
    let said = Value::List(vec![Value::List(vec![Value::text(anna.key().as_str()), Value::Int(forgot)].into())].into());
    assert_eq!(root.field("forgotten"), Some(&said));
    // And a checkpoint has the root written with whoever was forgotten since.
    world.checkpoint_every(1);
    let bruno = world.session("bruno", None);
    assert!(world.call("keep", "bruno", vec![Value::text("bruno's note")], None).ok());
    assert!(world.call("forget_me", "bruno", Vec::new(), Some(bruno.clone())).ok());
    let mut both = vec![anna.key(), bruno.key()];
    both.sort();
    for n in 0..200 {
        if named(&path).len() == 2 {
            break;
        }
        assert!(world.call("keep", "carla", vec![Value::text(format!("carla {n}").as_str())], None).ok());
    }
    assert_eq!(named(&path), both, "the root written with a checkpoint names them both");
    // Once it names them, the checkpoints after it write no root: it is as it was, of the event it was written at.
    let root_seq =
        |path: &std::path::Path| skelpy_runtime::log::store::read_root(path).expect("the root").field("seq").cloned();
    let checkpoint = |path: &std::path::Path| {
        let peek = skelpy_runtime::log::store::Reading::Peek;
        let (_, opened) = skelpy_runtime::log::store::Store::open(path, peek).expect("it reads");
        opened.checkpoint.map_or(0, |checkpoint| checkpoint.seq)
    };
    let (written, first) = (root_seq(&path), checkpoint(&path));
    let mut landed = 0;
    for n in 0..400 {
        if landed == 2 {
            break;
        }
        let before = checkpoint(&path);
        assert!(world.call("keep", "carla", vec![Value::text(format!("carla again {n}").as_str())], None).ok());
        landed += usize::from(checkpoint(&path) > before);
    }
    assert!(checkpoint(&path) > first && landed == 2, "two checkpoints since");
    assert_eq!(root_seq(&path), written);
    let _ = std::fs::remove_dir_all(&base);
}

// Notes, and one posted by a message that is known by its person: the call that posts hashes what it was given with
// the key of its caller, and then divides by nothing, so it commits nothing.
const POSTED: &str = "record Note {
  id: Id
  personal body of id: Text
}
shared notes: List[Note] = []
shared nothing = 0
shared said = 0
effect keep(personal body of caller: Text) {
  allow anyone
  notes[caller] <- Note { id: caller, body: body }
}
effect post(personal body of caller: Text) {
  allow anyone
  after 0.ms file(caller, body) key caller else nothing
  nothing <- 1 / nothing
}
effect say(personal body of caller: Text) {
  allow anyone
  said <- said + 1
}
effect file(who: Id, personal body of who: Text) {
  allow caller == clock
  notes[who] <- Note { id: who, body: body }
}
effect forget_me() {
  allow anyone
  forget caller
}
";

// A person forgotten has no key. A call of theirs that commits nothing still makes them one, to hash what it was
// given, and the disk holds it from the next commit on. When they come back, that key seals what they give: it is of
// the event they came back in, and not of the call that made it, which was before the log next said whom it had
// forgotten, them among the others. Opening the log deletes the keys made by the event of such a list, as those a
// forget left; it does not take this one for one of them, and what the person gave since reads.
#[test]
fn a_person_forgotten_who_comes_back_keeps_what_they_give_whatever_call_made_their_key() {
    // She comes back with a value the state keeps, or with one that only her call was given, which its event holds.
    for way in ["keep", "say"] {
        let base = std::env::temp_dir().join(format!("skelpy-back-{way}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("a folder");
        let path = base.join("app.sky.log");
        let prog = compiled(POSTED, &std::env::temp_dir());
        let mut world = World::open(&prog, &path, Ids::Seeded(11)).expect("made");
        world.logs.echo = false;
        world.checkpoint_every(1);
        let anna = world.session("anna", None);
        assert!(world.call("keep", "anna", vec![Value::text("a first note")], None).ok());
        assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
        assert!(!subjects(&path).contains(&anna.key()), "her key is deleted");
        // The call that commits nothing, and the commit after it, with which the disk holds the key it made.
        assert!(!world.call("post", "anna", vec![Value::text("never posted")], Some(anna.clone())).ok());
        assert!(world.call("keep", "bruno", vec![Value::text("a note of bruno")], None).ok());
        assert!(subjects(&path).contains(&anna.key()), "the key a call made is on the disk, whatever came of the call");
        let made = world.log().last().map_or(0, |event| event.seq);
        // Another is forgotten, and a checkpoint is written: the log says again whom it has forgotten, anna among
        // them, by an event after the one her key was made for.
        let carla = world.session("carla", None);
        assert!(world.call("keep", "carla", vec![Value::text("a note of carla")], None).ok());
        assert!(world.call("forget_me", "carla", Vec::new(), Some(carla)).ok());
        let checkpoint = |path: &std::path::Path| {
            let peek = skelpy_runtime::log::store::Reading::Peek;
            let (_, opened) = skelpy_runtime::log::store::Store::open(path, peek).expect("it reads");
            opened.checkpoint.map_or(0, |checkpoint| i64::try_from(checkpoint.seq).expect("a number"))
        };
        for n in 0..200 {
            if checkpoint(&path) > made {
                break;
            }
            assert!(world.call("keep", "bruno", vec![Value::text(format!("bruno {n}").as_str())], None).ok());
        }
        assert!(checkpoint(&path) > made, "a checkpoint of an event after the key was made");
        // She comes back, and the log is opened again: what she gave is hers to read.
        assert!(world.call(way, "anna", vec![Value::text("a note since")], Some(anna.clone())).ok());
        let back = world.log().last().map_or(0, |event| event.seq);
        let hers = |world: &World| {
            let history = world.history().expect("the history reads");
            let event = history.iter().find(|event| event.seq == back).expect("the event she came back in");
            event_value(event).show().contains("a note since")
        };
        assert!(hers(&world), "{way}");
        drop(world);
        // The key is the one the call made, for the event it would have been: after her forget, whatever root or
        // checkpoint was written between the two.
        assert_eq!(key_of(&path, &anna.key()).map(|(_, from)| from), Some(made), "{way}: the key the call made");
        assert!(checkpoint(&path) >= made && made < back, "{way}");
        let again = World::open(&prog, &path, Ids::Seeded(11)).expect("opens again");
        assert!(subjects(&path).contains(&anna.key()), "{way}: her key is not taken for one her forget left");
        assert!(hers(&again), "{way}: what she gave since she came back reads after the log is opened again");
        assert!(!again.root().forgotten.contains(&anna.key()), "{way}: she is no longer one whose forget is done");
        let _ = std::fs::remove_dir_all(&base);
    }
}

// A copy made before two people were forgotten, put back after: a forget is an event of the log and writes nothing
// else, so the root of the log in place does not name them yet, and the events after it do. The copy gives back
// nothing of either, whose keys went with their forgets, and the log it becomes says both forgotten by its last
// event: what one of them gave as they came back was in events the copy is without. A key from before their forget,
// brought beside it from a file kept then, is one the forget left; what they give from then on is theirs.
#[test]
fn a_copy_put_back_gives_back_no_one_the_log_forgot_since_whatever_its_root_names() {
    let base = std::env::temp_dir().join(format!("skelpy-back-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let (path, copy) = (base.join("app.sky.log"), base.join("copy.sky.log"));
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(13)).expect("made");
    world.logs.echo = false;
    let people: Vec<Value> = ["anna", "bruno", "carla"].iter().map(|name| world.session(name, None)).collect();
    for name in ["anna", "bruno", "carla"] {
        assert!(world.call("keep", name, vec![Value::text(format!("a note of {name}").as_str())], None).ok());
    }
    world.copy_log(copy.to_str().expect("a path")).expect("copied");
    let last = world.log().last().map_or(0, |event| event.seq);
    let before: Vec<([u8; 32], i64)> =
        [0, 2].iter().map(|n| key_of(&path, &people[*n].key()).expect("a key")).collect();
    assert!(world.call("forget_me", "anna", Vec::new(), Some(people[0].clone())).ok());
    assert!(world.call("forget_me", "carla", Vec::new(), Some(people[2].clone())).ok());
    assert!(world.call("keep", "carla", vec![Value::text("carla, back")], Some(people[2].clone())).ok());
    drop(world);
    let root = skelpy_runtime::log::store::read_root(&path).expect("the root");
    let named = root.field("forgotten").map_or(0, |people| people.items().len());
    assert_eq!(named, 0, "a forget writes no root: the events say it until a checkpoint has the root written");
    skelpy_runtime::log::restore::restore(&path, &copy, skelpy_runtime::log::restore::Keep::Lacked).expect("put back");
    let again = World::open(&prog, &path, Ids::Seeded(13)).expect("the copy opens in its place");
    let bodies: Vec<String> = people
        .iter()
        .map(|person| {
            let notes = again.read("notes").expect("the notes").items();
            let own = notes.iter().find(|note| note.field("id") == Some(person)).expect("a note");
            own.field("body").map_or_else(String::new, |body| body.reveal().show())
        })
        .collect();
    let forgotten = Value::Forgotten.show();
    assert_eq!(bodies, [forgotten.clone(), Value::text("a note of bruno").show(), forgotten]);
    let mut both = vec![people[0].key(), people[2].key()];
    both.sort();
    assert_eq!(again.root().forgotten.names(), both, "both are forgotten in the log the copy becomes");
    let by = |n: usize| again.root().forgotten.last(&people[n].key());
    assert_eq!((by(0), by(1), by(2)), (Some(last), None, Some(last)), "by its last event");
    drop(again);
    // The keys from before, put back beside it: each is deleted as the log is opened, looked at or written.
    let reads = |world: &World| {
        let notes = format!("{:?}", world.read("notes").map(Value::show));
        notes.contains("a note of anna") || notes.contains("a note of carla")
    };
    for (n, (key, from)) in [0, 2].into_iter().zip(before) {
        put_key(&path, &people[n].key(), &key, from);
        assert!(!reads(&World::reading(&prog, &path).expect("it reads")), "looked at");
        let opened = World::open(&prog, &path, Ids::Seeded(13)).expect("opens");
        assert!(!reads(&opened) && !subjects(&path).contains(&people[n].key()), "a key from before is deleted");
    }
    // Carla comes back in the log the copy became: what she gives is hers, opened again or not.
    let mut again = World::open(&prog, &path, Ids::Seeded(13)).expect("opens");
    again.logs.echo = false;
    assert!(again.call("keep", "carla", vec![Value::text("carla, here again")], Some(people[2].clone())).ok());
    drop(again);
    let again = World::open(&prog, &path, Ids::Seeded(13)).expect("opens");
    assert!(format!("{:?}", again.read("notes").map(Value::show)).contains("carla, here again"));
    assert_eq!(again.root().forgotten.names(), [people[0].key()], "and she is no longer one whose forget is done");
    assert_eq!(again.root().forgotten.last(&people[2].key()), Some(last), "while the event of her forget is kept");
    let _ = std::fs::remove_dir_all(&base);
}

// A copy made after a person was forgotten and came back says so itself. Put back, it says no more of them than it
// did, so what they gave since their forget is still theirs and is read, and the key they came back with stays.
#[test]
fn a_copy_made_after_a_person_came_back_keeps_what_they_gave_since_when_it_is_put_back() {
    use skelpy_runtime::log::restore::{Keep, restore};
    let base = std::env::temp_dir().join(format!("skelpy-back-returned-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let (path, copy) = (base.join("app.sky.log"), base.join("copy.sky.log"));
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(17)).expect("made");
    world.logs.echo = false;
    let people: Vec<Value> = ["anna", "bruno"].iter().map(|name| world.session(name, None)).collect();
    for name in ["anna", "bruno"] {
        assert!(world.call("keep", name, vec![Value::text(format!("a note of {name}").as_str())], None).ok());
    }
    assert!(world.call("forget_me", "anna", Vec::new(), Some(people[0].clone())).ok());
    let forgot = world.log().last().map_or(0, |event| event.seq);
    assert!(world.call("keep", "anna", vec![Value::text("anna, back")], Some(people[0].clone())).ok());
    assert!(world.call("keep", "bruno", vec![Value::text("bruno, later")], None).ok());
    world.copy_log(copy.to_str().expect("a path")).expect("copied");
    assert!(world.call("keep", "bruno", vec![Value::text("bruno, after the copy")], None).ok());
    drop(world);
    restore(&path, &copy, Keep::Lacked).expect("put back");
    let again = World::open(&prog, &path, Ids::Seeded(17)).expect("the copy opens in its place");
    let notes = format!("{:?}", again.read("notes").map(Value::show));
    assert!(notes.contains("anna, back") && notes.contains("bruno, later"), "{notes}");
    assert!(again.root().forgotten.names().is_empty(), "nobody is forgotten in the log the copy becomes");
    assert_eq!(again.root().forgotten.last(&people[0].key()), Some(forgot), "her forget is by its own event still");
    assert!(subjects(&path).contains(&people[0].key()), "and the key she came back with is kept");
    let _ = std::fs::remove_dir_all(&base);
}

// A stop between the event of a forget and the deleting of its keys leaves the key beside the log. A copy put back
// before the log is opened again finishes the forget first, as opening does: the key is gone once the copy is in
// place, though the copy ends before the person came, and an opening would go by what the copy says alone.
#[test]
fn a_key_a_stop_left_of_a_forget_is_deleted_as_a_copy_is_put_back() {
    use skelpy_runtime::log::restore::{Keep, restore};
    let base = std::env::temp_dir().join(format!("skelpy-back-left-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let (path, copy) = (base.join("app.sky.log"), base.join("copy.sky.log"));
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(23)).expect("made");
    world.logs.echo = false;
    let _ = world.session("bruno", None);
    assert!(world.call("keep", "bruno", vec![Value::text("a note of bruno")], None).ok());
    world.copy_log(copy.to_str().expect("a path")).expect("copied");
    let dario = world.session("dario", None);
    assert!(world.call("keep", "dario", vec![Value::text("a note of dario")], None).ok());
    let (key, from) = key_of(&path, &dario.key()).expect("a key");
    assert!(world.call("forget_me", "dario", Vec::new(), Some(dario.clone())).ok());
    drop(world);
    assert!(!subjects(&path).contains(&dario.key()), "the forget deleted it");
    put_key(&path, &dario.key(), &key, from);
    restore(&path, &copy, Keep::Lacked).expect("put back");
    assert!(!subjects(&path).contains(&dario.key()), "the key the stop left is deleted with the copy put back");
    let again = World::open(&prog, &path, Ids::Seeded(23)).expect("the copy opens in its place");
    assert!(format!("{:?}", again.read("notes").map(Value::show)).contains("a note of bruno"));
    assert!(!subjects(&path).contains(&dario.key()));
    let _ = std::fs::remove_dir_all(&base);
}

// What a copy says it forgot is in the root it is given, by the event of the forget, whatever the log it takes the
// place of says: here a log that an earlier copy was put back over, which knows that forget only by the earlier
// copy's last event.
#[test]
fn a_copy_put_back_says_what_it_forgot_itself_by_the_event_of_its_forget() {
    use skelpy_runtime::log::restore::{Keep, restore};
    let base = std::env::temp_dir().join(format!("skelpy-back-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let (path, early, late) = (base.join("app.sky.log"), base.join("early.sky.log"), base.join("late.sky.log"));
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(29)).expect("made");
    world.logs.echo = false;
    let people: Vec<Value> = ["anna", "bruno"].iter().map(|name| world.session(name, None)).collect();
    for name in ["anna", "bruno"] {
        assert!(world.call("keep", name, vec![Value::text(format!("a note of {name}").as_str())], None).ok());
    }
    world.copy_log(early.to_str().expect("a path")).expect("copied");
    let first = world.log().last().map_or(0, |event| event.seq);
    assert!(world.call("keep", "bruno", vec![Value::text("bruno, later")], None).ok());
    assert!(world.call("forget_me", "anna", Vec::new(), Some(people[0].clone())).ok());
    let forgot = world.log().last().map_or(0, |event| event.seq);
    assert!(world.call("keep", "bruno", vec![Value::text("bruno, last")], None).ok());
    world.copy_log(late.to_str().expect("a path")).expect("copied");
    drop(world);
    let said = |by: i64| {
        Value::List(vec![Value::List(vec![Value::text(people[0].key().as_str()), Value::Int(by)].into())].into())
    };
    let named = || skelpy_runtime::log::store::read_root(&path).and_then(|root| root.field("forgotten").cloned());
    restore(&path, &early, Keep::Lacked).expect("put back");
    assert!(first < forgot);
    assert_eq!(named(), Some(said(first)), "the earlier copy ends before her forget, and says it by its last event");
    restore(&path, &late, Keep::Lacked).expect("put back");
    assert_eq!(named(), Some(said(forgot)), "the later one holds the forget, and says it by its event");
    let again = World::open(&prog, &path, Ids::Seeded(29)).expect("the copy opens in its place");
    assert_eq!(again.root().forgotten.last(&people[0].key()), Some(forgot));
    let _ = std::fs::remove_dir_all(&base);
}

// A person forgotten who came back, and whose rows the program then took away: nothing the log opens from names them,
// but the log says for good the event of their last forget. A file of keys kept from before it, put back by hand,
// brings the key that sealed what was forgotten: it is one the forget left, and is deleted as the log is opened.
#[test]
fn a_key_from_before_a_forget_opens_nothing_long_after_its_person_came_back() {
    let base = std::env::temp_dir().join(format!("skelpy-old-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(POSTED, &std::env::temp_dir());
    let mut world = World::open(&prog, &path, Ids::Seeded(19)).expect("made");
    world.logs.echo = false;
    world.checkpoint_every(1);
    let anna = world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("the first note")], None).ok());
    let (first, made) = key_of(&path, &anna.key()).expect("her key");
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
    let forgot = world.log().last().map_or(0, |event| event.seq);
    // She comes back with something only her call was given, so the state holds nothing of hers, and the log is
    // written on until a checkpoint is of an event after it: neither the state nor the events after name her.
    assert!(world.call("say", "anna", vec![Value::text("said since")], Some(anna.clone())).ok());
    let back = world.log().last().map_or(0, |event| event.seq);
    let checkpoint = |path: &std::path::Path| {
        let peek = skelpy_runtime::log::store::Reading::Peek;
        let (_, opened) = skelpy_runtime::log::store::Store::open(path, peek).expect("it reads");
        opened.checkpoint.map_or(0, |checkpoint| i64::try_from(checkpoint.seq).expect("a number"))
    };
    for n in 0..200 {
        if checkpoint(&path) > back {
            break;
        }
        assert!(world.call("keep", "bruno", vec![Value::text(format!("bruno {n}").as_str())], None).ok());
    }
    assert!(checkpoint(&path) > back, "a checkpoint of an event after she came back");
    drop(world);
    let (since, _) = key_of(&path, &anna.key()).expect("the key she was given as she came back");
    let again = World::open(&prog, &path, Ids::Seeded(19)).expect("opens");
    assert!(!again.forgotten(&anna) && !again.root().forgotten.contains(&anna.key()), "she is not forgotten");
    assert_eq!(again.root().forgotten.last(&anna.key()), Some(forgot), "and the event of her forget is kept");
    drop(again);
    // The file of keys as it was before her forget.
    let told = |world: &World, what: &str| format!("{:?}", world.history().expect("the history reads")).contains(what);
    put_key(&path, &anna.key(), &first, made);
    assert!(!told(&World::reading(&prog, &path).expect("it reads"), "the first note"), "looked at");
    let again = World::open(&prog, &path, Ids::Seeded(19)).expect("opens");
    assert!(!told(&again, "the first note"), "what was forgotten stays so");
    assert!(!subjects(&path).contains(&anna.key()), "and the key from before is deleted");
    drop(again);
    // The key she holds since is none her forget left.
    put_key(&path, &anna.key(), &since, back);
    let again = World::open(&prog, &path, Ids::Seeded(19)).expect("opens");
    assert!(told(&again, "said since") && !told(&again, "the first note"));
    assert_eq!(key_of(&path, &anna.key()), Some((since, back)));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_world_opened_from_a_checkpoint_reads_the_events_before_it_from_the_store_and_forgotten_after_a_forget() {
    let base = std::env::temp_dir().join(format!("skelpy-checkpoint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(9)).expect("made");
    world.logs.echo = false;
    world.checkpoint_every(1);
    let carla = world.session("carla", None);
    world.session("dario", None);
    for n in 0..40 {
        assert!(world.call("keep", "carla", vec![Value::text(format!("carla {n}").as_str())], None).ok());
        assert!(world.call("keep", "dario", vec![Value::text(format!("dario {n}").as_str())], None).ok());
    }
    let checkpoints = std::fs::read_dir(path.join("checkpoints")).expect("checkpoints").count();
    assert!(checkpoints > 0, "a checkpoint was written");
    let want = summary(&prog, &world.restarted());
    drop(world);
    let mut again = World::open(&prog, &path, Ids::Seeded(9)).expect("opens from its checkpoint");
    again.logs.echo = false;
    assert!(again.log().len() < 80, "the events before the checkpoint are not read into memory");
    assert_eq!(summary(&prog, &again), want, "it is the world that was, its history read from the store");
    // Carla is forgotten, from her window, which comes back as the person she is: the events before the checkpoint that
    // hold her values are read from the store as forgotten, her key gone.
    assert!(again.call("forget_me", "carla", Vec::new(), Some(carla.clone())).ok());
    let history = again.history().expect("the history reads");
    let held = |event: &skelpy_core::log::event::Event| {
        let shown = event_value(event).show();
        shown.contains("carla ")
    };
    if let Some(event) = history.iter().find(|event| held(event)) {
        panic!("an event holds carla's values: {}", event_value(event).show());
    }
    assert!(again.root().forgotten.contains(&carla.key()));
    assert!(!subjects(&path).contains(&carla.key()), "her key is deleted");
    // The store itself is as it was written: the frames that held her values hold them sealed with the key that went,
    // before the checkpoint and after it, and no forget writes them again.
    let (_, opened) =
        skelpy_runtime::log::store::Store::open(&path, skelpy_runtime::log::store::Reading::Look).expect("it reads");
    let sealed_hers =
        |value: &Value| value.any(&|item| matches!(item, Value::Locked(locked) if locked.subject == carla));
    assert_eq!(opened.frames.iter().filter(|frame| sealed_hers(frame)).count(), 40, "her frames are as written");
    let after = summary(&prog, &again);
    drop(again);
    let third = World::open(&prog, &path, Ids::Seeded(9)).expect("opens again");
    assert_eq!(summary(&prog, &third), after, "the store holds the forget");
    let history = third.history().expect("the history reads");
    assert!(!history.iter().any(held), "a world opened again reads none of carla's values");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_window_that_comes_back_from_before_the_checkpoint_a_world_opened_from_is_sent_its_screen_whole() {
    let base = std::env::temp_dir().join(format!("skelpy-reconnect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let view = "<skelpy setup screen home>\n  import app { n }\n</skelpy>\n\n<template>\n  <p>{n}</p>\n</template>\n";
    std::fs::write(base.join("Home.skyview"), view).expect("the view");
    std::fs::write(base.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("the package");
    let prog = compiled("export shared n = 0\n\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\n", &base);
    let mut world = World::open(&prog, &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.checkpoint_every(3);
    for _ in 0..10 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    drop(world);
    let mut again = World::open(&prog, &path, Ids::Seeded(3)).expect("opens from its checkpoint");
    again.logs.echo = false;
    assert!(again.log().len() < 10, "it opened from a checkpoint");
    let kind = |sent: &Value| match sent {
        Value::Rec(rec) => rec.get("k").map(Value::show),
        _ => None,
    };
    let sent = again.reconnect("anna", 1).expect("it is sent");
    assert_eq!(kind(&sent).as_deref(), Some("snap"), "what changed since is not all there");
    // From where its events are in memory, it is sent what changed.
    assert!(again.call("bump", "bruno", Vec::new(), None).ok());
    let seq = again.log().last().map_or(0, |event| event.seq);
    let sent = again.reconnect("anna", seq - 1).expect("it is sent");
    assert_eq!(kind(&sent).as_deref(), Some("patch"));
    let _ = std::fs::remove_dir_all(&base);
}

// A wall clock of its own for each test that moves it, as the tests run at once.
macro_rules! wall_clock {
    ($time:ident, $read:ident, $start:expr) => {
        static $time: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new($start);
        fn $read() -> i64 {
            $time.load(std::sync::atomic::Ordering::Relaxed)
        }
    };
}

wall_clock!(KEPT, kept_now, 1_700_000_000_000);
wall_clock!(CLOSING, closing_now, 1_700_000_000_000);
wall_clock!(DAILY, daily_now, 1_700_006_400_000);

#[test]
fn a_server_wakes_at_the_end_of_the_day_a_value_is_kept_until_and_clears_it() {
    let base = std::env::temp_dir().join(format!("skelpy-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "purpose help \"Helping a person\"
record Note {
  id: Id
  owner: Id
  personal text of owner: Text keep 1.day for help
}
shared notes: List[Note] = []
effect write(personal text of caller: Text) for help {
  allow anyone
  notes[caller] <- Note { id: caller, owner: caller, text: text }
}
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    world.start_clock(kept_now);
    // A program with no job of the clock: nothing is due but the end of the day the note is kept until.
    assert_eq!(world.next_due(), None);
    let anna = world.session("anna", None);
    assert!(world.call("write", "anna", vec![Value::text("anna's note")], None).ok());
    let day = world.next_due().expect("the end of the day the note is kept until");
    assert!(day > kept_now());
    assert!(subjects(&path).iter().any(|subject| *subject == format!("{}@{day}", anna.key())));
    // The clock reaches it: the note is cleared, the key of its day deleted, and nothing is due any more.
    KEPT.store(day, std::sync::atomic::Ordering::Relaxed);
    world.tick().expect("the clock moves");
    let note = world.read("notes").and_then(|notes| notes.items().first().cloned()).expect("the note's row");
    assert_eq!(note.field("text"), Some(&Value::Forgotten));
    // What the event keeps of the call was sealed with the key of the day too, for the note holds the same text.
    assert_eq!(subjects(&path), Vec::<String>::new());
    assert_eq!(world.next_due(), None);
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_server_wakes_to_clear_the_rows_of_an_organisation_taken_away() {
    let base = std::env::temp_dir().join(format!("skelpy-closing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "record Org {
  id: Id
  name: Text
}
record Member {
  id: Id
  person: Id
}
record Task {
  id: Id
  title: Text
}
shared orgs: List[Org] = []
shared members: List[Member] = []
shared tasks: List[Task] = []
tenant Org members Member
effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  id
}
effect add(title: Text) {
  allow anyone
  let id = Id.new()
  tasks[id] <- Task { id: id, title: title }
}
effect close_org() locks orgs {
  allow anyone
  drop orgs[tenant]
}
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    world.start_clock(closing_now);
    // On starting, the clock wakes at once to find the organisations already taken away, and then sleeps.
    assert_eq!(world.next_due(), Some(closing_now()));
    world.tick().expect("the clock moves");
    assert_eq!(world.next_due(), None);
    let outcome = world.operator_call("open_org", vec![Value::text("acme")], None, None, None);
    let skelpy_runtime::world::Outcome::Done(org) = outcome else { panic!("{outcome:?}") };
    for n in 0..3 {
        assert!(world.operator_call("add", vec![Value::text(format!("task {n}"))], Some(&org), None, None).ok());
    }
    assert_eq!(world.read("tasks").map(|tasks| tasks.items().len()), Some(3));
    assert!(world.operator_call("close_org", Vec::new(), Some(&org), None, None).ok());
    // Its rows are cleared when the clock wakes, at once, with no job of the program to wake it: at the world's time,
    // which the calls moved on from the wall clock's by a millisecond each.
    assert!(world.next_due().is_some_and(|due| due <= closing_now() + 10), "{:?}", world.next_due());
    world.tick().expect("the clock moves");
    assert_eq!(world.read("tasks").map(|tasks| tasks.items().len()), Some(0));
    world.tick().expect("the clock moves");
    assert_eq!(world.next_due(), None);
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_job_at_a_time_of_day_that_a_server_missed_more_than_once_runs_once_when_it_wakes() {
    let base = std::env::temp_dir().join(format!("skelpy-daily-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "shared runs = 0
effect tidy() {
  allow caller == clock
  runs <- runs + 1
}
every 1.day at \"03:00\" { tidy() }
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    // 15 November 2023, 00:00 UTC: the job is due at 03:00.
    world.start_clock(daily_now);
    world.tick().expect("the clock moves");
    assert_eq!(world.read("runs"), Some(&Value::Int(0)));
    // The machine sleeps three days and wakes at 05:00: the job runs once, now, and then at 03:00 the next day.
    let day = 86_400_000;
    DAILY.store(daily_now() + 3 * day + 5 * 3_600_000, std::sync::atomic::Ordering::Relaxed);
    world.tick().expect("the clock moves");
    assert_eq!(world.read("runs"), Some(&Value::Int(1)));
    let next = world.next_due().expect("the next run");
    assert_eq!(next, daily_now() + day - 2 * 3_600_000);
    // The server stops, and starts again three days later at 05:00: the job runs once.
    drop(world);
    DAILY.store(daily_now() + 3 * day, std::sync::atomic::Ordering::Relaxed);
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    world.logs.echo = false;
    world.start_clock(daily_now);
    world.tick().expect("the clock moves");
    assert_eq!(world.read("runs"), Some(&Value::Int(2)));
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_value_is_never_written_deeper_than_a_log_reads_it() {
    // On a thread of the stack a server's world has.
    std::thread::Builder::new()
        .stack_size(skelpy_runtime::THREAD_STACK)
        .spawn(deepest)
        .expect("a thread")
        .join()
        .expect("it runs");
}

fn deepest() {
    let base = std::env::temp_dir().join(format!("skelpy-deep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "record Node {
  id: Id
  next: Option[Node]
}
shared head: Option[Node] = none
effect push() {
  allow anyone
  head <- some(Node { id: Id.new(), next: head })
}
effect keep(node: Option[Node]) {
  allow anyone
  head <- node
}
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    // Each push nests the list two deeper: it is written until it would be deeper than a value may be, and then not.
    let mut pushed = 0;
    while world.call("push", "anna", Vec::new(), None).ok() {
        pushed += 1;
        assert!(pushed < 1000, "a value deeper than any log reads was written");
    }
    let limit = skelpy_core::value::codec::VALUE_DEPTH;
    let head = world.read("head").cloned().expect("the list");
    assert!(head.depth() <= limit && head.depth() > limit - 4, "{pushed} pushes");
    // A call whose argument is deeper than a value may be is refused before it runs.
    let mut deep = head.clone();
    for _ in 0..4 {
        deep = Value::Some(std::sync::Arc::new(Value::Rec(skelpy_core::value::Rec::new(
            vec![("id".into(), Value::Id([1; 16])), ("next".into(), deep)],
            Some(("Node".into(), 1)),
        ))));
    }
    assert!(!world.call("keep", "anna", vec![deep], None).ok());
    // The log opens again with all it holds.
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    assert_eq!(again.read("head"), Some(&head));
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

wall_clock!(WAITS, waits_now, 1_700_000_000_000);

#[test]
fn a_call_that_waits_a_second_is_refused_as_busy_though_nothing_it_waits_for_is_given_back() {
    let base = std::env::temp_dir().join(format!("skelpy-waits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let prog = compiled(
        "shared count = 0
effect add() {
  allow anyone
  count <- count + 1
}
",
        &base,
    );
    let mut world = World::new(prog, Ids::Seeded(7));
    world.logs.echo = false;
    world.start_clock(waits_now);
    world.session("anna", None);
    world.session("bruno", None);
    // Anna's call holds what it took until its answer is sent; Bruno's waits behind it.
    let (first, _kept) = world.window_call("add", "anna", Vec::new(), Some("a1"));
    assert!(first.ok());
    let (second, _) = world.window_call("add", "bruno", Vec::new(), Some("b1"));
    assert_eq!(second, skelpy_runtime::world::Outcome::Waiting);
    // The clock wakes when it has waited a second, and it is refused then, though Anna's call never gives back.
    let due = world.next_due().expect("the end of the wait");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    WAITS.store(due.max(waits_now()), std::sync::atomic::Ordering::Relaxed);
    world.tick().expect("the clock moves");
    let woken = world.take_woken();
    assert_eq!(woken.len(), 1);
    assert_eq!((&*woken[0].window, woken[0].id.as_str()), ("bruno", "b1"));
    assert_eq!(woken[0].outcome, skelpy_runtime::world::Outcome::Failed("busy".into()));
    assert_eq!(world.next_due(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_world_on_its_store_lets_go_of_the_events_a_checkpoint_stands_for_and_reads_them_from_the_store() {
    let base = std::env::temp_dir().join(format!("skelpy-rebase-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(11)).expect("made");
    let mut memory = World::new(prog.clone(), Ids::Seeded(11));
    world.logs.echo = false;
    memory.logs.echo = false;
    world.checkpoint_every(1);
    world.keep_events(5);
    for each in [&mut world, &mut memory] {
        each.session("carla", None);
        each.session("dario", None);
    }
    let mut first = None;
    for n in 0..30 {
        for who in ["carla", "dario"] {
            let id = format!("{who}{n}");
            let args = vec![Value::text(format!("{who} {n}").as_str())];
            let (on_disk, kept) = world.window_call("keep", who, args.clone(), Some(&id));
            world.unlock(kept);
            let (in_memory, kept) = memory.window_call("keep", who, args, Some(&id));
            memory.unlock(kept);
            assert_eq!(on_disk, in_memory);
            first.get_or_insert(on_disk);
        }
    }
    // It holds in memory only the last events, and is the world that holds them all.
    assert!(world.log().len() < 30, "{} events in memory", world.log().len());
    assert_eq!(world.history().expect("the history").len(), 60);
    assert_eq!(summary(&prog, &world), summary(&prog, &memory));
    // A call made again, whose event the world let go of, is answered from the store, and not run again.
    let seq = world.seq();
    let (again, _) = world.window_call("keep", "carla", vec![Value::text("carla 0")], Some("carla0"));
    assert_eq!(Some(again), first);
    assert_eq!(world.seq(), seq);
    // A forget clears the person from the events in memory and from those on the store alone.
    assert!(world.call("forget_me", "carla", Vec::new(), None).ok());
    assert!(memory.call("forget_me", "carla", Vec::new(), None).ok());
    assert_eq!(summary(&prog, &world), summary(&prog, &memory));
    let restarted = world.restarted();
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(11)).expect("opens again");
    assert_eq!(summary(&prog, &again), summary(&prog, &restarted));
    assert_eq!(summary(&prog, &again), summary(&prog, &memory));
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_id_of_a_call_is_kept_thirty_days_and_then_let_go_of() {
    let base = std::env::temp_dir().join(format!("skelpy-answered-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let prog = compiled(
        "shared count = 0
effect add() {
  allow anyone
  count <- count + 1
}
",
        &base,
    );
    let mut world = World::new(prog, Ids::Seeded(3));
    world.logs.echo = false;
    world.session("anna", None);
    let call = |world: &mut World, id: &str| {
        let (outcome, kept) = world.window_call("add", "anna", Vec::new(), Some(id));
        world.unlock(kept);
        outcome
    };
    assert!(call(&mut world, "a1").ok());
    let day = 86_400_000;
    // Sent again within thirty days, it is answered and not run again, also once the answers in memory are gone.
    world.advance(29 * day).expect("the clock moves");
    for n in 0..10_001 {
        assert!(call(&mut world, &format!("b{n}")).ok());
    }
    assert!(call(&mut world, "a1").ok());
    assert_eq!(world.read("count"), Some(&Value::Int(10_002)));
    // After thirty days the id is let go of, and the same id is a new call.
    world.advance(2 * day).expect("the clock moves");
    assert!(call(&mut world, "c1").ok());
    assert!(call(&mut world, "a1").ok());
    assert_eq!(world.read("count"), Some(&Value::Int(10_004)));
    let _ = std::fs::remove_dir_all(&base);
}

// The newest checkpoint of a log, by its size.
fn last_checkpoint(path: &std::path::Path) -> u64 {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(path.join("checkpoints"))
        .expect("the checkpoints")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    files.sort();
    std::fs::metadata(files.last().expect("a checkpoint")).expect("its size").len()
}

// A window says which answers it heard, and the ids of those calls are let go of, since it does not send them again.
// A world then holds the ids of the calls whose answers are still on their way, where it held every call of thirty
// days: a checkpoint writes those alone, and a world opened again knows as many.
#[test]
fn the_id_of_a_call_is_let_go_of_once_its_window_heard_the_answer() {
    let base = std::env::temp_dir().join(format!("skelpy-heard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let prog = compiled(
        "shared count = 0
effect add() {
  allow anyone
  count <- count + 1
}
",
        &base,
    );
    let call = |world: &mut World, who: &str, id: &str| {
        let (outcome, kept) = world.window_call("add", who, Vec::new(), Some(id));
        world.unlock(kept);
        outcome
    };
    let count = |world: &World| world.read("count").cloned();
    let opened = |name: &str| {
        let mut world = World::open(&prog, &base.join(name), Ids::Seeded(3)).expect("made");
        world.logs.echo = false;
        world.checkpoint_every(1);
        // Each is the same person in a world opened again.
        for (name, n) in [("anna", 1), ("bruno", 2)] {
            world.session(name, Some(Value::Id([n; 16])));
        }
        world
    };
    let mut world = opened("heard.sky.log");
    for id in ["a1", "a2", "a3"] {
        assert!(call(&mut world, "anna", id).ok());
    }
    assert!(call(&mut world, "bruno", "b1").ok());
    // What anna heard is let go of; what she did not, and what bruno made, is answered again and not run again.
    world.heard("anna", ["a1", "a2", "b1"]);
    assert!(call(&mut world, "anna", "a3").ok() && call(&mut world, "bruno", "b1").ok());
    assert_eq!(count(&world), Some(Value::Int(4)));
    // An id let go of is a new call, which is kept until it is heard in its turn.
    assert!(call(&mut world, "anna", "a1").ok());
    assert_eq!(count(&world), Some(Value::Int(5)));
    assert!(call(&mut world, "anna", "a1").ok());
    assert_eq!(count(&world), Some(Value::Int(5)));
    // A window that says an id no call of its person has changes nothing.
    world.heard("anna", ["never", ""]);
    world.heard("nobody", ["a3"]);
    assert!(call(&mut world, "anna", "a3").ok());
    assert_eq!(count(&world), Some(Value::Int(5)));
    // Opened again, it knows the calls that were not heard; and one heard before the checkpoint it opens from is a
    // new call. The calls after that checkpoint are read from their events, heard or not, since a server that stops
    // does not write what it was told last.
    for n in 0..40 {
        let id = format!("later{n}");
        assert!(call(&mut world, "bruno", &id).ok());
        world.heard("bruno", [id.as_str()]);
    }
    drop(world);
    let mut again = opened("heard.sky.log");
    assert!(call(&mut again, "anna", "a3").ok() && call(&mut again, "bruno", "b1").ok());
    assert_eq!(count(&again), Some(Value::Int(45)));
    assert!(call(&mut again, "anna", "a2").ok());
    assert_eq!(count(&again), Some(Value::Int(46)));
    // A window that connects again says what it heard last once more, and those are let go of then.
    assert!(call(&mut again, "bruno", "later39").ok());
    assert_eq!(count(&again), Some(Value::Int(46)));
    again.heard("bruno", ["later39"]);
    assert!(call(&mut again, "bruno", "later39").ok());
    assert_eq!(count(&again), Some(Value::Int(47)));
    drop(again);

    // Of a thousand calls, a checkpoint holds the ids of those not heard: one in a hundred of what it held.
    let sizes: Vec<u64> = [false, true]
        .into_iter()
        .map(|hears| {
            let name = if hears { "all.sky.log" } else { "none.sky.log" };
            let mut world = opened(name);
            for n in 0..1000 {
                let id = format!("window-of-anna-{n}");
                assert!(call(&mut world, "anna", &id).ok());
                if hears {
                    world.heard("anna", [id.as_str()]);
                }
            }
            drop(world);
            last_checkpoint(&base.join(name))
        })
        .collect();
    let (none, all) = (sizes[0], sizes[1]);
    assert!(all * 20 < none, "a checkpoint of {all} bytes with every answer heard, and of {none} with none");
    let _ = std::fs::remove_dir_all(&base);
}

// A program whose one call makes several rows, of one number each, so a flow sorted by it keeps the collection's order.
const LINES: &str = "record Line {
  id: Id
  n: Int
  body: Text
}
view Row(Line) {
  allow anyone
  id
  n
  body
}
shared lines: List[Line] = []
export flow by_n(lines) as Row limit 100 sort n
export flow recent(lines) as Row limit 5 from end sort n
effect make(bodies: List[Text]) {
  allow anyone
  for body in bodies limit 10 {
    let id = Id.new()
    lines[id] <- Line { id: id, n: 1, body: body }
  }
}
effect change(id: Id, body: Text) {
  allow anyone
  lines[id] <- Line { id: id, n: 1, body: body }
}
effect take_out(id: Id) {
  allow anyone
  drop lines[id]
}
";

const LINES_PAGE: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
  <p s-for=\"r in app.by_n key r.id\">{r.body}</p>
  <p s-for=\"r in app.recent key r.id\">{r.body}</p>
  </main>
</template>
";

// What a world holds and shows of its lines: the bytes of the collection, and the bodies each flow's window shows.
fn lines_shown(world: &mut World) -> (Vec<u8>, Vec<String>, Vec<String>) {
    let lines = world.read("lines").expect("the lines");
    let bytes = skelpy_core::value::codec::encode(lines).expect("bytes");
    let snapshot = world.snapshot("anna", true).expect("the window");
    let bodies = |flow: &str| -> Vec<String> {
        let Some(Value::List(rows)) = snapshot.field("env").and_then(|env| env.field(flow)) else { panic!("{flow}") };
        rows.iter().map(|row| row.field("body").map(Value::show).unwrap_or_default()).collect()
    };
    (bytes, bodies("by_n"), bodies("recent"))
}

// The ids of the rows the last call made, in the order the collection holds them.
fn made_last(world: &World, count: usize) -> Vec<Value> {
    let Some(Value::List(lines)) = world.read("lines") else { panic!("the lines") };
    lines.iter().skip(lines.len() - count).map(|row| row.field("id").cloned().expect("an id")).collect()
}

#[test]
fn rows_one_commit_makes_come_back_after_a_restart_in_the_order_they_were_made_from_the_log_and_from_a_checkpoint() {
    let base = std::env::temp_dir().join(format!("skelpy-made-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    std::fs::write(base.join("Home.skyview"), LINES_PAGE).expect("the view");
    std::fs::write(base.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("the package");
    let prog = compiled(LINES, &base);
    let bodies = |round: usize| -> Value {
        Value::List((0..6).map(|n| Value::text(format!("line {round}.{n}").as_str())).collect())
    };
    for checkpoints in [false, true] {
        let path = base.join(format!("{checkpoints}.log"));
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
        world.logs.echo = false;
        if checkpoints {
            world.checkpoint_every(1);
        }
        world.session("anna", None);
        let mut unordered = false;
        for round in 0..12 {
            assert!(world.call("make", "anna", vec![bodies(round)], None).ok());
            let made = made_last(&world, 6);
            let mut sorted = made.clone();
            sorted.sort_by(|a, b| match (a, b) {
                (Value::Id(a), Value::Id(b)) => a.cmp(b),
                _ => unreachable!(),
            });
            unordered |= sorted != made;
            // A row changed keeps its place, and one taken away leaves the others in theirs.
            if round % 3 == 1 {
                assert!(world.call("change", "anna", vec![made[2].clone(), Value::text("changed")], None).ok());
                assert!(world.call("take_out", "anna", vec![made[4].clone()], None).ok());
            }
        }
        assert!(unordered, "the identities of the rows of a commit are not all in the order the rows were made");
        let want = lines_shown(&mut world);
        assert_eq!(want.1.first().map(String::as_str), Some("line 0.0"), "{:?}", want.1);
        assert_eq!(want.2.last().map(String::as_str), Some("line 11.5"), "{:?}", want.2);
        let mut restarted = world.restarted();
        assert_eq!(lines_shown(&mut restarted), want, "started again from its log in memory");
        let total = world.seq();
        drop(world);
        let mut again = World::open(&prog, &path, Ids::Seeded(5)).expect("opens again");
        again.logs.echo = false;
        let read = usize::try_from(total).expect("a count");
        if checkpoints {
            assert!(again.log().len() < read, "it opened from a checkpoint and the events after it");
            assert!(!again.log().is_empty(), "commits that made several rows come after the checkpoint");
        } else {
            assert_eq!(again.log().len(), read, "it read every event");
        }
        assert_eq!(lines_shown(&mut again), want, "opened again from its store, checkpoints {checkpoints}");
        assert_eq!(summary(&prog, &again), summary(&prog, &restarted));
        drop(again);
    }
    let _ = std::fs::remove_dir_all(&base);
}

wall_clock!(DROPPING, dropping_now, 1_700_000_000_000);

const ORDERS: &str = "record Order {
  id: Id
  total: Int
}
record Line of Order {
  id: Id
  price: Int
}
shared orders: List[Order] = []
shared lines: List[Line] = []
effect open(price: Int) -> Id {
  allow anyone
  let o = Id.new()
  orders[o] <- Order { id: o, total: price }
  o
}
effect add_line(order: Id, price: Int) locks orders[order] {
  allow anyone
  let id = Id.new()
  lines[id] <- Line { id: id, price: price }
}
effect shut(order: Id) locks orders[order] {
  allow anyone
  drop orders[order]
}
";

// The store with its last frame cut in half, as a crash cuts a write that was never answered.
fn cut_last_frame(path: &std::path::Path) {
    let mut segments: Vec<std::path::PathBuf> = std::fs::read_dir(path.join("segments"))
        .expect("the segments")
        .map(|entry| entry.expect("a segment").path())
        .filter(|segment| segment.extension().is_some_and(|ext| ext == "seg"))
        .collect();
    segments.sort();
    let last = segments.last().expect("a segment");
    let bytes = std::fs::read(last).expect("the segment");
    let (mut at, mut start) = (12, 12);
    while let Some(length) = skelpy_core::log::frame::frame_length(&bytes, at) {
        start = at;
        at += 4 + length + 4;
    }
    std::fs::write(last, &bytes[..start + 6]).expect("the segment cut");
    // A checkpoint of the state after the cut is the log's no more.
    for checkpoint in std::fs::read_dir(path.join("checkpoints")).expect("the checkpoints") {
        std::fs::remove_file(checkpoint.expect("a checkpoint").path()).expect("a checkpoint taken away");
    }
}

#[test]
fn a_server_wakes_at_once_to_clear_the_rows_of_a_domain_whose_root_was_dropped_before_a_crash() {
    let base = std::env::temp_dir().join(format!("skelpy-dropping-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(ORDERS, &base);
    let lines = |world: &World| world.read("lines").map(|lines| lines.items().len());
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    world.start_clock(dropping_now);
    // On starting, the clock wakes at once to find the rows of roots already dropped, and then sleeps.
    assert_eq!(world.next_due(), Some(dropping_now()));
    world.tick().expect("the clock moves");
    assert_eq!(world.next_due(), None);
    let outcome = world.operator_call("open", vec![Value::Int(1)], None, None, None);
    let skelpy_runtime::world::Outcome::Done(order) = outcome else { panic!("{outcome:?}") };
    for price in 0..3 {
        assert!(world.operator_call("add_line", vec![order.clone(), Value::Int(price)], None, None, None).ok());
    }
    assert!(world.operator_call("shut", vec![order.clone()], None, None, None).ok());
    // The commit that dropped the order cleared its lines after it, and nothing is left to wake for.
    assert_eq!(lines(&world), Some(0));
    assert_eq!(world.next_due(), None);
    drop(world);
    // A crash cut the event that cleared them: the server that opens the log wakes at once, with no job of the program
    // to wake it, and clears them.
    cut_last_frame(&path);
    let mut again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    again.logs.echo = false;
    again.start_clock(dropping_now);
    assert_eq!(lines(&again), Some(3), "the lines of the order dropped are there");
    assert!(again.next_due().is_some_and(|due| due <= dropping_now() + 10), "{:?}", again.next_due());
    again.tick().expect("the clock moves");
    assert_eq!(lines(&again), Some(0));
    assert_eq!(again.next_due(), None);
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_copy_another_node_keeps_holds_the_rows_of_one_commit_in_the_order_they_were_made() {
    let base = std::env::temp_dir().join(format!("skelpy-copy-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    std::fs::write(base.join("Home.skyview"), LINES_PAGE).expect("the view");
    std::fs::write(base.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("the package");
    let prog = compiled(LINES, &base);
    let names = vec!["a".to_string(), "b".to_string()];
    let node = |name: &str, seed: u32| {
        let placed = skelpy_runtime::cluster::Placed::new(&prog, name, &names).expect("placed");
        let mut world = World::on_node(prog.clone(), Ids::Seeded(seed), std::sync::Arc::new(placed), None, None);
        world.logs.echo = false;
        world.session("anna", None);
        world
    };
    let (mut a, mut b) = (node("a", 5), node("b", 6));
    let bodies = |round: usize| -> Value {
        Value::List((0..6).map(|n| Value::text(format!("line {round}.{n}").as_str())).collect())
    };
    for round in 0..8 {
        assert!(a.call("make", "anna", vec![bodies(round)], None).ok());
        if round % 3 == 1 {
            let made = made_last(&a, 6);
            assert!(a.call("change", "anna", vec![made[2].clone(), Value::text("changed")], None).ok());
            assert!(a.call("take_out", "anna", vec![made[4].clone()], None).ok());
        }
        // The first copy is whole, and each after it the rows its commits wrote.
        let copy = a.copy_for(b.copy_up_to("a")).expect("a copy");
        assert_eq!(copy.field("whole"), Some(&Value::Bool(round == 0)));
        assert_eq!(b.apply_copy("a", &copy), a.up_to());
        let (_, by_n, recent) = lines_shown(&mut b);
        let (_, want_by_n, want_recent) = lines_shown(&mut a);
        assert_eq!((by_n, recent), (want_by_n, want_recent), "after round {round}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

// A write the disk refuses, whose half it does not cut away either, leaves the log's end in doubt: nothing is appended
// after it, so it is the log read again that is written, and not the world whose write was refused.
#[test]
fn a_log_whose_end_a_refused_write_left_in_doubt_is_read_again_and_written_once_the_disk_takes_it() {
    let base = std::env::temp_dir().join(format!("skelpy-doubt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder for the log");
    let prog = notes();
    let path = base.join("app.log");
    let opened = |before: Option<&mut World>| {
        let made = World::new(prog.clone(), Ids::Seeded(1));
        let world = match before.as_ref().map(|before| before.lock()) {
            Some(lock) => made.on_locked(&path, lock.expect("it holds the log")),
            None => made.on_log(&path, std::time::Duration::ZERO),
        };
        let mut world = world.expect("the log opens");
        world.logs.echo = false;
        world.hold_commits();
        if let Some(before) = before {
            world.carry_over(before);
        }
        world
    };
    let mut world = opened(None);
    refuse(Some(Refusal::From(1)));
    world.account("a device");
    assert!(world.write_held().is_err());
    // The disk takes what the log being read again asks of it, and is then full again.
    refuse(None);
    let mut next = opened(Some(&mut world));
    refuse(Some(Refusal::From(1)));
    next.account("another device");
    assert!(!next.to_read_again());
    assert!(!next.write_again());
    assert!(next.to_read_again(), "a half of what it wrote is at the end of the log");
    assert!(next.write_held().is_err());
    refuse(None);
    let mut last = opened(Some(&mut next));
    assert!(last.write_again());
    let person = last.account("another device");
    last.write_held().expect("the disk takes it");
    drop((world, next, last));
    assert_eq!(World::open(&prog, &path, Ids::Seeded(2)).expect("it opens").account("another device"), person);
    let _ = std::fs::remove_dir_all(&base);
}

// A kiln that fires pots, each of which cools by a message of its own, and is then glazed by another.
const KILN: &str = "shared cooled = 0
shared glazed = 0

effect fire(pots: Int) {
  allow anyone
  for pot in 0..pots limit 20 {
    let sent = Id.new()
    after 0.ms cool(pot) key sent else nothing
  }
}

effect cool(pot: Int) {
  allow caller == clock
  cooled <- cooled + 1
  let sent = Id.new()
  after 0.ms glaze(pot) key sent else nothing
}

effect glaze(pot: Int) {
  allow caller == clock
  glazed <- glazed + 1
}
";

// A message to an effect of the log is delivered with the turn that sent it, and what it commits is written with the
// turn: its commit comes after the one that sent it, in a log that never holds the later of two events without the
// earlier. So a kiln that fires twelve pots changes the disk as often as one that fires two, whether one call fires
// them all or each has a call of its own in the turn: one write, and one wait for it, for the firing, the pots that
// cool, and the pots that are glazed.
#[test]
fn the_messages_a_turn_sends_to_its_own_log_are_written_with_the_turn() {
    let mut changes = Vec::new();
    for (calls, pots) in [(1, 2), (1, 12), (2, 1), (12, 1)] {
        let base = std::env::temp_dir().join(format!("skelpy-kiln-{calls}-{pots}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("a folder");
        let path = base.join("app.sky.log");
        let prog = compiled(KILN, &base);
        let mut world = World::open(&prog, &path, Ids::Seeded(3)).expect("made");
        world.logs.echo = false;
        world.hold_commits();
        for _ in 0..calls {
            assert!(world.call("fire", "potter", vec![Value::Int(pots)], None).ok());
        }
        assert_eq!(world.read("cooled"), Some(&Value::Int(0)), "no pot cools before the turn ends");
        refuse(None);
        world.write_held().expect("the turn is written");
        changes.push(steps());
        let all = Value::Int(calls * pots);
        assert_eq!((world.read("cooled"), world.read("glazed")), (Some(&all), Some(&all)));
        drop(world);
        let again = World::open(&prog, &path, Ids::Seeded(3)).expect("it opens");
        assert_eq!((again.read("cooled"), again.read("glazed")), (Some(&all), Some(&all)), "it is all on the disk");
        drop(again);
        let _ = std::fs::remove_dir_all(&base);
    }
    assert_eq!(changes, [2, 2, 2, 2], "the changes of the disk, for pots fired by one call and by a call each");
}
