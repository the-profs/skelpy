//! The expressions of a screen, evaluated in the window as the compiler evaluates them: each compiled once, the first
//! time it is drawn, to the code of the core's machine, with the pures the window previews, and run with the window's
//! names, the names it is drawn inside, and what only the window knows.

use crate::calls::Calls;
use crate::session::Session;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Global, Hooks, Names, Stop};
use skelpy_core::map::Map;
use skelpy_core::value::Value;
use skelpy_core::value::list::RowKey;
use skelpy_core::wire::expr_of;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A name the nodes inside see: a row of a `for`, what `is some(name)` found, or an own value, with the place of the
/// instance it belongs to, whose value is the instance's as it is now.
#[derive(Clone, Debug)]
pub struct Binding {
    /// The name.
    pub name: Arc<str>,
    /// Its value where it was bound.
    pub value: Value,
    /// The place of the instance whose own value it is, or nothing.
    pub own: Option<Arc<str>>,
}

/// What drawing a part of a screen read of what the window holds and changes, with what it was then: a local, a flow,
/// an own value, what became of a call. While each still is what it was, the part drawn from the same node inside the
/// same names would be drawn the same, so it is not drawn again (`crate::watch`).
#[derive(Clone, Debug)]
pub enum Read {
    /// A name of the window, and what it held, or that it held nothing.
    Name(Arc<str>, Option<Value>),
    /// An own value of an instance, by its place, and what it held.
    Own(Arc<str>, Option<Value>),
    /// An effect, what a call of it was given first, and whether one was on its way.
    Pending(Arc<str>, Vec<Value>, bool),
    /// An effect, what a call of it was given first, and why the last one was refused.
    Refusal(Arc<str>, Vec<Value>, Value),
    /// Whether the window had lost the server.
    Offline(bool),
    /// Whether the window's caller was forgotten.
    Forgotten(bool),
}

// Whether what was held and what is held are one and the same, which one look tells.
fn same(was: Option<&Value>, is: Option<&Value>) -> bool {
    match (was, is) {
        (Some(was), Some(is)) => was.same(is),
        (None, None) => true,
        _ => false,
    }
}

impl Read {
    /// Whether what was read is no more what it was: it is then what is read now.
    pub fn changed(&mut self, session: &Session, owns: &Map<Arc<str>, Value>) -> bool {
        match self {
            Read::Name(name, held) => {
                let now = session.env.get(&**name);
                let changed = !same(held.as_ref(), now);
                if changed {
                    *held = now.cloned();
                }
                changed
            }
            Read::Own(at, held) => {
                let now = owns.get(at);
                let changed = !same(held.as_ref(), now);
                if changed {
                    *held = now.cloned();
                }
                changed
            }
            Read::Pending(name, first, held) => std::mem::replace(held, session.calls.pending(name, first)) != *held,
            Read::Refusal(name, first, held) => {
                let now = session.calls.refusal(name, first);
                let changed = now != *held;
                *held = now;
                changed
            }
            Read::Offline(held) => std::mem::replace(held, session.offline) != *held,
            Read::Forgotten(held) => std::mem::replace(held, session.told.forgotten) != *held,
        }
    }

    // Whether two say what was read of one thing.
    pub(crate) fn of_one(&self, other: &Read) -> bool {
        match (self, other) {
            (Read::Name(name, _), Read::Name(other, _)) | (Read::Own(name, _), Read::Own(other, _)) => name == other,
            (Read::Pending(name, first, _), Read::Pending(other, others, _))
            | (Read::Refusal(name, first, _), Read::Refusal(other, others, _)) => name == other && first == others,
            (Read::Offline(_), Read::Offline(_)) | (Read::Forgotten(_), Read::Forgotten(_)) => true,
            _ => false,
        }
    }

    // What `of_one` goes by, hashed: two that say what was read of one thing hash the same.
    pub(crate) fn hash_of_one(&self, state: &mut impl Hasher) {
        let given = |first: &[Value], state: &mut _| first.iter().for_each(|value| RowKey::of(value).hash(state));
        match self {
            Read::Name(name, _) => (0u8, name).hash(state),
            Read::Own(at, _) => (1u8, at).hash(state),
            Read::Pending(name, first, _) => {
                (2u8, name).hash(state);
                given(first, state);
            }
            Read::Refusal(name, first, _) => {
                (3u8, name).hash(state);
                given(first, state);
            }
            Read::Offline(_) => 4u8.hash(state),
            Read::Forgotten(_) => 5u8.hash(state),
        }
    }
}

/// What the parts of a screen being drawn read, in the order they read it: an element and a row of a `for` are each a
/// part, and what one read is what was read since it began, without what the parts drawn inside it read, which is
/// theirs, since each is drawn again on its own.
#[derive(Debug, Default)]
pub struct Reads {
    read: RefCell<Vec<Read>>,
    // Where the part being drawn began, or nothing while none is, when no one asks what is read.
    from: Cell<Option<usize>>,
    // The names of the window that parts read, each held once, so a name read by every row asks for memory once.
    names: RefCell<Vec<Arc<str>>>,
}

impl Reads {
    /// A part begins to be drawn: what to end it with.
    pub fn begin(&self) -> Option<usize> {
        self.from.replace(Some(self.read.borrow().len()))
    }

    /// The part is drawn: what it read, each thing once, put in `once` in place of what that held. The part it is
    /// drawn in goes on from what it had read before this one began.
    pub fn end(&self, around: Option<usize>, once: &mut Vec<Read>) {
        let from = self.from.replace(around).unwrap_or_default();
        let mut read = self.read.borrow_mut();
        once.clear();
        for one in read.drain(from..) {
            if !once.iter().any(|held| held.of_one(&one)) {
                once.push(one);
            }
        }
    }

    /// Something was read, said only while a part is being drawn.
    pub fn add(&self, read: impl FnOnce() -> Read) {
        if self.from.get().is_some() {
            self.read.borrow_mut().push(read());
        }
    }

    // A name of the window was read: one the part being drawn said already is not said again.
    fn name(&self, name: &str, held: Option<&Value>) {
        let Some(from) = self.from.get() else { return };
        let mut read = self.read.borrow_mut();
        if read[from..].iter().any(|one| matches!(one, Read::Name(said, _) if **said == *name)) {
            return;
        }
        let mut names = self.names.borrow_mut();
        let name = if let Some(known) = names.iter().find(|known| ***known == *name) {
            known.clone()
        } else {
            names.push(name.into());
            names[names.len() - 1].clone()
        };
        read.push(Read::Name(name, held.cloned()));
    }

    // An own value was read.
    fn own(&self, at: &Arc<str>, held: Option<&Value>) {
        let Some(from) = self.from.get() else { return };
        let mut read = self.read.borrow_mut();
        if !read[from..].iter().any(|one| matches!(one, Read::Own(said, _) if said == at)) {
            read.push(Read::Own(at.clone(), held.cloned()));
        }
    }
}

/// What only the window knows: the calls of effects it made, whether its caller was forgotten, whether it lost the
/// server.
pub struct Known<'w> {
    /// The calls of effects.
    pub calls: &'w Calls,
    /// Whether the window's caller was forgotten.
    pub caller_forgotten: bool,
    /// Who the caller is, as the window was sent.
    pub caller: Option<&'w Value>,
    /// Whether the window lost the server.
    pub offline: bool,
    /// The steps left of those a paint takes at most (`bounds::READ_STEPS`), so none holds the page for long.
    pub left: &'w mut u64,
    /// What the parts being drawn read.
    pub reads: &'w Reads,
}

impl Hooks for Known<'_> {
    fn steps(&self) -> u64 {
        *self.left
    }

    fn spent(&mut self, taken: u64) {
        *self.left = self.left.saturating_sub(taken);
    }

    fn pending(&self, name: &str, first: &[Value]) -> bool {
        let held = self.calls.pending(name, first);
        self.reads.add(|| Read::Pending(name.into(), first.to_vec(), held));
        held
    }

    fn refusal(&self, name: &str, first: &[Value]) -> Value {
        let held = self.calls.refusal(name, first);
        self.reads.add(|| Read::Refusal(name.into(), first.to_vec(), held.clone()));
        held
    }

    fn offline(&self) -> bool {
        self.reads.add(|| Read::Offline(self.offline));
        self.offline
    }

    fn forgotten(&self, who: &Value) -> bool {
        self.reads.add(|| Read::Forgotten(self.caller_forgotten));
        self.reads.name("caller", self.caller);
        self.caller_forgotten && self.caller.is_some_and(|caller| caller == who)
    }
}

/// The names an expression reads: those it is drawn inside, the innermost first, then the window's.
pub struct Scope<'w> {
    /// The window's names.
    pub env: &'w Map<String, Value>,
    /// Those an expression is drawn inside, the outermost first.
    pub bound: &'w [Binding],
    /// The own values of the instances drawn, by their places.
    pub owns: &'w Map<Arc<str>, Value>,
    /// What the parts being drawn read.
    pub reads: &'w Reads,
}

impl<'w> Scope<'w> {
    /// What a name holds now: one an expression is drawn inside, an own value as its instance holds it, or a name of
    /// the window. What is read of the window, which changes, is said to the part being drawn; a name bound is the same
    /// for as long as the names the part is drawn inside are.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&'w Value> {
        for binding in self.bound.iter().rev() {
            if *binding.name == *name {
                let Some(own) = &binding.own else { return Some(&binding.value) };
                let held = self.owns.get(own);
                self.reads.own(own, held);
                return Some(held.unwrap_or(&binding.value));
            }
        }
        let held = self.env.get(name);
        self.reads.name(name, held);
        held
    }
}

impl Names for Scope<'_> {
    fn value(&self, name: Global<'_>) -> Option<&Value> {
        self.find(name.name)
    }
}

/// The code of a screen's expressions, each compiled the first time it is evaluated, by the place of what the server
/// sent of it, which is the same until the next snapshot.
pub struct Holes {
    code: Code,
    compiled: Map<usize, (usize, Vec<String>)>,
    machine: Machine,
    binds: Vec<Value>,
}

impl Default for Holes {
    fn default() -> Holes {
        Holes::new(&Value::None)
    }
}

// Where a value sent is held, which names it until what holds it is let go.
fn place_of(expr: &Value) -> Option<usize> {
    match expr {
        Value::Rec(rec) => Some(rec.addr()),
        _ => None,
    }
}

impl Holes {
    /// The code of the pures a snapshot sends: each `{ name, params, body }`.
    #[must_use]
    pub fn new(pures: &Value) -> Holes {
        let mut sent: Vec<(String, Vec<String>, skelpy_core::syntax::ast::Expr)> = Vec::new();
        for item in pures.items().iter() {
            let (Some(Value::Text(name)), Some(body)) = (item.field("name"), item.field("body")) else { continue };
            if name.is_empty() {
                continue;
            }
            let params = item
                .field("params")
                .map(|params| {
                    params
                        .items()
                        .iter()
                        .filter_map(|p| if let Value::Text(p) = p { Some(p.to_string()) } else { None })
                })
                .into_iter()
                .flatten()
                .collect();
            sent.push((name.to_string(), params, expr_of(body)));
        }
        let code = Code::of_pures(
            sent.iter().map(|(name, params, body)| (name.as_str(), params.iter().map(String::as_str).collect(), body)),
            HashSet::new(),
        );
        Holes { code, compiled: Map::default(), machine: Machine::new(), binds: Vec::new() }
    }

    fn func(&mut self, expr: &Value, bound: bool) -> usize {
        let key = place_of(expr).map(|at| at * 2 + usize::from(bound));
        if let Some((func, _)) = key.and_then(|key| self.compiled.get(&key)) {
            return *func;
        }
        let decoded = expr_of(expr);
        let func = if bound { self.code.add_bound(&decoded, &[]) } else { self.code.add(&decoded, &[]) };
        let names = self.code.binds(func).into_iter().map(str::to_string).collect();
        if let Some(key) = key {
            self.compiled.insert(key, (func, names));
        }
        func
    }

    /// An expression's value; a mistake as it runs is said, and gives an empty text.
    pub fn value(&mut self, expr: &Value, scope: &Scope<'_>, known: &mut Known<'_>, said: &mut Vec<String>) -> Value {
        let func = self.func(expr, false);
        match self.machine.run(&self.code, func, std::iter::empty(), known, scope) {
            Ok(value) => value,
            Err(stop) => {
                said.push(stopped(&stop));
                Value::text("")
            }
        }
    }

    /// A condition's value, and the names it binds when it holds.
    pub fn bound(
        &mut self,
        expr: &Value,
        scope: &Scope<'_>,
        known: &mut Known<'_>,
        said: &mut Vec<String>,
    ) -> (Value, Vec<(String, Value)>) {
        let func = self.func(expr, true);
        let key = place_of(expr).map(|at| at * 2 + 1);
        let names: Vec<String> = key.and_then(|key| self.compiled.get(&key)).map_or_else(
            || self.code.binds(func).into_iter().map(str::to_string).collect(),
            |(_, names)| names.clone(),
        );
        match self.machine.run_bound(&self.code, func, std::iter::empty(), known, scope, &mut self.binds) {
            Ok(value) => (value, names.into_iter().zip(self.binds.drain(..)).collect()),
            Err(stop) => {
                said.push(stopped(&stop));
                (Value::Bool(false), Vec::new())
            }
        }
    }
}

// Why an expression stopped, as the console says it.
fn stopped(stop: &Stop) -> String {
    match stop {
        Stop::Said(why) => why.clone(),
        Stop::Halt { failure, .. } => failure.clone(),
        Stop::Wait => "an expression of a screen waits for another system, which only the server reaches".into(),
        Stop::Gave(_) => "an expression of a screen has nothing a ? or a return ends".into(),
        Stop::Spent(at) => Stop::spent(at),
    }
}
