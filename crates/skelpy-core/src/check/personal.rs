//! What is personal is a field of a record, and a value of a record that holds one carries it. The type checker writes
//! on each field it reads the record it is read from, so the passes here that read it run after it and ask the record.

use super::declassify::{check_declassify, check_declassify_in};
use super::each::{Totalled, total_of};
use super::personal_effect::{check_effect, check_pure, check_steps};
use super::program::{Mode, Program, QueueNeed, Total};
use super::sent::Sent;
use super::typecheck::carries_personal;
use super::types::Whose;
use super::walk::{children, inner_blocks, walk_expr, walk_expr_mut, walk_stmts_mut};
use super::whose::{Items, Known};
use crate::errors::{Found, Result, Span, fail, fail_help};
use crate::syntax::ast::{self, Expr, ExprKind, ItemKind, Owned, Step, Stmt, StmtKind};
use crate::syntax::show::show_type;
use crate::text::own_name;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Whether the field `name` of the record `rec` is personal. Where the checker could not know the record (a value of
/// no known kind, as a field of an older record in a migrate), any record that declares a personal field of that name
/// counts, so that what is not known is taken as personal where that is the careful side.
#[must_use]
pub fn personal_access(prog: &Program, rec: Option<&str>, name: &str) -> bool {
    personal_of(prog, rec, name).unwrap_or_else(|| {
        prog.records.keys().any(|record| {
            prog.record(record)
                .expect("a record")
                .fields
                .iter()
                .any(|field| field.name == name && field.personal.is_some())
        })
    })
}

/// The same, none where the record is not known: a write is accepted into a personal field only when it is known to
/// be one.
#[must_use]
pub fn personal_of(prog: &Program, rec: Option<&str>, name: &str) -> Option<bool> {
    let record = prog.record(rec?)?;
    Some(record.fields.iter().any(|field| field.name == name && field.personal.is_some()))
}

/// What an effect holds of the people whose values it files, by the parameter or the name that names each: one person
/// at a time, so a `forget` of them waits for it.
#[must_use]
pub fn personal_locks(prog: &Program, effect: &ast::Effect) -> Vec<QueueNeed> {
    fn walk(stmts: &[Stmt], prog: &Program, needs: &mut Vec<QueueNeed>) {
        for stmt in stmts {
            if let StmtKind::Forget(subject) = &stmt.kind
                && let ExprKind::Name(n) = &subject.kind
            {
                needs.push(lock(n));
            }
            if let StmtKind::Write { path, expr, .. } = &stmt.kind {
                let index = path.steps.iter().find_map(|step| match step {
                    Step::Index(i) => Some(i),
                    Step::Field { .. } => None,
                });
                let field = path.steps.iter().find_map(|step| match step {
                    Step::Field { name, rec, .. } => Some((name, rec)),
                    Step::Index(_) => None,
                });
                let literal = match &expr.kind {
                    ExprKind::Record { name, .. } => prog.record(name),
                    _ => None,
                };
                let marked = field.is_some_and(|(name, rec)| personal_access(prog, rec.as_deref(), name))
                    || literal.is_some_and(|record| record.fields.iter().any(|field| field.personal.is_some()));
                if marked && let Some(ExprKind::Name(n)) = index.map(|index| &index.kind) {
                    needs.push(lock(n));
                }
            }
            for block in inner_blocks(stmt) {
                walk(block, prog, needs);
            }
        }
    }
    fn lock(param: &str) -> QueueNeed {
        QueueNeed {
            level: 1,
            key: format!("1:{param}"),
            name: param.to_string(),
            mode: Mode::Exclusive,
            param: Some(param.to_string()),
        }
    }
    let mut needs: Vec<QueueNeed> =
        effect.params.iter().filter_map(|param| param.personal.as_deref()).map(lock).collect();
    walk(&effect.body, prog, &mut needs);
    needs
}

/// The shortest time that a field an effect writes keeps a person's value, in it or in an effect it calls or sends to,
/// in milliseconds: what a message carries to it is kept in the log no longer. None when each is kept until forget.
#[must_use]
pub fn shortest_keep(prog: &Program, effect: &str) -> Option<i64> {
    fn walk(prog: &Program, name: &str, seen: &mut BTreeSet<String>, keep: &mut Option<i64>) {
        let Some(effect) = prog.effect(name).filter(|_| seen.insert(name.to_string())) else { return };
        let mut fields: Vec<(String, Option<String>)> = Vec::new();
        let mut records = |e: &Expr| {
            if let ExprKind::Record { name, .. } = &e.kind {
                fields.push((name.clone(), None));
            }
        };
        let mut called = Vec::new();
        super::walk::walk_stmts(&effect.body, &mut |e| {
            records(e);
            if let ExprKind::Call { name, .. } = &e.kind {
                called.push(name.clone());
            }
        });
        super::walk::each_stmt(&effect.body, &mut |stmt| match &stmt.kind {
            StmtKind::Write { path, .. } => {
                if let Some(Step::Field { name, rec: Some(rec), .. }) = path.steps.last() {
                    fields.push((rec.clone(), Some(name.clone())));
                }
            }
            StmtKind::Call { name, .. } => called.push(name.clone()),
            StmtKind::After(after) => {
                called.push(after.name.clone());
                called.extend(after.follows().map(|call| call.name.clone()));
            }
            _ => {}
        });
        for (record, field) in fields {
            let kept = prog.record(&record).into_iter().flat_map(|record| &record.fields);
            #[allow(clippy::cast_possible_truncation)]
            for ms in kept.filter(|one| field.as_ref().is_none_or(|name| one.name == *name)).filter_map(|one| one.keep)
            {
                *keep = Some(keep.map_or(ms as i64, |was| was.min(ms as i64)));
            }
        }
        for name in called {
            walk(prog, &name, seen, keep);
        }
    }
    let mut keep = None;
    walk(prog, effect, &mut BTreeSet::new(), &mut keep);
    keep
}

/// Whom a field a view gives to some people reaches, as the program writes it: `author`, or `course.teachers`.
#[must_use]
pub fn show_owned(owned: &Owned) -> String {
    match &owned.relation {
        Some(relation) => format!("{}.{}", owned.to, own_name(relation)),
        None => owned.to.clone(),
    }
}

/// What a view's `allow` says when each window that gets its rows is one a field of them reaches.
#[must_use]
pub fn allow_for(owned: &Owned) -> String {
    let whom = show_owned(owned);
    if owned.relation.is_some() { format!("allow caller in {whom}") } else { format!("allow caller == {whom}") }
}

/// Whether every window that a row of a flow reaches gets a field of it that its view shows to some, or a person's: the
/// view's `allow` lets no one else see the row, or the flow's `where` gives it to no one else. Then which rows a window
/// gets, and their order, tell it nothing that it does not read in them.
#[must_use]
pub fn reaches_each_window(prog: &Program, flow: &ast::Flow, view: &ast::View, field: &str) -> bool {
    let owned = view.owned.iter().find(|owned| owned.name == field);
    let record = prog.record(&view.of.name);
    let subject = record.and_then(|record| record.fields.iter().find(|one| one.name == field)?.personal.as_deref());
    let reaches =
        |who: &str| subject == Some(who) || owned.is_some_and(|owned| owned.relation.is_none() && owned.to == who);
    let one = |cond: &Expr| match &cond.kind {
        ExprKind::Binop { op, a, b } if op == "==" => match (&a.kind, &b.kind) {
            (ExprKind::Name(who), ExprKind::Name(other)) if other == "caller" => reaches(who),
            (ExprKind::Name(other), ExprKind::Name(who)) if other == "caller" => reaches(who),
            _ => false,
        },
        ExprKind::Related { who, row, relation, .. } => {
            matches!(&who.kind, ExprKind::Name(who) if who == "caller")
                && owned.is_some_and(|owned| {
                    owned.relation.as_ref() == Some(relation)
                        && matches!(&row.kind, ExprKind::Name(row) if *row == owned.to)
                })
        }
        _ => false,
    };
    [&view.allow, &flow.where_].into_iter().flatten().any(|cond| holds_only_where(cond, &one))
}

// Whether a condition holds only where one of its parts does of which `one` says so.
fn holds_only_where(cond: &Expr, one: &dyn Fn(&Expr) -> bool) -> bool {
    match &cond.kind {
        ExprKind::Binop { op, a, b } if op == "and" => holds_only_where(a, one) || holds_only_where(b, one),
        ExprKind::Binop { op, a, b } if op == "or" => holds_only_where(a, one) && holds_only_where(b, one),
        _ => one(cond),
    }
}

/// `note to author` in a view: the field reaches the window of the person the row's `author` names, and every other
/// window receives it empty, so a screen reads it as an Option. A personal field already reaches only its subject.
///
/// # Errors
///
/// The first field that names no one, or that would reach someone without a purpose.
pub fn check_owned(prog: &Program, view: &ast::View) -> Result<()> {
    let Some(record) = prog.record(&view.of.name) else { return Ok(()) };
    for owned in &view.owned {
        let Some(found) = record.fields.iter().find(|field| field.name == owned.name) else { continue };
        let span = &owned.span;
        let Some(to) = record.fields.iter().find(|field| field.name == owned.to) else {
            return Err(prog.not_a_field(&owned.to, record, span));
        };
        if let Some(relation) = &owned.relation {
            let of = prog.relations.get(relation).map_or("row", |relation| relation.record.as_str());
            if to.ty.name != "Id" {
                return fail(
                    span,
                    format!(
                        "{} reaches the people {} names, and {} is {}, not the Id of a {of}",
                        owned.name,
                        show_owned(owned),
                        owned.to,
                        show_type(&to.ty)
                    ),
                );
            }
        } else {
            if to.ty.name != "Id" {
                return fail(
                    span,
                    format!(
                        "{} reaches the window of the person {} names, an Id, and {} is {}",
                        owned.name,
                        owned.to,
                        owned.to,
                        show_type(&to.ty)
                    ),
                );
            }
            if owned.to == owned.name {
                return fail(
                    span,
                    format!("{} names the person it reaches, and is not hidden from the others", owned.name),
                );
            }
            if found.personal.as_deref() == Some(owned.to.as_str()) {
                return fail_help(
                    span,
                    format!("{} is personal, and reaches only the window of {} already", owned.name, owned.to),
                    owned.name.clone(),
                );
            }
        }
        // A person's value shown to someone else is shown for a reason, which the record of processing names with them;
        // the view says it, as each use of the field does.
        if let Some(subject) = &found.personal
            && found.purposes.as_ref().is_none_or(Vec::is_empty)
        {
            let whom = if owned.relation.is_some() {
                format!("the people {} names", show_owned(owned))
            } else {
                format!("the person {} names", owned.to)
            };
            return fail_help(
                span,
                format!(
                    "{} is personal data of {subject}, and is shown to {whom} only for a purpose it is kept for",
                    owned.name
                ),
                format!(
                    "personal {} of {subject}: {} for teaching, and view {}({}) for teaching",
                    owned.name,
                    show_type(&found.ty),
                    view.name,
                    view.of.name
                ),
            );
        }
    }
    Ok(())
}

/// Whose a value is, by its kind: the caller's own, someone else's, or no one's.
pub(super) fn whose(prog: &Program, e: &Expr) -> Option<Whose> {
    prog.types.get(&e.id).and_then(|t| t.marks.personal)
}

/// Whether a value holds a row with a person's field.
pub(super) fn carries(prog: &Program, e: &Expr) -> bool {
    prog.types.get(&e.id).is_some_and(|t| carries_personal(prog, t))
}

/// Checks what is done with a person's value: it is written into a field of theirs, sent only to an effect that files
/// it under them, never shown to a window but through a view, decides nothing that someone else learns it by, and is
/// published only as a total of many. And writes on each `declassify` the aggregate it publishes.
///
/// # Errors
///
/// The first thing done with a person's value that would let it reach someone else, or stay where forget cannot clear
/// it.
pub fn check_personal(prog: &mut Program) -> Result<()> {
    let mut published: HashMap<u32, Expr> = HashMap::new();
    {
        let prog = &*prog;
        let mut found = Found::default();
        for (name, at) in prog.records.iter() {
            let record = prog.record(name).expect("a record");
            for field in &record.fields {
                if let Some(of) = &field.personal
                    && !record.fields.iter().any(|other| other.name == *of)
                {
                    found.err(prog.span(*at), format!("personal of {of} is not a field of {}", record.name), None);
                }
            }
        }
        // Whose each value is follows from the records, so what they say of no one is said first.
        found.settle()?;
        // Each declaration is held to it by itself, and the first mistake of each is said.
        let mut found = Found::default();
        found.attempt(check_view_allows(prog));
        for (name, at) in prog.flows.iter() {
            found.attempt(check_flow(prog, prog.flow(name).expect("a flow"), prog.span(*at)));
        }
        for total in prog.totals.values() {
            found.attempt(check_total(prog, total));
        }
        for name in prog.records.keys() {
            found.attempt(check_steps(prog, name));
        }
        for name in prog.pures.keys() {
            let pure = prog.pure(name).expect("a pure");
            found.attempt(check_pure(prog, pure).and_then(|()| check_declassify_in(prog, pure, &mut published)));
        }
        let mut sent = Sent::new(prog);
        for name in prog.effects.keys() {
            let effect = prog.effect(name).expect("an effect");
            let held = check_effect(prog, effect).and_then(|()| sent.check(effect));
            found.attempt(held.and_then(|()| check_declassify(prog, effect, &mut published)));
        }
        found.settle()?;
    }
    for item in &mut prog.items {
        let mut publish = |e: &mut Expr| {
            if let Some(total) = published.get(&e.id)
                && let ExprKind::Declassify { expr: inner, .. } = &mut e.kind
            {
                **inner = total.clone();
            }
        };
        match &mut item.kind {
            ItemKind::Effect(effect) => walk_stmts_mut(&mut effect.body, &mut publish),
            ItemKind::Pure(pure) => walk_expr_mut(&mut pure.body, &mut publish),
            _ => {}
        }
    }
    Ok(())
}

// The first field of a record that an expression reads, in it or in a pure it calls, of which `hidden` holds, but for the
// reads of `known`, which may be made.
fn reads_field(
    prog: &Program,
    e: &Expr,
    record: &str,
    hidden: &dyn Fn(&str) -> bool,
    known: &HashSet<u32>,
    seen: &mut BTreeSet<String>,
) -> Option<String> {
    let mut found = None;
    let mut called = Vec::new();
    walk_expr(e, &mut |e| match &e.kind {
        ExprKind::Field { name, rec, .. }
            if rec.as_deref() == Some(record) && hidden(name) && !known.contains(&e.id) =>
        {
            found.get_or_insert_with(|| name.clone());
        }
        ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } if prog.pures.contains(name) => {
            called.push(name.clone());
        }
        _ => {}
    });
    for name in called {
        if found.is_none() && seen.insert(name.clone()) {
            found = prog.pure(&name).and_then(|pure| reads_field(prog, &pure.body, record, hidden, known, seen));
        }
    }
    found
}

// Which rows a window gets, and their order, tell it something of what a flow filters and sorts by: so neither reads
// what is personal, unless each window reads it in the rows it gets, as those of its own person, `where owner == caller`,
// nor, through a pure, what the view shows only to some.
fn check_flow(prog: &Program, flow: &ast::Flow, span: &Span) -> Result<()> {
    let Some(view) = prog.view(&flow.view) else { return Ok(()) };
    let Some(record) = prog.record(&view.of.name) else { return Ok(()) };
    // The fields of the row are names, and each personal one is of the person its field names.
    let personal =
        |field: &&ast::Field| field.personal.is_some() && !reaches_each_window(prog, flow, view, &field.name);
    let personal: Vec<&ast::Field> = record.fields.iter().filter(personal).collect();
    let mut known = Known::new(prog);
    for field in &record.fields {
        known.param(&field.name);
    }
    for field in &personal {
        known.personal_param(&field.name, field.personal.as_deref().unwrap_or_default());
    }
    for param in &flow.params {
        known.param(&param.name);
    }
    if let Some(where_) = &flow.where_ {
        known = known.asked(where_).yes;
    }
    let own = "or, for the rows of the window's own person, filter by them first: where owner == caller and ...";
    if let Some(ast::Named { name: sort, span }) = &flow.sort
        && let Some(field) = personal.iter().find(|field| field.name == *sort)
    {
        let e = Expr::new(span.clone(), ExprKind::Name(field.name.clone()));
        if !known.all_callers(&known.people(&e)) {
            return fail_help(
                span,
                format!("{sort} is personal, and the order of the rows would tell every window something of it"),
                format!("sort by a field that is not personal, {own}"),
            );
        }
    }
    let Some(where_) = &flow.where_ else { return Ok(()) };
    if whose(prog, where_).is_some() && !known.all_callers(&known.people(where_)) {
        let named = personal.iter().map(|field| field.name.as_str());
        let named: Vec<&str> = named.filter(|name| !flow.params.iter().any(|param| param.name == **name)).collect();
        let mut read = None;
        walk_expr(where_, &mut |e| {
            if read.is_none() && whose(prog, e).is_some() {
                read = match &e.kind {
                    ExprKind::Name(n) if named.contains(&n.as_str()) => Some(n.clone()),
                    ExprKind::Field { name, .. } => Some(name.clone()),
                    ExprKind::Call { name, .. } => Some(format!("what {name} reads")),
                    _ => None,
                };
            }
        });
        let read = read.unwrap_or_else(|| "what the where reads".into());
        return fail_help(
            span,
            format!("{read} is personal, and which rows a window gets would tell it something of it"),
            format!("filter by a field that is not personal, or in an effect behind its allow, {own}"),
        );
    }
    let owned = |name: &str| view.owned.iter().any(|one| one.name == name);
    // A pure that reads the field finds the row it reads it in, which may be one this window does not get.
    if let Some(name) = reads_field(prog, where_, &record.name, &owned, &HashSet::new(), &mut BTreeSet::new()) {
        let whom = show_owned(view.owned.iter().find(|one| one.name == name).expect("an owned field"));
        return fail_help(
            span,
            format!(
                "{name} reaches only the window of {whom}, and which rows a window gets, and their order, would tell the others something of it"
            ),
            "filter and sort by a field every window sees",
        );
    }
    Ok(())
}

// The row that a total reads, which no program names.
const ROW: &str = "|row|";

// A total of a flow counts rows that are not all the window's own, and what it reads of its row was held to what the view
// shows them all (`screen::check_total`). What it reads elsewhere, through a pure or in a row it finds, is held to the same:
// nothing that is a person's but the caller's own, nor what the view shows only to some.
fn check_total(prog: &Program, total: &Total) -> Result<()> {
    let Some(Totalled { what, parts, .. }) = total_of(&total.expr) else { return Ok(()) };
    let Some(flow) = prog.flow(&total.flow) else { return Ok(()) };
    let Some(view) = prog.view(&flow.view) else { return Ok(()) };
    let what = format!("{} of {}", what.name(), total.flow);
    let mut known = Known::new(prog);
    known.param(ROW);
    for field in view.fields.iter().filter(|field| reaches_each_window(prog, flow, view, &field.name)) {
        known.opens(ROW, &field.name);
    }
    let mut rows = Items::of_rows(known, ROW);
    let owned = |name: &str| view.owned.iter().any(|one| one.name == name);
    for one in parts {
        let Some((item, part)) = one.written() else { continue };
        let known = rows.inside(item);
        if !known.all_callers(&known.people(part))
            && let Some((e, read)) = personal_part(prog, part)
        {
            return fail_help(
                &e.span,
                format!(
                    "{read} is personal, and a {what} would tell the window something of rows that are not its own"
                ),
                "count a field that is not personal, or publish it with declassify in an effect",
            );
        }
        let mut open: HashSet<u32> = HashSet::new();
        known.each(part, &mut |e, known| {
            if known.is_open(e) {
                open.insert(e.id);
            }
        });
        rows.go_on(one.what, item, part);
        if let Some(name) = reads_field(prog, part, &view.of.name, &owned, &open, &mut BTreeSet::new()) {
            let whom = show_owned(view.owned.iter().find(|one| one.name == name).expect("an owned field"));
            return fail_help(
                &part.span,
                format!(
                    "{name} reaches only the window of {whom}, and a {what} would tell the window something of rows that are not its own"
                ),
                "count a field every window sees",
            );
        }
    }
    Ok(())
}

// The part of an expression that reads what is personal, and not each expression around it; and how a mistake names it.
fn personal_part<'a>(prog: &Program, e: &'a Expr) -> Option<(&'a Expr, String)> {
    whose(prog, e)?;
    if let Some(part) = children(e).into_iter().find_map(|child| personal_part(prog, child)) {
        return Some(part);
    }
    let read = match &e.kind {
        ExprKind::Name(shown) | ExprKind::Field { name: shown, .. } => shown.clone(),
        ExprKind::Call { name, .. } => format!("what {name} reads"),
        _ => "a value that holds something personal".into(),
    };
    Some((e, read))
}

// Who may see a row is not decided by what is personal in it, since the answer is seen by whoever asks, nor by what a
// view shows only to some. In the allow of a view or a message the row's fields are names, and a field read from a
// value, in the allow or in a pure it calls, is read by its record.
fn check_view_allows(prog: &Program) -> Result<()> {
    let views = prog.views.keys().filter_map(|name| prog.view(name));
    let views = views.map(|view| (&view.name, &view.of.name, view.allow.as_ref(), view.owned.as_slice()));
    let messages = prog.messages.keys().filter_map(|name| prog.message(name));
    let messages = messages.map(|message| (&message.name, &message.of.name, message.allow.as_ref(), &[] as &[Owned]));
    for (name, of, allow, owned) in views.chain(messages) {
        let (Some(record), Some(allow)) = (prog.record(of), allow) else { continue };
        let help = "decide who may see a row by its owner, such as owner == caller";
        if let Some((e, read)) = personal_part(prog, allow) {
            return fail_help(&e.span, format!("the allow of {name} reads {read}, which is personal"), help);
        }
        let hidden = |name: &str| owned.iter().any(|one| one.name == name);
        let mut read = reads_field(prog, allow, &record.name, &hidden, &HashSet::new(), &mut BTreeSet::new());
        walk_expr(allow, &mut |e| {
            if let ExprKind::Name(n) = &e.kind
                && hidden(n)
            {
                read.get_or_insert_with(|| n.clone());
            }
        });
        if let Some(field) = read {
            let whom = show_owned(owned.iter().find(|one| one.name == field).expect("an owned field"));
            return fail_help(
                &allow.span,
                format!("the allow of {name} reads {field}, which reaches only the window of {whom}"),
                help,
            );
        }
    }
    Ok(())
}
