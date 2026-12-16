//! What a call, a test, or a window gives the evaluator: the names it reads that the code does not make (`Scope`), each
//! found by its place among the code's names, and what only the server does (`Server`): identities, the shared names a
//! call read, the rows of an aggregate, `declassify`, and messages.

use super::compile::{Compiled, Ex};
use super::{State, Thrown, Turn, World, hash_args, make_id};
use crate::log::keys::Keys;
use skelpy_core::check::program::Program;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Global, Hooks, Names, Site, Stop, Totalled};
use skelpy_core::log::event::record;
use skelpy_core::value::{Personal, Rec, Value};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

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
    /// A test's line: as an effect's, for no caller.
    Test,
    /// A test's expectation: as a line's, with the history, the presence, the windows, and the effects by name.
    Expect,
    /// The shared state alone, as a start reads it.
    Plain,
    /// The shared state alone, without the server, as a window's start values are worked out.
    Window,
    /// No name but the row's, as a step of `migrate` reads it, whose records are of the version it goes to.
    Migrate(i64),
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
        if matches!(self.mode, Mode::Plain | Mode::Window) {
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
            _ if self.mode != Mode::Expect => None,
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

/// What `declassify` keeps: the rows each aggregate read, by the expression, the rows of each release by its line,
/// and when each collection was last released.
#[derive(Default)]
pub(crate) struct Releases {
    pub(crate) aggregates: HashMap<u32, (String, Vec<String>)>,
    pub(crate) past: HashMap<String, Vec<HashSet<String>>>,
    pub(crate) at: HashMap<String, i64>,
}

/// A total is published when at least this many rows went into it.
const DECLASSIFY_MIN: usize = 5;
/// And no sooner after the last release of its collection than this.
const DECLASSIFY_EVERY: i64 = 60_000;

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
    pub(crate) spare: &'a mut Machine,
    pub(crate) inside: bool,
    /// The version every record made is of, as a step of `migrate` makes them.
    pub(crate) made_at: Option<i64>,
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

    fn version(&self, record: &str) -> Option<i64> {
        self.made_at.or_else(|| self.prog.version.get(record).copied())
    }

    fn pure_depth(&self) -> Option<usize> {
        Some(32)
    }

    fn verify(&mut self, secret: &Value, text: &str) -> Result<bool, Stop> {
        let name = match secret {
            Value::Tag(tag) => tag.strip_prefix("secret:"),
            _ => None,
        };
        let Some(name) = name else { return Err(Stop::said("verify needs a secret")) };
        let at = self.st.secrets.iter().position(|(held, _)| **held == *name);
        let material = at.and_then(|at| self.st.material.get(at)).map_or("", String::as_str);
        if material.is_empty() {
            return Ok(false);
        }
        // Compared by their hashes, which take as long whatever the text is.
        let digest = |bytes: &[u8]| {
            let mut hash = skelpy_core::hash::Sha256::new();
            hash.update(bytes);
            hash.finish()
        };
        let (a, b) = (digest(material.as_bytes()), digest(text.as_bytes()));
        Ok(a.iter().zip(&b).fold(0u8, |differ, (x, y)| differ | (x ^ y)) == 0)
    }

    fn id_new(&mut self) -> Result<Value, Stop> {
        if !self.inside {
            return Err(Stop::said("Id.new is only available inside an effect"));
        }
        // On a node of a cluster, an Id is drawn until it falls on the node, so a row made with it stays there.
        loop {
            let n = *self.next_id;
            *self.next_id += 1;
            let id = make_id(self.ids, n);
            if self.placed.is_none_or(|placed| placed.holds(&id)) {
                return Ok(id);
            }
        }
    }

    fn on_aggregate(&mut self, total: &Totalled, rows: &[Value], each: &[Value]) {
        // The rows that went into a sum or a count, each known by a hash in which a person's values are sealed. Every
        // row a mean reads moves it, a zero too.
        let counted: Vec<Value> = rows
            .iter()
            .zip(each)
            .filter(|(_, value)| {
                total.mean
                    || match value {
                        Value::Bool(held) => *held,
                        Value::Int(n) => *n != 0,
                        Value::Money { amount, .. } => *amount != 0,
                        _ => true,
                    }
            })
            .map(|(row, _)| row.clone())
            .collect();
        let hashes = counted.iter().map(|row| hash_args(self.keys, std::slice::from_ref(row))).collect();
        self.rel.aggregates.insert(total.site.id, (total.collection.clone(), hashes));
    }

    fn declassify(&mut self, site: &Site, value: Value) -> Result<Value, Stop> {
        if !self.inside {
            return Err(Stop::said("declassify is only available inside an effect"));
        }
        let halt = |failure: &str| Stop::Halt { failure: failure.to_string(), detail: None };
        let Some((collection, rows)) = self.rel.aggregates.get(&site.id) else { return Err(halt("forbidden")) };
        let key = format!("{collection}@{}:{}", site.span.line, site.span.col);
        // Each row once, in the order the aggregate read them.
        let mut order: Vec<String> = Vec::new();
        let mut rows_seen: HashSet<String> = HashSet::new();
        for row in rows {
            if rows_seen.insert(row.clone()) {
                order.push(row.clone());
            }
        }
        let rows = rows_seen;
        if rows.len() < DECLASSIFY_MIN {
            return Err(halt("too_few"));
        }
        for before in self.rel.past.get(&key).into_iter().flatten() {
            let differ = rows.difference(before).count() + before.difference(&rows).count();
            if differ < DECLASSIFY_MIN {
                return Err(halt("too_few"));
            }
        }
        let collection = collection.clone();
        if let Some(last) = self.rel.at.get(&collection)
            && self.st.time - last < DECLASSIFY_EVERY
        {
            return Err(halt("quota"));
        }
        self.rel.at.insert(collection.clone(), self.st.time);
        let contributors = order;
        self.turn.declassify = record(vec![
            ("collection", Value::text(collection)),
            ("rows", Value::Int(i64::try_from(contributors.len()).unwrap_or(i64::MAX))),
            ("result", value.clone()),
            ("key", Value::text(key)),
            ("contributors", Value::List(contributors.into_iter().map(Value::text).collect::<Vec<_>>().into())),
        ]);
        Ok(value)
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
        let decl = self.prog.record(&message.of);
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
        let mut made = Rec::sorted(fields);
        let version = row.ty.as_ref().map_or(1, |(_, version)| *version);
        made.ty = Some((message.of.as_str().into(), version));
        Ok(Value::Rec(Arc::new(made)))
    }
}

impl World {
    // The names and the hooks of an evaluation, and the machine that runs it, each a part of the world of its own.
    fn evaluation<'w>(&'w mut self, mode: Mode, caller: &'w Value) -> (Scope<'w>, Server<'w>, &'w mut Machine) {
        let World { prog, c, st, turn, rel, keys, ids, next_id, machine, spare, effect_texts, node, .. } = self;
        let scope = Scope {
            c,
            st,
            effects: effect_texts,
            caller,
            now: Value::Int(st.now()),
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
            spare,
            inside: !matches!(mode, Mode::Window | Mode::Migrate(_)),
            made_at: match mode {
                Mode::Migrate(to) => Some(to),
                _ => None,
            },
        };
        (scope, server, machine)
    }

    /// The value of an expression of the code, given the frame whose names it reads.
    pub(crate) fn eval(&mut self, ex: &Ex, frame: &[Value], mode: Mode, caller: &Value) -> Result<Value, Thrown> {
        let code = self.c.clone();
        let (scope, mut server, machine) = self.evaluation(mode, caller);
        let args = ex.args.iter().map(|slot| frame[usize::from(*slot)].clone());
        Ok(machine.run(&code.code, ex.func, args, &mut server, &scope)?)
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
        let code = self.c.clone();
        let (scope, mut server, machine) = self.evaluation(mode, caller);
        let args = ex.args.iter().map(|slot| frame[usize::from(*slot)].clone());
        Ok(machine.run_bound(&code.code, ex.func, args, &mut server, &scope, binds)?)
    }

    /// The value of a function of the code given its arguments, as a step of `migrate` or a message's `allow` is.
    pub(crate) fn eval_with(&mut self, func: usize, args: Vec<Value>, mode: Mode) -> Result<Value, Thrown> {
        let code = self.c.clone();
        let (scope, mut server, machine) = self.evaluation(mode, &Value::None);
        Ok(machine.run(&code.code, func, args, &mut server, &scope)?)
    }
}
