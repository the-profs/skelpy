//! Organisations kept apart (docs/design/tenants.md). `tenant Company members Member` declares the boundary: each row
//! of every other collection belongs to one organisation, by a field the compiler adds, named after the tenant,
//! `company`, and fills in each record an effect makes with `tenant`, the organisation the call runs in. An effect
//! runs inside one, and the server gives it only its rows; one that says `outside tenant` runs in none and may make
//! one; one that says `across tenants` reads and writes every one, and is the operator's, the clock's, or a gate's.
//! What would cross the boundary otherwise does not compile here.

use super::program::{Program, Tenant};
use super::walk::{
    conjuncts, each_stmt, each_stmt_mut, each_ui, stmt_exprs_mut, ui_actions, walk_expr, walk_expr_mut, walk_stmts,
    walk_ui,
};
use crate::errors::{Found, Result, Span};
use crate::ordered::Ordered;
use crate::syntax::ast::{self, Action, Expr, ExprKind, Field, FieldValue, ItemKind, Place, SType, Step, StmtKind};
use crate::text::own_name;
use std::collections::{BTreeSet, HashSet};

fn lower(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| first.to_lowercase().chain(chars).collect())
}

fn place_words(place: Option<Place>) -> &'static str {
    match place {
        Some(Place::Across) => "across tenants",
        Some(Place::Outside) => "outside any organisation",
        None => "inside one",
    }
}

/// Keeps the organisations apart, when the program declares a tenant.
///
/// # Errors
///
/// Every mistake of the tenant, and of what would cross between organisations.
#[allow(clippy::too_many_lines)]
pub fn settle_tenant(prog: &mut Program) -> Result<()> {
    let declared: Vec<(Span, String, String)> = prog
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Tenant { record, members } => Some((item.span.clone(), record.clone(), members.clone())),
            _ => None,
        })
        .collect();
    let Some((at, record, members)) = declared.first().cloned() else { return Ok(()) };
    let mut found = Found::default();
    for (span, _, _) in &declared[1..] {
        found.err(span, "a program keeps one tenant apart", Some("remove it".into()));
    }
    let kept_in = |record: &str| -> Vec<String> {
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
    };
    if prog.record(&record).is_none() {
        found.err(
            &at,
            format!("{record} is not a record, and a tenant is the record of the organisations"),
            Some(format!("record {record} {{ id: Id  name: Text }}")),
        );
    }
    match prog.record(&members) {
        None => found.err(
            &at,
            format!("{members} is not a record, and a tenant names the record of who belongs to one"),
            Some(format!("record {members} {{ id: Id  person: Id }}")),
        ),
        Some(rec) if !rec.fields.iter().any(|field| field.name == "person" && field.ty.name == "Id") => {
            found.err(
                &at,
                format!("{members} says who belongs to an organisation by person: Id, which it does not have"),
                Some(format!("add person: Id to record {members}")),
            );
        }
        Some(_) => {}
    }
    let tenants = kept_in(&record);
    let kept_members = kept_in(&members);
    if prog.record(&record).is_some() && tenants.len() != 1 {
        found.err(
            &at,
            format!("the organisations are kept in one collection, and {record} is kept in {}", tenants.len()),
            Some(format!("shared {}s: List[{record}] = []", lower(&record))),
        );
    }
    if prog.record(&members).is_some() && kept_members.len() != 1 {
        found.err(
            &at,
            format!(
                "who belongs to an organisation is kept in one collection, and {members} is kept in {}",
                kept_members.len()
            ),
            Some(format!("shared {}s: List[{members}] = []", lower(&members))),
        );
    }
    found.settle()?;

    let field = lower(own_name(&record));
    let mut scoped: Ordered<String> = Ordered::default();
    for name in prog.shared.keys() {
        let shared = prog.shared_of(name).expect("a shared");
        let source = match &shared.replica_of {
            Some(of) => prog.shared_of(of),
            None => Some(shared),
        };
        let kept = source
            .and_then(|source| source.ty.as_ref())
            .filter(|ty| ty.name == "List")
            .and_then(|ty| ty.args.first())
            .map(|arg| arg.name.clone());
        let Some(kept) = kept else { continue };
        if prog.record(&kept).is_none() || kept == record {
            continue;
        }
        scoped.insert(name, kept);
    }
    // Each record kept by an organisation holds the field, once, which the program does not write.
    let mut seen = HashSet::new();
    let records: Vec<String> = scoped.values().filter(|name| seen.insert((*name).clone())).cloned().collect();
    for name in &records {
        let span = prog.span(*prog.records.get(name).expect("a record")).clone();
        let item = prog.record_mut(name).expect("a record");
        if item.fields.iter().any(|one| one.name == field) {
            found.err(
                &span,
                format!(
                    "{name} has a field {field}, which is the organisation each row belongs to, and the tenant adds it"
                ),
                Some(format!("remove {field} from record {name}: the server fills it")),
            );
            continue;
        }
        item.fields.push(Field {
            name: field.clone(),
            ty: SType { name: "Id".into(), args: Vec::new(), span: span.clone() },
            personal: None,
            purposes: None,
            keep: None,
            implicit: true,
            span: Some(span),
        });
    }
    let collection = tenants[0].clone();
    let mut organisations: HashSet<String> = HashSet::from([collection.clone()]);
    for name in prog.shared.keys() {
        if prog.shared_of(name).expect("a shared").replica_of.as_deref() == Some(collection.as_str()) {
            organisations.insert(name.to_string());
        }
    }
    let tenant = Tenant {
        record: record.clone(),
        collection,
        organisations,
        members: members.clone(),
        members_collection: kept_members[0].clone(),
        field,
        scoped,
    };
    prog.tenant = Some(tenant.clone());
    let is_row = |name: &str| tenant.scoped.contains(name);
    let row_record = |name: &str| tenant.scoped.values().any(|one| one == name);

    // A record an effect makes of an organisation's rows says nothing of the organisation: `tenant` fills it. One made
    // across organisations says which, since no one call is in one, and so does one made outside any, of the
    // organisation the effect makes.
    let gates: HashSet<String> = prog.gates().map(|(_, gate)| gate.name.clone()).collect();
    let effects: Vec<usize> = prog.effects.values().copied().collect();
    for &at in &effects {
        let ItemKind::Effect(effect) = &mut prog.items[at].kind else { continue };
        if effect.name == "forget" {
            continue;
        }
        let across = effect.place.is_some();
        let where_ = match effect.place {
            Some(Place::Across) => "across tenants",
            Some(Place::Outside) => "outside any organisation",
            None => "inside one",
        };
        each_stmt_mut(&mut effect.body, &mut |stmt| {
            for e in stmt_exprs_mut(stmt) {
                walk_expr_mut(e, &mut |e| {
                    let span = e.span.clone();
                    let ExprKind::Record { name, fields, .. } = &mut e.kind else { return };
                    if !row_record(name) {
                        return;
                    }
                    if !across {
                        // The server fills it, and not the row this one is written from.
                        fields.retain(|one| !(one.copied && one.name == tenant.field));
                    }
                    let given = fields.iter().find(|one| one.name == tenant.field);
                    if across {
                        if given.is_none() {
                            found.err(
                                &span,
                                format!("{name} is made {where_}, so it says which organisation it belongs to"),
                                Some(format!("{name} {{ ..., {}: id }}", tenant.field)),
                            );
                        }
                        return;
                    }
                    if let Some(given) = given {
                        let at = given.at.clone().unwrap_or_else(|| span.clone());
                        found.err(&at, format!("{} is the organisation the call runs in, which the server fills, and the program does not write", tenant.field), Some(format!("remove {}: ...", tenant.field)));
                        return;
                    }
                    fields.push(FieldValue {
                        name: tenant.field.clone(),
                        value: Expr::new(span.clone(), ExprKind::Name("tenant".into())),
                        at: None,
                        copied: false,
                    });
                });
            }
        });
        let ItemKind::Effect(effect) = &prog.items[at].kind else { continue };
        check_effect(prog, &tenant, effect, &prog.items[at].span, &gates, &mut found, &is_row, &row_record);
    }
    // What the clock and a gate run is in no organisation.
    let not_inside = |found: &mut Found, name: &str, span: &Span, who: &str| {
        if prog.effect(name).is_some_and(|effect| effect.place.is_none()) {
            found.err(
                span,
                format!("{who} runs {name} in no organisation, and it runs inside one"),
                Some(format!("effect {name}(...) across tenants, or outside tenant")),
            );
        }
    };
    for &at in &prog.everies {
        if let ItemKind::Every(every) = &prog.items[at].kind {
            not_inside(&mut found, &every.name, &prog.items[at].span, "the clock");
        }
    }
    for (item, gate) in prog.gates() {
        for call in &gate.calls {
            not_inside(&mut found, &call.name, &item.span, &format!("the gate {}", gate.name));
        }
    }
    // A pure is given its rows and makes none; a test makes them by calling effects, each in an organisation.
    for name in prog.pures.keys() {
        let pure = prog.pure(name).expect("a pure");
        walk_expr(&pure.body, &mut |e| {
            if let ExprKind::Record { name: rec, .. } = &e.kind
                && row_record(rec)
            {
                found.err(
                    &e.span,
                    format!("pure {} makes a row of {rec}, which an effect of an organisation makes", pure.name),
                    Some("make it in the effect, which fills its organisation".into()),
                );
            }
        });
    }
    // A test says which organisation each call of an effect of one runs in.
    for &at in &prog.tests {
        let ItemKind::Test(test) = &prog.items[at].kind else { continue };
        let needs_place = |found: &mut Found, name: &str, given: bool, span: &Span| {
            if prog.effect(name).is_some_and(|effect| effect.place.is_none() && effect.name != "forget") && !given {
                found.err(
                    span,
                    format!("{name} runs inside an organisation, so the test says which"),
                    Some(format!("{name}(...) as anna in acme")),
                );
            }
        };
        each_stmt(&test.body, &mut |stmt| {
            if let StmtKind::Call { name, in_, .. } = &stmt.kind {
                needs_place(&mut found, name, in_.is_some(), &stmt.span);
            }
        });
        walk_stmts(&test.body, &mut |e| {
            if let ExprKind::Call { name, in_, .. } = &e.kind {
                needs_place(&mut found, name, in_.is_some(), &e.span);
            }
        });
    }
    found.settle()
}

// What each place may touch: inside one, its rows and its own organisation, and no value of the whole program.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn check_effect(
    prog: &Program,
    tenant: &Tenant,
    effect: &ast::Effect,
    span: &Span,
    gates: &HashSet<String>,
    found: &mut Found,
    is_row: &impl Fn(&str) -> bool,
    row_record: &impl Fn(&str) -> bool,
) {
    let name = &effect.name;
    let where_ = match effect.place {
        Some(Place::Across) => "across tenants",
        Some(Place::Outside) => "outside any organisation",
        None => "",
    };
    let mut writes: Vec<String> = Vec::new();
    let mut reads: BTreeSet<String> = BTreeSet::new();
    each_stmt(&effect.body, &mut |stmt| {
        let (StmtKind::Write { path, .. } | StmtKind::Drop(path)) = &stmt.kind else { return };
        if !writes.contains(&path.root) {
            writes.push(path.root.clone());
        }
        if let StmtKind::Write { path, .. } = &stmt.kind
            && is_row(&path.root)
            && matches!(path.steps.last(), Some(Step::Field { name, .. }) if *name == tenant.field)
        {
            found.err(
                &stmt.span,
                format!("{} is the organisation a row belongs to, and a row is not moved to another", tenant.field),
                None,
            );
        }
    });
    walk_stmts(&effect.body, &mut |e| {
        if let ExprKind::Name(n) = &e.kind
            && prog.shared.contains(n)
        {
            reads.insert(n.clone());
        }
    });
    if effect.place.is_none() {
        for written in &writes {
            if !is_row(written) && !tenant.organisations.contains(written) {
                found.err(
                    span,
                    format!(
                        "effect {name} runs inside an organisation, and writes {written}, which is the whole program's"
                    ),
                    Some(format!("effect {name}(...) across tenants, or outside tenant, if that is where it runs")),
                );
            }
        }
    }
    // Outside any, it reads no organisation's rows. One that makes an organisation writes its first rows with it, its
    // first member among them, each new and saying it is of the organisation made: all of them are that
    // organisation's, which no one else reaches before the call commits, so they are one transaction (rule 1).
    if effect.place == Some(Place::Outside) {
        for read in &reads {
            if is_row(read) {
                found.err(
                    span,
                    format!("effect {name} runs outside any organisation, and reads {read}, whose rows are an organisation's"),
                    Some("read it in an effect that runs inside the organisation".into()),
                );
            }
        }
        let mut made: Vec<String> = Vec::new();
        each_stmt(&effect.body, &mut |stmt| {
            if let StmtKind::Write { path, .. } = &stmt.kind
                && path.root == tenant.collection
                && let Some(Step::Index(Expr { kind: ExprKind::Name(n), .. })) = path.steps.first()
                && !made.contains(n)
            {
                made.push(n.clone());
            }
        });
        walk_stmts(&effect.body, &mut |e| {
            let ExprKind::Record { name: rec, fields, .. } = &e.kind else { return };
            if !row_record(rec) {
                return;
            }
            let Some(given) = fields.iter().find(|one| one.name == tenant.field).map(|one| &one.value) else { return };
            if !matches!(&given.kind, ExprKind::Name(n) if made.contains(n)) {
                let help = match made.first() {
                    Some(first) => format!("{}: {first}", tenant.field),
                    None => format!(
                        "make the organisation here: {}[id] <- {} {{ id: id, ... }}",
                        lower(&tenant.collection),
                        tenant.record
                    ),
                };
                found.err(&given.span, format!("a row made outside any organisation is of the organisation the effect makes, and {} names another", tenant.field), Some(help));
            }
        });
    }
    if effect.place == Some(Place::Across) {
        let who: Vec<String> = effect
            .body
            .iter()
            .find_map(|stmt| match &stmt.kind {
                StmtKind::Allow(expr) => Some(expr),
                _ => None,
            })
            .map(|allow| {
                conjuncts(allow)
                    .into_iter()
                    .flat_map(|part| match &part.kind {
                        ExprKind::Binop { op, a, b } if op == "==" => vec![a.as_ref(), b.as_ref()],
                        _ => Vec::new(),
                    })
                    .filter_map(|side| match &side.kind {
                        ExprKind::Name(n) => Some(n.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !who.iter().any(|one| one == "operator" || one == "clock" || gates.contains(one)) {
            found.err(
                span,
                format!("effect {name} works across organisations, which only the operator, the clock, or a gate does"),
                Some("allow caller == operator".into()),
            );
        }
    }
    // An effect called in the same call runs in its place; a message sent across organisations names none to run in.
    let place_of = |callee: &str| prog.effect(callee).and_then(|one| one.place);
    let here = if where_.is_empty() { "inside an organisation" } else { where_ };
    let check_call = |found: &mut Found, callee: &str, at: &Span| {
        if prog.effect(callee).is_none() || place_of(callee) == effect.place {
            return;
        }
        found.err(
            at,
            format!(
                "effect {name} runs {here}, and {callee} runs {}, so it is not called in the same call",
                place_words(place_of(callee))
            ),
            Some(format!("after 0.ms {callee}(...)")),
        );
    };
    each_stmt(&effect.body, &mut |stmt| {
        match &stmt.kind {
            StmtKind::Call { name: callee, .. } => check_call(found, callee, &stmt.span),
            StmtKind::After(after) => {
                // A message runs in the organisation of the call that sent it, or of the one it made; one sent across
                // them names the one it runs in, which only the operator, the clock, and a gate choose.
                if let Some(in_) = &after.in_ {
                    if effect.place != Some(Place::Across) {
                        let theirs = if effect.place == Some(Place::Outside) {
                            "in the organisation it makes"
                        } else {
                            "in its own"
                        };
                        found.err(
                            &in_.span,
                            format!(
                                "effect {name} runs {here}, and its messages run {theirs}, so a message names no other"
                            ),
                            Some(format!("after 0.ms {}(...)", after.name)),
                        );
                    } else if after.exec.is_some() || place_of(&after.name).is_some() {
                        found.err(
                            &in_.span,
                            format!("{} runs in no one organisation, so the message names none", after.name),
                            Some(format!("after 0.ms {}(...)", after.name)),
                        );
                    }
                    return;
                }
                if after.exec.is_some() || effect.place != Some(Place::Across) {
                    return;
                }
                let targets = [
                    Some(&after.name),
                    after.then.as_ref().map(|one| &one.name),
                    after.compensate.as_ref().map(|one| &one.name),
                ];
                for target in targets.into_iter().flatten() {
                    if prog.effect(target).is_some_and(|one| one.place.is_none()) {
                        found.err(
                            &stmt.span,
                            format!("effect {name} works across organisations, and {target} runs inside one, which the message does not name"),
                            Some(format!("after 0.ms {}(...) in id", after.name)),
                        );
                    }
                }
            }
            _ => {}
        }
    });
    walk_stmts(&effect.body, &mut |e| {
        if let ExprKind::Call { name: callee, .. } = &e.kind {
            check_call(found, callee, &e.span);
        }
    });
    if effect.place.is_some() {
        walk_stmts(&effect.body, &mut |e| {
            if matches!(&e.kind, ExprKind::Name(n) if n == "tenant") {
                found.err(
                    &e.span,
                    format!("effect {name} runs {where_}, and in no one organisation, so it has no tenant"),
                    None,
                );
            }
        });
    }
}

/// Where a window is, checked once a screen's components are in place: a screen of an organisation opens in the one
/// the window is in, or the one its `go` names from a screen outside any; the home screen, where a window opens at
/// `/`, is outside any; and a screen outside any has no `tenant`. A program without a tenant has no places.
///
/// # Errors
///
/// Every mistake of where a window is.
#[allow(clippy::too_many_lines)]
pub fn check_tenant_screens(prog: &Program) -> Result<()> {
    let mut found = Found::default();
    let screens: Vec<(&ast::Screen, &Span)> = prog
        .screens
        .values()
        .filter_map(|at| match &prog.items[*at].kind {
            ItemKind::Screen(screen) => Some((screen.as_ref(), &prog.items[*at].span)),
            _ => None,
        })
        .collect();
    if prog.tenant.is_none() {
        for name in prog.effects.keys() {
            let effect = prog.effect(name).expect("an effect");
            if effect.place.is_some() {
                let span = prog.span(*prog.effects.get(name).expect("an effect"));
                found.err(
                    span,
                    format!("effect {name} says where it runs among organisations, and the program keeps none apart"),
                    Some("tenant Company members Member".into()),
                );
            }
        }
        for (screen, span) in &screens {
            if screen.outside {
                found.err(
                    span,
                    format!("screen {} says outside tenant, and the program keeps no organisations apart", screen.name),
                    Some("tenant Company members Member".into()),
                );
            }
        }
        return found.settle();
    }
    if let Some((home, span)) = screens.first()
        && !home.outside
    {
        found.err(
            span,
            format!(
                "screen {} is the home screen, where a window opens at /, in no organisation, so it says so",
                home.name
            ),
            Some("outside tenant".into()),
        );
    }
    for (screen, _) in &screens {
        each_ui(&screen.ui, &mut |node| {
            for action in ui_actions(node) {
                let Action::Go { name, in_, span, .. } = action else { continue };
                let Some(target) = prog.screen(name) else { continue };
                if let Some(in_) = in_
                    && target.outside
                {
                    found.err(
                        &in_.span,
                        format!("screen {} is outside any organisation, and go names one", target.name),
                        Some(format!("go {}(...)", target.name)),
                    );
                }
                if in_.is_none() && !target.outside && screen.outside {
                    found.err(
                        span,
                        format!(
                            "screen {} is of an organisation, and screen {} is outside any, so go says which",
                            target.name, screen.name
                        ),
                        Some(format!("go {}(...) in id", target.name)),
                    );
                }
            }
            // A window outside any organisation calls no effect of one, which would run in none.
            if !screen.outside {
                return;
            }
            for action in ui_actions(node) {
                let Action::Call { name, span, .. } = action else { continue };
                if let Some(effect) = prog.effect(name)
                    && effect.place.is_none()
                    && effect.name != "forget"
                {
                    found.err(
                        span,
                        format!(
                            "screen {} is outside any organisation, and {} runs inside one",
                            screen.name, effect.name
                        ),
                        Some(format!(
                            "call it from a screen of the organisation, or say effect {}(...) outside tenant",
                            effect.name
                        )),
                    );
                }
            }
        });
        if !screen.outside {
            continue;
        }
        let mut tenant_read = |e: &Expr| {
            if matches!(&e.kind, ExprKind::Name(n) if n == "tenant") {
                found.err(
                    &e.span,
                    format!("screen {} is outside any organisation, so it has no tenant", screen.name),
                    None,
                );
            }
        };
        walk_ui(&screen.ui, &mut tenant_read);
        walk_stmts(&screen.locals, &mut tenant_read);
        walk_stmts(&screen.presence, &mut tenant_read);
        walk_stmts(&screen.own, &mut tenant_read);
        if let Some(allow) = &screen.allow {
            walk_expr(allow, &mut tenant_read);
        }
    }
    // A window is told to a screen of an organisation in the one it is in, by an effect inside it; an effect outside
    // any, or across them, says which, as the one it made. A screen outside any is in none.
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        each_stmt(&effect.body, &mut |stmt| {
            let StmtKind::Tell { op, arg, in_, .. } = &stmt.kind else { return };
            if op != "go" {
                return;
            }
            let Some(target) = prog.screen(arg) else { return };
            if let Some(in_) = in_
                && target.outside
            {
                found.err(
                    &in_.span,
                    format!("screen {} is outside any organisation, and go names one", target.name),
                    Some(format!("tell go {}(...)", target.name)),
                );
            }
            if in_.is_none() && !target.outside && effect.place.is_some() {
                let runs =
                    if effect.place == Some(Place::Across) { "across tenants" } else { "outside any organisation" };
                found.err(
                    &stmt.span,
                    format!("effect {name} runs {runs}, and screen {} is of one, so the go says which", target.name),
                    Some(format!("tell go {}(...) in id", target.name)),
                );
            }
        });
    }
    found.settle()
}
