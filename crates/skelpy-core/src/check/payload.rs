//! What a message carries to another effect, and the crossings: a message taken once by its key, with what runs if
//! the other side refuses it.

use super::program::Program;
use super::walk::{any_stmt, children, conjuncts, inner_blocks, stmt_exprs};
use crate::errors::{Result, fail, fail_help};
use crate::syntax::ast::{self, Expr, ExprKind, Stmt, StmtKind};
use crate::syntax::show::is_held;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
enum Carried {
    Row,
    Record,
    // A row a condition found, `rows[id] is some(row)`: whole it needs a message, and a field of it is a value.
    Found,
}

fn is_collection(prog: &Program, name: &str) -> bool {
    prog.shared_of(name).is_some_and(|shared| matches!(shared.init.kind, ExprKind::List(_)))
}

/// A message sent with a key carries no row and no record, which a message of the program says what of it leaves.
///
/// # Errors
///
/// The first argument of such a message that carries one.
pub fn check_payload(effect: &ast::Effect, prog: &Program) -> Result<()> {
    fn walk(stmts: &[Stmt], bound: &mut HashMap<String, Carried>, prog: &Program) -> Result<()> {
        for stmt in stmts {
            if let StmtKind::Let { name, expr } = &stmt.kind
                && let Some(kind) = payload_kind(expr, prog, bound)
                // What a `match` reads is a row only when it is one whole.
                && (!is_held(name) || whole_row(expr, prog, bound))
            {
                bound.insert(name.clone(), kind);
            }
            if let StmtKind::After(after) = &stmt.kind
                && after.key.is_some()
            {
                let then = after.then.iter().chain(&after.compensate).flat_map(|call| &call.args);
                for arg in after.args.iter().chain(then) {
                    reject_payload(arg, bound, prog)?;
                }
            }
            // Each branch of an `if` binds its own names; the other blocks bind the body's.
            let branches = matches!(stmt.kind, StmtKind::If { .. });
            for block in inner_blocks(stmt) {
                if branches {
                    let mut bound = bound.clone();
                    for part in stmt_exprs(stmt).into_iter().flat_map(conjuncts) {
                        if let ExprKind::Is { a, pattern } = &part.kind
                            && let Some(name) = pattern.named()
                            && whole_row(a, prog, &bound)
                        {
                            bound.insert(name.clone(), Carried::Found);
                        }
                    }
                    walk(block, &mut bound, prog)?;
                } else {
                    walk(block, bound, prog)?;
                }
            }
        }
        Ok(())
    }
    walk(&effect.body, &mut HashMap::new(), prog)
}

// Whether an expression is a row of a collection that may be missing, and not a part of one: `rows[id]`, or what a
// `match` reads of it.
fn whole_row(expr: &Expr, prog: &Program, bound: &HashMap<String, Carried>) -> bool {
    match &expr.kind {
        ExprKind::Index { a, .. } => matches!(&a.kind, ExprKind::Name(n) if is_collection(prog, n)),
        ExprKind::Name(n) => is_held(n) && bound.contains_key(n),
        _ => false,
    }
}

fn payload_kind(expr: &Expr, prog: &Program, bound: &HashMap<String, Carried>) -> Option<Carried> {
    match &expr.kind {
        ExprKind::Record { .. } => Some(Carried::Record),
        ExprKind::Field { a, .. } if carries_row(a, prog, bound) => Some(Carried::Row),
        ExprKind::Index { a, .. } if matches!(&a.kind, ExprKind::Name(n) if is_collection(prog, n)) => {
            Some(Carried::Row)
        }
        ExprKind::Name(n) => bound.get(n).copied(),
        _ => None,
    }
}

fn carries_row(expr: &Expr, prog: &Program, bound: &HashMap<String, Carried>) -> bool {
    match &expr.kind {
        ExprKind::Call { name, .. } if prog.messages.contains(name) => false,
        ExprKind::Index { a, .. } if matches!(&a.kind, ExprKind::Name(n) if is_collection(prog, n)) => true,
        ExprKind::Field { a, .. } if matches!(&a.kind, ExprKind::Name(n) if matches!(bound.get(n), Some(Carried::Found))) => {
            false
        }
        ExprKind::Field { a, .. } => carries_row(a, prog, bound),
        ExprKind::Name(n) => bound.contains_key(n),
        _ => false,
    }
}

fn reject_payload(expr: &Expr, bound: &HashMap<String, Carried>, prog: &Program) -> Result<()> {
    if let ExprKind::Call { name, .. } = &expr.kind {
        if prog.messages.contains(name) {
            return Ok(());
        }
        if prog.views.contains(name) {
            return fail(&expr.span, format!("{name} is a view, not a message"));
        }
    }
    if matches!(expr.kind, ExprKind::Record { .. }) {
        return fail(&expr.span, "a record needs a message");
    }
    if carries_row(expr, prog, bound) {
        return fail(&expr.span, "a row needs a message");
    }
    // What holds others is refused for what it holds, and so is what a method puts in one, `rows.with(id, row)`.
    match &expr.kind {
        ExprKind::List(_) | ExprKind::Tuple(_) | ExprKind::Entries(_) => {
            for item in children(expr) {
                reject_payload(item, bound, prog)?;
            }
        }
        ExprKind::Method { args, .. } => {
            for arg in args {
                reject_payload(arg, bound, prog)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// A message taken once names a key, and one that may be refused names what runs then; a key names one intention.
///
/// # Errors
///
/// The first crossing that does not.
pub fn check_crossings(effect: &ast::Effect, prog: &Program) -> Result<()> {
    // The items of the `for`s a statement is in: a field of one, `line.id`, is a key, one for each item.
    fn walk(
        stmts: &[Stmt],
        effect: &ast::Effect,
        prog: &Program,
        seen: &mut HashSet<String>,
        items: &mut Vec<String>,
    ) -> Result<()> {
        for stmt in stmts {
            if let StmtKind::After(after) = &stmt.kind {
                let span = &stmt.span;
                if let Some(then) = &after.then
                    && after.exec.is_none()
                    && after.key.is_none()
                {
                    return fail_help(
                        span,
                        "then follows a message that is taken once, so the message names a key",
                        format!("after 0.ms {}(...) key k then {1}(...) else {1}_refused(...)", after.name, then.name),
                    );
                }
                if let Some(conn) = &after.exec
                    && after.key.is_none()
                {
                    return fail_help(
                        span,
                        format!("a write to {conn} names a key, so it is done once"),
                        format!("after 0.ms {}(\"...\", x) key x else failed(x)", after.name),
                    );
                }
                if after.key.is_some() || after.compensate.is_some() {
                    let Some(key) = &after.key else { return fail(span, "a crossing names a key") };
                    let Some(compensate) = &after.compensate else {
                        return fail(span, "a crossing names the effect that runs if the other rejects");
                    };
                    if !crossing_key(key, effect, items) {
                        return fail(
                            &key.span,
                            "a crossing key is a literal Text or Int, caller, a parameter of the kind Text, Int, or Id, a name bound by let x = Id.new(), or a field of the item of a for",
                        );
                    }
                    if after.exec.is_none() && !prog.effects.contains(&after.name) {
                        return fail(span, format!("unknown effect {}", after.name));
                    }
                    if let Some(then) = &after.then
                        && !prog.effects.contains(&then.name)
                    {
                        return fail(span, format!("unknown effect {}", then.name));
                    }
                    if !prog.effects.contains(&compensate.name) {
                        return fail(span, format!("unknown effect {}", compensate.name));
                    }
                    // The same key to two effects is two keys. To one effect twice it is a mistake.
                    if let Some(mark) = crossing_mark(key)
                        && !seen.insert(format!("{}|{mark}", after.name))
                    {
                        return fail(span, "a crossing key is used twice");
                    }
                }
            }
            let item = match &stmt.kind {
                StmtKind::For { item, .. } => Some(item.clone()),
                _ => None,
            };
            if let Some(item) = &item {
                items.push(item.clone());
            }
            // One branch of an `if` runs and not the other, so a key in both names one intention.
            if let StmtKind::If { then, els, .. } = &stmt.kind {
                let mut other = seen.clone();
                walk(then, effect, prog, seen, items)?;
                walk(els, effect, prog, &mut other, items)?;
                seen.extend(other);
                continue;
            }
            for block in inner_blocks(stmt) {
                walk(block, effect, prog, seen, items)?;
            }
            if item.is_some() {
                items.pop();
            }
        }
        Ok(())
    }
    walk(&effect.body, effect, prog, &mut HashSet::new(), &mut Vec::new())
}

// A key that is a fresh `Id` names one intention. It is chosen once in the commit and the message keeps it, so a
// delivery that is repeated carries the same key.
fn fresh_id(stmts: &[Stmt], name: &str) -> bool {
    any_stmt(stmts, &|stmt| match &stmt.kind {
        StmtKind::Let { name: bound, expr } => {
            bound == name
                && matches!(&expr.kind, ExprKind::Method { recv, name, args, .. } if name == "new" && args.is_empty() && matches!(&recv.kind, ExprKind::Name(n) if n == "Id"))
        }
        _ => false,
    })
}

fn crossing_key(expr: &Expr, effect: &ast::Effect, items: &[String]) -> bool {
    match &expr.kind {
        ExprKind::Text(_) | ExprKind::Int(_) => true,
        ExprKind::Field { a, .. } => matches!(&a.kind, ExprKind::Name(n) if items.contains(n)),
        ExprKind::Name(n) => {
            n == "caller"
                || fresh_id(&effect.body, n)
                || effect
                    .params
                    .iter()
                    .find(|param| param.name == *n)
                    .is_some_and(|param| matches!(param.ty.name.as_str(), "Text" | "Int" | "Id"))
        }
        _ => false,
    }
}

fn crossing_mark(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Text(s) => Some(format!("t:{s}")),
        ExprKind::Int(n) => Some(format!("i:{n}")),
        ExprKind::Name(n) => Some(format!("n:{n}")),
        _ => None,
    }
}
