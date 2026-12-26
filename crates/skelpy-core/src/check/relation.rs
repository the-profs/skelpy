//! Relations: who a row of one collection ties to a row of another (docs/design/relations.md).
//!
//! `relation members of Project in memberships by project` says that a row of `memberships` ties its `person` to the
//! Project its `project` names, with its `role` when it has one. `who in row.members as Owner` reads them: this pass
//! checks the declarations and writes, on each such expression, the collection it reads and the field that names the
//! row, so that what reads a collection sees it as any read of one. The kinds are checked with the others.

use super::program::{Program, Relation};
use super::walk::{each_stmt, walk_expr, walk_item_mut};
use crate::errors::{Found, Result, Span};
use crate::syntax::ast::{self, Expr, ExprKind, ItemKind, StmtKind};
use crate::syntax::show::{asked_of, show_expr, show_type};
use crate::text::own_name;
use std::collections::BTreeSet;

/// The record a collection keeps, when it is a collection of records and not a replica.
fn rows_of<'a>(prog: &'a Program, collection: &str) -> Option<&'a ast::Record> {
    let shared = prog.shared_of(collection)?;
    if shared.replica_of.is_some() {
        return None;
    }
    let ty = shared.ty.as_ref().filter(|ty| ty.name == "List")?;
    prog.record(&ty.args.first()?.name)
}

/// Checks the relations, keeps them, and says on each read of one what it reads.
///
/// # Errors
///
/// Every mistake of the relations and of their reads.
#[allow(clippy::too_many_lines)]
pub fn settle_relations(prog: &mut Program) -> Result<()> {
    let mut found = Found::default();
    let mut kept = Vec::new();
    for item in &prog.items {
        let ItemKind::Relation { name, record, collection, by, across } = &item.kind else { continue };
        let span = &item.span;
        if prog.record(record).is_none() {
            found.err(
                span,
                format!("{record} is not a record, and a relation ties people to the rows of one"),
                Some(format!("relation {} of Project in memberships by project", own_name(name))),
            );
            continue;
        }
        let shared_list = prog.shared_of(collection).is_some();
        let Some(rows) = rows_of(prog, collection).filter(|_| shared_list) else {
            found.err(
                span,
                format!("{collection} is not a collection of records, and a relation's rows are kept in one"),
                Some(format!("shared {collection}: List[Membership] = []")),
            );
            continue;
        };
        let field_of = |name: &str| rows.fields.iter().find(|field| field.name == name);
        if field_of("person").is_none_or(|field| field.ty.name != "Id") {
            found.err(
                span,
                format!("{} says who a row ties by person: Id, which it does not have", rows.name),
                Some(format!("add person: Id to record {}", rows.name)),
            );
        }
        if field_of(by).is_none_or(|field| field.ty.name != "Id") {
            found.err(
                span,
                format!(
                    "{} names the {} a row ties to by {by}: Id, which it does not have",
                    rows.name,
                    own_name(record)
                ),
                Some(format!("add {by}: Id to record {}", rows.name)),
            );
        }
        let role = field_of("role");
        if let Some(role) = role
            && !prog.is_plain(&role.ty.name)
        {
            let at = role.span.clone().unwrap_or_else(|| span.clone());
            found.err(
                &at,
                format!(
                    "role is what a row of {collection} lets its person do, and it is one of an enum whose tags hold nothing, not {}",
                    show_type(&role.ty)
                ),
                Some("enum Role { Owner Editor Reader }".into()),
            );
        }
        for field in [field_of("person"), field_of(by), role].into_iter().flatten() {
            if field.personal.is_some() {
                let at = field.span.clone().unwrap_or_else(|| span.clone());
                found.err(
                    &at,
                    format!("{} is personal, and who may read a row is not a person's to forget", field.name),
                    Some(format!("keep {} a field that is not personal", field.name)),
                );
            }
        }
        if *across {
            match &prog.tenant {
                None => found.err(span, "across tenants is for a program that keeps organisations apart", Some("remove across tenants".into())),
                Some(tenant) if !tenant.scoped.contains(collection) => found.err(
                    span,
                    format!("{collection} is not kept by an organisation, and a relation across organisations ties a guest to a row of one"),
                    Some(format!("keep {collection} a collection of an organisation's rows")),
                ),
                Some(_) => {}
            }
        }
        if prog.relations.contains(name) || kept.iter().any(|one: &Relation| one.name == *name) {
            continue;
        }
        kept.push(Relation {
            name: name.clone(),
            record: record.clone(),
            collection: collection.clone(),
            by: by.clone(),
            role: role.map(|_| "role".to_string()),
            across: *across,
            span: span.clone(),
        });
    }
    for relation in kept {
        prog.relations.insert(relation.name.clone(), relation);
    }

    // `p.members` names a relation of its file, or of another by its last part when one relation has it.
    let relations = prog.relations.clone();
    let find = |found: &mut Found, name: &str, span: &Span, has: Option<&str>| -> Option<Relation> {
        if let Some(own) = relations.get(name) {
            return Some(own.clone());
        }
        let named: Vec<&Relation> =
            relations.values().filter(|relation| own_name(&relation.name) == own_name(name)).collect();
        match named.len() {
            1 => return Some(named[0].clone()),
            0 => {
                let name = own_name(name);
                let declared = format!("relation {name} of Project in memberships by project");
                let help = has.map_or_else(
                    || declared.clone(),
                    |has| format!("{has} asks a list, a set, or a map, and {declared} declares one"),
                );
                found.err(span, format!("{name} is not a relation"), Some(help));
            }
            _ => found.err(
                span,
                format!(
                    "{} is a relation of {}",
                    own_name(name),
                    named.iter().map(|relation| relation.record.as_str()).collect::<Vec<_>>().join(" and of ")
                ),
                Some("declare the relation in this file, or give each a name of its own".into()),
            ),
        }
        None
    };
    // `name to course.teachers` in a view names one too.
    let mut owned = Vec::new();
    for (view, at) in prog.views.iter() {
        let ItemKind::View(item) = &prog.items[*at].kind else { continue };
        for (index, one) in item.owned.iter().enumerate() {
            if let Some(relation) = &one.relation
                && let Some(found_one) = find(&mut found, relation, &one.span, None)
            {
                owned.push((view.to_string(), index, found_one.name));
            }
        }
    }
    for (view, index, name) in owned {
        prog.view_mut(&view).expect("a view").owned[index].relation = Some(name);
    }
    let mut reads = Vec::new();
    for item in &prog.items {
        super::walk::walk_item(item, &mut |e| {
            if let ExprKind::Related { who, row, relation, .. } = &e.kind {
                // `tag in post.tags`, of a field that is a list, is asked of the list.
                let has = format!("{}.{relation}.has({})", asked_of(row), show_expr(who));
                reads.push((e.id, find(&mut found, relation, &e.span, Some(&has))));
            }
        });
    }
    let reads: std::collections::HashMap<u32, Relation> =
        reads.into_iter().filter_map(|(id, relation)| Some((id, relation?))).collect();
    for item in &mut prog.items {
        walk_item_mut(item, &mut |e| {
            let span = e.span.clone();
            if let ExprKind::Related { relation, rows, by, .. } = &mut e.kind
                && let Some(found_one) = reads.get(&e.id)
            {
                relation.clone_from(&found_one.name);
                *rows = Some(Box::new(Expr::new(span, ExprKind::Name(found_one.collection.clone()))));
                *by = Some(found_one.by.clone());
            }
        });
    }
    found.settle()
}

/// Whether an effect that makes a row writes it with its first ties, each new, each naming it by the relation's field:
/// the project and the membership of the person who opens it. They are all the new row's, which nothing else reaches
/// before the call commits; so they are one transaction, as a row is (rule 1 of docs/design-limits.md).
#[must_use]
pub fn makes_with_ties(prog: &Program, effect: &ast::Effect, identities: &BTreeSet<String>) -> bool {
    let rows: Vec<(&str, &str)> = identities.iter().map(|key| key.split_once('\0').unwrap_or((key, ""))).collect();
    if !rows.iter().all(|(_, who)| who.starts_with("fresh:") && who.find(':') == who.rfind(':')) {
        return false;
    }
    let keeps = |collection: &str| rows_of(prog, collection).map(|record| record.name.clone());
    let made: Vec<&(&str, &str)> = rows
        .iter()
        .filter(|(collection, _)| {
            prog.relations.values().any(|relation| Some(&relation.record) == keeps(collection).as_ref())
        })
        .collect();
    if made.len() != 1 {
        return false;
    }
    let row = *made[0];
    let ties: Vec<&Relation> =
        prog.relations.values().filter(|relation| Some(&relation.record) == keeps(row.0).as_ref()).collect();
    let tie_of = |collection: &str| ties.iter().find(|relation| relation.collection == collection).copied();
    if !rows.iter().all(|one| *one == row || tie_of(one.0).is_some()) {
        return false;
    }
    // Each tie written names the row made, by a record whose field is the made row's name.
    let mut named = true;
    each_stmt(&effect.body, &mut |stmt| {
        let StmtKind::Write { path, expr, .. } = &stmt.kind else { return };
        let Some(relation) = tie_of(&path.root) else { return };
        let given = match &expr.kind {
            ExprKind::Record { fields, .. } if path.steps.len() == 1 => {
                fields.iter().find(|one| one.name == relation.by).map(|one| &one.value)
            }
            _ => None,
        };
        if !matches!(given.map(|given| &given.kind), Some(ExprKind::Name(n)) if format!("fresh:{n}") == row.1) {
            named = false;
        }
    });
    named
}

/// Whether a condition reads a relation across organisations: a screen, a view, or an effect whose `allow` does is
/// what lets a guest in, a person who is not a member of the organisation.
#[must_use]
pub fn reads_guests(prog: &Program, expr: Option<&Expr>) -> bool {
    let mut found = false;
    if let Some(expr) = expr {
        walk_expr(expr, &mut |e| {
            if let ExprKind::Related { relation, .. } = &e.kind
                && prog.relations.get(relation).is_some_and(|one| one.across)
            {
                found = true;
            }
        });
    }
    found
}

/// The `allow` of an effect, which its body starts with.
#[must_use]
pub fn allow_of(effect: &ast::Effect) -> Option<&Expr> {
    match &effect.body.first()?.kind {
        StmtKind::Allow(expr) => Some(expr),
        _ => None,
    }
}
