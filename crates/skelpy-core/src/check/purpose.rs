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
use super::pure::{pure_fields, read_of_a_person};
use super::through::{cutting, guards};
use super::typecheck::carries_personal;
use super::types::{Ty, TyKind};
use super::walk::{children, each_stmt, expr_names, inner_blocks, line_names, stmt_exprs, walk_expr, walk_stmts};
use crate::errors::{Found, Result, Span};
use crate::syntax::ast::{self, Expr, ExprKind, SType, Source, Step, Stmt, StmtKind};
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
    let fields = MadeFrom::new(prog, effect);
    let sender = User::Effect(effect);
    each_asked(prog, &effect.body, &mut |part, conds| {
        let Part::Value(e) = part else { return };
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
                        "whether {call} is sent depends on {}, which tells {} a person's data, and says no purpose",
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

// What an effect does, as its sends are read: a statement of it or a line of a value, or an expression.
enum Part<'a> {
    Line(&'a Stmt),
    Value(&'a Expr),
}

// Each statement and expression of an effect, and those of the lines of its values, with the conditions on a person's value
// that decide whether it is reached: of each `if`, `match`, and list around it; of each loop, what says how many turns it
// does and what cuts one short; and what decided, before it, whether the effect ended there, by an `allow`, a `reject`, or
// a `?` under a condition.
struct Asks<'a, 'v, V> {
    prog: &'a Program,
    conds: Vec<&'a Expr>,
    // How many of the first of them hold to the end.
    kept: usize,
    // Whether the lines are read only for what ends the effect in them, as those of a loop are before its first turn.
    ahead: bool,
    visit: &'v mut V,
}

fn each_asked<'a>(prog: &'a Program, stmts: &'a [Stmt], visit: &mut impl FnMut(Part<'a>, &[&'a Expr])) {
    Asks { prog, conds: Vec::new(), kept: 0, ahead: false, visit }.lines(stmts);
}

impl<'a, V: FnMut(Part<'a>, &[&'a Expr])> Asks<'a, '_, V> {
    // What is read next is under those of some conditions that are a person's.
    fn under(&mut self, conds: impl IntoIterator<Item = &'a Expr>, read: impl FnOnce(&mut Self)) {
        let around = self.conds.len();
        conds.into_iter().for_each(|cond| self.add(cond));
        read(self);
        self.conds.truncate(around.max(self.kept));
    }

    fn add(&mut self, cond: &'a Expr) {
        if whose(self.prog, cond).is_some() && !self.conds.iter().any(|one| std::ptr::eq(*one, cond)) {
            self.conds.push(cond);
        }
    }

    // The effect may end here: what decided that it is reached, and that it does not, decides all that comes after.
    fn may_end(&mut self) {
        self.kept = self.conds.len();
    }

    fn see(&mut self, part: Part<'a>) {
        if !self.ahead {
            (self.visit)(part, &self.conds);
        }
    }

    fn lines(&mut self, lines: &'a [Stmt]) {
        for line in lines {
            self.see(Part::Line(line));
            // The condition of a `while` is worked out again after each turn, and the list of a `for` once.
            let (again, conds) = match &line.kind {
                StmtKind::If { cond, .. } => (false, vec![cond]),
                StmtKind::For { list, .. } => (false, vec![list]),
                StmtKind::Each { list, body, .. } => (false, std::iter::once(list).chain(cutting(body)).collect()),
                StmtKind::While { cond, body } => (true, std::iter::once(cond).chain(cutting(body)).collect()),
                _ => (false, Vec::new()),
            };
            if !self.ahead && matches!(line.kind, StmtKind::For { .. } | StmtKind::Each { .. } | StmtKind::While { .. })
            {
                // What ends the effect in one turn decides the lines before it in the next.
                self.ahead = true;
                self.lines(std::slice::from_ref(line));
                self.ahead = false;
            }
            let values = |asks: &mut Self| stmt_exprs(line).into_iter().for_each(|e| asks.value(e));
            if !again {
                values(self);
            }
            self.under(conds, |asks| {
                if again {
                    values(asks);
                }
                for block in inner_blocks(line) {
                    asks.lines(block);
                }
            });
            match &line.kind {
                StmtKind::Allow(cond) => {
                    self.add(cond);
                    self.may_end();
                }
                StmtKind::Reject(_) | StmtKind::Return(_) => self.may_end(),
                _ => {}
            }
        }
    }

    fn value(&mut self, e: &'a Expr) {
        self.see(Part::Value(e));
        match &e.kind {
            ExprKind::Block(lines) => return self.lines(lines),
            // What ends a function is not the effect.
            ExprKind::Lambda(_) => {
                let (around, kept) = (self.conds.len(), self.kept);
                for child in children(e) {
                    self.value(child);
                }
                self.conds.truncate(around);
                self.kept = kept;
                return;
            }
            _ => {}
        }
        let guards = guards(e);
        for child in children(e) {
            let others = guards.iter().copied().filter(|guard| !std::ptr::eq(*guard, child));
            self.under(others, |asks| asks.value(child));
        }
        // What a `?` asks is no person's (`personal_effect.rs`): only what decides whether it is asked is told.
        if matches!(e.kind, ExprKind::Try(_)) {
            self.may_end();
        }
    }
}

// The personal fields of records a value of an effect is made from, as `Record.field`: those it reads, those the names it
// reads were made from, of lets, of the items of loops, and what a condition finds, and those the pures it calls read,
// through the pures they call. What a `var` is given was made from what decided it too. A name the effect does not make, a
// parameter, is made from no field.
struct MadeFrom<'a> {
    prog: &'a Program,
    made: HashMap<String, Vec<&'a Expr>>,
}

impl<'a> MadeFrom<'a> {
    fn new(prog: &'a Program, effect: &'a ast::Effect) -> MadeFrom<'a> {
        let mut made: HashMap<String, Vec<&Expr>> = HashMap::new();
        each_asked(prog, &effect.body, &mut |part, conds| {
            let names = match part {
                Part::Line(line) => line_names(line),
                Part::Value(e) => expr_names(e),
            };
            for (name, of) in names {
                made.entry(name.to_string()).or_default().push(of);
            }
            if let Part::Line(Stmt { kind: StmtKind::Assign { name, .. }, .. }) = part {
                made.entry(name.clone()).or_default().extend(conds);
            }
        });
        MadeFrom { prog, made }
    }

    fn of_expr(&self, e: &Expr) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.add(e, &mut HashSet::new(), &mut out);
        out
    }

    fn add(&self, e: &Expr, seen: &mut HashSet<String>, out: &mut BTreeSet<String>) {
        let mut names = Vec::new();
        walk_expr(e, &mut |part| match &part.kind {
            ExprKind::Name(n) if self.made.contains_key(n) => names.push(n.clone()),
            ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } if self.prog.pures.contains(name) => {
                out.extend(pure_fields(self.prog, name).iter().cloned());
            }
            _ => out.extend(read_of_a_person(self.prog, part)),
        });
        for n in names {
            if seen.insert(n.clone()) {
                self.made[&n].iter().for_each(|expr| self.add(expr, seen, out));
            }
        }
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
