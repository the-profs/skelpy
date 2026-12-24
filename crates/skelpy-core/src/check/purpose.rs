//! What a person's data is kept for, and how long (docs/design/personal.md). A field says it, `personal note of owner:
//! Text keep 2.years for support`, and every declaration that uses the field, reading it, writing it, or showing or
//! sending it, says one of its purposes: a use outside them does not compile. Each declaration answers for its own uses,
//! so a pure that reads the field says it, and the effect that calls the pure does not.
//!
//! A person's data goes to another system, a model, a service over HTTP, or a database a query asks, only by a call
//! that says what for, `helper.ask(prompt) for support`: a purpose of the effect, and of every field what is sent was
//! made from, however many lets and pures it went through.

use super::expr::{is_database, waits_on};
use super::personal::whose;
use super::program::{Program, Send};
use super::typecheck::carries_personal;
use super::types::{Ty, TyKind};
use super::walk::{children, each_stmt, inner_blocks, stmt_exprs, walk_expr, walk_stmts};
use crate::errors::{Found, Result, Span};
use crate::syntax::ast::{self, Expr, ExprKind, SType, Source, Step, StmtKind};
use crate::syntax::show::{show_expr, show_type};
use std::collections::{BTreeSet, HashMap, HashSet};

// A declaration that uses a person's field: an effect, a pure, a view, or a message.
#[derive(Clone, Copy)]
enum User<'a> {
    Effect(&'a ast::Effect),
    Pure(&'a ast::Pure),
    View(&'a ast::View),
    Message(&'a ast::Message),
}

impl User<'_> {
    fn kind(self) -> &'static str {
        match self {
            User::Effect(_) => "effect",
            User::Pure(_) => "pure",
            User::View(_) => "view",
            User::Message(_) => "message",
        }
    }

    fn name(&self) -> &str {
        match self {
            User::Effect(one) => &one.name,
            User::Pure(one) => &one.name,
            User::View(one) => &one.name,
            User::Message(one) => &one.name,
        }
    }

    fn purposes(&self) -> Option<&Vec<String>> {
        match self {
            User::Effect(one) => one.purposes.as_ref(),
            User::Pure(one) => one.purposes.as_ref(),
            User::View(one) => one.purposes.as_ref(),
            User::Message(one) => one.purposes.as_ref(),
        }
    }

    // How a declaration that says a purpose starts: `effect open(...) for support`.
    fn header(&self) -> String {
        let ret = |ret: Option<&SType>| ret.map(|ret| format!(" -> {}", show_type(ret))).unwrap_or_default();
        match self {
            User::View(one) => format!("view {}({})", one.name, one.of),
            User::Message(one) => format!("message {}({})", one.name, one.of),
            User::Effect(one) => format!("effect {}(...){}", one.name, ret(one.ret.as_ref())),
            User::Pure(one) => format!("pure {}(...){}", one.name, ret(Some(&one.ret))),
        }
    }
}

/// Checks what each use of a person's field is for, and what each call to another system sends a person's data for,
/// and keeps the sends.
///
/// # Errors
///
/// Every use outside what a field is kept for, and every send that does not say what for.
#[allow(clippy::too_many_lines)]
pub fn check_purposes(prog: &mut Program) -> Result<()> {
    let mut found = Found::default();
    let mut used: HashSet<String> = HashSet::new();
    let mut sends = Vec::new();
    {
        let prog = &*prog;
        let known = |found: &mut Found, names: Option<&Vec<String>>, span: &Span| {
            for name in names.into_iter().flatten() {
                if !prog.purposes.contains(name) {
                    found.err(
                        span,
                        format!("{name} is not a purpose"),
                        Some(format!("purpose {name} \"what it is for\", which the record of processing says")),
                    );
                }
            }
        };
        for (name, at) in prog.records.iter() {
            let record = prog.record(name).expect("a record");
            for field in &record.fields {
                let span = field.span.as_ref().unwrap_or_else(|| prog.span(*at));
                known(&mut found, field.purposes.as_ref(), span);
                used.extend(field.purposes.iter().flatten().cloned());
                if field.personal.is_none() && field.purposes.is_some() {
                    found.err(
                        span,
                        format!(
                            "{}.{} is no person's, and only a person's data is kept for a purpose",
                            record.name, field.name
                        ),
                        Some(format!("personal {} of <the field that names the person>", field.name)),
                    );
                }
                if field.personal.is_none() && field.keep.is_some() {
                    found.err(
                        span,
                        format!(
                            "{}.{} is no person's, and only a person's data is cleared after a time",
                            record.name, field.name
                        ),
                        Some("remove keep, or say whose it is".into()),
                    );
                }
            }
        }
        let mut users: Vec<(User, &Span)> = Vec::new();
        for (_, at) in prog.effects.iter() {
            if let ast::ItemKind::Effect(one) = &prog.items[*at].kind {
                users.push((User::Effect(one), prog.span(*at)));
            }
        }
        for (_, at) in prog.pures.iter() {
            if let ast::ItemKind::Pure(one) = &prog.items[*at].kind {
                users.push((User::Pure(one), prog.span(*at)));
            }
        }
        for (_, at) in prog.views.iter() {
            if let ast::ItemKind::View(one) = &prog.items[*at].kind {
                users.push((User::View(one), prog.span(*at)));
            }
        }
        for (_, at) in prog.messages.iter() {
            if let ast::ItemKind::Message(one) = &prog.items[*at].kind {
                users.push((User::Message(one), prog.span(*at)));
            }
        }
        for (user, span) in &users {
            known(&mut found, user.purposes(), span);
        }
        // A use of a field kept for purposes, by a declaration that says none of them.
        let use_field = |found: &mut Found, user: User, record: Option<&str>, field: &str, span: &Span| {
            let Some(purposes) = record
                .and_then(|record| prog.record(record))
                .and_then(|record| record.fields.iter().find(|item| item.name == field))
                .and_then(|item| item.purposes.as_ref())
            else {
                return;
            };
            if purposes.iter().any(|name| user.purposes().is_some_and(|said| said.contains(name))) {
                return;
            }
            let kept = format!("{}.{field}, which is kept for {}", record.unwrap_or_default(), purposes.join(", "));
            let said = user.purposes().map_or_else(
                || ", and says no purpose".to_string(),
                |said| format!(", and is for {}", said.join(", ")),
            );
            found.err(
                span,
                format!("{} {} uses {kept}{said}", user.kind(), user.name()),
                Some(format!("{} for {}, if that is what it is for", user.header(), purposes[0])),
            );
        };
        let exprs = |found: &mut Found, user: User, e: &Expr| match &e.kind {
            ExprKind::Field { name, at, rec, .. } => {
                use_field(found, user, rec.as_deref(), name, at.as_ref().unwrap_or(&e.span));
            }
            ExprKind::Record { name, fields } => {
                for given in fields {
                    use_field(found, user, Some(name), &given.name, given.at.as_ref().unwrap_or(&e.span));
                }
            }
            _ => {}
        };
        for (user, span) in &users {
            match user {
                User::View(ast::View { of, fields, .. }) | User::Message(ast::Message { of, fields, .. }) => {
                    for field in fields {
                        use_field(&mut found, *user, Some(of), field, span);
                    }
                }
                User::Pure(pure) => walk_expr(&pure.body, &mut |e| exprs(&mut found, *user, e)),
                // `forget` is the person's right, not a use of what it clears.
                User::Effect(effect) if effect.name == "forget" => {}
                User::Effect(effect) => {
                    walk_stmts(&effect.body, &mut |e| exprs(&mut found, *user, e));
                    each_stmt(&effect.body, &mut |stmt| {
                        let StmtKind::Write { path, .. } = &stmt.kind else { return };
                        for step in &path.steps {
                            if let Step::Field { name, at, rec } = step {
                                use_field(&mut found, *user, rec.as_deref(), name, at.as_ref().unwrap_or(&stmt.span));
                            }
                        }
                    });
                }
            }
        }
        for (user, _) in &users {
            if let User::Effect(effect) = user {
                check_sends(prog, effect, &mut found, &mut used, &mut sends);
            }
        }
        for (name, at) in prog.purposes.iter() {
            if !used.contains(name) {
                found.err(
                    prog.span(*at),
                    format!("nothing is kept for {name}"),
                    Some("say it on the fields kept for it, personal note of owner: Text for ..., or remove it".into()),
                );
            }
        }
    }
    prog.sends.extend(sends);
    found.settle()
}

// The calls of an effect that send to another system: each that sends a person's data says a purpose, and one that
// sends none says none.
#[allow(clippy::too_many_lines)]
fn check_sends(
    prog: &Program,
    effect: &ast::Effect,
    found: &mut Found,
    used: &mut HashSet<String>,
    sends: &mut Vec<Send>,
) {
    let mut fields = MadeFrom::new(prog, effect);
    let sender = User::Effect(effect);
    each_asked(prog, &effect.body, &mut Vec::new(), &mut |e, conds| {
        let ExprKind::Method { recv, name, args, purpose, .. } = &e.kind else { return };
        let call = format!("{}.{name}(...)", if let ExprKind::Name(n) = &recv.kind { n.as_str() } else { "..." });
        let Some(secret) = waits_on(prog, e) else {
            if let Some(purpose) = purpose {
                found.err(
                    &purpose.span,
                    format!("for says what a call to another system sends a person's data for, and {call} is not one"),
                    Some("remove it".into()),
                );
            }
            return;
        };
        // A query's text is the program's; what it sends are its values.
        let sent = if is_database(secret.source) { args.get(1..).unwrap_or_default() } else { args.as_slice() };
        let type_of = |arg: &Expr| prog.types.get(&arg.id);
        let personal: Vec<&Expr> = sent
            .iter()
            .filter(|arg| type_of(arg).is_some_and(|t| t.marks.personal.is_some() || carries_personal(prog, t)))
            .collect();
        // What a person's value decides to send says something of it, whatever is sent.
        let decided = personal.is_empty() && !conds.is_empty();
        let mut from: BTreeSet<String> = BTreeSet::new();
        for cond in conds {
            from.extend(fields.of_expr(cond));
        }
        for arg in &personal {
            from.extend(fields.of_expr(arg));
            if let Some(t) = type_of(arg) {
                from.extend(carried(prog, t));
            }
        }
        let kept: Vec<(String, &Vec<String>)> = from
            .iter()
            .filter_map(|field| {
                let (record, name) = field.split_once('.').unwrap_or((field, ""));
                let purposes = prog.record(record)?.fields.iter().find(|item| item.name == name)?.purposes.as_ref()?;
                Some((field.clone(), purposes))
            })
            .collect();
        let Some(purpose) = purpose else {
            if personal.is_empty() && !decided {
                return;
            }
            let offered = kept
                .first()
                .map(|(_, purposes)| purposes[0].clone())
                .or_else(|| effect.purposes.as_ref().and_then(|all| all.first().cloned()))
                .or_else(|| prog.purposes.keys().next().map(str::to_string));
            let help = match offered {
                Some(offered) => format!("{call} for {offered}, if that is what it is for"),
                None => format!("purpose <name> \"what it is for\", and {call} for <name>"),
            };
            found.err(
                &e.span,
                if decided {
                    format!(
                        "{call} is sent only when {} holds, which tells {} a person's data, and says no purpose",
                        conds.iter().map(|cond| show_expr(cond)).collect::<Vec<_>>().join(" and "),
                        secret.name
                    )
                } else {
                    format!("{call} sends a person's data to {}, and says no purpose", secret.name)
                },
                Some(help),
            );
            return;
        };
        let wanted = &purpose.name;
        if personal.is_empty() && !decided {
            found.err(
                &purpose.span,
                format!("{call} sends nothing of a person's, and needs no purpose"),
                Some(format!("remove for {wanted}")),
            );
            return;
        }
        if !prog.purposes.contains(wanted) {
            found.err(
                &purpose.span,
                format!("{wanted} is not a purpose"),
                Some(format!("purpose {wanted} \"what it is for\", which the record of processing says")),
            );
            return;
        }
        used.insert(wanted.clone());
        sends.push(Send {
            effect: effect.name.clone(),
            system: secret.name.clone(),
            purpose: wanted.clone(),
            fields: from.iter().cloned().collect(),
        });
        // forget clears every copy the program makes, and could not reach one kept by another system. A query only reads
        // what it is sent.
        if !is_database(secret.source) && !secret.keeps_nothing && secret.forget_path.is_none() {
            let help = if secret.source == Source::Http {
                format!(
                    "secret {0} = http(...) forget \"/people/{{id}}\", the path where {0} deletes a person, or keeps nothing, if it keeps nothing of what it is sent",
                    secret.name
                )
            } else {
                format!(
                    "secret {0} = model(...) keeps nothing, if {0} keeps nothing of what it is sent; otherwise send it nothing of a person's",
                    secret.name
                )
            };
            found.err(
                &e.span,
                format!(
                    "{call} sends a person's data to {}, which may keep it where forget does not reach",
                    secret.name
                ),
                Some(help),
            );
        }
        if !effect.purposes.as_ref().is_some_and(|all| all.contains(wanted)) {
            let said = effect
                .purposes
                .as_ref()
                .map_or_else(|| ", and says no purpose".to_string(), |all| format!(", and is for {}", all.join(", ")));
            found.err(
                &purpose.span,
                format!("effect {} sends to {} for {wanted}{said}", effect.name, secret.name),
                Some(format!("{} for {wanted}, if that is what it is for", sender.header())),
            );
        }
        for (field, purposes) in &kept {
            if !purposes.contains(wanted) {
                found.err(
                    &purpose.span,
                    format!("{call} sends {field}, which is kept for {}, for {wanted}", purposes.join(", ")),
                    Some(format!(
                        "{call} for {}, if that is what it is for, or keep {field} for {wanted} too",
                        purposes[0]
                    )),
                );
            }
        }
    });
}

// Each expression of an effect, with the conditions on a person's value that decide whether it is worked out: of each
// `if` around it and each `for` over a list one chose.
fn each_asked<'a>(
    prog: &Program,
    stmts: &'a [ast::Stmt],
    conds: &mut Vec<&'a Expr>,
    visit: &mut impl FnMut(&'a Expr, &[&'a Expr]),
) {
    fn within<'a>(
        prog: &Program,
        e: &'a Expr,
        conds: &mut Vec<&'a Expr>,
        visit: &mut impl FnMut(&'a Expr, &[&'a Expr]),
    ) {
        visit(e, conds);
        let guard = match &e.kind {
            ExprKind::If { cond, .. } => Some(&**cond),
            ExprKind::Binop { op, a, .. } if op == "and" || op == "or" => Some(&**a),
            _ => None,
        };
        for child in children(e) {
            let guarded = guard.filter(|guard| !std::ptr::eq(*guard, child) && whose(prog, guard).is_some());
            conds.extend(guarded);
            within(prog, child, conds, visit);
            conds.truncate(conds.len() - usize::from(guarded.is_some()));
        }
    }
    for stmt in stmts {
        for e in stmt_exprs(stmt) {
            within(prog, e, conds, visit);
        }
        let guard = match &stmt.kind {
            StmtKind::If { cond, .. } => Some(cond),
            StmtKind::For { list, .. } => Some(list),
            _ => None,
        }
        .filter(|guard| whose(prog, guard).is_some());
        conds.extend(guard);
        for block in inner_blocks(stmt) {
            each_asked(prog, block, conds, visit);
        }
        conds.truncate(conds.len() - usize::from(guard.is_some()));
    }
}

// The personal fields of records a value of an effect is made from, as `Record.field`: those it reads, those the lets,
// the items of loops, and the names a condition finds were made from, and those the pures it calls read, through the pures they call. A
// name the effect does not make, a parameter, is made from no field.
struct MadeFrom<'a> {
    prog: &'a Program,
    made: HashMap<String, Vec<&'a Expr>>,
    pures: HashMap<String, BTreeSet<String>>,
}

impl<'a> MadeFrom<'a> {
    fn new(prog: &'a Program, effect: &'a ast::Effect) -> MadeFrom<'a> {
        let mut made: HashMap<String, Vec<&Expr>> = HashMap::new();
        each_stmt(&effect.body, &mut |stmt| match &stmt.kind {
            StmtKind::Let { name, expr } => made.entry(name.clone()).or_default().push(expr),
            StmtKind::For { item, list, .. } => made.entry(item.clone()).or_default().push(list),
            _ => {}
        });
        // `name is some(found)`, in a condition or inside an expression.
        walk_stmts(&effect.body, &mut |e| {
            let (found, of) = match &e.kind {
                ExprKind::Is { a, pattern } => (pattern.named(), &**a),
                ExprKind::Match(one) => (one.held.as_ref(), &one.of),
                _ => return,
            };
            if let Some(found) = found {
                made.entry(found.clone()).or_default().push(of);
            }
        });
        MadeFrom { prog, made, pures: HashMap::new() }
    }

    fn of_expr(&mut self, e: &Expr) -> BTreeSet<String> {
        let made = std::mem::take(&mut self.made);
        let out = self.of(e, &mut HashSet::new(), &made);
        self.made = made;
        out
    }

    // The names a pure's body uses are its own, so it is read without the effect's.
    fn of(&mut self, e: &Expr, seen: &mut HashSet<String>, lets: &HashMap<String, Vec<&'a Expr>>) -> BTreeSet<String> {
        let prog = self.prog;
        let mut out = BTreeSet::new();
        let mut names = Vec::new();
        let mut called = Vec::new();
        walk_expr(e, &mut |part| match &part.kind {
            ExprKind::Field { name, rec: Some(rec), .. } => {
                if prog.record(rec).is_some_and(|record| {
                    record.fields.iter().any(|item| item.name == *name && item.personal.is_some())
                }) {
                    out.insert(format!("{rec}.{name}"));
                }
            }
            ExprKind::Name(n) if lets.contains_key(n) => names.push(n.clone()),
            ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } if prog.pures.contains(name) => {
                called.push(name.clone());
            }
            _ => {}
        });
        for n in names {
            if seen.insert(n.clone()) {
                for expr in &lets[&n] {
                    out.extend(self.of(expr, seen, lets));
                }
            }
        }
        for name in called {
            out.extend(self.pure(&name));
        }
        out
    }

    fn pure(&mut self, name: &str) -> BTreeSet<String> {
        if let Some(known) = self.pures.get(name) {
            return known.clone();
        }
        self.pures.insert(name.to_string(), BTreeSet::new());
        let body = &self.prog.pure(name).expect("a pure").body;
        let out = self.of(body, &mut HashSet::new(), &HashMap::new());
        self.pures.insert(name.to_string(), out.clone());
        out
    }
}

// The personal fields a value of a kind holds whole: a row sent is all of its person's fields, and those of the
// records inside it.
fn carried(prog: &Program, ty: &Ty) -> Vec<String> {
    fn held(prog: &Program, record: &str, seen: &mut HashSet<String>) -> Vec<String> {
        fn inner(prog: &Program, ty: &SType, seen: &mut HashSet<String>) -> Vec<String> {
            let mut out = if prog.records.contains(&ty.name) { held(prog, &ty.name, seen) } else { Vec::new() };
            for arg in &ty.args {
                out.extend(inner(prog, arg, seen));
            }
            out
        }
        if !seen.insert(record.to_string()) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for item in prog.record(record).map(|record| record.fields.as_slice()).unwrap_or_default() {
            if item.personal.is_some() {
                out.push(format!("{record}.{}", item.name));
            }
            out.extend(inner(prog, &item.ty, seen));
        }
        out
    }
    match &ty.kind {
        TyKind::Rec(name) => held(prog, name, &mut HashSet::new()),
        _ => ty.holds().into_iter().flat_map(|of| carried(prog, of)).collect(),
    }
}
