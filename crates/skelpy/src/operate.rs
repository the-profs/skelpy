//! The operator's commands that reach a server (docs/spec/protocols.md, "The operator"): `call`, through the server
//! that holds the log, or one at another address signed with the operator's key, or on the log itself when none holds
//! it; `operator link` and `unlink`; `forget`, `copy`, and `restore`.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{compiled, entry_of};
use crate::dev::{Taking, opened};
use skelpy_core::check::program::Program;
use skelpy_core::errors::suggest::nearest;
use skelpy_core::log::event::record;
use skelpy_core::syntax::show::{show_type, written_name};
use skelpy_core::text::counted;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Rec, Value, codec, hex};
use skelpy_runtime::log::lock::{holder, serving};
use skelpy_runtime::log::lost;
use skelpy_runtime::outside::http::post;
use skelpy_runtime::outside::words::words_args;
use skelpy_runtime::world::operator::operator_text;
use skelpy_runtime::world::serve::wall_clock;
use skelpy_runtime::world::{Outcome, World};
use skelpy_server::Cluster;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a command waits for the server it asks.
const ASK: Duration = Duration::from_secs(30);
/// How long a read of a running server waits.
const READ: Duration = Duration::from_secs(10);
/// How long a command waits for a log that another process holds and does not answer for: a server that opens it, or
/// takes it back, or another command that writes to it.
pub(crate) const OPENS: Duration = Duration::from_secs(10);

/// What the operator's route answered: its JSON, by its fields.
pub struct Answered(pub Vec<(String, Json)>);

impl Answered {
    /// A field of the answer.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Json> {
        self.0.iter().find(|(held, _)| held == name).map(|(_, value)| value)
    }

    /// A field of the answer that is a text.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(held, _)| held == name).and_then(|(_, value)| match value {
            Json::Text(text) => Some(text.as_str()),
            _ => None,
        })
    }

    /// A field of the answer that is a whole number.
    #[must_use]
    pub fn int(&self, name: &str) -> Option<i64> {
        self.0.iter().find(|(held, _)| held == name).and_then(|(_, value)| match value {
            Json::Int(n) => Some(*n),
            _ => None,
        })
    }

    /// Whether what was asked was done.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.0.iter().any(|(name, value)| name == "ok" && *value == Json::Bool(true))
    }

    /// Whether a forget found something personal of the person: a server from before it said so is taken to have.
    #[must_use]
    pub fn held(&self) -> bool {
        self.get("held") != Some(&Json::Bool(false))
    }

    /// The texts of a field that is a list.
    #[must_use]
    pub fn texts(&self, name: &str) -> Vec<String> {
        match self.get(name) {
            Some(Json::List(items)) => items
                .iter()
                .filter_map(|item| if let Json::Text(text) = item { Some(text.clone()) } else { None })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// Where a running server is, for `skelpy call` and `skelpy mcp`: on this machine, by the lock of its log, or at an
/// address, asked with the operator's key.
#[derive(Clone, Debug)]
pub enum Running {
    /// The server that holds this log on this machine.
    Log(String),
    /// A server at an address, by the operator's key and its name.
    Remote { address: String, key: String, key_id: String },
}

/// What a stamp of the operator's key signs: a call's effect, its arguments, and its organisation, or a read's name.
pub struct Signed<'a> {
    pub name: &'a str,
    pub args: &'a [Value],
    pub tenant: Option<&'a Value>,
}

/// Why the operator's route did not give an answer: what it said, or that it did not answer in time, when what was
/// asked may have been done.
#[derive(Debug)]
pub enum Unasked {
    Said(String),
    Late(String),
}

impl Unasked {
    /// What it says, a server that was late said as one that did not answer.
    #[must_use]
    pub fn said(self) -> String {
        match self {
            Unasked::Said(why) => why,
            Unasked::Late(who) => format!("{who} did not answer in time"),
        }
    }
}

/// One request to the operator's route of a running server: on this machine with the token of its log's lock, and at
/// another address signed with the operator's key. None when no server holds the log on this machine. A refusal of the
/// route is a mistake that says it; an outcome, refused by the program or not, is the answer.
///
/// # Errors
/// A server that refused, did not answer, or is busy.
pub fn ask_operator(
    running: &Running,
    asked: &Value,
    signs: &Signed<'_>,
    time: Duration,
) -> Result<Option<Answered>, Unasked> {
    let (address, headers, body, who) = match running {
        Running::Log(log) => {
            let Some(held) = serving(Path::new(log), OPENS) else { return Ok(None) };
            // Its own port on this machine, whichever address it listens on; a server from before it had one is asked
            // on the port of the windows.
            let (Some(port), Some(token)) = (held.port.and(held.control.or(held.port)), held.token) else {
                return Err(Unasked::Said(format!("{log} is open in process {}; try again when it is done", held.pid)));
            };
            let body = codec::encode(asked).map_err(|_| Unasked::Said("the call is too large".into()))?;
            let who = format!("the server in process {}", held.pid);
            (format!("http://127.0.0.1:{port}/operator"), vec![("x-skelpy-operator".to_string(), token)], body, who)
        }
        Running::Remote { address, key, key_id } => {
            let (time, nonce) = (wall_clock(), uuid());
            let signed = operator_text(signs.name, signs.args, time, &nonce, signs.tenant);
            let hmac =
                ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes()), signed.as_bytes());
            let stamp = record(vec![
                ("key", Value::text(key_id.as_str())),
                ("nonce", Value::text(nonce.as_str())),
                ("time", Value::Int(time)),
                ("signature", Value::text(hex(hmac.as_ref()).as_str())),
            ]);
            let mut fields = match asked {
                Value::Rec(rec) => rec.fields(),
                _ => Vec::new(),
            };
            fields.push(("stamp".into(), stamp));
            let asked = Value::Rec(Rec::sorted(fields));
            let body = codec::encode(&asked).map_err(|_| Unasked::Said("the call is too large".into()))?;
            (format!("{}/operator", origin_of(address)), Vec::new(), body, "the server".to_string())
        }
    };
    let headers: Vec<(&str, &str)> = headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    let answer = post(&address, &headers, body, time).map_err(|err| {
        if err.late { Unasked::Late(who.clone()) } else { Unasked::Said(format!("{who} did not answer: {}", err.why)) }
    })?;
    read_answer(answer, &who).map(Some).map_err(Unasked::Said)
}

/// What a read of a running server answered, by its name and its words: none when no server holds the log on this
/// machine.
///
/// # Errors
/// A server that refused the read, or did not answer.
pub fn ask_running(running: &Running, read: &str, args: &[String]) -> Result<Option<Json>, String> {
    let words: Vec<Value> = args.iter().map(|word| Value::text(word.as_str())).collect();
    let asked = record(vec![("read", Value::text(read)), ("args", Value::List(words.clone().into()))]);
    let name = format!("read:{read}");
    let signs = Signed { name: &name, args: &words, tenant: None };
    let Some(answer) = ask_operator(running, &asked, &signs, READ).map_err(Unasked::said)? else {
        return Ok(None);
    };
    if !answer.ok() {
        return Err(answer.text("failure").unwrap_or("the server refused the read").to_string());
    }
    Ok(Some(answer.get("value").cloned().unwrap_or(Json::Null)))
}

/// A call of an effect as the operator makes it, read from its words: what is asked of the server, and what its stamp
/// signs.
pub struct Called {
    pub asked: Value,
    pub args: Vec<Value>,
    pub tenant: Option<Value>,
}

/// Why a call cannot be made: what is wrong, said, in the words given for the effect's arguments, or in how the call
/// was written.
pub enum CallMistake {
    Said(String),
    Words(String),
    Usage(String),
}

impl CallMistake {
    /// What it says.
    #[must_use]
    pub fn said(self) -> String {
        match self {
            CallMistake::Said(why) | CallMistake::Words(why) | CallMistake::Usage(why) => why,
        }
    }
}

/// A call of an effect of a program as the operator makes it, from its words, as `skelpy call` and the agent's
/// `server_call` take them; `within`, the organisation it runs in.
///
/// # Errors
/// An effect the program does not have, words that are not its arguments, or an organisation that is wrong.
pub fn operator_call_of(
    prog: &Program,
    place: &str,
    effect: &str,
    words: &[String],
    within: Option<&str>,
) -> Result<Called, CallMistake> {
    let Some(decl) = prog.effect(effect) else {
        let near =
            nearest(effect, prog.effects.keys()).map(|near| format!("; did you mean {near}?")).unwrap_or_default();
        return Err(CallMistake::Said(format!("{place} has no effect {effect}{near}")));
    };
    let args = words_args(prog, effect, &decl.params, words).map_err(CallMistake::Words)?;
    let tenant = within.map(id_from_hex).transpose().map_err(CallMistake::Said)?;
    if tenant.is_some() && prog.tenant.is_none() {
        return Err(CallMistake::Usage(format!("--in names an organisation, and {place} keeps none apart")));
    }
    if prog.tenant.is_some() && decl.place.is_none() && tenant.is_none() && effect != "forget" {
        return Err(CallMistake::Usage(format!(
            "{effect} runs inside an organisation, so the call says which: --in <id>"
        )));
    }
    let mut fields = vec![("effect", Value::text(effect)), ("args", Value::List(args.clone().into()))];
    if let Some(tenant) = &tenant {
        fields.push(("in", tenant.clone()));
    }
    Ok(Called { asked: record(fields), args, tenant })
}

// One request to the server that holds a log on this machine, for what only it does.
fn ask_local(log: &str, asked: &Value) -> Result<Option<Answered>, String> {
    let signs = Signed { name: "", args: &[], tenant: None };
    ask_operator(&Running::Log(log.to_string()), asked, &signs, ASK).map_err(Unasked::said)
}

// What a command did its work with: the server that holds the log, by its answer, or the log itself, opened.
enum Reached {
    Server(Answered),
    Log(Box<World>),
}

// The server that holds a log asked, or the log opened when none does; asked again when a server took the log in
// between.
fn reached(prog: &Arc<Program>, log: &str, asked: &Value) -> Result<Reached, End> {
    let path = Path::new(log);
    let until = Instant::now() + OPENS;
    loop {
        if let Some(answer) = ask_local(log, asked).map_err(End::Failed)? {
            return Ok(Reached::Server(answer));
        }
        // The log of a node is written as its server writes it: what it says to the others waits until that server runs.
        let cluster = Cluster::of_env(|name| std::env::var(name).ok()).map_err(End::Failed)?;
        match opened(prog, log, cluster.as_ref(), Taking::Free) {
            Ok(mut world) => {
                if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                    world.outside.data_dir = dir.to_path_buf();
                }
                return Ok(Reached::Log(Box::new(world)));
            }
            Err(_) if holder(path).is_some() && Instant::now() < until => {}
            Err(why) => return Err(End::Failed(why)),
        }
    }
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
        None if text.is_empty() => Err(format!("{who} refused: {status}")),
        None => Err(format!("{who} refused: {status}, {}", text.trim_end())),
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
pub fn id_from_hex(text: &str) -> Result<Value, String> {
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
    let called = match operator_call_of(&prog, &sky, effect, words, args.value("--in")) {
        Ok(called) => called,
        Err(CallMistake::Usage(why)) => return End::Usage(Usage(why)),
        Err(CallMistake::Said(why)) => return End::Failed(why),
        Err(CallMistake::Words(why)) => {
            let Some(decl) = prog.effect(effect) else { return End::Failed(why) };
            let params: Vec<String> = decl
                .params
                .iter()
                .filter(|param| !param.secret)
                .map(|param| format!(" <{}: {}>", written_name(&param.name), show_type(&param.ty)))
                .collect();
            // Its own usage, with what this effect takes, in place of the command's.
            eprintln!("skelpy: {why}. usage: skelpy call {effect} <file.sky>{}", params.concat());
            return End::Code(2);
        }
    };
    // `--remote <url>` sends the call, signed with the operator's key, to a server that may be on another machine.
    if let Some(remote) = args.value("--remote") {
        let secret = std::env::var("SKELPY_OPERATOR_KEY").unwrap_or_default();
        if secret.is_empty() {
            return End::Usage(Usage("skelpy call --remote signs with SKELPY_OPERATOR_KEY, and it is not set".into()));
        }
        let key_id = std::env::var("SKELPY_OPERATOR_KEY_ID").unwrap_or_else(|_| "operator".into());
        let running = Running::Remote { address: remote.to_string(), key: secret, key_id };
        let signs = Signed { name: effect, args: &called.args, tenant: called.tenant.as_ref() };
        return match ask_operator(&running, &called.asked, &signs, ASK) {
            Ok(Some(answer)) => said_answer(&answer, "ok"),
            Ok(None) => End::Failed("the server did not answer".into()),
            Err(err) => End::Failed(err.said()),
        };
    }
    let log = format!("{sky}.log");
    // When no server holds the log, the call is made on it, as the operator.
    let mut world = match reached(&prog, &log, &called.asked) {
        Ok(Reached::Server(answer)) => return said_answer(&answer, "ok"),
        Ok(Reached::Log(world)) => world,
        Err(end) => return end,
    };
    world.start_clock(wall_clock);
    match world.operator_call(effect, called.args, called.tenant.as_ref(), None, None) {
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
    let asked = record(vec![("op", Value::text(format!("operator-{what}").as_str()))]);
    if what == "link" {
        let served = match ask_local(&log, &asked) {
            Ok(Some(served)) => served,
            Ok(None) => {
                return End::Failed(format!("no server runs {sky}: the code is held by the server, so start it first"));
            }
            Err(why) => return End::Failed(why),
        };
        println!(
            "{}\nGive it at /account in the window that is to be the operator, within {} minutes. It works once.",
            served.text("code").unwrap_or(""),
            served.int("minutes").unwrap_or(5)
        );
        return End::Code(0);
    }
    let (gone, waiting) = match reached(&prog, &log, &asked) {
        Ok(Reached::Server(served)) => (served.int("gone").unwrap_or(0), served.texts("waiting")),
        Ok(Reached::Log(mut world)) => {
            let gone = world.unlink_operator();
            if let Some(why) = world.unwritten() {
                return End::Failed(format!("the log could not be written: {why}"));
            }
            (i64::try_from(gone).unwrap_or(i64::MAX), Vec::new())
        }
        Err(end) => return end,
    };
    match gone {
        0 => println!("no window was the operator"),
        1 => println!("1 window is no longer the operator"),
        n => println!("{n} windows are no longer the operator"),
    }
    // On a cluster, a node that is down is told once it answers, whatever happens to this one.
    for node in waiting {
        println!("node {node} has not answered yet, and is told until it does");
    }
    End::Code(0)
}

/// What a forget says: done, or done here while who else deletes the person has not yet said they did; and that nothing
/// was here to delete, as when the Id given is not the one that was meant.
#[must_use]
pub fn forgotten_text(held: bool, waiting: &[String]) -> String {
    let here = match (held, waiting) {
        (true, []) => "forgotten",
        (true, _) => "forgotten here",
        (false, _) => "nothing personal of theirs was here",
    };
    match waiting {
        [] => here.into(),
        [one] => {
            format!("{here}; {one} has not yet said it deleted the person, and the server asks again until it does")
        }
        many => format!(
            "{here}; {} have not yet said they deleted the person, and the server asks again until they do",
            many.join(" and ")
        ),
    }
}

/// Runs `skelpy forget`: through the server that holds the log, or on the log itself when none does.
pub fn forget(args: &Parsed) -> End {
    if args.pos[0] == "lost-keys" {
        return lost_keys(&args.pos[1]);
    }
    let id = match id_from_hex(&args.pos[0]) {
        Ok(id) => id,
        Err(why) => return End::Failed(why),
    };
    let (sky, prog) = match program(&args.pos[1]) {
        Ok(found) => found,
        Err(end) => return end,
    };
    let log = format!("{sky}.log");
    let asked = record(vec![("effect", Value::text("forget")), ("args", Value::List(vec![id.clone()].into()))]);
    let mut world = match reached(&prog, &log, &asked) {
        Ok(Reached::Server(answer)) => {
            return said_answer(&answer, &forgotten_text(answer.held(), &answer.texts("erasing")));
        }
        Ok(Reached::Log(world)) => world,
        Err(end) => return end,
    };
    world.start_clock(wall_clock);
    let held = world.holds_data_of(&id);
    // A service that deletes a person is asked as the forget commits; a person is forgotten once each has said it did.
    match world.operator_call("forget", vec![id.clone()], None, None, None) {
        Outcome::Done(_) => said(true, None, None, &forgotten_text(held, &world.erasing(&id))),
        Outcome::Failed(why) | Outcome::Rejected(why) => said(false, Some(&why), None, ""),
        Outcome::Waiting => said(false, Some("busy"), None, ""),
    }
}

// `skelpy forget lost-keys`: a log whose people's keys are lost for good, which no server opens, opened without them.
fn lost_keys(path: &str) -> End {
    let sky = match entry_of(path) {
        Ok(sky) => sky,
        Err(why) => return End::Failed(why),
    };
    let log = format!("{sky}.log");
    match lost::give_up(Path::new(&log), wall_clock()) {
        Ok(Some(given_up)) => {
            println!(
                "{log} opens without the keys it lost: what it holds of {}, up to event {}, reads as forgotten from now on",
                counted(given_up.people, "person"),
                given_up.last
            );
            End::Code(0)
        }
        Ok(None) => {
            println!("{log} lost no keys: they are in {log}/keys");
            End::Code(0)
        }
        Err(why) => End::Failed(why),
    }
}

/// Runs `skelpy copy`: the log written to another place, through the server that holds it, or by this process when none
/// does; then read back with the program, which says how many events it holds.
pub fn copy(args: &Parsed) -> End {
    let (sky, prog) = match program(&args.pos[0]) {
        Ok(found) => found,
        Err(end) => return end,
    };
    let log = format!("{sky}.log");
    let dest = args.pos[1].clone();
    let absolute = std::path::absolute(&dest).map_or_else(|_| dest.clone(), |path| path.display().to_string());
    let asked = record(vec![("op", Value::text("copy")), ("dest", Value::text(absolute.as_str()))]);
    let copied = match reached(&prog, &log, &asked) {
        Ok(Reached::Server(answer)) if answer.ok() => {
            (answer.int("bytes").unwrap_or(0), answer.text("path").unwrap_or(&dest).to_string())
        }
        Ok(Reached::Server(answer)) => {
            return End::Failed(answer.text("failure").unwrap_or("the copy failed").to_string());
        }
        Ok(Reached::Log(world)) => match world.copy_log(&dest) {
            Ok((bytes, path)) => (i64::try_from(bytes).unwrap_or(i64::MAX), path),
            Err(why) => return End::Failed(why),
        },
        Err(end) => return end,
    };
    let (bytes, path) = copied;
    let events =
        match World::reading(&prog, Path::new(&path)).and_then(|world| world.history().map_err(|why| vec![why])) {
            Ok(events) => events.len(),
            Err(why) => return End::Failed(why.join("\n")),
        };
    println!("copied {bytes} bytes, {events} events, to {path}");
    // The copy holds each person's values sealed, when the program keeps any; the keys that open them are not in it.
    let personal = prog
        .records
        .keys()
        .filter_map(|name| prog.record(name))
        .any(|record| record.fields.iter().any(|field| field.personal.is_some()));
    if personal {
        println!("the keys of its people stay in {log}/keys, not in the copy: keep a copy of that file apart");
    }
    End::Code(0)
}

/// Runs `skelpy restore`: a copy put back in place of the log, while nothing holds it, once it reads as a log of the
/// program.
pub fn restore(args: &Parsed) -> End {
    let copy = args.pos[0].clone();
    let (sky, prog) = match program(&args.pos[1]) {
        Ok(found) => found,
        Err(end) => return end,
    };
    let log = format!("{sky}.log");
    if let Some(held) = holder(Path::new(&log)) {
        return End::Failed(format!("{log} is open in process {}; stop it first", held.pid));
    }
    if !Path::new(&copy).exists() {
        return End::Failed(format!("no file {copy}"));
    }
    let events =
        match World::reading(&prog, Path::new(&copy)).and_then(|world| world.history().map_err(|why| vec![why])) {
            Ok(events) => events.len(),
            Err(why) => return End::Failed(why.join("\n")),
        };
    let replaced = match skelpy_runtime::log::restore::restore(Path::new(&log), Path::new(&copy)) {
        Ok(replaced) => replaced,
        Err(why) => return End::Failed(why),
    };
    println!("restored {}", counted(events, "event"));
    if let Some(replaced) = replaced {
        let kept = replaced.path.display();
        let held = replaced.last.map_or_else(String::new, |last| format!(", up to event {last},"));
        println!("the log that was there{held} is kept in {kept}: skelpy restore {kept} {sky} puts it back");
    }
    if lost::are_lost_of(Path::new(&log)) {
        println!("{}", lost::lost(Path::new(&log)));
    }
    End::Code(0)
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
