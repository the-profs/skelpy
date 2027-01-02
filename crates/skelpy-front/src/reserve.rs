//! What a screen gives the engine, the evaluator a page keeps as a reserve (docs/design/compiled.md, "The engine as a
//! reserve"): each expression its own code does not compute, and each that may stop as it runs, in the order the
//! screen asks them (`Compiler::asked_by_screen`), with the pures they reach. It is written beside the module of the
//! screen, in one of its own, which a page fetches with the engine the first time it asks one and not before.

use crate::screen::Left;
use skelpy_core::check::effects::pures_reached;
use skelpy_core::check::program::Program;
use skelpy_core::check::walk::{free_names, walk_expr, walk_expr_mut};
use skelpy_core::eval::code::Kinds;
use skelpy_core::syntax::ast::{Expr, ExprKind};
use skelpy_core::value::{base64, codec};
use skelpy_engine::data::{self, As, Asked, Given, Pure};
use std::collections::BTreeSet;

/// What a screen asks of the engine, as it is compiled.
#[derive(Default)]
pub(crate) struct Reserve {
    exprs: Vec<Asked>,
    // Whether one of them is asked as soon as the screen is drawn.
    at_once: bool,
    /// Those the page does not work out at all, each with why.
    pub(crate) left: Vec<Left>,
}

/// What a screen gives the engine, as its reserve says it.
pub(crate) struct Written {
    /// The bytes of it, as a text.
    pub(crate) text: String,
    /// Whether the screen asks the engine as soon as it is drawn, whatever it shows: a part of the screen itself, and
    /// not of a row or of what a condition draws, is an expression that is not compiled at all.
    pub(crate) at_once: bool,
    /// The expressions that are not compiled, each with why: for one that is, the engine is asked only if it stops.
    pub(crate) left: Vec<Left>,
}

impl Reserve {
    /// An expression the engine is asked, with the names bound around it that it is given the values of, and whether
    /// it is asked as soon as the screen is drawn: its place.
    pub(crate) fn ask(&mut self, asked: As, params: &[&str], body: &Expr, at_once: bool) -> usize {
        self.at_once |= at_once;
        // What is read in many places is worked out once by the names of the window it reads (`check::once`). One that
        // reads a name bound around it, as a prop given of a row does, is another for each row, and has no number.
        let mut body = body.clone();
        walk_expr_mut(&mut body, &mut |inside| {
            let around = |name: &String| params.contains(&name.as_str());
            if inside.once.is_some() && free_names(inside, &BTreeSet::new()).iter().any(around) {
                inside.once = None;
            }
        });
        let params = params.iter().map(ToString::to_string).collect();
        self.exprs.push(Asked { asked, params, body });
        self.exprs.len() - 1
    }

    /// What the engine is given: none for a screen that asks it nothing.
    pub(crate) fn written(mut self, prog: &Program) -> Option<Written> {
        if self.exprs.is_empty() {
            return None;
        }
        // What a value starts as is written again where a form puts it back: each thing is said once.
        self.left.sort_by(|a, b| (a.line, &a.what).cmp(&(b.line, &b.what)));
        self.left.dedup();
        let pures: Vec<Pure> = pures_reached(prog, self.exprs.iter().map(|asked| &asked.body))
            .into_iter()
            .filter_map(|name| {
                let pure = prog.pure(&name)?;
                let params = pure.params.iter().map(|param| param.name.clone()).collect();
                Some(Pure { name, params, body: pure.body.clone() })
            })
            .collect();
        let kinds = Kinds::of(prog, pures.iter().map(|pure| &pure.body).chain(self.exprs.iter().map(|one| &one.body)));
        let given = Given { pures, exprs: self.exprs, kinds };
        let bytes = codec::encode(&data::write(&given)).expect("a screen is shorter than a value may be");
        Some(Written { text: base64(&bytes), at_once: self.at_once, left: self.left })
    }
}

/// Whether the engine answers an expression as a page asks it: it does unless the expression, or a pure it reaches,
/// asks what only a page not compiled yet knows.
pub(crate) fn takes(prog: &Program, e: &Expr) -> bool {
    let known = |e: &Expr| {
        let mut known = true;
        walk_expr(e, &mut |inside| {
            known &= match &inside.kind {
                ExprKind::Offline | ExprKind::Forgotten(_) | ExprKind::Phrase { .. } => false,
                ExprKind::Rows { by, .. } => by.is_empty(),
                _ => true,
            };
        });
        known
    };
    known(e) && pures_reached(prog, [e]).iter().filter_map(|name| prog.pure(name)).all(|pure| known(&pure.body))
}
