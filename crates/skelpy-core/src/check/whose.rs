//! Whose a person's value is, as the program says it: a parameter `personal note of who` is `who`'s, `held.note` is of
//! the person `held.owner` names, and what is made from the values of one person is that person's. Two ways to say one
//! person are the same when the program makes them so: `people[who] is some(p)` finds the row whose `id` is `who`, and
//! past `allow t.owner == caller` the owner is the caller.

use super::personal::personal_of;
use super::program::Program;
use super::walk::children;
use crate::syntax::ast::{Expr, ExprKind, Path, Step, Stmt, StmtKind};
use crate::syntax::show::show_expr;
use std::collections::{BTreeSet, HashMap};

/// The people whose values a value was made from, each by the place that names them; none when they are not known.
pub(super) type People = Option<BTreeSet<String>>;

// Where a value is, as a text one place is always written as: `tickets[id].owner`. A name an effect binds is followed by
// `#` and the number of its binding, so two of one name are two.
#[derive(Clone, Debug)]
struct Place {
    text: String,
    // The place of its `id`, of a row found by its key.
    id: Option<String>,
}

impl Place {
    fn of(text: impl Into<String>) -> Place {
        Place { text: text.into(), id: None }
    }

    fn field(&self, name: &str) -> Place {
        match &self.id {
            Some(id) if name == "id" => Place::of(id.clone()),
            _ => Place::of(format!("{}.{name}", self.text)),
        }
    }
}

// What a name is bound to: where it is, and whose values it was made from.
#[derive(Clone, Debug)]
struct Held {
    place: Place,
    people: People,
}

/// What is known at a place of an effect: what its names are, and which places are one person.
#[derive(Clone)]
pub(super) struct Known<'a> {
    prog: &'a Program,
    names: HashMap<String, Held>,
    same: Vec<(String, String)>,
    // How many names were bound, which numbers each, and which reaches into every block as it is.
    bound: usize,
    // How many pures the one read is inside of.
    depth: usize,
}

// How deep the pures a pure calls are read for whose values they give.
const PURES_DEEP: usize = 4;

// The people of two values together.
fn both(a: People, b: People) -> People {
    let mut out = a?;
    out.extend(b?);
    Some(out)
}

/// A place as a mistake names it: without the number of each binding.
pub(super) fn shown(place: &str) -> String {
    let mut out = String::new();
    let mut numbered = false;
    for c in place.chars() {
        if c == '#' {
            numbered = true;
        } else if !(numbered && c.is_ascii_digit()) {
            numbered = false;
            out.push(c);
        }
    }
    out
}

impl<'a> Known<'a> {
    pub(super) fn new(prog: &'a Program) -> Known<'a> {
        Known { prog, names: HashMap::new(), same: Vec::new(), bound: 0, depth: 0 }
    }

    fn called_by(&mut self, who: &str) {
        self.names.insert("caller".into(), Held { place: Place::of(who), people: Some(BTreeSet::new()) });
    }

    /// What is known inside an effect that this one calls, whose names are its own; a message runs as the clock.
    pub(super) fn within(&self, message: bool) -> Known<'a> {
        let mut inner = Known { names: HashMap::new(), ..self.clone() };
        if message {
            inner.called_by("clock");
        } else if let Some(caller) = self.names.get("caller") {
            inner.names.insert("caller".into(), caller.clone());
        }
        inner
    }

    /// The people another place found to be one are one here too.
    pub(super) fn learn(&mut self, other: Known<'a>) {
        self.same = other.same;
        self.bound = other.bound;
    }

    fn give(&mut self, name: &str, place: Option<Place>, people: People) {
        self.bound += 1;
        let place = place.unwrap_or_else(|| Place::of(format!("{name}#{}", self.bound)));
        self.names.insert(name.to_string(), Held { place, people });
    }

    /// A parameter, and whose it is.
    pub(super) fn param(&mut self, name: &str) {
        self.give(name, None, Some(BTreeSet::new()));
    }

    /// The parameters of a declaration said to be a person's, once every parameter is known.
    pub(super) fn personal_param(&mut self, name: &str, of: &str) {
        let whose = self.names.get(of).map_or_else(|| of.to_string(), |held| held.place.text.clone());
        if let Some(held) = self.names.get_mut(name) {
            held.people = Some(BTreeSet::from([whose]));
        }
    }

    /// Two places are one person from here on.
    pub(super) fn equal(&mut self, a: String, b: String) {
        self.same.push((a, b));
    }

    /// Whether two places are one person, as far as is known here.
    pub(super) fn one_person(&self, a: &str, b: &str) -> bool {
        let mut reached = vec![a];
        let mut at = 0;
        while at < reached.len() {
            if reached[at] == b {
                return true;
            }
            for (x, y) in &self.same {
                for (from, to) in [(x, y), (y, x)] {
                    if from == reached[at] && !reached.contains(&to.as_str()) {
                        reached.push(to);
                    }
                }
            }
            at += 1;
        }
        false
    }

    /// Whether every one of some people is the one a place names.
    pub(super) fn all_are(&self, people: &People, who: &str) -> bool {
        people.as_ref().is_some_and(|people| people.iter().all(|one| self.one_person(one, who)))
    }

    /// Whether a value was made from the caller's own values alone.
    pub(super) fn all_callers(&self, people: &People) -> bool {
        self.all_are(people, &self.caller())
    }

    fn caller(&self) -> String {
        self.names.get("caller").map_or_else(|| "caller".to_string(), |held| held.place.text.clone())
    }

    // Where an expression is, none when it is no place: a value worked out.
    fn place(&self, e: &Expr) -> Option<Place> {
        match &e.kind {
            ExprKind::Name(n) => {
                Some(self.names.get(n).map_or_else(|| Place::of(n.clone()), |held| held.place.clone()))
            }
            ExprKind::Field { a, name, .. } => Some(self.place(a)?.field(name)),
            ExprKind::Index { a, i } => Some(self.indexed(&self.place(a)?, i)?),
            ExprKind::Some(a) | ExprKind::Ok(a) | ExprKind::Err(a) | ExprKind::Try(a) => self.place(a),
            ExprKind::Int(_) | ExprKind::Text(_) | ExprKind::Bool(_) => Some(Place::of(show_expr(e))),
            _ => None,
        }
    }

    fn indexed(&self, of: &Place, i: &Expr) -> Option<Place> {
        let key = self.place(i)?.text;
        // Only a list of rows is read by an Id, and the row it gives has that id.
        let row = self.prog.types.get(&i.id).is_none_or(|t| t.kind == super::types::TyKind::Id);
        Some(Place { text: format!("{}[{key}]", of.text), id: row.then_some(key) })
    }

    /// The place of a person an expression names.
    pub(super) fn who(&self, e: &Expr) -> Option<String> {
        self.place(e).map(|place| place.text)
    }

    /// The person whose field a write puts a value in, from the row its path reaches and the field that names them.
    pub(super) fn whose_field(&self, path: &Path, subject: &str) -> Option<String> {
        let mut place = self.names.get(&path.root).map_or_else(|| Place::of(path.root.clone()), |h| h.place.clone());
        for step in &path.steps[..path.steps.len().saturating_sub(1)] {
            place = match step {
                Step::Field { name, .. } => place.field(name),
                Step::Index(i) => self.indexed(&place, i)?,
            };
        }
        Some(place.field(subject).text)
    }

    /// The people whose values an expression was made from, whatever its kind says: a value that holds rows holds what
    /// their fields say, and reading one of the fields is what makes a value of theirs.
    pub(super) fn people(&self, e: &Expr) -> People {
        let none = || Some(BTreeSet::new());
        match &e.kind {
            ExprKind::Name(n) => self.names.get(n).map_or_else(none, |held| held.people.clone()),
            ExprKind::Field { a, name, rec, .. } => {
                let of = self.people(a);
                match personal_of(self.prog, rec.as_deref(), name) {
                    // A field of a value of no known kind may be a person's, and no one says whose.
                    None if self.marked(e) => None,
                    Some(false) | None => of,
                    Some(true) => {
                        let record = self.prog.record(rec.as_deref()?)?;
                        let subject = record.fields.iter().find(|field| field.name == *name)?.personal.as_ref()?;
                        both(of, Some(BTreeSet::from([self.place(a)?.field(subject).text])))
                    }
                }
            }
            // What is published of many is no one's.
            ExprKind::Declassify { .. } => none(),
            ExprKind::Record { name, fields } => {
                let mut out = none();
                for field in fields {
                    // What is in a person's field of a record is what the record says it is.
                    if personal_of(self.prog, Some(name), &field.name) != Some(true) {
                        out = both(out, self.people(&field.value));
                    }
                }
                out
            }
            ExprKind::If { cond, then, els } => {
                let mut inner = self.clone();
                inner.assume(cond);
                both(self.people(cond), both(inner.people(then), self.people(els)))
            }
            ExprKind::Match(one) => {
                let mut inner = self.clone();
                if let Some(held) = &one.held {
                    inner.given(held, &one.of);
                }
                both(self.people(&one.of), inner.people(&one.body))
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                let mut inner = self.clone();
                inner.assume(a);
                both(self.people(a), inner.people(b))
            }
            // Two rows compared whole are compared in what each holds of its person.
            ExprKind::Binop { op, a, b }
                if (op == "==" || op == "!=") && self.marked(e) && !self.marked(a) && !self.marked(b) =>
            {
                None
            }
            ExprKind::Map { list, item, init, body, where_, .. } => {
                let mut inner = self.clone();
                inner.bind(item, list);
                let mut out = both(self.people(list), inner.people(body));
                if let Some(init) = init {
                    out = both(out, self.people(init));
                }
                if let Some(where_) = where_ {
                    out = both(out, inner.people(where_));
                }
                out
            }
            ExprKind::Fold { list, init, acc, item, body } => {
                let inner = self.folding(list, init, acc, item, body);
                both(both(self.people(list), self.people(init)), inner.people(body))
            }
            ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args } if self.prog.pures.contains(name) => {
                let mut out = none();
                for arg in args {
                    out = both(out, self.people(arg));
                }
                if self.depth >= PURES_DEEP {
                    return if self.marked(e) { None } else { out };
                }
                let pure = self.prog.pure(name)?;
                let mut inner = Known { depth: self.depth + 1, names: HashMap::new(), ..self.clone() };
                for (param, arg) in pure.params.iter().zip(args) {
                    inner.give(&param.name, self.place(arg), self.people(arg));
                }
                both(out, inner.people(&pure.body))
            }
            _ => children(e).into_iter().fold(none(), |out, child| both(out, self.people(child))),
        }
    }

    // Inside the step of a fold: what it carries was made from the start, and from what a step makes of an item.
    fn folding(&self, list: &Expr, init: &Expr, acc: &str, item: &str, body: &Expr) -> Known<'a> {
        let mut inner = self.clone();
        inner.bind(item, list);
        inner.give(acc, None, self.people(init));
        let carried = both(self.people(init), inner.people(body));
        inner.give(acc, None, carried);
        inner
    }

    // Whether the kind of an expression says it is a person's.
    fn marked(&self, e: &Expr) -> bool {
        self.prog.types.get(&e.id).is_some_and(|t| t.marks.personal.is_some())
    }

    /// A name bound to a value, by a `let`.
    pub(super) fn given(&mut self, name: &str, value: &Expr) {
        let (place, people) = (self.place(value), self.people(value));
        self.give(name, place, people);
        // A record made here names its person by the value given to the field that says it.
        if let ExprKind::Record { fields, .. } = &value.kind {
            let made = self.names[name].place.clone();
            for field in fields {
                if let Some(who) = self.who(&field.value) {
                    self.equal(made.field(&field.name).text, who);
                }
            }
        }
    }

    /// A name bound to each item of a list, one after the other.
    pub(super) fn bind(&mut self, item: &str, list: &Expr) {
        let people = self.people(list);
        self.give(item, None, people);
    }

    /// What holds where a condition does: the names it finds, and the people it says are one.
    pub(super) fn assume(&mut self, cond: &Expr) {
        match &cond.kind {
            ExprKind::Is { a, pattern } => {
                if let Some(name) = pattern.named() {
                    self.given(name, a);
                }
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                self.assume(a);
                self.assume(b);
            }
            ExprKind::Binop { op, a, b } if op == "==" => {
                if let (Some(a), Some(b)) = (self.who(a), self.who(b)) {
                    self.equal(a, b);
                }
            }
            ExprKind::Unop { op: crate::syntax::ast::Unop::Not, a } => self.assume_not(a),
            _ => {}
        }
    }

    /// What holds where a condition does not.
    pub(super) fn assume_not(&mut self, cond: &Expr) {
        match &cond.kind {
            ExprKind::Binop { op, a, b } if op == "or" => {
                self.assume_not(a);
                self.assume_not(b);
            }
            ExprKind::Binop { op, a, b } if op == "!=" => {
                if let (Some(a), Some(b)) = (self.who(a), self.who(b)) {
                    self.equal(a, b);
                }
            }
            ExprKind::Unop { op: crate::syntax::ast::Unop::Not, a } => self.assume(a),
            _ => {}
        }
    }

    /// Each expression of one, and everything inside it, with what is known where it stands.
    pub(super) fn each<'e>(&self, e: &'e Expr, visit: &mut impl FnMut(&'e Expr, &Known<'a>)) {
        visit(e, self);
        match &e.kind {
            ExprKind::If { cond, then, els } => {
                self.each(cond, visit);
                let mut inner = self.clone();
                inner.assume(cond);
                inner.each(then, visit);
                let mut inner = self.clone();
                inner.assume_not(cond);
                inner.each(els, visit);
            }
            ExprKind::Match(one) => {
                self.each(&one.of, visit);
                let mut inner = self.clone();
                if let Some(held) = &one.held {
                    inner.given(held, &one.of);
                }
                inner.each(&one.body, visit);
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                self.each(a, visit);
                let mut inner = self.clone();
                inner.assume(a);
                inner.each(b, visit);
            }
            ExprKind::Map { list, item, init, body, where_, .. } => {
                self.each(list, visit);
                if let Some(init) = init {
                    self.each(init, visit);
                }
                let mut inner = self.clone();
                inner.bind(item, list);
                if let Some(where_) = where_ {
                    inner.each(where_, visit);
                    inner.assume(where_);
                }
                inner.each(body, visit);
            }
            ExprKind::Fold { list, init, acc, item, body } => {
                self.each(list, visit);
                self.each(init, visit);
                self.folding(list, init, acc, item, body).each(body, visit);
            }
            _ => {
                for child in children(e) {
                    self.each(child, visit);
                }
            }
        }
    }
}

/// Whether statements never go past their end: the last refuses, on each way through it.
pub(super) fn ends(stmts: &[Stmt]) -> bool {
    match stmts.last().map(|stmt| &stmt.kind) {
        // A `match` no case of which holds refuses.
        Some(StmtKind::Reject(_) | StmtKind::Unmatched) => true,
        Some(StmtKind::If { then, els, .. }) => ends(then) && ends(els),
        _ => false,
    }
}
