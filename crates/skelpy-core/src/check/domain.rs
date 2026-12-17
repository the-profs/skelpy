//! Domains of several rows (docs/design/domains.md): `record Line of Order` says each line belongs to an order, by a
//! field the compiler adds, named after the record, `order`, and the order with its lines is one domain. An effect
//! works in one, `locks orders[order]`: it reads that order's lines as the collection, and the field of each line it
//! makes is filled with the order. An effect that makes an order writes its first lines with it, each saying
//! `order: o`. Rows of a domain are reached through it, and nothing reads a domain's collections whole but a replica.

use super::program::{Domains, Program};
use super::pure::pure_reads;
use super::walk::{each_stmt, each_stmt_mut, stmt_exprs, stmt_exprs_mut, walk_expr, walk_expr_mut};
use crate::errors::{Found, Result, Span};
use crate::ordered::Ordered;
use crate::syntax::ast::{self, Expr, ExprKind, Field, FieldValue, ItemKind, SType, Step, StmtKind};
use std::collections::{BTreeSet, HashSet};

// The field a row of a domain holds, named after the record of its root, `order` of `Order`.
fn field_of(record: &str) -> String {
    let last = record.rsplit('.').next().unwrap_or(record);
    let mut chars = last.chars();
    chars.next().map_or_else(String::new, |first| first.to_lowercase().chain(chars).collect())
}

// The collections that keep a record, its replicas left out.
fn kept_in(prog: &Program, record: &str) -> Vec<String> {
    prog.shared
        .keys()
        .filter(|name| {
            let shared = prog.shared_of(name).expect("a shared");
            shared.replica_of.is_none()
                && shared
                    .ty
                    .as_ref()
                    .is_some_and(|ty| ty.name == "List" && ty.arg.as_ref().is_some_and(|arg| arg.name == record))
        })
        .map(str::to_string)
        .collect()
}

/// The records of other records, checked, each given its field, and the domains of the program found.
///
/// # Errors
/// A record of what is not a record, of itself, of a record of another, or of the tenant's; a root kept in more or
/// fewer than one collection; a record that writes the field itself.
pub fn settle_domains(prog: &mut Program) -> Result<()> {
    let mut found = Found::default();
    let children: Vec<(String, String, Span)> = prog
        .records
        .iter()
        .filter_map(|(name, at)| match &prog.items[*at].kind {
            ItemKind::Record(ast::Record { of: Some(of), .. }) => {
                Some((name.to_string(), of.clone(), prog.items[*at].span.clone()))
            }
            _ => None,
        })
        .collect();
    if children.is_empty() {
        return Ok(());
    }
    let tenant_records: HashSet<String> = prog
        .tenant
        .as_ref()
        .map(|tenant| HashSet::from([tenant.record.clone(), tenant.members.clone()]))
        .unwrap_or_default();
    let mut domains = Domains::default();
    for (name, of, span) in &children {
        let Some(root) = prog.record(of) else {
            found.err(
                span,
                format!("{name} is of {of}, which is not a record"),
                Some(format!("record {of} {{ id: Id }}")),
            );
            continue;
        };
        if of == name {
            found.err(span, format!("{name} is of itself"), Some(format!("record {name} {{ ... }}")));
            continue;
        }
        if let Some(above) = &root.of {
            found.err(
                span,
                format!("{of} is of {above}, and a domain is one root with the rows of it"),
                Some(format!("record {name} of {above}, which holds the {} its rows belong to", field_of(of))),
            );
            continue;
        }
        if tenant_records.contains(of) || tenant_records.contains(name) {
            found.err(
                span,
                format!("an organisation keeps its rows together already, and {name} of {of} would keep them again"),
                Some(format!("record {name} {{ ... }}")),
            );
            continue;
        }
        let roots = kept_in(prog, of);
        if roots.len() != 1 {
            found.err(
                span,
                format!("the roots of a domain are kept in one collection, and {of} is kept in {}", roots.len()),
                Some(format!("shared {}s: List[{of}] = []", field_of(of))),
            );
            continue;
        }
        let field = field_of(of);
        let record = prog.record_mut(name).expect("a record");
        if record.fields.iter().any(|one| one.name == field) {
            found.err(
                span,
                format!("{name} has a field {field}, which is the {of} each row belongs to, and the compiler adds it"),
                Some(format!("remove {field} from record {name}")),
            );
            continue;
        }
        record.fields.push(Field {
            name: field.clone(),
            ty: SType { name: "Id".into(), arg: None, span: span.clone() },
            personal: None,
            purposes: None,
            keep: None,
            implicit: true,
            span: Some(span.clone()),
        });
        domains.roots.insert(roots[0].clone(), of.clone());
        domains.records.insert(name.clone(), (roots[0].clone(), field.clone()));
        for collection in kept_in(prog, name) {
            domains.kept.insert(collection, (roots[0].clone(), field.clone()));
        }
    }
    found.settle()?;
    prog.domains = domains;
    check_effects(prog)?;
    Ok(())
}

// The names a body makes with `Id.new()`.
fn fresh_names(body: &[ast::Stmt]) -> HashSet<String> {
    let mut out = HashSet::new();
    each_stmt(body, &mut |stmt| {
        if let StmtKind::Let { name, expr } = &stmt.kind
            && matches!(&expr.kind, ExprKind::Method { recv, name: method, .. }
                if method == "new" && matches!(&recv.kind, ExprKind::Name(n) if n == "Id"))
        {
            out.insert(name.clone());
        }
    });
    out
}

// The roots a body makes: `orders[o] <- ...` with `o` made by `Id.new()`, by collection.
fn made_roots(domains: &Domains, body: &[ast::Stmt], fresh: &HashSet<String>) -> Ordered<String> {
    let mut out = Ordered::default();
    each_stmt(body, &mut |stmt| {
        if let StmtKind::Write { path, .. } = &stmt.kind
            && domains.roots.contains(&path.root)
            && let [Step::Index(key)] = path.steps.as_slice()
            && let ExprKind::Name(key) = &key.kind
            && fresh.contains(key)
        {
            out.insert(key.clone(), path.root.clone());
        }
    });
    out
}

// What each effect reaches of the domains: its own domain's rows, filled; the first rows of a domain it makes; and
// nothing of another.
#[allow(clippy::too_many_lines)]
fn check_effects(prog: &mut Program) -> Result<()> {
    let mut found = Found::default();
    let domains = prog.domains.clone();
    let effects: Vec<usize> = prog.effects.values().copied().collect();
    for &at in &effects {
        let span = prog.items[at].span.clone();
        let ItemKind::Effect(effect) = &prog.items[at].kind else { continue };
        let name = effect.name.clone();
        // The domain it says, held to a collection of roots and a parameter that is an Id.
        if let Some(domain) = &effect.domain {
            if !domains.roots.contains(&domain.collection) {
                found.err(
                    &domain.span,
                    format!("{} is not a collection of the roots of a domain", domain.collection),
                    Some("record Line of Order says that each line belongs to an order".into()),
                );
                continue;
            }
            match effect.params.iter().find(|param| param.name == domain.param) {
                Some(param) if param.ty.name == "Id" => {}
                Some(_) => found.err(
                    &domain.span,
                    format!("{} names a row of {}, and is an Id", domain.param, domain.collection),
                    Some(format!("{}: Id", domain.param)),
                ),
                None => found.err(
                    &domain.span,
                    format!("{} is not a parameter of effect {name}", domain.param),
                    Some(format!(
                        "effect {name}({}: Id, ...) locks {}[{}]",
                        domain.param, domain.collection, domain.param
                    )),
                ),
            }
        }
        for lock in &effect.locks {
            let kept = domains.kept.contains(lock) || domains.roots.contains(lock);
            if kept {
                found.err(
                    &span,
                    format!(
                        "{lock} is kept in domains, each with its node, so no effect holds it whole; a replica of it is read whole"
                    ),
                    Some(format!("replica all_{lock} of {lock} = []")),
                );
            }
        }
        let own: Option<(String, String)> =
            effect.domain.as_ref().map(|domain| (domain.collection.clone(), domain.param.clone()));
        let fresh = fresh_names(&effect.body);
        let made = made_roots(&domains, &effect.body, &fresh);
        // What it reads and writes of the domains' collections.
        let mut wrong: Vec<(Span, String, Option<String>)> = Vec::new();
        let reach = |collection: &str| -> String {
            match domains.of(collection) {
                Some((roots, _)) => format!(
                    "{collection} are kept in the domains of {roots}, and effect {name} reaches them in one: locks {roots}[...]"
                ),
                None => format!(
                    "{collection} is the roots of domains, and effect {name} reaches one row of it in its domain: locks {collection}[...]"
                ),
            }
        };
        let look = |e: &Expr,
                    index_of: Option<&Expr>,
                    writes: bool,
                    wrong: &mut Vec<(Span, String, Option<String>)>| {
            let ExprKind::Name(collection) = &e.kind else { return };
            let kept = domains.of(collection);
            let root = domains.roots.contains(collection);
            if kept.is_none() && !root {
                return;
            }
            let in_own = |roots: &str| own.as_ref().is_some_and(|(mine, _)| mine == roots);
            if let Some((roots, _)) = kept {
                // Its rows are read in their domain, or written as the first rows of a root the effect makes.
                if in_own(roots) {
                    return;
                }
                if writes && made.values().any(|one| one == roots) {
                    return;
                }
                let field = kept.map_or("", |(_, field)| field);
                let help = format!("effect {name}({field}: Id, ...) locks {roots}[{field}]");
                wrong.push((e.span.clone(), reach(collection), Some(help)));
                return;
            }
            // A root: its own, by the parameter that names it, or one the effect makes.
            let key = index_of.and_then(|key| match &key.kind {
                ExprKind::Name(key) => Some(key.as_str()),
                _ => None,
            });
            if let Some((mine, param)) = &own
                && mine == collection
            {
                if key == Some(param.as_str()) {
                    return;
                }
                wrong.push((
                    e.span.clone(),
                    format!("effect {name} works in the domain of {collection}[{param}], and reads no other row of {collection}"),
                    Some(format!("{collection}[{param}]")),
                ));
                return;
            }
            if key.is_some_and(|key| made.contains(key)) {
                return;
            }
            if key.is_some() && own.is_none() && made.is_empty() {
                // One root read or written by its Id, alone, is a row as any.
                return;
            }
            if key.is_none() {
                wrong.push((e.span.clone(), reach(collection), None));
            }
        };
        let body = &effect.body;
        each_stmt(body, &mut |stmt| {
            if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
                let index = path.steps.iter().find_map(|step| match step {
                    Step::Index(i) => Some(i),
                    Step::Field { .. } => None,
                });
                let root = Expr::new(path.span.clone(), ExprKind::Name(path.root.clone()));
                look(&root, index, matches!(stmt.kind, StmtKind::Write { .. }), &mut wrong);
            }
            for e in stmt_exprs(stmt) {
                visit(e, &mut |e, index| look(e, index, false, &mut wrong));
            }
            // A pure reads what it reads where it is called.
            for e in stmt_exprs(stmt) {
                walk_expr(e, &mut |e| {
                    if let ExprKind::Call { name: called, .. } = &e.kind
                        && prog.pures.contains(called)
                    {
                        for read in pure_reads(prog, called, &mut BTreeSet::new()) {
                            let name_expr = Expr::new(e.span.clone(), ExprKind::Name(read));
                            look(&name_expr, None, false, &mut wrong);
                        }
                    }
                });
            }
        });
        let mut said = HashSet::new();
        for (at, message, help) in wrong {
            if said.insert((at.line, at.col)) {
                found.err(&at, message, help);
            }
        }
        // The field of each row of a domain it makes: its own domain's, filled; a root's it makes, said.
        let ItemKind::Effect(effect) = &mut prog.items[at].kind else { continue };
        let own = effect.domain.as_ref().map(|domain| (domain.collection.clone(), domain.param.clone()));
        let mut said = Vec::new();
        each_stmt_mut(&mut effect.body, &mut |stmt| {
            for e in stmt_exprs_mut(stmt) {
                walk_expr_mut(e, &mut |e| {
                    let span = e.span.clone();
                    let ExprKind::Record { name: record, fields } = &mut e.kind else { return };
                    let Some(of) = prog_records_of(&domains, record) else { return };
                    let (roots, field) = of;
                    let given = fields.iter().find(|one| one.name == field);
                    if let Some((_, param)) = own.as_ref().filter(|(mine, _)| *mine == roots) {
                        if let Some(given) = given {
                            said.push((
                                given.at.clone().unwrap_or(span),
                                format!("{field} is the domain the effect works in, which the server fills, and the program does not write"),
                                Some(format!("remove {field}: ...")),
                            ));
                            return;
                        }
                        fields.push(FieldValue {
                            name: field.clone(),
                            value: Expr::new(span, ExprKind::Name(param.clone())),
                            at: None,
                        });
                        return;
                    }
                    let names_made = given.is_some_and(|given| {
                        matches!(&given.value.kind, ExprKind::Name(key) if made.get(key).is_some_and(|one| *one == roots))
                    });
                    if !names_made {
                        said.push((
                            span,
                            format!(
                                "{record} is a row of the domain of a row of {roots}: it is made in an effect that locks {roots}[...], or with the row it belongs to, saying {field}: the Id made for it"
                            ),
                            Some(format!("effect {name}({field}: Id, ...) locks {roots}[{field}]")),
                        ));
                    }
                });
            }
        });
        for (at, message, help) in said {
            found.err(&at, message, help);
        }
    }
    found.settle()
}

// The collection of the roots and the field of a record of a domain's rows, by its record.
fn prog_records_of(domains: &Domains, record: &str) -> Option<(String, String)> {
    domains.records.get(record).cloned()
}

// Each name an expression reads, with the key it is read by when it is indexed, `lines[id]`.
fn visit(e: &Expr, look: &mut dyn FnMut(&Expr, Option<&Expr>)) {
    match &e.kind {
        ExprKind::Index { a, i } if matches!(a.kind, ExprKind::Name(_)) => {
            look(a, Some(i));
            visit(i, look);
        }
        ExprKind::Name(_) => look(e, None),
        _ => {
            for child in super::walk::children(e) {
                visit(child, look);
            }
        }
    }
}
