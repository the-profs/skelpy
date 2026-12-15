//! A replica is a copy of a shared value that may be old: `replica listed of price`. That it is never mixed with the
//! value it copies is a rule of its kind, `Replica[T]`, which the type checker keeps. What is here is what an effect
//! says it reads of one, and what a view reads of one.

use super::program::Program;
use super::pure::pure_reads;
use super::walk::{each_stmt, walk_stmts};
use crate::errors::{Result, Span, fail, fail_help};
use crate::syntax::ast::{self, ExprKind, StmtKind};
use crate::syntax::show::show_expr;
use std::collections::{BTreeSet, HashSet};

/// `reads catalog[product]`: an effect says what it reads of a replica, which may be old, and which row, so the map and
/// the log say it, and a reader of the effect knows that what it read was a copy. A replica the effect writes itself is
/// current to it, and is not said. What a pure it calls reads of one is read whole.
///
/// # Errors
///
/// A read of a replica the effect does not say, or one it says and does not make.
pub fn check_reads(prog: &Program, effect: &ast::Effect) -> Result<()> {
    let replica = |name: &str| prog.shared_of(name).is_some_and(|shared| shared.replica_of.is_some());
    for read in &effect.reads {
        let Some(shared) = prog.shared_of(&read.name) else {
            return fail(&read.span, format!("unknown shared {}", read.name));
        };
        if shared.replica_of.is_none() {
            return fail_help(
                &read.span,
                format!("{} is not a replica: an effect reads it as it is now", read.name),
                format!(
                    "read a copy that may be old, replica copy of {0}, or read {0} itself without reads",
                    read.name
                ),
            );
        }
        if let Some(key) = &read.key
            && !matches!(&key.kind, ExprKind::Name(n) if n == "caller" || effect.params.iter().any(|param| param.name == *n))
        {
            return fail(
                &key.span,
                format!(
                    "reads {}[...] names its row by caller or a parameter, known before the effect runs",
                    read.name
                ),
            );
        }
    }
    let mut written = HashSet::new();
    each_stmt(&effect.body, &mut |stmt| {
        if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
            written.insert(path.root.clone());
        }
    });
    // What the body reads of each replica: a row, by the text of its key, or all of it.
    let mut rows: Vec<(String, String, Span)> = Vec::new();
    let mut whole: Vec<(String, Span)> = Vec::new();
    let mut keyed: HashSet<u32> = HashSet::new();
    walk_stmts(&effect.body, &mut |e| {
        match &e.kind {
            ExprKind::Index { a, i } if matches!(&a.kind, ExprKind::Name(n) if replica(n) && !written.contains(n)) => {
                let ExprKind::Name(n) = &a.kind else { unreachable!() };
                rows.push((n.clone(), show_expr(i), e.span.clone()));
                keyed.insert(a.id);
            }
            ExprKind::Name(n) if replica(n) && !written.contains(n) && !keyed.contains(&e.id) => {
                whole.push((n.clone(), e.span.clone()));
            }
            _ => {}
        }
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            for read in pure_reads(prog, name, &mut BTreeSet::new()) {
                if replica(&read) && !written.contains(&read) {
                    whole.push((read, e.span.clone()));
                }
            }
        }
    });
    let mut used: HashSet<usize> = HashSet::new();
    let said = |name: &str, key: Option<&str>| -> Option<usize> {
        effect.reads.iter().position(|read| read.name == name && read.key.is_none()).or_else(|| {
            let key = key?;
            effect
                .reads
                .iter()
                .position(|read| read.name == name && read.key.as_ref().is_some_and(|said| show_expr(said) == key))
        })
    };
    let name = &effect.name;
    for (replica, key, span) in &rows {
        let Some(read) = said(replica, Some(key)) else {
            return fail_help(
                span,
                format!("effect {name} reads {replica}[{key}], a copy that may be old, and does not say it"),
                format!("effect {name}(...) reads {replica}[{key}]"),
            );
        };
        used.insert(read);
    }
    for (replica, span) in &whole {
        let Some(read) = said(replica, None) else {
            return fail_help(
                span,
                format!("effect {name} reads {replica}, a copy that may be old, and does not say it"),
                format!("effect {name}(...) reads {replica}"),
            );
        };
        used.insert(read);
    }
    for (index, read) in effect.reads.iter().enumerate() {
        if !used.contains(&index) {
            let key = read.key.as_ref().map(|key| format!("[{}]", show_expr(key))).unwrap_or_default();
            return fail_help(
                &read.span,
                format!("effect {name} says it reads {}{key}, and does not read it", read.name),
                "take the reads away",
            );
        }
    }
    Ok(())
}

/// The record of a replica's rows, as the replica or what it copies says it: `shared products: List[Product]`.
#[must_use]
pub fn replica_record(prog: &Program, name: &str) -> Option<String> {
    let replica = prog.shared_of(name)?;
    let said = replica.ty.as_ref().or_else(|| prog.shared_of(replica.replica_of.as_ref()?)?.ty.as_ref())?;
    let arg = said.arg.as_ref().filter(|_| said.name == "List")?;
    prog.records.contains(&arg.name).then(|| arg.name.clone())
}

/// `title = catalog[course].title` in a view: a window is sent the field of a row of a replica, a copy that may be old,
/// beside the row it sees. The row is found by a field the view shows, so the window learns nothing of what it hides,
/// and what is sent is what every window may see of the replica's row: a field that a view of its record shows to
/// anyone.
///
/// # Errors
///
/// The first lookup that does not hold.
pub fn check_lookups(prog: &Program, view: &ast::View) -> Result<()> {
    let Some(record) = prog.record(&view.of) else { return Ok(()) };
    for lookup in &view.lookups {
        let span = &lookup.span;
        let Some(shared) = prog.shared_of(&lookup.replica) else {
            return fail(span, format!("unknown shared {}", lookup.replica));
        };
        let Some(source) = &shared.replica_of else {
            return fail_help(
                span,
                format!("{} is not a replica: a view reads a row of a copy that may be old", lookup.replica),
                format!("replica copy of {}, written by the effects that keep it", lookup.replica),
            );
        };
        if record.fields.iter().any(|field| field.name == lookup.name) {
            return fail(
                span,
                format!(
                    "{} is a field of {}, and a field read from a replica takes another name",
                    lookup.name, record.name
                ),
            );
        }
        let Some(key) = record.fields.iter().find(|field| field.name == lookup.key) else {
            return fail(span, format!("{} is not a field of {}", lookup.key, record.name));
        };
        if !view.fields.contains(&lookup.key) {
            return fail_help(
                span,
                format!(
                    "{} is not in view {}, and a row of {} is found by a field the view shows",
                    lookup.key, view.name, lookup.replica
                ),
                format!("show {} in {}", lookup.key, view.name),
            );
        }
        if key.personal.is_some() {
            return fail(
                span,
                format!("{} is personal, and the row read by it would tell every window something of it", lookup.key),
            );
        }
        if key.ty.name != "Id" {
            return fail(
                span,
                format!("{} is read by the id of a row, an Id, and {} is {}", lookup.replica, lookup.key, key.ty.name),
            );
        }
        let Some(rows) = replica_record(prog, &lookup.replica) else {
            return fail_help(
                span,
                format!("{} does not say what its rows are", lookup.replica),
                format!("shared {source}: List[Row] = []"),
            );
        };
        let Some(found) = prog.record(&rows).expect("a record").fields.iter().find(|field| field.name == lookup.field)
        else {
            return fail(span, format!("{} is not a field of {rows}", lookup.field));
        };
        let open = prog.views.keys().map(|name| prog.view(name).expect("a view")).any(|other| {
            other.of == rows
                && other.fields.contains(&lookup.field)
                && matches!(other.allow.as_ref().map(|allow| &allow.kind), Some(ExprKind::Name(n)) if n == "anyone")
        });
        if found.personal.is_some() || !open {
            return fail_help(
                span,
                format!(
                    "{} of {rows} is not shown to anyone, and {} would show it to whoever sees a row",
                    lookup.field, view.name
                ),
                format!("show {} in a view of {rows} that allows anyone", lookup.field),
            );
        }
    }
    Ok(())
}
