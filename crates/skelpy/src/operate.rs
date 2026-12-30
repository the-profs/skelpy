//! The operator's commands that reach a server (docs/spec/protocols.md, "The operator"): `call`, through the server
//! that holds the log, or one at another address signed with the operator's key, or on the log itself when none holds
//! it; `operator link` and `unlink`; `forget`, `copy`, and `restore`. A folder that holds the logs of several nodes,
//! as that of a server on several cores does, is one to these commands, as it is to its server: a call is made on the
//! log of the node it runs on, and what is done to a log is done to each.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::dev::{Taking, opened};
use crate::site::Site;
use skelpy_core::check::program::Program;
use skelpy_core::errors::suggest::nearest_in_modules;
use skelpy_core::hash::Hash;
use skelpy_core::log::event::record;
use skelpy_core::syntax::show::{show_type, written_name};
use skelpy_core::text::counted;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Rec, Value, codec, hex};
use skelpy_runtime::log::lock::{holder, serving};
use skelpy_runtime::log::lost;
use skelpy_runtime::log::restore::Replaced;
use skelpy_runtime::outside::http::post;
use skelpy_runtime::outside::words::words_args;
use skelpy_runtime::world::operator::{asked_of, operator_joined, operator_text};
use skelpy_runtime::world::serve::wall_clock;
use skelpy_runtime::world::{Outcome, World};
use skelpy_server::{Cluster, Kept, Logs, asked_at, copies_in, logs_in, put_back};
use std::path::{Path, PathBuf};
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
            let Some(held) = serving(&asked_at(Path::new(log)), OPENS) else { return Ok(None) };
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
            let code = Hash::Sha256.keyed(key.as_bytes(), signed.as_bytes());
            let stamp = record(vec![
                ("key", Value::text(key_id.as_str())),
                ("nonce", Value::text(nonce.as_str())),
                ("time", Value::Int(time)),
                ("signature", Value::text(hex(&code).as_str())),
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
        let near = nearest_in_modules(effect, prog.effects.keys()).map(|near| format!("; did you mean {near}?"));
        let near = near.unwrap_or_default();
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
    Logs(Opened),
}

/// The cluster the logs of a folder are of, as the environment and the folder say, and each log with the node it is
/// of: one with no name, or, in a folder of several nodes, each by its node's.
///
/// # Errors
/// What `Cluster::of_log` refuses.
pub fn logs_of(log: &Path) -> Result<(Option<Cluster>, Logs), String> {
    let cluster = Cluster::of_log(|name| std::env::var(name).ok(), log)?;
    let logs = logs_in(cluster.as_ref(), log);
    Ok((cluster, logs))
}

/// A read of an agent answered from the logs of a folder that no server answers for, each read as a server opens it,
/// from its last checkpoint and without its lock, and joined as a server that hosts their nodes joins them.
///
/// # Errors
/// A log the program does not read, a read that is not one, or whose arguments name nothing the program holds.
pub fn read_logs(prog: &Arc<Program>, log: &Path, read: &str, args: &[String]) -> Result<Json, String> {
    let (_, logs) = logs_of(log)?;
    let nodes: Vec<Option<String>> = logs.iter().map(|(node, _)| node.clone()).collect();
    let (mut held, mut named) = (Vec::new(), Vec::new());
    for at in asked_of(read, args, &nodes)? {
        let world = World::looking_up(prog, &logs[at].1).map_err(|why| why.join("\n"))?;
        let others = nodes.iter().enumerate().filter(|(other, _)| *other != at);
        let beside: Vec<String> = others.filter_map(|(_, node)| node.clone()).collect();
        held.push((nodes[at].clone(), world.operator_held(read, args, &beside)?));
        named = world.named();
    }
    operator_joined(prog, &named, read, args, held)
}

// The logs of a site opened, when no server holds them: each a world, as a node of its cluster when it is one, with
// its node's name in a folder of several. The log of a node is written as its server writes it: what it says to the
// others waits until that server runs.
struct Opened {
    worlds: Vec<(Option<String>, World)>,
}

impl Opened {
    fn of(site: &Site) -> Result<Opened, String> {
        let log = Path::new(&site.log);
        let (cluster, logs) = logs_of(log)?;
        // A server alone on several cores says so in the folder before the first of its logs is written there.
        if let Some(cluster) = &cluster {
            cluster.begin(&site.prog, log)?;
        }
        let mut worlds = Vec::new();
        for (name, path) in logs {
            let own = name.as_deref().or_else(|| cluster.as_ref()?.hosted().first().map(String::as_str));
            let node = cluster.as_ref().zip(own);
            let mut world = opened(&site.prog, &path.to_string_lossy(), node, Taking::Free, None)?;
            world.outside.data_dir.clone_from(&site.data);
            worlds.push((name, world));
        }
        Ok(Opened { worlds })
    }

    // The world a call of the operator runs on: the node of its domain, when its log is one of these, and else the
    // first, which says where it runs.
    fn of_call(&mut self, effect: &str, args: &[Value], tenant: Option<&Value>) -> &mut World {
        let away = self.worlds.first_mut().and_then(|(_, first)| first.operator_route(effect, args, tenant));
        let at = away.and_then(|away| self.worlds.iter().position(|(name, _)| name.as_deref() == Some(&away.node)));
        &mut self.worlds[at.unwrap_or(0)].1
    }

    // A forget made on one of these logs handed to the others, as their server hands it: each forgets the person,
    // and the one that asked knows it did. A node whose log is elsewhere is asked once its server runs, and so is
    // anything else a node has for another, as what waits on one log waits for the server.
    fn hand_forgets(&mut self) {
        for from in 0..self.worlds.len() {
            for (job, to) in self.worlds[from].1.remote_heads(|job, _| job.kind == "forget") {
                let Some(at) = self.worlds.iter().position(|(name, _)| name.as_deref() == Some(&*to)) else {
                    continue;
                };
                let group = self.worlds[from].1.hand_group(&job);
                let result = self.worlds[at].1.accept(&job, &group);
                self.worlds[from].1.settle_handed(&job, result);
            }
        }
    }
}

// The server that holds a log asked, or the log opened when none does; asked again when a server took the log in
// between.
fn reached(site: &Site, asked: &Value) -> Result<Reached, End> {
    let until = Instant::now() + OPENS;
    loop {
        if let Some(answer) = ask_local(&site.log, asked).map_err(End::Failed)? {
            return Ok(Reached::Server(answer));
        }
        match Opened::of(site) {
            Ok(logs) => return Ok(Reached::Logs(logs)),
            Err(_) if holder(&asked_at(Path::new(&site.log))).is_some() && Instant::now() < until => {}
            Err(why) => return Err(End::Failed(why)),
        }
    }
}

fn read_answer((status, text): (u16, String), who: &str) -> Result<Answered, String> {
    let answer = match parse_json(&text) {
        Ok(Json::Object(fields)) => Some(Answered(fields)),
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

/// The server at an address, that a command asks with the operator's key.
///
/// # Errors
/// No key to sign with.
pub fn remote_of(command: &str, address: &str) -> Result<Running, End> {
    let key = std::env::var("SKELPY_OPERATOR_KEY").unwrap_or_default();
    if key.is_empty() {
        return Err(End::Usage(Usage(format!("{command} --remote signs with SKELPY_OPERATOR_KEY, and it is not set"))));
    }
    let key_id = std::env::var("SKELPY_OPERATOR_KEY_ID").unwrap_or_else(|_| "operator".into());
    Ok(Running::Remote { address: address.to_string(), key, key_id })
}

/// Runs `skelpy call`: an effect, and its arguments.
pub fn call(site: &Site, args: &Parsed) -> Result<End, End> {
    let (effect, words) = (&args.pos[0], &args.pos[1..]);
    let called = match operator_call_of(&site.prog, &site.name, effect, words, args.value("--in")) {
        Ok(called) => called,
        Err(CallMistake::Usage(why)) => return Err(End::Usage(Usage(why))),
        Err(CallMistake::Said(why)) => return Err(End::Failed(why)),
        Err(CallMistake::Words(why)) => {
            let Some(decl) = site.prog.effect(effect) else { return Err(End::Failed(why)) };
            let params: Vec<String> = decl
                .params
                .iter()
                .filter(|param| !param.secret)
                .map(|param| format!(" <{}: {}>", written_name(&param.name), show_type(&param.ty)))
                .collect();
            // Its own usage, with what this effect takes, in place of the command's.
            eprintln!("skelpy: {why}. usage: {}{}", site.command("call", effect), params.concat());
            return Ok(End::Code(2));
        }
    };
    // `--remote <url>` sends the call, signed with the operator's key, to a server that may be on another machine.
    if let Some(address) = args.value("--remote") {
        let running = remote_of("call", address)?;
        let signs = Signed { name: effect, args: &called.args, tenant: called.tenant.as_ref() };
        return match ask_operator(&running, &called.asked, &signs, ASK) {
            Ok(Some(answer)) => Ok(said_answer(&answer, "ok")),
            Ok(None) => Err(End::Failed("the server did not answer".into())),
            Err(err) => Err(End::Failed(err.said())),
        };
    }
    let is_new = !Path::new(&site.log).exists();
    // When no server holds the log, the call is made on it, as the operator.
    let mut logs = match reached(site, &called.asked)? {
        Reached::Server(answer) => return Ok(said_answer(&answer, "ok")),
        Reached::Logs(logs) => logs,
    };
    if is_new {
        eprintln!("skelpy: {} is new: this call is the first the program has", site.log);
    }
    let world = logs.of_call(effect, &called.args, called.tenant.as_ref());
    world.start_clock(wall_clock);
    Ok(match world.operator_call(effect, called.args, called.tenant.as_ref(), None, None) {
        Outcome::Done(result) => said(true, None, Some(&result.result_text()), "ok"),
        Outcome::Failed(why) | Outcome::Rejected(why) => said(false, Some(&why), None, "ok"),
        Outcome::Waiting => said(false, Some("busy"), None, "ok"),
    })
}

/// Runs `skelpy operator`: a code lives in the server that runs, so `link` asks it; `unlink` asks it too, or, when no
/// server runs, signs the operator's windows out of the log itself.
pub fn operator(site: &Site, args: &Parsed) -> Result<End, End> {
    let what = args.pos[0].as_str();
    if what != "link" && what != "unlink" {
        return Err(End::Usage(Usage(format!(
            "operator takes link or unlink, and {} is neither",
            Json::Text(what.into()).line()
        ))));
    }
    let asked = record(vec![("op", Value::text(format!("operator-{what}").as_str()))]);
    if what == "link" {
        let Some(served) = ask_local(&site.log, &asked).map_err(End::Failed)? else {
            return Err(End::Failed(format!(
                "no server runs {}: the code is held by the server, so start it first",
                site.name
            )));
        };
        println!(
            "{}\nGive it at /account in the window that is to be the operator, within {} minutes. It works once.",
            served.text("code").unwrap_or(""),
            served.int("minutes").unwrap_or(5)
        );
        return Ok(End::Code(0));
    }
    site.has_log()?;
    let (gone, waiting) = match reached(site, &asked)? {
        Reached::Server(served) => (served.int("gone").unwrap_or(0), served.texts("waiting")),
        Reached::Logs(mut logs) => {
            let mut gone = 0;
            for (_, world) in &mut logs.worlds {
                gone += world.unlink_operator();
                if let Some(why) = world.unwritten() {
                    return Err(End::Failed(format!("the log could not be written: {why}")));
                }
            }
            (i64::try_from(gone).unwrap_or(i64::MAX), Vec::new())
        }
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
    Ok(End::Code(0))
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
pub fn forget(site: &Site, args: &Parsed) -> Result<End, End> {
    if args.pos[0] == "lost-keys" {
        site.has_log()?;
        let (_, logs) = logs_of(Path::new(&site.log)).map_err(End::Failed)?;
        for (_, log) in logs {
            lost_keys(&log)?;
        }
        return Ok(End::Code(0));
    }
    let id = id_from_hex(&args.pos[0]).map_err(End::Failed)?;
    site.has_log()?;
    let asked = record(vec![("effect", Value::text("forget")), ("args", Value::List(vec![id.clone()].into()))]);
    let mut logs = match reached(site, &asked)? {
        Reached::Server(answer) => {
            return Ok(said_answer(&answer, &forgotten_text(answer.held(), &answer.texts("erasing"))));
        }
        Reached::Logs(logs) => logs,
    };
    // The person is forgotten in each log of the folder, which holds what its node does of them: the first forgets
    // them, as the node that takes what the operator asks of a server does, and the others are told at once. A service
    // that deletes a person is asked as the forget commits, and a node whose log is elsewhere once its server runs; a
    // person is forgotten once each has said it did.
    let mut held = false;
    for (_, world) in &mut logs.worlds {
        world.start_clock(wall_clock);
        held |= world.holds_data_of(&id);
    }
    let Some((_, first)) = logs.worlds.first_mut() else {
        return Err(End::Failed(format!("{} holds no log", site.log)));
    };
    match first.operator_call("forget", vec![id.clone()], None, None, None) {
        Outcome::Done(_) => {}
        Outcome::Failed(why) | Outcome::Rejected(why) => return Ok(said(false, Some(&why), None, "")),
        Outcome::Waiting => return Ok(said(false, Some("busy"), None, "")),
    }
    logs.hand_forgets();
    let erasing = logs.worlds.first().map(|(_, first)| first.erasing(&id)).unwrap_or_default();
    Ok(said(true, None, None, &forgotten_text(held, &erasing)))
}

// `skelpy forget lost-keys`: a log whose people's keys are lost for good, which no server opens, opened without them.
fn lost_keys(log: &Path) -> Result<(), End> {
    let (found, log) = (lost::give_up(log, wall_clock()).map_err(End::Failed)?, log.display());
    match found {
        Some(given_up) => println!(
            "{log} opens without the keys it lost: what it holds of {}, up to event {}, reads as forgotten from now on",
            counted(given_up.people, "person"),
            given_up.last
        ),
        None => println!("{log} lost no keys: they are in {log}/keys"),
    }
    Ok(())
}

/// Runs `skelpy copy`: the log written to another place, through the server that holds it, or by this process when none
/// does; then read back with the program, which says how many events it holds.
pub fn copy(site: &Site, args: &Parsed) -> Result<End, End> {
    let dest = args.pos[0].clone();
    site.has_log()?;
    let absolute = std::path::absolute(&dest).map_or_else(|_| dest.clone(), |path| path.display().to_string());
    let asked = record(vec![("op", Value::text("copy")), ("dest", Value::text(absolute.as_str()))]);
    let (bytes, path, replaced) = match reached(site, &asked)? {
        Reached::Server(answer) if answer.ok() => {
            let kept =
                |of: &Answered| of.text("kept").map(|kept| Replaced { path: kept.into(), last: of.int("kept_to") });
            // Of a server that hosts several nodes, what the copy of each took the place of.
            let of_nodes = match answer.get("nodes") {
                Some(Json::List(nodes)) => nodes.as_slice(),
                _ => &[],
            };
            let of_nodes = of_nodes.iter().filter_map(|node| match node {
                Json::Object(fields) => kept(&Answered(fields.clone())),
                _ => None,
            });
            let replaced: Vec<Replaced> = kept(&answer).into_iter().chain(of_nodes).collect();
            (answer.int("bytes").unwrap_or(0), answer.text("path").unwrap_or(&dest).to_string(), replaced)
        }
        Reached::Server(answer) => {
            return Err(End::Failed(answer.text("failure").unwrap_or("the copy failed").to_string()));
        }
        Reached::Logs(logs) => {
            let (cluster, _) = logs_of(Path::new(&site.log)).map_err(End::Failed)?;
            let (path, each) = copies_in(cluster.as_ref(), Path::new(&site.log), &dest).map_err(End::Failed)?;
            let (mut bytes, mut replaced, mut path) = (0, Vec::new(), path);
            for ((_, world), dest) in logs.worlds.iter().zip(&each) {
                let copied = world.copy_log(dest).map_err(End::Failed)?;
                bytes += i64::try_from(copied.bytes).unwrap_or(i64::MAX);
                replaced.extend(copied.replaced);
                // The one log of a folder says where its copy is: in a folder that was there, under its own name.
                if each.len() == 1 {
                    path = copied.path;
                }
            }
            (bytes, path, replaced)
        }
    };
    println!("copied {bytes} bytes, {}, to {path}", counted(events_of(site, &path)?, "event"));
    for replaced in replaced {
        println!(
            "the copy that was there{} holds what this one does not, and is kept in {}",
            up_to(&replaced),
            replaced.path.display()
        );
    }
    // The copy holds each person's values sealed, when the program keeps any; the keys that open them are not in it.
    let prog = &site.prog;
    let personal = prog
        .records
        .keys()
        .filter_map(|name| prog.record(name))
        .any(|record| record.fields.iter().any(|field| field.personal.is_some()));
    if personal {
        // Each log has the keys of its own people, and a server that hosts several nodes keeps a log for each.
        let (_, logs) = logs_of(Path::new(&site.log)).map_err(End::Failed)?;
        let keys: Vec<String> = logs.iter().map(|(_, log)| format!("{}/keys", log.display())).collect();
        let apart = if keys.len() == 1 { "that file" } else { "those files" };
        println!("the keys of its people stay in {}, not in the copy: keep a copy of {apart} apart", keys.join(", "));
    }
    Ok(End::Code(0))
}

// How far what a copy took the place of goes.
fn up_to(replaced: &Replaced) -> String {
    replaced.last.map_or_else(String::new, |last| format!(", up to event {last},"))
}

// How many events a copy holds, read with the program, which says what is wrong with it otherwise: of a copy of the
// logs of several nodes, those of them all.
fn events_of(site: &Site, copy: &str) -> Result<usize, End> {
    let (_, logs) = logs_of(Path::new(copy)).map_err(End::Failed)?;
    let mut events = 0;
    for (node, log) in logs {
        if let Some(node) = node.filter(|_| !log.exists()) {
            return Err(End::Failed(format!(
                "{copy} holds no copy of the log of {node}: a copy of the logs of several nodes holds that of each"
            )));
        }
        events += World::reading(&site.prog, &log)
            .and_then(|world| world.history().map_err(|why| vec![why]))
            .map(|events| events.len())
            .map_err(|why| End::Failed(why.join("\n")))?;
    }
    Ok(events)
}

/// Runs `skelpy restore`: a copy put back in place of the log, while nothing holds it, once it reads as a log of the
/// program.
pub fn restore(site: &Site, args: &Parsed) -> Result<End, End> {
    let (copy, log) = (&args.pos[0], Path::new(&site.log));
    if let Some(held) = holder(&asked_at(log)) {
        return Err(End::Failed(format!("{} is open in process {}; stop it first", site.log, held.pid)));
    }
    if !Path::new(copy).exists() {
        return Err(End::Failed(format!("no file {copy}")));
    }
    let events = events_of(site, copy)?;
    // A copy of the logs of several nodes is put back log by log, each in the place of its node's: by a folder that
    // holds the logs of the same nodes, or none yet.
    let (of_copy, copies) = logs_of(Path::new(copy)).map_err(End::Failed)?;
    let nodes = |logs: &[(Option<String>, PathBuf)]| logs.iter().map(|(node, _)| node.clone()).collect::<Vec<_>>();
    let written = log.join("root").exists() || std::fs::read_dir(log).is_ok_and(|mut inside| inside.next().is_some());
    let logs = match logs_of(log).map_err(End::Failed)? {
        (_, logs) if nodes(&logs) == nodes(&copies) => logs,
        (..) if !written => logs_in(of_copy.as_ref(), log),
        (_, logs) => {
            let said = |logs: &[(Option<String>, PathBuf)]| match nodes(logs).into_iter().flatten().collect::<Vec<_>>()
            {
                names if names.is_empty() => "one node".to_string(),
                names => format!("the nodes {}", names.join(", ")),
            };
            return Err(End::Failed(format!(
                "{copy} is a copy of the log of {}, and {} holds that of {}: a row does not move from a node to another",
                said(&copies),
                site.log,
                said(&logs)
            )));
        }
    };
    let several = of_copy.as_ref().filter(|_| copies.len() > 1);
    if let Some(of_copy) = several {
        of_copy.begin(&site.prog, log).map_err(End::Failed)?;
    }
    let copies: Vec<PathBuf> = copies.into_iter().map(|(_, copy)| copy).collect();
    let kept = put_back(several, log, &logs, &copies).map_err(End::Failed)?;
    println!("restored {}", counted(events, "event"));
    let back = |kept: &Path| site.command("restore", &kept.display().to_string());
    match kept {
        Kept::Nothing => {}
        Kept::Logs(kept) => {
            println!("the logs that were there are kept in {}: {} puts them back", kept.display(), back(&kept));
        }
        Kept::Log(kept) => {
            let at = kept.path.display();
            println!("the log that was there{} is kept in {at}: {} puts it back", up_to(&kept), back(&kept.path));
        }
    }
    for (_, log) in &logs {
        if lost::are_lost_of(log) {
            println!("{}", lost::lost(log));
        }
    }
    Ok(End::Code(0))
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
