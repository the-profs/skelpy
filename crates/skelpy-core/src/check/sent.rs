//! What a message carries (docs/design/personal.md, "What the log keeps of a call"). The log keeps what a call was given
//! sealed with the keys of the people whose values it wrote, and a message as it is until it runs, with its key: so a
//! value that is written as a person's is a person's in each message that carries it too, which the effect the message
//! goes to says, `personal name of who`, and is never the key of one. What a value is made from is followed through
//! each `let`, field, pure, and effect a call runs, and not by its name.

use super::expr::waits_on;
use super::personal::personal_of;
use super::program::Program;
use super::walk::children;
use super::whose::shown;
use crate::errors::{Result, Span, fail_help};
use crate::syntax::ast::{self, Expr, ExprKind, Path, Step, Stmt, StmtKind};
use crate::syntax::show::{show_expr, show_type};
use std::collections::{BTreeSet, HashMap};

// What a value came from outside the program, and which part of it: a parameter, `lines`, and the path into it, or the
// answer of another system, by the place that asked.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Origin {
    root: String,
    path: Vec<String>,
}

impl Origin {
    // Whether two hold something in common: one is the other, or a part of it.
    fn meets(&self, other: &Origin) -> bool {
        let shared = self.path.len().min(other.path.len());
        self.root == other.root && self.path[..shared] == other.path[..shared]
    }

    fn part(&self, step: &str) -> Origin {
        let mut path = self.path.clone();
        path.push(step.to_string());
        Origin { root: self.root.clone(), path }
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

type Origins = BTreeSet<Origin>;

// A value: what it came from; which of that sits in a person's field of a record it holds; and whether it is that
// origin itself, whose fields are then parts of it.
#[derive(Clone, Debug, Default)]
struct Made {
    from: Origins,
    filed: Origins,
    itself: bool,
}

impl Made {
    fn origin(origin: Origin) -> Made {
        Made { from: BTreeSet::from([origin]), filed: Origins::new(), itself: true }
    }

    // A value made from others: it came from all they came from.
    fn of(all: impl IntoIterator<Item = Made>) -> Made {
        let mut out = Made::default();
        for one in all {
            out.from.extend(one.from);
            out.filed.extend(one.filed);
        }
        out
    }

    fn part(&self, step: &str) -> Made {
        if self.itself {
            return Made { from: self.from.iter().map(|one| one.part(step)).collect(), ..self.clone() };
        }
        self.clone()
    }

    // What an origin of a body is where the body was given this value.
    fn at(&self, path: &[String]) -> Made {
        path.iter().fold(self.clone(), |made, step| made.part(step))
    }
}

// Where a value goes from an effect that the log keeps as it is.
#[derive(Clone, Debug)]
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

type Names = HashMap<String, Made>;

/// What each effect of a program sends, read once for every call of it.
pub(super) struct Sent<'a> {
    prog: &'a Program,
    effects: HashMap<String, Does>,
    pures: HashMap<String, Made>,
    // The effects and the pures now read, so one that calls itself takes what it is given to reach everywhere.
    reading: Vec<String>,
    // What each `?` of the body being read ends it with.
    ends: Vec<Made>,
}

impl<'a> Sent<'a> {
    pub(super) fn new(prog: &'a Program) -> Sent<'a> {
        Sent { prog, effects: HashMap::new(), pures: HashMap::new(), reading: Vec::new(), ends: Vec::new() }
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
                        format!(
                            "say whose it is where {callee} takes it: {callee}(who: Id, personal {param} of who: {kind})"
                        ),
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
            let others = after.then.iter().chain(&after.compensate).map(|call| (&call.name, &call.args));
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
                            format!(
                                "say whose it is where {name} takes it: {name}(who: Id, personal {} of who: {})",
                                param.name,
                                show_type(&param.ty)
                            ),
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
            does.gives = Made::of(effect.params.iter().map(param_of));
            does.gives.filed.clone_from(&does.gives.from);
            return does;
        }
        self.reading.push(name.to_string());
        let mut names: Names = effect
            .params
            .iter()
            .filter(|param| !param.secret)
            .map(|param| (param.name.clone(), param_of(param)))
            .collect();
        self.block(&effect.body, &mut names, &mut does);
        self.reading.pop();
        self.effects.insert(name.to_string(), does.clone());
        does
    }

    fn block(&mut self, stmts: &[Stmt], names: &mut Names, does: &mut Does) {
        for stmt in stmts {
            self.stmt(stmt, names, does);
        }
    }

    // What a value gives beside itself: what each `?` in it ends the pure or the effect with.
    fn ended(&mut self, e: &Expr, names: &Names) -> Vec<Made> {
        let mut asks = false;
        super::walk::walk_expr(e, &mut |e| asks |= matches!(e.kind, ExprKind::Try(_)));
        if !asks {
            return Vec::new();
        }
        let before = std::mem::take(&mut self.ends);
        self.made(e, names);
        std::mem::replace(&mut self.ends, before)
    }

    fn stmt(&mut self, stmt: &Stmt, names: &mut Names, does: &mut Does) {
        for e in super::walk::stmt_exprs(stmt) {
            let ends = self.ended(e, names);
            if !ends.is_empty() {
                let before = std::mem::take(&mut does.gives);
                does.gives = Made::of(std::iter::once(before).chain(ends));
            }
        }
        match &stmt.kind {
            StmtKind::Let { name, expr } => {
                let made = match &expr.kind {
                    ExprKind::Call { name, args, .. } if self.prog.effects.contains(name) => {
                        self.call(name, args, &stmt.span, names, does)
                    }
                    _ => self.made(expr, names),
                };
                names.insert(name.clone(), made);
            }
            StmtKind::Call { name, args, .. } => {
                self.call(name, args, &stmt.span, names, does);
            }
            StmtKind::Write { path, expr, .. } => {
                let mut made = self.made(expr, names);
                if self.of_a_person(path) {
                    // The Id a row is found by, or that says whose it is, names the person, and the log keeps it.
                    for step in &path.steps {
                        if let Step::Index(i) = step {
                            let who = self.made(i, names).from;
                            made.from.retain(|one| !who.contains(one));
                        }
                    }
                    does.files.extend(made.from);
                } else {
                    does.files.extend(made.filed);
                }
            }
            StmtKind::Result(expr) => {
                let made = self.made(expr, names);
                let before = std::mem::take(&mut does.gives);
                does.gives =
                    if before.from.is_empty() && before.filed.is_empty() { made } else { Made::of([before, made]) };
            }
            StmtKind::After(after) => {
                if after.exec.is_some() {
                    let made = Made::of(after.args.iter().map(|arg| self.made(arg, names)).collect::<Vec<_>>());
                    does.keeps.push((made.from, Kept::Database(after.name.clone()), Some(stmt.span.clone())));
                } else {
                    self.message(&after.name, &after.args, names, does);
                }
                for call in after.then.iter().chain(&after.compensate) {
                    self.message(&call.name, &call.args, names, does);
                }
                if let Some(key) = &after.key {
                    does.keeps.push((self.made(key, names).from, Kept::Key, Some(key.span.clone())));
                }
            }
            StmtKind::Stop { name, args } => self.message(name, args, names, does),
            StmtKind::If { cond, then, els } => {
                let mut inner = names.clone();
                self.found_by(cond, &mut inner);
                self.block(then, &mut inner, does);
                self.block(els, &mut names.clone(), does);
            }
            StmtKind::For { item, list, body, .. } => {
                let mut inner = names.clone();
                inner.insert(item.clone(), self.made(list, names).part(ITEM));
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
                does.files.extend(made.from);
            } else {
                // What is in a person's field of a record a message carries is sealed there.
                let plain = made.from.difference(&made.filed).cloned().collect();
                does.keeps.push((plain, Kept::Message(name.to_string(), param.name.clone()), Some(arg.span.clone())));
            }
        }
    }

    // An effect called inside this one: what it does with its parameters it does with what they were given.
    fn call(&mut self, name: &str, args: &[Expr], span: &Span, names: &Names, does: &mut Does) -> Made {
        let Some(callee) = self.prog.effect(name) else { return Made::default() };
        let given: Names = callee
            .params
            .iter()
            .filter(|param| !param.secret)
            .zip(args)
            .map(|(param, arg)| (param.name.clone(), self.made(arg, names)))
            .collect();
        let inner = self.effect(name);
        for param in callee.params.iter().filter(|param| param.personal.is_some()) {
            does.files.extend(given.get(&param.name).into_iter().flat_map(|made| made.from.iter().cloned()));
        }
        does.files.extend(here(&inner.files, &given));
        for (from, kept, _) in &inner.keeps {
            does.keeps.push((here(from, &given), kept.clone(), Some(span.clone())));
        }
        given_to(&inner.gives, &given)
    }

    // Whether a path ends at a person's field.
    fn of_a_person(&self, path: &Path) -> bool {
        matches!(path.steps.last(), Some(Step::Field { name, rec, .. })
            if personal_of(self.prog, rec.as_deref(), name) == Some(true))
    }

    // The names a condition finds, `name is some(n)`, for what it guards.
    fn found_by(&mut self, cond: &Expr, names: &mut Names) {
        match &cond.kind {
            ExprKind::Is { a, pattern } => {
                if let Some(name) = pattern.named() {
                    let made = self.made(a, names);
                    names.insert(name.clone(), made);
                }
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                self.found_by(a, names);
                self.found_by(b, names);
            }
            _ => {}
        }
    }

    // What a value is made from. A value of the state is the program's, and came from no one here.
    fn made(&mut self, e: &Expr, names: &Names) -> Made {
        if waits_on(self.prog, e).is_some() {
            let root = show_expr(e).split('(').next().unwrap_or_default().to_string();
            return Made::origin(Origin { root: format!("the answer of {root}#{}", e.id), path: Vec::new() });
        }
        match &e.kind {
            ExprKind::Name(n) => names.get(n).cloned().unwrap_or_default(),
            ExprKind::Some(a) | ExprKind::Ok(a) | ExprKind::Err(a) => self.made(a, names),
            ExprKind::Try(a) => {
                let made = self.made(a, names);
                self.ends.push(made.clone());
                made
            }
            ExprKind::Match(one) => {
                let of = self.made(&one.of, names);
                let mut inner = names.clone();
                inner.extend(one.held.clone().map(|held| (held, of)));
                self.made(&one.body, &inner)
            }
            ExprKind::Field { a, name, .. } => self.made(a, names).part(name),
            ExprKind::Index { a, i } => {
                let (of, at) = (self.made(a, names).part(ITEM), self.made(i, names));
                if at.from.is_empty() { of } else { Made::of([of, at]) }
            }
            ExprKind::Record { name, fields } => {
                let mut all = Vec::new();
                for field in fields {
                    let mut made = self.made(&field.value, names);
                    let record = self
                        .prog
                        .record(name)
                        .and_then(|record| record.fields.iter().find(|one| one.name == field.name));
                    if let Some(subject) = record.and_then(|field| field.personal.as_ref()) {
                        // The Id that says whose the field is names the person, and the log keeps it.
                        let who = fields.iter().find(|one| one.name == *subject);
                        let who = who.map(|one| self.made(&one.value, names).from).unwrap_or_default();
                        made.filed = made.from.difference(&who).cloned().collect();
                    }
                    all.push(made);
                }
                Made::of(all)
            }
            ExprKind::If { cond, then, els } => {
                let mut inner = names.clone();
                self.found_by(cond, &mut inner);
                Made::of([self.made(cond, names), self.made(then, &inner), self.made(els, names)])
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                let mut inner = names.clone();
                self.found_by(a, &mut inner);
                Made::of([self.made(a, names), self.made(b, &inner)])
            }
            ExprKind::Map { list, item, init, body, where_, .. } => {
                let of = self.made(list, names);
                let mut inner = names.clone();
                inner.insert(item.clone(), of.part(ITEM));
                let mut all = vec![self.made(body, &inner)];
                // A map holds what its body makes of each item, and an aggregate what its rows were.
                all.extend(where_.as_deref().map(|where_| self.made(where_, &inner)));
                all.extend(init.as_deref().map(|init| self.made(init, names)));
                Made::of(all)
            }
            ExprKind::Fold { list, init, acc, item, body } => {
                let start = self.made(init, names);
                let mut inner = names.clone();
                inner.insert(item.clone(), self.made(list, names).part(ITEM));
                inner.insert(acc.clone(), start.clone());
                let once = self.made(body, &inner);
                inner.insert(acc.clone(), Made::of([start.clone(), once]));
                Made::of([start, self.made(body, &inner)])
            }
            ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args } if self.prog.pures.contains(name) => {
                let Some(pure) = self.prog.pure(name) else { return Made::default() };
                let args: Names = pure
                    .params
                    .iter()
                    .zip(args)
                    .map(|(param, arg)| (param.name.clone(), self.made(arg, names)))
                    .collect();
                let gives = self.pure(name);
                given_to(&gives, &args)
            }
            _ => Made::of(children(e).into_iter().map(|child| self.made(child, names)).collect::<Vec<_>>()),
        }
    }

    fn pure(&mut self, name: &str) -> Made {
        if let Some(known) = self.pures.get(name) {
            return known.clone();
        }
        let Some(pure) = self.prog.pure(name) else { return Made::default() };
        if self.reading.iter().any(|one| one == name) {
            let mut all = Made::of(pure.params.iter().map(param_of));
            all.filed.clone_from(&all.from);
            return all;
        }
        self.reading.push(name.to_string());
        let names: Names = pure.params.iter().map(|param| (param.name.clone(), param_of(param))).collect();
        let ends = std::mem::take(&mut self.ends);
        let mut made = self.made(&pure.body, &names);
        let ends = std::mem::replace(&mut self.ends, ends);
        if !ends.is_empty() {
            made = Made::of(std::iter::once(made).chain(ends));
        }
        self.reading.pop();
        self.pures.insert(name.to_string(), made.clone());
        made
    }
}

fn param_of(param: &ast::Param) -> Made {
    Made::origin(Origin { root: param.name.clone(), path: Vec::new() })
}

// What origins of a body are where it was called with these values; one that is no parameter, as an answer the body
// asked for, stays as it is.
fn here(from: &Origins, given: &Names) -> Origins {
    from.iter()
        .flat_map(|one| match given.get(&one.root) {
            Some(made) => made.at(&one.path).from,
            None => BTreeSet::from([one.clone()]),
        })
        .collect()
}

fn given_to(made: &Made, given: &Names) -> Made {
    let mut out = Made { from: here(&made.from, given), filed: here(&made.filed, given), itself: false };
    // What a value it was given already held in a person's field it holds still.
    for one in &made.from {
        if let Some(value) = given.get(&one.root) {
            out.filed.extend(value.at(&one.path).filed);
        }
    }
    out.itself = made.itself && made.from.iter().all(|one| given.get(&one.root).is_none_or(|value| value.itself));
    out
}
