//! The world held to what the runtime of the TypeScript build does (conformance/spec/world.jsonl): of each program of
//! the conformance suite that compiles, a world with two windows, asked what a server asks of it when its windows send
//! their frames, in the record's order, and held to what each step answered, to what each window was sent after it,
//! and at the end to the state and the events of the log. A step that differs ends the program's replay, since the
//! steps after it build on it; `bun scripts/world.ts --show <file>` shows what the first build gave, whole.
//! `SKELPY_WORLD=<part of a file>` replays only the programs it names, with what differs shown whole, and
//! `SKELPY_WORLD_HEX=<path>` writes there the bytes of the first frame that differs.

use skelpy_core::hash::Sha256;
use skelpy_core::log::event::{Event, record};
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::Source;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec, hex};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::Path;
use std::sync::Arc;

const WINDOWS: [&str; 2] = ["anna", "bruno"];

fn field<'j>(line: &'j Json, name: &str) -> Option<&'j Json> {
    let Json::Object(fields) = line else { return None };
    fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

fn text<'j>(line: &'j Json, name: &str) -> Option<&'j str> {
    match field(line, name) {
        Some(Json::Text(text)) => Some(text),
        _ => None,
    }
}

fn value_of(hex_text: &str) -> Value {
    let bytes: Vec<u8> =
        (0..hex_text.len()).step_by(2).map(|at| u8::from_str_radix(&hex_text[at..at + 2], 16).expect("hex")).collect();
    codec::decode(&bytes).expect("a value")
}

fn values(line: &Json, name: &str) -> Vec<Value> {
    match field(line, name) {
        Some(Json::List(items)) => items
            .iter()
            .map(|item| match item {
                Json::Text(bytes) => value_of(bytes),
                _ => panic!("a value as its bytes"),
            })
            .collect(),
        _ => Vec::new(),
    }
}

// What a step answered, as the record writes it: its bytes, or a long one by its length and the start of its hash.
fn answered(value: &Value) -> String {
    let bytes = codec::encode(value).expect("a value that is written");
    if bytes.len() <= 64 {
        return hex(&bytes);
    }
    let mut hash = Sha256::new();
    hash.update(&bytes);
    format!("{}:{}", bytes.len(), &hex(&hash.finish())[..24])
}

fn outcome_value(outcome: &Outcome) -> Value {
    match outcome {
        Outcome::Done(result) => record(vec![("k", Value::text("done")), ("result", result.clone())]),
        Outcome::Waiting => record(vec![("k", Value::text("waiting"))]),
        Outcome::Rejected(reject) => {
            record(vec![("k", Value::text("rejected")), ("reject", Value::text(reject.as_str()))])
        }
        Outcome::Failed(failure) => {
            record(vec![("k", Value::text("failed")), ("failure", Value::text(failure.as_str()))])
        }
    }
}

fn event_value(event: &Event) -> Value {
    record(vec![
        ("seq", Value::Int(event.seq)),
        ("time", Value::Int(event.time)),
        ("caller", event.caller.clone()),
        ("name", Value::text(event.name.as_str())),
        ("args", event.args.clone()),
        ("result", event.result.clone()),
        ("writes", event.writes.clone()),
        ("schedule", event.schedule.clone()),
        ("call", Value::text(event.call.as_str())),
    ])
}

// The frames of every awake window, as the server sends them after a commit: each window's patch, in their order.
fn patches(world: &mut World) -> Result<Vec<Value>, String> {
    world.fanout(|world| {
        let mut out = Vec::new();
        for name in WINDOWS {
            if world.is_awake(name) {
                out.push(world.snapshot(name, false).map_err(|thrown| thrown.said().to_string())?);
            }
        }
        Ok(out)
    })
}

// The patches of the awake windows on a screen, as the server sends them when who is there changed.
fn on_screen(world: &mut World, screen: &str) -> Result<Vec<Value>, String> {
    world.fanout(|world| {
        let mut out = Vec::new();
        for name in WINDOWS {
            if world.is_awake(name) && world.screen_name(name) == screen {
                out.push(world.snapshot(name, false).map_err(|thrown| thrown.said().to_string())?);
            }
        }
        Ok(out)
    })
}

// A window is there again for the others on its screen.
fn arrived(world: &mut World, who: &str) -> Result<Vec<Value>, String> {
    let screen = world.screen_name(who);
    world.presence_moved(&[screen.as_str().into()]);
    on_screen(world, &screen)
}

fn tells(world: &mut World) -> Vec<Value> {
    world
        .take_tells()
        .into_iter()
        .map(|told| {
            record(vec![
                ("k", Value::text("tell")),
                ("op", Value::text(told.op.as_str())),
                ("arg", Value::text(told.arg.as_str())),
                ("args", Value::List(told.args.into())),
                ("who", Value::text(&*told.who)),
            ])
        })
        .collect()
}

// A step of the record run: what it answered, and the frames it sent.
fn step(world: &mut World, line: &Json) -> Result<(Option<String>, Vec<Value>), String> {
    let said = |thrown: skelpy_runtime::world::Thrown| thrown.said().to_string();
    if let Some(name) = text(line, "open") {
        let id = world.session(name, None);
        return Ok((Some(answered(&id)), vec![world.snapshot(name, true).map_err(said)?]));
    }
    if let Some(effect) = text(line, "call") {
        let who = text(line, "as").expect("who calls");
        let before = world.log().len();
        let (outcome, kept) = world.window_call(effect, who, values(line, "args"), text(line, "id"));
        let mut frames = if world.log().len() == before { Vec::new() } else { patches(world)? };
        frames.extend(tells(world));
        if outcome.ok() {
            let held = world.log().len();
            world.unlock(kept);
            if world.log().len() != held {
                frames.extend(patches(world)?);
            }
        }
        return Ok((Some(answered(&outcome_value(&outcome))), frames));
    }
    if let Some(Json::Int(ms)) = field(line, "advance") {
        let before = world.log().len();
        world.advance(*ms).map_err(said)?;
        let mut frames = if world.log().len() == before { Vec::new() } else { patches(world)? };
        frames.extend(tells(world));
        return Ok((None, frames));
    }
    if let Some(screen) = text(line, "go") {
        let who = text(line, "as").expect("who goes");
        let tenant = text(line, "tenant").map(value_of);
        let moved = world.go(who, screen, values(line, "args"), true, tenant).map_err(said)?;
        return Ok((Some(moved.to_string()), vec![world.snapshot(who, moved).map_err(said)?]));
    }
    if let Some(who) = text(line, "back") {
        let moved = world.back(who).map_err(said)?;
        return Ok((Some(moved.to_string()), vec![world.snapshot(who, true).map_err(said)?]));
    }
    if let Some(name) = text(line, "assign") {
        let who = text(line, "as").expect("whose window");
        world.set_local(who, name, value_of(text(line, "value").expect("a value"))).map_err(said)?;
        let frames = if world.has_presence(who, name) {
            patches(world)?
        } else {
            vec![world.snapshot(who, false).map_err(said)?]
        };
        return Ok((None, frames));
    }
    if let Some(flow) = text(line, "scroll") {
        let who = text(line, "as").expect("whose window");
        let Some(Json::Int(offset)) = field(line, "offset") else { panic!("an offset") };
        world.set_scroll(who, flow, *offset).map_err(said)?;
        return Ok((None, vec![world.snapshot(who, false).map_err(said)?]));
    }
    if let Some(who) = text(line, "suspend") {
        world.suspend(who);
        let screen = world.screen_name(who);
        return Ok((None, on_screen(world, &screen)?));
    }
    if let Some(who) = text(line, "resume") {
        let sent = world.resume(who).map_err(said)?;
        return Ok((Some(answered(&sent)), arrived(world, who)?));
    }
    if let Some(who) = text(line, "reconnect") {
        let Some(Json::Int(cursor)) = field(line, "cursor") else { panic!("a place in the log") };
        let sent = world.reconnect(who, *cursor).map_err(said)?;
        world.mark_caught_up(who);
        return Ok((Some(answered(&sent)), arrived(world, who)?));
    }
    panic!("a step the record does not know")
}

fn gave_of(line: &Json) -> Option<String> {
    match field(line, "gave") {
        Some(Json::Text(text)) => Some(text.clone()),
        Some(Json::Bool(v)) => Some(v.to_string()),
        _ => None,
    }
}

// Long frames are cut, unless one program is asked for, `SKELPY_WORLD=<part of its file>`, which shows them whole.
fn clip(text: &str) -> String {
    if text.len() > 600 && std::env::var("SKELPY_WORLD").is_err() {
        format!("{}...", &text[..text.floor_char_boundary(600)])
    } else {
        text.to_string()
    }
}

// Whether the frames a step sent are those the record says, and where they first differ.
fn frames_differ(place: &str, line: &Json, frames: &[Value]) -> Option<String> {
    let want: Vec<String> = match field(line, "frames") {
        Some(Json::List(items)) => items
            .iter()
            .map(|item| match item {
                Json::Text(text) => text.clone(),
                _ => String::new(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let got: Vec<String> = frames.iter().map(answered).collect();
    if got == want {
        return None;
    }
    let first = got.iter().zip(&want).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
    if let (Ok(path), Some(frame)) = (std::env::var("SKELPY_WORLD_HEX"), frames.get(first)) {
        std::fs::write(path, hex(&codec::encode(frame).expect("a frame"))).expect("written");
    }
    Some(format!(
        "{place}: sends {} frames where the first build sends {}, the first different the {}th: {}",
        got.len(),
        want.len(),
        first + 1,
        clip(&frames.get(first).map(Value::show).unwrap_or_default())
    ))
}

#[test]
#[allow(clippy::too_many_lines)]
fn the_world_does_what_the_record_says() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let record_text = std::fs::read_to_string(root.join("spec/world.jsonl")).expect("the record");
    let only = std::env::var("SKELPY_WORLD").ok();
    let mut wrong: Vec<String> = Vec::new();
    let mut programs = 0;
    let mut current: Option<(String, World, usize)> = None;
    let mut broken: Option<String> = None;
    let mut waiting = 0;
    // The program set aside now.
    let mut waits: Option<String> = None;
    for line in record_text.lines().filter(|line| !line.is_empty()) {
        let line = parse_json(line).expect("a line of JSON");
        let file = text(&line, "file").expect("a file").to_string();
        if only.as_ref().is_some_and(|only| !file.contains(only.as_str())) {
            continue;
        }
        if waits.as_deref() == Some(file.as_str()) {
            continue;
        }
        if current.as_ref().is_none_or(|(held, _, _)| *held != file) {
            broken = None;
            programs += 1;
            let path = root.join("cases").join(&file);
            let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
            let dir = path.parent().expect("a folder");
            let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
            let prog = resolve_program(&source, &DiskTree::new(dir), &entry, false)
                .0
                .unwrap_or_else(|err| panic!("{file} compiles in the first build and not here: {err:?}"));
            // A program that reaches a database, a model, or a service waits for them (roadmap step B7).
            if prog.secrets().any(|secret| !matches!(secret.source, Source::Env)) {
                waiting += 1;
                waits = Some(file.clone());
                continue;
            }
            // The seed the record's world was made with, from the file's name.
            let seed = file.bytes().fold(0u32, |seed, byte| seed.wrapping_mul(31).wrapping_add(u32::from(byte)));
            let mut world = World::new(Arc::new(prog), Ids::Seeded(seed));
            world.logs.echo = false;
            world.dev.causes = seed % 2 == 1;
            current = Some((file.clone(), world, 0));
        }
        if broken.is_some() {
            continue;
        }
        let (_, world, at) = current.as_mut().expect("a world");
        *at += 1;
        let place = format!("{file} step {at}");
        if let Some(Json::Object(state)) = field(&line, "state") {
            for (name, want) in state {
                let Json::Text(want) = want else { continue };
                let got = world.read(name).map_or_else(|| "missing".to_string(), answered);
                if got != *want {
                    broken = Some(format!("{place}: {name} is {got}, the first build has {want}"));
                    break;
                }
            }
            if broken.is_none()
                && let Some(Json::List(events)) = field(&line, "events")
            {
                let got: Vec<String> = world.log().iter().map(|event| answered(&event_value(event))).collect();
                let want: Vec<String> = events
                    .iter()
                    .map(|event| match event {
                        Json::Text(text) => text.clone(),
                        _ => String::new(),
                    })
                    .collect();
                if got != want {
                    let first = got.iter().zip(&want).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
                    let shown = world.log().get(first).map(|event| event_value(event).show()).unwrap_or_default();
                    broken = Some(format!(
                        "{place}: {} events where the first build has {}, the first different the {}th: {}",
                        got.len(),
                        want.len(),
                        first + 1,
                        clip(&shown)
                    ));
                }
            }
        } else {
            let want_error = text(&line, "error");
            match (step(world, &line), want_error) {
                (Err(error), None) => broken = Some(format!("{place}: stops with {error}")),
                (Ok(_), Some(error)) => {
                    broken = Some(format!("{place}: goes on, where the first build stops with {error}"));
                }
                (Err(_), Some(_)) => {}
                (Ok((gave, frames)), None) => {
                    broken = if gave == gave_of(&line) {
                        frames_differ(&place, &line, &frames)
                    } else {
                        Some(format!("{place}: gives {gave:?}, the first build {:?}", gave_of(&line)))
                    };
                }
            }
        }
        if let Some(why) = &broken {
            // What the server's log said last, which often says why.
            let said = world.logs.lines.last().map_or(String::new(), |line| format!(" (the log: {line})"));
            wrong.push(format!("{why}{said}"));
        }
    }
    assert!(programs > 0, "the record has programs");
    eprintln!("{programs} programs, {waiting} of them set aside until databases, models, and services are (B7)");
    assert!(
        wrong.is_empty(),
        "{} of {programs} programs differ:\n{}",
        wrong.len(),
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}
