//! What a page works out once: the value of a `derived`, and what a component is given for a prop, are put where their
//! names are read (`expand`), so a list whose every row reads one would work it out for every row. Each has a number
//! instead, the same wherever it is read, by which a window keeps its value while what it was worked out from stays as
//! it was (`eval::once`).

use super::expand::Made;
use super::program::Program;
use super::types::TyKind;
use super::walk::{children, walk_ui, walk_ui_mut};
use crate::syntax::ast::{Expr, ExprKind, ItemKind, Ui};
use std::collections::{HashMap, HashSet};

/// A number for an expression that is put where a name of it is read, unless it has one, as a prop given a derived does,
/// or it takes no longer to work out than to look for: a name, a field, or an operator.
pub(super) fn number(e: &mut Expr, made: &Made) {
    if e.once.is_none() && calls(e) {
        e.once = Some(made.number());
    }
}

// Whether working an expression out calls something, or runs lines.
fn calls(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Method { .. } | ExprKind::Call { .. } | ExprKind::Preview { .. } | ExprKind::Block(_))
        || children(e).into_iter().any(calls)
}

/// The nodes of a component copied for one use of it: what it works out from what it is given is its own, so each number
/// is another there.
pub(super) fn number_again(ui: &mut [Ui], made: &Made) {
    let mut now: HashMap<u32, u32> = HashMap::new();
    walk_ui_mut(ui, &mut |e| {
        if let Some(once) = &mut e.once {
            *once = *now.entry(*once).or_insert_with(|| made.number());
        }
    });
}

/// What is of one kind where it is read here and of another there, as `[]` may be, is not one value, and has no number.
pub(super) fn settle(prog: &mut Program) {
    let mut kinds: HashMap<u32, Option<&TyKind>> = HashMap::new();
    let mut apart: HashSet<u32> = HashSet::new();
    for item in &prog.items {
        let ItemKind::Screen(screen) = &item.kind else { continue };
        walk_ui(&screen.ui, &mut |e| {
            if let Some(once) = e.once {
                let kind = prog.types.get(&e.id).map(|ty| &ty.kind);
                if *kinds.entry(once).or_insert(kind) != kind {
                    apart.insert(once);
                }
            }
        });
    }
    if apart.is_empty() {
        return;
    }
    for item in &mut prog.items {
        if let ItemKind::Screen(screen) = &mut item.kind {
            walk_ui_mut(&mut screen.ui, &mut |e| e.once = e.once.filter(|once| !apart.contains(once)));
        }
    }
}
