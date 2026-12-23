//! What is personal is a field of a record, and a value of a record that holds one carries it. The type checker writes
//! on each field it reads the record it is read from, so the passes here that read it run after it and ask the record.

use super::program::{Mode, Program, QueueNeed};
use super::pure::pure_reads;
use super::typecheck::{carries_personal, holds_any};
use super::types::Whose;
use super::walk::{
    any_stmt, children, conjuncts, each_stmt, free_names, inner_blocks, mentions_field, walk_expr, walk_stmts,
};
use crate::errors::{CompileError, Replace, Result, Span, fail, fail_help};
use crate::syntax::ast::{
    self, Aggregate, Expr, ExprKind, ItemKind, Owned, Path, Pattern, SType, Step, Stmt, StmtKind,
};
use crate::syntax::show::{show_expr, show_path, show_type};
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

/// Whom a field a view gives to some people reaches, as the program writes it: `author`, or `course.teachers`.
#[must_use]
pub fn show_owned(owned: &Owned) -> String {
    match &owned.relation {
        Some(relation) => format!("{}.{}", owned.to, relation.rsplit('.').next().unwrap_or(relation)),
        None => owned.to.clone(),
    }
}

/// `note to author` in a view: the field reaches the window of the person the row's `author` names, and every other
/// window receives it empty, so a screen reads it as an Option. A personal field already reaches only its subject.
///
/// # Errors
///
/// The first field that names no one, or that would reach someone without a purpose.
pub fn check_owned(prog: &Program, view: &ast::View) -> Result<()> {
    let Some(record) = prog.record(&view.of) else { return Ok(()) };
    for owned in &view.owned {
        let Some(found) = record.fields.iter().find(|field| field.name == owned.name) else { continue };
        let span = &owned.span;
        let Some(to) = record.fields.iter().find(|field| field.name == owned.to) else {
            return fail(span, format!("{} is not a field of {}", owned.to, record.name));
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
                    view.of
                ),
            );
        }
    }
    Ok(())
}

// Whose a value is, by its kind: the caller's own, someone else's, or no one's.
fn whose(prog: &Program, e: &Expr) -> Option<Whose> {
    prog.types.get(&e.id).and_then(|t| t.marks.personal)
}

fn carries(prog: &Program, e: &Expr) -> bool {
    prog.types.get(&e.id).is_some_and(|t| carries_personal(prog, t))
}

/// Checks what is done with a person's value: it is written into a field of theirs, sent only to an effect that files
/// it under them, never shown to a window but through a view, and published only as a sum of many. And writes on each
/// write the parameters it files as a person's, and on each `declassify` the aggregate it publishes.
///
/// # Errors
///
/// The first thing done with a person's value that would let it reach someone else, or stay where forget cannot clear
/// it.
pub fn check_personal(prog: &mut Program) -> Result<()> {
    let mut files: HashMap<usize, Vec<String>> = HashMap::new();
    let mut published: HashMap<u32, Expr> = HashMap::new();
    {
        let prog = &*prog;
        check_view_allows(prog)?;
        for (name, at) in prog.records.iter() {
            let record = prog.record(name).expect("a record");
            for field in &record.fields {
                if let Some(of) = &field.personal
                    && !record.fields.iter().any(|other| other.name == *of)
                {
                    return fail(prog.span(*at), format!("personal of {of} is not a field of {}", record.name));
                }
            }
        }
        for name in prog.effects.keys() {
            let effect = prog.effect(name).expect("an effect");
            check_effect(prog, effect)?;
            check_sent_as_personal(prog, effect, &mut files)?;
            check_declassify(prog, effect, &mut published)?;
        }
    }
    for item in &mut prog.items {
        let ItemKind::Effect(effect) = &mut item.kind else { continue };
        super::walk::each_stmt_mut(&mut effect.body, &mut |stmt| {
            let place = std::ptr::from_ref(&*stmt) as usize;
            if let Some(found) = files.remove(&place)
                && let StmtKind::Write { files, .. } = &mut stmt.kind
            {
                *files = Some(found);
            }
        });
        super::walk::walk_stmts_mut(&mut effect.body, &mut |e| {
            if let Some(total) = published.get(&e.id)
                && let ExprKind::Declassify { expr: inner, .. } = &mut e.kind
            {
                **inner = total.clone();
            }
        });
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn check_effect(prog: &Program, effect: &ast::Effect) -> Result<()> {
    for param in &effect.params {
        let Some(of) = &param.personal else { continue };
        let known = of == "caller" || effect.params.iter().any(|other| other.name == *of);
        if !known {
            return fail(&param.span, format!("personal of {of} is not known before the queues"));
        }
        // What a person types is theirs. Only the operator files a value as someone else's, and the clock one that a
        // message brings, which the effect that sent it filed under the same person.
        if of != "caller" && !allows_only(effect, "operator") && !allows_only(effect, "clock") {
            return fail_help(
                &param.span,
                format!("{} would be {of}'s, and what a caller sends is the caller's", param.name),
                format!("write personal {} of caller, or allow caller == operator to enter someone's data", param.name),
            );
        }
    }
    // An `allow` answers the caller with `ok` or `forbidden`, so it cannot depend on another person's value.
    for stmt in &effect.body {
        if let StmtKind::Allow(expr) = &stmt.kind
            && whose(prog, expr) == Some(Whose::Other)
        {
            return fail_help(
                &stmt.span,
                "an allow cannot read a personal value",
                "an allow answers the caller; read the row's owner, such as held.id == caller, and not what is personal",
            );
        }
    }
    walk(prog, effect, &effect.body)
}

// What is personal is so by its kind, `Personal[T]`, which the type checker carries through every `let`, item, and
// pure. It is someone else's when it is not the caller's own. A refusal goes to the caller, so a condition on the
// caller's own may refuse.
#[allow(clippy::too_many_lines)]
fn walk(prog: &Program, effect: &ast::Effect, stmts: &[Stmt]) -> Result<()> {
    let personal = |e: &Expr| whose(prog, e).is_some();
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Result(expr) if personal(expr) => {
                return fail(&stmt.span, "a personal value needs a personal field");
            }
            StmtKind::Write { path, expr, .. } if personal(expr) => check_personal_write(prog, path, expr, &stmt.span)?,
            _ => {}
        }
        let (args, sends): (Vec<&Expr>, Vec<(&str, &[Expr])>) = match &stmt.kind {
            StmtKind::After(after) => {
                let mut args: Vec<&Expr> = after.args.iter().collect();
                let mut sends: Vec<(&str, &[Expr])> =
                    vec![(if after.exec.is_some() { "" } else { after.name.as_str() }, after.args.as_slice())];
                for call in after.then.iter().chain(&after.compensate) {
                    args.extend(&call.args);
                    sends.push((&call.name, &call.args));
                }
                args.extend(&after.key);
                (args, sends)
            }
            StmtKind::Stop { args, .. } | StmtKind::Tell { args, .. } => (args.iter().collect(), Vec::new()),
            StmtKind::Call { name, args, .. } => (args.iter().collect(), vec![(name.as_str(), args.as_slice())]),
            _ => (Vec::new(), Vec::new()),
        };
        let message = matches!(stmt.kind, StmtKind::After(_));
        for arg in args {
            if !personal(arg) {
                continue;
            }
            // `forget` clears the log and the state, and could not reach a row of another database.
            if let StmtKind::After(after) = &stmt.kind
                && after.exec.is_some()
            {
                return fail_help(
                    &arg.span,
                    "a personal value is not written to a database, where forget could not clear it",
                    "write the person's Id, and keep what is personal in the program's state",
                );
            }
            // A message or a call may carry it to an effect that files it under the same person.
            let sent = sends.iter().find(|(_, given)| given.iter().any(|one| std::ptr::eq(one, arg)));
            if let Some((name, given)) = sent
                && filed_as_same(prog, effect, name, given, arg, message)
            {
                continue;
            }
            let err = CompileError::new(stmt.span.clone(), "a personal value needs a personal field");
            if sent.is_none() {
                return Err(err);
            }
            let subject = subject_of(prog, effect, arg, &mut HashSet::new())
                .map_or_else(|| "the person it belongs to".to_string(), |subject| show_expr(&subject));
            return Err(err
                .help(format!("the effect it goes to takes it as personal ... of a parameter, given {subject} here")));
        }
        // A window keeps what it is given, so a personal value, or a record that holds one, does not reach it by `=` or a
        // `tell`: it reaches a window through a view or a message, which seal it for anyone else. What a refusal says is
        // read by whoever called, so it does not show a personal value.
        if let StmtKind::Reject(text) = &stmt.kind
            && personal(text)
        {
            return fail_help(
                &text.span,
                "a refusal cannot show a personal value",
                "say what is wrong without the value",
            );
        }
        let given: Vec<&Expr> = match &stmt.kind {
            StmtKind::Assign { expr, .. } => vec![expr],
            StmtKind::Tell { args, .. } => args.iter().collect(),
            _ => Vec::new(),
        };
        let by = if matches!(stmt.kind, StmtKind::Assign { .. }) { "=" } else { "tell" };
        for value in given {
            if personal(value) || carries(prog, value) {
                return fail_help(
                    &value.span,
                    format!("a personal value cannot be given to a window by {by}"),
                    "show it through a view, which only its subject sees whole",
                );
            }
        }
        if let StmtKind::If { cond, then, els } = &stmt.kind {
            let tells = |s: &Stmt| matches!(s.kind, StmtKind::Tell { .. });
            let any = |pred: &dyn Fn(&Stmt) -> bool| any_stmt(then, &pred) || any_stmt(els, &pred);
            if whose(prog, cond) == Some(Whose::Other)
                && any(&|s| matches!(s.kind, StmtKind::Reject(_) | StmtKind::Tell { .. }))
            {
                return fail(&stmt.span, "a personal condition cannot reject or tell");
            }
            if personal(cond) && any(&tells) {
                return fail(&stmt.span, "a personal condition cannot tell");
            }
        }
        for block in inner_blocks(stmt) {
            walk(prog, effect, block)?;
        }
    }
    Ok(())
}

// A set of names in the order they were first given.
fn add(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|one| one == name) {
        list.push(name.to_string());
    }
}

// What each parameter that reaches a personal field reaches: whose fields, by the expression that names each person.
type Flow = Vec<(String, Vec<String>)>;

// Adds to what a parameter reaches.
fn merge(out: &mut Flow, name: &str, whose: &[String]) {
    match out.iter_mut().find(|(one, _)| one == name) {
        Some((_, known)) => {
            for one in whose {
                add(known, one);
            }
        }
        None => out.push((name.to_string(), whose.to_vec())),
    }
}

// The parameters an expression is made from, by the names it reads.
fn made_from(origins: &HashMap<String, Vec<String>>, e: &Expr) -> Vec<String> {
    let mut out = Vec::new();
    for name in free_names(e, &BTreeSet::new()) {
        for one in origins.get(&name).into_iter().flatten() {
            add(&mut out, one);
        }
    }
    out
}

// What the names in reach of an expression are: the parameters each is made from, and, of a name that holds a record made
// in the effect or what holds one, whose personal fields those reach.
#[derive(Clone, Default)]
struct Reach {
    origins: HashMap<String, Vec<String>>,
    flows: HashMap<String, Flow>,
}

impl Reach {
    // A name bound to a value, or to one the value holds.
    fn bind(&mut self, prog: &Program, name: &str, value: &Expr, depth: usize) {
        let made = made_from(&self.origins, value);
        let flow = self.personal_flow(prog, value, depth);
        self.origins.insert(name.to_string(), made);
        self.flows.insert(name.to_string(), flow);
    }

    // The names a condition finds, `name is some(n)`, for what it guards.
    fn bind_found(&mut self, prog: &Program, cond: &Expr, depth: usize) {
        match &cond.kind {
            ExprKind::Is { a, pattern: Pattern::Some(name) } if !name.is_empty() => self.bind(prog, name, a, depth),
            ExprKind::Binop { op, a, b } if op == "and" => {
                self.bind_found(prog, a, depth);
                self.bind_found(prog, b, depth);
            }
            _ => {}
        }
    }

    // The parameters that reach a personal field of a record made in `e`, or of a value a name holds, each with the
    // people whose fields it reaches. A value whose kind is known, and holds no personal field, carries none, however it was made.
    fn personal_flow(&self, prog: &Program, e: &Expr, depth: usize) -> Flow {
        let mut out: Flow = Vec::new();
        let mut take = |flow: Flow| {
            for (one, whose) in flow {
                merge(&mut out, &one, &whose);
            }
        };
        if prog.types.get(&e.id).is_some_and(|t| !holds_any(t) && !carries_personal(prog, t)) {
            return out;
        }
        match &e.kind {
            ExprKind::Record { name, fields } => {
                let record = prog.record(name);
                for field in fields {
                    let personal = record
                        .and_then(|record| record.fields.iter().find(|item| item.name == field.name))
                        .and_then(|item| item.personal.as_ref());
                    if let Some(personal) = personal {
                        // The person is the value given to the field that names them, `caller` or `guest`, when the
                        // record says it.
                        let who = fields
                            .iter()
                            .find(|item| item.name == *personal)
                            .map_or_else(|| format!("{name}.{personal}"), |item| show_expr(&item.value));
                        take(
                            made_from(&self.origins, &field.value)
                                .into_iter()
                                .map(|one| (one, vec![who.clone()]))
                                .collect(),
                        );
                    } else {
                        take(self.personal_flow(prog, &field.value, depth));
                    }
                }
            }
            ExprKind::Name(n) => take(self.flows.get(n).cloned().unwrap_or_default()),
            ExprKind::If { cond, then, els } => {
                let mut inner = self.clone();
                inner.bind_found(prog, cond, depth);
                take(inner.personal_flow(prog, then, depth));
                take(self.personal_flow(prog, els, depth));
            }
            ExprKind::Map { list, item, body, .. } => {
                let mut inner = self.clone();
                inner.bind(prog, item, list, depth);
                take(self.personal_flow(prog, list, depth));
                take(inner.personal_flow(prog, body, depth));
            }
            ExprKind::Fold { list, init, acc, item, body } => {
                let mut inner = self.clone();
                inner.bind(prog, item, list, depth);
                inner.bind(prog, acc, init, depth);
                // What a step carries on is made from the row too.
                let carried = made_from(&inner.origins, body);
                inner.origins.insert(acc.clone(), carried);
                take(self.personal_flow(prog, init, depth));
                take(inner.personal_flow(prog, body, depth));
            }
            // A pure that makes a record puts in it what it is given: its body is read with its parameters made from the
            // arguments, and the pures it calls so deep; past that every argument is taken to reach a person.
            ExprKind::Call { name, args, .. } if let Some(pure) = prog.pure(name) => {
                if depth >= PURES_DEEP {
                    let all = args.iter().flat_map(|arg| made_from(&self.origins, arg));
                    take(all.map(|one| (one, vec![format!("{name}(...)")])).collect());
                } else {
                    let mut inner = Reach::default();
                    for (param, arg) in pure.params.iter().zip(args) {
                        inner.origins.insert(param.name.clone(), made_from(&self.origins, arg));
                        inner.flows.insert(param.name.clone(), self.personal_flow(prog, arg, depth + 1));
                    }
                    // Whose a field is, said by a parameter, is whose the argument says.
                    let said = |who: String| {
                        let given = pure.params.iter().zip(args).find(|(param, _)| param.name == who);
                        given.map_or(who, |(_, arg)| show_expr(arg))
                    };
                    let flow = inner.personal_flow(prog, &pure.body, depth + 1);
                    take(flow.into_iter().map(|(one, whose)| (one, whose.into_iter().map(said).collect())).collect());
                }
            }
            _ => {
                for child in children(e) {
                    take(self.personal_flow(prog, child, depth));
                }
            }
        }
        out
    }
}

// How deep the pures a pure calls are read for what they put in a person's field.
const PURES_DEEP: usize = 4;

// What a caller sends is kept in the log as it came, and `forget` clears in the log only what is marked as a person's.
// A parameter that is not personal and whose value a write puts in a personal field is filed by that write: the
// checker names it on the write, and the server marks it in the log as the person's whose field it is. One sent on to
// a personal parameter of another effect is refused: it is the caller's, and is taken as personal.
#[allow(clippy::too_many_lines)]
fn check_sent_as_personal(prog: &Program, effect: &ast::Effect, files: &mut HashMap<usize, Vec<String>>) -> Result<()> {
    let mut reach = Reach::default();
    for param in effect.params.iter().filter(|param| param.personal.is_none() && !param.secret) {
        reach.origins.insert(param.name.clone(), vec![param.name.clone()]);
    }
    // Whose personal fields each parameter is written into, over the whole effect: the log keeps an argument as one
    // person's, so one written as two people's would be kept as the first one's, and a forget of the second would leave
    // it in the log.
    let mut people: Vec<(String, Vec<String>, Span)> = Vec::new();
    let mut found = Ok(());
    each_stmt(&effect.body, &mut |stmt| {
        if found.is_err() {
            return;
        }
        match &stmt.kind {
            StmtKind::For { item, list, .. } => reach.bind(prog, item, list, 0),
            StmtKind::Let { name, expr } => reach.bind(prog, name, expr, 0),
            // Seen before what it guards.
            StmtKind::If { cond, .. } => reach.bind_found(prog, cond, 0),
            StmtKind::Write { path, expr, .. } => {
                let subject = match path.steps.last() {
                    Some(Step::Field { name, rec: Some(rec), .. }) => prog
                        .record(rec)
                        .and_then(|record| record.fields.iter().find(|item| item.name == *name))
                        .and_then(|item| item.personal.clone()),
                    _ => None,
                };
                let written: Flow = match subject {
                    Some(subject) => {
                        let row = Path {
                            root: path.root.clone(),
                            steps: path.steps[..path.steps.len() - 1].to_vec(),
                            span: path.span.clone(),
                        };
                        let whose = format!("{}.{subject}", show_path(&row));
                        made_from(&reach.origins, expr).into_iter().map(|name| (name, vec![whose.clone()])).collect()
                    }
                    None => reach.personal_flow(prog, expr, 0),
                };
                if !written.is_empty() {
                    files.insert(
                        std::ptr::from_ref(stmt) as usize,
                        written.iter().map(|(name, _)| name.clone()).collect(),
                    );
                }
                for (name, whose) in written {
                    match people.iter_mut().find(|(one, _, _)| *one == name) {
                        Some((_, known, _)) => {
                            for one in &whose {
                                add(known, one);
                            }
                        }
                        None => people.push((name, whose, expr.span.clone())),
                    }
                }
            }
            StmtKind::After(_) | StmtKind::Call { .. } => {
                let sends: Vec<(&str, &[Expr])> = match &stmt.kind {
                    StmtKind::Call { name, args, .. } => vec![(name, args)],
                    StmtKind::After(after) => {
                        let mut sends: Vec<(&str, &[Expr])> =
                            vec![(if after.exec.is_some() { "" } else { after.name.as_str() }, after.args.as_slice())];
                        for call in after.then.iter().chain(&after.compensate) {
                            sends.push((&call.name, &call.args));
                        }
                        sends
                    }
                    _ => unreachable!(),
                };
                for (target, given) in sends {
                    let taking: Vec<&ast::Param> = prog
                        .effect(target)
                        .map(|callee| callee.params.iter().filter(|param| !param.secret).collect())
                        .unwrap_or_default();
                    for (i, arg) in given.iter().enumerate() {
                        let Some(name) = made_from(&reach.origins, arg).into_iter().next() else { continue };
                        if taking.get(i).is_none_or(|param| param.personal.is_none()) {
                            continue;
                        }
                        let param = effect.params.iter().find(|param| param.name == name);
                        let kind = param.map_or_else(
                            || show_type(&SType { name: "Text".into(), args: Vec::new(), span: arg.span.clone() }),
                            |param| show_type(&param.ty),
                        );
                        let mut err = CompileError::new(
                            arg.span.clone(),
                            format!("{name} is sent on as personal, and the log keeps it as the caller sent it to {}, where forget cannot clear it", effect.name),
                        )
                        .help(format!("take it as personal where {0} takes it: effect {0}(... personal {name} of caller: {kind} ...)", effect.name));
                        if let Some(param) = param {
                            err.replace = vec![Replace::Text {
                                span: param.span.clone(),
                                old: name.clone(),
                                text: format!("personal {name} of caller"),
                                short: None,
                            }];
                        }
                        found = Err(err);
                        return;
                    }
                }
            }
            _ => {}
        }
    });
    found?;
    for (name, whose, span) in people {
        if whose.len() < 2 {
            continue;
        }
        let mut people = whose.clone();
        people.sort();
        return fail_help(
            &span,
            format!(
                "{name} is written into the personal fields of two people, {}, and the log would keep it as one of theirs",
                people.join(" and ")
            ),
            format!("take one value for each, or take {name} as personal of the one it is: personal {name} of caller"),
        );
    }
    Ok(())
}

// Whose a personal value is, as an expression of the effect that holds it: a parameter `personal note of who` is
// `who`'s (`caller` for `of caller`), a personal field of a row, `held.name`, is the row's subject, `held.owner`, and
// a `let` made from the values of one person is that person's. None when it cannot be said.
fn subject_of(prog: &Program, effect: &ast::Effect, arg: &Expr, seen: &mut HashSet<String>) -> Option<Expr> {
    match &arg.kind {
        ExprKind::Name(n) => {
            if let Some(of) =
                effect.params.iter().find(|param| param.name == *n).and_then(|param| param.personal.as_ref())
            {
                return Some(Expr::new(arg.span.clone(), ExprKind::Name(of.clone())));
            }
            let_subject(prog, effect, n, seen)
        }
        ExprKind::Field { name, rec: Some(rec), .. } => {
            let subject = prog.record(rec)?.fields.iter().find(|field| field.name == *name)?.personal.clone()?;
            let mut out = arg.clone();
            if let ExprKind::Field { name, .. } = &mut out.kind {
                *name = subject;
            }
            Some(out)
        }
        _ => None,
    }
}

// The person a `let` is made from: every personal value it reads is that one person's. A name made twice, a value of
// someone the effect cannot name, or a pure that reads the state or is given a row that holds a person's value, and the
// person is not known.
fn let_subject(prog: &Program, effect: &ast::Effect, name: &str, seen: &mut HashSet<String>) -> Option<Expr> {
    if seen.contains(name) {
        return None;
    }
    let mut lets = Vec::new();
    each_stmt(&effect.body, &mut |stmt| {
        if let StmtKind::Let { name: one, expr } = &stmt.kind
            && one == name
        {
            lets.push(expr);
        }
    });
    let [made] = lets.as_slice() else { return None };
    let mut inner = seen.clone();
    inner.insert(name.to_string());
    let mut subjects: Vec<(String, Expr)> = Vec::new();
    let mut unknown = false;
    walk_expr(made, &mut |e| {
        if let ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args } = &e.kind
            && prog.pures.contains(name)
        {
            if !pure_reads(prog, name, &mut BTreeSet::new()).is_empty() || args.iter().any(|given| carries(prog, given))
            {
                unknown = true;
            }
            return;
        }
        let personal = match &e.kind {
            ExprKind::Name(_) => prog.types.get(&e.id).is_some_and(|t| t.marks.personal.is_some()),
            ExprKind::Field { name, rec: Some(rec), .. } => personal_of(prog, Some(rec), name) == Some(true),
            _ => false,
        };
        if !personal {
            return;
        }
        match subject_of(prog, effect, e, &mut inner) {
            None => unknown = true,
            Some(subject) => {
                let shown = show_expr(&subject);
                if !subjects.iter().any(|(one, _)| *one == shown) {
                    subjects.push((shown, subject));
                }
            }
        }
    });
    if unknown || subjects.len() != 1 {
        return None;
    }
    subjects.pop().map(|(_, subject)| subject)
}

// Whether the effect called files the value under the person it belongs to: its parameter in that place is `personal x
// of p`, and the argument given for `p` is the value's subject. A message runs as the clock, so `of caller` there
// would be the clock's.
fn filed_as_same(prog: &Program, effect: &ast::Effect, name: &str, given: &[Expr], arg: &Expr, message: bool) -> bool {
    let Some(callee) = prog.effect(name) else { return false };
    let Some(subject) = subject_of(prog, effect, arg, &mut HashSet::new()) else { return false };
    let params: Vec<&ast::Param> = callee.params.iter().filter(|param| !param.secret).collect();
    let Some(at) = given.iter().position(|one| std::ptr::eq(one, arg)) else { return false };
    let Some(of) = params.get(at).and_then(|param| param.personal.as_ref()) else { return false };
    if of == "caller" {
        return !message && show_expr(&subject) == "caller";
    }
    params
        .iter()
        .position(|param| param.name == *of)
        .and_then(|at| given.get(at))
        .is_some_and(|given| show_expr(given) == show_expr(&subject))
}

// Whether the effect's `allow` holds only for the clock or only for the operator: one of its conjuncts is `caller ==
// clock`, or `caller == operator`.
fn allows_only(effect: &ast::Effect, who: &str) -> bool {
    let Some(allow) = effect.body.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::Allow(expr) => Some(expr),
        _ => None,
    }) else {
        return false;
    };
    conjuncts(allow).into_iter().any(|e| {
        let ExprKind::Binop { op, a, b } = &e.kind else { return false };
        if op != "==" {
            return false;
        }
        let names: Vec<&str> =
            [a, b].iter().map(|side| if let ExprKind::Name(n) = &side.kind { n.as_str() } else { "" }).collect();
        names.contains(&"caller") && names.contains(&who)
    })
}

// What `declassify` publishes is a `sum` or a `count` over a collection the effect locks: the language adds it up, so
// each row adds to it alone and no body can pick one row's value out of the rest.
fn check_declassify(prog: &Program, effect: &ast::Effect, published: &mut HashMap<u32, Expr>) -> Result<()> {
    let mut sums: HashMap<String, &Expr> = HashMap::new();
    each_stmt(&effect.body, &mut |stmt| {
        if let StmtKind::Let { name, expr } = &stmt.kind
            && matches!(expr.kind, ExprKind::Map { agg: Some(_), .. })
        {
            sums.insert(name.clone(), expr);
        }
    });
    // Fewer rows than three can be read back to one of them, whatever the program says; and a number past the most is
    // never reached, so the total would never be let out. Each such number is said, at the number.
    let (least, most) = (crate::bounds::DECLASSIFY_ROWS_LEAST, crate::bounds::DECLASSIFY_ROWS_MOST);
    let mut wrong: Vec<CompileError> = effect
        .declassify_rows
        .iter()
        .filter(|(_, rows)| !(least..=most).contains(&rows.value))
        .map(|(_, rows)| {
            let nearest = rows.value.clamp(least, most);
            super::compile::bound_error(
                rows,
                if rows.value < least {
                    format!("a declassify counts {least} rows at least, as fewer can be read back to one of them")
                } else {
                    format!(
                        "a declassify counts {least} rows at least and {most} at most, as a total of more is never let out"
                    )
                },
                format!("declassify(..., {nearest})"),
                &nearest.to_string(),
            )
        })
        .collect();
    match wrong.len() {
        0 => {}
        1 => return Err(wrong.remove(0)),
        _ => return Err(CompileError::many(wrong)),
    }
    let mut found = Ok(());
    walk_stmts(&effect.body, &mut |expr| {
        let ExprKind::Declassify { expr: inner, .. } = &expr.kind else { return };
        if found.is_err() {
            return;
        }
        let candidate = match &inner.kind {
            ExprKind::Map { agg: Some(_), .. } => Some(inner.as_ref()),
            ExprKind::Name(n) => sums.get(n).copied(),
            _ => None,
        };
        // A first or a last is one row, one person's, and not something of many.
        let total = candidate.filter(|total| {
            matches!(total.kind, ExprKind::Map { agg: Some(Aggregate::Sum | Aggregate::Count | Aggregate::Mean), .. })
        });
        let Some(total) = total else {
            found = fail_help(
                &expr.span,
                "declassify publishes a sum, a count, or a mean",
                "declassify(sum(customers, 0 eur) { c in c.spent })",
            );
            return;
        };
        let ExprKind::Map { list, body, where_, .. } = &total.kind else { unreachable!() };
        let locked = matches!(&list.kind, ExprKind::Name(n) if effect.locks.contains(n));
        if !locked {
            let rows = if let ExprKind::Name(n) = &list.kind { n.as_str() } else { "rows" };
            found = fail_help(
                &expr.span,
                "declassify adds up a collection that the effect locks",
                format!("effect {}() locks {rows}", effect.name),
            );
            return;
        }
        if !mentions_personal_field(body, prog)
            && !where_.as_deref().is_some_and(|where_| mentions_personal_field(where_, prog))
        {
            found = fail(&expr.span, "declassify needs a personal aggregate");
            return;
        }
        // The runtime is given the aggregate itself, so what it counts is what this line publishes.
        published.insert(expr.id, total.clone());
    });
    found
}

fn mentions_personal_field(expr: &Expr, prog: &Program) -> bool {
    mentions_field(
        expr,
        &|field| matches!(&field.kind, ExprKind::Field { name, rec, .. } if personal_access(prog, rec.as_deref(), name)),
    )
}

// Who may see a row is not decided by what is personal in it, since the answer is seen by whoever asks. In the allow of
// a view or a message the row's fields are names, and a field read from a value is read by its record.
fn check_view_allows(prog: &Program) -> Result<()> {
    let items =
        prog.views.keys().filter_map(|name| prog.view(name)).map(|view| (&view.name, &view.of, view.allow.as_ref()));
    let messages = prog
        .messages
        .keys()
        .filter_map(|name| prog.message(name))
        .map(|message| (&message.name, &message.of, message.allow.as_ref()));
    for (name, of, allow) in items.chain(messages) {
        let (Some(record), Some(allow)) = (prog.record(of), allow) else { continue };
        let personal: HashSet<&str> =
            record.fields.iter().filter(|field| field.personal.is_some()).map(|field| field.name.as_str()).collect();
        let mut found = Ok(());
        walk_expr(allow, &mut |e| {
            if found.is_err() {
                return;
            }
            let (shown, reads) = match &e.kind {
                ExprKind::Name(n) => (n.as_str(), personal.contains(n.as_str())),
                ExprKind::Field { name, rec, .. } => (name.as_str(), personal_access(prog, rec.as_deref(), name)),
                _ => ("", false),
            };
            if reads || compares_personal(prog, e) {
                let what = if shown.is_empty() { "a value that holds something personal" } else { shown };
                found = fail_help(
                    &e.span,
                    format!("the allow of {name} reads {what}, which is personal"),
                    "decide who may see a row by its owner, such as owner == caller",
                );
            }
        });
        found?;
    }
    Ok(())
}

// Two values compared whole are compared in everything they hold, a personal field too.
fn compares_personal(prog: &Program, e: &Expr) -> bool {
    let ExprKind::Binop { op, a, b } = &e.kind else { return false };
    (op == "==" || op == "!=") && (carries(prog, a) || carries(prog, b))
}

fn check_personal_write(prog: &Program, path: &Path, expr: &Expr, span: &Span) -> Result<()> {
    if matches!(expr.kind, ExprKind::Record { .. } | ExprKind::List(_)) {
        return check_shape(expr, prog);
    }
    if let Some(Step::Field { name, rec, .. }) = path.steps.last()
        && personal_of(prog, rec.as_deref(), name) == Some(true)
    {
        return Ok(());
    }
    fail(span, "a personal value needs a personal field")
}

fn check_shape(e: &Expr, prog: &Program) -> Result<()> {
    match &e.kind {
        ExprKind::List(items) => {
            for item in items {
                check_shape(item, prog)?;
            }
            Ok(())
        }
        ExprKind::Record { name, fields } => {
            let record = prog.record(name);
            for field in fields {
                let declared = record.and_then(|record| record.fields.iter().find(|item| item.name == field.name));
                let shaped = matches!(field.value.kind, ExprKind::Record { .. } | ExprKind::List(_));
                if whose(prog, &field.value).is_some()
                    && declared.is_none_or(|declared| declared.personal.is_none())
                    && !shaped
                {
                    return fail(&field.value.span, "a personal value needs a personal field");
                }
                if shaped {
                    check_shape(&field.value, prog)?;
                }
            }
            Ok(())
        }
        _ if whose(prog, e).is_some() => fail(&e.span, "a personal value needs a personal field"),
        _ => Ok(()),
    }
}
