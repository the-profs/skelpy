//! The one place that knows where an expression holds others, where a statement and a node of a screen hold
//! expressions, and which hold blocks or nodes of their own: each walk of the checker reads the program through these.

use crate::syntax::ast;
use crate::syntax::ast::{Action, Expr, ExprKind, Item, ItemKind, Part, Step, Stmt, StmtKind, Ui, UiKind, Wait};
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
        ExprKind::Call { args, in_, .. } => {
            out.extend(args);
            out.extend(in_.as_deref());
        }
        ExprKind::Preview { args, .. } | ExprKind::Phrase { args, .. } => out.extend(args),
        ExprKind::Method { recv, args, in_, .. } => {
            out.push(recv);
            out.extend(args);
            out.extend(in_.as_deref());
        }
        ExprKind::List(xs) | ExprKind::Tuple(xs) => out.extend(xs),
        ExprKind::Entries(entries) => out.extend(entries.iter().flat_map(|(key, value)| [key, value])),
        ExprKind::Fold { list, init, body, .. } => out.extend([&**list, &**init, &**body]),
        ExprKind::Map { list, init, body, where_, .. } => {
            out.push(list);
            out.extend(init.as_deref());
            out.push(body);
            out.extend(where_.as_deref());
        }
        ExprKind::If { cond, then, els } => out.extend([&**cond, &**then, &**els]),
        ExprKind::Related { who, row, rows, .. } => {
            out.extend([&**who, &**row]);
            out.extend(rows.as_deref());
        }
        ExprKind::Record { fields, .. } => out.extend(fields.iter().map(|field| &field.value)),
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
        ExprKind::Call { args, in_, .. } => {
            out.extend(args.iter_mut());
            out.extend(in_.as_deref_mut());
        }
        ExprKind::Preview { args, .. } | ExprKind::Phrase { args, .. } => out.extend(args.iter_mut()),
        ExprKind::Method { recv, args, in_, .. } => {
            out.push(recv);
            out.extend(args.iter_mut());
            out.extend(in_.as_deref_mut());
        }
        ExprKind::List(xs) | ExprKind::Tuple(xs) => out.extend(xs.iter_mut()),
        ExprKind::Entries(entries) => out.extend(entries.iter_mut().flat_map(|(key, value)| [key, value])),
        ExprKind::Fold { list, init, body, .. } => out.extend([&mut **list, &mut **init, &mut **body]),
        ExprKind::Map { list, init, body, where_, .. } => {
            out.push(list);
            out.extend(init.as_deref_mut());
            out.push(body);
            out.extend(where_.as_deref_mut());
        }
        ExprKind::If { cond, then, els } => out.extend([&mut **cond, &mut **then, &mut **els]),
        ExprKind::Related { who, row, rows, .. } => {
            out.extend([&mut **who, &mut **row]);
            out.extend(rows.as_deref_mut());
        }
        ExprKind::Record { fields, .. } => out.extend(fields.iter_mut().map(|field| &mut field.value)),
        ExprKind::Interp(parts) => {
            out.extend(parts.iter_mut().filter_map(|part| if let Part::Expr(e) = part { Some(e) } else { None }));
        }
        _ => {}
    }
    out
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

/// The names an expression reads that it does not bind itself, as a fold or a map binds its items, in order.
#[must_use]
pub fn free_names(expr: &Expr, bound: &BTreeSet<String>) -> Vec<String> {
    match &expr.kind {
        ExprKind::Name(n) => {
            if bound.contains(n) {
                Vec::new()
            } else {
                vec![n.clone()]
            }
        }
        ExprKind::Fold { list, init, acc, item, body } => {
            let mut inner = bound.clone();
            inner.insert(acc.clone());
            inner.insert(item.clone());
            let mut out = free_names(list, bound);
            out.extend(free_names(init, bound));
            out.extend(free_names(body, &inner));
            out
        }
        ExprKind::Map { list, init, body, where_, item, .. } => {
            let mut inner = bound.clone();
            inner.insert(item.clone());
            let mut out = free_names(list, bound);
            if let Some(init) = init {
                out.extend(free_names(init, bound));
            }
            out.extend(free_names(body, &inner));
            if let Some(where_) = where_ {
                out.extend(free_names(where_, &inner));
            }
            out
        }
        ExprKind::Match(one) => {
            let mut inner = bound.clone();
            inner.extend(one.held.clone());
            let mut out = free_names(&one.of, bound);
            out.extend(free_names(&one.body, &inner));
            out
        }
        // `x is some(found)` names what x holds for the branch it guards, and for the rest of an `and`.
        ExprKind::If { cond, then, els } => {
            let mut inner = bound.clone();
            bound_by(cond, &mut inner);
            let mut out = free_names(cond, bound);
            out.extend(free_names(then, &inner));
            out.extend(free_names(els, bound));
            out
        }
        ExprKind::Binop { op, a, b } if op == "and" => {
            let mut inner = bound.clone();
            bound_by(a, &mut inner);
            let mut out = free_names(a, bound);
            out.extend(free_names(b, &inner));
            out
        }
        _ => children(expr).into_iter().flat_map(|child| free_names(child, bound)).collect(),
    }
}

// The names a condition binds: `found` of `x is some(found)`, and of each side of an `and`.
fn bound_by(cond: &Expr, bound: &mut BTreeSet<String>) {
    match &cond.kind {
        ExprKind::Is { pattern, .. } => bound.extend(pattern.named().cloned()),
        ExprKind::Binop { op, a, b } if op == "and" => {
            bound_by(a, bound);
            bound_by(b, bound);
        }
        _ => {}
    }
}

/// Whether an expression reads a field of which `pred` holds.
pub fn mentions_field(expr: &Expr, pred: &impl Fn(&Expr) -> bool) -> bool {
    (matches!(expr.kind, ExprKind::Field { .. }) && pred(expr))
        || children(expr).into_iter().any(|child| mentions_field(child, pred))
}

/// The expressions a statement holds; an `if`'s condition is one, and its branches are blocks (`inner_blocks`).
#[must_use]
pub fn stmt_exprs(stmt: &Stmt) -> Vec<&Expr> {
    let mut out: Vec<&Expr> = Vec::new();
    match &stmt.kind {
        StmtKind::Allow(expr)
        | StmtKind::Let { expr, .. }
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
        StmtKind::If { cond, .. } => out.push(cond),
        StmtKind::For { list, .. } => out.push(list),
        StmtKind::Write { path, expr, .. } => {
            out.extend(path.steps.iter().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
            out.push(expr);
        }
        StmtKind::Drop(path) => {
            out.extend(path.steps.iter().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
        }
        StmtKind::Call { args, in_, .. } | StmtKind::Tell { args, in_, .. } => {
            out.extend(args);
            out.extend(in_.as_ref());
        }
        StmtKind::Stop { args, .. } => out.extend(args),
        StmtKind::After(after) => {
            if let Wait::Worked(wait) = &after.wait {
                out.push(wait);
            }
            out.extend(&after.args);
            out.extend(after.in_.as_ref());
            out.extend(after.key.as_ref());
            if let Some(then) = &after.then {
                out.extend(&then.args);
            }
            if let Some(compensate) = &after.compensate {
                out.extend(&compensate.args);
            }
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
        StmtKind::If { cond, .. } => out.push(cond),
        StmtKind::For { list, .. } => out.push(list),
        StmtKind::Write { path, expr, .. } => {
            out.extend(path.steps.iter_mut().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
            out.push(expr);
        }
        StmtKind::Drop(path) => {
            out.extend(path.steps.iter_mut().filter_map(|step| if let Step::Index(i) = step { Some(i) } else { None }));
        }
        StmtKind::Call { args, in_, .. } | StmtKind::Tell { args, in_, .. } => {
            out.extend(args.iter_mut());
            out.extend(in_.as_mut());
        }
        StmtKind::Stop { args, .. } => out.extend(args.iter_mut()),
        StmtKind::After(after) => {
            if let Wait::Worked(wait) = &mut after.wait {
                out.push(wait);
            }
            out.extend(after.args.iter_mut());
            out.extend(after.in_.as_mut());
            out.extend(after.key.as_mut());
            if let Some(then) = &mut after.then {
                out.extend(then.args.iter_mut());
            }
            if let Some(compensate) = &mut after.compensate {
                out.extend(compensate.args.iter_mut());
            }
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

fn part_exprs(parts: &[Part]) -> impl Iterator<Item = &Expr> {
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
            out.extend(owns.iter().map(|(_, expr)| expr));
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
            out.extend(owns.iter_mut().map(|(_, expr)| expr));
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

/// The actions a node of a screen runs: an element's events, and a widget's.
#[must_use]
pub fn ui_actions(node: &Ui) -> Vec<&Action> {
    match &node.kind {
        UiKind::El(el) => el.on.iter().map(|on| &on.action).collect(),
        UiKind::Widget(widget) => widget.on.iter().map(|on| &on.action).collect(),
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

/// The blocks a statement holds: the two branches of an `if`, and the body of a `for`, of `at`, of a gate's call, and
/// of `queue ... full`.
#[must_use]
pub fn inner_blocks(stmt: &Stmt) -> Vec<&Vec<Stmt>> {
    match &stmt.kind {
        StmtKind::If { then, els, .. } => vec![then, els],
        StmtKind::For { body, .. }
        | StmtKind::At { body, .. }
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
        | StmtKind::At { body, .. }
        | StmtKind::GateCall { body, .. }
        | StmtKind::QueueFull { body, .. } => {
            vec![body]
        }
        _ => Vec::new(),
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

/// Each expression of an item, and everything inside each.
pub fn walk_item<'a>(item: &'a Item, visit: &mut impl FnMut(&'a Expr)) {
    match &item.kind {
        ItemKind::Shared(ast::Shared { init, .. }) => walk_expr(init, visit),
        ItemKind::Pure(ast::Pure { body, .. }) | ItemKind::Migrate(ast::Migrate { body, .. }) => walk_expr(body, visit),
        ItemKind::View(ast::View { allow: Some(allow), .. })
        | ItemKind::Message(ast::Message { allow: Some(allow), .. }) => {
            walk_expr(allow, visit);
        }
        ItemKind::Flow(ast::Flow { where_: Some(where_), .. }) => walk_expr(where_, visit),
        ItemKind::Invariant(ast::Invariant { expr, .. }) => walk_expr(expr, visit),
        ItemKind::Effect(ast::Effect { reads, body, .. }) => {
            for read in reads {
                if let Some(key) = &read.key {
                    walk_expr(key, visit);
                }
            }
            walk_stmts(body, visit);
        }
        ItemKind::Test(ast::Test { body, .. }) => walk_stmts(body, visit),
        ItemKind::Screen(screen) => {
            if let Some(allow) = &screen.allow {
                walk_expr(allow, visit);
            }
            walk_stmts(&screen.locals, visit);
            walk_stmts(&screen.presence, visit);
            walk_stmts(&screen.own, visit);
            walk_ui(&screen.ui, visit);
        }
        ItemKind::Component(ast::Component { own, .. }) => walk_stmts(own, visit),
        _ => {}
    }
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

/// Each expression of an item, and everything inside each, to change: what `walk_item` reaches.
pub fn walk_item_mut(item: &mut Item, visit: &mut impl FnMut(&mut Expr)) {
    match &mut item.kind {
        ItemKind::Shared(ast::Shared { init, .. }) => walk_expr_mut(init, visit),
        ItemKind::Pure(ast::Pure { body, .. }) | ItemKind::Migrate(ast::Migrate { body, .. }) => {
            walk_expr_mut(body, visit);
        }
        ItemKind::View(ast::View { allow: Some(allow), .. })
        | ItemKind::Message(ast::Message { allow: Some(allow), .. }) => walk_expr_mut(allow, visit),
        ItemKind::Flow(ast::Flow { where_: Some(where_), .. }) => walk_expr_mut(where_, visit),
        ItemKind::Invariant(ast::Invariant { expr, .. }) => walk_expr_mut(expr, visit),
        ItemKind::Effect(ast::Effect { reads, body, .. }) => {
            for read in reads {
                if let Some(key) = &mut read.key {
                    walk_expr_mut(key, visit);
                }
            }
            walk_stmts_mut(body, visit);
        }
        ItemKind::Test(ast::Test { body, .. }) => walk_stmts_mut(body, visit),
        ItemKind::Screen(screen) => {
            if let Some(allow) = &mut screen.allow {
                walk_expr_mut(allow, visit);
            }
            walk_stmts_mut(&mut screen.locals, visit);
            walk_stmts_mut(&mut screen.presence, visit);
            walk_stmts_mut(&mut screen.own, visit);
            walk_ui_mut(&mut screen.ui, visit);
        }
        ItemKind::Component(ast::Component { own, .. }) => walk_stmts_mut(own, visit),
        _ => {}
    }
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
