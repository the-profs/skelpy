//! The kinds of the lines of a block that gives a value, and of a function written where it is used.
//!
//! What a `var` holds is what every line puts in it, one after the line that reads it too, as the lines of a loop come
//! again. So lines with a `var` are read until nothing more is known of what any of them holds, which says nothing, and
//! then once more, which says what is wrong. The first of these readings leaves every number written open, as any of them
//! may be of the kind a later line says: `var total = 0`, then `total = total + line.price`, is a sum of what the prices
//! are, and so is what `all = all + [0]` adds to a list of them.
//!
//! Where what a `var` holds came from is followed beside its kind (`through.rs`).

use super::super::through::{Adds, Through};
use super::super::walk::{any_stmt, each_stmt, stmt_exprs, values_of, walk_expr};
use super::{Checker, Scope, more_known, refine};
use crate::check::types::{Marks, Ty, TyKind, fits, join, show};
use crate::errors::Span;
use crate::syntax::ast::{Expr, ExprKind, KindParam, Lambda, SType, Stmt, StmtKind};
use crate::syntax::show::show_written;
use std::collections::HashMap;

/// What a body gives, which `?` and `return` end early.
pub(super) struct Gives<'a> {
    /// The pure or the effect by its name, or the function, as a mistake says it.
    pub(super) name: String,
    /// What kind it gives.
    pub(super) kind: Wanted<'a>,
    /// Whether it is an effect, whose lines may call another.
    pub(super) effect: bool,
    /// The first value a way through it gives, and the kind of all that were read, but for the last line of a pure or of
    /// a function.
    pub(super) found: Option<(&'a Expr, Ty)>,
}

/// What is known of the kind a body gives before it is read.
pub(super) enum Wanted<'a> {
    /// The program says it.
    Said(Ty),
    /// It is an effect's, which says none.
    Nothing,
    /// It is a function's, which nothing says: it is what its `return`s and its value share.
    Open {
        /// What each `return` gives.
        returns: Vec<(&'a Expr, Ty)>,
        /// What the `?`s give that end it.
        tried: Ty,
    },
}

/// The lines being read, and what is known of what they hold.
#[derive(Default)]
pub(super) struct Lines {
    // Whether lines are read, those of the outermost block and of the ones inside it.
    within: bool,
    // What each `var` holds, and what each `fold` carries, by its name, which no other of the block has, and whether the
    // program says its kind; empty in lines that have no `var`.
    vars: HashMap<String, (Ty, bool)>,
    // What each came from, which is written on what it holds.
    through: Through<Marks>,
    // What they are read for.
    reading: Reading,
    // Whether more is known of what they hold than when the reading began.
    more: bool,
}

/// What lines are read for.
#[derive(Clone, Copy, Default, PartialEq)]
enum Reading {
    /// What is wrong in them, once.
    #[default]
    Mistakes,
    /// What they hold, and so again, with each number written still of any kind.
    Open,
    /// The same, with each number written of the kind it is alone.
    Closed,
}

impl Lines {
    // Whether they are read for what they hold.
    fn are_settling(&self) -> bool {
        self.reading != Reading::Mistakes
    }

    /// Whether what they hold is known by reading them until nothing more is.
    pub(super) fn are_settled(&self) -> bool {
        self.are_settling() || !self.vars.is_empty()
    }
}

impl Adds for Marks {
    fn nothing() -> Marks {
        Marks::default()
    }

    fn add(&mut self, other: &Marks) -> bool {
        let before = self.clone();
        Marks::add(self, other);
        *self != before
    }
}

/// What a function is asked to be given where nothing said so far says it: the kind of no value.
pub(super) fn unsaid() -> Ty {
    Ty::taken(&KindParam::named(""))
}

fn is_unsaid(t: &Ty) -> bool {
    *t == unsaid() || t.holds().into_iter().any(is_unsaid)
}

// Whether lines have a `var`, in a block inside them too.
fn has_var(lines: &[Stmt]) -> bool {
    let var = |line: &Stmt| matches!(line.kind, StmtKind::Var { .. });
    let mut any = any_stmt(lines, &var);
    each_stmt(lines, &mut |line| {
        for e in stmt_exprs(line) {
            walk_expr(e, &mut |e| any |= matches!(&e.kind, ExprKind::Block(lines) if any_stmt(lines, &var)));
        }
    });
    any
}

impl<'a> Checker<'a> {
    /// What lines give, each way through them.
    pub(super) fn block(&mut self, lines: &'a [Stmt], scope: &Scope) -> Ty {
        if self.lines.within {
            return self.read(lines, scope);
        }
        let outer = std::mem::replace(&mut self.lines, Lines { within: true, ..Lines::default() });
        let mut got = None;
        if has_var(lines) {
            let probing = std::mem::replace(&mut self.probing, true);
            for reading in [Reading::Open, Reading::Closed] {
                self.lines.reading = reading;
                self.lines.more = true;
                while std::mem::take(&mut self.lines.more) | self.lines.through.grew() {
                    got = Some(self.read(lines, scope));
                }
            }
            self.lines.reading = Reading::Mistakes;
            self.probing = probing;
        }
        // What is read for what it is made of alone says nothing, and is not read again to say it.
        let got = got.filter(|_| self.silent()).unwrap_or_else(|| self.read(lines, scope));
        self.lines = outer;
        got
    }

    /// Whether what is read is the body of a pure or of a function, or the lines of a value, wherever they are.
    pub(super) fn in_a_value(&self) -> bool {
        self.lines.within || self.gives.as_ref().is_some_and(|gives| !gives.effect)
    }

    /// Whether lines are read with each number written of any kind.
    pub(super) fn numbers_are_open(&self) -> bool {
        self.lines.reading == Reading::Open
    }

    // The lines of a block, read once.
    fn read(&mut self, lines: &'a [Stmt], scope: &Scope) -> Ty {
        self.lines_of(lines, &mut scope.inner());
        let values = values_of(lines);
        let given = values.iter().map(|value| self.types[&value.id].clone()).collect();
        self.united(&values, given, "these lines give")
    }

    fn lines_of(&mut self, lines: &'a [Stmt], scope: &mut Scope) {
        for line in lines {
            self.line(line, scope);
        }
    }

    fn line(&mut self, line: &'a Stmt, scope: &mut Scope) {
        match &line.kind {
            StmtKind::Result(value) => {
                self.expr(value, scope);
            }
            StmtKind::Var { name, ty, expr } => {
                let said = ty.as_ref().map(|ty| self.taken(ty));
                if let Some(said) = &said {
                    self.ask(expr, said);
                }
                let start = self.expr(expr, scope);
                let holds = self.starts(name, expr, start, said);
                scope.set(name.clone(), holds);
            }
            StmtKind::Assign { name, expr } => {
                let want = scope.get(name).cloned().unwrap_or_else(Ty::any);
                self.ask(expr, &want);
                let got = self.expr(expr, scope);
                let got = self.settle(expr, got, &want);
                if !fits(&got, &want) {
                    let message = format!("{name} is {}, found {}", show(&want), show(&got));
                    self.err(&expr.span, message, self.turned(&got, &want));
                }
                self.put(name, &got);
            }
            StmtKind::If { cond, then, els } => {
                self.condition(cond, scope);
                let mut inner = scope.inner();
                self.bind_pattern(cond, &mut inner);
                self.under(cond);
                self.lines_of(then, &mut inner);
                self.lines_of(els, &mut scope.inner());
                self.past();
            }
            StmtKind::Each { item, shape, list, body } => {
                let t = self.expr(list, scope);
                let mut inner = scope.inner();
                let each = self.item_of(&t, &list.span);
                inner.set(item.clone(), self.shaped(shape.as_deref(), each));
                self.turns(line, list, body, &mut inner);
            }
            StmtKind::While { cond, body } => {
                self.condition(cond, scope);
                let mut inner = scope.inner();
                self.bind_pattern(cond, &mut inner);
                self.turns(line, cond, body, &mut inner);
            }
            StmtKind::Return(value) => self.returned(value.as_ref(), &line.span, scope),
            StmtKind::Break | StmtKind::Continue => self.lines.through.cut(),
            _ => self.stmt(line, scope, false),
        }
    }

    // The body of a loop, which `by` says how many turns of are done.
    fn turns(&mut self, line: &'a Stmt, by: &Expr, body: &'a [Stmt], scope: &mut Scope) {
        let from = self.came(by);
        self.lines.through.turns(line, from);
        self.lines_of(body, scope);
        self.lines.through.turned();
    }

    /// What an expression that was read came from.
    pub(super) fn came(&self, e: &Expr) -> Marks {
        self.types.get(&e.id).map(|t| t.marks.clone()).unwrap_or_default()
    }

    /// What is read next is under a condition, until `past`.
    pub(super) fn under(&mut self, cond: &Expr) {
        if self.lines.within {
            let from = self.came(cond);
            self.lines.through.under(from);
        }
    }

    /// The end of what is under a condition.
    pub(super) fn past(&mut self) {
        self.lines.through.past();
    }

    /// The value of a line that makes a name, of the kind the line says when it says one.
    pub(super) fn named(&mut self, name: &str, ty: Option<&SType>, expr: &'a Expr, scope: &mut Scope) -> Ty {
        let Some(ty) = ty else { return self.expr(expr, scope) };
        let said = self.taken(ty);
        self.ask(expr, &said);
        let got = self.expr(expr, scope);
        let got = self.settle(expr, got, &said);
        if !fits(&got, &said) {
            self.err(&expr.span, format!("{name} is {}, found {}", show(&said), show(&got)), self.turned(&got, &said));
        }
        said.with_marks([&got.marks])
    }

    /// What a `var` that starts from a value holds, or what a `fold` that does carries, of the kind it says when it says
    /// one, as far as it is known.
    pub(super) fn starts(&mut self, name: &str, init: &'a Expr, start: Ty, said: Option<Ty>) -> Ty {
        let known = self.lines.vars.get(name).map(|(ty, _)| ty.clone());
        if self.lines.are_settling() {
            let ty = match (&said, known) {
                (Some(said), _) => said.clone(),
                (None, Some(known)) => {
                    let start = self.settle(init, start.clone(), &known);
                    refine(&known, &start).unwrap_or(known)
                }
                (None, None) => start.clone(),
            };
            let ty = ty.with_marks([&self.lines.through.starts(name, &start.marks)]);
            self.lines.vars.insert(name.to_string(), (ty.clone(), said.is_some()));
            return ty;
        }
        // Lines with a `var` were read for all it holds; none around it means that it is what the program says.
        let holds = known.or(said.clone()).unwrap_or_else(|| start.clone());
        let got = self.settle(init, start, &holds);
        if !fits(&got, &holds) {
            let message = if said.is_some() {
                format!("{name} is {}, found {}", show(&holds), show(&got))
            } else {
                format!("{name} starts as {} and goes on with {}", show(&got), show(&holds))
            };
            self.err(&init.span, message, self.turned(&got, &holds));
            // What it holds is then for its line to say, and no other line is a mistake by it.
            return said.unwrap_or_else(Ty::any);
        }
        holds
    }

    /// A value put in a `var`, or what a `fold` goes on with.
    pub(super) fn put(&mut self, name: &str, got: &Ty) {
        if !self.lines.are_settling() {
            return;
        }
        let Lines { vars, through, more, .. } = &mut self.lines;
        let Some((ty, said)) = vars.get_mut(name) else { return };
        through.put(name, &got.marks, |from| from);
        if !*said && let Some(now) = more_known(ty, got) {
            ty.kind = now.kind;
            *more = true;
        }
    }

    /// `return value`, which ends the pure, the function, or the effect it is in, or the `return` alone of an effect that
    /// gives nothing.
    pub(super) fn returned(&mut self, value: Option<&'a Expr>, at: &Span, scope: &mut Scope) {
        if self.gives.is_none() {
            let message = "a return ends the pure, the function, or the effect it is in, and there is none here";
            self.err(at, message, Some("the last line of each branch is its value".into()));
        }
        if let Some(value) = value {
            return self.gives_back(value, scope);
        }
        if let Some(Gives { name, kind: Wanted::Said(want), .. }) = &self.gives {
            let help = if matches!(want.kind, TyKind::Result(..)) {
                "say it on the line of the return: return err(...)"
            } else {
                "say it on the line of the return"
            };
            self.err(at, format!("{name} returns {}, and this return gives no result", show(want)), Some(help.into()));
        }
    }

    /// The value of a `return`, or of the last line of an effect. An effect that gives one says so where it is declared.
    pub(super) fn gives_back(&mut self, value: &'a Expr, scope: &mut Scope) {
        let want = match &self.gives {
            Some(Gives { name, kind: Wanted::Said(want), .. }) => Some((name.clone(), want.clone())),
            _ => None,
        };
        if let Some((_, want)) = &want {
            self.ask(value, want);
        }
        let mut got = self.expr(value, scope);
        if let Some((name, want)) = want {
            got = self.given(&name, value, got, &want);
        }
        let Some(Gives { kind, found, .. }) = &mut self.gives else { return };
        // `ok(id)` says what it holds when it was done, and another way what it holds when it was not.
        *found = Some(match found.take() {
            Some((first, before)) => (first, refine(&before, &got).unwrap_or(before)),
            None => (value, got.clone()),
        });
        if let Wanted::Open { returns, .. } = kind {
            returns.push((value, got));
        }
    }

    /// Where a value of a kind that is not the one asked for is wrong, and what it is there: of lines, at the end of the
    /// way through them that gives it.
    pub(super) fn wrong_end<'e, 't>(
        &'t self,
        value: &'e Expr,
        got: &'t Ty,
        right: impl Fn(&Ty) -> bool,
    ) -> (&'e Expr, &'t Ty) {
        let ends = if let ExprKind::Block(lines) = &value.kind { values_of(lines) } else { Vec::new() };
        let ends = ends.into_iter().map(|end| (end, &self.types[&end.id]));
        ends.into_iter().find(|(_, of)| !right(of)).unwrap_or((value, got))
    }

    /// What a pure, or a function, gives, held to the kind it is to give.
    pub(super) fn given(&mut self, name: &str, value: &'a Expr, got: Ty, want: &Ty) -> Ty {
        let got = self.settle(value, got, want);
        if !fits(&got, want) {
            let (at, got) = self.wrong_end(value, &got, |of| fits(of, want));
            let message = format!("{name} returns {}, found {}", show(want), show(got));
            let help = if want.kind == TyKind::Bool { self.asked_as(at, got) } else { self.turned(got, want) };
            self.err(&at.span, message, help);
        }
        got
    }

    /// What the place an expression is in asks it to be, kept for the functions written there, which are read with it:
    /// what each is given is of the kinds the place gives it.
    pub(super) fn ask(&mut self, e: &'a Expr, want: &Ty) {
        if !matches!(want.kind, TyKind::Func(..) | TyKind::Any) {
            return;
        }
        match &e.kind {
            ExprKind::Lambda(_) => {
                self.asked.insert(e.id, want.clone());
            }
            ExprKind::If { then, els, .. } => {
                self.ask(then, want);
                self.ask(els, want);
            }
            ExprKind::Match(one) => self.ask(&one.body, want),
            ExprKind::Block(lines) => values_of(lines).into_iter().for_each(|value| self.ask(value, want)),
            _ => {}
        }
    }

    /// A function written where it is used: `|line| line.price * line.count`.
    pub(super) fn function(&mut self, e: &'a Expr, it: &'a Lambda, scope: &Scope) -> Ty {
        let asked = self.asked.get(&e.id).cloned();
        // A place that is itself a mistake asks for any function, and what is wrong is said there.
        let mut any = matches!(asked, Some(Ty { kind: TyKind::Any, .. }));
        // One said not to be what the place asks for is no second mistake there.
        let mut told = false;
        let (mut takes, mut gives) = match asked {
            Some(Ty { kind: TyKind::Func(takes, gives), .. }) => (takes, Some(*gives)),
            _ => (Vec::new(), None),
        };
        if gives.is_some() && takes.len() != it.params.len() {
            let kinds = Ty::func(std::mem::take(&mut takes), gives.take().expect("what it gives"));
            let message = format!("{} is asked for here, and this function takes {}", show(&kinds), it.params.len());
            self.err(&e.span, message, None);
            (any, told) = (true, true);
        }
        let mut inner = scope.inner();
        let mut kinds = Vec::with_capacity(it.params.len());
        for (at, param) in it.params.iter().enumerate() {
            let place = takes.get(at).filter(|place| !is_unsaid(place));
            let kind = match (&param.ty, place) {
                (Some(ty), place) => {
                    let said = self.taken(ty);
                    // Rows of a view given to one of the record: it is read with them.
                    let said = place.and_then(|place| self.standing_in(place, &said)).unwrap_or(said);
                    if let Some(place) = place.filter(|place| !fits(place, &said)) {
                        let message = format!("{} is {} here, and it says {}", param.name, show(place), show(&said));
                        self.err(&ty.span, message, None);
                        told = true;
                    }
                    said.with_marks(place.map(|place| &place.marks))
                }
                (None, Some(place)) => place.clone(),
                (None, None) => {
                    if !any {
                        let message = format!("nothing here says the kind of {}", param.name);
                        self.err(&param.span, message, Some(format!("say it: |{}: Int| ...", param.name)));
                    }
                    Ty::any()
                }
            };
            inner.set(param.name.clone(), self.shaped(param.shape.as_deref(), kind.clone()));
            kinds.push(kind);
        }
        let want = gives.filter(|gives| !gives.is_any());
        let kind = match &want {
            Some(want) => Wanted::Said(want.clone()),
            None => Wanted::Open { returns: Vec::new(), tried: Ty::any() },
        };
        let name = "the function";
        let outer = self.gives.replace(Gives { name: name.into(), kind, effect: false, found: None });
        // Nothing else asks for what it gives when nothing says it.
        if let Some(want) = &want {
            self.ask(&it.body, want);
        }
        let got = self.expr(&it.body, &mut inner);
        let gives = std::mem::replace(&mut self.gives, outer).expect("the function's");
        let gives = match gives.kind {
            Wanted::Open { returns, tried } => {
                let (mut values, mut found): (Vec<&Expr>, Vec<Ty>) = returns.into_iter().unzip();
                // Lines that end with no value give what they return.
                if !matches!(&it.body.kind, ExprKind::Block(lines) if values_of(lines).is_empty()) {
                    values.push(&it.body);
                    found.push(got);
                }
                let all = self.united(&values, found, "the function returns");
                if let Some(want) = join(&tried, &all) {
                    for value in values {
                        let got = self.types[&value.id].clone();
                        self.given(name, value, got, &want);
                    }
                    want
                } else {
                    let message = format!("? ends the function with {}, and it returns {}", show(&tried), show(&all));
                    self.err(&it.body.span, message, None);
                    all
                }
            }
            Wanted::Said(_) | Wanted::Nothing => {
                let want = want.expect("what it is to give");
                let got = self.given(name, &it.body, got, &want);
                told |= !fits(&got, &want);
                refine(&want, &got).unwrap_or(want)
            }
        };
        if told { Ty::any() } else { Ty::func(kinds, gives) }
    }

    /// A call of a function a local holds, `keep(item)`.
    pub(super) fn apply(&mut self, e: &'a Expr, of: &'a Expr, args: &'a [Expr], scope: &mut Scope) -> Ty {
        let t = self.expr(of, scope);
        let (takes, gives) = match t.kind {
            TyKind::Func(takes, gives) if takes.len() == args.len() => (takes, *gives),
            _ => {
                for arg in args {
                    self.ask(arg, &Ty::any());
                    self.expr(arg, scope);
                }
                let shown = show_written(of);
                if let TyKind::Func(takes, gives) = t.kind {
                    let word = if takes.len() == 1 { "argument" } else { "arguments" };
                    self.err(&e.span, format!("{shown} takes {} {word}, found {}", takes.len(), args.len()), None);
                    return *gives;
                }
                if !t.is_any() {
                    self.err(&e.span, format!("{shown} is {}, and only a function is called", show(&t)), None);
                }
                return Ty::any();
            }
        };
        for (arg, want) in args.iter().zip(&takes) {
            self.ask(arg, want);
            let got = self.expr(arg, scope);
            let got = self.settle(arg, got, want);
            if !fits(&got, want) {
                let message = format!("{} takes {}, found {}", show_written(of), show(want), show(&got));
                self.err(&arg.span, message, self.turned(&got, want));
            }
        }
        gives
    }
}
