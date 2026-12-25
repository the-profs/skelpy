//! What a screen reads: the views it sees, by the flows its template reads; the fields those views hide, which it does
//! not read; the totals the server works out for it; and what of the server's state a window is sent for it. And a
//! flow: what it filters and sorts by.

use super::draws::check_draws;
use super::effects::reachable_pures;
use super::expr::reject_of_an_effect;
use super::given::Said;
use super::library::is_asked;
use super::personal::show_owned;
use super::program::{Program, Total};
use super::pure::pure_reads;
use super::walk::{children_mut, each_ui, free_names, free_places, inner_uis_mut, ui_exprs_mut, walk_expr, walk_ui};
use crate::bounds::FLOW_ROWS_MOST;
use crate::errors::{Result, fail, fail_help};
use crate::ordered::Ordered;
use crate::syntax::ast::{self, Aggregate, Expr, ExprKind, ItemKind, Stmt, StmtKind, TUPLE, Ui, UiKind};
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

fn first_of(found: &mut Result<()>, check: impl FnOnce() -> Result<()>) {
    if found.is_ok() {
        *found = check();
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
/// The first thing it reads that a window is not sent.
pub fn check_screen(prog: &mut Program, at: usize) -> Result<()> {
    let sees = seen_views(prog, screen_of(prog, at));
    screen_of_mut(prog, at).sees = sees;
    let screen = screen_of(prog, at);
    let hidden = hidden_fields(screen, prog, &prog.items[at].span)?;
    // A bare name that the screen binds itself is not a read of a hidden field.
    let mut own: HashSet<String> = screen.params.iter().map(|param| param.name.clone()).collect();
    own.extend(
        screen.locals.iter().chain(&screen.presence).chain(&screen.own).filter_map(bound_name).map(str::to_string),
    );
    // What the window itself holds, without the rows of its loops.
    let window = own.clone();
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::For { head, .. } = &node.kind {
            own.insert(head.item.clone());
        }
    });
    let mut found = Ok(());
    for stmt in screen.locals.iter().chain(&screen.presence).chain(&screen.own) {
        if let StmtKind::Local { expr, .. } | StmtKind::Presence { expr, .. } | StmtKind::Own { expr, .. } = &stmt.kind
        {
            walk_expr(expr, &mut |e| first_of(&mut found, || reject_of_an_effect(prog, e)));
        }
    }
    if let Some(allow) = &screen.allow {
        walk_expr(allow, &mut |e| first_of(&mut found, || reject_of_an_effect(prog, e)));
    }
    found?;
    check_fors(&screen.ui, prog)?;
    check_draws(prog, &screen.ui)?;
    // A total is the server's, so the flow it counts is not sent for it.
    let name = screen.name.clone();
    let mut ui = std::mem::take(&mut screen_of_mut(prog, at).ui);
    let mut made = Vec::new();
    let counted = totals(prog, &name, &mut ui, &own, &window, &mut made);
    screen_of_mut(prog, at).ui = ui;
    counted?;
    for total in made {
        prog.totals.insert(total.name.clone(), total);
    }
    let reads = screen_reads(prog, screen_of(prog, at));
    prog.reads.insert(name, reads);
    let screen = screen_of(prog, at);
    let mut found = Ok(());
    walk_ui(&screen.ui, &mut |e| first_of(&mut found, || read_in_screen(prog, e, &own, &hidden)));
    found?;
    for stmt in &screen.presence {
        if let StmtKind::Presence { name, .. } = &stmt.kind
            && prog.shared.contains(name)
        {
            return fail(&stmt.span, "presence cannot use a shared name");
        }
    }
    Ok(())
}

fn read_in_screen(prog: &Program, e: &Expr, own: &HashSet<String>, hidden: &HashSet<String>) -> Result<()> {
    reject_of_an_effect(prog, e)?;
    let shown = match &e.kind {
        ExprKind::Field { name, .. } => Some(name),
        ExprKind::Name(n) if !own.contains(n) => Some(n),
        _ => None,
    };
    if let Some(shown) = shown
        && hidden.contains(shown)
    {
        return fail(&e.span, format!("{shown} is not in the views this screen sees"));
    }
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
        ExprKind::Call { name, .. } if prog.pures.contains(name) => {
            match pure_reads(prog, name).iter().find(|read| prog.is_collection(read)) {
                Some(read) => fail_help(
                    &e.span,
                    format!("{name} reads {read}, a collection, and a screen reads its rows through a flow"),
                    "pass the pure the rows of a flow, or keep a total that an effect writes",
                ),
                None => Ok(()),
            }
        }
        ExprKind::Preview { name, .. } => {
            if !prog.pures.contains(name) {
                return fail(&e.span, format!("unknown pure {name}"));
            }
            if prog.server_pures.contains(name) {
                return fail(&e.span, format!("preview {name} reads data the screen does not have"));
            }
            Ok(())
        }
        _ => Ok(()),
    }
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
        return Err(prog.unknown_shared(&flow.collection, span));
    }
    let Some(view) = prog.view(&flow.view) else {
        if prog.messages.contains(&flow.view) {
            return fail(span, format!("{} is a message, not a view", flow.view));
        }
        return fail(span, format!("unknown view {}", flow.view));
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
    let shown: HashSet<&str> = view.fields.iter().map(String::as_str).collect();
    // A field read from a replica is a copy that may be old, and which rows a window gets is not decided by one.
    let copied: HashSet<&str> = view.lookups.iter().map(|lookup| lookup.name.as_str()).collect();
    let old = |name: &str| {
        fail_help(
            span,
            format!("{name} is read from a copy that may be old, and a flow does not filter or sort by it"),
            "filter and sort by a field of the row",
        )
    };
    if let Some(sort) = &flow.sort
        && copied.contains(sort.as_str())
    {
        return old(sort);
    }
    // A field that reaches only its owner is empty for the others, who would learn something of it from the rows.
    let owned = |name: &str| view.owned.iter().find(|item| item.name == name);
    let mine = |name: &str| {
        let whom = show_owned(owned(name).expect("an owned field"));
        fail_help(
            span,
            format!(
                "{name} reaches only the window of {whom}, and which rows a window gets, and their order, would tell the others something of it"
            ),
            "filter and sort by a field every window sees",
        )
    };
    if let Some(sort) = &flow.sort
        && owned(sort).is_some()
    {
        return mine(sort);
    }
    let names_in = |pred: &dyn Fn(&str) -> bool| -> Option<String> {
        let mut first = None;
        if let Some(where_) = &flow.where_ {
            walk_expr(where_, &mut |e| {
                if first.is_none()
                    && let ExprKind::Name(n) = &e.kind
                    && pred(n)
                    && !param(n)
                {
                    first = Some(n.clone());
                }
            });
        }
        first
    };
    if let Some(name) = names_in(&|n| owned(n).is_some()) {
        return mine(&name);
    }
    if let Some(name) = names_in(&|n| copied.contains(n) && !fields.contains(n)) {
        return old(&name);
    }
    if let (Some(sort), Some(record)) = (&flow.sort, record)
        && !fields.contains(sort.as_str())
    {
        return fail(span, format!("{sort} is not a field of {}", record.name));
    }
    if let Some(sort) = &flow.sort
        && !shown.contains(sort.as_str())
    {
        return fail(span, format!("{sort} is not in view {}, and a flow sorts by what its view shows", view.name));
    }
    if let Some(sort) = &flow.sort
        && let Some(record) = record
        && let Some(field) = record.fields.iter().find(|field| field.name == *sort)
    {
        let used = Said::new(&view.of).used(&record.kinds);
        let said = used.place(&field.ty);
        if !has_order(prog, said) {
            return fail_help(
                span,
                format!("{sort} is {}, which has no order to sort by", said.shown()),
                "sort by a number, a time, an amount, a Text, a Bool, an Id, or a tag that holds nothing",
            );
        }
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
    if let Some((n, at)) = free_places(where_, &BTreeSet::new()).into_iter().find(|(n, _)| !known(n)) {
        return fail(at, format!("{n} is not in scope for this flow"));
    }
    let mut found = Ok(());
    walk_expr(where_, &mut |e| {
        let ExprKind::Name(n) = &e.kind else { return };
        first_of(&mut found, || {
            if fields.contains(n.as_str()) && !shown.contains(n.as_str()) && !own.contains(&e.id) && !param(n) {
                return fail_help(
                    &e.span,
                    format!("{n} is not in view {}, and a flow filters by what its view shows", view.name),
                    "a filter on what the view hides belongs to an effect, behind its allow",
                );
            }
            Ok(())
        });
    });
    found
}

fn check_fors(ui: &[Ui], prog: &Program) -> Result<()> {
    let mut found = Ok(());
    each_ui(ui, &mut |node| {
        let UiKind::For { head, .. } = &node.kind else { return };
        first_of(&mut found, || {
            if head.source.is_some() {
                return Ok(());
            }
            let Some(flow) = prog.flow(&head.flow) else {
                if prog.shared.contains(&head.flow) {
                    return fail(&node.span, format!("for over {} needs a flow", head.flow));
                }
                return fail(&node.span, format!("unknown flow {}", head.flow));
            };
            if head.args.len() != flow.params.len() {
                return fail(&node.span, format!("flow {} takes {} arguments", flow.name, flow.params.len()));
            }
            Ok(())
        });
    });
    found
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
        if let ExprKind::Name(n) = &e.kind
            && !bound.contains(n.as_str())
            && let Some(flow) = prog.flow(n)
        {
            add(&flow.view);
        }
    });
    out
}

fn hidden_fields(screen: &ast::Screen, prog: &Program, span: &crate::errors::Span) -> Result<HashSet<String>> {
    let mut hidden = HashSet::new();
    let mut allowed = HashSet::new();
    for see in &screen.sees {
        let Some(view) = prog.view(see) else { return fail(span, format!("unknown view {see}")) };
        allowed.extend(view.fields.iter().cloned());
        let Some(record) = prog.record(&view.of.name) else { continue };
        for field in &record.fields {
            if !view.fields.contains(&field.name) {
                hidden.insert(field.name.clone());
            }
        }
    }
    hidden.retain(|name| !allowed.contains(name));
    Ok(hidden)
}

// `count(open_orders) { o in true where o.paid }` on a screen: a sum, a count, or a mean of a flow is worked out on the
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
) -> Result<()> {
    fn total(
        prog: &Program,
        screen: &str,
        e: &mut Expr,
        own: &HashSet<String>,
        window: &HashSet<String>,
        made: &mut Vec<Total>,
    ) -> Result<()> {
        if let ExprKind::Map { agg: Some(agg @ (Aggregate::Sum | Aggregate::Count | Aggregate::Mean)), list, .. } =
            &e.kind
            && let ExprKind::Name(n) = &list.kind
            && !own.contains(n)
            && let Some(flow) = prog.flow(n)
        {
            check_total(prog, flow, *agg, e, window)?;
            let name = format!("{}#{screen}.{}", flow.name, made.len() + 1);
            let span = e.span.clone();
            let expr = std::mem::replace(e, Expr::new(span, ExprKind::Name(name.clone())));
            made.push(Total { name, screen: screen.to_string(), flow: flow.name.clone(), expr });
            return Ok(());
        }
        for child in children_mut(e) {
            total(prog, screen, child, own, window, made)?;
        }
        Ok(())
    }
    for node in ui {
        for e in ui_exprs_mut(node) {
            total(prog, screen, e, own, window, made)?;
        }
        for block in inner_uis_mut(node) {
            totals(prog, screen, block, own, window, made)?;
        }
    }
    Ok(())
}

fn check_total(prog: &Program, flow: &ast::Flow, agg: Aggregate, e: &Expr, window: &HashSet<String>) -> Result<()> {
    let ExprKind::Map { item, body, where_, .. } = &e.kind else { unreachable!() };
    let what = format!("{} of {}", agg.name(), flow.name);
    if !flow.params.is_empty() {
        return fail_help(
            &e.span,
            format!("a {what} is worked out for the window, and {} takes parameters", flow.name),
            "a flow without parameters reads the screen's own names in its where",
        );
    }
    let Some(view) = prog.view(&flow.view) else { return Ok(()) };
    let Some(record) = prog.record(&view.of.name) else { return Ok(()) };
    let shown: HashSet<&str> =
        view.fields.iter().map(String::as_str).chain(view.lookups.iter().map(|lookup| lookup.name.as_str())).collect();
    let personal: HashSet<&str> =
        record.fields.iter().filter(|field| field.personal.is_some()).map(|field| field.name.as_str()).collect();
    let parts: Vec<&Expr> = std::iter::once(body.as_ref()).chain(where_.as_deref()).collect();
    let mut fielded: HashSet<u32> = HashSet::new();
    let mut bound: BTreeSet<String> = BTreeSet::from([item.clone()]);
    for part in &parts {
        let mut found = Ok(());
        walk_expr(part, &mut |node| {
            match &node.kind {
                ExprKind::Is { pattern, .. } => bound.extend(pattern.named().cloned()),
                ExprKind::Match(one) => bound.extend(one.held.clone()),
                _ => {}
            }
            let ExprKind::Field { a, name, .. } = &node.kind else { return };
            if !matches!(&a.kind, ExprKind::Name(n) if n == item) {
                return;
            }
            fielded.insert(a.id);
            first_of(&mut found, || {
                if !shown.contains(name.as_str()) {
                    return fail(
                        &node.span,
                        format!("{name} is not in view {}, and a {what} reads what the view shows", view.name),
                    );
                }
                if personal.contains(name.as_str()) {
                    return fail_help(
                        &node.span,
                        format!(
                            "{name} is personal, and a {what} would tell the window something of rows that are not its own"
                        ),
                        "count a field that is not personal, or publish it with declassify in an effect",
                    );
                }
                if let Some(owner) = view.owned.iter().find(|one| one.name == *name) {
                    return fail(
                        &node.span,
                        format!(
                            "{name} reaches only the window of {}, and a {what} would tell the window something of rows that are not its own",
                            show_owned(owner)
                        ),
                    );
                }
                Ok(())
            });
        });
        found?;
        let mut found = Ok(());
        walk_expr(part, &mut |node| {
            if let ExprKind::Name(n) = &node.kind
                && n == item
                && !fielded.contains(&node.id)
            {
                first_of(&mut found, || {
                    fail_help(
                        &node.span,
                        format!("a {what} reads the fields of {item}, and not the whole row"),
                        format!("{item}.field"),
                    )
                });
            }
        });
        found?;
    }
    for part in &parts {
        for name in free_names(part, &bound) {
            let known =
                window.contains(&name) || name == "caller" || prog.shared.contains(&name) || prog.tags.contains(&name);
            if !known {
                return fail_help(
                    &e.span,
                    format!("a {what} is worked out on the server for the window, and {name} is not the window's"),
                    "read the screen's parameters, its locals, and the shared values, and not a row of a for around it",
                );
            }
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
        if let ExprKind::Name(n) = &e.kind {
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
