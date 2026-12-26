//! What a screen reads: the views it sees, by the flows its template reads; the totals the server works out for it; and
//! what of the server's state a window is sent for it. And a flow: what it filters and sorts by.

use super::draws::{check_draws, is_on_device, name_rows};
use super::each::{Totalled, total_of};
use super::effects::reachable_pures;
use super::expr::reject_of_an_effect;
use super::given::Said;
use super::library::is_asked;
use super::personal::{allow_for, reaches_each_window, show_owned};
use super::program::{Program, Total};
use super::pure::{pure_reads, read_by_pures};
use super::walk::{
    children, children_mut, each_ui, free_names, free_places, inner_uis_mut, ui_exprs_mut, walk_expr, walk_ui,
};
use crate::bounds::FLOW_ROWS_MOST;
use crate::errors::{Found, Result, Span, fail, fail_help};
use crate::ordered::Ordered;
use crate::syntax::ast::{self, Expr, ExprKind, ItemKind, Named, Stmt, StmtKind, TUPLE, Ui, UiKind, is_named};
use crate::syntax::show::show_expr;
use std::collections::{BTreeSet, HashSet};

// Whether the values of a kind go one before another: all but what holds others, and an Option of one that does.
fn has_order(prog: &Program, said: Said) -> bool {
    match said.ty.name.as_str() {
        "Option" => said.args().next().is_some_and(|of| has_order(prog, of)),
        "List" | "Set" | "Map" | "Result" | TUPLE => false,
        name => !prog.records.contains(name) && (!prog.enums.contains(name) || prog.is_plain(name)),
    }
}

fn bound_name(stmt: &Stmt) -> Option<&str> {
    match &stmt.kind {
        StmtKind::Local { name, .. } | StmtKind::Presence { name, .. } | StmtKind::Own { name, .. } => Some(name),
        _ => None,
    }
}

fn screen_of(prog: &Program, at: usize) -> &ast::Screen {
    match &prog.items[at].kind {
        ItemKind::Screen(screen) => screen,
        _ => unreachable!(),
    }
}

fn screen_of_mut(prog: &mut Program, at: usize) -> &mut ast::Screen {
    match &mut prog.items[at].kind {
        ItemKind::Screen(screen) => screen,
        _ => unreachable!(),
    }
}

/// Checks a screen, by its place among the program's items, and keeps what it sees, its totals, and what it reads.
///
/// # Errors
///
/// What it reads that a window is not sent.
pub fn check_screen(prog: &mut Program, at: usize) -> Result<()> {
    let sees = seen_views(prog, screen_of(prog, at));
    screen_of_mut(prog, at).sees = sees;
    let screen = screen_of(prog, at);
    // The names that the screen binds itself.
    let mut own: HashSet<String> = screen.params.iter().map(|param| param.name.clone()).collect();
    own.extend(screen.locals.iter().chain(&screen.presence).filter_map(bound_name).map(str::to_string));
    // What the server holds of the window, without what stays on the device and the rows of its loops.
    let window = own.clone();
    own.extend(screen.own.iter().filter_map(bound_name).map(str::to_string));
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::For { head, .. } = &node.kind {
            own.insert(head.item.clone());
        }
    });
    // The rows a relation reads are said with it.
    let mut related: HashSet<u32> = HashSet::new();
    let mut is_said = move |e: &Expr| {
        if let ExprKind::Related { rows: Some(rows), .. } = &e.kind {
            related.insert(rows.id);
        }
        related.contains(&e.id)
    };
    let mut found = Found::default();
    for stmt in screen.locals.iter().chain(&screen.presence).chain(&screen.own) {
        match &stmt.kind {
            StmtKind::Local { expr, .. } | StmtKind::Presence { expr, .. } => {
                walk_expr(expr, &mut |e| {
                    if !is_said(e) {
                        found.attempt(read_in_start(prog, e, &own));
                    }
                });
            }
            StmtKind::Own { expr, .. } => walk_expr(expr, &mut |e| found.attempt(reject_of_an_effect(prog, e))),
            _ => {}
        }
    }
    if let Some(allow) = &screen.allow {
        walk_expr(allow, &mut |e| found.attempt(reject_of_an_effect(prog, e)));
    }
    check_fors(&screen.ui, prog, &mut found);
    found.settle()?;
    // A total is the server's, so the flow it counts is not sent for it.
    let name = screen.name.clone();
    let mut ui = std::mem::take(&mut screen_of_mut(prog, at).ui);
    let mut made = Vec::new();
    totals(prog, &name, &mut ui, &own, &window, &mut made, &mut found);
    name_rows(&mut ui);
    screen_of_mut(prog, at).ui = ui;
    found.settle()?;
    check_draws(prog, &screen_of(prog, at).ui)?;
    for total in made {
        prog.totals.insert(total.name.clone(), total);
    }
    let reads = screen_reads(prog, screen_of(prog, at));
    prog.reads.insert(name.clone(), reads);
    let starts = starts_read(prog, screen_of(prog, at));
    prog.starts.insert(name, starts);
    walk_ui(&screen_of(prog, at).ui, &mut |e| {
        if !is_said(e) {
            found.attempt(read_in_screen(prog, e, &own));
        }
    });
    found.settle()
}

fn read_in_screen(prog: &Program, e: &Expr, own: &HashSet<String>) -> Result<()> {
    reject_of_an_effect(prog, e)?;
    // A window is never sent a collection, only the rows a flow gives it, so a screen that reads one directly or through
    // a pure would read nothing there.
    match &e.kind {
        ExprKind::Related { rows, .. } => {
            let read = match rows.as_deref().map(|rows| &rows.kind) {
                Some(ExprKind::Name(n)) => n.clone(),
                _ => "a relation".into(),
            };
            fail_help(
                &e.span,
                format!("{} reads the rows of {read}, which a window is not sent", show_expr(e)),
                "say it in the screen's allow, which the server checks, or in the allow of a view",
            )
        }
        ExprKind::Name(n) if !own.contains(n) && prog.is_collection(n) => fail_help(
            &e.span,
            format!("{n} is a collection, and a screen reads its rows through a flow"),
            format!("flow ... ({n}) of a view, or a total that an effect keeps in a shared value"),
        ),
        ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } if prog.pures.contains(name) => {
            match pure_reads(prog, name).iter().find(|read| prog.is_collection(read)) {
                Some(read) => fail_help(
                    &e.span,
                    format!("{name} reads {read}, a collection, and a screen reads its rows through a flow"),
                    "pass the pure the rows of a flow, or keep a total that an effect writes",
                ),
                None => Ok(()),
            }
        }
        ExprKind::Preview { name, .. } => Err(prog.unknown("pure", name, &e.span, prog.pures.keys())),
        _ => Ok(()),
    }
}

// A `local` or a `presence` starts on the server, before its window is there: from what the server has that the window
// may read, and not from the rows of a flow or from what the device alone knows.
fn read_in_start(prog: &Program, e: &Expr, own: &HashSet<String>) -> Result<()> {
    read_in_screen(prog, e, own)?;
    let what = match &e.kind {
        ExprKind::Name(name) if !own.contains(name) && prog.flows.contains(name) => {
            format!("{name} is a flow, whose rows a window has once it is there")
        }
        ExprKind::Rows { flow: name, .. } => {
            format!("{name} is a flow, whose rows a window has once it is there")
        }
        _ if is_on_device(e) => format!("{} is on the device", show_expr(e)),
        _ => return Ok(()),
    };
    fail_help(
        &e.span,
        format!("{what}, and a local or a presence starts before, on the server"),
        "an own value starts in the window, own name = ..., and a derived one follows what it reads",
    )
}

// The shared names that the starts of what a screen keeps read, in them or through a pure.
fn starts_read(prog: &Program, screen: &ast::Screen) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for stmt in screen.locals.iter().chain(&screen.presence) {
        if let StmtKind::Local { expr, .. } | StmtKind::Presence { expr, .. } = &stmt.kind {
            let own = free_names(expr, &BTreeSet::new());
            for name in own.iter().map(String::as_str).chain(read_by_pures(prog, expr)) {
                if prog.shared.contains(name) && !out.iter().any(|one| one == name) {
                    out.push(name.to_string());
                }
            }
        }
    }
    out
}

/// Checks a flow: its limit, its collection and view, and that what it filters and sorts by is what its view shows to
/// every window.
///
/// # Errors
///
/// The first thing it filters or sorts by that a window may not learn.
#[allow(clippy::too_many_lines)]
pub fn check_flow(flow: &ast::Flow, span: &crate::errors::Span, prog: &Program) -> Result<()> {
    // A window holds the rows of a flow it says, and never a whole table.
    if let Some(limit) = &flow.limit
        && !(1..=FLOW_ROWS_MOST).contains(&limit.value)
    {
        return Err(super::compile::bound_error(
            limit,
            format!(
                "limit {} of a flow is from 1 to {FLOW_ROWS_MOST}, as many rows as a window holds at once",
                limit.value
            ),
            format!(
                "flow {}({}) as {} limit {}",
                flow.name,
                flow.collection,
                flow.view,
                limit.value.clamp(1, FLOW_ROWS_MOST)
            ),
            &limit.value.clamp(1, FLOW_ROWS_MOST).to_string(),
        ));
    }
    if !prog.shared.contains(&flow.collection) {
        return Err(prog.unknown("shared", &flow.collection, span, prog.shared.keys()));
    }
    let Some(view) = prog.view(&flow.view) else {
        if prog.messages.contains(&flow.view) {
            return fail(span, format!("{} is a message, not a view", flow.view));
        }
        return Err(prog.unknown("view", &flow.view, span, prog.views.keys()));
    };
    let record = prog.record(&view.of.name);
    let fields: HashSet<&str> =
        record.map(|record| record.fields.iter().map(|field| field.name.as_str()).collect()).unwrap_or_default();
    let param = |name: &str| flow.params.iter().any(|param| param.name == name);
    // `where` reads the fields of a row by their names, so a parameter of one of those names would stand before it, and
    // `where title == title` would keep every row.
    if let Some(taken) = (flow.params.iter())
        .find(|param| fields.contains(param.name.as_str()) || view.lookups.iter().any(|one| one.name == param.name))
    {
        return fail_help(
            &taken.span,
            format!("{} is a field of the rows, and a parameter of that name would hide it", taken.name),
            format!("use another name for the parameter: where {} == wanted", taken.name),
        );
    }
    // A window learns which rows it is sent and in what order, so `where` and `sort` read what the view shows and
    // nothing it hides. A filter on hidden data is an effect's, behind its `allow`.
    let shown: HashSet<&str> = view.fields.iter().map(|field| field.name.as_str()).collect();
    if let Some(sort) = &flow.sort {
        check_sort(prog, flow, view, sort)?;
    }
    let (Some(where_), Some(_)) = (&flow.where_, record) else { return Ok(()) };
    let known = |n: &str| {
        fields.contains(n)
            || param(n)
            || n == "caller"
            || n == "anyone"
            || prog.shared.contains(n)
            || prog.tags.contains(n)
            || is_asked(n)
    };
    // `owner == caller` is the one thing a hidden field may say: which rows are the caller's own, which it knows.
    let mut own: HashSet<u32> = HashSet::new();
    walk_expr(where_, &mut |e| {
        if let ExprKind::Binop { op, a, b } = &e.kind
            && op == "=="
        {
            if matches!(&b.kind, ExprKind::Name(n) if n == "caller") {
                own.insert(a.id);
            }
            if matches!(&a.kind, ExprKind::Name(n) if n == "caller") {
                own.insert(b.id);
            }
        }
    });
    let mut found = Found::default();
    for (n, at) in free_places(where_, &BTreeSet::new()) {
        if param(n) {
            continue;
        }
        if let Err(wrong) = every_window_sees(prog, flow, view, n, at) {
            found.push(wrong);
            continue;
        }
        if known(n) {
            continue;
        }
        let params = flow.params.iter().map(|param| param.name.as_str());
        let names = fields.iter().copied().chain(params).chain(["caller", "anyone"]).chain(prog.shared.keys());
        found.push(prog.near(at, n, names).told(at, format!("{n} is not in scope for this flow")));
    }
    found.settle()?;
    walk_expr(where_, &mut |e| {
        if let ExprKind::Name(n) = &e.kind
            && fields.contains(n.as_str())
            && !shown.contains(n.as_str())
            && !own.contains(&e.id)
            && !param(n)
        {
            found.err(
                &e.span,
                format!("{n} is not in view {}, and a flow filters by what its view shows", view.name),
                Some("a filter on what the view hides belongs to an effect, behind its allow".into()),
            );
        }
    });
    found.settle()
}

// What a flow sorts by, which the order of its rows tells every window: a field that its view shows to them all, and one
// that has an order.
fn check_sort(prog: &Program, flow: &ast::Flow, view: &ast::View, sort: &Named) -> Result<()> {
    let Named { name, span } = sort;
    every_window_sees(prog, flow, view, name, span)?;
    let Some(record) = prog.record(&view.of.name) else { return Ok(()) };
    let Some(field) = record.fields.iter().find(|field| field.name == *name) else {
        return Err(prog.not_a_field(name, record, span));
    };
    if !is_named(&view.fields, name) {
        return fail(span, format!("{name} is not in view {}, and a flow sorts by what its view shows", view.name));
    }
    let used = Said::new(&view.of).used(&record.kinds);
    let said = used.place(&field.ty);
    if !has_order(prog, said) {
        return fail_help(
            span,
            format!("{name} is {}, which has no order to sort by", said.shown()),
            "sort by a number, a time, an amount, a Text, a Bool, an Id, or a tag that holds nothing",
        );
    }
    Ok(())
}

// Which rows a window gets, and their order, are not decided by a field read from a replica, a copy that may be old, nor
// by one that reaches only its owner: it is empty for the others, who would learn something of it from the rows, when
// they get any.
fn every_window_sees(prog: &Program, flow: &ast::Flow, view: &ast::View, name: &str, at: &Span) -> Result<()> {
    if let Some(owned) = view.owned.iter().find(|owned| owned.name == name)
        && !reaches_each_window(prog, flow, view, name)
    {
        return fail_help(
            at,
            format!(
                "{name} reaches only the window of {}, and which rows a window gets, and their order, would tell the others something of it",
                show_owned(owned)
            ),
            format!(
                "filter and sort by a field every window sees, or show the rows to those it reaches alone, {} in view {}",
                allow_for(owned),
                view.name
            ),
        );
    }
    if view.lookups.iter().any(|lookup| lookup.name == name) {
        return fail_help(
            at,
            format!("{name} is read from a copy that may be old, and a flow does not filter or sort by it"),
            "filter and sort by a field of the row",
        );
    }
    Ok(())
}

fn check_fors(ui: &[Ui], prog: &Program, found: &mut Found) {
    each_ui(ui, &mut |node| {
        let UiKind::For { head, .. } = &node.kind else { return };
        if head.source.is_some() {
            return;
        }
        let wrong = match prog.flow(&head.flow) {
            // How many arguments it takes is said with the kind of each.
            Some(_) => return,
            None if prog.shared.contains(&head.flow) => format!("for over {} needs a flow", head.flow),
            None => return found.push(prog.unknown("flow", &head.flow, &node.span, prog.flows.keys())),
        };
        found.err(&node.span, wrong, None);
    });
}

// The views a screen sees: those of the flows its template reads, in a `for`, a total, or a name. The template says
// what it reads, and a view's `allow` says who may read it, so `sees` is not written.
fn seen_views(prog: &Program, screen: &ast::Screen) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |view: &str| {
        if !out.iter().any(|one| one == view) {
            out.push(view.to_string());
        }
    };
    let mut bound: HashSet<&str> = screen.params.iter().map(|param| param.name.as_str()).collect();
    bound.extend(screen.locals.iter().chain(&screen.presence).filter_map(|stmt| match &stmt.kind {
        StmtKind::Local { name, .. } | StmtKind::Presence { name, .. } => Some(name.as_str()),
        _ => None,
    }));
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::For { head, .. } = &node.kind
            && head.source.is_none()
            && let Some(flow) = prog.flow(&head.flow)
        {
            add(&flow.view);
        }
    });
    walk_ui(&screen.ui, &mut |e| {
        let read = match &e.kind {
            ExprKind::Name(name) if !bound.contains(name.as_str()) => prog.flow(name),
            ExprKind::Rows { flow, .. } => prog.flow(flow),
            _ => None,
        };
        if let Some(flow) = read {
            add(&flow.view);
        }
    });
    out
}

// `open_orders.count(|o| o.paid)` on a screen: a sum, a count, or a mean of a flow is worked out on the
// server over every row of the flow that the window may see, and not only those in its window, and the window receives
// the one value and none of the rows. The node becomes a name the server fills. What it reads of a row is what the
// view shows and nothing personal, since the rows it counts are not all the window's own; and the rest of what it
// reads is the window's: its parameters, its locals, the shared names, and the caller, and not a row of a `for`
// around it, which the server does not walk.
fn totals(
    prog: &Program,
    screen: &str,
    ui: &mut [Ui],
    own: &HashSet<String>,
    window: &HashSet<String>,
    made: &mut Vec<Total>,
    found: &mut Found,
) {
    fn total(
        prog: &Program,
        screen: &str,
        e: &mut Expr,
        own: &HashSet<String>,
        window: &HashSet<String>,
        made: &mut Vec<Total>,
        found: &mut Found,
    ) {
        if let Some(of) = total_of(e)
            && let Some(flow) = match &of.rows.kind {
                ExprKind::Name(name) if !own.contains(name) => prog.flow(name).filter(|flow| flow.params.is_empty()),
                ExprKind::Rows { flow, .. } => prog.flow(flow),
                _ => None,
            }
        {
            found.attempt(check_total(prog, flow, &of, &e.span, window));
            let name = format!("{}#{screen}.{}", flow.name, made.len() + 1);
            let span = e.span.clone();
            let expr = std::mem::replace(e, Expr::new(span, ExprKind::Name(name.clone())));
            made.push(Total { name, screen: screen.to_string(), flow: flow.name.clone(), expr });
            return;
        }
        for child in children_mut(e) {
            total(prog, screen, child, own, window, made, found);
        }
    }
    for node in ui {
        for e in ui_exprs_mut(node) {
            total(prog, screen, e, own, window, made, found);
        }
        for block in inner_uis_mut(node) {
            totals(prog, screen, block, own, window, made, found);
        }
    }
}

fn check_total(prog: &Program, flow: &ast::Flow, of: &Totalled, at: &Span, window: &HashSet<String>) -> Result<()> {
    let what = format!("{} of {}", of.what.name(), flow.name);
    let Some(view) = prog.view(&flow.view) else { return Ok(()) };
    let Some(record) = prog.record(&view.of.name) else { return Ok(()) };
    let shown: HashSet<&str> = view
        .fields
        .iter()
        .map(|field| field.name.as_str())
        .chain(view.lookups.iter().map(|lookup| lookup.name.as_str()))
        .collect();
    let personal: HashSet<&str> =
        record.fields.iter().filter(|field| field.personal.is_some()).map(|field| field.name.as_str()).collect();
    let mut fielded: HashSet<u32> = HashSet::new();
    let mut found = Found::default();
    // Each part of it, and the names that are its own.
    let mut parts: Vec<(&Expr, BTreeSet<String>)> = Vec::new();
    for one in &of.parts {
        let Some((item, part)) = one.written() else {
            let example = format!("{}.{}(|row| row.field)", show_expr(of.rows), one.what.name());
            let wrong = format!("what a {what} reads of each row is written in it");
            return fail_help(&one.by.span, wrong, example);
        };
        let mut bound = BTreeSet::from([item.to_string()]);
        walk_expr(part, &mut |node| {
            match &node.kind {
                ExprKind::Is { pattern, .. } => bound.extend(pattern.named().cloned()),
                ExprKind::Match(one) => bound.extend(one.held.clone()),
                _ => {}
            }
            let ExprKind::Field { a, name, .. } = &node.kind else { return };
            // What a `map` made of a row was read there.
            if !one.is_row || !matches!(&a.kind, ExprKind::Name(n) if n == item) {
                return;
            }
            fielded.insert(a.id);
            let to_each = reaches_each_window(prog, flow, view, name);
            let tells = "would tell the window something of rows that are not its own";
            if !shown.contains(name.as_str()) {
                let wrong = format!("{name} is not in view {}, and a {what} reads what the view shows", view.name);
                found.err(&node.span, wrong, None);
            } else if personal.contains(name.as_str()) && !to_each {
                found.err(
                    &node.span,
                    format!("{name} is personal, and a {what} {tells}"),
                    Some("count a field that is not personal, or publish it with declassify in an effect".into()),
                );
            } else if let Some(owner) = view.owned.iter().find(|one| one.name == *name && !to_each) {
                let whom = show_owned(owner);
                let help =
                    format!("show the rows to those it reaches alone, {} in view {}", allow_for(owner), view.name);
                found.err(
                    &node.span,
                    format!("{name} reaches only the window of {whom}, and a {what} {tells}"),
                    Some(help),
                );
            }
        });
        walk_expr(part, &mut |node| {
            if let ExprKind::Name(n) = &node.kind
                && one.is_row
                && n == item
                && !fielded.contains(&node.id)
            {
                found.err(
                    &node.span,
                    format!("a {what} reads the fields of {item}, and not the whole row"),
                    Some(format!("{item}.field")),
                );
            }
        });
        parts.push((part, bound));
    }
    found.settle()?;
    let known = |name: &str| {
        window.contains(name) || name == "caller" || prog.shared.contains(name) || prog.tags.contains(name)
    };
    // What it reads that the server does not have of the window: a row it is drawn inside, or the rows of another flow.
    let given = children(of.rows).into_iter().map(|arg| (arg, BTreeSet::new()));
    for (part, bound) in given.chain(parts) {
        let mut other = free_names(part, &bound).into_iter().find(|name| !known(name));
        walk_expr(part, &mut |e| {
            if matches!(e.kind, ExprKind::Rows { .. }) || is_on_device(e) {
                other.get_or_insert_with(|| show_expr(e));
            }
        });
        if let Some(other) = other {
            return fail_help(
                at,
                format!("a {what} is worked out on the server for the window, and {other} is not the window's"),
                "read the screen's parameters, its locals, and the shared values, and not a row of a for around it",
            );
        }
    }
    Ok(())
}

/// What a screen reads of the server's state: the flows it names, the shared names in what it shows and in the actions
/// it sends, and the shared names that the pures it runs read. Of a shared record that it reads only as `config.fee`,
/// it reads those fields. The surface sends a window this, so a value that no screen reads, such as a code that an
/// `allow` compares with, never reaches one.
#[must_use]
pub fn screen_reads(prog: &Program, screen: &ast::Screen) -> Ordered<Option<Vec<String>>> {
    let mut reads: Ordered<Option<Vec<String>>> = Ordered::default();
    let whole = |reads: &mut Ordered<Option<Vec<String>>>, name: &str| reads.insert(name, None);
    let mut covered: HashSet<u32> = HashSet::new();
    let mut names: Vec<(u32, String)> = Vec::new();
    walk_ui(&screen.ui, &mut |e| {
        if let ExprKind::Field { a, name, .. } = &e.kind
            && let ExprKind::Name(root) = &a.kind
            && prog.shared.contains(root)
        {
            covered.insert(a.id);
            match reads.get_mut(root) {
                Some(None) => {}
                Some(Some(fields)) => {
                    if !fields.contains(name) {
                        fields.push(name.clone());
                    }
                }
                None => reads.insert(root.clone(), Some(vec![name.clone()])),
            }
        }
        if let ExprKind::Name(n) | ExprKind::Rows { flow: n, .. } = &e.kind {
            names.push((e.id, n.clone()));
        }
    });
    for (id, n) in names {
        if !covered.contains(&id) && (prog.shared.contains(&n) || prog.flows.contains(&n)) {
            whole(&mut reads, &n);
        }
    }
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::For { head, .. } = &node.kind
            && head.source.is_none()
        {
            whole(&mut reads, &head.flow);
        }
    });
    for pure in reachable_pures(prog, screen) {
        for name in pure_reads(prog, &pure) {
            whole(&mut reads, name);
        }
    }
    reads
}
