//! What the tests of the world share: the record of what the first build does with the programs of the cases
//! (conformance/spec/world.jsonl), read by program, and each of its steps asked of a world and held to what the record
//! says. `SKELPY_WORLD=<part of a file>` replays only the programs it names, with what differs shown whole, and
//! `SKELPY_WORLD_HEX=<path>` writes there the bytes of the first frame that differs.

#![allow(dead_code)]

use skelpy_core::check::program::Program;
use skelpy_core::hash::Sha256;
use skelpy_core::log::event::{Event, record};
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::Source;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec, hex};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Outcome, World};
use std::path::Path;
use std::sync::Arc;

/// The windows of each world of the record.
pub const WINDOWS: [&str; 2] = ["anna", "bruno"];

/// A program of the record, with its steps.
pub struct Recorded {
    /// Its file, from the folder of the cases.
    pub file: String,
    pub prog: Arc<Program>,
    /// The seed its world was made with, from the file's name.
    pub seed: u32,
    pub lines: Vec<Json>,
    /// Whether it reaches a database, a model, or a service beyond the stand-ins in memory, which wait for the rest of
    /// step B7.
    pub waits: bool,
}

/// The programs of the record, those `SKELPY_WORLD` names when it is set.
pub fn recorded() -> Vec<Recorded> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let text = std::fs::read_to_string(root.join("spec/world.jsonl")).expect("the record");
    let only = std::env::var("SKELPY_WORLD").ok();
    let mut out: Vec<Recorded> = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let line = parse_json(line).expect("a line of JSON");
        let file = text_field(&line, "file").expect("a file").to_string();
        if only.as_ref().is_some_and(|only| !file.contains(only.as_str())) {
            continue;
        }
        if out.last().is_some_and(|last| last.file == file) {
            out.last_mut().expect("a program").lines.push(line);
            continue;
        }
        let path = root.join("cases").join(&file);
        let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
        let dir = path.parent().expect("a folder");
        let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
        let prog = resolve_program(&source, &DiskTree::new(dir), &entry, false)
            .0
            .unwrap_or_else(|err| panic!("{file} compiles in the first build and not here: {err:?}"));
        let seed = file.bytes().fold(0u32, |seed, byte| seed.wrapping_mul(31).wrapping_add(u32::from(byte)));
        let waits = reaches_beyond(&prog);
        out.push(Recorded { file, prog: Arc::new(prog), seed, lines: vec![line], waits });
    }
    out
}

/// Whether a program reaches a database, a model, or a service beyond the stand-ins in memory, which waits for the
/// rest of step B7.
pub fn reaches_beyond(prog: &Program) -> bool {
    prog.secrets().any(|secret| match secret.source {
        Source::Env | Source::Connect | Source::Sqlite => false,
        Source::Model | Source::Http => !secret.address.as_deref().unwrap_or("").starts_with("memory://"),
        Source::Postgres | Source::Mysql => true,
    })
}

fn text_field<'j>(line: &'j Json, name: &str) -> Option<&'j str> {
    match line {
        Json::Object(fields) => fields.iter().find(|(key, _)| key == name).and_then(|(_, value)| match value {
            Json::Text(text) => Some(text.as_str()),
            _ => None,
        }),
        _ => None,
    }
}

/// The steps of a program asked of a world, as the record asks them: the first that differs from what the record
/// says, and why, or none. A step that differs ends the replay, since the steps after it build on it.
pub fn replay(world: &mut World, recorded: &Recorded) -> Option<String> {
    for (at, line) in recorded.lines.iter().enumerate() {
        let place = format!("{} step {}", recorded.file, at + 1);
        let why = if let Some(Json::Object(_)) = field(line, "state") {
            state_differs(&place, world, line)
        } else {
            step_differs(&place, world, line)
        };
        if let Some(why) = why {
            // What the server's log said last, which often says why.
            let said = world.logs.lines.last().map_or(String::new(), |line| format!(" (the log: {line})"));
            return Some(format!("{why}{said}"));
        }
    }
    None
}

fn state_differs(place: &str, world: &World, line: &Json) -> Option<String> {
    let Some(Json::Object(state)) = field(line, "state") else { return None };
    for (name, want) in state {
        let Json::Text(want) = want else { continue };
        let got = world.read(name).map_or_else(|| "missing".to_string(), answered);
        if got != *want {
            return Some(format!("{place}: {name} is {got}, the first build has {want}"));
        }
    }
    let Some(Json::List(events)) = field(line, "events") else { return None };
    let got: Vec<String> = world.log().iter().map(|event| answered(&event_value(event))).collect();
    let want: Vec<String> = events
        .iter()
        .map(|event| match event {
            Json::Text(text) => text.clone(),
            _ => String::new(),
        })
        .collect();
    if got == want {
        return None;
    }
    let first = got.iter().zip(&want).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
    let shown = world.log().get(first).map(|event| event_value(event).show()).unwrap_or_default();
    Some(format!(
        "{place}: {} events where the first build has {}, the first different the {}th: {}",
        got.len(),
        want.len(),
        first + 1,
        clip(&shown)
    ))
}

fn step_differs(place: &str, world: &mut World, line: &Json) -> Option<String> {
    match (step(world, line), text(line, "error")) {
        (Err(error), None) => Some(format!("{place}: stops with {error}")),
        (Ok(_), Some(error)) => Some(format!("{place}: goes on, where the first build stops with {error}")),
        (Err(_), Some(_)) => None,
        (Ok((gave, frames)), None) => {
            if gave == gave_of(line) {
                frames_differ(place, line, &frames)
            } else {
                Some(format!("{place}: gives {gave:?}, the first build {:?}", gave_of(line)))
            }
        }
    }
}

pub fn field<'j>(line: &'j Json, name: &str) -> Option<&'j Json> {
    let Json::Object(fields) = line else { return None };
    fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

pub fn text<'j>(line: &'j Json, name: &str) -> Option<&'j str> {
    match field(line, name) {
        Some(Json::Text(text)) => Some(text),
        _ => None,
    }
}

pub fn value_of(hex_text: &str) -> Value {
    let bytes: Vec<u8> =
        (0..hex_text.len()).step_by(2).map(|at| u8::from_str_radix(&hex_text[at..at + 2], 16).expect("hex")).collect();
    codec::decode(&bytes).expect("a value")
}

pub fn values(line: &Json, name: &str) -> Vec<Value> {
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
pub fn answered(value: &Value) -> String {
    let bytes = codec::encode(value).expect("a value that is written");
    if bytes.len() <= 64 {
        return hex(&bytes);
    }
    let mut hash = Sha256::new();
    hash.update(&bytes);
    format!("{}:{}", bytes.len(), &hex(&hash.finish())[..24])
}

pub fn outcome_value(outcome: &Outcome) -> Value {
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

pub fn event_value(event: &Event) -> Value {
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
pub fn patches(world: &mut World) -> Result<Vec<Value>, String> {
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
pub fn on_screen(world: &mut World, screen: &str) -> Result<Vec<Value>, String> {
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
pub fn arrived(world: &mut World, who: &str) -> Result<Vec<Value>, String> {
    let screen = world.screen_name(who);
    world.presence_moved(&[screen.as_str().into()]);
    on_screen(world, &screen)
}

pub fn tells(world: &mut World) -> Vec<Value> {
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
pub fn step(world: &mut World, line: &Json) -> Result<(Option<String>, Vec<Value>), String> {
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

pub fn gave_of(line: &Json) -> Option<String> {
    match field(line, "gave") {
        Some(Json::Text(text)) => Some(text.clone()),
        Some(Json::Bool(v)) => Some(v.to_string()),
        _ => None,
    }
}

// Long frames are cut, unless one program is asked for, `SKELPY_WORLD=<part of its file>`, which shows them whole.
pub fn clip(text: &str) -> String {
    if text.len() > 600 && std::env::var("SKELPY_WORLD").is_err() {
        format!("{}...", &text[..text.floor_char_boundary(600)])
    } else {
        text.to_string()
    }
}

// Whether the frames a step sent are those the record says, and where they first differ.
pub fn frames_differ(place: &str, line: &Json, frames: &[Value]) -> Option<String> {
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
