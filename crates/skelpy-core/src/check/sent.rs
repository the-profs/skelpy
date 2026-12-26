//! What a message carries (docs/design/personal.md, "What the log keeps of a call"). The log keeps what a call was given
//! sealed with the keys of the people whose values it wrote, and a message as it is until it runs, with its key: so a
//! value that is written as a person's is a person's in each message that carries it too, which the effect the message
//! goes to says, `personal name of who`, and is never the key of one. What a value is made from is followed through
//! each `let`, `var`, field, pure, function, and effect a call runs, and not by its name.

use super::each::{self, Asked, Each, written};
use super::expr::waits_on;
use super::personal::personal_of;
use super::program::Program;
use super::pure::{comes_back, rounds};
use super::through::{Adds, Reads, Through, leaving, picks, read};
use super::types::TyKind;
use super::walk::children;
use super::whose::shown;
use crate::errors::{Result, Span, fail_help};
use crate::syntax::ast::{self, Expr, ExprKind, Path, Step, Stmt, StmtKind};
use crate::syntax::show::{show_expr, show_type};
use crate::value::tree::Tree;
use std::collections::{BTreeSet, HashMap, HashSet};

// What a value came from outside the program, and which part of it: a parameter, `lines`, and the path into it, or the
// answer of another system, by the place that asked. And the part of the value that came from it, when that is no more
// than one: the `1` of each tuple of `lines.enumerate()`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Origin {
    root: String,
    path: Vec<String>,
    within: Vec<String>,
}

impl Origin {
    // What is left of it where a part of the value is read; nothing when it is of another part of a tuple.
    fn beside(&self, step: &str) -> Option<Origin> {
        match self.within.split_first() {
            None => Some(self.clone()),
            Some((at, rest)) if at == step => Some(Origin { within: rest.to_vec(), ..self.clone() }),
            Some((at, _)) if at != ITEM && step != ITEM => None,
            Some(_) => Some(self.whole()),
        }
    }

    fn of(root: String) -> Origin {
        Origin { root, path: Vec::new(), within: Vec::new() }
    }

    // Whether two hold something in common: one is the other, or a part of it.
    fn meets(&self, other: &Origin) -> bool {
        let shared = self.path.len().min(other.path.len());
        self.root == other.root && self.path[..shared] == other.path[..shared]
    }

    fn part(&self, step: &str) -> Origin {
        let mut path = self.path.clone();
        // A path as long as this is of a value that a loop or a pure goes down into: it holds the parts further in.
        if path.len() < PATH_LONG {
            path.push(step.to_string());
        }
        Origin { path, ..self.clone() }
    }

    // The same, as what a whole value came from.
    fn whole(&self) -> Origin {
        Origin { within: Vec::new(), ..self.clone() }
    }

    // As a mistake names it: `lines[...].name`.
    fn shown(&self) -> String {
        let mut out = shown(&self.root);
        for step in &self.path {
            if step == ITEM {
                out.push_str("[...]");
            } else {
                out.push('.');
                out.push_str(step);
            }
        }
        out
    }
}

// The step from a list, a map, or an `Option` of several to one of what it holds.
const ITEM: &str = "[]";

// How far into a value a part of it is told from the others.
const PATH_LONG: usize = 8;

// How many parts of what they are given a pure and an effect are known by: more of them are known by the larger parts that
// hold them, as a pure that calls itself for each branch of a tree would read twice as many at each step down.
const PARTS_MANY: usize = 1024;

type Origins = BTreeSet<Origin>;

// A value: what it is itself, or one of, whose fields are then parts of it; what else it came from, as what decided which
// it is; apart, what sits in a person's field of a record it holds; and whether it is a function that files what it is
// given, in such a field of a record it makes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Made {
    itself: Origins,
    plain: Origins,
    filed: Origins,
    files: bool,
}

impl Adds for Made {
    fn nothing() -> Made {
        Made::default()
    }

    // It is one of them.
    fn add(&mut self, other: &Made) -> bool {
        let before = self.clone();
        self.itself.extend(other.itself.iter().cloned());
        self.plain.extend(other.plain.iter().cloned());
        self.filed.extend(other.filed.iter().cloned());
        self.files |= other.files;
        *self != before
    }

    fn decides(self) -> Made {
        Made::of([self])
    }
}

impl Made {
    fn origin(origin: Origin) -> Made {
        Made { itself: BTreeSet::from([origin]), ..Made::default() }
    }

    // A value made from others: it came from all they came from.
    fn of(all: impl IntoIterator<Item = Made>) -> Made {
        all.into_iter().fold(Made::default(), |all, one| all.decided(&one))
    }

    // The same value, which another decided: which of several it is, or how many it holds.
    fn decided(mut self, by: &Made) -> Made {
        self.plain.extend(by.open());
        self.filed.extend(by.filed.iter().map(Origin::whole));
        self.files |= by.files;
        self
    }

    // What it came from, and holds as no person's.
    fn open(&self) -> Origins {
        self.itself.union(&self.plain).map(Origin::whole).collect()
    }

    // All it came from, wherever it holds it.
    fn from(&self) -> Origins {
        self.itself.iter().chain(&self.plain).chain(&self.filed).map(Origin::whole).collect()
    }

    // The same, and none of it as a person's.
    fn bare(mut self) -> Made {
        self.plain.append(&mut self.filed);
        self
    }

    // The same, given to a function that files what it is given.
    fn given_to_files(self) -> Made {
        Made { itself: Origins::new(), plain: self.open(), filed: self.from(), files: self.files }
    }

    fn part(&self, step: &str) -> Made {
        let mut out = Made { files: self.files, ..Made::default() };
        for one in &self.itself {
            let is_there = one.within.first().is_none_or(|at| at == step);
            let of = if one.within.is_empty() { Some(one.part(step)) } else { one.beside(step) };
            if is_there { &mut out.itself } else { &mut out.plain }.extend(of);
        }
        out.plain.extend(self.plain.iter().filter_map(|one| one.beside(step)));
        out.filed.extend(self.filed.iter().filter_map(|one| one.beside(step)));
        out
    }

    // A value that holds this one at a part of it, and nothing else.
    fn within(&self, step: &str) -> Made {
        let mut out = Made { files: self.files, ..Made::default() };
        let there = |one: &Origin| {
            let within = std::iter::once(step.to_string()).chain(one.within.iter().cloned()).collect();
            Origin { within, ..one.clone() }
        };
        for one in &self.itself {
            // As far in as this, it came from the whole.
            let deep = one.within.len() >= PATH_LONG;
            if deep {
                out.plain.insert(one.whole())
            } else {
                out.itself.insert(there(one))
            };
        }
        let put = |one: &Origin| if one.within.len() >= PATH_LONG { one.whole() } else { there(one) };
        out.plain.extend(self.plain.iter().map(put));
        out.filed.extend(self.filed.iter().map(put));
        out
    }

    // A tuple of these.
    fn tuple(all: impl IntoIterator<Item = Made>) -> Made {
        let mut out = Made::default();
        for (at, one) in all.into_iter().enumerate() {
            out.add(&one.within(&at.to_string()));
        }
        out
    }

    // What decided which value it is, and nothing of the value.
    fn deciding(&self) -> Made {
        Made {
            itself: Origins::new(),
            plain: self.plain.iter().filter(|one| one.within.is_empty()).cloned().collect(),
            ..Made::default()
        }
    }

    // The same, from parts no further in than `long`, which is made less until they are few.
    fn of_few(self, long: &mut usize) -> Made {
        let mut out = self.of_parts(*long);
        while out.itself.len() + out.plain.len() + out.filed.len() > PARTS_MANY && *long > 0 {
            *long -= 1;
            out = self.of_parts(*long);
        }
        out
    }

    // What was made from a part was made from the larger one that holds it, and is not that one itself.
    fn of_parts(&self, long: usize) -> Made {
        let (itself, larger): (Origins, Origins) = self.itself.iter().cloned().partition(|one| one.path.len() <= long);
        let mut plain = parts(&self.plain, long);
        plain.extend(parts(&larger, long));
        Made { itself, plain, filed: parts(&self.filed, long), files: self.files }
    }

    // What an origin of a body is where the body was given this value.
    fn at(&self, path: &[String]) -> Made {
        path.iter().fold(self.clone(), |made, step| made.part(step))
    }
}

// Where a value goes from an effect that the log keeps as it is.
#[derive(Clone, Debug, PartialEq)]
enum Kept {
    // A parameter of an effect a message goes to: the effect and the parameter.
    Message(String, String),
    Key,
    Database(String),
}

// What an effect does with what it is given: what it writes as a person's, and what goes where the log keeps it as it
// is, each with where it does it in the effect that is read; and what its result is.
#[derive(Clone, Debug, Default)]
struct Does {
    files: Origins,
    keeps: Vec<(Origins, Kept, Option<Span>)>,
    gives: Made,
}

impl Does {
    // What goes where the log keeps it, said once for each place it goes to: two calls of one effect send the same.
    fn keep(&mut self, from: &Origins, kept: Kept, at: Option<Span>) {
        let from = of_few(from);
        if !self.keeps.iter().any(|(one, to, _)| *to == kept && from.is_subset(one)) {
            self.keeps.push((from, kept, at));
        }
    }
}

// What each name is made from: a copy is made at each branch, and shares what neither changes.
type Names = Tree<String, Made>;

// What each parameter is given, where a pure or an effect is called.
type Given = HashMap<String, Made>;

// What to write where an effect takes a value that is a person's.
fn said_whose(effect: &str, param: &str, kind: &str) -> String {
    if kind == "Id" {
        return format!(
            "an Id says whose a value is, and is no one's value itself: write {param} in a field, and take it in a parameter, that is not personal"
        );
    }
    format!("say whose it is where {effect} takes it: {effect}(who: Id, personal {param} of who: {kind})")
}

/// What each effect of a program sends, read once for every call of it.
pub(super) struct Sent<'a> {
    prog: &'a Program,
    effects: HashMap<String, Does>,
    pures: HashMap<String, Made>,
    // The effects now read, so one that calls itself takes what it is given to reach everywhere.
    reading: Vec<String>,
    // The expressions of the body being read that say what it gives when a `return` or a `?` ends it, and what those read so
    // far were made from.
    leaving: HashSet<u32>,
    ends: Made,
    // The `var`s of the lines being read, when lines are.
    through: Option<Through<Made>>,
    // What each fold of the body being read was found to carry, by where it names it: one inside another is read again
    // from what is known of it, and so as often as they are deep.
    carried: HashMap<usize, Made>,
}

impl<'a> Sent<'a> {
    pub(super) fn new(prog: &'a Program) -> Sent<'a> {
        let mut sent = Sent {
            prog,
            effects: HashMap::new(),
            pures: HashMap::new(),
            reading: Vec::new(),
            leaving: HashSet::new(),
            ends: Made::default(),
            through: None,
            carried: HashMap::new(),
        };
        // Each pure after the ones it calls, and those that call one another until what each gives is known.
        for round in rounds(prog) {
            let mut long = PATH_LONG;
            loop {
                let mut more = false;
                for name in round {
                    let pure = prog.pure(name).expect("a pure");
                    let names = params_of(&pure.params);
                    sent.carried.clear();
                    let mut made = sent.gives(&pure.body, &names);
                    if let Some(before) = sent.pures.get(name) {
                        made.add(before);
                    }
                    let made = made.of_few(&mut long);
                    more |= sent.pures.insert(name.clone(), made.clone()) != Some(made);
                }
                if !more || !comes_back(prog, round) {
                    break;
                }
            }
        }
        sent
    }

    /// Checks that no value an effect writes as a person's goes in a message as anything else, is the key of one, or
    /// is written to a database; and that a message carries to an effect nothing it writes as a person's and does not
    /// say it.
    ///
    /// # Errors
    ///
    /// The first that does.
    pub(super) fn check(&mut self, effect: &ast::Effect) -> Result<()> {
        let does = self.effect(&effect.name);
        for (from, kept, at) in &does.keeps {
            let Some(found) = from.iter().find(|one| does.files.iter().any(|filed| filed.meets(one))) else { continue };
            let name = found.shown();
            let span = at.as_ref().unwrap_or(&effect.body[0].span);
            let written = format!("{name} is written as a person's");
            return match kept {
                Kept::Message(callee, param) => {
                    let kind = self
                        .prog
                        .effect(callee)
                        .and_then(|callee| callee.params.iter().find(|one| one.name == *param))
                        .map_or_else(|| "Text".to_string(), |one| show_type(&one.ty));
                    fail_help(
                        span,
                        format!("{written}, and goes to {callee} in a message, which the log keeps as it is"),
                        said_whose(callee, param, &kind),
                    )
                }
                Kept::Key => fail_help(
                    span,
                    format!("{written}, and is the key of a message, which the log keeps as it is"),
                    "key the message by an Id: let attempt = Id.new(), and key attempt",
                ),
                Kept::Database(db) => fail_help(
                    span,
                    format!("{written}, and is written to {db}, where forget could not clear it"),
                    "write the person's Id, and keep what is personal in the program's state",
                ),
            };
        }
        self.carried(effect)
    }

    // Each message of an effect to one that writes what it is given as a person's, without saying so.
    fn carried(&mut self, effect: &ast::Effect) -> Result<()> {
        let mut found = Ok(());
        super::walk::each_stmt(&effect.body, &mut |stmt| {
            let StmtKind::After(after) = &stmt.kind else { return };
            let first = (after.exec.is_none()).then_some((&after.name, &after.args));
            let others = after.follows().map(|call| (&call.name, &call.args));
            for (name, args) in first.into_iter().chain(others) {
                let Some(callee) = self.prog.effect(name) else { continue };
                let files = self.effect(name).files;
                for (param, arg) in callee.params.iter().filter(|param| !param.secret).zip(args) {
                    // What the program itself writes is in the program, and is no one's.
                    let said =
                        matches!(arg.kind, ExprKind::Text(_) | ExprKind::Int(_) | ExprKind::Bool(_) | ExprKind::None);
                    if found.is_err() || param.personal.is_some() || said {
                        continue;
                    }
                    if files.iter().any(|filed| filed.root == param.name) {
                        found = fail_help(
                            &arg.span,
                            format!(
                                "{name} writes {} as a person's, and takes it in a message, which the log keeps as it is",
                                param.name
                            ),
                            said_whose(name, &param.name, &show_type(&param.ty)),
                        );
                    }
                }
            }
        });
        found
    }

    fn effect(&mut self, name: &str) -> Does {
        if let Some(known) = self.effects.get(name) {
            return known.clone();
        }
        let mut does = Does::default();
        let Some(effect) = self.prog.effect(name) else { return does };
        if self.reading.iter().any(|one| one == name) {
            // What one that calls itself gives is made from what it was given.
            does.gives = Made::of(effect.params.iter().map(param_of)).given_to_files();
            return does;
        }
        self.reading.push(name.to_string());
        let mut names = params_of(effect.params.iter().filter(|param| !param.secret));
        let around = std::mem::take(&mut self.carried);
        self.block(&effect.body, &mut names, &mut does);
        does.gives = does.gives.of_few(&mut { PATH_LONG });
        does.files = of_few(&does.files);
        self.carried = around;
        self.reading.pop();
        self.effects.insert(name.to_string(), does.clone());
        does
    }

    fn block(&mut self, stmts: &[Stmt], names: &mut Names, does: &mut Does) {
        for stmt in stmts {
            self.stmt(stmt, names, does);
        }
    }

    // What a body gives at its end, and what it ends with before, none when it never does.
    fn body(&mut self, body: &Expr, names: &Names) -> (Made, Option<Made>) {
        let ends: HashSet<u32> = leaving(body).into_iter().map(|e| e.id).collect();
        let never = ends.is_empty();
        let around = (std::mem::replace(&mut self.leaving, ends), std::mem::take(&mut self.ends));
        let made = self.made(body, names);
        self.leaving = around.0;
        let ended = std::mem::replace(&mut self.ends, around.1);
        (made, (!never).then_some(ended))
    }

    // All that a body gives, at its end or before.
    fn gives(&mut self, body: &Expr, names: &Names) -> Made {
        match self.body(body, names) {
            (made, Some(ended)) => Made::of([made, ended]),
            (made, None) => made,
        }
    }

    fn stmt(&mut self, stmt: &Stmt, names: &mut Names, does: &mut Does) {
        for e in super::walk::stmt_exprs(stmt) {
            if let (_, Some(ended)) = self.body(e, names) {
                does.gives = Made::of([std::mem::take(&mut does.gives), ended]);
            }
        }
        match &stmt.kind {
            StmtKind::Let { name, expr, .. } => {
                let made = match &expr.kind {
                    ExprKind::Call { name, args, .. } if self.prog.effects.contains(name) => {
                        self.call(name, args, &stmt.span, names, does)
                    }
                    _ => self.made(expr, names),
                };
                names.put(name.clone(), made);
            }
            StmtKind::Call { name, args, .. } => {
                self.call(name, args, &stmt.span, names, does);
            }
            StmtKind::Write { path, expr, .. } => {
                let made = self.made(expr, names);
                if self.of_a_person(path) {
                    // The Id a row is found by, or that says whose it is, names the person, and the log keeps it.
                    let mut open = made.open();
                    for step in &path.steps {
                        if let Step::Index(i) = step {
                            let who = self.made(i, names).from();
                            open.retain(|one| !who.contains(one));
                        }
                    }
                    does.files.extend(open);
                }
                does.files.extend(made.filed);
            }
            StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                let made = self.made(expr, names);
                let before = std::mem::take(&mut does.gives);
                does.gives = if before == Made::default() { made } else { Made::of([before, made]) };
            }
            StmtKind::After(after) => {
                if after.exec.is_some() {
                    let made = Made::of(after.args.iter().map(|arg| self.made(arg, names)).collect::<Vec<_>>());
                    does.keep(&made.from(), Kept::Database(after.name.clone()), Some(stmt.span.clone()));
                } else {
                    self.message(&after.name, &after.args, names, does);
                }
                for call in after.follows() {
                    self.message(&call.name, &call.args, names, does);
                }
                if let Some(key) = &after.key {
                    does.keep(&self.made(key, names).from(), Kept::Key, Some(key.span.clone()));
                }
            }
            StmtKind::Stop { name, args } => self.message(name, args, names, does),
            StmtKind::If { cond, then, els } => {
                let (_, mut inner) = self.asked(cond, names);
                self.block(then, &mut inner, does);
                self.block(els, &mut names.clone(), does);
            }
            StmtKind::For { item, list, body, .. } => {
                let mut inner = names.clone();
                inner.put(item.clone(), self.made(list, names).part(ITEM));
                self.block(body, &mut inner, does);
            }
            _ => {}
        }
    }

    // What a message is given: a person's where its effect says so, and else kept as it is.
    fn message(&mut self, name: &str, args: &[Expr], names: &Names, does: &mut Does) {
        let Some(callee) = self.prog.effect(name) else { return };
        for (param, arg) in callee.params.iter().filter(|param| !param.secret).zip(args) {
            let made = self.made(arg, names);
            does.files.extend(made.filed.iter().cloned());
            if param.personal.is_some() {
                does.files.extend(made.open());
            } else {
                // What is in a person's field of a record a message carries is sealed there.
                let at = Some(arg.span.clone());
                does.keep(&made.open(), Kept::Message(name.to_string(), param.name.clone()), at);
            }
        }
    }

    // An effect called inside this one: what it does with its parameters it does with what they were given.
    fn call(&mut self, name: &str, args: &[Expr], span: &Span, names: &Names, does: &mut Does) -> Made {
        let Some(callee) = self.prog.effect(name) else { return Made::default() };
        let given: Given = callee
            .params
            .iter()
            .filter(|param| !param.secret)
            .zip(args)
            .map(|(param, arg)| (param.name.clone(), self.made(arg, names)))
            .collect();
        let inner = self.effect(name);
        for param in callee.params.iter().filter(|param| param.personal.is_some()) {
            does.files.extend(given.get(&param.name).into_iter().flat_map(Made::from));
        }
        does.files.extend(here(&inner.files, &given));
        for (from, kept, _) in &inner.keeps {
            does.keep(&here(from, &given), kept.clone(), Some(span.clone()));
        }
        given_to(&inner.gives, &given)
    }

    // Whether a path ends at a person's field.
    fn of_a_person(&self, path: &Path) -> bool {
        matches!(path.steps.last(), Some(Step::Field { name, rec, .. })
            if personal_of(self.prog, rec.as_deref(), name) == Some(true))
    }

    // What a condition is made from, and the names of what it guards, with those it finds, `name is some(n)`.
    fn asked(&mut self, cond: &Expr, names: &Names) -> (Made, Names) {
        let (made, inner) = match &cond.kind {
            ExprKind::Is { a, pattern } => {
                let made = self.made(a, names);
                let mut inner = names.clone();
                for name in pattern.named() {
                    inner.put(name.clone(), made.clone());
                }
                (Made::of([made]), inner)
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                let (one, inner) = self.asked(a, names);
                let (other, inner) = self.asked(b, &inner);
                (Made::of([one, other]), inner)
            }
            _ => return (self.made(cond, names), names.clone()),
        };
        self.ended_by(cond, &made);
        (made, inner)
    }

    // What an expression was made from is in what the body gives, when it says something of where that ends, and in what a
    // loop around it changes, when it says how many turns are done whole.
    fn ended_by(&mut self, e: &Expr, made: &Made) {
        if self.leaving.contains(&e.id) {
            self.ends.add(made);
        }
        if let Some(through) = &mut self.through {
            through.part(e, made);
        }
    }

    // What a value is made from. A value of the state is the program's, and came from no one here.
    fn made(&mut self, e: &Expr, names: &Names) -> Made {
        let made = self.of(e, names);
        self.ended_by(e, &made);
        made
    }

    #[allow(clippy::too_many_lines)]
    fn of(&mut self, e: &Expr, names: &Names) -> Made {
        if waits_on(self.prog, e).is_some() {
            let root = show_expr(e).split('(').next().unwrap_or_default().to_string();
            return Made::origin(Origin::of(format!("the answer of {root}#{}", e.id)));
        }
        match &e.kind {
            ExprKind::Name(n) => names.get(n).cloned().unwrap_or_default(),
            ExprKind::Some(a) | ExprKind::Ok(a) | ExprKind::Err(a) | ExprKind::Try(a) => self.made(a, names),
            ExprKind::Match(one) => {
                let of = self.made(&one.of, names);
                let mut inner = names.clone();
                if let Some(held) = &one.held {
                    inner.put(held.clone(), of);
                }
                self.made(&one.body, &inner)
            }
            ExprKind::Field { a, name, rec, .. } => {
                let made = self.made(a, names).part(name);
                // What is read of a person's field is out of it.
                if personal_of(self.prog, rec.as_deref(), name) == Some(true) { made.bare() } else { made }
            }
            ExprKind::Tuple(items) => Made::tuple(items.iter().map(|item| self.made(item, names)).collect::<Vec<_>>()),
            ExprKind::List(items) => {
                let mut out = Made::default();
                for item in items {
                    out.add(&self.made(item, names).within(ITEM));
                }
                out
            }
            ExprKind::Index { a, i } => {
                let (of, at) = (self.made(a, names).part(ITEM), self.made(i, names));
                // A row that an Id finds is what the program keeps of it, and not the Id, which the log says anyway.
                if self.prog.types.get(&i.id).is_some_and(|key| key.kind == TyKind::Id) {
                    return of;
                }
                if at == Made::default() { of } else { Made::of([of, at]) }
            }
            ExprKind::Record { name, fields, .. } => {
                let values: Vec<Made> = fields.iter().map(|field| self.made(&field.value, names)).collect();
                let mut all = Vec::new();
                for (field, made) in fields.iter().zip(&values) {
                    let mut made = made.clone();
                    let record = self
                        .prog
                        .record(name)
                        .and_then(|record| record.fields.iter().find(|one| one.name == field.name));
                    if let Some(subject) = record.and_then(|field| field.personal.as_ref()) {
                        // The Id that says whose the field is names the person, and the log keeps it.
                        let who = fields.iter().position(|one| one.name == *subject);
                        let who = who.map(|at| values[at].from()).unwrap_or_default();
                        let (plain, filed) = made.from().into_iter().partition(|one| who.contains(one));
                        made = Made { itself: Origins::new(), plain, filed, files: made.files };
                    }
                    all.push(made);
                }
                Made::of(all)
            }
            ExprKind::If { cond, then, els } => {
                let (cond, inner) = self.asked(cond, names);
                let mut one = self.made(then, &inner);
                one.add(&self.made(els, names));
                one.decided(&cond)
            }
            ExprKind::Is { .. } => self.asked(e, names).0,
            ExprKind::Binop { op, .. } if op == "and" => self.asked(e, names).0,
            ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args } if self.prog.pures.contains(name) => {
                let Some(pure) = self.prog.pure(name) else { return Made::default() };
                let given: Vec<Made> = args.iter().map(|arg| self.made(arg, names)).collect();
                let files = given.iter().any(|one| one.files);
                let params = pure.params.iter().map(|param| param.name.clone());
                let made = given_to(&self.pures.get(name).cloned().unwrap_or_default(), &params.zip(given).collect());
                // What a function files is what the pure gives it, which is of what the pure was given.
                if files { made.given_to_files() } else { made }
            }
            ExprKind::Apply { of, args } => {
                let of = self.made(of, names);
                let given = Made::of(args.iter().map(|arg| self.made(arg, names)).collect::<Vec<_>>());
                let given = if of.files { given.given_to_files() } else { given };
                Made::of([of, given])
            }
            ExprKind::Lambda(it) => {
                let mut inner = names.clone();
                let given = |at: usize| Origin::of(format!("{GIVEN}{}#{at}", e.id));
                for (at, param) in it.params.iter().enumerate() {
                    inner.put(param.name.clone(), Made::origin(given(at)));
                }
                let mut made = self.gives(&it.body, &inner);
                let is_given = |one: &Origin| (0..it.params.len()).any(|at| one.root == given(at).root);
                made.files |= made.filed.iter().any(is_given);
                let kept = |from: Origins| from.into_iter().filter(|one| !is_given(one)).collect();
                Made { itself: Origins::new(), plain: kept(made.open()), filed: kept(made.filed), files: made.files }
            }
            ExprKind::Block(lines) => {
                let picked: HashSet<u32> = picks(lines).into_iter().map(|e| e.id).collect();
                let outermost = self.through.is_none();
                if outermost {
                    self.through = Some(Through::default());
                    loop {
                        read(&mut Lines { sent: self, picked: &picked, made: Vec::new() }, lines, &mut names.clone());
                        if !self.through.as_mut().is_some_and(Through::grew) {
                            break;
                        }
                    }
                }
                let mut by = Lines { sent: self, picked: &picked, made: Vec::new() };
                read(&mut by, lines, &mut names.clone());
                let mut made = std::mem::take(&mut by.made);
                if outermost {
                    self.through = None;
                }
                if made.len() == 1 { made.remove(0) } else { Made::of(made) }
            }
            _ => {
                if let Some(asked) = each::asked(e).filter(|asked| asked.by.is_none_or(|by| written(by).is_some())) {
                    return self.of_each(&asked, names);
                }
                let all: Vec<Made> = children(e).into_iter().map(|child| self.made(child, names)).collect();
                match (&e.kind, all.as_slice()) {
                    // A part of a text is made of it, and is not one of the values it holds.
                    (ExprKind::Method { name, of_text: false, .. }, [of, given @ ..]) => of_library(name, of, given),
                    _ => Made::of(all),
                }
            }
        }
    }

    // What a method makes of the values of a list, with the function written in it if it is given one.
    fn of_each(&mut self, asked: &Asked, names: &Names) -> Made {
        let of = self.made(asked.list, names);
        let Some(it) = asked.by.and_then(written) else {
            let given = asked.given.map(|given| self.made(given, names)).unwrap_or_default();
            return match asked.what {
                // The place of each is of no value, and of what decided which there are.
                Each::Enumerate => Made::tuple([of.deciding(), of.part(ITEM)]).within(ITEM),
                Each::Zip => {
                    let both = [of.part(ITEM).decided(&given.deciding()), given.part(ITEM).decided(&of.deciding())];
                    Made::tuple(both).within(ITEM)
                }
                Each::Min | Each::Max => of.part(ITEM),
                what if what.keeps() => of.decided(&given),
                _ => Made::of([of, given]),
            };
        };
        let mut inner = names.clone();
        if let (Each::Fold, Some(start), [acc, item]) = (asked.what, asked.given, it.params.as_slice()) {
            let mut carried = self.made(start, names);
            inner.put(item.name.clone(), of.part(ITEM));
            let place = acc.name.as_ptr().addr();
            if let Some(known) = self.carried.get(&place) {
                carried.add(known);
            }
            inner.put(acc.name.clone(), carried.clone());
            while carried.add(&self.gives(&it.body, &inner)) {
                inner.put(acc.name.clone(), carried.clone());
            }
            self.carried.insert(place, carried.clone());
            // How many values there are is in what it carries.
            return Made::of([of, carried]);
        }
        for param in &it.params {
            inner.put(param.name.clone(), of.part(ITEM));
        }
        let made = self.gives(&it.body, &inner);
        match asked.what {
            Each::Find | Each::Min | Each::Max => of.part(ITEM).decided(&made),
            what if what.keeps() => of.decided(&made),
            Each::Partition => {
                let one = of.decided(&made);
                Made::tuple([one.clone(), one])
            }
            // A list of some of the values, under what its function gives of each.
            Each::Group => of.part(ITEM).within(ITEM).within(ITEM).decided(&made),
            // A `Result` of a list holds what the list does.
            Each::Map | Each::FilterMap | Each::TryMap | Each::MapValues => made.within(ITEM),
            // Of what is in the lists that its function gives.
            Each::FlatMap => made,
            // A sum, a count, and a mean are made of what the function gives.
            _ => Made::of([made]),
        }
    }
}

// What a method of the library that takes no function gives of a value and of what it is given.
fn of_library(name: &str, of: &Made, given: &[Made]) -> Made {
    match (name, given) {
        ("first" | "last", []) => of.part(ITEM),
        ("reverse" | "values", []) => of.clone(),
        ("slice", _) => given.iter().fold(of.clone(), Made::decided),
        ("chunks" | "windows", _) => given.iter().fold(of.part(ITEM).within(ITEM).within(ITEM), Made::decided),
        ("entries", []) => Made::tuple([Made::of([of.clone()]), of.part(ITEM)]).within(ITEM),
        // What a list has at a place, or a map under a key.
        ("with", [at, item]) => {
            let mut out = of.clone().decided(at);
            out.add(&item.within(ITEM));
            out
        }
        // What an `Option` holds, or a value instead.
        ("default", [other]) => {
            let mut out = of.clone();
            out.add(other);
            out
        }
        _ => Made::of(std::iter::once(of).chain(given).cloned()),
    }
}

// The root of what a function is given, which no program can write.
const GIVEN: &str = "|given|";

// Lines read for what each of their values is made from, and the lines themselves from those `picked`.
struct Lines<'l, 's, 'p> {
    sent: &'s mut Sent<'p>,
    picked: &'l HashSet<u32>,
    made: Vec<Made>,
}

impl Lines<'_, '_, '_> {
    fn picked_out(&mut self, e: &Expr, made: &Made) {
        if self.picked.contains(&e.id) {
            self.made.push(made.clone());
        }
    }
}

impl<'e> Reads<'e> for Lines<'_, '_, '_> {
    type From = Made;
    type Known = Names;

    fn through<R>(&mut self, ask: impl FnOnce(&mut Through<Made>) -> R) -> R {
        ask(self.sent.through.as_mut().expect("lines are read"))
    }

    fn value(&mut self, e: &'e Expr, names: &Names) -> Made {
        let made = self.sent.made(e, names);
        self.picked_out(e, &made);
        made
    }

    fn cond(&mut self, cond: &'e Expr, names: &Names) -> (Made, Names, Names) {
        let (made, inner) = self.sent.asked(cond, names);
        self.picked_out(cond, &made);
        (made, inner, names.clone())
    }

    fn learn(&mut self, _: &mut Names, _: Names) {}

    fn named(&mut self, name: &'e str, _: &'e Expr, made: Made, names: &mut Names) {
        names.put(name.to_string(), made);
    }

    fn var(&mut self, name: &'e str, made: Made, names: &mut Names) {
        names.put(name.to_string(), made);
    }

    fn seen(&self, _: &str, made: Made, _: &Names) -> Made {
        made
    }

    fn item(&mut self, name: &'e str, _: &'e Expr, made: Made, names: &mut Names) {
        names.put(name.to_string(), made.part(ITEM));
    }
}

fn parts(from: &Origins, long: usize) -> Origins {
    let part = |one: &Origin| Origin { path: one.path[..one.path.len().min(long)].to_vec(), ..one.clone() };
    from.iter().map(part).collect()
}

fn of_few(from: &Origins) -> Origins {
    Made { plain: from.clone(), ..Made::default() }.of_few(&mut { PATH_LONG }).plain
}

fn param_of(param: &ast::Param) -> Made {
    Made::origin(Origin::of(param.name.clone()))
}

fn params_of<'p>(params: impl IntoIterator<Item = &'p ast::Param>) -> Names {
    let mut names = Names::new();
    params.into_iter().for_each(|param| names.put(param.name.clone(), param_of(param)));
    names
}

// What origins of a body are where it was called with these values; one that is no parameter, as an answer the body
// asked for, stays as it is.
fn here(from: &Origins, given: &Given) -> Origins {
    from.iter()
        .flat_map(|one| match given.get(&one.root) {
            Some(made) => {
                let there = |from: Origin| Origin { within: one.within.clone(), ..from };
                made.at(&one.path).from().into_iter().map(there).collect()
            }
            None => BTreeSet::from([one.clone()]),
        })
        .collect()
}

fn given_to(made: &Made, given: &Given) -> Made {
    // What a value it was given already held in a person's field it holds there still.
    let there = |one: &Origin| given.get(&one.root).map_or_else(|| Made::origin(one.whole()), |of| of.at(&one.path));
    let put = |made: Made, one: &Origin| one.within.iter().rev().fold(made, |made, step| made.within(step));
    let mut out = Made { filed: here(&made.filed, given), files: made.files, ..Made::default() };
    for one in &made.itself {
        out.add(&put(there(one), one));
    }
    for one in &made.plain {
        out.add(&put(Made::of([there(one)]), one));
    }
    out
}
