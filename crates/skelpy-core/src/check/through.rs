//! What a value of lines came from, whatever a check follows: whose it is, what it was made from, how old it may be. It
//! came from the values put in it, and from what decided which. A `var` holds what each line put in it, the lines of a
//! loop once more for each turn, and each condition such a line is under: `if ill { days = 1 }` says in `days` who is
//! ill. A turn that a `break` or a `continue` cuts short leaves every line after it undone, so what decides that is in
//! each `var` the loop changes. And a pure gives what its last line does, or what a `return` or a `?` ends it with: what
//! decides which of them is reached is in what it gives.

use super::each::asked;
use super::lines::never_ends;
use super::walk::{children, inner_blocks, stmt_exprs};
use crate::syntax::ast::{Expr, ExprKind, Stmt, StmtKind};
use std::collections::{HashMap, HashSet};

/// What a value came from, as a check follows it: two of them add up.
pub(super) trait Adds: Clone {
    /// What came from nothing.
    fn nothing() -> Self;

    /// Adds what another value came from, and says whether that is more than was known.
    fn add(&mut self, other: &Self) -> bool;

    /// The same of a condition, as what decided a value, which holds nothing of it.
    fn decides(self) -> Self {
        self
    }
}

/// What the `var`s of the lines being read came from, as far as it is known: the lines are read until it grows no more.
#[derive(Clone, Debug)]
pub(super) struct Through<T> {
    vars: HashMap<String, Var<T>>,
    // What each condition around the line came from, the outermost first.
    under: Vec<T>,
    // The loops around the line, each by its place, with how many conditions it is itself under.
    loops: Vec<(usize, usize)>,
    // What decides whether a turn of each loop is cut short, and the parts of its values that do, each by its id.
    cuts: HashMap<usize, T>,
    deciding: HashMap<usize, HashSet<u32>>,
    more: bool,
}

// What a `var` came from, and how many conditions and loops are around the line that declares it: those say whether it is
// there, and nothing of what it holds.
#[derive(Clone, Debug)]
struct Var<T> {
    from: T,
    under: usize,
    loops: usize,
}

impl<T> Default for Through<T> {
    fn default() -> Through<T> {
        Through {
            vars: HashMap::new(),
            under: Vec::new(),
            loops: Vec::new(),
            cuts: HashMap::new(),
            deciding: HashMap::new(),
            more: false,
        }
    }
}

impl<T: Adds> Through<T> {
    /// Whether more is known than when this was last asked.
    pub(super) fn grew(&mut self) -> bool {
        std::mem::take(&mut self.more)
    }

    /// What is read next is under a condition, until `past`.
    pub(super) fn under(&mut self, cond: T) {
        self.under.push(cond.decides());
    }

    /// The end of what is under a condition.
    pub(super) fn past(&mut self) {
        self.under.pop();
    }

    /// The body of a loop, which `by` says how many turns of are done, until `turned`.
    pub(super) fn turns(&mut self, line: &Stmt, by: T) {
        let place = std::ptr::from_ref(line).addr();
        self.deciding.entry(place).or_insert_with(|| {
            let body = inner_blocks(line).into_iter();
            body.flat_map(|body| cutting(body)).map(|e| e.id).collect()
        });
        self.loops.push((place, self.under.len()));
        self.under(by);
    }

    /// The end of the body of a loop.
    pub(super) fn turned(&mut self) {
        self.past();
        self.loops.pop();
    }

    /// A `break` or a `continue`: how many turns of its loop are done whole says something of the conditions it is under.
    pub(super) fn cut(&mut self) {
        let Some((place, from)) = self.loops.last() else { return };
        let cut = self.cuts.entry(*place).or_insert_with(T::nothing);
        for cond in &self.under[*from..] {
            self.more |= cut.add(cond);
        }
    }

    /// A part of a value that was read, and what it came from: `if ill { break } else { 1 }` cuts a turn short as a line
    /// does, and what decides it is in what the loop changes.
    pub(super) fn part(&mut self, e: &Expr, from: &T) {
        let Some((place, _)) = self.loops.last() else { return };
        if self.deciding.get(place).is_some_and(|parts| parts.contains(&e.id)) {
            self.more |= self.cuts.entry(*place).or_insert_with(T::nothing).add(&from.clone().decides());
        }
    }

    /// The line that declares a `var`, and what its start came from. What it holds came from, as far as it is known.
    pub(super) fn starts(&mut self, name: &str, start: &T) -> T {
        let (under, loops) = (self.under.len(), self.loops.len());
        let var = Var { from: T::nothing(), under, loops };
        let var = self.vars.entry(name.to_string()).or_insert(var);
        self.more |= var.from.add(start);
        var.from.clone()
    }

    /// A value put in a `var`; `seen` says what is left of what it came from where the `var` was declared.
    pub(super) fn put(&mut self, name: &str, value: &T, seen: impl FnOnce(T) -> T) {
        let Some(var) = self.vars.get_mut(name) else { return };
        let mut from = value.clone();
        for cond in &self.under[var.under..] {
            from.add(cond);
        }
        for (place, _) in &self.loops[var.loops..] {
            if let Some(cut) = self.cuts.get(place) {
                from.add(cut);
            }
        }
        self.more |= var.from.add(&seen(from));
    }
}

/// A check that reads lines in order, with what it knows at each: what each name is, and what holds there.
pub(super) trait Reads<'e> {
    /// What a value came from.
    type From: Adds;
    /// What is known at a line.
    type Known: Clone;

    /// Asks what is known of the `var`s of the lines.
    fn through<R>(&mut self, ask: impl FnOnce(&mut Through<Self::From>) -> R) -> R;

    /// A value of a line, and what is known where it stands. What it came from.
    fn value(&mut self, e: &'e Expr, known: &Self::Known) -> Self::From;

    /// A condition of a line. What it came from, and what is known where it holds and where it does not.
    fn cond(&mut self, cond: &'e Expr, known: &Self::Known) -> (Self::From, Self::Known, Self::Known);

    /// What was found to hold in a branch holds after it; the names it bound are not there.
    fn learn(&mut self, known: &mut Self::Known, from: Self::Known);

    /// A name a line gives a value, `let name = value`.
    fn named(&mut self, name: &'e str, value: &'e Expr, from: Self::From, known: &mut Self::Known);

    /// A `var`, and what all it holds came from.
    fn var(&mut self, name: &'e str, from: Self::From, known: &mut Self::Known);

    /// What is left of what a value came from where the `var` it is put in was declared.
    fn seen(&self, name: &str, from: Self::From, known: &Self::Known) -> Self::From;

    /// The name of each item of a list a loop walks.
    fn item(&mut self, name: &'e str, list: &'e Expr, from: Self::From, known: &mut Self::Known);
}

/// Reads lines in order, once: every value of each, and what the `var`s hold.
pub(super) fn read<'e, R: Reads<'e>>(by: &mut R, lines: &'e [Stmt], known: &mut R::Known) {
    for line in lines {
        match &line.kind {
            StmtKind::Let { name, expr, .. } => {
                let from = by.value(expr, known);
                by.named(name, expr, from, known);
            }
            StmtKind::Var { name, expr, .. } => {
                let start = by.value(expr, known);
                let holds = by.through(|through| through.starts(name, &start));
                by.var(name, holds, known);
            }
            StmtKind::Assign { name, expr } => {
                let value = by.value(expr, known);
                let mut through = by.through(std::mem::take);
                through.put(name, &value, |from| by.seen(name, from, known));
                by.through(|all| *all = through);
            }
            StmtKind::If { cond, then, els } => {
                let (from, mut yes, mut no) = by.cond(cond, known);
                by.through(|through| through.under(from));
                read(by, then, &mut yes);
                read(by, els, &mut no);
                by.through(Through::past);
                // Past a branch that leaves the lines, what kept them out of it holds.
                let leaves = |branch: &[Stmt]| branch.last().is_some_and(never_ends);
                match (leaves(then), leaves(els)) {
                    (true, false) => by.learn(known, no),
                    (false, true) => by.learn(known, yes),
                    _ => {}
                }
            }
            StmtKind::Each { item, list, body, .. } => {
                let from = by.value(list, known);
                by.through(|through| through.turns(line, from.clone()));
                let mut inner = known.clone();
                by.item(item, list, from, &mut inner);
                read(by, body, &mut inner);
                by.through(Through::turned);
            }
            StmtKind::While { cond, body } => {
                let (from, mut inner, _) = by.cond(cond, known);
                by.through(|through| through.turns(line, from));
                read(by, body, &mut inner);
                by.through(Through::turned);
            }
            StmtKind::Break | StmtKind::Continue => by.through(Through::cut),
            _ => {
                for e in stmt_exprs(line) {
                    by.value(e, known);
                }
            }
        }
    }
}

/// What the value of lines came from: each value a way through them ends with, and the conditions that say which way.
pub(super) fn picks(lines: &[Stmt]) -> Vec<&Expr> {
    match lines.last().map(|line| &line.kind) {
        Some(StmtKind::Result(value)) => vec![value],
        Some(StmtKind::If { cond, then, els }) => {
            let mut out = vec![cond];
            out.extend(picks(then));
            out.extend(picks(els));
            out
        }
        _ => Vec::new(),
    }
}

/// What a body gives by ending before its last line, beside its value: what each `return` and `?` of it ends it with, and
/// what decides whether one is reached.
pub(super) fn leaving(body: &Expr) -> Vec<&Expr> {
    let mut out = Vec::new();
    leaves(body, &mut out);
    out
}

// Whether an expression ends the body it is in; if so, what with, and what decides it, are added.
fn leaves<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) -> bool {
    match &e.kind {
        // What a function ends is the function.
        ExprKind::Lambda(_) => return false,
        ExprKind::Block(lines) => return lines_leave(lines, out),
        _ => {}
    }
    let mut any = false;
    for child in children(e) {
        any |= leaves(child, out);
    }
    if let ExprKind::Try(of) = &e.kind {
        out.push(of);
        any = true;
    }
    if any {
        out.extend(guards(e));
    }
    any
}

fn lines_leave<'e>(lines: &'e [Stmt], out: &mut Vec<&'e Expr>) -> bool {
    let mut any = false;
    for line in lines {
        let mut here = false;
        for e in stmt_exprs(line) {
            // The lines inside are read as lines below.
            here |= leaves(e, out);
        }
        for block in inner_blocks(line) {
            here |= lines_leave(block, out);
        }
        match &line.kind {
            StmtKind::Return(value) => {
                out.push(value);
                here = true;
            }
            StmtKind::If { cond, .. } if here => out.push(cond),
            // A turn cut short, or one more of them, is what decides whether a later one ends the body.
            StmtKind::Each { list: head, body, .. } | StmtKind::While { cond: head, body } if here => {
                out.push(head);
                decides(body, out);
            }
            _ => {}
        }
        any |= here;
    }
    any
}

// Every condition of the lines of a loop.
fn decides<'e>(lines: &'e [Stmt], out: &mut Vec<&'e Expr>) {
    fn within<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
        out.extend(guards(e));
        match &e.kind {
            ExprKind::Lambda(_) => {}
            ExprKind::Block(lines) => decides(lines, out),
            _ => children(e).into_iter().for_each(|child| within(child, out)),
        }
    }
    for line in lines {
        if let StmtKind::If { cond: head, .. }
        | StmtKind::Each { list: head, .. }
        | StmtKind::While { cond: head, .. } = &line.kind
        {
            out.push(head);
        }
        for e in stmt_exprs(line) {
            within(e, out);
        }
        for block in inner_blocks(line) {
            decides(block, out);
        }
    }
}

/// What decides whether a turn of a loop is cut short, by a `break` or a `continue` of its lines or of a value of theirs.
pub(super) fn cutting(body: &[Stmt]) -> Vec<&Expr> {
    let mut out = Vec::new();
    lines_cut(body, &mut out);
    out
}

// Whether lines cut a turn of the loop around them short; if so, what decides it is added.
fn lines_cut<'e>(lines: &'e [Stmt], out: &mut Vec<&'e Expr>) -> bool {
    let mut any = false;
    for line in lines {
        any |= matches!(line.kind, StmtKind::Break | StmtKind::Continue);
        for e in stmt_exprs(line) {
            any |= cuts(e, out);
        }
        // What a loop inside breaks is that loop.
        if let StmtKind::If { cond, then, els } = &line.kind
            && lines_cut(then, out) | lines_cut(els, out)
        {
            out.push(cond);
            any = true;
        }
    }
    any
}

fn cuts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) -> bool {
    match &e.kind {
        ExprKind::Lambda(_) => return false,
        ExprKind::Block(lines) => return lines_cut(lines, out),
        _ => {}
    }
    let mut any = false;
    for child in children(e) {
        if cuts(child, out) {
            out.extend(guards(e).into_iter().filter(|guard| !std::ptr::eq(*guard, child)));
            any = true;
        }
    }
    any
}

/// The parts of an expression that decide which others are worked out, and how often. The cases of a `match` are the `if`s
/// of its body, which say it.
pub(super) fn guards(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        ExprKind::If { cond, .. } => vec![cond],
        ExprKind::Binop { op, a, .. } if op == "and" || op == "or" => vec![a],
        // What an Option or a Result has instead is worked out when it holds nothing, and what is asked of each value of a
        // list as often as it has some.
        ExprKind::Method { recv, name, .. }
            if matches!(name.as_str(), "default" | "or_err") || asked(e).is_some_and(|asked| asked.by.is_some()) =>
        {
            vec![recv]
        }
        _ => Vec::new(),
    }
}
