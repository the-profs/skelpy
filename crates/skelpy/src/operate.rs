//! The operator's commands that reach a server (docs/spec/protocols.md, "The operator"): `call`, through the server
//! that holds the log, or one at another address signed with the operator's key, or on the log itself when none holds
//! it; `operator link` and `unlink`; and `why`, which reads what the log says made a value.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{compiled, entry_of};
use skelpy_core::check::program::Program;
use skelpy_core::check::value_kind::words_args;
use skelpy_core::errors::suggest::nearest;
use skelpy_core::log::event::record;
use skelpy_core::log::why::why_history;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec, hex};
use skelpy_runtime::log::lock::holder;
use skelpy_runtime::outside::http::post;
use skelpy_runtime::world::operator::operator_text;
use skelpy_runtime::world::serve::wall_clock;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How long a command waits for the server it asks.
const ASK: Duration = Duration::from_secs(30);

/// What the operator's route answered: its JSON, by its fields.
struct Answered(Vec<(String, Json)>);

impl Answered {
    fn text(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(held, _)| held == name).and_then(|(_, value)| match value {
            Json::Text(text) => Some(text.as_str()),
            _ => None,
        })
    }

    fn int(&self, name: &str) -> Option<i64> {
        self.0.iter().find(|(held, _)| held == name).and_then(|(_, value)| match value {
            Json::Int(n) => Some(*n),
            _ => None,
        })
    }

    fn ok(&self) -> bool {
        self.0.iter().any(|(name, value)| name == "ok" && *value == Json::Bool(true))
    }
}

// One request to the operator's route of the server that holds a log on this machine, with the token of its holder:
// none when no server holds it. A refusal of the route is a mistake that says it; an outcome, refused by the program or
// not, is the answer.
fn ask_local(log: &str, asked: &Value) -> Result<Option<Answered>, String> {
    let Some(held) = holder(Path::new(log)) else { return Ok(None) };
    let (Some(port), Some(token)) = (held.port, held.token) else {
        return Err(format!("{log} is open in process {}; try again when it is done", held.pid));
    };
    let body = codec::encode(asked).map_err(|_| "the call is too large".to_string())?;
    let address = format!("http://127.0.0.1:{port}/operator");
    let answer = post(&address, &[("x-skelpy-operator", &token)], body, ASK)
        .map_err(|why| format!("the server in process {} did not answer: {why}", held.pid))?;
    read_answer(answer, &format!("the server in process {}", held.pid)).map(Some)
}

fn read_answer((status, text): (u16, String), who: &str) -> Result<Answered, String> {
    let answer = match parse_json(&text) {
        Some(Json::Object(fields)) => Some(Answered(fields)),
        // A refusal of the route is a word, not JSON.
        _ => None,
    };
    match answer {
        Some(answer) if (200..300).contains(&status) => Ok(answer),
        Some(answer) => Err(answer.text("failure").map_or_else(|| format!("{who} refused: {status}"), str::to_string)),
        None => Err(format!("{who} refused: {status}")),
    }
}

// A call's outcome, said: refused, what it says, on standard error; done, `done` and what the effect gave back on a
// line of its own, as the next call takes it.
fn said(ok: bool, failure: Option<&str>, result: Option<&str>, done: &str) -> End {
    if !ok {
        eprintln!("{}", failure.unwrap_or("failed"));
        return End::Code(1);
    }
    println!("{done}");
    if let Some(result) = result.filter(|result| !result.is_empty()) {
        println!("{result}");
    }
    End::Code(0)
}

fn said_answer(answer: &Answered, done: &str) -> End {
    said(answer.ok(), answer.text("failure").or_else(|| answer.text("reject")), answer.text("result"), done)
}

fn program(given: &str) -> Result<(String, Arc<Program>), End> {
    let sky = entry_of(given).map_err(End::Failed)?;
    let prog = compiled(&sky, false)?;
    Ok((sky, Arc::new(prog)))
}

/// A person or an organisation, by the 32 hex digits of their Id, and nothing near it: a wrong one would be someone
/// else.
fn id_from_hex(text: &str) -> Result<Value, String> {
    if text.len() == 32
        && text.bytes().all(|b| b.is_ascii_hexdigit())
        && let Some(id) = Value::id_of_hex(&text.to_ascii_lowercase())
    {
        return Ok(id);
    }
    Err(format!("{text} is not an Id, which is 32 hex digits"))
}

/// Runs `skelpy call`.
pub fn call(args: &Parsed) -> End {
    let (effect, given, words) = (&args.pos[0], &args.pos[1], &args.pos[2..]);
    let (sky, prog) = match program(given) {
        Ok(found) => found,
        Err(end) => return end,
    };
    let Some(decl) = prog.effect(effect) else {
        let near =
            nearest(effect, prog.effects.keys()).map(|near| format!("; did you mean {near}?")).unwrap_or_default();
        return End::Failed(format!("{sky} has no effect {effect}{near}"));
    };
    let params: Vec<String> = decl
        .params
        .iter()
        .filter(|param| !param.secret)
        .map(|param| format!(" <{}: {}>", param.name, param.ty.name))
        .collect();
    let call_args = match words_args(effect, &decl.params, words) {
        Ok(read) => read,
        Err(read) => return End::Failed(format!("{read}. usage: skelpy call {effect} <file.sky>{}", params.concat())),
    };
    let tenant = match args.value("--in").map(id_from_hex) {
        None => None,
        Some(Ok(id)) => Some(id),
        Some(Err(why)) => return End::Failed(why),
    };
    if tenant.is_some() && prog.tenant.is_none() {
        return End::Usage(Usage(format!("--in names an organisation, and {sky} keeps none apart")));
    }
    if prog.tenant.is_some() && decl.place.is_none() && tenant.is_none() && effect != "forget" {
        return End::Usage(Usage(format!("{effect} runs inside an organisation, so the call says which: --in <id>")));
    }
    let mut fields = vec![("effect", Value::text(effect.as_str())), ("args", Value::List(call_args.clone().into()))];
    if let Some(tenant) = &tenant {
        fields.push(("in", tenant.clone()));
    }
    // `--remote <url>` sends the call, signed with the operator's key, to a server that may be on another machine.
    if let Some(remote) = args.value("--remote") {
        let secret = std::env::var("SKELPY_OPERATOR_KEY").unwrap_or_default();
        if secret.is_empty() {
            return End::Usage(Usage("skelpy call --remote signs with SKELPY_OPERATOR_KEY, and it is not set".into()));
        }
        let key = std::env::var("SKELPY_OPERATOR_KEY_ID").unwrap_or_else(|_| "operator".into());
        let (time, nonce) = (wall_clock(), uuid());
        let signed = operator_text(effect, &call_args, time, &nonce, tenant.as_ref());
        let hmac =
            ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes()), signed.as_bytes());
        let stamp = record(vec![
            ("key", Value::text(key.as_str())),
            ("nonce", Value::text(nonce.as_str())),
            ("time", Value::Int(time)),
            ("signature", Value::text(hex(hmac.as_ref()).as_str())),
        ]);
        fields.push(("stamp", stamp));
        let asked = record(fields);
        let Ok(body) = codec::encode(&asked) else { return End::Failed("the call is too large".into()) };
        let address = format!("{}/operator", origin_of(remote));
        return match post(&address, &[], body, ASK).and_then(|answer| read_answer(answer, "the server")) {
            Ok(answer) => said_answer(&answer, "ok"),
            Err(why) => End::Failed(why),
        };
    }
    let log = format!("{sky}.log");
    match ask_local(&log, &record(fields)) {
        Ok(Some(answer)) => return said_answer(&answer, "ok"),
        Ok(None) => {}
        Err(why) => return End::Failed(why),
    }
    // No server holds the log: the call is made on it, as the operator.
    let mut world = match World::open(&prog, Path::new(&log), Ids::Random) {
        Ok(world) => world,
        Err(why) => return End::Failed(why.join("\n")),
    };
    if let Some(dir) = Path::new(&log).parent().filter(|dir| !dir.as_os_str().is_empty()) {
        world.outside.data_dir = dir.to_path_buf();
    }
    world.start_clock(wall_clock);
    match world.operator_call(effect, call_args, tenant.as_ref(), None, None) {
        Outcome::Done(result) => said(true, None, Some(&result.result_text()), "ok"),
        Outcome::Failed(why) | Outcome::Rejected(why) => said(false, Some(&why), None, "ok"),
        Outcome::Waiting => said(false, Some("busy"), None, "ok"),
    }
}

/// Runs `skelpy operator`: a code lives in the server that runs, so `link` asks it; `unlink` asks it too, or, when no
/// server runs, signs the operator's windows out of the log itself.
pub fn operator(args: &Parsed) -> End {
    let what = args.pos[0].as_str();
    if what != "link" && what != "unlink" {
        return End::Usage(Usage(format!(
            "operator takes link or unlink, and {} is neither",
            Json::Text(what.into()).line()
        )));
    }
    let (sky, prog) = match program(&args.pos[1]) {
        Ok(found) => found,
        Err(end) => return end,
    };
    let log = format!("{sky}.log");
    let served = match ask_local(&log, &record(vec![("op", Value::text(format!("operator-{what}").as_str()))])) {
        Ok(served) => served,
        Err(why) => return End::Failed(why),
    };
    if what == "link" {
        let Some(served) = served else {
            return End::Failed(format!("no server runs {sky}: the code is held by the server, so start it first"));
        };
        println!(
            "{}\nGive it at /account in the window that is to be the operator, within {} minutes. It works once.",
            served.text("code").unwrap_or(""),
            served.int("minutes").unwrap_or(5)
        );
        return End::Code(0);
    }
    let gone = match served {
        Some(served) => served.int("gone").unwrap_or(0),
        None => match World::open(&prog, Path::new(&log), Ids::Random) {
            Ok(mut world) => i64::try_from(world.unlink_operator()).unwrap_or(i64::MAX),
            Err(why) => return End::Failed(why.join("\n")),
        },
    };
    match gone {
        0 => println!("no window was the operator"),
        1 => println!("1 window is no longer the operator"),
        n => println!("{n} windows are no longer the operator"),
    }
    End::Code(0)
}

/// Runs `skelpy why`: without a screen, which events of the log changed a value, who called them, and when.
pub fn why(args: &Parsed) -> End {
    if args.pos.len() == 3 {
        eprintln!(
            "skelpy: why with a screen is not in the build in Rust yet; the command is `bun src/serve/cli.ts why`"
        );
        return End::Code(2);
    }
    let (sky, prog) = match program(&args.pos[0]) {
        Ok(found) => found,
        Err(end) => return end,
    };
    let log = format!("{sky}.log");
    if !Path::new(&log).exists() {
        return End::Failed(format!("{log} is not there: the program has no events yet"));
    }
    // Read as a server opens it, without its lock, also while a server holds it.
    let world = match World::reading(&prog, Path::new(&log)) {
        Ok(world) => world,
        Err(why) => return End::Failed(why.join("\n")),
    };
    let events = match world.history() {
        Ok(events) => events,
        Err(why) => return End::Failed(why),
    };
    match why_history(&prog, &events, &args.pos[1], &world.named()) {
        Ok(lines) => {
            println!("{}", lines.join("\n"));
            End::Code(0)
        }
        Err(why) => End::Failed(why),
    }
}

// The scheme, the host, and the port of an address, under which `/operator` is.
fn origin_of(address: &str) -> String {
    let (scheme, rest) = address.split_once("://").unwrap_or(("http", address));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{scheme}://{host}")
}

// A word used once, as `crypto.randomUUID` makes one.
fn uuid() -> String {
    let mut bytes = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).expect("the system's randomness");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let text = hex(&bytes);
    format!("{}-{}-{}-{}-{}", &text[..8], &text[8..12], &text[12..16], &text[16..20], &text[20..])
}
