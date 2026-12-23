//! What `declassify` publishes (docs/design/personal.md, "What declassify lets out").

use super::library::is_asked;
use super::personal::personal_access;
use super::program::Program;
use super::types::{Ty, TyKind};
use super::walk::{children, each_stmt, free_names, mentions_field, walk_expr, walk_stmts};
use crate::errors::{CompileError, Result, fail, fail_help};
use crate::syntax::ast::{self, Aggregate, Expr, ExprKind, StmtKind};
use crate::syntax::show::show_expr;
use std::collections::{BTreeSet, HashMap};

/// Checks what each `declassify` publishes: a `sum`, a `count`, or a `mean` over a collection the effect locks. The
/// language adds it up, so each row adds to it alone, and what each adds is worked out from the row and the state, so
/// no caller picks one row's value out of the rest.
///
/// # Errors
///
/// The first that publishes anything else, or singles a person out.
pub(super) fn check_declassify(prog: &Program, effect: &ast::Effect, published: &mut HashMap<u32, Expr>) -> Result<()> {
    let mut sums: HashMap<String, &Expr> = HashMap::new();
    each_stmt(&effect.body, &mut |stmt| {
        if let StmtKind::Let { name, expr } = &stmt.kind
            && matches!(expr.kind, ExprKind::Map { agg: Some(_), .. })
        {
            sums.insert(name.clone(), expr);
        }
    });
    // Fewer rows than three can be read back to one of them, whatever the program says; and a number past the most is
    // never reached, so the total would never be let out. Each such number is said, at the number.
    let (least, most) = (crate::bounds::DECLASSIFY_ROWS_LEAST, crate::bounds::DECLASSIFY_ROWS_MOST);
    let mut wrong: Vec<CompileError> = effect
        .declassify_rows
        .iter()
        .filter(|(_, rows)| !(least..=most).contains(&rows.value))
        .map(|(_, rows)| {
            let nearest = rows.value.clamp(least, most);
            super::compile::bound_error(
                rows,
                if rows.value < least {
                    format!("a declassify counts {least} rows at least, as fewer can be read back to one of them")
                } else {
                    format!(
                        "a declassify counts {least} rows at least and {most} at most, as a total of more is never let out"
                    )
                },
                format!("declassify(..., {nearest})"),
                &nearest.to_string(),
            )
        })
        .collect();
    match wrong.len() {
        0 => {}
        1 => return Err(wrong.remove(0)),
        _ => return Err(CompileError::many(wrong)),
    }
    let mut found = Ok(());
    walk_stmts(&effect.body, &mut |expr| {
        let ExprKind::Declassify { expr: inner, .. } = &expr.kind else { return };
        if found.is_err() {
            return;
        }
        let candidate = match &inner.kind {
            ExprKind::Map { agg: Some(_), .. } => Some(inner.as_ref()),
            ExprKind::Name(n) => sums.get(n).copied(),
            _ => None,
        };
        // A first or a last is one row, one person's, and not something of many.
        let total = candidate.filter(|total| {
            matches!(total.kind, ExprKind::Map { agg: Some(Aggregate::Sum | Aggregate::Count | Aggregate::Mean), .. })
        });
        let Some(total) = total else {
            found = fail_help(
                &expr.span,
                "declassify publishes a sum, a count, or a mean",
                "declassify(sum(customers, 0 eur) { c in c.spent })",
            );
            return;
        };
        let ExprKind::Map { list, item, body, where_, .. } = &total.kind else { unreachable!() };
        let locked = matches!(&list.kind, ExprKind::Name(n) if effect.locks.contains(n));
        if !locked {
            let rows = if let ExprKind::Name(n) = &list.kind { n.as_str() } else { "rows" };
            found = fail_help(
                &expr.span,
                "declassify adds up a collection that the effect locks",
                format!("effect {}() locks {rows}", effect.name),
            );
            return;
        }
        if !mentions_personal_field(body, prog)
            && !where_.as_deref().is_some_and(|where_| mentions_personal_field(where_, prog))
        {
            found = fail(&expr.span, "declassify needs a personal aggregate");
            return;
        }
        for part in std::iter::once(body.as_ref()).chain(where_.as_deref()) {
            found = std::mem::replace(&mut found, Ok(())).and_then(|()| of_many(prog, item, part));
        }
        if found.is_err() {
            return;
        }
        // The runtime is given the aggregate itself, so what it counts is what this line publishes.
        published.insert(expr.id, total.clone());
    });
    found
}

fn mentions_personal_field(expr: &Expr, prog: &Program) -> bool {
    mentions_field(
        expr,
        &|field| matches!(&field.kind, ExprKind::Field { name, rec, .. } if personal_access(prog, rec.as_deref(), name)),
    )
}

// What each row adds to a total that is published reads the row and the state, and nothing the call brings: a parameter
// says which row to add and which to leave out, and so does a test of an `Id`, which is one row's.
fn of_many(prog: &Program, item: &str, part: &Expr) -> Result<()> {
    let brought = free_names(part, &BTreeSet::from([item.to_string()]))
        .into_iter()
        .find(|name| !prog.shared.contains(name) && !prog.tags.contains(name) && !is_asked(name) && name != "now");
    if let Some(name) = brought {
        return fail_help(
            &part.span,
            format!("declassify reads {name}, which the call brings, and could single one person out of the total"),
            "read the fields of the row and the state, and publish one total for everyone",
        );
    }
    tests_no_one(prog, part, &mut BTreeSet::new())
}

fn tests_no_one(prog: &Program, part: &Expr, read: &mut BTreeSet<String>) -> Result<()> {
    let is_id = |e: &Expr| {
        fn holds_id(ty: &Ty) -> bool {
            ty.kind == TyKind::Id || ty.holds().into_iter().any(holds_id)
        }
        prog.types.get(&e.id).is_some_and(holds_id)
    };
    let mut found = Ok(());
    let mut called = Vec::new();
    walk_expr(part, &mut |e| {
        let tested = match &e.kind {
            ExprKind::Binop { op, .. } if !matches!(op.as_str(), "and" | "or") => {
                children(e).into_iter().find(|side| is_id(side))
            }
            ExprKind::Method { args, .. } => args.iter().find(|arg| is_id(arg)),
            ExprKind::Related { who, .. } => Some(&**who),
            ExprKind::Call { name, .. } if prog.pures.contains(name) => {
                called.push(name.clone());
                None
            }
            _ => None,
        };
        if let Some(tested) = tested
            && found.is_ok()
        {
            found = fail_help(
                &e.span,
                format!("declassify tests {}, an Id, which singles one person out of the total", show_expr(tested)),
                "tell the rows apart by what many of them share, such as where c.city == home",
            );
        }
    });
    found?;
    for name in called {
        if read.insert(name.clone())
            && let Some(pure) = prog.pure(&name)
        {
            tests_no_one(prog, &pure.body, read)?;
        }
    }
    Ok(())
}
