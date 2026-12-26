//! Domains of several rows (docs/design/domains.md): `record Line of Order` says each line belongs to an order, by a
//! field the compiler adds, named after the record, `order`, and the order with its lines is one domain. An effect
//! works in one, `locks orders[order]`: it reads that order's lines as the collection, and the field of each line it
//! makes is filled with the order. An effect that makes an order writes its first lines with it, each saying
//! `order: o`. Rows of a domain are reached through it, and nothing reads a domain's collections whole but a replica.

use super::expr::makes_id;
use super::program::{Domains, Mode, Program, QueueNeed, RowOf};
use super::pure::{Rows, pure_rows};
use super::walk::{each_stmt, each_stmt_mut, stmt_exprs, stmt_exprs_mut, walk_expr, walk_expr_mut};
use crate::errors::{Found, Result, Span};
use crate::ordered::Ordered;
use crate::syntax::ast::{self, Expr, ExprKind, Field, FieldValue, ItemKind, SType, Step, StmtKind};
use crate::text::own_name;
use std::collections::{HashMap, HashSet};

// The field a row of a domain holds, named after the record of its root, `order` of `Order`.
fn field_of(record: &str) -> String {
    let last = own_name(record);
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
                    .is_some_and(|ty| ty.name == "List" && ty.args.first().is_some_and(|arg| arg.name == record))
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
            ty: SType { name: "Id".into(), args: Vec::new(), span: span.clone() },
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

/// The names a body makes with `Id.new()`.
pub(super) fn fresh_names(body: &[ast::Stmt]) -> HashSet<String> {
    let mut out = HashSet::new();
    each_stmt(body, &mut |stmt| {
        if let StmtKind::Let { name, expr, .. } = &stmt.kind
            && makes_id(expr)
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

// What an effect does wrong to a domain: where, what, and what to write.
type Wrong = (Span, String, Option<String>);

// What an effect reaches of the domains.
struct Reach<'a> {
    domains: &'a Domains,
    effect: &'a str,
    // The domain it works in: its roots, and the parameter that names one.
    own: Option<&'a (String, String)>,
    // The roots it makes, by the name of each.
    made: &'a Ordered<String>,
}

impl Reach<'_> {
    // What is wrong with a collection it names, read or written at a row when it says one.
    fn of(&self, e: &Expr, index: Option<&Expr>, writes: bool) -> Option<Wrong> {
        let ExprKind::Name(collection) = &e.kind else { return None };
        let name = self.effect;
        if let Some((roots, field)) = self.domains.of(collection) {
            // Its rows are read in their domain, or written as the first rows of a root the effect makes.
            if self.own.is_some_and(|(mine, _)| mine == roots) || writes && self.made.values().any(|one| one == roots) {
                return None;
            }
            return Some((
                e.span.clone(),
                format!(
                    "{collection} are kept in the domains of {roots}, and effect {name} reaches them in one: locks {roots}[...]"
                ),
                Some(format!("effect {name}({field}: Id, ...) locks {roots}[{field}]")),
            ));
        }
        if !self.domains.roots.contains(collection) {
            return None;
        }
        // A root: its own, by the parameter that names it, or one the effect makes.
        let key = index.and_then(|key| match &key.kind {
            ExprKind::Name(key) => Some(key.as_str()),
            _ => None,
        });
        if let Some((mine, param)) = self.own
            && mine == collection
        {
            return (key != Some(param.as_str())).then(|| {
                (
                    e.span.clone(),
                    format!("effect {name} works in the domain of {collection}[{param}], and reads no other row of {collection}"),
                    Some(format!("{collection}[{param}]")),
                )
            });
        }
        // One read or written by its Id, or made here, is a row as any.
        key.is_none().then(|| {
            (
                e.span.clone(),
                format!(
                    "{collection} is the roots of domains, and effect {name} reaches one row of it in its domain: locks {collection}[...]"
                ),
                None,
            )
        })
    }
}

/// What each effect reaches of the domains through the pures it calls: a pure reads what it reads where it is called.
/// It is known once each call is one of the pure that runs (`versions.rs`).
///
/// # Errors
///
/// A row of a domain that the effect does not work in.
pub fn check_reached(prog: &Program) -> Result<()> {
    let mut found = Found::default();
    if prog.domains.records.is_empty() {
        return Ok(());
    }
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        let own = effect.domain.as_ref().map(|domain| (domain.collection.clone(), domain.param.clone()));
        let made = made_roots(&prog.domains, &effect.body, &fresh_names(&effect.body));
        let reach = Reach { domains: &prog.domains, effect: name, own: own.as_ref(), made: &made };
        each_stmt(&effect.body, &mut |stmt| {
            for e in stmt_exprs(stmt) {
                walk_expr(e, &mut |e| {
                    let ExprKind::Call { name: called, args, .. } = &e.kind else { return };
                    if !prog.pures.contains(called) {
                        return;
                    }
                    // A row that the pure finds by what it is given is read by that name.
                    let read = |(list, rows): (&String, &Rows)| {
                        let list = Expr::new(e.span.clone(), ExprKind::Name(list.clone()));
                        let Rows::Given(rows) = rows else { return reach.of(&list, None, false) };
                        rows.iter().find_map(|at| reach.of(&list, args.get(*at), false))
                    };
                    if let Some((at, message, help)) = pure_rows(prog, called).iter().find_map(read) {
                        found.err(&at, message, help);
                    }
                });
            }
        });
    }
    found.settle()
}

// What each effect reaches of the domains itself: its own domain's rows, filled; the first rows of a domain it makes; and
// nothing of another.
#[allow(clippy::too_many_lines)]
fn check_effects(prog: &mut Program) -> Result<()> {
    let mut found = Found::default();
    let domains = prog.domains.clone();
    let effects: Vec<usize> = prog.effects.values().copied().collect();
    for &at in &effects {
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
        for ast::Named { name: lock, span } in &effect.locks {
            let kept = domains.kept.contains(lock) || domains.roots.contains(lock);
            if kept {
                found.err(
                    span,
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
        let mut wrong: Vec<Wrong> = Vec::new();
        let reach = Reach { domains: &domains, effect: &name, own: own.as_ref(), made: &made };
        let body = &effect.body;
        let built = built_rows(body);
        let mut checked = HashSet::new();
        each_stmt(body, &mut |stmt| {
            let Some(reason) = written_wrong(prog, &name, own.as_ref(), &fresh, &built, stmt) else { return };
            checked.insert((stmt.span.line, stmt.span.col));
            wrong.push(reason);
        });
        each_stmt(body, &mut |stmt| {
            if checked.contains(&(stmt.span.line, stmt.span.col)) {
                return;
            }
            if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
                let index = path.steps.iter().find_map(|step| match step {
                    Step::Index(i) => Some(i),
                    Step::Field { .. } => None,
                });
                let root = Expr::new(path.span.clone(), ExprKind::Name(path.root.clone()));
                wrong.extend(reach.of(&root, index, matches!(stmt.kind, StmtKind::Write { .. })));
            }
            for e in stmt_exprs(stmt) {
                visit(e, &mut |e, index| wrong.extend(reach.of(e, index, false)));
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
                    let ExprKind::Record { name: record, fields, .. } = &mut e.kind else { return };
                    let Some(of) = prog_records_of(&domains, record) else { return };
                    let (roots, field) = of;
                    let its_own = own.as_ref().filter(|(mine, _)| *mine == roots);
                    if its_own.is_some() {
                        // The server fills it, and not the row this one is written from.
                        fields.retain(|one| !(one.copied && one.name == field));
                    }
                    let given = fields.iter().find(|one| one.name == field);
                    if let Some((_, param)) = its_own {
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
                            copied: false,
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

// The names a body binds to a record built in it, `let line = Line { ... }`, with the record.
fn built_rows(body: &[ast::Stmt]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    each_stmt(body, &mut |stmt| {
        if let StmtKind::Let { name, expr, .. } = &stmt.kind
            && let ExprKind::Record { name: record, .. } = &expr.kind
        {
            out.insert(name.clone(), record.clone());
        }
    });
    out
}

// What a write or a drop of a statement does wrong to a domain, which the compiler can tell: the field of a row of a
// domain written, which says the root it belongs to and is written once, when the row is made; a root dropped outside
// its domain, which would leave its rows to none; and, outside its domain, a row written that is not a first row made
// here, with a new Id and as a record built in the effect, whose field the compiler checks names the root made with it.
fn written_wrong(
    prog: &Program,
    effect: &str,
    own: Option<&(String, String)>,
    fresh: &HashSet<String>,
    built: &HashMap<String, String>,
    stmt: &ast::Stmt,
) -> Option<Wrong> {
    let (path, value) = match &stmt.kind {
        StmtKind::Write { path, expr, .. } => (path, Some(expr)),
        StmtKind::Drop(path) => (path, None),
        _ => return None,
    };
    let domains = &prog.domains;
    let collection = &path.root;
    let key = path.steps.iter().find_map(|step| match step {
        Step::Index(key) => Some(key),
        Step::Field { .. } => None,
    });
    let key_name = key.and_then(|key| match &key.kind {
        ExprKind::Name(key) => Some(key.as_str()),
        _ => None,
    });
    if domains.roots.contains(collection) {
        let in_own = own.is_some_and(|(mine, param)| mine == collection && key_name == Some(param.as_str()));
        if value.is_none() && !in_own {
            let param = key_name.unwrap_or("id");
            return Some((
                path.span.clone(),
                format!(
                    "{collection} is the roots of domains, and effect {effect} drops a row of it in that row's domain, which holds the rows that go with it"
                ),
                Some(format!("effect {effect}({param}: Id, ...) locks {collection}[{param}]")),
            ));
        }
        return None;
    }
    let (roots, field) = domains.of(collection)?;
    let record = prog
        .shared_of(collection)
        .and_then(|shared| shared.ty.as_ref())
        .and_then(|ty| ty.args.first())
        .map_or("", |arg| arg.name.as_str());
    if path.steps.iter().any(|step| matches!(step, Step::Field { name, .. } if name == field)) {
        return Some((
            path.span.clone(),
            format!(
                "{field} of a row of {collection} is the {} it belongs to, and the compiler adds it",
                domains.roots.get(roots).map_or(roots, String::as_str)
            ),
            Some(format!("make the row in the domain it belongs to, as {record} {{ ... }}")),
        ));
    }
    if own.is_some_and(|(mine, _)| mine == roots) {
        return None;
    }
    // Outside its domain: a first row, by a new Id, made whole as a record built here.
    let first = key_name.is_some_and(|key| fresh.contains(key));
    let whole = path.steps.len() == 1;
    let built_here = match value.map(|value| &value.kind) {
        Some(ExprKind::Record { name, .. }) => name == record,
        Some(ExprKind::Name(name)) => built.get(name).is_some_and(|one| one == record),
        None => true,
        Some(_) => false,
    };
    if first && (!whole || built_here) {
        return None;
    }
    Some((
        path.span.clone(),
        format!(
            "{collection} written outside its domain is a row of the domain of a row of {roots} made with it, by a new Id, as {record} {{ ..., {field}: o }} with o the Id made for the root"
        ),
        Some(format!("effect {effect}({field}: Id, ...) locks {roots}[{field}]")),
    ))
}

/// What an effect of no domain holds of the domains of the effects it calls, as they would: the root an argument it
/// was given names, alone, and the collections of the domain's rows with an intent; so the call waits for that domain
/// from its start, as the effect it calls would, and is not refused as busy halfway.
#[must_use]
pub fn nested_domain_needs(prog: &Program, effect: &ast::Effect) -> Vec<QueueNeed> {
    let mut needs = Vec::new();
    if effect.domain.is_some() {
        return needs;
    }
    let params: HashMap<String, String> =
        effect.params.iter().map(|param| (param.name.clone(), param.name.clone())).collect();
    let mut seen = HashSet::from([effect.name.clone()]);
    callee_needs(prog, effect, &params, &mut seen, &mut needs);
    needs
}

// The needs of the domains of the effects a body calls, each by the parameter of the effect at the top its argument is.
fn callee_needs(
    prog: &Program,
    effect: &ast::Effect,
    params: &HashMap<String, String>,
    seen: &mut HashSet<String>,
    needs: &mut Vec<QueueNeed>,
) {
    let mut calls: Vec<(&str, &[Expr])> = Vec::new();
    each_stmt(&effect.body, &mut |stmt| {
        if let StmtKind::Call { name, args, .. } = &stmt.kind {
            calls.push((name.as_str(), args.as_slice()));
        }
        for e in stmt_exprs(stmt) {
            walk_expr(e, &mut |e| {
                if let ExprKind::Call { name, args, .. } = &e.kind {
                    calls.push((name.as_str(), args.as_slice()));
                }
            });
        }
    });
    for (name, args) in calls {
        let Some(callee) = prog.effect(name) else { continue };
        let given: HashMap<String, String> = callee
            .params
            .iter()
            .zip(args)
            .filter_map(|(param, arg)| match &arg.kind {
                ExprKind::Name(arg) => Some((param.name.clone(), params.get(arg)?.clone())),
                _ => None,
            })
            .collect();
        if let Some(domain) = &callee.domain {
            let Some(param) = given.get(&domain.param) else { continue };
            needs.push(QueueNeed {
                level: 2,
                key: format!("2:{}", domain.collection),
                name: domain.collection.clone(),
                mode: Mode::Intent,
                row: None,
            });
            needs.push(QueueNeed {
                level: 3,
                key: format!("3:{}:{param}", domain.collection),
                name: domain.collection.clone(),
                mode: Mode::Exclusive,
                row: Some(RowOf::whole(param)),
            });
            for (collection, (roots, _)) in prog.domains.kept.iter() {
                if *roots == domain.collection {
                    needs.push(QueueNeed {
                        level: 2,
                        key: format!("2:{collection}"),
                        name: collection.to_string(),
                        mode: Mode::Intent,
                        row: None,
                    });
                }
            }
            continue;
        }
        if seen.insert(callee.name.clone()) {
            callee_needs(prog, callee, &given, seen, needs);
            seen.remove(&callee.name);
        }
    }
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
