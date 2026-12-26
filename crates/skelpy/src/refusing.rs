//! What an effect tells whoever calls it when it refuses, `reject "only {left} left"` and `err(Full(left))`: the fields
//! of the records and the shared values that the text or the reason is made of, followed through each `let`, name, pure,
//! and function, and not what only decides whether it refuses. It is a way out of the server as a view is.

use skelpy_core::check::program::Program;
use skelpy_core::check::types::TyKind;
use skelpy_core::check::walk::{
    children, each_stmt, early_ends, expr_names, line_names, stmt_exprs, values_of, walk_own,
};
use skelpy_core::syntax::ast::{self, Expr, ExprKind, Stmt, StmtKind};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// What the refusals of an effect are made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told<'p> {
    /// The fields, each with its record.
    pub fields: BTreeSet<(&'p str, &'p str)>,
    /// The shared values that are no rows.
    pub state: BTreeSet<&'p str>,
}

// The names of a body, each with what gives it a value.
#[derive(Default)]
struct Names<'p>(HashMap<&'p str, Vec<Given<'p>>>);

// A value, and the names of the body it is read in, where that is another: a pure's parameters are of its call.
type Given<'p> = (&'p Expr, Option<Rc<Names<'p>>>);

struct Reading<'p> {
    prog: &'p Program,
    told: Told<'p>,
    // What was read already, whole or in part, with the names of one body.
    met: HashSet<(u32, bool, *const Names<'p>)>,
    // The pures whose body is being read, so one that calls itself is read once.
    inside: Vec<&'p str>,
}

/// What each effect tells by its refusals, with those of the effects it calls, which refuse its call too.
#[must_use]
pub fn told(prog: &Program) -> HashMap<&str, Told<'_>> {
    let mut own: HashMap<&str, (Told, BTreeSet<&str>)> = HashMap::new();
    for effect in prog.effects() {
        own.insert(&effect.name, (of_effect(prog, effect), called(prog, effect)));
    }
    let mut all = HashMap::new();
    for effect in prog.effects() {
        let (mut told, mut seen, mut left) = (Told::default(), BTreeSet::new(), vec![effect.name.as_str()]);
        while let Some(name) = left.pop() {
            if let Some((of, calls)) = own.get(name).filter(|_| seen.insert(name)) {
                told.fields.extend(&of.fields);
                told.state.extend(&of.state);
                left.extend(calls);
            }
        }
        all.insert(effect.name.as_str(), told);
    }
    all
}

// The effects that one calls within its own call.
fn called<'p>(prog: &Program, effect: &'p ast::Effect) -> BTreeSet<&'p str> {
    let mut out = BTreeSet::new();
    each_stmt(&effect.body, &mut |stmt| {
        if let StmtKind::Call { name, .. } | StmtKind::Let { expr: Expr { kind: ExprKind::Call { name, .. }, .. }, .. } =
            &stmt.kind
            && prog.effects.contains(name)
        {
            out.insert(name.as_str());
        }
    });
    out
}

fn of_effect<'p>(prog: &'p Program, effect: &'p ast::Effect) -> Told<'p> {
    let mut reading = Reading { prog, told: Told::default(), met: HashSet::new(), inside: Vec::new() };
    let mut names = Names::default();
    names.of_lines(&effect.body);
    let names = Rc::new(names);
    each_stmt(&effect.body, &mut |stmt| match &stmt.kind {
        StmtKind::Reject(why) => reading.value(why, false, &names),
        StmtKind::Result(value) | StmtKind::Return(Some(value)) => {
            reading.errs(value, &names);
            reading.ends(value, &names);
        }
        _ => stmt_exprs(stmt).into_iter().for_each(|e| reading.ends(e, &names)),
    });
    reading.told
}

impl<'p> Names<'p> {
    fn give(&mut self, name: &'p str, value: &'p Expr) {
        self.0.entry(name).or_default().push((value, None));
    }

    fn of_lines(&mut self, lines: &'p [Stmt]) {
        each_stmt(lines, &mut |line| {
            for (name, value) in line_names(line) {
                self.give(name, value);
            }
            for e in stmt_exprs(line) {
                self.of_value(e);
            }
        });
    }

    fn of_value(&mut self, e: &'p Expr) {
        for (name, value) in expr_names(e) {
            self.give(name, value);
        }
        if let ExprKind::Block(lines) = &e.kind {
            self.of_lines(lines);
            return;
        }
        for child in children(e) {
            self.of_value(child);
        }
    }
}

// The methods whose value is some of what they are asked of, or what holds it, with nothing worked out of it.
const SAME: [&str; 26] = [
    "filter",
    "sort",
    "sort_by",
    "take",
    "skip",
    "take_while",
    "skip_while",
    "slice",
    "reverse",
    "first",
    "last",
    "find",
    "min_by",
    "max_by",
    "unique",
    "unique_by",
    "partition",
    "group_by",
    "chunks",
    "windows",
    "enumerate",
    "default",
    "or_err",
    "values",
    "entries",
    "list",
];

impl<'p> Reading<'p> {
    // Each `x?` and each `return` of a value that ends the body it is in with an `err`.
    fn ends(&mut self, e: &'p Expr, names: &Rc<Names<'p>>) {
        early_ends(e).into_iter().filter_map(|(value, _)| value).for_each(|value| self.errs(value, names));
    }

    // What the `err` of a value that may be one holds.
    fn errs(&mut self, e: &'p Expr, names: &Rc<Names<'p>>) {
        if self.prog.type_of(e).is_some_and(|kind| !matches!(kind.kind, TyKind::Result(..) | TyKind::Any)) {
            return;
        }
        match &e.kind {
            ExprKind::Err(why) => self.value(why, false, names),
            ExprKind::Method { name, args, .. } if name == "or_err" => {
                for why in args {
                    self.value(why, false, names);
                }
            }
            ExprKind::Ok(_) | ExprKind::None | ExprKind::Some(_) => {}
            ExprKind::Try(of) => self.errs(of, names),
            ExprKind::If { then, els, .. } => {
                self.errs(then, names);
                self.errs(els, names);
            }
            ExprKind::Match(one) => self.errs(&one.body, names),
            ExprKind::Block(lines) => values_of(lines).into_iter().for_each(|value| self.errs(value, names)),
            ExprKind::Name(name) if names.0.contains_key(name.as_str()) => {
                self.each_given(name, false, names, Reading::errs);
            }
            ExprKind::Call { name, args, .. } if self.enters(name) => {
                let pure = self.prog.pure(name).expect("a pure");
                let within = given(pure, args, names);
                self.errs(&pure.body, &within);
                self.ends(&pure.body, &within);
                self.inside.pop();
            }
            _ => self.value(e, false, names),
        }
    }

    // What a value holds, or, `part`, a part of it that is read by its name, or how many it holds.
    fn value(&mut self, e: &'p Expr, part: bool, names: &Rc<Names<'p>>) {
        match &e.kind {
            ExprKind::Field { a, name, rec: Some(rec), .. } => {
                if !part {
                    self.whole(e);
                }
                self.field(rec, name);
                self.value(a, true, names);
            }
            ExprKind::Field { a: of, .. } | ExprKind::Try(of) | ExprKind::Ok(of) | ExprKind::Some(of) => {
                self.value(of, part, names);
            }
            ExprKind::Name(name) => {
                if names.0.contains_key(name.as_str()) {
                    self.each_given(name, part, names, |reading, value, names| reading.value(value, part, names));
                } else if let Some(shared) = self.prog.shared_of(name) {
                    self.told.state.insert(&shared.name);
                    if !part {
                        self.whole(e);
                    }
                } else if !part {
                    self.whole(e);
                }
            }
            ExprKind::Is { a, .. } => self.value(a, true, names),
            ExprKind::Index { a, i } => {
                self.value(a, part, names);
                self.value(i, false, names);
            }
            ExprKind::Block(lines) => values_of(lines).into_iter().for_each(|value| self.value(value, part, names)),
            ExprKind::Match(one) => self.value(&one.body, part, names),
            ExprKind::Method { recv, name, .. } if SAME.contains(&name.as_str()) => self.value(recv, part, names),
            ExprKind::Method { recv, args, .. } => {
                let given = args.iter().any(|arg| matches!(arg.kind, ExprKind::Lambda(_)));
                self.value(recv, given || matches!(&e.kind, ExprKind::Method { name, .. } if name == "length"), names);
                for arg in args {
                    self.value(arg, false, names);
                }
            }
            ExprKind::Lambda(it) => gives(&it.body).into_iter().for_each(|value| self.value(value, part, names)),
            ExprKind::Call { name, args, .. } if self.enters(name) => {
                let pure = self.prog.pure(name).expect("a pure");
                let within = given(pure, args, names);
                for value in gives(&pure.body) {
                    self.value(value, part, &within);
                }
                self.inside.pop();
            }
            _ => children(e).into_iter().for_each(|child| self.value(child, false, names)),
        }
    }

    // Each value a name is given, once.
    fn each_given(
        &mut self,
        name: &str,
        part: bool,
        names: &Rc<Names<'p>>,
        mut read: impl FnMut(&mut Reading<'p>, &'p Expr, &Rc<Names<'p>>),
    ) {
        for (value, from) in &names.0[name] {
            let within = from.as_ref().unwrap_or(names);
            if self.met.insert((value.id, part, Rc::as_ptr(within))) {
                read(self, value, within);
            }
        }
    }

    // Whether a call is of a pure that is not being read, which is read from here.
    fn enters(&mut self, name: &str) -> bool {
        let Some(pure) = self.prog.pure(name).filter(|pure| !self.inside.contains(&pure.name.as_str())) else {
            return false;
        };
        self.inside.push(&pure.name);
        true
    }

    fn field(&mut self, record: &str, field: &str) {
        let Some(record) = self.prog.record(record) else { return };
        if let Some(field) = record.fields.iter().find(|one| one.name == field) {
            self.told.fields.insert((&record.name, &field.name));
        }
    }

    // Every field of the records a value holds.
    fn whole(&mut self, e: &Expr) {
        let prog = self.prog;
        for name in prog.type_of(e).map(|kind| prog.reached_by(kind)).unwrap_or_default() {
            if let Some(record) = prog.record_behind(name) {
                self.told.fields.extend(prog.fields_of(name).map(|field| (&*record.name, &*field.name)));
            }
        }
    }
}

// What the body of a pure or of a function gives: its own value, and that of each `return` in it.
fn gives(body: &Expr) -> Vec<&Expr> {
    let mut out = vec![body];
    walk_own(body, &mut |part| {
        if let ExprKind::Block(lines) = &part.kind {
            each_stmt(lines, &mut |line| {
                if let StmtKind::Return(Some(value)) = &line.kind {
                    out.push(value);
                }
            });
        }
    });
    out
}

// The names of a pure's body, its parameters among them, given what the call says where it is.
fn given<'p>(pure: &'p ast::Pure, args: &'p [Expr], names: &Rc<Names<'p>>) -> Rc<Names<'p>> {
    let mut within = Names::default();
    within.of_value(&pure.body);
    for (param, arg) in pure.params.iter().zip(args) {
        within.0.insert(&param.name, vec![(arg, Some(Rc::clone(names)))]);
    }
    Rc::new(within)
}
