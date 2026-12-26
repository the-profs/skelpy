//! Whose a person's value is, as the program says it: a parameter `personal note of who` is `who`'s, `held.note` is of
//! the person `held.owner` names, and what is made from the values of one person is that person's. Two ways to say one
//! person are the same when the program makes them so: `people[who] is some(p)` finds the row whose `id` is `who`, and
//! past `allow t.owner == caller` the owner is the caller.
//!
//! A row is known by the place it is in, and a place holds one row only as long as nothing changes what is there: the
//! item of a loop is another row at each turn, a `var` holds what was last put in it, and a row that is written whole may
//! be given to someone else. So what comes out of a turn is of no one a place names, unless the program says who it is,
//! `if t.owner == who { notes = notes + [t.note] }`; what is read of a `var` that holds rows is of no one known; and a
//! collection whose rows are written whole is from there on another place. A function reads the state when it is called,
//! and not where it is made: one that reads a person's values of a collection written whole since is not called.
//!
//! What a pure gives is read once, for all its calls: of whom each value it reads is, it says by the places of what it is
//! given, `t.owner`, and each call says where those are.

use super::domain::fresh_names;
use super::each::{self, Each, of_one, written};
use super::expr::makes_id;
use super::personal::personal_of;
use super::program::Program;
use super::pure::{comes_back, pure_fields, pure_reads, rounds};
use super::through::{Adds, Reads, Through, leaving, picks, read};
use super::types::{Ty, TyKind};
use super::walk::{children, each_stmt, walk_expr};
use crate::syntax::ast::{Expr, ExprKind, Lambda, Match, Path, Pattern, Step, Stmt, StmtKind, Unop};
use crate::syntax::show::show_expr;
use crate::value::tree::Tree;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::marker::PhantomData;
use std::rc::Rc;

/// The people whose values a value was made from, each by the place that names them; none when they are not known.
pub(super) type People = Option<BTreeSet<String>>;

// Where a value is, as a text one place is always written as: `tickets[id].owner`. A name the program binds is followed
// by `#` and the number of its binding, so two of one name are two.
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

// What a name is bound to: where it is, whose values it was made from, and the number of its binding. A `var` is in no
// place, as it is not one value. And of a function, the collections it reads a person's values of when it is called, each
// with the last time its rows were written whole before it was made.
#[derive(Clone, Debug)]
struct Held {
    place: Option<Place>,
    people: People,
    number: usize,
    reads: Vec<(String, Option<usize>)>,
    values: Values,
}

// What is known of each value that a list or an `Option` holds, whichever it is and if it holds one: the places that name
// one person, as `t.owner` and `caller` in `tickets.filter(|t| t.owner == caller)`.
type Values = Rc<Vec<(Of, Of)>>;

// A place, of the value itself, `.owner`, or of the program.
#[derive(Clone, Debug)]
enum Of {
    Value(String),
    Place(String),
}

impl Of {
    fn at(&self, value: &str) -> String {
        match self {
            Of::Value(rest) => format!("{value}{rest}"),
            Of::Place(place) => place.clone(),
        }
    }
}

// What the reading of a program goes on with, wherever it is in it: the number of each name bound, one after the other as
// the program is read, by where the program writes the name, and by which reading of its body binds it. A line read again
// binds the same names, and an effect called again others.
#[derive(Debug, Default)]
struct Reading {
    last: usize,
    of: HashMap<(usize, usize), usize>,
    // What each fold was found to carry, by the number of what carries it and the last write before it: a fold inside
    // another is read again from what is known of it, and so as often as they are deep, and not twice for each.
    carried: HashMap<(usize, usize), People>,
    // What is known of each value of the last list that a function was given the values of, by the expression that makes it.
    values: Option<(u32, Values)>,
    // Of each body being read, the innermost last, the expressions that say what it gives by ending before its last line,
    // and whose values those read so far were made from.
    ends: Vec<(HashSet<u32>, People)>,
}

impl Reading {
    fn next(&mut self) -> usize {
        self.last += 1;
        self.last
    }
}

/// Whose values a pure gives, beside those of what it is given: each person by every place that names them, of the pure's
/// parameters, `t#2.owner`, numbered in their order from the one after the state's, and of the state,
/// `tickets#1[id#2].owner`.
pub type Gives = People;

/// What is known at a place of an effect: what its names are, and which places are one person. A copy of it is made at each
/// branch, so what it holds is shared by the copies until one changes it.
#[derive(Clone)]
pub(super) struct Known<'a> {
    prog: &'a Program,
    names: Tree<String, Held>,
    same: Rc<Vec<(String, String)>>,
    // The collections whose rows were written whole, each with the number of the last time; and the places of the `Id`s
    // made here, no row of which is there yet.
    written: Rc<HashMap<String, usize>>,
    unused: Rc<BTreeSet<String>>,
    // The places of the values that whoever looks here is shown, whose ever they are.
    open: Rc<BTreeSet<String>>,
    reading: Rc<RefCell<Reading>>,
    // Which reading of a body this is, a number of its own.
    body: usize,
    // The `var`s of the lines being read, when lines are.
    through: Option<Rc<RefCell<Through<People>>>>,
    // What the pures read before this one give, when what is read is what a pure gives, whoever calls it.
    pures: Option<Rc<RefCell<HashMap<String, Gives>>>>,
}

/// What is known where an effect that is called begins: where each of its names is, and what `Known` says of places.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct Facts {
    names: BTreeMap<String, String>,
    same: BTreeSet<(String, String)>,
    written: BTreeMap<String, usize>,
    unused: BTreeSet<String>,
}

/// What a condition says: whose values it was worked out from, and what is known where it holds and where it does not.
pub(super) struct Asked<'a> {
    pub(super) people: People,
    pub(super) yes: Known<'a>,
    pub(super) no: Known<'a>,
}

// Between the places that name one person, in what a pure gives; no place has one.
const OR: char = '\u{1f}';

// The number of what is no name of a body, the state, in what a pure gives: no name is bound with it.
const STATE: usize = 1;

// How many people what a pure gives is known to be of. One that goes down into what it is given, `node.next.next`, reads
// the values of someone further at each call, and of no one known; as one that calls another twice, and it another, does.
const PEOPLE_MANY: usize = 64;

// How long a place is: one written with another twice, `rows[at][at]`, is twice as long as it.
const PLACE_LONG: usize = 4096;

impl Adds for People {
    fn nothing() -> People {
        Some(BTreeSet::new())
    }

    fn add(&mut self, other: &People) -> bool {
        match (&mut *self, other) {
            (None, _) => false,
            (Some(_), None) => {
                *self = None;
                true
            }
            (Some(all), Some(more)) => {
                let before = all.len();
                all.extend(more.iter().cloned());
                all.len() > before
            }
        }
    }
}

// The people of two values together.
fn both(a: People, b: People) -> People {
    let mut out = a?;
    out.extend(b?);
    Some(out)
}

// A place, or a person, where the names bound after a number are out of sight: someone who has no place there. No name is
// bound with the number 0, so no place is the same.
fn out_of(place: &str, last: usize) -> String {
    let mut out = String::with_capacity(place.len());
    let mut rest = place;
    while let Some(at) = rest.find('#') {
        let (before, after) = rest.split_at(at + 1);
        let digits = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
        out.push_str(before);
        out.push_str(if number_of(&after[..digits]) > last { "0" } else { &after[..digits] });
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}

fn number_of(digits: &str) -> usize {
    digits.parse().unwrap_or(usize::MAX)
}

// The number of the last bound of the names a place is written with.
fn newest(place: &str) -> usize {
    let digits = |after: &str| after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
    place.split('#').skip(1).map(|after| number_of(&after[..digits(after)])).max().unwrap_or(0)
}

// Whether a value of a kind may be a person's `Id`, or hold one.
fn may_say_who(prog: &Program, ty: &Ty) -> bool {
    match &ty.kind {
        TyKind::Id | TyKind::Rec(_) | TyKind::Any | TyKind::Taken(_) => true,
        TyKind::Tag(Some(of)) if !of.args.iter().any(|of| may_say_who(prog, of)) => {
            prog.reached(prog.parts_of(&of.name)).into_iter().any(|kind| kind == "Id" || prog.records.contains(kind))
        }
        _ => ty.holds().into_iter().any(|of| may_say_who(prog, of)),
    }
}

// The number of a place that is a name and no more.
fn number_of_name(place: &str) -> Option<usize> {
    place.split_once('#').and_then(|(_, digits)| digits.parse().ok())
}

fn left_of(people: People, last: usize) -> People {
    people.map(|people| people.iter().map(|one| out_of(one, last)).collect())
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
        let reading = Reading { last: STATE, ..Reading::default() };
        Known {
            prog,
            names: Tree::new(),
            same: Rc::default(),
            written: Rc::default(),
            unused: Rc::default(),
            open: Rc::default(),
            reading: Rc::new(RefCell::new(reading)),
            body: 1,
            through: None,
            pures: None,
        }
    }

    // What is known where another body begins, whose names are its own.
    fn another(&self) -> Known<'a> {
        let body = self.reading.borrow_mut().next();
        Known { names: Tree::new(), through: None, body, ..self.clone() }
    }

    fn hold(&mut self, name: &str, place: Option<Place>, people: People, number: usize) {
        self.names.put(name.to_string(), Held { place, people, number, reads: Vec::new(), values: Values::default() });
    }

    /// What is known inside an effect that this one calls, whose names are its own; a message runs as the clock.
    pub(super) fn within(&self, message: bool) -> Known<'a> {
        let mut inner = self.another();
        if message {
            inner.hold("caller", Some(Place::of("clock")), People::nothing(), 0);
        } else if let Some(caller) = self.names.get("caller") {
            inner.names.put("caller".into(), caller.clone());
        }
        inner
    }

    /// What another place found to hold holds here too, and the names it bound are not here.
    pub(super) fn learn(&mut self, other: Known<'a>) {
        self.same = other.same;
        self.written = other.written;
        self.unused = other.unused;
    }

    /// What a branch or a turn wrote may be written after it: no one knows whose the rows of a collection it wrote whole
    /// are now. The collections, and the `Id`s it made a row of.
    pub(super) fn wrote_in(&mut self, inner: &Known<'a>) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = self.unused.difference(&inner.unused).cloned().collect();
        if !out.is_empty() {
            Rc::make_mut(&mut self.unused).retain(|one| inner.unused.contains(one));
        }
        let written = inner.written.iter().filter(|(name, last)| self.written.get(*name) != Some(*last));
        let written: Vec<String> = written.map(|(name, _)| name.clone()).collect();
        for name in &written {
            self.rewritten(name);
        }
        out.extend(written);
        out
    }

    // The number of the binding of a name, by where the program writes it.
    fn number(&self, name: &str) -> usize {
        let mut reading = self.reading.borrow_mut();
        let place = (self.body, name.as_ptr().addr());
        if let Some(known) = reading.of.get(&place) {
            return *known;
        }
        let number = reading.next();
        reading.of.insert(place, number);
        number
    }

    fn give(&mut self, name: &str, place: Option<Place>, people: People) -> usize {
        let number = self.number(name);
        let place = place.unwrap_or_else(|| Place::of(format!("{name}#{number}")));
        self.hold(name, Some(place), people, number);
        number
    }

    /// A parameter, and whose it is.
    pub(super) fn param(&mut self, name: &str) {
        self.give(name, None, People::nothing());
    }

    /// A parameter of an effect that is called, which is where what it is given is; one that names no one and holds no
    /// row that does, a text or a number, is a value like any other.
    pub(super) fn param_given(&mut self, name: &str, from: &Known<'a>, given: &Expr) {
        let place = from.place(given).filter(|_| self.names_people(given));
        self.give(name, place, People::nothing());
    }

    // Whether a value is a person, or holds a row that may say one.
    fn names_people(&self, e: &Expr) -> bool {
        self.prog.types.get(&e.id).is_none_or(|ty| may_say_who(self.prog, ty))
    }

    /// What is known here, as far as it tells one reading of the effect that begins here from another.
    pub(super) fn facts(&self) -> Facts {
        // A name with a place of its own is the same in each reading, whatever its number is.
        let place = |held: &Held| held.place.clone().filter(|place| number_of_name(&place.text) != Some(held.number));
        let names = self.names.iter().filter_map(|(name, held)| Some((name.clone(), place(held)?.text)));
        Facts {
            names: names.collect(),
            same: self
                .same
                .iter()
                .map(|(a, b)| if a < b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) })
                .collect(),
            written: self.written.iter().map(|(name, last)| (name.clone(), *last)).collect(),
            unused: BTreeSet::clone(&self.unused),
        }
    }

    /// The parameters of a declaration said to be a person's, once every parameter is known.
    pub(super) fn personal_param(&mut self, name: &str, of: &str) {
        let whose = self.names.get(of).and_then(|held| held.place.as_ref());
        let whose = whose.map_or_else(|| of.to_string(), |place| place.text.clone());
        if let Some(held) = self.names.get(name) {
            let held = Held { people: Some(BTreeSet::from([whose])), ..held.clone() };
            self.names.put(name.to_string(), held);
        }
    }

    /// A field of a row that whoever looks is shown: what is made from it tells them nothing of anyone.
    pub(super) fn opens(&mut self, row: &str, field: &str) {
        if let Some(place) = self.names.get(row).and_then(|held| held.place.as_ref()) {
            Rc::make_mut(&mut self.open).insert(place.field(field).text);
        }
    }

    /// Whether an expression reads such a field.
    pub(super) fn is_open(&self, e: &Expr) -> bool {
        !self.open.is_empty() && self.place(e).is_some_and(|place| self.open.contains(&place.text))
    }

    /// Two places are one person from here on.
    pub(super) fn equal(&mut self, a: String, b: String) {
        Rc::make_mut(&mut self.same).push((a, b));
    }

    // Every place known to be the person one names, itself first.
    fn all_of<'s>(&'s self, one: &'s str) -> Vec<&'s str> {
        let mut reached = vec![one];
        let mut at = 0;
        while at < reached.len() {
            for (x, y) in self.same.iter() {
                for (from, to) in [(x, y), (y, x)] {
                    if from == reached[at] && !reached.contains(&to.as_str()) {
                        reached.push(to);
                    }
                }
            }
            at += 1;
        }
        reached
    }

    /// Whether two places are one person, as far as is known here.
    pub(super) fn one_person(&self, a: &str, b: &str) -> bool {
        a == b || self.all_of(a).contains(&b)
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
        let place = self.names.get("caller").and_then(|held| held.place.as_ref());
        place.map_or_else(|| "caller".to_string(), |place| place.text.clone())
    }

    // The person that places name, all of one: by the first bound of them, the last to go out of sight. In what a pure
    // gives, by each of them: which is in sight is for its call to say.
    fn person(&self, places: impl IntoIterator<Item = String>) -> String {
        let mut all = BTreeSet::new();
        for place in places {
            all.extend(self.all_of(&place).into_iter().map(str::to_string));
        }
        if self.pures.is_some() {
            return all.into_iter().collect::<Vec<_>>().join(&OR.to_string());
        }
        let last = |place: &String| (place.contains("#0"), newest(place));
        all.into_iter().min_by_key(last).unwrap_or_default()
    }

    // Where a name is: one that the program binds, or one of the state, whose rows may have been written since.
    fn root(&self, name: &str) -> Option<Place> {
        if let Some(held) = self.names.get(name) {
            return held.place.clone();
        }
        Some(self.state(name))
    }

    fn state(&self, name: &str) -> Place {
        if self.pures.is_some() {
            return Place::of(format!("{name}#{STATE}"));
        }
        Place::of(self.written.get(name).map_or_else(|| name.to_string(), |last| format!("{name}#{last}")))
    }

    // Where an expression is, none when it is no place: a value worked out, or one that changes.
    fn place(&self, e: &Expr) -> Option<Place> {
        match &e.kind {
            ExprKind::Name(n) => self.root(n),
            ExprKind::Field { a, name, .. } => Some(self.place(a)?.field(name)),
            ExprKind::Index { a, i } => Some(self.indexed(&self.place(a)?, i)?),
            ExprKind::Some(a) | ExprKind::Ok(a) | ExprKind::Err(a) | ExprKind::Try(a) => self.place(a),
            // A `#` is of a name, and not of a text.
            ExprKind::Int(_) | ExprKind::Text(_) | ExprKind::Bool(_) => {
                Some(show_expr(e)).filter(|text| !text.contains(['#', OR])).map(Place::of)
            }
            _ => None,
        }
    }

    fn indexed(&self, of: &Place, i: &Expr) -> Option<Place> {
        let key = self.place(i)?.text;
        if of.text.len() + key.len() > PLACE_LONG {
            return None;
        }
        // Only a list of rows is read by an Id, and the row it gives has that id.
        let row = self.prog.types.get(&i.id).is_none_or(|t| t.kind == TyKind::Id);
        Some(Place { text: format!("{}[{key}]", of.text), id: row.then_some(key) })
    }

    /// The place of a person an expression names.
    pub(super) fn who(&self, e: &Expr) -> Option<String> {
        self.place(e).map(|place| place.text)
    }

    // Where a write puts a value, without its last step.
    fn holder(&self, path: &Path) -> Option<Place> {
        let mut place = self.root(&path.root)?;
        for step in &path.steps[..path.steps.len().saturating_sub(1)] {
            place = match step {
                Step::Field { name, .. } => place.field(name),
                Step::Index(i) => self.indexed(&place, i)?,
            };
        }
        Some(place)
    }

    /// The person whose field a write puts a value in, from the row its path reaches and the field that names them.
    pub(super) fn whose_field(&self, path: &Path, subject: &str) -> Option<String> {
        Some(self.holder(path)?.field(subject).text)
    }

    /// The people whose values an expression was made from, whatever its kind says: a value that holds rows holds what
    /// their fields say, and reading one of the fields is what makes a value of theirs.
    pub(super) fn people(&self, e: &Expr) -> People {
        let people = self.made_from(e);
        self.part(e, &people);
        people
    }

    // A part of a value whose people were found: they are in what the body gives when it says something of where that
    // ends, and in what a loop around it changes when it says how many turns are done whole.
    fn part(&self, e: &Expr, people: &People) {
        if let Some((ends, ended)) = self.reading.borrow_mut().ends.last_mut()
            && ends.contains(&e.id)
        {
            ended.add(people);
        }
        if let Some(through) = &self.through {
            through.borrow_mut().part(e, people);
        }
    }

    fn made_from(&self, e: &Expr) -> People {
        match &e.kind {
            ExprKind::Name(n) => self.names.get(n).map_or_else(People::nothing, |held| held.people.clone()),
            ExprKind::Field { a, name, rec, .. } => {
                let of = self.people(a);
                match personal_of(self.prog, rec.as_deref(), name) {
                    // A field of a value of no known kind may be a person's, and no one says whose.
                    None if self.marked(e) => None,
                    Some(false) | None => of,
                    Some(true) if self.is_open(e) => of,
                    Some(true) => {
                        let record = self.prog.record(rec.as_deref()?)?;
                        let subject = record.fields.iter().find(|field| field.name == *name)?.personal.as_ref()?;
                        let whose = self.place(a)?.field(subject).text;
                        both(of, Some(BTreeSet::from([self.person([whose])])))
                    }
                }
            }
            // What is published of many is no one's.
            ExprKind::Declassify { expr, .. } => {
                self.people(expr);
                People::nothing()
            }
            ExprKind::Record { name, fields, .. } => {
                let mut out = People::nothing();
                for field in fields {
                    let people = self.people(&field.value);
                    // What is in a person's field of a record is what the record says it is.
                    if personal_of(self.prog, Some(name), &field.name) != Some(true) {
                        out = both(out, people);
                    }
                }
                out
            }
            ExprKind::If { cond, then, els } => {
                let asked = self.asked(cond);
                both(asked.people, both(asked.yes.people(then), asked.no.people(els)))
            }
            ExprKind::Match(one) => {
                let (of, inner) = self.matched(one);
                both(of, inner.people(&one.body))
            }
            ExprKind::Binop { op, a, b } if op == "and" || op == "or" => {
                let asked = self.asked(a);
                both(asked.people, if op == "and" { asked.yes } else { asked.no }.people(b))
            }
            // Two rows compared whole are compared in what each holds of its person.
            ExprKind::Binop { op, a, b }
                if (op == "==" || op == "!=") && self.marked(e) && !self.marked(a) && !self.marked(b) =>
            {
                self.people(a);
                self.people(b);
                None
            }
            // As one is with each value of a list.
            ExprKind::Method { recv, name, args, .. }
                if matches!(name.as_str(), "has" | "index_of")
                    && self.marked(e)
                    && !self.marked(recv)
                    && !args.iter().any(|arg| self.marked(arg)) =>
            {
                self.people(recv);
                for arg in args {
                    self.people(arg);
                }
                None
            }
            ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args } if self.prog.pures.contains(name) => {
                let out = args.iter().map(|arg| self.people(arg)).fold(People::nothing(), both);
                // What a pure gives that is no person's by its kind was read of no one inside it.
                if !self.marked(e) {
                    return out;
                }
                let gives = self.gives_of(name)?;
                let places: Vec<Option<Place>> = args.iter().map(|arg| self.place(arg)).collect();
                let person = |one: &String| self.person(one.split(OR).map(|place| self.given_at(place, &places)));
                both(out, Some(gives.iter().map(person).collect()))
            }
            // What a function gives beside what it is made from when it is called: what it reads itself.
            ExprKind::Lambda(it) => {
                let inner = self.function(it);
                let first = it.params.first().map_or(usize::MAX, |param| inner.number(&param.name));
                left_of(inner.gives(&it.body), first - 1)
            }
            ExprKind::Block(lines) => {
                let picked: HashSet<u32> = picks(lines).into_iter().map(|e| e.id).collect();
                let mut out = People::nothing();
                self.lines(lines, &mut |e, _, people| {
                    if picked.contains(&e.id) {
                        out.add(people);
                    }
                });
                out
            }
            _ => self.asked_of_each(e).unwrap_or_else(|| {
                children(e).into_iter().fold(People::nothing(), |out, child| both(out, self.people(child)))
            }),
        }
    }

    // Whose what a method makes of the values of a list is, by the function written in it; none of what is no such method,
    // and of one that is given a function a name holds.
    fn asked_of_each(&self, e: &Expr) -> Option<People> {
        let asked = each::asked(e)?;
        if let (Each::Fold, Some(start), Some(by)) = (asked.what, asked.given, asked.by) {
            let it = written(by).filter(|it| it.params.len() == 2)?;
            return Some(self.folding(asked.list, start, it).0);
        }
        let items = self.past(&asked)?;
        self.reading.borrow_mut().values = Some((e.id, items.values()));
        Some(items.seen_from_outside())
    }

    // The values of a list past one method that goes over them.
    fn past(&self, asked: &each::Asked) -> Option<Items<'a>> {
        let written = if let Some(by) = asked.by { Some(of_one(by)?) } else { None };
        let mut items = self.items(asked.list);
        match (asked.what, written, asked.given) {
            (what, Some((item, body)), _) => items.go_on(what, item, body),
            (Each::Enumerate, ..) => items.beside(Vec::new(), "1"),
            (Each::Zip, _, Some(other)) => {
                let other = self.items(other);
                items.of = both(std::mem::take(&mut items.of), other.seen_from_outside());
                items.beside(moved(&other.values(), "1"), "0");
            }
            // How many are taken says something of what decided it.
            (_, _, Some(given)) => items.of = both(std::mem::take(&mut items.of), self.people(given)),
            _ => {}
        }
        Some(items)
    }

    // What is known of each value that a list or an `Option` holds, whose people were just found.
    fn values(&self, e: &Expr) -> Values {
        match &e.kind {
            ExprKind::Name(n) => self.names.get(n).map(|held| Rc::clone(&held.values)).unwrap_or_default(),
            // One of the values of a list.
            ExprKind::Method { recv, name, args, .. }
                if matches!(name.as_str(), "first" | "last") && args.is_empty() =>
            {
                self.values(recv)
            }
            _ => match &self.reading.borrow().values {
                Some((list, values)) if *list == e.id => Rc::clone(values),
                _ => Values::default(),
            },
        }
    }

    // A value that a list or an `Option` holds is under a name now, so there is one.
    fn holds(&mut self, values: &Values, name: &str) {
        if values.is_empty() {
            return;
        }
        let Some(place) = self.names.get(name).and_then(|held| held.place.clone()) else { return };
        for (a, b) in values.iter() {
            self.equal(a.at(&place.text), b.at(&place.text));
        }
    }

    // The values of a list, one after the other, past the methods written where it is made that keep some of them and make
    // others: `orders.filter(|o| o.owner == caller)`.
    fn items(&self, list: &Expr) -> Items<'a> {
        if let Some(asked) = each::asked(list).filter(|asked| asked.what.goes_on() || asked.what.keeps())
            && let Some(items) = self.past(&asked)
        {
            self.part(list, &items.seen_from_outside());
            return items;
        }
        Items {
            of: self.people(list),
            place: None,
            first: usize::MAX,
            values: self.values(list),
            outside: self.clone(),
            known: self.clone(),
        }
    }

    // The people of all that a body gives: its value, and what each `return` and `?` ends it with. It is read once for
    // both, as a function inside a function would be read twice as often as the one around it.
    fn gives(&self, body: &Expr) -> People {
        let ends: HashSet<u32> = leaving(body).into_iter().map(|e| e.id).collect();
        if ends.is_empty() {
            return self.people(body);
        }
        self.reading.borrow_mut().ends.push((ends, People::nothing()));
        let mut out = self.people(body);
        let (_, ended) = self.reading.borrow_mut().ends.pop().expect("the body read");
        out.add(&ended);
        out
    }

    // Whose values a pure gives, beside those of what it is given.
    fn gives_of(&self, name: &str) -> Gives {
        if let Some(read) = &self.pures {
            return read.borrow().get(name).cloned().flatten();
        }
        self.prog.pure_people.get_or_init(|| people_of_pures(self.prog)).get(name).cloned().flatten()
    }

    // A place of what a pure gives, where the pure is called: a parameter is where what it is given is, and what is in no
    // place, and what the pure itself bound, is out of sight.
    fn given_at(&self, place: &str, given: &[Option<Place>]) -> String {
        let mut out = String::with_capacity(place.len());
        let mut rest = place;
        while let Some(at) = rest.find('#') {
            let start = rest[..at].rfind('[').map_or(0, |open| open + 1);
            let digits = rest[at + 1..].find(|c: char| !c.is_ascii_digit()).map_or(rest.len(), |n| at + 1 + n);
            let (name, number) = (&rest[start..at], number_of(&rest[at + 1..digits]));
            out.push_str(&rest[..start]);
            rest = &rest[digits..];
            let held = match number {
                STATE => Some(self.state(name)),
                _ => number.checked_sub(STATE + 1).and_then(|at| given.get(at).cloned().flatten()),
            };
            match held {
                // The `id` of a row found by its key.
                Some(Place { id: Some(id), .. })
                    if rest.strip_prefix(".id").is_some_and(|after| !after.starts_with(in_a_name)) =>
                {
                    out.push_str(&id);
                    rest = &rest[".id".len()..];
                }
                Some(held) if out.len() + held.text.len() <= PLACE_LONG => out.push_str(&held.text),
                _ => {
                    out.push_str(name);
                    out.push_str("#0");
                }
            }
        }
        out.push_str(rest);
        out
    }

    // Whose what a fold gives is, and what is known inside its step: what it carries was made from the start, and from what
    // the steps before made of the items they read, which are not the one this step reads.
    fn folding(&self, list: &Expr, start: &Expr, it: &Lambda) -> (People, Known<'a>) {
        let (acc, item) = (&it.params[0].name, &it.params[1].name);
        let (mut items, mut carried) = (self.items(list), self.people(start));
        let place = (self.number(acc), self.written.values().copied().max().unwrap_or(0));
        carried.add(self.reading.borrow().carried.get(&place).unwrap_or(&People::nothing()));
        items.first = items.first.min(place.0);
        let mut inner = items.inside(item);
        inner.carries(acc, carried.clone());
        while carried.add(&left_of(inner.gives(&it.body), items.first - 1)) {
            inner.carries(acc, carried.clone());
        }
        self.reading.borrow_mut().carried.insert(place, carried.clone());
        (both(items.seen_from_outside(), carried), inner)
    }

    // A name that holds one value after another, and so is in no place.
    fn carries(&mut self, name: &str, people: People) -> usize {
        let number = self.number(name);
        self.hold(name, None, people, number);
        number
    }

    // Inside a `match`: whose what it matches is, and what is known where its cases are.
    fn matched(&self, one: &Match) -> (People, Known<'a>) {
        let of = self.people(&one.of);
        let mut inner = self.clone();
        if let Some(held) = &one.held {
            inner.given(held, &one.of, of.clone());
        }
        (of, inner)
    }

    // Inside a function, whose parameters are what a call gives it.
    fn function(&self, it: &Lambda) -> Known<'a> {
        let mut inner = self.clone();
        for param in &it.params {
            inner.param(&param.name);
        }
        inner
    }

    // Whether the kind of an expression says it is a person's, or that it is one where a kind taken by the pure around it
    // holds a person's values, which each call of the pure says.
    fn marked(&self, e: &Expr) -> bool {
        let marks = self.prog.types.get(&e.id).map(|t| &t.marks);
        marks.is_some_and(|marks| marks.personal.is_some() || !marks.wholes.is_empty())
    }

    /// A name bound to a value, by a `let`.
    pub(super) fn named(&mut self, name: &str, value: &Expr) {
        let people = self.people(value);
        self.given(name, value, people);
    }

    // A name bound to a value whose people are known.
    fn given(&mut self, name: &str, value: &Expr, people: People) {
        self.give(name, self.place(value), people);
        if makes_id(value) {
            let who = self.who(&Expr::new(value.span.clone(), ExprKind::Name(name.to_string())));
            Rc::make_mut(&mut self.unused).extend(who);
        }
        let values = self.values(value);
        // Past a `?` there is a value.
        if let ExprKind::Try(of) = &value.kind {
            self.holds(&self.values(of), name);
        }
        let Some(held) = self.names.get(name).cloned() else { return };
        let held = Held { values, ..held };
        if let Some(place) = &held.place {
            self.made(place, value);
        }
        self.names.put(name.to_string(), held.clone());
        if self.prog.types.get(&value.id).is_some_and(|t| matches!(t.kind, TyKind::Func(..))) {
            let reads = self.reads_when_called(value);
            self.names.put(name.to_string(), Held { reads, ..held });
        }
    }

    // The collections a function reads a person's values of when it is called, itself, through a pure, or through another
    // function, each with the last time its rows were written whole.
    fn reads_when_called(&self, function: &Expr) -> Vec<(String, Option<usize>)> {
        let of_a_person = |name: &str| pure_fields(self.prog, name).iter().next().is_some();
        let (mut names, mut personal, mut out) = (BTreeSet::new(), false, Vec::new());
        walk_expr(function, &mut |e| {
            personal |= self.marked(e);
            match &e.kind {
                ExprKind::Name(n) => match self.names.get(n) {
                    Some(held) => out.extend(held.reads.iter().cloned()),
                    None if self.prog.shared.contains(n) => {
                        names.insert(n.clone());
                    }
                    None => {}
                },
                ExprKind::Call { name, .. } if self.prog.pures.contains(name) => {
                    personal |= of_a_person(name);
                    names.extend(pure_reads(self.prog, name).iter().cloned());
                }
                _ => {}
            }
        });
        if personal {
            out.extend(names.into_iter().map(|name| {
                let last = self.written.get(&name).copied();
                (name, last)
            }));
        }
        out
    }

    /// The collection a function that a name holds reads a person's values of, when its rows were written whole since the
    /// function was made: they may be of someone else now, and the function was read for whose they were.
    pub(super) fn outdated(&self, name: &str) -> Option<&str> {
        let held = self.names.get(name)?;
        let since = |(name, last): &&(String, Option<usize>)| self.written.get(name).copied() != *last;
        held.reads.iter().find(since).map(|(name, _)| name.as_str())
    }

    // A record made here names its person by the value given to the field that says it.
    fn made(&mut self, place: &Place, value: &Expr) {
        if let ExprKind::Record { fields, .. } = &value.kind {
            for field in fields {
                if let Some(who) = self.who(&field.value) {
                    self.equal(place.field(&field.name).text, who);
                }
            }
        }
    }

    /// The rows of a collection may be of other people from here on.
    pub(super) fn rewritten(&mut self, collection: &str) {
        let number = self.reading.borrow_mut().next();
        Rc::make_mut(&mut self.written).insert(collection.to_string(), number);
    }

    /// A value written in the state: a row written whole is of the person the value says, whoever's was there.
    pub(super) fn wrote(&mut self, path: &Path, value: &Expr) {
        let row = match path.steps.last() {
            None => None,
            Some(Step::Index(i)) => Some(i),
            Some(Step::Field { .. }) => return,
        };
        let new = row.and_then(|i| self.who(i)).filter(|i| self.unused.contains(i));
        let new = new.is_some_and(|i| Rc::make_mut(&mut self.unused).remove(&i));
        if !new && !row.is_some_and(|i| self.keeps(path, i, value)) {
            self.rewritten(&path.root);
        }
        if let Some(row) = row.and_then(|i| self.indexed(&self.holder(path)?, i)) {
            self.made(&row, value);
        }
    }

    // Whether a row written whole names the person that the row there does.
    fn keeps(&self, path: &Path, i: &Expr, value: &Expr) -> bool {
        let ExprKind::Record { name, fields, .. } = &value.kind else { return false };
        let Some(record) = self.prog.record(name) else { return false };
        let Some(row) = self.holder(path).and_then(|of| self.indexed(&of, i)) else { return false };
        let mut subjects = record.fields.iter().filter_map(|field| field.personal.as_ref());
        subjects.all(|subject| {
            let who = fields.iter().find(|field| field.name == *subject).and_then(|field| self.who(&field.value));
            who.is_some_and(|who| self.one_person(&who, &row.field(subject).text))
        })
    }

    /// A name bound to each item of a list, one after the other.
    pub(super) fn bind(&mut self, item: &str, list: &Expr) {
        let people = self.people(list);
        self.bind_known(item, list, people);
    }

    // The same, of a list whose people were just found.
    fn bind_known(&mut self, item: &str, list: &Expr, people: People) {
        self.give(item, None, people);
        self.holds(&self.values(list), item);
    }

    /// What a condition says where it holds, and where it does not: the names it finds, and the people it says are one.
    pub(super) fn asked(&self, cond: &Expr) -> Asked<'a> {
        let (mut yes, mut no) = (self.clone(), self.clone());
        let people = match &cond.kind {
            ExprKind::Is { a, pattern } => {
                let people = self.people(a);
                if let Pattern::Tag(_, names) = pattern {
                    // What a tag holds is in a place of its own.
                    let place = self.place(a);
                    for (at, name) in names.iter().enumerate().filter(|(_, name)| !name.is_empty()) {
                        let place = place.as_ref().map(|place| place.field(&at.to_string()));
                        yes.give(name, place, people.clone());
                    }
                } else {
                    let values = self.values(a);
                    for name in pattern.named() {
                        yes.given(name, a, people.clone());
                        yes.holds(&values, name);
                    }
                }
                people
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                let one = self.asked(a);
                let other = one.yes.asked(b);
                yes = other.yes;
                both(one.people, other.people)
            }
            ExprKind::Binop { op, a, b } if op == "or" => {
                let one = self.asked(a);
                let other = one.no.asked(b);
                no = other.no;
                both(one.people, other.people)
            }
            ExprKind::Unop { op: Unop::Not, a } => {
                let other = self.asked(a);
                (yes, no) = (other.no, other.yes);
                other.people
            }
            ExprKind::Binop { op, a, b } if op == "==" || op == "!=" => {
                if self.names_people(a)
                    && let (Some(a), Some(b)) = (self.who(a), self.who(b))
                {
                    if op == "==" { &mut yes } else { &mut no }.equal(a, b);
                }
                self.people(cond)
            }
            _ => self.people(cond),
        };
        self.part(cond, &people);
        Asked { people, yes, no }
    }

    /// Each expression of one, and everything inside it, with what is known where it stands.
    pub(super) fn each<'e>(&self, e: &'e Expr, visit: &mut impl FnMut(&'e Expr, &Known<'a>)) {
        visit(e, self);
        match &e.kind {
            ExprKind::If { cond, then, els } => {
                self.each(cond, visit);
                let asked = self.asked(cond);
                asked.yes.each(then, visit);
                asked.no.each(els, visit);
            }
            ExprKind::Match(one) => {
                self.each(&one.of, visit);
                self.matched(one).1.each(&one.body, visit);
            }
            ExprKind::Binop { op, a, b } if op == "and" || op == "or" => {
                self.each(a, visit);
                let asked = self.asked(a);
                if op == "and" { asked.yes } else { asked.no }.each(b, visit);
            }
            ExprKind::Lambda(it) => self.function(it).each(&it.body, visit),
            ExprKind::Block(lines) => self.lines(lines, &mut |e, known, _| known.each(e, visit)),
            _ => {
                let given = self.given_each(e);
                for child in children(e) {
                    match &given {
                        // A function given the values of a list is read with what is known of them.
                        Some((by, body, inner)) if by.id == child.id => {
                            visit(child, self);
                            inner.each(body, visit);
                        }
                        _ => self.each(child, visit),
                    }
                }
            }
        }
    }

    // The function written in a method that goes over a list, its body, and what is known there.
    fn given_each<'e>(&self, e: &'e Expr) -> Option<(&'e Expr, &'e Expr, Known<'a>)> {
        let each::Asked { what, list, by: Some(by), given, .. } = each::asked(e)? else { return None };
        if let Some(start) = given.filter(|_| what == Each::Fold) {
            let it = written(by).filter(|it| it.params.len() == 2)?;
            return Some((by, &it.body, self.folding(list, start, it).1));
        }
        let (item, body) = of_one(by)?;
        Some((by, body, self.items(list).inside(item)))
    }

    // Each value of the lines of a block, with what is known where it stands, and whose it is. The outermost lines are
    // read until nothing more is known of what a `var` of theirs holds, and then once more to be seen.
    fn lines<'e>(&self, lines: &'e [Stmt], seen: &mut impl FnMut(&'e Expr, &Known<'a>, &People)) {
        let mut known = self.clone();
        let through = if let Some(through) = &self.through {
            Rc::clone(through)
        } else {
            let through = Rc::new(RefCell::new(Through::default()));
            known.through = Some(Rc::clone(&through));
            loop {
                read(
                    &mut Lines {
                        through: &through,
                        seen: &mut |_: &Expr, _: &Known<'a>, _: &People| {},
                        of: PhantomData,
                    },
                    lines,
                    &mut known.clone(),
                );
                if !through.borrow_mut().grew() {
                    break;
                }
            }
            through
        };
        read(&mut Lines { through: &through, seen, of: PhantomData }, lines, &mut known);
    }
}

// What is known of values, said of tuples that hold them at a place.
fn moved(values: &Values, at: &str) -> Vec<(Of, Of)> {
    let there = |of: &Of| if let Of::Value(rest) = of { Of::Value(format!(".{at}{rest}")) } else { of.clone() };
    values.iter().map(|(a, b)| (there(a), there(b))).collect()
}

/// One value of a list after the other, past the methods written over it so far: whose the list is, and what is known of
/// the value that goes on.
pub(super) struct Items<'a> {
    of: People,
    // Where the value is; none when it is in no place yet, as one no function was given, or a `map` worked out.
    place: Option<Place>,
    // The number of the first name bound to one of them, which no one outside sees.
    first: usize,
    // What is known of each value before the first function is given one.
    values: Values,
    // What is known around, whose names each function sees beside its own, and here.
    outside: Known<'a>,
    known: Known<'a>,
}

impl<'a> Items<'a> {
    /// The rows a name is bound to, one after the other, with what is known of them.
    pub(super) fn of_rows(known: Known<'a>, row: &str) -> Items<'a> {
        let held = known.names.get(row).expect("the row");
        let (of, place, first) = (held.people.clone(), held.place.clone(), held.number);
        Items { of, place, first, values: Values::default(), outside: known.clone(), known }
    }

    /// What is known inside a function given the value under a name.
    pub(super) fn inside(&mut self, item: &str) -> Known<'a> {
        let mut inner = self.known.clone();
        self.first = self.first.min(inner.give(item, self.place.clone(), self.of.clone()));
        inner.holds(&std::mem::take(&mut self.values), item);
        inner
    }

    /// Goes on past a function given the value under a name: with those it says yes of, or with what it makes of each.
    pub(super) fn go_on(&mut self, what: Each, item: &str, body: &Expr) {
        let inner = self.inside(item);
        self.place = match what {
            Each::Map | Each::FilterMap => inner.place(body),
            Each::Find | Each::Min | Each::Max => inner.root(item),
            _ if what.keeps() => inner.root(item),
            _ => None,
        };
        // What is learnt of a condition is learnt of its last line, and not where a `return` says yes before it.
        let learns = matches!(what, Each::Filter | Each::TakeWhile | Each::Find) && leaving(body).is_empty();
        let people = if learns {
            let asked = inner.asked(body);
            self.known = asked.yes;
            asked.people
        } else {
            let people = inner.gives(body);
            self.known = inner;
            people
        };
        self.known.names = self.outside.names.clone();
        self.of = both(std::mem::take(&mut self.of), people);
    }

    // Goes on with tuples of the value, at a place of each, and of what more is known.
    fn beside(&mut self, mut known: Vec<(Of, Of)>, at: &str) {
        known.extend(moved(&self.values(), at));
        (self.place, self.values) = (None, Rc::new(known));
    }

    // What is known of each value that goes on, past the names of the functions.
    fn values(&self) -> Values {
        let Some(place) = &self.place else { return Rc::clone(&self.values) };
        let said = |text: &String| match text.strip_prefix(&place.text) {
            Some(rest) if !rest.starts_with(|c: char| in_a_name(c) || c == '#') => Some(Of::Value(rest.to_string())),
            _ => (newest(text) < self.first).then(|| Of::Place(text.clone())),
        };
        let learnt = &self.known.same[self.outside.same.len()..];
        Rc::new(learnt.iter().filter_map(|(a, b)| Some((said(a)?, said(b)?))).collect())
    }

    // Whose the values are, where none of the names bound to one of them is in sight.
    fn seen_from_outside(&self) -> People {
        left_of(self.of.clone(), self.first.saturating_sub(1))
    }
}

// Lines read for whose each of their values is.
struct Lines<'l, 'a, S> {
    through: &'l RefCell<Through<People>>,
    seen: &'l mut S,
    of: PhantomData<&'a Program>,
}

impl<'a, 'e, S: FnMut(&'e Expr, &Known<'a>, &People)> Reads<'e> for Lines<'_, 'a, S> {
    type From = People;
    type Known = Known<'a>;

    fn through<R>(&mut self, ask: impl FnOnce(&mut Through<People>) -> R) -> R {
        ask(&mut self.through.borrow_mut())
    }

    fn value(&mut self, e: &'e Expr, known: &Known<'a>) -> People {
        let people = known.people(e);
        (self.seen)(e, known, &people);
        people
    }

    fn cond(&mut self, cond: &'e Expr, known: &Known<'a>) -> (People, Known<'a>, Known<'a>) {
        let asked = known.asked(cond);
        (self.seen)(cond, known, &asked.people);
        (asked.people, asked.yes, asked.no)
    }

    fn learn(&mut self, known: &mut Known<'a>, from: Known<'a>) {
        known.learn(from);
    }

    fn named(&mut self, name: &'e str, value: &'e Expr, people: People, known: &mut Known<'a>) {
        known.given(name, value, people);
    }

    fn var(&mut self, name: &'e str, people: People, known: &mut Known<'a>) {
        known.carries(name, people);
    }

    fn seen(&self, name: &str, people: People, known: &Known<'a>) -> People {
        let number = known.names.get(name).map_or(0, |held| held.number);
        left_of(people, number)
    }

    fn item(&mut self, name: &'e str, list: &'e Expr, people: People, known: &mut Known<'a>) {
        known.bind_known(name, list, people);
    }
}

// Whether a character goes on with a name.
fn in_a_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

// Whose values each pure gives, each read after those it calls, and those that call one another until nothing more is
// known of what one of them gives.
fn people_of_pures(prog: &Program) -> HashMap<String, Gives> {
    let read: Rc<RefCell<HashMap<String, Gives>>> = Rc::default();
    for round in rounds(prog) {
        read.borrow_mut().extend(round.iter().map(|name| (name.clone(), People::nothing())));
        loop {
            let mut more = false;
            for name in round {
                let pure = prog.pure(name).expect("a pure");
                let mut known = Known { pures: Some(Rc::clone(&read)), ..Known::new(prog) };
                pure.params.iter().for_each(|param| known.param(&param.name));
                // The parameters are the first names bound, in their order.
                let gives = left_of(known.gives(&pure.body), STATE + pure.params.len());
                let gives = gives.filter(|people| people.len() <= PEOPLE_MANY);
                more |= read.borrow_mut().get_mut(name).expect("its round").add(&gives);
            }
            if !more || !comes_back(prog, round) {
                break;
            }
        }
    }
    read.take()
}

/// The effect a statement calls, itself or for the value of a `let`.
pub(super) fn called<'e>(prog: &Program, stmt: &'e Stmt) -> Option<&'e str> {
    let (StmtKind::Call { name, .. } | StmtKind::Let { expr: Expr { kind: ExprKind::Call { name, .. }, .. }, .. }) =
        &stmt.kind
    else {
        return None;
    };
    prog.effects.contains(name).then_some(name)
}

/// The collections whose rows an effect writes whole, itself or through one it calls, and so may give to someone else.
pub(super) fn rewrites(prog: &Program, effect: &str, read: &mut BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(effect) = prog.effect(effect).filter(|effect| read.insert(effect.name.clone())) else { return out };
    let fresh = fresh_names(&effect.body);
    each_stmt(&effect.body, &mut |stmt| {
        if let Some(name) = called(prog, stmt) {
            out.extend(rewrites(prog, name, read));
        }
        let StmtKind::Write { path, .. } = &stmt.kind else { return };
        match path.steps.last() {
            Some(Step::Field { .. }) => {}
            Some(Step::Index(Expr { kind: ExprKind::Name(row), .. })) if fresh.contains(row) => {}
            _ => {
                out.insert(path.root.clone());
            }
        }
    });
    out
}

/// Whether statements never go past their end: the last refuses, on each way through it.
pub(crate) fn ends(stmts: &[Stmt]) -> bool {
    match stmts.last().map(|stmt| &stmt.kind) {
        // A `match` no case of which holds refuses.
        Some(StmtKind::Reject(_) | StmtKind::Unmatched) => true,
        Some(StmtKind::If { then, els, .. }) => ends(then) && ends(els),
        _ => false,
    }
}
