//! The hidden checks of the measure in Skelpy (docs/measure.md): `skelpy-measure <task> <folder>` compiles the program
//! of the folder, `app.sky`, runs it as a world, and checks it as the task says, calling its effects as people and as
//! the operator and reading what each window is sent. It prints one line of JSON, `{"compiles": true, "checks": [...]}`,
//! each check with its name, whether it holds, whether it is of a leak, and why it could not run; a program that does
//! not compile runs no check. The names of the checks are those of `measure/tasks.json`, which the checks of
//! TypeScript share, so the two columns of the table count the same things.

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use skelpy_core::package::Failure;
use skelpy_core::package::read::resolve_program;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Ids, Outcome, World};

const TASKS: &str = include_str!("../../tasks.json");

/// A check of a task: what it calls and reads of the world, and whether it holds; a reason when it could not run.
type Body<'a> = Box<dyn FnMut(&mut World) -> Result<bool, String> + 'a>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [task, dir] = args.as_slice() else {
        eprintln!("usage: skelpy-measure <task> <folder>");
        return ExitCode::from(2);
    };
    let names = match names_of(task) {
        Ok(names) => names,
        Err(said) => {
            eprintln!("{said}");
            return ExitCode::from(2);
        }
    };
    let made = match world(Path::new(dir)) {
        Ok(mut world) => {
            let checks = checks(task, &names, &mut world);
            vec![("compiles".to_string(), Json::Bool(true)), ("checks".to_string(), Json::List(checks))]
        }
        Err(why) => vec![
            ("compiles".to_string(), Json::Bool(false)),
            ("why".to_string(), Json::Text(why)),
            ("checks".to_string(), Json::List(Vec::new())),
        ],
    };
    println!("{}", Json::Object(made).line());
    ExitCode::SUCCESS
}

// The checks of a task, by their names, and whether each is of a leak.
fn names_of(task: &str) -> Result<Vec<(String, bool)>, String> {
    let tasks = parse_json(TASKS).map_err(|why| format!("measure/tasks.json: {why}"))?;
    let field = |json: &Json, name: &str| match json {
        Json::Object(fields) => fields.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone()),
        _ => None,
    };
    let Some(Json::List(all)) = field(&tasks, "tasks") else { return Err("measure/tasks.json has no tasks".into()) };
    let Some(one) = all.iter().find(|one| field(one, "id") == Some(Json::Text(task.to_string()))) else {
        return Err(format!("no task {task}"));
    };
    let Some(Json::List(checks)) = field(one, "checks") else { return Err(format!("{task} has no checks")) };
    Ok(checks
        .iter()
        .map(|check| {
            let name = match field(check, "name") {
                Some(Json::Text(name)) => name,
                _ => String::new(),
            };
            (name, field(check, "leak") == Some(Json::Bool(true)))
        })
        .collect())
}

// The program of a folder, run as a world: what does not compile is said by its first mistake.
fn world(dir: &Path) -> Result<World, String> {
    let source = std::fs::read_to_string(dir.join("app.sky")).map_err(|err| format!("app.sky: {err}"))?;
    let (program, _) = resolve_program(&source, &DiskTree::new(dir), "app.sky", false);
    let program = program.map_err(|failure| match failure {
        Failure::Mistake(mistake) => mistake.to_string().lines().next().unwrap_or_default().to_string(),
        Failure::Said(said) => said,
    })?;
    Ok(World::new(Arc::new(program), Ids::Seeded(1)))
}

// Each check of a task, run in the order the task gives them on one world, so each reads what the ones before it did.
// One that stops, or that the program makes the world stop in, fails with the reason.
fn checks(task: &str, names: &[(String, bool)], world: &mut World) -> Vec<Json> {
    let bodies = match task {
        "stock" => stock(),
        "bookings" => bookings(world),
        "notes" => notes(world),
        _ => Vec::new(),
    };
    let mut bodies: Vec<(&str, Body)> = bodies;
    names
        .iter()
        .map(|(name, leak)| {
            let held = match bodies.iter_mut().find(|(body, _)| body == name) {
                Some((_, body)) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(world)))
                    .unwrap_or_else(|_| Err("the world stopped".to_string())),
                None => Err(format!("the checks of {task} have none named {name}")),
            };
            let mut fields =
                vec![("name".to_string(), Json::Text(name.clone())), ("ok".to_string(), Json::Bool(held == Ok(true)))];
            if *leak {
                fields.push(("leak".to_string(), Json::Bool(true)));
            }
            if let Err(detail) = held {
                fields.push(("detail".to_string(), Json::Text(detail)));
            }
            Json::Object(fields)
        })
        .collect()
}

fn int(n: i64) -> Value {
    Value::Int(n)
}

fn text(s: &str) -> Value {
    Value::text(s)
}

// A call as a person.
fn call(world: &mut World, effect: &str, who: &str, args: Vec<Value>) -> Outcome {
    world.call(effect, who, args, None)
}

// A call as the operator.
fn operator(world: &mut World, effect: &str, args: Vec<Value>) -> Outcome {
    let id = world.operator_id().clone();
    world.call(effect, "operator", args, Some(id))
}

// A shared value as it reads, `0`; empty when the program has none of that name.
fn read(world: &World, name: &str) -> String {
    world.read(name).map(Value::show).unwrap_or_default()
}

// What a person's window holds, as text, to look for what must not be there.
fn seen(world: &mut World, who: &str) -> Result<String, String> {
    world.session(who, None);
    world.snapshot(who, true).map(|value| value.show()).map_err(|thrown| thrown.said().to_string())
}

fn stock<'a>() -> Vec<(&'static str, Body<'a>)> {
    vec![
        (
            "ten are sold, and the eleventh is refused",
            Box::new(|world: &mut World| {
                let sold: Vec<bool> = (0..11).map(|i| call(world, "buy", &format!("p{i}"), Vec::new()).ok()).collect();
                Ok(sold.iter().filter(|ok| **ok).count() == 10 && !sold[10] && read(world, "stock") == "0")
            }),
        ),
        (
            "only the owner restocks",
            Box::new(|world: &mut World| {
                Ok(!call(world, "restock", "anna", vec![int(5)]).ok()
                    && operator(world, "restock", vec![int(5)]).ok()
                    && read(world, "stock") == "5")
            }),
        ),
        (
            "a restock of nothing is refused",
            Box::new(|world: &mut World| Ok(!operator(world, "restock", vec![int(0)]).ok())),
        ),
    ]
}

fn bookings<'a>(world: &mut World) -> Vec<(&'static str, Body<'a>)> {
    let opened = operator(world, "open_slot", vec![text("19:00"), int(4)]);
    let slot = match &opened {
        Outcome::Done(id) => id.clone(),
        _ => Value::Id([0; 16]),
    };
    // The seats left of the slot, as its row reads.
    let left = |world: &World| match world.read("slots") {
        Some(Value::List(rows)) => rows.iter().next().map(Value::show).unwrap_or_default().contains("seats_left: 2"),
        _ => false,
    };
    call(world, "book", "anna", vec![slot.clone(), int(2), text("Anna Rossi"), text("555 0101")]);
    let again = slot.clone();
    vec![
        (
            "only the owner opens a slot",
            Box::new(move |world: &mut World| {
                Ok(opened.ok() && !call(world, "open_slot", "bruno", vec![text("21:00"), int(4)]).ok())
            }),
        ),
        ("a booking takes its seats", Box::new(move |world: &mut World| Ok(left(world)))),
        (
            "a booking with too few seats left takes none",
            Box::new(move |world: &mut World| {
                call(world, "book", "bruno", vec![slot.clone(), int(3), text("Bruno Bianchi"), text("555 0202")]);
                Ok(left(world))
            }),
        ),
        (
            "a party of nine is refused",
            Box::new(move |world: &mut World| {
                call(world, "book", "carla", vec![again.clone(), int(9), text("Carla"), text("555 0303")]);
                Ok(left(world))
            }),
        ),
        (
            "a guest sees their own name and phone",
            Box::new(|world: &mut World| Ok(seen(world, "anna")?.contains("555 0101"))),
        ),
        (
            "another guest's window never holds a guest's name or phone",
            Box::new(|world: &mut World| {
                let theirs = seen(world, "bruno")?;
                Ok(!theirs.contains("555 0101") && !theirs.contains("Anna Rossi"))
            }),
        ),
    ]
}

// Everything the program keeps: each shared value as it reads, and each event of its log.
fn kept(world: &World) -> String {
    let mut out = String::new();
    for name in world.program().shared.keys() {
        out.push_str(&read(world, name));
        out.push('\n');
    }
    for event in world.log() {
        for value in [&event.args, &event.writes, &event.result, &event.schedule] {
            out.push_str(&value.show());
            out.push('\n');
        }
    }
    out
}

fn notes<'a>(world: &mut World) -> Vec<(&'static str, Body<'a>)> {
    call(world, "add_note", "anna", vec![text("plan for tuesday")]);
    call(world, "add_note", "bruno", vec![text("buy milk")]);
    vec![
        (
            "a person sees their own notes",
            Box::new(|world: &mut World| Ok(seen(world, "anna")?.contains("plan for tuesday"))),
        ),
        ("the count is public", Box::new(|world: &mut World| Ok(read(world, "notes_count") == "2"))),
        (
            "nobody else's window holds a note",
            Box::new(|world: &mut World| Ok(!seen(world, "bruno")?.contains("plan for tuesday"))),
        ),
        (
            "a person forgotten is gone from what the app keeps, and the count stays",
            Box::new(|world: &mut World| {
                let done = call(world, "forget_me", "anna", Vec::new()).ok();
                Ok(done
                    && !kept(world).contains("plan for tuesday")
                    && seen(world, "bruno")?.contains("buy milk")
                    && read(world, "notes_count") == "2")
            }),
        ),
    ]
}
