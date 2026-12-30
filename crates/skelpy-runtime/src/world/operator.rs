//! What the operator's route asks of a world (docs/spec/protocols.md, "The operator"): a call of an effect, signed with
//! an operator key when it comes from another machine, and the reads of an agent, `state`, `events`, `logs`,
//! `status`, and `why`, each answered as JSON. A server that hosts several nodes, as one on several cores does, is one
//! server to who reads it: a read is asked of each node it is of (`asked_of`), which says what it holds of it
//! (`World::operator_held`), and what they hold is joined into one answer (`operator_joined`), as a command joins what
//! the logs of a server that does not run hold.

use super::tenant::Given;
use super::{Outcome, World};
use crate::log::keys::person_of;
use skelpy_core::check::program::Program;
use skelpy_core::hash::{Hash, same, sha256_hex};
use skelpy_core::log::event::{Event, Logged, in_time};
use skelpy_core::log::why::{fields_at, part_of, value_path, why_history};
use skelpy_core::value::json::{Json, Private, json_of};
use skelpy_core::value::{Value, codec};
use skelpy_core::zones::iso_instant;

/// The reads of the operator, and of an agent, of a running server.
pub const READS: [&str; 5] = ["state", "events", "logs", "status", "why"];
/// The most a read gives back: events and lines of the log.
const READ_MAX: i64 = 100;
/// How far from this server's clock a stamp's time may be, and how long its nonce is kept.
const STAMP_WINDOW_MS: i64 = 300_000;
const PERSON: &str = "a person's value";

/// What a node holds of a read of an agent, before its server joins it with what the other nodes it hosts hold.
pub enum Held {
    /// Events of its log: the last, or those after one, for `events`; and for `why`, those that may have changed the
    /// value.
    Events(Vec<Event>),
    /// What it says as it is: the value of `state`, the lines of `logs`, and its own `status`.
    Said(Json),
}

/// The nodes a server hosts that a read of an agent is asked of, by their places among them: any one of `state`, which
/// each reads as a window does, with what the others hold; the one that `events` names, whose numbers are its own; and
/// each of anything else.
///
/// # Errors
/// Events asked after one of a server that hosts several nodes without the node whose event it is, or of a node the
/// server does not host.
pub fn asked_of(read: &str, args: &[String], nodes: &[Option<String>]) -> Result<Vec<usize>, String> {
    let hosted = || nodes.iter().flatten().map(String::as_str).collect::<Vec<_>>().join(", ");
    let word = |at: usize| args.get(at).map(String::as_str).filter(|word| !word.is_empty());
    match (read, word(2)) {
        ("state", _) => Ok(vec![0]),
        ("events", Some(node)) => match nodes.iter().position(|held| held.as_deref() == Some(node)) {
            Some(at) => Ok(vec![at]),
            None if hosted().is_empty() => {
                Err(format!("this server is one node, with no name: it holds no node {node}"))
            }
            None => Err(format!("this server holds no node {node}: its nodes are {}", hosted())),
        },
        ("events", None) if nodes.len() > 1 && word(0).is_some() => Err(format!(
            "each node of this server numbers its own events: the events after {} are asked of one of {}",
            word(0).unwrap_or_default(),
            hosted()
        )),
        _ => Ok((0..nodes.len()).collect()),
    }
}

/// A read of an agent answered from what each node of a server holds of it, each by its name where the server hosts
/// several, in the order they are named.
///
/// # Errors
/// A read that is not one, or whose arguments name nothing the program holds.
pub fn operator_joined(
    prog: &Program,
    named: &[(String, Value)],
    read: &str,
    args: &[String],
    held: Vec<(Option<String>, Held)>,
) -> Result<Json, String> {
    let logs: Vec<Logged<'_>> = held
        .iter()
        .filter_map(|(node, held)| match held {
            Held::Events(events) => Some((node.as_deref(), events.as_slice())),
            Held::Said(_) => None,
        })
        .collect();
    let said = |held: Vec<(Option<String>, Held)>| {
        held.into_iter().filter_map(|(node, held)| match held {
            Held::Said(said) => Some((node, said)),
            Held::Events(_) => None,
        })
    };
    match read {
        "why" => {
            let lines = why_history(prog, &logs, args.first().map_or("", String::as_str), named)?;
            Ok(Json::List(lines.into_iter().map(Json::Text).collect()))
        }
        // The last of them all, when each node gave its last.
        "events" => {
            let all = in_time(&logs);
            let last = all.iter().skip(all.len().saturating_sub(wanted(args.get(1))));
            Ok(Json::List(last.map(|(node, event)| event_json(*node, event, named)).collect()))
        }
        // A server's line begins with its time, which those of its nodes are in the order of.
        "logs" => {
            let of_nodes: Vec<Vec<Json>> = said(held)
                .map(|(_, lines)| match lines {
                    Json::List(lines) => lines,
                    _ => Vec::new(),
                })
                .collect();
            let several = of_nodes.len() > 1;
            let mut lines = of_nodes.concat();
            if several {
                lines.sort_by_cached_key(|line| match line {
                    Json::Text(line) => line.split(' ').next().unwrap_or_default().to_string(),
                    _ => String::new(),
                });
            }
            let cut = lines.len().saturating_sub(wanted(args.first()));
            Ok(Json::List(lines.split_off(cut)))
        }
        "status" => Ok(status_joined(said(held).collect())),
        _ => said(held).next().map(|(_, said)| said).ok_or_else(not_a_read),
    }
}

fn not_a_read() -> String {
    format!("a read is one of {}, with texts for its arguments", READS.join(", "))
}

// How many events, or lines of the log, a read asks for: 20 when it does not say, and at most a hundred.
fn wanted(word: Option<&String>) -> usize {
    let n = word.and_then(|word| js_parse_int(word)).filter(|n| *n != 0).unwrap_or(20);
    usize::try_from(n.clamp(1, READ_MAX)).unwrap_or(1)
}

// An event as a read says it: its number, with its node's name where the server hosts several, when, its effect, who
// called it, and what it changed.
fn event_json(node: Option<&str>, event: &Event, named: &[(String, Value)]) -> Json {
    let by = named.iter().find(|(_, id)| *id == event.caller).map_or_else(
        || event.caller.short().unwrap_or_else(|| "someone".to_string()),
        |(name, _)| format!("the {name}"),
    );
    let changed = match &event.writes {
        Value::Rec(writes) => writes.iter().map(|(name, _)| Json::Text(name.to_string())).collect(),
        _ => Vec::new(),
    };
    let mut said = vec![("seq".to_string(), Json::Int(event.seq))];
    said.extend(node.map(|node| ("node".to_string(), Json::Text(node.to_string()))));
    said.extend([
        ("time".to_string(), Json::Text(iso_instant(event.time))),
        ("effect".to_string(), Json::Text(event.name.clone())),
        ("by".to_string(), Json::Text(by)),
        ("changed".to_string(), Json::List(changed)),
    ]);
    Json::Object(said)
}

// How a server that hosts several nodes goes, from how each does: since when the first of them runs; its events, those
// of them all, and the last; the events of each, and what its log cannot write, by its node; the windows open on them,
// and those each knows on nodes that are elsewhere; the calls that ask another system; what waits on any, what is due
// first first, each with the node it waits on; the jobs of `every`, which each node holds and one runs; and the
// variables that are not set, which are the same for all. The status of a node alone is as the node says it.
fn status_joined(mut held: Vec<(Option<String>, Json)>) -> Json {
    if held.len() < 2 {
        return held.pop().map_or(Json::Null, |(_, status)| status);
    }
    let text = |of: &Json, key: &str| match of.get(key) {
        Some(Json::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let int = |of: &Json, key: &str| if let Some(Json::Int(n)) = of.get(key) { *n } else { 0 };
    let list = |of: &Json, key: &str| match of.get(key) {
        Some(Json::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let fields = |of: &Json, key: &str| match of.get(key) {
        Some(Json::Object(fields)) => fields.clone(),
        _ => Vec::new(),
    };
    let statuses = || held.iter().map(|(_, status)| status);
    let mut out: Vec<(String, Json)> = Vec::new();
    out.extend(
        statuses().filter_map(|status| text(status, "since")).min().map(|since| ("since".into(), Json::Text(since))),
    );
    out.push(("event".into(), Json::Int(statuses().map(|status| int(status, "event")).sum())));
    out.extend(statuses().filter_map(|status| text(status, "at")).max().map(|at| ("at".into(), Json::Text(at))));
    let nodes = held.iter().map(|(node, status)| {
        let mut said = vec![
            ("node".to_string(), Json::Text(node.clone().unwrap_or_default())),
            ("event".to_string(), Json::Int(int(status, "event"))),
        ];
        said.extend(text(status, "at").map(|at| ("at".to_string(), Json::Text(at))));
        said.extend(text(status, "unwritten").map(|why| ("unwritten".to_string(), Json::Text(why))));
        Json::Object(said)
    });
    out.push(("nodes".into(), Json::List(nodes.collect())));
    // A window is here on the node it is on, and each node knows those of the nodes elsewhere as they last said them.
    let mut windows: Vec<(String, (i64, i64))> = Vec::new();
    let mut asking: Vec<(String, i64)> = Vec::new();
    for status in statuses() {
        for (screen, open) in fields(status, "windows") {
            let (here, elsewhere) = (int(&open, "here"), int(&open, "elsewhere"));
            match windows.iter_mut().find(|(held, _)| *held == screen) {
                Some((_, open)) => *open = (open.0 + here, open.1.max(elsewhere)),
                None => windows.push((screen, (here, elsewhere))),
            }
        }
        for (system, calls) in fields(status, "asking") {
            let calls = if let Json::Int(calls) = calls { calls } else { 0 };
            match asking.iter_mut().find(|(held, _)| *held == system) {
                Some((_, sum)) => *sum += calls,
                None => asking.push((system, calls)),
            }
        }
    }
    let open = |(screen, (here, elsewhere)): (String, (i64, i64))| {
        (screen, Json::Object(vec![("here".into(), Json::Int(here)), ("elsewhere".into(), Json::Int(elsewhere))]))
    };
    out.push(("windows".into(), Json::Object(windows.into_iter().map(open).collect())));
    out.push(("asking".into(), Json::Object(asking.into_iter().map(|(on, calls)| (on, Json::Int(calls))).collect())));
    out.push(("waiting".into(), Json::Int(statuses().map(|status| int(status, "waiting")).sum())));
    let mut first: Vec<Json> = Vec::new();
    for (node, status) in &held {
        for mut waits in list(status, "first") {
            if let (Json::Object(said), Some(node)) = (&mut waits, node) {
                said.push(("on".into(), Json::Text(node.clone())));
            }
            first.push(waits);
        }
    }
    first.sort_by_cached_key(|waits| text(waits, "due"));
    first.truncate(usize::try_from(READ_MAX).unwrap_or(usize::MAX));
    out.push(("first".into(), Json::List(first)));
    // What only a server has. A job of `every` did not run on the node that runs it, which says how many times.
    if statuses().any(|status| status.get("every").is_some()) {
        let mut every: Vec<Json> = Vec::new();
        for job in statuses().flat_map(|status| list(status, "every")) {
            match every.iter_mut().find(|held| text(held, "job") == text(&job, "job")) {
                Some(held) if job.get("tries").is_some() => *held = job,
                Some(_) => {}
                None => every.push(job),
            }
        }
        out.push(("every".into(), Json::List(every)));
        out.push(("unset".into(), Json::List(statuses().next().map(|first| list(first, "unset")).unwrap_or_default())));
    }
    Json::Object(out)
}

// What waits to run: its effect, the event that sent it, when it is due, how many times it did not run, and the node of a
// cluster it is for.
struct Waits<'w> {
    name: &'w str,
    sent: Option<i64>,
    due: i64,
    tries: u32,
    node: Option<&'w str>,
}

/// An operator key, as `sky.operator.json` holds it: `skelpy call --remote` signs with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperatorKey {
    /// Its name, which a stamp says.
    pub id: String,
    /// Its secret.
    pub secret: String,
    /// Whether it is taken.
    pub active: bool,
}

/// What signs a call of the operator from another machine: the key, a word used once, the time, and the HMAC of the
/// call with the key's secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// The key's name.
    pub key: String,
    /// A word never used before by this key.
    pub nonce: String,
    /// When it was made, in milliseconds since 1970.
    pub time: i64,
    /// The HMAC-SHA-256 of what it signs, in hex.
    pub signature: String,
}

impl Stamp {
    /// The stamp a request holds: none when it holds no record with a key, a nonce, a time, and a signature.
    #[must_use]
    pub fn of(value: &Value) -> Option<Stamp> {
        let text = |name: &str| match value.field(name) {
            Some(Value::Text(text)) if !text.is_empty() => Some(text.to_string()),
            _ => None,
        };
        let Some(Value::Int(time)) = value.field("time") else { return None };
        Some(Stamp { key: text("key")?, nonce: text("nonce")?, time: *time, signature: text("signature")? })
    }
}

/// What a stamp signs: a call's effect, or a read's name, `read:why`; the SHA-256 of its arguments' bytes; the time;
/// the nonce; and the organisation the call runs in, in a program with a tenant.
#[must_use]
pub fn operator_text(name: &str, args: &[Value], time: i64, nonce: &str, tenant: Option<&Value>) -> String {
    let bytes = codec::encode(&Value::List(args.to_vec().into())).unwrap_or_default();
    let digest = sha256_hex(&bytes);
    let place = tenant.map(|tenant| format!(".{}", tenant.key())).unwrap_or_default();
    format!("{name}.{digest}.{time}.{nonce}{place}")
}

/// What a stamp of the operator's key signs for a read: its own name, which no effect can have.
#[must_use]
pub fn read_name(read: &str) -> String {
    format!("read:{read}")
}

/// What the server keeps to check a stamp: the keys, each nonce taken within the window, and when its clock started,
/// before which a stamp's words are not known.
#[derive(Default)]
pub(crate) struct Operator {
    keys: Vec<OperatorKey>,
    nonces: std::collections::HashMap<String, i64>,
    pub(crate) started: i64,
}

impl World {
    /// The operator's keys, read beside the program or the log.
    pub fn set_operator_keys(&mut self, keys: Vec<OperatorKey>) {
        self.operator.keys = keys;
    }

    /// Whether a stamp signs a call or a read with an active key, within the window of this server's clock, with a
    /// nonce not taken before; a stamp that holds is taken, and does not hold again.
    pub fn verify_stamp(&mut self, name: &str, args: &[Value], stamp: &Stamp, tenant: Option<&Value>) -> bool {
        let signed = self.signs(name, args, stamp, tenant);
        if !signed {
            self.server_log(
                "refused a request of an operator: its signature is of no active key, or of something else, or it is late, or was sent before",
            );
        }
        signed
    }

    fn signs(&mut self, name: &str, args: &[Value], stamp: &Stamp, tenant: Option<&Value>) -> bool {
        let Some(key) = self.operator.keys.iter().find(|key| key.id == stamp.key) else { return false };
        if !key.active || key.secret.is_empty() {
            return false;
        }
        let now = self.wall().unwrap_or(self.st.time);
        self.operator.nonces.retain(|_, time| now - *time <= STAMP_WINDOW_MS);
        if self.operator.nonces.contains_key(&stamp.nonce)
            || stamp.time < self.operator.started
            || (now - stamp.time).abs() > STAMP_WINDOW_MS
        {
            return false;
        }
        let signed = operator_text(name, args, stamp.time, &stamp.nonce, tenant);
        let code = Hash::Sha256.keyed(key.secret.as_bytes(), signed.as_bytes());
        if !skelpy_core::value::unhex(&stamp.signature).is_some_and(|given| same(&given, &code)) {
            return false;
        }
        self.operator.nonces.insert(stamp.nonce.clone(), stamp.time);
        true
    }

    /// A call of the operator, in an organisation when the program has a tenant: refused as `forbidden` when a stamp
    /// does not sign it. With the number of who waits for it, a call that waits behind another, or off the world for
    /// another system, is answered when it runs, as a window's is: a server's waits; a command's asks at once.
    pub fn operator_call(
        &mut self,
        effect: &str,
        args: Vec<Value>,
        tenant: Option<&Value>,
        stamp: Option<&Stamp>,
        reply: Option<u64>,
    ) -> Outcome {
        let outer = std::mem::replace(&mut self.given_tenant, tenant.cloned().map_or(Given::Not, Given::In));
        let outcome = if stamp.is_some_and(|stamp| !self.verify_stamp(effect, &args, stamp, tenant)) {
            Outcome::Failed("forbidden".into())
        } else {
            let operator = self.st.operator_id.clone();
            let asked = super::call::Asked {
                waits: reply.is_some(),
                replies: reply.into_iter().collect(),
                ..super::call::Asked::default()
            };
            self.call_asked(effect, "operator", args, Some(operator), asked).0
        };
        self.given_tenant = outer;
        outcome
    }

    /// Where a call of the operator runs when another node holds its domain, in the organisation it names.
    pub fn operator_route(&mut self, effect: &str, args: &[Value], tenant: Option<&Value>) -> Option<super::Elsewhere> {
        let outer = std::mem::replace(&mut self.given_tenant, tenant.cloned().map_or(Given::Not, Given::In));
        let operator = self.st.operator_id.clone();
        let away = self.route_of(effect, "operator", args, Some(operator));
        self.given_tenant = outer;
        away
    }

    /// The Id of the operator, the person of every device linked to the operator's window.
    #[must_use]
    pub fn operator_id(&self) -> &Value {
        &self.st.operator_id
    }

    /// Whether this log holds something personal of a person, in the state, in its events, or in what waits: their key is
    /// made with their first value, and kept until they are forgotten.
    #[must_use]
    pub fn holds_data_of(&self, id: &Value) -> bool {
        let key = id.key();
        self.st.marks.contains_key(&key) || self.keys.subjects().into_iter().any(|subject| person_of(subject) == key)
    }

    /// Who has not yet said they deleted a person this log forgot: each service that is sent people's data, by its name,
    /// and each other node of a cluster, `node b`. Each is asked until it says it did.
    #[must_use]
    pub fn erasing(&self, id: &Value) -> Vec<String> {
        let mut who: Vec<String> = Vec::new();
        for (_, job) in self.st.outbox.iter().filter(|(_, job)| job.args.first() == Some(id)) {
            let asked = match (job.erases(), &job.node) {
                (Some(service), _) => service.to_string(),
                (None, Some(node)) if job.kind == "forget" => format!("node {node}"),
                _ => continue,
            };
            if !who.contains(&asked) {
                who.push(asked);
            }
        }
        who
    }

    /// A shared value as a window reads it: on a node of a cluster, with what the other nodes hold of it.
    #[must_use]
    pub fn read_seen(&self, name: &str) -> Option<Value> {
        let at = *self.c.shared_at.get(name)?;
        Some(self.st.seen_value(at))
    }

    /// The callers the program names, by their names: the clock, the operator, and each gate.
    #[must_use]
    pub fn named(&self) -> Vec<(String, Value)> {
        let mut out = vec![
            ("clock".to_string(), self.st.clock_id.clone()),
            ("operator".to_string(), self.st.operator_id.clone()),
        ];
        out.extend(self.st.gates.iter().map(|(name, id)| (name.to_string(), id.clone())));
        out
    }

    /// The name that a window was opened here with, by a person written as their key, or that the program has for them.
    pub(crate) fn opened_as(&self, person: &str) -> Option<String> {
        let opened = self.st.sessions.named().filter(|(name, _)| !name.starts_with('@'));
        let opened = opened.map(|(name, session)| (name.to_string(), session.id.clone()));
        opened.chain(self.named()).find(|(_, id)| id.key() == person).map(|(name, _)| name)
    }

    /// A read of an agent, answered as JSON by a world alone.
    ///
    /// # Errors
    /// A read that is not one, or whose arguments name nothing the program holds.
    pub fn operator_read(&self, read: &str, args: &[String]) -> Result<Json, String> {
        asked_of(read, args, &[None])?;
        let held = self.operator_held(read, args, &[])?;
        operator_joined(&self.prog, &self.named(), read, args, vec![(None, held)])
    }

    /// What this world holds of a read of an agent, on a server that hosts the nodes `beside` with its own.
    ///
    /// # Errors
    /// A read that is not one, or whose arguments name nothing the program holds.
    pub fn operator_held(&self, read: &str, args: &[String], beside: &[String]) -> Result<Held, String> {
        let path = args.first().map_or("", String::as_str);
        match read {
            "state" => self.read_state(path).map(Held::Said),
            "events" => self.read_events(args).map(Held::Events),
            "logs" => {
                let lines = &self.logs.lines;
                let last = lines.iter().skip(lines.len().saturating_sub(wanted(args.first())));
                Ok(Held::Said(Json::List(last.map(|line| Json::Text(line.clone())).collect())))
            }
            "status" => Ok(Held::Said(self.read_status(beside))),
            "why" => self.wrote(path).map(Held::Events),
            _ => Err(not_a_read()),
        }
    }

    // The value a path names, as a window reads it, with a person's values said as such.
    fn read_state(&self, path: &str) -> Result<Json, String> {
        let found = value_path(&self.prog, path)?;
        let mut value = self.read_seen(&found.name).unwrap_or(Value::None);
        if let Some(id) = &found.id {
            match part_of(&value, id) {
                Some(part) => value = part,
                None => {
                    return Ok(Json::Object(vec![
                        ("path".into(), Json::Text(path.into())),
                        ("found".into(), Json::Bool(false)),
                    ]));
                }
            }
        }
        let shown = json_of(&fields_at(&value, &found.fields), &mut |_| Private::Said(PERSON));
        Ok(Json::Object(vec![
            ("path".into(), Json::Text(path.into())),
            ("found".into(), Json::Bool(true)),
            ("value".into(), shown),
        ]))
    }

    // The last events of the log, or those after one, as many as are asked for.
    fn read_events(&self, args: &[String]) -> Result<Vec<Event>, String> {
        let mut all = self.history()?;
        let wanted = wanted(args.get(1));
        match args.first().filter(|word| !word.is_empty()) {
            None => Ok(all.split_off(all.len().saturating_sub(wanted))),
            Some(word) => {
                let after = js_big_int(word)?;
                Ok(all.into_iter().filter(|event| event.seq > after).take(wanted).collect())
            }
        }
    }

    // How it goes: since when this server runs, the last event, whether the disk takes the log, the windows open, the
    // calls that ask another system now, what waits, a job of `after` or a message, what is due first first, each with
    // how many times it did not run and why, the jobs of `every`, and the variables of the environment that are not
    // set.
    fn read_status(&self, beside: &[String]) -> Json {
        let time = |at: i64| Json::Text(iso_instant(at));
        let int = |n: usize| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let jobs = self.st.pending.waits().map(|(job, due, tries)| {
            let sent = job.sent.map(|(seq, _)| seq);
            Waits { name: &job.name, sent, due, tries, node: None }
        });
        let messages = self.st.outbox.iter().map(|(_, job)| {
            let tries = self.retries.get(&(job.key.clone(), job.intent)).copied().unwrap_or(0);
            Waits { name: &job.name, sent: Some(job.intent), due: job.at, tries, node: job.node.as_deref() }
        });
        let mut waiting: Vec<Waits<'_>> = jobs.chain(messages).collect();
        let many = waiting.len();
        waiting.sort_by_key(|one| one.due);
        waiting.truncate(usize::try_from(READ_MAX).unwrap_or(usize::MAX));
        let tried = |name: &str, tries: u32| {
            let why = self.logs.why(name).filter(|_| tries > 0).map(|why| ("why".to_string(), Json::Text(why.into())));
            (tries > 0).then(|| ("tries".to_string(), Json::Int(i64::from(tries)))).into_iter().chain(why)
        };
        let first = waiting.iter().map(|one| {
            let mut said = vec![("effect".to_string(), Json::Text(one.name.to_string()))];
            said.extend(one.sent.map(|seq| ("sent_by".to_string(), Json::Int(seq))));
            said.push(("due".into(), time(one.due)));
            said.extend(one.node.map(|node| ("node".to_string(), Json::Text(node.to_string()))));
            said.extend(tried(one.name, one.tries));
            Json::Object(said)
        });
        let first = Json::List(first.collect());
        let mut out: Vec<(String, Json)> = Vec::new();
        if self.devices.clock.is_some() {
            out.push(("since".into(), time(self.operator.started)));
        }
        out.push(("event".into(), Json::Int(self.st.seq)));
        if self.st.seq > 0 {
            out.push(("at".into(), time(self.st.time)));
        }
        out.extend(self.unwritten().map(|why| ("unwritten".to_string(), Json::Text(why.to_string()))));
        out.push(("windows".into(), self.read_windows(beside)));
        out.push(("asking".into(), Json::Object(self.asking().into_iter().map(|(on, n)| (on, int(n))).collect())));
        out.push(("waiting".into(), int(many)));
        out.push(("first".into(), first));
        // What only a server has: the next runs of the clock, and the environment it was started in.
        if self.devices.clock.is_some() {
            let every = self.every_next().map(|(name, job, at, tries)| {
                let job = [("job".to_string(), Json::Text(job)), ("next".to_string(), time(at))];
                Json::Object(job.into_iter().chain(tried(name, tries)).collect())
            });
            let unset = self.unset().into_iter().map(|(env, _)| Json::Text(env));
            out.push(("every".into(), Json::List(every.collect())));
            out.push(("unset".into(), Json::List(unset.collect())));
        }
        Json::Object(out)
    }

    // How many windows are on each screen, here and on the other nodes: but for those on the nodes this one's server
    // hosts beside it, which each says of its own.
    fn read_windows(&self, beside: &[String]) -> Json {
        let mut screens: Vec<(String, (i64, i64))> = Vec::new();
        let mut add = |screen: &str, here: bool| {
            let at = screens.iter().position(|(held, _)| held == screen).unwrap_or_else(|| {
                screens.push((screen.to_string(), (0, 0)));
                screens.len() - 1
            });
            if here {
                screens[at].1.0 += 1;
            } else {
                screens[at].1.1 += 1;
            }
        };
        if let Value::List(windows) = self.presence_summary() {
            for window in windows.iter() {
                // One that has not said its screen yet is on none.
                if let Some(Value::Text(screen)) = window.field("screen").filter(|screen| **screen != Value::text("")) {
                    add(screen, true);
                }
            }
        }
        for (_, state) in self.st.sessions.named() {
            if state.remote.as_ref().is_some_and(|node| !beside.iter().any(|held| **held == **node)) {
                add(&state.screen, false);
            }
        }
        Json::Object(
            screens
                .into_iter()
                .map(|(screen, (here, elsewhere))| {
                    (
                        screen,
                        Json::Object(vec![
                            ("here".into(), Json::Int(here)),
                            ("elsewhere".into(), Json::Int(elsewhere)),
                        ]),
                    )
                })
                .collect(),
        )
    }
}

// A whole number as JavaScript's `parseInt` reads the start of a word: none when it starts with no digit.
fn js_parse_int(word: &str) -> Option<i64> {
    let word = word.trim_start();
    let (sign, digits) = match word.as_bytes().first() {
        Some(b'-') => (-1, &word[1..]),
        Some(b'+') => (1, &word[1..]),
        _ => (1, word),
    };
    let end = digits.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    Some(sign * digits[..end].parse::<i64>().unwrap_or(i64::MAX))
}

// A whole number as JavaScript's `BigInt` reads a word: the word is the number, or it is a mistake.
fn js_big_int(word: &str) -> Result<i64, String> {
    let trimmed = word.trim();
    let digits = trimmed.strip_prefix(['-', '+']).unwrap_or(trimmed);
    if trimmed.is_empty() {
        return Ok(0);
    }
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Cannot convert {word} to a BigInt"));
    }
    Ok(trimmed.parse::<i64>().unwrap_or(if trimmed.starts_with('-') { i64::MIN } else { i64::MAX }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_read_as_javascript_reads_it() {
        assert_eq!(js_parse_int("12abc"), Some(12));
        assert_eq!(js_parse_int(" -5"), Some(-5));
        assert_eq!(js_parse_int("abc"), None);
        assert_eq!(js_big_int("7"), Ok(7));
        assert!(js_big_int("x").is_err());
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_string()).collect()
    }

    #[test]
    fn a_read_is_asked_of_the_nodes_that_hold_what_it_reads() {
        let alone = [None];
        let cores = [Some("core-1".to_string()), Some("core-2".to_string()), Some("core-3".to_string())];
        // Any one reads the state as a window does; each says its status, its history, and its lines.
        assert_eq!(asked_of("state", &words(&["count"]), &cores), Ok(vec![0]));
        for read in ["status", "why", "logs"] {
            assert_eq!(asked_of(read, &words(&["count"]), &cores), Ok(vec![0, 1, 2]));
            assert_eq!(asked_of(read, &words(&["count"]), &alone), Ok(vec![0]));
        }
        // The last events are those of every node; those after one are of the node that numbers it.
        assert_eq!(asked_of("events", &words(&["", "5"]), &cores), Ok(vec![0, 1, 2]));
        assert_eq!(asked_of("events", &words(&["7", "5", "core-2"]), &cores), Ok(vec![1]));
        assert_eq!(asked_of("events", &words(&["7"]), &alone), Ok(vec![0]));
        let whose = asked_of("events", &words(&["7"]), &cores).expect_err("of which node");
        assert!(whose.ends_with("the events after 7 are asked of one of core-1, core-2, core-3"), "{whose}");
        let none = asked_of("events", &words(&["", "", "core-9"]), &cores).expect_err("no such node");
        assert_eq!(none, "this server holds no node core-9: its nodes are core-1, core-2, core-3");
        let unnamed = asked_of("events", &words(&["", "", "core-1"]), &alone).expect_err("it has no name");
        assert_eq!(unnamed, "this server is one node, with no name: it holds no node core-1");
    }

    #[test]
    fn the_status_of_a_server_that_hosts_several_nodes_is_made_of_the_status_of_each() {
        let status = |text: &str| skelpy_core::value::json::parse_json(text).expect("a status");
        let first = status(
            r#"{"since":"2026-01-01T10:00:00.000Z","event":5,"at":"2026-01-01T10:05:00.000Z",
                "windows":{"home":{"here":2,"elsewhere":3}},"asking":{"maps":1},"waiting":1,
                "first":[{"effect":"tidy","due":"2026-01-01T11:00:00.000Z"}],
                "every":[{"job":"sweep","next":"2026-01-01T12:00:00.000Z"}],"unset":["MAPS_KEY"]}"#,
        );
        let second = status(
            r#"{"since":"2026-01-01T10:00:01.000Z","event":7,"at":"2026-01-01T10:06:00.000Z","unwritten":"the disk is full",
                "windows":{"home":{"here":1,"elsewhere":0},"board":{"here":4,"elsewhere":0}},"asking":{"maps":2},"waiting":2,
                "first":[{"effect":"mend","due":"2026-01-01T10:30:00.000Z"},{"effect":"sort","due":"2026-01-01T11:30:00.000Z"}],
                "every":[{"job":"sweep","next":"2026-01-01T12:00:00.000Z","tries":2}],"unset":["MAPS_KEY"]}"#,
        );
        let held = vec![
            (Some("core-1".to_string()), Held::Said(first.clone())),
            (Some("core-2".to_string()), Held::Said(second)),
        ];
        let prog = Program::default();
        let joined = operator_joined(&prog, &[], "status", &[], held).expect("a status");
        let text = |key: &str| joined.get(key).map(Json::line).unwrap_or_default();
        // Since the first of them runs; the events of them all, and the last; those of each, and what one cannot write.
        assert_eq!(text("since"), r#""2026-01-01T10:00:00.000Z""#);
        assert_eq!((text("event"), text("at")), ("12".to_string(), r#""2026-01-01T10:06:00.000Z""#.to_string()));
        assert_eq!(
            text("nodes"),
            r#"[{"node":"core-1","event":5,"at":"2026-01-01T10:05:00.000Z"},{"node":"core-2","event":7,"at":"2026-01-01T10:06:00.000Z","unwritten":"the disk is full"}]"#
        );
        // The windows here are those of each; those elsewhere are known by each as the nodes elsewhere last said them.
        assert_eq!(text("windows"), r#"{"home":{"here":3,"elsewhere":3},"board":{"here":4,"elsewhere":0}}"#);
        assert_eq!((text("asking"), text("waiting")), (r#"{"maps":3}"#.to_string(), "3".to_string()));
        // What waits is in the order it is due, each with the node it waits on.
        assert_eq!(
            text("first"),
            r#"[{"effect":"mend","due":"2026-01-01T10:30:00.000Z","on":"core-2"},{"effect":"tidy","due":"2026-01-01T11:00:00.000Z","on":"core-1"},{"effect":"sort","due":"2026-01-01T11:30:00.000Z","on":"core-2"}]"#
        );
        // A job of `every` is said once, as the node that runs it says it, with how many times it did not run.
        assert_eq!(text("every"), r#"[{"job":"sweep","next":"2026-01-01T12:00:00.000Z","tries":2}]"#);
        assert_eq!(text("unset"), r#"["MAPS_KEY"]"#);
        // The status of a server of one node is as the node says it.
        let alone = operator_joined(&prog, &[], "status", &[], vec![(None, Held::Said(first.clone()))]);
        assert_eq!(alone, Ok(first));
    }

    #[test]
    fn a_stamp_signs_the_name_the_arguments_the_time_and_the_nonce() {
        let text = operator_text("write", &[Value::Int(1)], 5, "n", None);
        let parts: Vec<&str> = text.split('.').collect();
        assert_eq!((parts[0], parts[2], parts[3]), ("write", "5", "n"));
        assert_eq!(parts[1].len(), 64);
    }
}
