//! The one place that knows where an expression holds others, where a statement and a node of a screen hold
//! expressions, and which hold blocks or nodes of their own: each walk of the checker reads the program through these.

use super::each::{Asked, asked, written};
use crate::errors::Span;
use crate::syntax::ast;
use crate::syntax::ast::{
    Action, After, As, Else, End, Expr, ExprKind, Item, ItemKind, Part, Pattern, Reply, Shape, Step, Stmt, StmtKind,
    TriedWith, Ui, UiKind, Wait,
};
use std::collections::BTreeSet;

/// The expressions an expression holds, in the order they are written.
#[must_use]
pub fn children(e: &Expr) -> Vec<&Expr> {
    let mut out: Vec<&Expr> = Vec::new();
    match &e.kind {
        ExprKind::Unop { a, .. }
        | ExprKind::Field { a, .. }
        | ExprKind::Is { a, .. }
        | ExprKind::Currency { a, .. }
        | ExprKind::Declassify { expr: a, .. }
        | ExprKind::Forgotten(a)
        | ExprKind::Some(a)
        | ExprKind::Ok(a)
        | ExprKind::Err(a)
        | ExprKind::Try(a) => out.push(a),
        // The value of each literal of a case is in the body, which asks for it.
        ExprKind::Match(one) => out.extend([&one.of, &one.body]),
        ExprKind::Binop { a, b, .. } => out.extend([&**a, &**b]),
        ExprKind::Index { a, i } => out.extend([&**a, &**i]),
        ExprKind::Call { args, as_, in_, .. } => {
            out.extend(args);
            out.extend(as_.as_ref().and_then(As::person));
            out.extend(in_.as_deref());
        }
        ExprKind::Preview { args, .. }
        | ExprKind::Phrase { args, .. }
        | ExprKind::Rows { args, .. }
        | ExprKind::Pending { args, .. }
        | ExprKind::Refusal { args, .. } => {
            out.extend(args);
        }
        ExprKind::Asked(asked) => out.extend(asked.args.iter().flatten()),
        ExprKind::Method { recv, args, as_, in_, .. } => {
            out.push(recv);
            out.extend(args);
            out.extend(as_.as_ref().and_then(As::person));
            out.extend(in_.as_deref());
        }
        ExprKind::List(xs) | ExprKind::Tuple(xs) | ExprKind::Tag { args: xs, .. } => out.extend(xs),
        ExprKind::Entries(entries) => out.extend(entries.iter().flat_map(|(key, value)| [key, value])),
        ExprKind::If { cond, then, els } => out.extend([&**cond, &**then, &**els]),
        ExprKind::Related { who, row, rows, .. } => {
            out.extend([&**who, &**row]);
            out.extend(rows.as_deref());
        }
        ExprKind::Record { fields, from, .. } => {
            out.extend(from.as_deref());
            out.extend(fields.iter().map(|field| &field.value));
        }
        ExprKind::Block(lines) => each_stmt(lines, &mut |line| out.extend(stmt_exprs(line))),
        ExprKind::Lambda(it) => out.push(&it.body),
        ExprKind::Apply { of, args } => {
            out.push(of);
            out.extend(args);
        }
        ExprKind::Range { from, to } => out.extend([&**from, &**to]),
        ExprKind::Interp(parts) => {
            out.extend(parts.iter().filter_map(|part| if let Part::Expr(e) = part { Some(e) } else { None }));
        }
        // A literal, a name, `none`, `pending`, `refusal`, and `offline` hold no expression.
        _ => {}
    }
    out
}

/// The expressions an expression holds, to change in place, in the order they are written.
pub fn children_mut(e: &mut Expr) -> Vec<&mut Expr> {
    let mut out: Vec<&mut Expr> = Vec::new();
    match &mut e.kind {
        ExprKind::Unop { a, .. }
        | ExprKind::Field { a, .. }
        | ExprKind::Is { a, .. }
        | ExprKind::Currency { a, .. }
        | ExprKind::Declassify { expr: a, .. }
        | ExprKind::Forgotten(a)
        | ExprKind::Some(a)
        | ExprKind::Ok(a)
        | ExprKind::Err(a)
        | ExprKind::Try(a) => out.push(a),
        ExprKind::Match(one) => {
            let one = &mut **one;
            out.extend([&mut one.of, &mut one.body]);
        }
        ExprKind::Binop { a, b, .. } => out.extend([&mut **a, &mut **b]),
        ExprKind::Index { a, i } => out.extend([&mut **a, &mut **i]),
        ExprKind::Call { args, as_, in_, .. } => {
            out.extend(args.iter_mut());
            out.extend(as_.as_mut().and_then(As::person_mut));
            out.extend(in_.as_deref_mut());
        }
        ExprKind::Preview { args, .. }
        | ExprKind::Phrase { args, .. }
        | ExprKind::Rows { args, .. }
        | ExprKind::Pending { args, .. }
        | ExprKind::Refusal { args, .. } => {
            out.extend(args.iter_mut());
        }
        ExprKind::Asked(asked) => out.extend(asked.args.iter_mut().flatten()),
        ExprKind::Method { recv, args, as_, in_, .. } => {
            out.push(recv);
            out.extend(args.iter_mut());
            out.extend(as_.as_mut().and_then(As::person_mut));
            out.extend(in_.as_deref_mut());
        }
        ExprKind::List(xs) | ExprKind::Tuple(xs) | ExprKind::Tag { args: xs, .. } => out.extend(xs.iter_mut()),
        ExprKind::Entries(entries) => out.extend(entries.iter_mut().flat_map(|(key, value)| [key, value])),
        ExprKind::If { cond, then, els } => out.extend([&mut **cond, &mut **then, &mut **els]),
        ExprKind::Related { who, row, rows, .. } => {
            out.extend([&mut **who, &mut **row]);
            out.extend(rows.as_deref_mut());
        }
        ExprKind::Record { fields, from, .. } => {
            out.extend(from.as_deref_mut());
            out.extend(fields.iter_mut().map(|field| &mut field.value));
        }
        ExprKind::Block(lines) => lines_exprs_mut(lines, &mut out),
        ExprKind::Lambda(it) => out.push(&mut it.body),
        ExprKind::Apply { of, args } => {
            out.push(of);
            out.extend(args.iter_mut());
        }
        ExprKind::Range { from, to } => out.extend([&mut **from, &mut **to]),
        ExprKind::Interp(parts) => {
            out.extend(parts.iter_mut().filter_map(|part| if let Part::Expr(e) = part { Some(e) } else { None }));
        }
        _ => {}
    }
    out
}

/// The shapes an expression says itself: of the cases of a `match`, of an `is`, and of what a function, a `map`, or a
/// `fold` names the parts of.
#[must_use]
pub fn shapes(e: &Expr) -> Vec<&Shape> {
    match &e.kind {
        ExprKind::Match(one) => one.cases.iter().map(|case| &case.shape).collect(),
        ExprKind::Is { pattern: Pattern::Shape(asks), .. } => vec![&asks.shape],
        ExprKind::Lambda(it) => it.params.iter().filter_map(|param| param.shape.as_deref()).collect(),
        _ => Vec::new(),
    }
}

/// The shapes an expression says itself, to change in place.
pub fn shapes_mut(e: &mut Expr) -> Vec<&mut Shape> {
    match &mut e.kind {
        ExprKind::Match(one) => one.cases.iter_mut().map(|case| &mut case.shape).collect(),
        ExprKind::Is { pattern: Pattern::Shape(asks), .. } => vec![&mut asks.shape],
        ExprKind::Lambda(it) => it.params.iter_mut().filter_map(|param| param.shape.as_deref_mut()).collect(),
        _ => Vec::new(),
    }
}

/// The shapes a line says itself: of the cases of a `match`, and of what a `let` or a `for` names the parts of.
pub fn line_shapes_mut(line: &mut Stmt) -> Vec<&mut Shape> {
    match &mut line.kind {
        StmtKind::Cases { cases, .. } => cases.iter_mut().map(|case| &mut case.shape).collect(),
        StmtKind::Let { shape, .. } | StmtKind::For { shape, .. } | StmtKind::Each { shape, .. } => {
            shape.as_deref_mut().into_iter().collect()
        }
        _ => Vec::new(),
    }
}

// The expressions of the lines of a block that gives a value, and of the lines inside them, in the order they are written.
fn lines_exprs_mut<'a>(lines: &'a mut [Stmt], out: &mut Vec<&'a mut Expr>) {
    for line in lines {
        match line {
            Stmt { kind: StmtKind::If { cond, then, els }, .. } => {
                out.push(cond);
                lines_exprs_mut(then, out);
                lines_exprs_mut(els, out);
            }
            Stmt { kind: StmtKind::Each { list: head, body, .. } | StmtKind::While { cond: head, body }, .. } => {
                out.push(head);
                lines_exprs_mut(body, out);
            }
            line => out.extend(stmt_exprs_mut(line)),
        }
    }
}

/// Each expression, and everything inside it, each before what it holds.
pub fn walk_expr<'a>(e: &'a Expr, visit: &mut impl FnMut(&'a Expr)) {
    visit(e);
    for child in children(e) {
        walk_expr(child, visit);
    }
}

/// Each expression, and everything inside it, to change in place, each before what it holds.
pub fn walk_expr_mut(e: &mut Expr, visit: &mut impl FnMut(&mut Expr)) {
    visit(e);
    for child in children_mut(e) {
        walk_expr_mut(child, visit);
    }
}

/// Each expression of the pure, the function, or the line an expression is in: itself and everything inside it but what a
/// function it writes does, each before what it holds.
pub fn walk_own<'a>(e: &'a Expr, visit: &mut impl FnMut(&'a Expr)) {
    visit(e);
    if !matches!(e.kind, ExprKind::Lambda(_)) {
        for child in children(e) {
            walk_own(child, visit);
        }
    }
}

/// What may end the pure, the function, or the effect an expression is in before its last line: each `?` of it, with what
/// it asks, and each `return` of its lines, with what it gives when it gives something; and where each is.
#[must_use]
pub fn early_ends(e: &Expr) -> Vec<(Option<&Expr>, &Span)> {
    let mut out = Vec::new();
    walk_own(e, &mut |part| match &part.kind {
        ExprKind::Try(of) => out.push((Some(&**of), &part.span)),
        ExprKind::Block(lines) => each_stmt(lines, &mut |line| {
            if let StmtKind::Return(value) = &line.kind {
                out.push((value.as_ref(), &line.span));
            }
        }),
        _ => {}
    });
    out
}

/// Whether an expression holds lines or a function, whose locals are each of its own name (`fresh.rs`).
#[must_use]
pub fn holds_lines(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Block(_) | ExprKind::Lambda(_)) || children(e).into_iter().any(holds_lines)
}

/// The parts of a condition joined by `and`, each on its own: `a and b and c` is `a`, `b`, and `c`.
#[must_use]
pub fn conjuncts(expr: &Expr) -> Vec<&Expr> {
    match &expr.kind {
        ExprKind::Binop { op, a, b } if op == "and" => {
            let mut out = conjuncts(a);
            out.extend(conjuncts(b));
            out
        }
        _ => vec![expr],
    }
}

/// The names an expression reads, each once.
#[must_use]
pub fn idents(e: &Expr) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk_expr(e, &mut |node| {
        if let ExprKind::Name(n) = &node.kind {
            out.insert(n.clone());
        }
    });
    out
}

/// The names an expression reads that it does not bind itself, as a function binds what it is given, in order.
#[must_use]
pub fn free_names(expr: &Expr, bound: &BTreeSet<String>) -> Vec<String> {
    free_places(expr, bound).into_iter().map(|(name, _)| name.to_string()).collect()
}

/// The names an expression reads that it does not bind itself, each with where it reads it, in order.
#[must_use]
pub fn free_places<'a>(expr: &'a Expr, bound: &BTreeSet<String>) -> Vec<(&'a str, &'a Span)> {
    let with = |names: &[&String]| {
        let mut inner = bound.clone();
        inner.extend(names.iter().copied().cloned());
        inner
    };
    match &expr.kind {
        ExprKind::Name(n) => {
            if bound.contains(n) {
                Vec::new()
            } else {
                vec![(n, &expr.span)]
            }
        }
        ExprKind::Match(one) => {
            let mut out = free_places(&one.of, bound);
            out.extend(free_places(&one.body, &with(&one.held.iter().collect::<Vec<_>>())));
            out
        }
        // `x is some(found)` names what x holds for the branch it guards, and for the rest of an `and`.
        ExprKind::If { cond, then, els } => {
            let mut inner = bound.clone();
            bound_by(cond, &mut inner);
            let mut out = free_places(cond, bound);
            out.extend(free_places(then, &inner));
            out.extend(free_places(els, bound));
            out
        }
        ExprKind::Binop { op, a, b } if op == "and" => {
            let mut inner = bound.clone();
            bound_by(a, &mut inner);
            let mut out = free_places(a, bound);
            out.extend(free_places(b, &inner));
            out
        }
        ExprKind::Lambda(it) => {
            let names: Vec<&String> = it.params.iter().map(|param| &param.name).collect();
            free_places(&it.body, &with(&names))
        }
        ExprKind::Block(lines) => free_in_lines(lines, bound.clone()),
        _ => children(expr).into_iter().flat_map(|child| free_places(child, bound)).collect(),
    }
}

// The names the lines of a block read that they do not bind themselves: a line reads what the ones before it bind.
fn free_in_lines(lines: &[Stmt], mut bound: BTreeSet<String>) -> Vec<(&str, &Span)> {
    let mut out = Vec::new();
    for line in lines {
        out.extend(stmt_exprs(line).into_iter().flat_map(|e| free_places(e, &bound)));
        let mut inner = bound.clone();
        match &line.kind {
            StmtKind::Let { name, .. } | StmtKind::Var { name, .. } => {
                bound.insert(name.clone());
            }
            StmtKind::Assign { name, .. } if !bound.contains(name) => out.push((name, &line.span)),
            StmtKind::Each { item, .. } => {
                inner.insert(item.clone());
            }
            StmtKind::While { cond, .. } => bound_by(cond, &mut inner),
            StmtKind::If { cond, then, els } => {
                bound_by(cond, &mut inner);
                out.extend(free_in_lines(then, inner));
                out.extend(free_in_lines(els, bound.clone()));
                continue;
            }
            _ => {}
        }
        for block in inner_blocks(line) {
            out.extend(free_in_lines(block, inner.clone()));
        }
    }
    out
}

/// The names a condition binds for what it guards: `found` of `x is some(found)`, and of each side of an `and`.
pub fn bound_by(cond: &Expr, bound: &mut BTreeSet<String>) {
    match &cond.kind {
        ExprKind::Is { pattern, .. } => bound.extend(pattern.named().cloned()),
        ExprKind::Binop { op, a, b } if op == "and" => {
            bound_by(a, bound);
            bound_by(b, bound);
        }
        _ => {}
    }
}

/// The names a screen or a component gives its template: what it takes, and what it keeps.
pub fn names_of<'a>(params: &[ast::Param], kept: impl Iterator<Item = &'a Stmt>) -> BTreeSet<String> {
    let kept = kept.filter_map(|stmt| match &stmt.kind {
        StmtKind::Local { name, .. }
        | StmtKind::Presence { name, .. }
        | StmtKind::Own { name, .. }
        | StmtKind::Derived { name, .. } => Some(name.clone()),
        _ => None,
    });
    params.iter().map(|param| param.name.clone()).chain(kept).collect()
}

/// Whether an expression reads a field of which `pred` holds.
pub fn mentions_field(expr: &Expr, pred: &impl Fn(&Expr) -> bool) -> bool {
    (matches!(expr.kind, ExprKind::Field { .. }) && pred(expr))
        || children(expr).into_iter().any(|child| mentions_field(child, pred))
}

/// What the lines of a block that gives a value give at their end, one expression for each way through them; none for a
/// way that leaves them.
#[must_use]
pub fn values_of(lines: &[Stmt]) -> Vec<&Expr> {
    match lines.last().map(|line| &line.kind) {
        Some(StmtKind::Result(value)) => vec![value],
        Some(StmtKind::If { then, els, .. }) => [values_of(then), values_of(els)].concat(),
        _ => Vec::new(),
    }
}

/// The expressions a statement holds; an `if`'s condition is one, and its branches are blocks (`inner_blocks`).
#[must_use]
pub fn stmt_exprs(stmt: &Stmt) -> Vec<&Expr> {
    let mut out: Vec<&Expr> = Vec::new();
    match &stmt.kind {
        StmtKind::Allow(expr)
        | StmtKind::Let { expr, .. }
        | StmtKind::Var { expr, .. }
        | StmtKind::Return(Some(expr))
        | StmtKind::Expect(expr)
        | StmtKind::Assign { expr, .. }
        | StmtKind::Local { expr, .. }
        | StmtKind::Presence { expr, .. }
        | StmtKind::Own { expr, .. }
        | StmtKind::Derived { expr, .. }
        | StmtKind::Result(expr)
        | StmtKind::Forget(expr)
        | StmtKind::Reject(expr)
        | StmtKind::Cases { of: expr, .. } => out.push(expr),
        StmtKind::If { cond, .. } | StmtKind::While { cond, .. } => out.push(cond),
        StmtKind::For { list, .. } | StmtKind::Each { list, .. } => out.push(list),
        StmtKind::Write { path, expr, .. } => {
            out.extend(path.steps.iter().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
            out.push(expr);
        }
        StmtKind::Drop(path) => {
            out.extend(path.steps.iter().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
        }
        StmtKind::Call { args, as_, in_, .. } => {
            out.extend(args);
            out.extend(as_.as_ref().and_then(As::person));
            out.extend(in_.as_ref());
        }
        StmtKind::Tell { args, in_, .. } => {
            out.extend(args);
            out.extend(in_.as_ref());
        }
        StmtKind::At { wait: Wait::Worked(wait), .. } => out.push(wait),
        StmtKind::ExpectEnd(ends) => out.extend(ends.iter().flat_map(End::texts)),
        StmtKind::Stop { args, .. } => out.extend(args),
        StmtKind::Answers(answers) => {
            out.extend(answers.asked.args.iter().flatten());
            if let Reply::Value(value) = &answers.reply {
                out.push(value);
            }
        }
        StmtKind::After(after) => {
            if let Wait::Worked(wait) = &after.wait {
                out.push(wait);
            }
            out.extend(&after.args);
            out.extend(after.in_.as_ref());
            out.extend(after.key.as_ref());
            out.extend(after.follows().flat_map(|call| &call.args));
        }
        _ => {}
    }
    out
}

/// The expressions a statement holds, to change in place.
pub fn stmt_exprs_mut(stmt: &mut Stmt) -> Vec<&mut Expr> {
    let mut out: Vec<&mut Expr> = Vec::new();
    match &mut stmt.kind {
        StmtKind::Allow(expr)
        | StmtKind::Let { expr, .. }
        | StmtKind::Var { expr, .. }
        | StmtKind::Return(Some(expr))
        | StmtKind::Expect(expr)
        | StmtKind::Assign { expr, .. }
        | StmtKind::Local { expr, .. }
        | StmtKind::Presence { expr, .. }
        | StmtKind::Own { expr, .. }
        | StmtKind::Derived { expr, .. }
        | StmtKind::Result(expr)
        | StmtKind::Forget(expr)
        | StmtKind::Reject(expr)
        | StmtKind::Cases { of: expr, .. } => out.push(expr),
        StmtKind::If { cond, .. } | StmtKind::While { cond, .. } => out.push(cond),
        StmtKind::For { list, .. } | StmtKind::Each { list, .. } => out.push(list),
        StmtKind::Write { path, expr, .. } => {
            out.extend(path.steps.iter_mut().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
            out.push(expr);
        }
        StmtKind::Drop(path) => {
            out.extend(path.steps.iter_mut().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
        }
        StmtKind::Call { args, as_, in_, .. } => {
            out.extend(args.iter_mut());
            out.extend(as_.as_mut().and_then(As::person_mut));
            out.extend(in_.as_mut());
        }
        StmtKind::Tell { args, in_, .. } => {
            out.extend(args.iter_mut());
            out.extend(in_.as_mut());
        }
        StmtKind::At { wait: Wait::Worked(wait), .. } => out.push(wait),
        StmtKind::ExpectEnd(ends) => out.extend(ends.iter_mut().flat_map(End::texts_mut)),
        StmtKind::Stop { args, .. } => out.extend(args.iter_mut()),
        StmtKind::Answers(answers) => {
            out.extend(answers.asked.args.iter_mut().flatten());
            if let Reply::Value(value) = &mut answers.reply {
                out.push(value);
            }
        }
        StmtKind::After(after) => {
            let After { wait, args, in_, key, then, compensate, .. } = &mut **after;
            if let Wait::Worked(wait) = wait {
                out.push(wait);
            }
            out.extend(args.iter_mut());
            out.extend(in_.as_mut());
            out.extend(key.as_mut());
            let follows = then.iter_mut().chain(compensate.as_mut().and_then(Else::call_mut));
            out.extend(follows.flat_map(|call| &mut call.args));
        }
        _ => {}
    }
    out
}

/// The expressions an action holds.
#[must_use]
pub fn action_exprs(action: &Action) -> Vec<&Expr> {
    match action {
        Action::Call { args, .. } => args.iter().collect(),
        Action::Go { args, in_, .. } => args.iter().chain(in_.as_ref()).collect(),
        Action::Assign { expr, .. } => vec![expr],
        Action::Back(_) => Vec::new(),
    }
}

/// The expressions an action holds, to change in place.
pub fn action_exprs_mut(action: &mut Action) -> Vec<&mut Expr> {
    match action {
        Action::Call { args, .. } => args.iter_mut().collect(),
        Action::Go { args, in_, .. } => args.iter_mut().chain(in_.as_mut()).collect(),
        Action::Assign { expr, .. } => vec![expr],
        Action::Back(_) => Vec::new(),
    }
}

pub(super) fn part_exprs(parts: &[Part]) -> impl Iterator<Item = &Expr> {
    parts.iter().filter_map(|part| if let Part::Expr(e) = part { Some(e) } else { None })
}

fn part_exprs_mut(parts: &mut [Part]) -> impl Iterator<Item = &mut Expr> {
    parts.iter_mut().filter_map(|part| if let Part::Expr(e) = part { Some(e) } else { None })
}

/// The expressions a node of a screen holds; the nodes it holds are its children (`inner_uis`).
#[must_use]
pub fn ui_exprs(node: &Ui) -> Vec<&Expr> {
    let mut out: Vec<&Expr> = Vec::new();
    match &node.kind {
        UiKind::Text(parts) => out.extend(part_exprs(parts)),
        UiKind::If { cond, .. } => out.push(cond),
        UiKind::For { head, .. } => {
            out.extend(head.source.as_ref());
            out.extend(&head.args);
            out.extend(head.key.as_ref());
        }
        UiKind::Component { args, attrs, .. } => {
            for arg in args {
                out.extend(arg.expr.as_ref());
                if let Some(action) = &arg.action {
                    out.extend(action_exprs(action));
                }
            }
            for attr in attrs {
                out.extend(part_exprs(&attr.parts));
            }
        }
        UiKind::El(el) => {
            for attr in &el.attrs {
                out.extend(part_exprs(&attr.parts));
            }
            for on in &el.on {
                out.extend(action_exprs(&on.action));
                out.extend(on.when.as_ref());
            }
        }
        UiKind::Given { props, owns, .. } => {
            out.extend(props.iter().map(|prop| &prop.expr));
            out.extend(owns.iter().map(|own| &own.expr));
        }
        UiKind::Widget(widget) => {
            out.extend(widget.props.iter().map(|prop| &prop.expr));
            for on in &widget.on {
                out.extend(action_exprs(&on.action));
            }
            for attr in &widget.attrs {
                out.extend(part_exprs(&attr.parts));
            }
        }
        UiKind::Slot { .. } => {}
    }
    out
}

/// The expressions a node of a screen holds, to change in place.
pub fn ui_exprs_mut(node: &mut Ui) -> Vec<&mut Expr> {
    let mut out: Vec<&mut Expr> = Vec::new();
    match &mut node.kind {
        UiKind::Text(parts) => out.extend(part_exprs_mut(parts)),
        UiKind::If { cond, .. } => out.push(cond),
        UiKind::For { head, .. } => {
            out.extend(head.source.as_mut());
            out.extend(head.args.iter_mut());
            out.extend(head.key.as_mut());
        }
        UiKind::Component { args, attrs, .. } => {
            for arg in args {
                out.extend(arg.expr.as_mut());
                if let Some(action) = &mut arg.action {
                    out.extend(action_exprs_mut(action));
                }
            }
            for attr in attrs {
                out.extend(part_exprs_mut(&mut attr.parts));
            }
        }
        UiKind::El(el) => {
            for attr in &mut el.attrs {
                out.extend(part_exprs_mut(&mut attr.parts));
            }
            for on in &mut el.on {
                out.extend(action_exprs_mut(&mut on.action));
                out.extend(on.when.as_mut());
            }
        }
        UiKind::Given { props, owns, .. } => {
            out.extend(props.iter_mut().map(|prop| &mut prop.expr));
            out.extend(owns.iter_mut().map(|own| &mut own.expr));
        }
        UiKind::Widget(widget) => {
            out.extend(widget.props.iter_mut().map(|prop| &mut prop.expr));
            for on in &mut widget.on {
                out.extend(action_exprs_mut(&mut on.action));
            }
            for attr in &mut widget.attrs {
                out.extend(part_exprs_mut(&mut attr.parts));
            }
        }
        UiKind::Slot { .. } => {}
    }
    out
}

/// The actions a node of a screen runs: an element's events, a widget's, and what a component is given for its own.
#[must_use]
pub fn ui_actions(node: &Ui) -> Vec<&Action> {
    match &node.kind {
        UiKind::El(el) => el.on.iter().map(|on| &on.action).collect(),
        UiKind::Widget(widget) => widget.on.iter().map(|on| &on.action).collect(),
        UiKind::Component { args, .. } => args.iter().filter_map(|arg| arg.action.as_ref()).collect(),
        _ => Vec::new(),
    }
}

/// The actions a node of a screen runs, to change in place.
pub fn ui_actions_mut(node: &mut Ui) -> Vec<&mut Action> {
    match &mut node.kind {
        UiKind::El(el) => el.on.iter_mut().map(|on| &mut on.action).collect(),
        UiKind::Widget(widget) => widget.on.iter_mut().map(|on| &mut on.action).collect(),
        UiKind::Component { args, .. } => args.iter_mut().filter_map(|arg| arg.action.as_mut()).collect(),
        _ => Vec::new(),
    }
}

/// The nodes a node of a screen holds: a `for`'s, an element's, a slot's, and a component's put in its place, the two
/// branches of an `if`, and what a component is given for its slots.
#[must_use]
pub fn inner_uis(node: &Ui) -> Vec<&Vec<Ui>> {
    match &node.kind {
        UiKind::For { children, .. } | UiKind::Slot { children, .. } | UiKind::Given { children, .. } => vec![children],
        UiKind::El(el) => vec![&el.children],
        UiKind::If { then, els, .. } => vec![then, els],
        UiKind::Component { slots, .. } => slots.iter().map(|slot| &slot.children).collect(),
        _ => Vec::new(),
    }
}

/// The nodes a node of a screen holds, to change in place.
pub fn inner_uis_mut(node: &mut Ui) -> Vec<&mut Vec<Ui>> {
    match &mut node.kind {
        UiKind::For { children, .. } | UiKind::Slot { children, .. } | UiKind::Given { children, .. } => vec![children],
        UiKind::El(el) => vec![&mut el.children],
        UiKind::If { then, els, .. } => vec![then, els],
        UiKind::Component { slots, .. } => slots.iter_mut().map(|slot| &mut slot.children).collect(),
        _ => Vec::new(),
    }
}

/// Each node of a screen and every node inside it, each before the nodes it holds.
pub fn each_ui<'a>(ui: &'a [Ui], visit: &mut impl FnMut(&'a Ui)) {
    for node in ui {
        visit(node);
        for inner in inner_uis(node) {
            each_ui(inner, visit);
        }
    }
}

/// Each node of a screen and every node inside it, to change in place, each before the nodes it holds.
pub fn each_ui_mut(ui: &mut [Ui], visit: &mut impl FnMut(&mut Ui)) {
    for node in ui {
        visit(node);
        for inner in inner_uis_mut(node) {
            each_ui_mut(inner, visit);
        }
    }
}

/// The blocks a statement holds: the two branches of an `if`, and the body of a `for`, of a `while`, of `at`, of
/// `at once`, of `measure`, of a gate's call, and of `queue ... full`.
#[must_use]
pub fn inner_blocks(stmt: &Stmt) -> Vec<&Vec<Stmt>> {
    match &stmt.kind {
        StmtKind::If { then, els, .. } => vec![then, els],
        StmtKind::For { body, .. }
        | StmtKind::Each { body, .. }
        | StmtKind::While { body, .. }
        | StmtKind::At { body, .. }
        | StmtKind::AtOnce { body }
        | StmtKind::Measure { body }
        | StmtKind::GateCall { body, .. }
        | StmtKind::QueueFull { body, .. } => {
            vec![body]
        }
        _ => Vec::new(),
    }
}

/// The blocks a statement holds, to change in place.
pub fn inner_blocks_mut(stmt: &mut Stmt) -> Vec<&mut Vec<Stmt>> {
    match &mut stmt.kind {
        StmtKind::If { then, els, .. } => vec![then, els],
        StmtKind::For { body, .. }
        | StmtKind::Each { body, .. }
        | StmtKind::While { body, .. }
        | StmtKind::At { body, .. }
        | StmtKind::AtOnce { body }
        | StmtKind::Measure { body }
        | StmtKind::GateCall { body, .. }
        | StmtKind::QueueFull { body, .. } => {
            vec![body]
        }
        _ => Vec::new(),
    }
}

/// The place of a tuple a field names, `1` of `pair.1`; none for the field of a record, whose name starts with no digit.
#[must_use]
pub fn tuple_place(name: &str) -> Option<u32> {
    name.parse().ok()
}

/// Each name a line gives something, a value or each item of a list, with what gives it.
#[must_use]
pub fn line_names(line: &Stmt) -> Vec<(&str, &Expr)> {
    match &line.kind {
        StmtKind::Let { name, expr, .. } | StmtKind::Var { name, expr, .. } | StmtKind::Assign { name, expr } => {
            vec![(name, expr)]
        }
        StmtKind::For { item, list, .. } | StmtKind::Each { item, list, .. } => vec![(item, list)],
        _ => Vec::new(),
    }
}

/// Each name an expression itself binds, for what is inside it or the branch it guards, with what gives it.
#[must_use]
pub fn expr_names(e: &Expr) -> Vec<(&str, &Expr)> {
    match &e.kind {
        ExprKind::Is { a, pattern } => pattern.named().map(|found| (found.as_str(), &**a)).collect(),
        ExprKind::Match(one) => one.held.iter().map(|held| (held.as_str(), &one.of)).collect(),
        // A function a method of a list is given is given each of its values, and one of a fold what it carries too.
        _ => {
            let Some(Asked { list, by: Some(by), given, .. }) = asked(e) else { return Vec::new() };
            let Some(it) = written(by) else { return Vec::new() };
            match (it.params.as_slice(), given) {
                ([carried, item], Some(start)) => {
                    vec![(&item.name, list), (&carried.name, list), (&carried.name, start), (&carried.name, &it.body)]
                }
                ([item], _) => vec![(&item.name, list)],
                _ => Vec::new(),
            }
        }
    }
}

/// Each statement of a body and of every block inside it, each before the blocks it holds.
pub fn each_stmt<'a>(body: &'a [Stmt], visit: &mut impl FnMut(&'a Stmt)) {
    for stmt in body {
        visit(stmt);
        for block in inner_blocks(stmt) {
            each_stmt(block, visit);
        }
    }
}

/// Each statement of a body and of every block inside it, to change in place.
pub fn each_stmt_mut(body: &mut [Stmt], visit: &mut impl FnMut(&mut Stmt)) {
    for stmt in body {
        visit(stmt);
        for block in inner_blocks_mut(stmt) {
            each_stmt_mut(block, visit);
        }
    }
}

/// Whether a statement of a body, or of a block inside it, is one of which `pred` holds.
pub fn any_stmt(body: &[Stmt], pred: &impl Fn(&Stmt) -> bool) -> bool {
    body.iter().any(|stmt| pred(stmt) || inner_blocks(stmt).into_iter().any(|block| any_stmt(block, pred)))
}

/// Each expression of the statements of a body and of the blocks inside them, and everything inside those.
pub fn walk_stmts<'a>(stmts: &'a [Stmt], visit: &mut impl FnMut(&'a Expr)) {
    each_stmt(stmts, &mut |stmt| {
        for e in stmt_exprs(stmt) {
            walk_expr(e, visit);
        }
    });
}

/// Each expression of the nodes of a screen and of the nodes inside them, and everything inside those.
pub fn walk_ui<'a>(ui: &'a [Ui], visit: &mut impl FnMut(&'a Expr)) {
    each_ui(ui, &mut |node| {
        for e in ui_exprs(node) {
            walk_expr(e, visit);
        }
    });
}

/// Each expression of an item, without what each holds.
pub fn item_exprs<'a>(item: &'a Item, visit: &mut impl FnMut(&'a Expr)) {
    match &item.kind {
        ItemKind::Shared(ast::Shared { init, .. }) => visit(init),
        ItemKind::Pure(ast::Pure { body, .. }) | ItemKind::Migrate(ast::Migrate { body, .. }) => visit(body),
        ItemKind::Implement(ast::Implement { pures, .. }) => pures.iter().for_each(|pure| item_exprs(pure, visit)),
        ItemKind::View(ast::View { allow: Some(allow), .. })
        | ItemKind::Message(ast::Message { allow: Some(allow), .. }) => visit(allow),
        ItemKind::Flow(ast::Flow { where_: Some(where_), .. }) => visit(where_),
        ItemKind::Invariant(ast::Invariant { expr, .. }) => visit(expr),
        ItemKind::Every(ast::Every { args, .. }) => args.iter().for_each(visit),
        ItemKind::Effect(ast::Effect { reads, body, .. }) => {
            reads.iter().filter_map(|read| read.key.as_ref()).for_each(&mut *visit);
            each_stmt(body, &mut |stmt| stmt_exprs(stmt).into_iter().for_each(&mut *visit));
        }
        ItemKind::Test(ast::Test { with, body, .. }) => {
            with.iter().flat_map(TriedWith::exprs).for_each(&mut *visit);
            each_stmt(body, &mut |stmt| stmt_exprs(stmt).into_iter().for_each(&mut *visit));
        }
        ItemKind::Component(ast::Component { own: body, .. }) => {
            each_stmt(body, &mut |stmt| stmt_exprs(stmt).into_iter().for_each(&mut *visit));
        }
        ItemKind::Screen(screen) => {
            screen.allow.iter().for_each(&mut *visit);
            for body in [&screen.locals, &screen.presence, &screen.own] {
                each_stmt(body, &mut |stmt| stmt_exprs(stmt).into_iter().for_each(&mut *visit));
            }
            each_ui(&screen.ui, &mut |node| ui_exprs(node).into_iter().for_each(&mut *visit));
        }
        _ => {}
    }
}

/// Each expression of an item, and everything inside each.
pub fn walk_item<'a>(item: &'a Item, visit: &mut impl FnMut(&'a Expr)) {
    item_exprs(item, &mut |e| walk_expr(e, visit));
}

/// Each expression of a block of statements, and everything inside each, to change.
pub fn walk_stmts_mut(stmts: &mut [Stmt], visit: &mut impl FnMut(&mut Expr)) {
    each_stmt_mut(stmts, &mut |stmt| {
        for e in stmt_exprs_mut(stmt) {
            walk_expr_mut(e, visit);
        }
    });
}

/// Each expression of nodes, and everything inside each, to change.
pub fn walk_ui_mut(ui: &mut [Ui], visit: &mut impl FnMut(&mut Expr)) {
    each_ui_mut(ui, &mut |node| {
        for e in ui_exprs_mut(node) {
            walk_expr_mut(e, visit);
        }
    });
}

/// Each expression of an item, without what each holds, to change: what `item_exprs` reaches.
pub fn item_exprs_mut(item: &mut Item, visit: &mut impl FnMut(&mut Expr)) {
    match &mut item.kind {
        ItemKind::Shared(ast::Shared { init, .. }) => visit(init),
        ItemKind::Pure(ast::Pure { body, .. }) | ItemKind::Migrate(ast::Migrate { body, .. }) => visit(body),
        ItemKind::Implement(ast::Implement { pures, .. }) => {
            for pure in pures {
                item_exprs_mut(pure, visit);
            }
        }
        ItemKind::View(ast::View { allow: Some(allow), .. })
        | ItemKind::Message(ast::Message { allow: Some(allow), .. }) => visit(allow),
        ItemKind::Flow(ast::Flow { where_: Some(where_), .. }) => visit(where_),
        ItemKind::Invariant(ast::Invariant { expr, .. }) => visit(expr),
        ItemKind::Every(ast::Every { args, .. }) => args.iter_mut().for_each(visit),
        ItemKind::Effect(ast::Effect { reads, body, .. }) => {
            reads.iter_mut().filter_map(|read| read.key.as_mut()).for_each(&mut *visit);
            each_stmt_mut(body, &mut |stmt| stmt_exprs_mut(stmt).into_iter().for_each(&mut *visit));
        }
        ItemKind::Test(ast::Test { with, body, .. }) => {
            with.iter_mut().flat_map(TriedWith::exprs_mut).for_each(&mut *visit);
            each_stmt_mut(body, &mut |stmt| stmt_exprs_mut(stmt).into_iter().for_each(&mut *visit));
        }
        ItemKind::Component(ast::Component { own: body, .. }) => {
            each_stmt_mut(body, &mut |stmt| stmt_exprs_mut(stmt).into_iter().for_each(&mut *visit));
        }
        ItemKind::Screen(screen) => {
            screen.allow.iter_mut().for_each(&mut *visit);
            for body in [&mut screen.locals, &mut screen.presence, &mut screen.own] {
                each_stmt_mut(body, &mut |stmt| stmt_exprs_mut(stmt).into_iter().for_each(&mut *visit));
            }
            each_ui_mut(&mut screen.ui, &mut |node| ui_exprs_mut(node).into_iter().for_each(&mut *visit));
        }
        _ => {}
    }
}

/// Each expression of an item, and everything inside each, to change: what `walk_item` reaches.
pub fn walk_item_mut(item: &mut Item, visit: &mut impl FnMut(&mut Expr)) {
    item_exprs_mut(item, &mut |e| walk_expr_mut(e, visit));
}

/// An expression made anew, as a copy put in another place is: it and everything inside it take new names, so what the
/// checker finds of the copy is apart from what it finds of the original.
pub fn renew(e: &mut Expr) {
    walk_expr_mut(e, &mut |e| e.id = ast::next_id());
}

/// Nodes made anew: each expression they hold, and the nodes inside them, take new names.
pub fn renew_ui(ui: &mut [Ui]) {
    walk_ui_mut(ui, &mut |e| e.id = ast::next_id());
}
