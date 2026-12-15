//! What a pure reads: its arguments alone, what a window may see, or what only the server holds; and every shared name
//! it reads through the pures it calls, which an effect that calls it reads too.

use super::expr::reject_id_new;
use super::program::{Program, PureKind};
use super::walk::{children, idents, walk_expr};
use crate::errors::{CompileError, Result};
use crate::syntax::ast::{ExprKind, ItemKind, StmtKind};
use std::collections::BTreeSet;

/// Checks a pure, and says what it reads.
///
/// # Errors
///
/// `Id.new` in it, or a presence it reads.
pub fn check_pure(prog: &mut Program, name: &str) -> Result<()> {
    let pure = prog.pure(name).expect("a pure");
    let mut found = Ok(());
    walk_expr(&pure.body, &mut |e| {
        if found.is_ok() {
            found = reject_id_new(e);
        }
    });
    found?;
    let names = idents(&pure.body);
    let reads_presence = prog.screens.values().any(|at| match &prog.items[*at].kind {
        ItemKind::Screen(screen) => {
            screen.presence.iter().any(|p| matches!(&p.kind, StmtKind::Presence { name, .. } if names.contains(name)))
        }
        _ => false,
    });
    if reads_presence {
        return Err(CompileError::new(
            prog.items[*prog.pures.get(name).expect("a pure")].span.clone(),
            "a pure cannot read presence",
        ));
    }
    let kind = classify(prog, name);
    prog.pure_kind.insert(name.to_string(), kind);
    Ok(())
}

/// A pure that calls one that reads what only the server holds reads it too.
pub fn propagate_server_pures(prog: &mut Program) {
    for _ in 0..prog.pures.len() {
        let names: Vec<String> = prog.pures.keys().map(str::to_string).collect();
        for name in names {
            if calls_server_pure(prog, &prog.pure(&name).expect("a pure").body) {
                prog.pure_kind.insert(name, PureKind::Server);
            }
        }
    }
}

fn calls_server_pure(prog: &Program, expr: &crate::syntax::ast::Expr) -> bool {
    let called = match &expr.kind {
        ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } => {
            prog.pure_kind.get(name) == Some(&PureKind::Server)
        }
        _ => false,
    };
    called || children(expr).into_iter().any(|child| calls_server_pure(prog, child))
}

fn classify(prog: &Program, name: &str) -> PureKind {
    let body = &prog.pure(name).expect("a pure").body;
    if reads_hidden(prog, body) {
        return PureKind::Server;
    }
    if idents(body).iter().any(|ident| prog.shared.contains(ident)) {
        return PureKind::View;
    }
    PureKind::Closed
}

// Whether it reads a field of a record that a view of it does not show.
fn reads_hidden(prog: &Program, expr: &crate::syntax::ast::Expr) -> bool {
    let mut hidden = BTreeSet::new();
    for view in prog.views.keys() {
        let view = prog.view(view).expect("a view");
        let Some(record) = prog.record(&view.of) else { continue };
        for field in &record.fields {
            if !view.fields.contains(&field.name) {
                hidden.insert(field.name.clone());
            }
        }
    }
    let mut bad = false;
    walk_expr(expr, &mut |e| {
        if let ExprKind::Field { name, .. } = &e.kind
            && hidden.contains(name)
        {
            bad = true;
        }
    });
    bad
}

/// A pure that depends on its arguments alone, and calls no pure that does not. An effect may call one, because it
/// reads nothing that the effect has to lock.
#[must_use]
pub fn pure_is_closed(prog: &Program, name: &str, seen: &mut BTreeSet<String>) -> bool {
    let Some(pure) = prog.pure(name) else { return false };
    if seen.contains(name) {
        return true;
    }
    if prog.pure_kind.get(name) != Some(&PureKind::Closed) {
        return false;
    }
    seen.insert(name.to_string());
    let mut closed = true;
    walk_expr(&pure.body, &mut |e| {
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
            && !pure_is_closed(prog, name, seen)
        {
            closed = false;
        }
    });
    closed
}

/// Every shared name a pure reads, through the pures it calls: an effect that calls the pure reads them too, so it
/// has to lock them like any other read.
#[must_use]
pub fn pure_reads(prog: &Program, name: &str, seen: &mut BTreeSet<String>) -> BTreeSet<String> {
    let mut reads = BTreeSet::new();
    let Some(pure) = prog.pure(name) else { return reads };
    if !seen.insert(name.to_string()) {
        return reads;
    }
    for ident in idents(&pure.body) {
        if prog.shared.contains(&ident) {
            reads.insert(ident);
        }
    }
    walk_expr(&pure.body, &mut |e| {
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            reads.extend(pure_reads(prog, name, seen));
        }
    });
    reads
}
