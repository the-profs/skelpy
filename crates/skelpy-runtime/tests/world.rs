//! The world held to the record of what a runtime does with the programs of the conformance suite
//! (conformance/spec/world.jsonl), which the first build wrote and this one writes now: of each program that compiles,
//! a world of its seed with two windows, `anna`'s and `bruno`'s, asked what a server asks of it when its windows send
//! their frames, the calls of effects with arguments made at random from the kinds of their parameters, the clock
//! moved, a screen opened with arguments of its kinds, `back`, a value a window keeps set, a flow scrolled, a window
//! hidden and woken, and one connected again from a place in the log; after each, what it answered and what each
//! window was sent, and at the end the state and the events of the log. A value is written as its bytes in hex, and a
//! long one as its length and the start of its SHA-256. `SKELPY_WORLD=<part of a file>` replays the record of only the
//! programs it names, with what differs from it shown whole.

mod common;

use common::records::{conformance, ids, programs, random, seed_of, value_of};
use common::{WINDOWS, answered, event_value, step};
use skelpy_core::check::value_kind::type_of;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::Json;
use skelpy_core::value::{Value, codec, hex};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Ids, World};
use std::cell::RefCell;
use std::sync::Arc;

/// How many steps each program is asked, after its windows open.
const STEPS: usize = 40;
/// How far the clock is moved, when it is.
const MOVES: [i64; 4] = [1_000, 60_000, 3_600_000, 86_400_000];

// Every identity a value holds, so a call is often given one the state knows.
fn ids_in(value: &Value, into: &mut Vec<Value>) {
    let found = RefCell::new(Vec::new());
    let _ = value.any(&|item| {
        if matches!(item, Value::Id(_)) {
            found.borrow_mut().push(item.clone());
        }
        false
    });
    for id in found.into_inner() {
        if !into.contains(&id) {
            into.push(id);
        }
    }
}

fn bytes(value: &Value) -> Json {
    Json::Text(hex(&codec::encode(value).expect("a value")))
}

fn text(word: &str) -> Json {
    Json::Text(word.to_string())
}

// The record of one program: each step a line, drawn as the first build drew it, in one walk.
#[allow(clippy::too_many_lines)]
fn program_lines(file: &str, out: &mut String) {
    let path = conformance().join("cases").join(file);
    let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
    let dir = path.parent().expect("a folder");
    let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
    let Ok(prog) = resolve_program(&source, &DiskTree::new(dir), &entry, false).0 else { return };
    let prog = Arc::new(prog);
    let seed = seed_of(file);
    let mut world = World::new(prog.clone(), Ids::Seeded(seed));
    world.logs.echo = false;
    // Half the programs are run as `skelpy dev` runs them, whose patches say their cause.
    world.dev.causes = seed % 2 == 1;
    let mut draw = random(seed);
    let mut ids = ids();
    let mut ok = true;
    // A step asked, what it answered, and the frames it sent, as a line; false when it stopped, which ends the program.
    let mut run = |world: &mut World, ids: &mut Vec<Value>, asked: Vec<(&str, Json)>, gave_bool: bool| -> bool {
        let mut fields: Vec<(String, Json)> = vec![("file".into(), text(file))];
        fields.extend(asked.into_iter().map(|(key, value)| (key.to_string(), value)));
        let line = Json::Object(fields.clone());
        match step(world, &line) {
            Ok((gave, frames)) => {
                for frame in &frames {
                    ids_in(frame, ids);
                }
                let gave = match gave {
                    Some(said) if gave_bool => Json::Bool(said == "true"),
                    Some(said) => Json::Text(said),
                    None => Json::Null,
                };
                fields.push(("gave".into(), gave));
                fields.push(("frames".into(), Json::List(frames.iter().map(|frame| text(&answered(frame))).collect())));
                out.push_str(&Json::Object(fields).line());
                out.push('\n');
                true
            }
            Err(error) => {
                fields.push(("error".into(), Json::Text(error)));
                out.push_str(&Json::Object(fields).line());
                out.push('\n');
                false
            }
        }
    };
    for name in WINDOWS {
        ok = ok && run(&mut world, &mut ids, vec![("open", text(name))], false);
        if ok {
            let id = world.session(name, None);
            ids_in(&id, &mut ids);
        }
    }
    let count = |n: usize| u32::try_from(n).expect("a few");
    let effects: Vec<String> = prog.effects.keys().map(str::to_string).collect();
    let screens: Vec<String> = prog.screens.keys().map(str::to_string).collect();
    let everies: Vec<f64> = prog
        .everies
        .iter()
        .filter_map(|at| match &prog.item(*at).kind {
            ItemKind::Every(every) => Some(every.ms),
            _ => None,
        })
        .collect();
    let mut calls: u32 = 0;
    for _ in 0..STEPS {
        if !ok {
            break;
        }
        let who = WINDOWS[draw(count(WINDOWS.len())) as usize];
        let roll = draw(100);
        if roll < 55 && !effects.is_empty() {
            let effect = &effects[draw(count(effects.len())) as usize];
            let params = &prog.effect(effect).expect("an effect").params;
            // Each parameter is drawn, those after one of a kind not made too, as the first build drew them.
            let args: Vec<Option<Value>> =
                params.iter().map(|param| value_of(&prog, &param.ty, &mut draw, 0, &ids)).collect();
            let args: Option<Vec<Value>> = args.into_iter().collect();
            let Some(args) = args else { continue };
            // A call as a window makes it: with an id, which is sometimes one it sent before.
            let again = draw(4) == 0 && calls > 0;
            let id = if again {
                draw(calls) + 1
            } else {
                calls += 1;
                calls
            };
            ok = run(
                &mut world,
                &mut ids,
                vec![
                    ("call", text(effect)),
                    ("as", text(who)),
                    ("args", Json::List(args.iter().map(bytes).collect())),
                    ("id", text(&format!("c{id}"))),
                ],
                false,
            );
        } else if roll < 66 {
            // A move that runs the jobs of `every` a few thousand times at most, as a test moves its clock; while a job
            // of `after` waits, a second at most.
            #[allow(clippy::cast_precision_loss)]
            let runs =
                |ms: i64| everies.iter().map(|every| if *every > 0.0 { ms as f64 / every } else { 0.0 }).sum::<f64>();
            let waiting = world.jobs_waiting();
            let moves: Vec<i64> =
                MOVES.into_iter().filter(|ms| runs(*ms) <= 2_000.0 && (waiting == 0 || *ms <= 1_000)).collect();
            if moves.is_empty() {
                continue;
            }
            let ms = moves[draw(count(moves.len())) as usize];
            ok = run(&mut world, &mut ids, vec![("advance", Json::Int(ms))], false);
        } else if roll < 77 && !screens.is_empty() {
            let screen = &screens[draw(count(screens.len())) as usize];
            let params = &prog.screen(screen).expect("a screen").params;
            // Each parameter is drawn, those after one of a kind not made too, as the first build drew them.
            let args: Vec<Option<Value>> =
                params.iter().map(|param| value_of(&prog, &param.ty, &mut draw, 0, &ids)).collect();
            let args: Option<Vec<Value>> = args.into_iter().collect();
            let Some(args) = args else { continue };
            let tenant = if prog.tenant.is_some() && draw(2) == 0 {
                Some(ids[draw(count(ids.len())) as usize].clone())
            } else {
                None
            };
            let mut asked =
                vec![("go", text(screen)), ("as", text(who)), ("args", Json::List(args.iter().map(bytes).collect()))];
            if let Some(tenant) = &tenant {
                asked.push(("tenant", bytes(tenant)));
            }
            ok = run(&mut world, &mut ids, asked, true);
        } else if roll < 80 {
            ok = run(&mut world, &mut ids, vec![("back", text(who))], true);
        } else if roll < 88 {
            let screen = world.screen_name(who);
            let kept: Vec<(String, skelpy_core::check::types::Ty)> = prog
                .windows
                .get(&screen)
                .map(|names| names.iter().map(|(name, window)| (name.to_string(), window.ty.clone())).collect())
                .unwrap_or_default();
            if kept.is_empty() {
                continue;
            }
            let (name, ty) = &kept[draw(count(kept.len())) as usize];
            let value = type_of(ty, &skelpy_core::errors::Span::at(0, 0, None))
                .and_then(|ty| value_of(&prog, &ty, &mut draw, 0, &ids));
            let Some(value) = value else { continue };
            if world.window_value_error(who, name, &value).is_some() {
                continue;
            }
            ok = run(
                &mut world,
                &mut ids,
                vec![("assign", text(name)), ("as", text(who)), ("value", bytes(&value))],
                false,
            );
        } else if roll < 93 {
            let flows: Vec<String> = prog.flows.keys().map(str::to_string).collect();
            if flows.is_empty() {
                continue;
            }
            let flow = &flows[draw(count(flows.len())) as usize];
            let offset = [0, 1, 50, 100, 1000][draw(5) as usize];
            ok = run(
                &mut world,
                &mut ids,
                vec![("scroll", text(flow)), ("as", text(who)), ("offset", Json::Int(offset))],
                false,
            );
        } else if !world.is_awake(who) {
            // A window that wakes is sent what changed while it slept, and is there again for the others on its screen.
            ok = run(&mut world, &mut ids, vec![("resume", text(who))], false);
        } else if roll < 97 {
            // A window that hides is no longer there for the others on its screen.
            ok = run(&mut world, &mut ids, vec![("suspend", text(who))], false);
        } else {
            // A window that connects again, as after its connection dropped, from a place in the log it was sent.
            let cursor = draw(u32::try_from(world.seq() + 2).expect("a place"));
            ok = run(
                &mut world,
                &mut ids,
                vec![("reconnect", text(who)), ("cursor", Json::Int(i64::from(cursor)))],
                false,
            );
        }
    }
    let state = prog
        .shared
        .keys()
        .filter_map(|name| world.read(name).map(|value| (name.to_string(), text(&answered(value)))))
        .collect();
    let events = world.log().iter().map(|event| text(&answered(&event_value(event)))).collect();
    let last = Json::Object(vec![
        ("file".into(), text(file)),
        ("state".into(), Json::Object(state)),
        ("events".into(), Json::List(events)),
    ]);
    out.push_str(&last.line());
    out.push('\n');
}

fn world_record() -> String {
    let mut out = String::new();
    for file in programs() {
        program_lines(&file, &mut out);
    }
    out
}

#[test]
fn the_world_does_what_the_record_says() {
    if std::env::var("SKELPY_WORLD").is_ok() {
        // The programs named, replayed step by step, with the first that differs said whole.
        let mut wrong: Vec<String> = Vec::new();
        for recorded in &common::recorded() {
            let mut world = World::new(recorded.prog.clone(), Ids::Seeded(recorded.seed));
            world.logs.echo = false;
            world.dev.causes = recorded.seed % 2 == 1;
            wrong.extend(common::replay(&mut world, recorded));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        return;
    }
    common::records::hold("world.jsonl", &world_record());
}
