//! What a pure reads: every shared name it reads, itself or through the pures it calls, which an effect that calls it
//! reads too, and whether it reads what only the server holds.

use super::expr::reject_id_new;
use super::program::Program;
use super::walk::{idents, walk_expr};
use crate::errors::{CompileError, Found, Result};
use crate::syntax::ast::{ExprKind, ItemKind, Pure, StmtKind};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Checks each pure, and says which read what only the server holds: a field of a record that a view of it does not
/// show, themselves or through a pure they call.
///
/// # Errors
///
/// `Id.new` in one, or a presence it reads.
pub fn check_pures(prog: &mut Program) -> Result<()> {
    let presences: HashSet<&str> = (prog.items.iter())
        .filter_map(|item| if let ItemKind::Screen(screen) = &item.kind { Some(&screen.presence) } else { None })
        .flatten()
        .filter_map(|stmt| if let StmtKind::Presence { name, .. } = &stmt.kind { Some(name.as_str()) } else { None })
        .collect();
    let mut hidden: HashSet<&str> = HashSet::new();
    for view in prog.views.keys() {
        let view = prog.view(view).expect("a view");
        let Some(record) = prog.record(&view.of) else { continue };
        let unshown = record.fields.iter().filter(|field| !view.fields.contains(&field.name));
        hidden.extend(unshown.map(|field| field.name.as_str()));
    }
    let mut found = Found::default();
    let mut server: HashSet<String> = HashSet::new();
    for name in called_first(prog) {
        let pure = prog.pure(name).expect("a pure");
        let mut whole = Ok(());
        let mut reads = calls(prog, pure).any(|called| server.contains(called));
        walk_expr(&pure.body, &mut |e| {
            if whole.is_ok() {
                whole = reject_id_new(e);
            }
            reads |= matches!(&e.kind, ExprKind::Field { name, .. } if hidden.contains(name.as_str()));
        });
        if reads {
            server.insert(name.to_string());
        }
        if whole.is_ok() && idents(&pure.body).iter().any(|ident| presences.contains(ident.as_str())) {
            let at = &prog.items[*prog.pures.get(name).expect("a pure")].span;
            whole = Err(CompileError::new(at.clone(), "a pure cannot read presence"));
        }
        found.attempt(whole);
    }
    prog.server_pures = server;
    found.settle()
}

/// Every shared name a pure reads, itself or through the pures it calls: an effect that calls the pure reads them too, so
/// it has to lock them like any other read. What each reads is worked out once, for all of them.
///
/// # Panics
///
/// When the program has no pure of this name.
#[must_use]
pub fn pure_reads<'p>(prog: &'p Program, name: &str) -> &'p BTreeSet<String> {
    let all = prog.pure_reads.get_or_init(|| {
        let mut all: HashMap<String, BTreeSet<String>> = HashMap::with_capacity(prog.pures.len());
        for name in called_first(prog) {
            let pure = prog.pure(name).expect("a pure");
            let mut reads = idents(&pure.body);
            reads.retain(|ident| prog.shared.contains(ident));
            for called in calls(prog, pure) {
                reads.extend(all.get(called).into_iter().flatten().cloned());
            }
            all.insert(name.to_string(), reads);
        }
        all
    });
    all.get(name).expect("a pure")
}

// The pures a pure calls, each once.
fn calls<'p>(prog: &'p Program, pure: &'p Pure) -> impl Iterator<Item = &'p str> {
    let mut made: BTreeSet<&str> = BTreeSet::new();
    walk_expr(&pure.body, &mut |e| {
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            made.insert(name);
        }
    });
    made.into_iter()
}

// The pures of the program, each after the ones it calls. One that calls itself is refused elsewhere, and is where it is
// first met here.
fn called_first(prog: &Program) -> Vec<&str> {
    let mut order = Vec::with_capacity(prog.pures.len());
    let mut met: HashSet<&str> = HashSet::with_capacity(prog.pures.len());
    for name in prog.pures.keys() {
        if !met.insert(name) {
            continue;
        }
        // The pures being walked, each with what is left of its calls: a chain of them is as long as a program makes it.
        let walk = |name| (name, calls(prog, prog.pure(name).expect("a pure")));
        let mut path = vec![walk(name)];
        while let Some((name, left)) = path.last_mut() {
            if let Some(called) = left.find(|called| met.insert(called)) {
                path.push(walk(called));
            } else {
                order.push(*name);
                path.pop();
            }
        }
    }
    order
}
