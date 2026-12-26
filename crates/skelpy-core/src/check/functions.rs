//! Where a function may be. It is written where it is used, `|line| line.open`, or it is a pure of the program by its
//! name; it is given to a pure, given back by one, called, and named by a `let` or a `var`. It is no value of the
//! program besides: none is kept, sent, shown, compared, or put in a list, so what is stored and what a window is sent is
//! always data. And it does what a pure does, and nothing else: it works out what it gives from what it is given.

use super::expand::Made;
use super::expr::makes_id;
use super::program::Program;
use super::types::TyKind;
use super::walk::{
    children, each_ui_mut, inner_blocks, item_exprs, stmt_exprs, ui_exprs_mut, walk_expr_mut, walk_item_mut,
};
use crate::errors::{Found, Result, fail_help};
use crate::syntax::ast::{Expr, ExprKind, ItemKind, LambdaParam, Param, SType, Stmt, StmtKind, TriedWith};
use std::collections::HashMap;

/// Each pure read as a value, `rows.filter(is_open)`, which the linker wrote as a function that is given nothing: it is
/// given what the pure is, and gives it to the pure.
pub(super) fn settle_functions(prog: &mut Program, made: &Made) {
    let pures: HashMap<String, Vec<Param>> =
        prog.pures.keys().map(|name| (name.to_string(), prog.pure(name).expect("a pure").params.clone())).collect();
    let mut settle = |e: &mut Expr| {
        let ExprKind::Lambda(it) = &mut e.kind else { return };
        let ExprKind::Call { name, args, .. } = &mut it.body.kind else { return };
        if !it.params.is_empty() {
            return;
        }
        for param in &pures[name] {
            let name = made.fresh(&param.name);
            // What is wrong of it is said where it is given, and so is the kind of one that the pure takes the kind of.
            let ty = (!param.ty.is_open()).then(|| SType { span: e.span.clone(), ..param.ty.clone() });
            args.push(Expr::new(e.span.clone(), ExprKind::Name(name.clone())));
            it.params.push(LambdaParam { name, shape: None, ty, span: e.span.clone() });
        }
    };
    for item in &mut prog.items {
        walk_item_mut(item, &mut settle);
        if let ItemKind::Component(component) = &mut item.kind {
            each_ui_mut(&mut component.ui, &mut |node| {
                for e in ui_exprs_mut(node) {
                    walk_expr_mut(e, &mut settle);
                }
            });
        }
    }
}

/// Checks that each function is where one may be, once the kinds are known, and that it does only what a pure does.
///
/// # Errors
///
/// The first mistake of each declaration.
pub(super) fn check_functions(prog: &Program) -> Result<()> {
    let places = Places { prog, inside: false };
    let mut found = Found::default();
    for item in &prog.items {
        found.attempt(match &item.kind {
            ItemKind::Pure(pure) => places.value(&pure.body, true),
            ItemKind::Effect(effect) => places.lines(&effect.body, false, false),
            ItemKind::Test(test) => {
                let mut tried = test.with.iter().flat_map(TriedWith::exprs);
                tried.try_for_each(|e| places.value(e, false)).and(places.lines(&test.body, false, false))
            }
            kind => {
                let own: &[Stmt] = match kind {
                    ItemKind::Screen(screen) => &screen.own,
                    ItemKind::Component(component) => &component.own,
                    _ => &[],
                };
                // A derived value names a function, as a `let` does.
                let names = |e: &Expr| {
                    own.iter().any(|line| matches!(&line.kind, StmtKind::Derived { expr, .. } if expr.id == e.id))
                };
                let mut first = Ok(());
                item_exprs(item, &mut |e| {
                    if first.is_ok() {
                        first = places.value(e, names(e));
                    }
                });
                first
            }
        });
    }
    found.settle()
}

#[derive(Clone, Copy)]
struct Places<'p> {
    prog: &'p Program,
    // Whether what is read is what a function written in the program does.
    inside: bool,
}

impl Places<'_> {
    fn is(&self, e: &Expr, kind: impl Fn(&TyKind) -> bool) -> bool {
        self.prog.types.get(&e.id).is_some_and(|t| kind(&t.kind))
    }

    // An expression, and whether it may be a function where it is.
    fn value(&self, e: &Expr, may: bool) -> Result<()> {
        if !may && self.is(e, |kind| matches!(kind, TyKind::Func(..))) {
            return fail_help(
                &e.span,
                "a function is not a value to keep, to show, or to compare",
                "call it, name it with let, or give it to a pure or to a method that takes one, rows.filter(|row| row.open)",
            );
        }
        if self.inside {
            if makes_id(e) {
                return fail_help(
                    &e.span,
                    "a function makes no id",
                    "let id = Id.new() before it, on a line of the effect, and let it read the id",
                );
            }
            if self.is(e, |kind| *kind == TyKind::Secret) {
                return fail_help(
                    &e.span,
                    "a function reads no secret",
                    "it does what a pure does: ask before it, and let it read the answer",
                );
            }
            if matches!(e.kind, ExprKind::Declassify { .. }) {
                return fail_help(
                    &e.span,
                    "a function publishes nothing",
                    "let total = declassify(...) before it, and let it read the total",
                );
            }
        }
        match &e.kind {
            ExprKind::If { cond, then, els } => {
                self.value(cond, false)?;
                self.value(then, may)?;
                self.value(els, may)
            }
            ExprKind::Match(one) => {
                self.value(&one.of, false)?;
                self.value(&one.body, may)
            }
            ExprKind::Block(lines) => self.lines(lines, may, true),
            ExprKind::Lambda(it) => Places { inside: true, ..*self }.value(&it.body, true),
            ExprKind::Apply { of, args } => {
                self.value(of, true)?;
                args.iter().try_for_each(|arg| self.value(arg, true))
            }
            ExprKind::Call { name, args, in_, .. } if self.prog.pures.contains(name) => {
                in_.iter().try_for_each(|e| self.value(e, false))?;
                args.iter().try_for_each(|arg| self.value(arg, true))
            }
            ExprKind::Method { recv, args, .. } => {
                self.value(recv, false)?;
                let takes = self.is(recv, |kind| matches!(kind, TyKind::List(_) | TyKind::Map(..) | TyKind::Text));
                args.iter().try_for_each(|arg| match &arg.kind {
                    // One written where a list, a map, or a text takes it is called there and then, as the lines of a loop are run.
                    ExprKind::Lambda(it) if takes => self.value(&it.body, true),
                    _ => self.value(arg, takes),
                })
            }
            _ => children(e).into_iter().try_for_each(|child| self.value(child, false)),
        }
    }

    // Lines, whose last gives what they are and which set a `var` when they are of a value; what the lines of an effect
    // set is a window's, which keeps it.
    fn lines(&self, lines: &[Stmt], may: bool, value: bool) -> Result<()> {
        for (n, line) in lines.iter().enumerate() {
            let last = n + 1 == lines.len();
            let names = match &line.kind {
                StmtKind::Let { .. } | StmtKind::Var { .. } => true,
                StmtKind::Assign { .. } | StmtKind::Return(_) => value,
                StmtKind::Result(_) => may && last,
                _ => false,
            };
            stmt_exprs(line).into_iter().try_for_each(|e| self.value(e, names))?;
            let gives = may && last && matches!(line.kind, StmtKind::If { .. });
            inner_blocks(line).into_iter().try_for_each(|lines| self.lines(lines, gives, value))?;
        }
        Ok(())
    }
}
