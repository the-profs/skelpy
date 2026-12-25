//! What a message carries to another effect, and the crossings: a message taken once by its key, with what runs if
//! the other side refuses it.

use super::expr::{is_database, makes_id};
use super::program::Program;
use super::types::{Ty, TyKind};
use super::walk::{any_stmt, children, each_stmt, inner_blocks, values_of};
use crate::errors::{Result, fail, fail_help};
use crate::syntax::ast::{self, Expr, ExprKind, Stmt, StmtKind};
use crate::syntax::show::show_expr;
use crate::text::own_name;
use std::collections::HashSet;

/// A message sent with a key carries no row and no record, however the value it is given was made: a message of the
/// program says what of one leaves. Checked once the kinds are known.
///
/// # Errors
///
/// The first argument of such a message that carries one.
pub fn check_payload(prog: &Program, effect: &ast::Effect) -> Result<()> {
    let mut found = Ok(());
    each_stmt(&effect.body, &mut |stmt| {
        let StmtKind::After(after) = &stmt.kind else { return };
        if after.key.is_none() || found.is_err() {
            return;
        }
        let then = after.follows().flat_map(|call| &call.args);
        found = after.args.iter().chain(then).try_for_each(|arg| carries_none(prog, arg));
    });
    found
}

// The record of a row that a value of a kind has in it and that no message sends.
fn row_in(prog: &Program, ty: &Ty) -> Option<String> {
    match &ty.kind {
        TyKind::Rec(of) => Some(of.name.clone()).filter(|name| prog.records.contains(name)),
        TyKind::Tag(Some(of)) => {
            let held = prog.reached(prog.parts_of(&of.name)).into_iter().find(|name| prog.records.contains(name));
            held.map(str::to_string).or_else(|| of.args.iter().find_map(|of| row_in(prog, of)))
        }
        _ => ty.holds().into_iter().find_map(|of| row_in(prog, of)),
    }
}

// What an expression gives holds no record; what is said is the part of it that does.
fn carries_none(prog: &Program, e: &Expr) -> Result<()> {
    let Some(ty) = prog.types.get(&e.id) else { return Ok(()) };
    let Some(record) = row_in(prog, ty) else { return Ok(()) };
    let name = own_name(&record);
    let given = if matches!(e.kind, ExprKind::Name(_)) { show_expr(e) } else { "one".to_string() };
    let many = if matches!(ty.kind, TyKind::List(_)) {
        format!("map({given}) {{ row in {name}Sent(row) }}")
    } else {
        format!("{name}Sent({given})")
    };
    let help = format!("say what of it is sent, message {name}Sent({record}) {{ allow anyone  id }}, and send {many}");
    let parts: Vec<&Expr> = match &e.kind {
        ExprKind::Record { .. } => return fail_help(&e.span, "a record needs a message", help),
        ExprKind::Block(lines) => values_of(lines),
        ExprKind::If { then, els, .. } => vec![then, els],
        ExprKind::Match(one) => vec![&one.body],
        ExprKind::List(_)
        | ExprKind::Tuple(_)
        | ExprKind::Entries(_)
        | ExprKind::Some(_)
        | ExprKind::Ok(_)
        | ExprKind::Err(_)
        | ExprKind::Tag { .. } => children(e),
        _ => Vec::new(),
    };
    parts.into_iter().try_for_each(|part| carries_none(prog, part))?;
    fail_help(&e.span, "a row needs a message", help)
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
                // What is no database is told as that, with its kind.
                if let Some(conn) = &after.exec
                    && prog.secret(conn).is_some_and(|secret| is_database(secret.source))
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
                    if after.compensate.is_none() {
                        return fail_help(
                            span,
                            "a crossing names the effect that runs if the other rejects",
                            format!(
                                "else refused(...) runs when {} refuses it; else nothing, when that is all",
                                after.name
                            ),
                        );
                    }
                    if !crossing_key(key, effect, items) {
                        return fail(
                            &key.span,
                            "a crossing key is a literal Text or Int, caller, a parameter of the kind Text, Int, or Id, a name bound by let x = Id.new(), or a field of the item of a for",
                        );
                    }
                    if after.exec.is_none() && !prog.effects.contains(&after.name) {
                        return Err(prog.unknown("effect", &after.name, span, prog.effects.keys()));
                    }
                    if let Some(then) = &after.then
                        && !prog.effects.contains(&then.name)
                    {
                        return Err(prog.unknown("effect", &then.name, span, prog.effects.keys()));
                    }
                    if let Some(undo) = after.undo()
                        && !prog.effects.contains(&undo.name)
                    {
                        return Err(prog.unknown("effect", &undo.name, span, prog.effects.keys()));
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
        StmtKind::Let { name: bound, expr, .. } => bound == name && makes_id(expr),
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
