//! What a call, a test, or a window gives the evaluator: the names it reads that the code does not make (`Scope`), each
//! found by its place among the code's names, and what only the server does (`Server`): identities, the shared names a
//! call read, the rows of an aggregate, `declassify`, and messages.

use super::compile::{Compiled, Ex};
use super::test::was_done;
use super::{State, Thrown, Turn, World, drawn_id, hash_args};
use crate::log::keys::Keys;
use skelpy_core::check::program::Program;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Global, Hooks, Names, Site, Stop, Totalled};
use skelpy_core::log::event::{Event, record};
use skelpy_core::value::number::Number;
use skelpy_core::value::{Personal, Rec, Value};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::outside::rows::{Cell, Cells, row_value};
use crate::outside::{Again, Asked, Fault, Sends};
use crate::signature::is_signed;
use skelpy_core::bounds::{GIVEN_BYTES_MOST, QUERY_ROWS, READ_STEPS, written_count};
use skelpy_core::hash::same;
use skelpy_core::signature::Algorithm;
use skelpy_core::syntax::ast::Source as Reached;
use skelpy_core::syntax::show::show_type;
use skelpy_core::value::json::{Extra, How, Private, Reads, write_json};

// The name of the secret a value of a secret is.
fn secret_name(value: &Value) -> Option<&str> {
    match value {
        Value::Tag(tag) => tag.strip_prefix("secret:"),
        _ => None,
    }
}

// A call that fails as unavailable, with what the server's log says of it.
fn unavailable(detail: String) -> Stop {
    Stop::Halt { failure: "unavailable".into(), detail: Some(detail) }
}

// A value as the line of JSON another system is sent of it: a person's value open, since the program says what for, and
// a sealed one not at all. None of one that is longer than what a call may send.
pub(crate) fn sent(value: &Value) -> Result<Option<String>, String> {
    let mut sealed = false;
    let line = write_json(value, GIVEN_BYTES_MOST, &mut |held| {
        sealed |= matches!(held, Value::Sealed | Value::Locked(_));
        Private::Open
    });
    if sealed { Err("a sealed value is not sent".into()) } else { Ok(line) }
}

/// What a test says a system is asked with or answers, as it is sent: a path, a prompt, and an answer that is a text are
/// themselves, and any other value the JSON it is.
pub(crate) fn text_sent(system: &str, value: &Value, itself: bool) -> Result<String, String> {
    if itself && let Value::Text(text) = value.reveal() {
        return Ok(text.to_string());
    }
    sent(value)?.ok_or_else(|| format!("what a test says {system} is posted or answers is too long"))
}

// The answer of a model or a service as the call reads it: its text, or the kind it asks for. What it says may be a
// person's, so a mistake of it, which the server's log says, shows none of it.
fn read_answer(prog: &Program, name: &str, reads: Option<&Reads>, answer: &str) -> Result<Value, Stop> {
    let Some(reads) = reads else { return Ok(Value::text(answer)) };
    let version = |record: &str| prog.version_of(record);
    let how = How { at: &format!("the answer of {name}"), extra: Extra::Passed, shows: false, version: &version };
    reads.read(answer, how).map_err(|why| unavailable(format!("{name}: {why}")))
}

/// What a call run again with the answers of other systems holds of one: what it read it as, why it was not answered,
/// or nothing yet.
enum Held {
    Value(Value),
    Failed(Fault),
    Missing,
}

// The answer a call is run again with, by its key, read as `how` says: read once for the call, and kept read beside the
// answer as it came, so a call run again with every earlier answer does not read each again. An answer of another
// shape than the ask, which `read` gives none for, is none yet.
fn held_answer(
    answers: &mut HashMap<String, Result<crate::outside::Answer, Fault>>,
    key: &str,
    how: &str,
    read: impl FnOnce(&crate::outside::Answer) -> Result<Option<Value>, Stop>,
) -> Result<Held, Stop> {
    use crate::outside::Answer;
    let Some(entry) = answers.get_mut(key) else { return Ok(Held::Missing) };
    let answer = match entry {
        Err(fault) => return Ok(Held::Failed(fault.clone())),
        Ok(answer) => answer,
    };
    if let Answer::Read { how: done, value, .. } = answer
        && done == how
    {
        return Ok(Held::Value(value.clone()));
    }
    let raw: &Answer = match &*answer {
        Answer::Read { answer, .. } => answer,
        other => other,
    };
    let Some(value) = read(raw)? else { return Ok(Held::Missing) };
    let raw = match std::mem::replace(answer, Answer::Text(String::new())) {
        Answer::Read { answer, .. } => *answer,
        other => other,
    };
    *answer = Answer::Read { answer: Box::new(raw), how: how.to_string(), value: value.clone() };
    Ok(Held::Value(value))
}

// The rows a query gave, each checked against the record it names, and no more than a query gives.
fn checked_rows(
    prog: &Program,
    name: &str,
    read: &skelpy_core::eval::Read,
    rows: &[Vec<(String, Cell)>],
    mode: Cells,
) -> Result<Value, Stop> {
    if rows.len() > QUERY_ROWS {
        return Err(unavailable(format!(
            "{name}: a query gave more than {QUERY_ROWS} rows; ask for fewer, with limit"
        )));
    }
    let values = rows
        .iter()
        .enumerate()
        .map(|(i, row)| row_value(prog, &read.kind, row, &|| format!("row {} of a query of {name}", i + 1), mode))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|why| unavailable(format!("{name}: {why}")))?;
    if !read.one {
        return Ok(Value::List(values.into()));
    }
    if values.len() > 1 {
        return Err(unavailable(format!("{name}: one gave {} rows", values.len())));
    }
    Ok(values.into_iter().next().map_or(Value::None, |row| Value::Some(Arc::new(row))))
}

/// What a name the code reads and does not make is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Shared(usize),
    Caller,
    Now,
    Clock,
    Operator,
    Gate(usize),
    Secret(usize),
    History,
    Presence,
    Tenant,
    Anyone,
    // A name only a test's expectation reads: a window, or an effect by its name; or no name at all.
    Other,
}

/// `false`, as a guest reads `anyone`.
static NO: Value = Value::Bool(false);

/// What each name the code reads is: a shared name first, then what the server gives.
pub(crate) fn sources(prog: &Program, c: &Compiled) -> Vec<Source> {
    let gates: Vec<&str> = prog.gates().map(|(_, gate)| gate.name.as_str()).collect();
    let secrets: Vec<&str> = prog.secrets().map(|secret| secret.name.as_str()).collect();
    c.code
        .globals()
        .iter()
        .map(|name| {
            if let Some(at) = c.shared_at.get(name) {
                return Source::Shared(*at);
            }
            match &**name {
                "caller" => Source::Caller,
                "now" => Source::Now,
                "clock" => Source::Clock,
                "operator" => Source::Operator,
                "history" => Source::History,
                "presence" => Source::Presence,
                "tenant" => Source::Tenant,
                "anyone" => Source::Anyone,
                other => gates
                    .iter()
                    .position(|gate| *gate == other)
                    .map(Source::Gate)
                    .or_else(|| secrets.iter().position(|secret| *secret == other).map(Source::Secret))
                    .unwrap_or(Source::Other),
            }
        })
        .collect()
}

/// Which names an evaluation reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// An effect's: the shared state with what the call wrote, the caller, and what the server gives.
    Effect,
    /// A test's line: as an effect's, for no caller, with the history, the presence, the sessions, and the effects by
    /// name.
    Test,
    /// A test's expectation: as a line's, with the windows.
    Expect,
    /// The shared state alone, as a start reads it.
    Plain,
    /// No name but the row's, as the step of `migrate` at this place reads it.
    Migrate(usize),
}

/// The names of an evaluation.
pub(crate) struct Scope<'a> {
    pub(crate) c: &'a Compiled,
    pub(crate) st: &'a State,
    pub(crate) effects: &'a HashMap<Arc<str>, Value>,
    pub(crate) caller: &'a Value,
    pub(crate) now: Value,
    pub(crate) mode: Mode,
    pub(crate) history: OnceCell<Value>,
    pub(crate) presence: OnceCell<Value>,
}

impl Names for Scope<'_> {
    fn value(&self, name: Global<'_>) -> Option<&Value> {
        let source = self.c.sources.get(name.at as usize).copied().unwrap_or(Source::Other);
        if matches!(self.mode, Mode::Migrate(_)) {
            return None;
        }
        if let Source::Shared(at) = source {
            return Some(self.st.read(at));
        }
        if self.mode == Mode::Plain {
            return None;
        }
        match source {
            Source::Shared(_) => None,
            Source::Caller => Some(self.caller),
            Source::Now => Some(&self.now),
            Source::Clock => Some(&self.st.clock_id),
            Source::Operator => Some(&self.st.operator_id),
            Source::Gate(at) => self.st.gates.get(at).map(|(_, id)| id),
            Source::Secret(at) => self.st.secrets.get(at).map(|(_, secret)| secret),
            Source::Tenant => match &self.st.place {
                Some(super::tenant::Place::Inside(id)) => Some(id),
                _ => None,
            },
            // Inside an organisation, anyone is anyone who belongs to it, so a guest's call reads it false.
            Source::Anyone => self.st.guest.then_some(&NO),
            _ if !matches!(self.mode, Mode::Test | Mode::Expect) => None,
            Source::History => Some(self.history.get_or_init(|| history(self.st))),
            Source::Presence => Some(self.presence.get_or_init(|| {
                record(vec![("count", Value::Int(i64::try_from(self.st.present.len()).unwrap_or(i64::MAX)))])
            })),
            Source::Other => {
                self.st.sessions.get(name.name).map(|session| &session.id).or_else(|| self.effects.get(name.name))
            }
        }
    }
}

// What a test reads as `history`: whether the log is empty, its last event, and the names of its events.
fn history(st: &State) -> Value {
    let last = st.log.last().map_or_else(
        || record(vec![("name", Value::text("")), ("who", Value::None)]),
        |event| record(vec![("name", Value::text(event.name.as_str())), ("who", event.caller.clone())]),
    );
    let names: Vec<Value> = st.log.iter().map(|event| Value::text(event.name.as_str())).collect();
    record(vec![("empty", Value::Bool(st.log.is_empty())), ("last", last), ("names", Value::List(names.into()))])
}

/// What an aggregate read, for a `declassify` of it: the collection, what it adds up, the rows that went into it, and
/// whether one of them makes more than half of it.
#[derive(Clone)]
pub(crate) struct Aggregated {
    collection: String,
    shown: String,
    rows: Vec<Value>,
    dominated: bool,
}

/// What `declassify` keeps: what each aggregate read, by the expression; the rows of each release by its collection and
/// what it added up, `people@<hash>`, each row `key:value`, the hash of the key it answers to and of its value; and when
/// each collection was last released.
#[derive(Clone, Default)]
pub(crate) struct Releases {
    pub(crate) aggregates: HashMap<u32, Aggregated>,
    pub(crate) past: HashMap<String, Vec<HashSet<String>>>,
    pub(crate) at: HashMap<String, i64>,
}

impl Releases {
    /// What an event let out by `declassify`, kept by its collection and what it added up, so a total after a restart
    /// still differs by as many rows from every earlier one, and its collection is not released again sooner than it
    /// may be.
    pub(crate) fn note(&mut self, event: &Event) {
        let Some(Value::Text(key)) = event.declassify.field("key") else { return };
        let rows: HashSet<String> = event
            .declassify
            .field("contributors")
            .map(|rows| {
                rows.items()
                    .iter()
                    .filter_map(|row| match row {
                        Value::Text(text) => Some(text.to_string()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.past.entry(key.to_string()).or_default().push(rows);
        self.released_at(&event.declassify, event.time);
    }

    /// A release committed, at its event's time: its collection is released again no sooner than
    /// `DECLASSIFY_EVERY_MS` after. A log read again from its events notes each the same way.
    pub(crate) fn released_at(&mut self, declassify: &Value, time: i64) {
        let Some(Value::Text(collection)) = declassify.field("collection") else { return };
        let at = self.at.entry(collection.to_string()).or_insert(time);
        *at = (*at).max(time);
    }

    /// The releases a checkpoint kept, of the time it was written: each of their collections was last released then at
    /// the latest, so it is held as released then, and a server started again does not release sooner than it would
    /// have run on.
    pub(crate) fn restored(&mut self, key: &str, checkpoint_time: i64) {
        let Some((collection, _)) = key.rsplit_once('@') else { return };
        let at = self.at.entry(collection.to_string()).or_insert(checkpoint_time);
        *at = (*at).max(checkpoint_time);
    }
}

// The hashes a row is counted by in a release, each of 128 bits: the key it answers to, its `id` or itself, and its
// value. A person's value is sealed by their key in both, so neither is read back to them once they are forgotten.
fn contribution(keys: &mut Keys, row: &Value, at: i64) -> (String, String) {
    let held = hash_args(keys, std::slice::from_ref(row), at);
    let identity = match row.field("id") {
        Some(id) if matches!(row, Value::Rec(_)) => {
            // The key of a row that holds a person's values is sealed with each of their keys.
            let mut subjects: Vec<Value> = Vec::new();
            if let Value::Rec(rec) = row {
                for (_, field) in rec.iter() {
                    if let Value::Personal(personal) = field
                        && !subjects.contains(&personal.subject)
                    {
                        subjects.push(personal.subject.clone());
                    }
                }
            }
            let mut parts = vec![id.reveal().clone()];
            parts.extend(subjects.into_iter().map(|subject| {
                Value::Personal(Arc::new(Personal { subject, value: Value::None, until: None, readers: Vec::new() }))
            }));
            hash_args(keys, &[Value::List(parts.into())], at)
        }
        _ => held.clone(),
    };
    (identity[..32].to_string(), held[..32].to_string())
}

// By how many rows a release differs from one before it: the rows only in one of them, and those in both whose value
// changed, each once. A release written before rows were counted by their keys holds the hash of each row's value
// alone; against it, a row that changed is only known as one gone and one come, so the larger of the two sides is
// taken, which counts no row that did not change and is never more than the rows that differ.
fn differ(now: &HashMap<&str, &str>, before: &HashSet<String>) -> usize {
    let (mut same, mut both) = (0, 0);
    let mut legacy: Option<HashSet<&str>> = None;
    for row in before {
        let Some((identity, held)) = row.split_once(':') else {
            legacy.get_or_insert_with(HashSet::new).insert(row.get(..32).unwrap_or(row));
            continue;
        };
        if let Some(value) = now.get(identity) {
            both += 1;
            if *value == held {
                same += 1;
            }
        }
    }
    if let Some(legacy) = legacy {
        let values: HashSet<&str> = now.values().copied().collect();
        let gone = legacy.iter().filter(|held| !values.contains(*held)).count();
        let come = values.iter().filter(|held| !legacy.contains(*held)).count();
        return gone.max(come);
    }
    (before.len() - same) + (now.len() - both)
}

// Whether one of the values of a total makes more than half of it: of amounts and numbers, by their size; a count is
// of rows that each count one.
fn dominated(each: &[Value]) -> bool {
    #[allow(clippy::cast_precision_loss)]
    let size = |value: &Value| match value.reveal() {
        Value::Int(n) | Value::Duration(n) | Value::Money { amount: n, .. } => (*n as f64).abs(),
        Value::Bool(held) => f64::from(u8::from(*held)),
        number => number.show().parse::<f64>().map_or(0.0, f64::abs),
    };
    let (mut most, mut all) = (0.0_f64, 0.0_f64);
    for value in each {
        let size = size(value);
        most = most.max(size);
        all += size;
    }
    most * 2.0 > all
}

/// What only the server does, for an evaluation.
pub(crate) struct Server<'a> {
    pub(crate) prog: &'a Program,
    pub(crate) c: &'a Compiled,
    pub(crate) st: &'a State,
    pub(crate) turn: &'a mut Turn,
    pub(crate) rel: &'a mut Releases,
    pub(crate) keys: &'a mut Keys,
    pub(crate) ids: super::Ids,
    pub(crate) next_id: &'a mut u32,
    /// On a node of a cluster, what it holds, so a new `Id` is one that falls on it.
    pub(crate) placed: Option<&'a crate::cluster::Placed>,
    /// The databases, models, and services the program reaches.
    pub(crate) outside: &'a mut crate::outside::Outside,
    pub(crate) spare: &'a mut Machine,
    pub(crate) inside: bool,
    /// The record a step of `migrate` makes and the version it goes to; any other it makes is as the program has it.
    pub(crate) made_at: Option<(&'a str, i64)>,
}

impl Server<'_> {
    // The text of a secret, which the environment says, or the test; none of one that is not set, which nothing is
    // checked with.
    fn held(&self, secret: &Value) -> Result<Option<String>, Stop> {
        let name = if let Value::Tag(tag) = secret { tag.strip_prefix("secret:") } else { None };
        let name = name.ok_or_else(|| Stop::said("verify needs a secret"))?;
        let held = if self.outside.is_of_a_test() {
            self.outside.stand_ins().held(name)
        } else {
            let at = self.st.secrets.iter().position(|(held, _)| **held == *name);
            at.and_then(|at| self.st.material.get(at)).cloned().unwrap_or_default()
        };
        Ok((!held.is_empty()).then_some(held))
    }

    // A call that another system did not answer: what the server's log says of it, and, for the clock, whether the call
    // may be run again later.
    fn unanswered(&mut self, name: &str, fault: &Fault) -> Stop {
        let asking = &mut self.outside.asking;
        asking.posted |= fault.again == Again::Repeats;
        asking.unanswered = fault.again == Again::Helps;
        unavailable(format!("{name}: {}", fault.why))
    }

    // The rows of a query of a database that is not the stand-in, read as the record it names.
    fn read_link(
        &mut self,
        name: &str,
        secret: &skelpy_core::syntax::ast::Secret,
        sql: &str,
        params: &[Value],
        read: &skelpy_core::eval::Read,
    ) -> Result<Value, Stop> {
        let at = self.st.secrets.iter().position(|(held, _)| **held == *name);
        let address = at.and_then(|at| self.st.material.get(at)).cloned().unwrap_or_default();
        // A server's call waits for a database off the world: it is run again with the rows, which are read once for the
        // call however often it is run again. A file of SQLite is asked here first, and answers most reads at once.
        if self.outside.waits && matches!(secret.source, Reached::Postgres | Reached::Mysql | Reached::Sqlite) {
            let bytes = skelpy_core::value::codec::encode(&Value::List(params.to_vec().into())).unwrap_or_default();
            let key = format!("{name}\0{sql}\0{}", skelpy_core::value::hex(&bytes));
            let how = format!("{}{}", show_type(&read.kind), if read.one { "?" } else { "" });
            let prog = self.prog;
            let held = held_answer(&mut self.outside.answers, &key, &how, |answer| match answer {
                crate::outside::Answer::Rows(rows, cells) => checked_rows(prog, name, read, rows, *cells).map(Some),
                _ => Ok(None),
            })?;
            return match held {
                Held::Value(rows) => Ok(rows),
                Held::Failed(fault) => Err(self.unanswered(name, &fault)),
                Held::Missing => {
                    if let Some(rows) = self.read_at_once(name, secret, &address, sql, params) {
                        let (rows, cells) = rows.map_err(|fault| self.unanswered(name, &fault))?;
                        return checked_rows(self.prog, name, read, &rows, cells);
                    }
                    let ask = crate::outside::Ask::Read {
                        way: self.outside.way(address),
                        secret: secret.clone(),
                        sql: sql.to_string(),
                        params: params.to_vec(),
                    };
                    let sends = if read.personal { Sends::Theirs } else { Sends::Nothing };
                    let answered = self.outside.answers.len();
                    Err(self.outside.asking.meet(key, sends, answered, ask))
                }
            };
        }
        let mut databases = self.outside.databases();
        let rows = match databases.link(name, secret, &address, &self.outside.data_dir) {
            Ok(link) => link.read(sql, params, QUERY_ROWS).map(|rows| (rows, link.cells())),
            Err(why) => Err(Fault::for_now(why)),
        };
        drop(databases);
        let (rows, cells) = rows.map_err(|fault| self.unanswered(name, &fault))?;
        checked_rows(self.prog, name, read, &rows, cells)
    }

    // The rows a file of SQLite gives in a moment: none when it takes longer, and while a write of it is off the world,
    // which a read made after it reads what it wrote of. A test's is asked off the world each time, so what happens
    // before it answers is a simulation's to choose, and not the machine's.
    fn read_at_once(
        &mut self,
        name: &str,
        secret: &skelpy_core::syntax::ast::Secret,
        address: &str,
        sql: &str,
        params: &[Value],
    ) -> Option<Result<Read, Fault>> {
        if secret.source != Reached::Sqlite || self.outside.writing.to(name) > 0 || self.outside.is_of_a_test() {
            return None;
        }
        let mut databases = self.outside.databases();
        let link = match databases.link(name, secret, address, &self.outside.data_dir) {
            Ok(link) => link,
            Err(why) => return Some(Err(Fault::for_now(why))),
        };
        let cells = link.cells();
        let crate::outside::Link::Sqlite(file) = link else { return None };
        Some(file.read_at_once(sql, params, QUERY_ROWS)?.map(|rows| (rows, cells)))
    }
}

// The rows a database gave, and how its columns read.
type Read = (Vec<Vec<(String, Cell)>>, Cells);

impl Server<'_> {
    // What a system answered, kept for the event of the call: who was asked, and what came back. An answer to a call
    // that was sent a person's data is not kept here: a value in an effect does not say whose it is, so no key would
    // seal it and no forget clear it; it reaches the log where the program writes it, in a field of its person.
    fn keep_answer(&mut self, from: &str, personal: bool, answer: &Value) {
        // The rows of a record with a person's field keep that field marked with its person, so the event seals it with
        // their key and a forget clears it, as a write of the row would.
        let c = self.c;
        let kept = if personal {
            Value::None
        } else {
            skelpy_core::value::personal::seal_value(answer.clone(), &|record| c.marks(record), Some(self.st.time))
        };
        self.turn.answers.push(skelpy_core::log::event::record(vec![("from", Value::text(from)), ("answer", kept)]));
    }
}

impl Hooks for Server<'_> {
    fn server(&self) -> bool {
        self.inside
    }

    fn read(&mut self, name: Global<'_>) {
        if !self.turn.reads_on {
            return;
        }
        if let Some(super::scope::Source::Shared(_)) = self.c.sources.get(name.at as usize)
            && !self.turn.reads.iter().any(|(read, _)| **read == *name.name)
        {
            self.turn.reads.push((name.name.into(), self.st.seq));
        }
    }

    fn version(&self, record: &str) -> i64 {
        match self.made_at {
            Some((made, version)) if made == record => version,
            _ => self.prog.version_of(record),
        }
    }

    fn query(
        &mut self,
        db: &Value,
        sql: &str,
        params: Vec<Value>,
        read: &skelpy_core::eval::Read,
    ) -> Result<Value, Stop> {
        if !self.inside {
            return Err(Stop::said("query is only available on the server"));
        }
        let name = secret_name(db).ok_or_else(|| Stop::said("query needs a secret"))?;
        let prog = self.prog;
        let secret = prog
            .secret(name)
            .filter(|secret| {
                matches!(secret.source, Reached::Connect | Reached::Sqlite | Reached::Postgres | Reached::Mysql)
            })
            .ok_or_else(|| Stop::said("query needs a connection"))?;
        let at = self.st.secrets.iter().position(|(held, _)| **held == *name);
        if at.and_then(|at| self.st.material.get(at)).is_some_and(|material| material == "down") {
            return Err(Stop::said(format!("connection {name} is down")));
        }
        if secret.source != Reached::Connect {
            let rows = self.read_link(name, secret, sql, &params, read)?;
            self.keep_answer(name, read.personal, &rows);
            return Ok(rows);
        }
        let rows = self.outside.databases().query(name, sql, &params).map_err(Stop::said)?;
        let rows: Vec<Vec<(String, Cell)>> = rows
            .items()
            .iter()
            .map(|row| match row {
                Value::Rec(rec) => {
                    rec.iter().map(|(name, value)| (name.to_string(), Cell::Value(value.clone()))).collect()
                }
                _ => Vec::new(),
            })
            .collect();
        let rows = checked_rows(prog, name, read, &rows, Cells::default())?;
        self.keep_answer(name, read.personal, &rows);
        Ok(rows)
    }

    fn outside(
        &mut self,
        system: &Value,
        method: &str,
        args: Vec<Value>,
        reads: Option<&Reads>,
        personal: bool,
    ) -> Result<Value, Stop> {
        if !self.inside {
            return Err(Stop::said(format!("{method} is only available on the server")));
        }
        let name = secret_name(system).ok_or_else(|| Stop::said(format!("{method} needs a secret")))?;
        let prog = self.prog;
        let secret = prog
            .secret(name)
            .filter(|secret| matches!(secret.source, Reached::Model | Reached::Http))
            .ok_or_else(|| Stop::said(format!("{name} is not a model or a service")))?;
        let text = |value: Option<&Value>| match value.map(Value::reveal) {
            Some(Value::Text(text)) => Ok(text.to_string()),
            _ => Err(Stop::said(format!("{method} takes a Text"))),
        };
        // What a call posted is known by its place among what it posts, and not by what it sends: run again, it has
        // the answer of what was posted, and posts nothing else in its place, though the state it reads changed.
        let mut place = None;
        let asked = match method {
            "ask" => Asked::Ask(text(args.first())?),
            "get" => Asked::Get(text(args.first())?),
            _ => {
                let path = text(args.first())?;
                let body = sent(args.get(1).unwrap_or(&Value::None)).map_err(Stop::said)?;
                let long = || Stop::said(format!("what {name} is posted is above {GIVEN_BYTES_MOST} bytes"));
                let body = body.ok_or_else(long)?;
                let nth = self.outside.asking.place_of_post(name, &path);
                place = Some(format!("{name}\0post {path}\0{nth}"));
                let once = secret.once_by.is_some();
                let known = if once { self.outside.asking.post_key(name, &path, nth) } else { String::new() };
                Asked::Post(path, body, known)
            }
        };
        // One the service would not know, sent again.
        let unknown = matches!(&asked, Asked::Post(_, _, known) if known.is_empty());
        let at = self.st.secrets.iter().position(|(held, _)| **held == *name);
        let key = at.and_then(|at| self.st.material.get(at)).map_or("", String::as_str);
        // A server's call waits for a model or a service off the world, as for a database.
        let read = if self.outside.waits && crate::outside::Outside::reached(secret) {
            let asking = place.unwrap_or_else(|| format!("{name}\0{}", asked.known_by()));
            let how = reads.map_or_else(String::new, Reads::shown);
            let held = held_answer(&mut self.outside.answers, &asking, &how, |answer| match answer {
                crate::outside::Answer::Text(text) => read_answer(prog, name, reads, text).map(Some),
                _ => Ok(None),
            });
            self.outside.asking.posted |= unknown && !matches!(held, Ok(Held::Failed(_) | Held::Missing));
            match held? {
                Held::Value(read) => read,
                Held::Failed(fault) => return Err(self.unanswered(name, &fault)),
                Held::Missing => {
                    let by = match self.outside.answers(secret, key) {
                        Ok(by) => by,
                        Err(fault) => return Err(self.unanswered(name, &fault)),
                    };
                    let sends = match &asked {
                        Asked::Post(..) => Sends::Post,
                        _ if personal => Sends::Theirs,
                        _ => Sends::Nothing,
                    };
                    let answered = self.outside.answers.len();
                    let ask = crate::outside::Ask::Answer { by, asked };
                    return Err(self.outside.asking.meet(asking, sends, answered, ask));
                }
            }
        } else {
            let answer = match self.outside.answers(secret, key).and_then(|by| by.answer(&asked)) {
                Ok(answer) => answer,
                Err(fault) => return Err(self.unanswered(name, &fault)),
            };
            self.outside.asking.posted |= unknown;
            read_answer(prog, name, reads, &answer)?
        };
        self.keep_answer(name, personal, &read);
        Ok(read)
    }

    fn verify(&mut self, secret: &Value, text: &str) -> Result<bool, Stop> {
        let held = self.held(secret)?;
        Ok(held.is_some_and(|held| same(held.as_bytes(), text.as_bytes())))
    }

    fn signed(&mut self, by: Algorithm, key: &Value, message: &[u8], signature: &[u8]) -> Result<bool, Stop> {
        if let Value::Bytes(key) = key {
            return Ok(is_signed(by, key, message, signature));
        }
        let held = self.held(key)?;
        Ok(held.is_some_and(|held| is_signed(by, held.as_bytes(), message, signature)))
    }

    fn times_asked(&self, system: &str, method: &str, with: &[Option<Value>]) -> Result<i64, Stop> {
        let mut texts = Vec::with_capacity(with.len());
        for (at, value) in with.iter().enumerate() {
            texts.push(value.as_ref().map(|value| text_sent(system, value, at == 0)).transpose().map_err(Stop::said)?);
        }
        Ok(self.outside.stand_ins().times(system, method, &texts))
    }

    fn id_new(&mut self) -> Result<Value, Stop> {
        if !self.inside {
            return Err(Stop::said("Id.new is only available inside an effect"));
        }
        Ok(drawn_id(self.ids, self.next_id, self.placed))
    }

    fn on_aggregate(&mut self, total: &Totalled, rows: &[Value], each: &[Value]) {
        // The rows that went into a sum or a count; every row a mean reads moves it, a zero too, and one whose value was
        // forgotten moves nothing. Each is known by a
        // hash in which a person's values are sealed when a `declassify` asks for them, and not before, since most
        // aggregates are never released.
        let counted: Vec<Value> = rows
            .iter()
            .zip(each)
            .filter(|(_, value)| match value {
                Value::Forgotten => false,
                _ if total.mean => true,
                Value::Bool(held) => *held,
                Value::Money { amount, .. } | Value::Duration(amount) => *amount != 0,
                number => Number::of_value(number).is_none_or(|kind| kind.zero() != **number),
            })
            .map(|(row, _)| row.clone())
            .collect();
        let of = Aggregated {
            collection: total.collection.clone(),
            shown: total.shown.clone(),
            rows: counted,
            dominated: dominated(each),
        };
        self.rel.aggregates.insert(total.site.id, of);
    }

    fn declassify(&mut self, site: &Site, least: usize, value: Value) -> Result<Value, Stop> {
        if !self.inside {
            return Err(Stop::said("declassify is only available inside an effect"));
        }
        let halt = |failure: &str| Stop::Halt { failure: failure.to_string(), detail: None };
        // An event keeps one release: a call that let one out lets out no other.
        if !matches!(self.turn.declassify, Value::None) {
            return Err(halt("quota"));
        }
        let Some(of) = self.rel.aggregates.get(&site.id) else { return Err(halt("forbidden")) };
        // A total that one row makes most of says nearly that row's value, however many others are in it.
        if of.dominated {
            return Err(halt("too_few"));
        }
        let (collection, counted) = (of.collection.clone(), &of.rows);
        // A release is known by what it adds up and not by its line, which moves when the program is edited.
        let key = format!("{collection}@{}", &skelpy_core::hash::sha256_hex(of.shown.as_bytes())[..32]);
        // Each row once, by the key it answers to, with the hash of its value, in the order the aggregate read them.
        let mut contributors: Vec<String> = Vec::with_capacity(counted.len());
        let mut seen: HashMap<String, usize> = HashMap::with_capacity(counted.len());
        for row in counted {
            let (mut identity, held) = contribution(self.keys, row, self.st.seq + 1);
            // Two rows that answer to one key are two rows, each counted once.
            let twins = seen.entry(identity.clone()).or_insert(0);
            *twins += 1;
            if *twins > 1 {
                identity = format!("{identity}#{twins}");
            }
            contributors.push(format!("{identity}:{held}"));
        }
        if contributors.len() < least {
            return Err(halt("too_few"));
        }
        // Every earlier release of the collection is compared, whatever it added up: two totals over rows that differ by few
        // say those few by their difference. Two that add up something else of the very same rows do not differ by any.
        let now: HashMap<&str, &str> = contributors.iter().filter_map(|row| row.split_once(':')).collect();
        for (other, earlier) in &self.rel.past {
            let same = *other == key;
            if !same && other.rsplit_once('@').is_none_or(|(of, _)| *of != *collection) {
                continue;
            }
            if earlier.iter().map(|before| differ(&now, before)).any(|rows| rows < least && (same || rows > 0)) {
                return Err(halt("too_few"));
            }
        }
        if let Some(last) = self.rel.at.get(&collection)
            && self.st.now() - last < skelpy_core::bounds::DECLASSIFY_EVERY_MS
        {
            return Err(halt("quota"));
        }
        // When the collection was released is noted once the call commits, as what it let out is.
        self.turn.declassify = record(vec![
            ("collection", Value::text(collection)),
            ("rows", Value::Int(i64::try_from(contributors.len()).unwrap_or(i64::MAX))),
            ("result", value.clone()),
            ("key", Value::text(key)),
            ("contributors", Value::List(contributors.into_iter().map(Value::text).collect::<Vec<_>>().into())),
        ]);
        Ok(value)
    }

    fn steps(&self) -> u64 {
        self.turn.steps.as_ref().map_or(READ_STEPS, |steps| steps.left)
    }

    fn spent(&mut self, taken: u64) {
        if let Some(steps) = &mut self.turn.steps {
            steps.left = steps.left.saturating_sub(taken);
        }
    }

    fn forgotten(&self, who: &Value) -> bool {
        super::forget::is_forgotten(self.st, who)
    }

    fn is_message(&self, name: &str) -> bool {
        self.c.messages.contains_key(name)
    }

    fn message(&mut self, name: &str, args: Vec<Value>, names: &dyn Names) -> Result<Value, Stop> {
        let halt = |failure: &str| Stop::Halt { failure: failure.to_string(), detail: None };
        let Some(message) = self.c.messages.get(name) else { return Err(halt("unavailable")) };
        let row = match args.as_slice() {
            [Value::Some(inner)] => (**inner).clone(),
            [row] => row.clone(),
            _ => return Err(halt("unavailable")),
        };
        let Value::Rec(row) = row else { return Err(halt("unavailable")) };
        let decl = self.prog.record(message.of.as_str());
        if let Some(allow) = &message.allow {
            let fields: Vec<Value> = decl
                .map(|record| {
                    record
                        .fields
                        .iter()
                        .map(|field| row.get(&field.name).map_or(Value::None, |v| v.reveal().clone()))
                        .collect()
                })
                .unwrap_or_default();
            let mut server = Server {
                prog: self.prog,
                c: self.c,
                st: self.st,
                turn: self.turn,
                rel: self.rel,
                keys: self.keys,
                ids: self.ids,
                next_id: self.next_id,
                placed: self.placed,
                outside: self.outside,
                spare: &mut Machine::new(),
                inside: self.inside,
                made_at: self.made_at,
            };
            let held = self.spare.run(&self.c.code, allow.func, fields, &mut server, names)?;
            if !held.is_truthy() {
                return Err(halt("forbidden"));
            }
        }
        let mut fields: Vec<(Arc<str>, Value)> = Vec::new();
        for field_name in &message.fields {
            let Some(found) = row.get(field_name) else { continue };
            let personal = decl.and_then(|record| record.fields.iter().find(|field| field.name == *field_name));
            let value = match personal.and_then(|field| field.personal.as_ref()) {
                Some(whose) if !matches!(found, Value::Personal(_)) => {
                    let subject = row.get(whose).map_or(Value::None, |v| v.reveal().clone());
                    Value::Personal(Arc::new(Personal {
                        subject,
                        value: found.clone(),
                        until: None,
                        readers: Vec::new(),
                    }))
                }
                _ => found.clone(),
            };
            fields.push((field_name.as_str().into(), value));
        }
        let version = row.ty().as_ref().map_or(1, |(_, version)| *version);
        Ok(Value::Rec(Rec::sorted_as(fields, Some((message.of.as_str().into(), version)))))
    }
}

impl World {
    // The names and the hooks of an evaluation, and the machine that runs it, each a part of the world of its own.
    fn evaluation<'w>(&'w mut self, mode: Mode, caller: &'w Value) -> (Scope<'w>, Server<'w>, &'w mut Machine) {
        let World { prog, c, st, turn, rel, keys, ids, next_id, machine, spare, effect_texts, node, outside, .. } =
            self;
        let scope = Scope {
            c,
            st,
            effects: effect_texts,
            caller,
            now: Value::Time(st.now()),
            mode,
            history: OnceCell::new(),
            presence: OnceCell::new(),
        };
        let server = Server {
            prog,
            c,
            st,
            turn,
            rel,
            keys,
            ids: *ids,
            next_id,
            placed: node.as_ref().map(|node| &*node.placed),
            outside,
            spare,
            inside: !matches!(mode, Mode::Migrate(_)),
            made_at: match mode {
                Mode::Migrate(at) => Some((c.migrates[at].record.as_str(), c.migrates[at].to)),
                _ => None,
            },
        };
        (scope, server, machine)
    }

    // Why an evaluation stopped: one of a call that took all the steps its effect gives it says so in the server's log.
    fn stopped(&self, stop: Stop) -> Thrown {
        match (&stop, &self.turn.steps) {
            (Stop::Spent(at), Some(steps)) => unavailable(format!(
                "{} took the {} steps a call of it takes at most{at}: a loop of it does not end, or its header says more, `steps {}`",
                steps.of,
                written_count(steps.given.cast_signed()),
                written_count(skelpy_core::bounds::STEPS_MOST)
            ))
            .into(),
            _ => stop.into(),
        }
    }

    // A line of a test reads no name of a call that was not done; and a line of an effect none that is an answer
    // still to come, where the run waits.
    fn may_read(&self, ex: &Ex, frame: &[Value], mode: Mode) -> Result<(), Thrown> {
        if self.reads_awaited(ex, mode) {
            return Err(Thrown::Wait);
        }
        if !matches!(mode, Mode::Test | Mode::Expect) {
            return Ok(());
        }
        ex.args.iter().try_for_each(|slot| was_done(&frame[usize::from(*slot)]))
    }

    /// Whether an expression of an effect reads a name whose value is an answer still to come.
    pub(crate) fn reads_awaited(&self, ex: &Ex, mode: Mode) -> bool {
        let asking = &self.outside.asking;
        mode == Mode::Effect && !asking.names.is_empty() && ex.args.iter().any(|slot| asking.waits_for(*slot))
    }

    /// The value of an expression of the code, given the frame whose names it reads.
    pub(crate) fn eval(&mut self, ex: &Ex, frame: &[Value], mode: Mode, caller: &Value) -> Result<Value, Thrown> {
        self.may_read(ex, frame, mode)?;
        let code = self.c.clone();
        let (scope, mut server, machine) = self.evaluation(mode, caller);
        let args = ex.args.iter().map(|slot| frame[usize::from(*slot)].clone());
        let ran = machine.run(&code.code, ex.func, args, &mut server, &scope);
        ran.map_err(|stop| self.stopped(stop))
    }

    /// The value of a condition, and the values of the names it binds when it holds.
    pub(crate) fn eval_bound(
        &mut self,
        ex: &Ex,
        frame: &[Value],
        mode: Mode,
        caller: &Value,
        binds: &mut Vec<Value>,
    ) -> Result<Value, Thrown> {
        self.may_read(ex, frame, mode)?;
        let code = self.c.clone();
        let (scope, mut server, machine) = self.evaluation(mode, caller);
        let args = ex.args.iter().map(|slot| frame[usize::from(*slot)].clone());
        let ran = machine.run_bound(&code.code, ex.func, args, &mut server, &scope, binds);
        ran.map_err(|stop| self.stopped(stop))
    }

    /// The value of a function of the code given its arguments, as a step of `migrate` or a message's `allow` is.
    pub(crate) fn eval_with(&mut self, func: usize, args: Vec<Value>, mode: Mode) -> Result<Value, Thrown> {
        let code = self.c.clone();
        let (scope, mut server, machine) = self.evaluation(mode, &Value::None);
        Ok(machine.run(&code.code, func, args, &mut server, &scope)?)
    }
}
