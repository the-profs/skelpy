//! What an effect does with a person's value (docs/design/personal.md, "What a condition tells"): it is written into a
//! field of that person, sent only to an effect that files it under them, and never shown to a window but through a
//! view. And what a condition on a person's value decides is as personal as the value: a branch of one writes, drops,
//! refuses, sends, and calls nothing that someone else would learn the condition by, in the effect or in any it calls.

use super::lines::all_leave;
use super::personal::{carries, personal_of, whose};
use super::program::Program;
use super::schema::steps_of;
use super::through::leaving;
use super::types::Whose;
use super::walk::{conjuncts, each_stmt, early_ends, stmt_exprs};
use super::whose::{Asked, Facts, Known, People, called, rewrites, shown};
use crate::errors::{CompileError, Result, Span, fail, fail_help};
use crate::syntax::ast::{self, Expr, ExprKind, Path, Step, Stmt, StmtKind};
use crate::syntax::show::{show_expr, show_path};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

const NEEDS_FIELD: &str = "a personal value needs a personal field";

// The condition someone else's value decides, which the statements of its branches run under.
#[derive(Clone)]
struct Under {
    shown: String,
    people: People,
}

struct Walk<'a> {
    prog: &'a Program,
    effect: &'a ast::Effect,
    // The effects a condition reached this one through, so one that calls itself is read once.
    through: Vec<&'a str>,
    read: &'a Read<'a>,
}

// The effects that conditions were found to reach, each with what was known where it began: two branches that call one
// effect, and it another, read each once for what is known there, and not twice for each.
#[derive(Default)]
struct Read<'a> {
    found: RefCell<HashSet<Reached<'a>>>,
    // Those each calls or sends a message to, itself or through others.
    after: RefCell<HashMap<&'a str, Rc<BTreeSet<&'a str>>>>,
}

#[derive(PartialEq, Eq, Hash)]
struct Reached<'a> {
    name: &'a str,
    known: Facts,
    under: People,
    // Of those it was reached through, the ones it comes back to, which are not read again in it.
    through: BTreeSet<&'a str>,
}

impl<'a> Read<'a> {
    fn after(&self, prog: &'a Program, name: &'a str) -> Rc<BTreeSet<&'a str>> {
        if let Some(known) = self.after.borrow().get(name) {
            return known.clone();
        }
        let mut all = BTreeSet::new();
        let mut left = vec![name];
        while let Some(effect) = left.pop().and_then(|name| prog.effect(name)) {
            each_stmt(&effect.body, &mut |stmt| {
                let sent = match &stmt.kind {
                    StmtKind::After(after) => {
                        let then = after.follows().map(|call| call.name.as_str());
                        std::iter::once(after.name.as_str()).chain(then).collect()
                    }
                    _ => Vec::new(),
                };
                left.extend(called(prog, stmt).into_iter().chain(sent).filter(|name| all.insert(*name)));
            });
        }
        let all = Rc::new(all);
        self.after.borrow_mut().insert(name, all.clone());
        all
    }
}

/// Checks what an effect does with a person's value.
///
/// # Errors
///
/// The first thing done with one that would let it reach someone else, or stay where forget cannot clear it.
pub(super) fn check_effect(prog: &Program, effect: &ast::Effect) -> Result<()> {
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
    let mut known = Known::new(prog);
    params_of(&effect.params, &mut known);
    Walk { prog, effect, through: Vec::new(), read: &Read::default() }.block(&effect.body, &mut known, None)
}

/// Checks the records a pure makes: a person's field of each holds what is that person's.
///
/// # Errors
///
/// The first field given a value of someone else's.
pub(super) fn check_pure(prog: &Program, pure: &ast::Pure) -> Result<()> {
    let mut known = Known::new(prog);
    for param in &pure.params {
        known.param(&param.name);
    }
    made_of_one(prog, &known, &pure.body)
}

fn params_of(params: &[ast::Param], known: &mut Known) {
    for param in params {
        known.param(&param.name);
    }
    for param in params {
        if let Some(of) = &param.personal {
            known.personal_param(&param.name, of);
        }
    }
}

/// Checks the steps of the migrations of a record, from the first: what is personal of the rows a log holds, which the
/// first step says, is written into a personal field of the same person, and a step before the last keeps the field that
/// says whose it is.
///
/// # Errors
///
/// The first value a step would give to someone else, or to everyone.
pub(super) fn check_steps(prog: &Program, record: &str) -> Result<()> {
    let steps = steps_of(prog, record);
    let mut known = Known::new(prog);
    if let Some(reads) = steps.first().and_then(|first| first.reads.as_ref()) {
        params_of(reads, &mut known);
    }
    for (at, step) in steps.iter().enumerate() {
        if at + 1 == steps.len() {
            made_of_one(prog, &known, &step.body)?;
            return if whose(prog, &step.body).is_some() {
                needs_field(prog, &step.body, &step.body.span)
            } else {
                Ok(())
            };
        }
        let ExprKind::Record { fields, .. } = &step.body.kind else { return Ok(()) };
        let mut next = Known::new(prog);
        for field in fields {
            next.param(&field.name);
        }
        for field in fields {
            made_of_one(prog, &known, &field.value)?;
            let people = known.people(&field.value);
            if whose(prog, &field.value).is_none() || people.as_ref().is_some_and(std::collections::BTreeSet::is_empty)
            {
                continue;
            }
            let says = fields.iter().find(|one| known.who(&one.value).is_some_and(|who| known.all_are(&people, &who)));
            let Some(says) = says else {
                return fail_help(
                    &field.value.span,
                    format!("{} is personal data, and {record} at version {} does not say whose", field.name, step.to),
                    "keep the field that names the person in every step",
                );
            };
            next.personal_param(&field.name, &says.name);
        }
        known = next;
    }
    Ok(())
}

// Each record an expression makes, whose personal fields are each given what is of the person the record names; and each
// function it calls, which reads what it read where it was made.
fn made_of_one(prog: &Program, known: &Known, e: &Expr) -> Result<()> {
    let mut found = Ok(());
    known.each(e, &mut |e, known| {
        if let ExprKind::Name(name) = &e.kind
            && let Some(rows) = known.outdated(name)
            && found.is_ok()
        {
            found = fail_help(
                &e.span,
                format!(
                    "{name} reads {rows} when it is called, and rows of it were written whole since {name} was made"
                ),
                format!("make {name} after the write, or work out before it what {name} gives"),
            );
        }
        let ExprKind::Record { name, fields, .. } = &e.kind else { return };
        let Some(record) = prog.record(name).filter(|_| found.is_ok()) else { return };
        for field in fields {
            let Some(subject) =
                record.fields.iter().find(|item| item.name == field.name).and_then(|item| item.personal.as_ref())
            else {
                continue;
            };
            let who = fields.iter().find(|item| item.name == *subject).and_then(|item| known.who(&item.value));
            found = stays(known, &field.value, who.as_deref(), &field.name);
            if found.is_err() {
                return;
            }
        }
    });
    found
}

// A person's value put in a field stays theirs: the field is of the person it was made from. A field that names another
// person would give it to them, and a forget of the first would no longer find it.
fn stays(known: &Known, value: &Expr, who: Option<&str>, field: &str) -> Result<()> {
    let people = known.people(value);
    if people.as_ref().is_some_and(std::collections::BTreeSet::is_empty)
        || who.is_some_and(|who| known.all_are(&people, who))
    {
        return Ok(());
    }
    let to = who.map_or_else(|| "a person worked out here".to_string(), shown);
    let from =
        people.as_ref().and_then(|people| people.iter().find(|one| who.is_none_or(|who| !known.one_person(one, who))));
    let of = from.map_or_else(|| "people who are not known here".to_string(), |one| shown(one));
    let help = match (from, who) {
        (Some(one), Some(_)) => {
            format!("write it under {}, or first say the two are one person: if {} == {to}", shown(one), shown(one))
        }
        _ => "make it from the values of the person it is written under".into(),
    };
    fail_help(&value.span, format!("{field} is written as personal data of {to}, and is made from that of {of}"), help)
}

impl<'a> Walk<'a> {
    fn block(&self, stmts: &'a [Stmt], known: &mut Known<'a>, under: Option<&Under>) -> Result<()> {
        for stmt in stmts {
            self.stmt(stmt, known, under)?;
        }
        Ok(())
    }

    fn personal(&self, e: &Expr) -> bool {
        whose(self.prog, e).is_some()
    }

    // Whether a condition reads what is personal of someone who is not known to be the caller, and whose it is then.
    fn decides(&self, cond: &Expr, asked: &Asked) -> Option<Under> {
        whose(self.prog, cond).filter(|whose| *whose == Whose::Other)?;
        let people = &asked.people;
        (!asked.yes.all_callers(people)).then(|| Under { shown: show_expr(cond), people: people.clone() })
    }

    // The conditions inside a value that decide whether a `?` or a `return` of it ends the effect.
    fn ends_under(&self, known: &Known<'a>, e: &'a Expr) -> Option<Under> {
        let ends: HashSet<u32> = leaving(e).into_iter().map(|e| e.id).collect();
        let mut under = None;
        if !ends.is_empty() {
            known.each(e, &mut |e, known| {
                if ends.contains(&e.id) {
                    under = joined(under.as_ref(), self.decides(e, &known.asked(e)));
                }
            });
        }
        under
    }

    #[allow(clippy::too_many_lines)]
    fn stmt(&self, stmt: &'a Stmt, known: &mut Known<'a>, under: Option<&Under>) -> Result<()> {
        for e in stmt_exprs(stmt) {
            made_of_one(self.prog, known, e)?;
            // What a `?` or a `return` ends the effect with is its result.
            let within = joined(under, self.ends_under(known, e));
            early_ends(e).into_iter().try_for_each(|(value, at)| self.returns(value, at, within.as_ref()))?;
        }
        match &stmt.kind {
            StmtKind::Allow(expr) => {
                // An `allow` answers the caller with `ok` or `forbidden`, so it cannot depend on another person's value.
                let asked = known.asked(expr);
                if self.decides(expr, &asked).is_some() {
                    return fail_help(
                        &stmt.span,
                        "an allow cannot read a personal value",
                        "an allow answers the caller; read the row's owner, such as held.id == caller, and not what is personal",
                    );
                }
                known.learn(asked.yes);
            }
            StmtKind::Let { name, expr, .. } => known.named(name, expr),
            StmtKind::Result(expr) => self.gives(expr, &stmt.span, under)?,
            StmtKind::Return(value) => self.returns(value.as_ref(), &stmt.span, under)?,
            StmtKind::Write { path, expr, .. } => {
                self.write(stmt, path, expr, known, under)?;
                known.wrote(path, expr);
            }
            StmtKind::Drop(path) => {
                self.which(path)?;
                refused(under, &stmt.span, &format!("drop {}, which others see gone", show_path(path)))?;
            }
            StmtKind::Reject(text) => {
                refused(under, &stmt.span, "reject or tell")?;
                // What a refusal says is read by whoever called.
                if self.personal(text) {
                    return fail_help(
                        &text.span,
                        "a refusal cannot show a personal value",
                        "say what is wrong without the value",
                    );
                }
            }
            StmtKind::Assign { expr, .. } => {
                self.given_to_window(expr, "=")?;
                refused(under, &stmt.span, "change what the caller's window keeps")?;
            }
            StmtKind::Tell { args, .. } => {
                if args.iter().any(|arg| self.personal(arg)) {
                    return fail_help(
                        &stmt.span,
                        NEEDS_FIELD,
                        "tell what happened without the value, which its person's window reads in a view",
                    );
                }
                for arg in args {
                    self.given_to_window(arg, "tell")?;
                }
                refused(under, &stmt.span, "reject or tell")?;
            }
            StmtKind::Forget(subject) => {
                let same = |under: &Under| known.who(subject).is_some_and(|who| known.all_are(&under.people, &who));
                refused(under.filter(|under| !same(under)), &stmt.span, "forget someone else")?;
            }
            StmtKind::Stop { name, args } => {
                self.sent(stmt, name, args, known, true)?;
                refused(under, &stmt.span, &format!("stop {name}"))?;
            }
            StmtKind::After(after) => self.after(stmt, after, known, under)?,
            StmtKind::Call { name, args, .. } => {
                self.sent(stmt, name, args, known, false)?;
                self.runs(&stmt.span, name, args, known, under, false)?;
            }
            StmtKind::If { cond, then, els } => {
                let tells = |stmt: &Stmt| matches!(stmt.kind, StmtKind::Tell { .. });
                if self.personal(cond) && (super::walk::any_stmt(then, &tells) || super::walk::any_stmt(els, &tells)) {
                    return fail(&stmt.span, "a personal condition cannot tell");
                }
                let mut asked = known.asked(cond);
                let within = joined(under, self.decides(cond, &asked));
                self.block(then, &mut asked.yes, within.as_ref())?;
                self.block(els, &mut asked.no, within.as_ref())?;
                // Past a branch that ends the effect, what kept the call out of it holds, and what it wrote is not there.
                match (all_leave(then), all_leave(els)) {
                    (true, _) => known.learn(asked.no),
                    (_, true) => known.learn(asked.yes),
                    _ => {
                        known.wrote_in(&asked.yes);
                        known.wrote_in(&asked.no);
                    }
                }
            }
            StmtKind::For { item, list, body, .. } => {
                // How often the body runs is how many items the list holds, which a person's value may have chosen.
                let within = joined(under, self.decides(list, &known.asked(list)));
                let mut written = BTreeSet::new();
                loop {
                    let mut inner = known.clone();
                    inner.bind(item, list);
                    self.block(body, &mut inner, within.as_ref())?;
                    // What a turn writes is there at the next one.
                    let wrote = known.wrote_in(&inner);
                    if wrote.is_subset(&written) {
                        break;
                    }
                    written.extend(wrote);
                }
            }
            _ => {}
        }
        if let StmtKind::Let { expr, .. } = &stmt.kind
            && let ExprKind::Call { name, args, .. } = &expr.kind
            && self.prog.effects.contains(name)
        {
            self.sent(stmt, name, args, known, false)?;
            self.runs(&stmt.span, name, args, known, under, false)?;
        }
        if let Some(name) = called(self.prog, stmt) {
            for collection in rewrites(self.prog, name, &mut BTreeSet::new()) {
                known.rewritten(&collection);
            }
        }
        Ok(())
    }

    // What the effect ends with before its last line; and that the lines after it are not run is seen by whoever sees what
    // they change.
    fn returns(&self, value: Option<&Expr>, at: &Span, under: Option<&Under>) -> Result<()> {
        match value {
            Some(value) => self.gives(value, at, under),
            None => refused(under, at, "end an effect before its last line, which others see"),
        }
    }

    // What an effect gives answers whoever calls it: another effect, the operator, or, through a gate, another system,
    // which is sent it as a text, whoever's it is.
    fn gives(&self, value: &Expr, at: &Span, under: Option<&Under>) -> Result<()> {
        if self.personal(value) {
            return fail_help(
                at,
                NEEDS_FIELD,
                "the last line of an effect is its answer: keep the value in a field of its person, or name it, let answer = ..., when nothing is answered",
            );
        }
        let through = self.prog.gates().find(|(_, gate)| gate.calls.iter().any(|call| call.name == self.effect.name));
        if let Some((_, gate)) = through.filter(|_| carries(self.prog, value)) {
            return fail_help(
                at,
                format!("a personal value cannot be given to whoever sends to gate {}", gate.name),
                "give back what is no one's, such as an id",
            );
        }
        refused(under, at, "give a result, which answers whoever calls")
    }

    // A window keeps what it is given, so a personal value, or a record that holds one, does not reach it by `=` or a
    // `tell`: it reaches a window through a view or a message, which seal it for anyone else.
    fn given_to_window(&self, value: &Expr, by: &str) -> Result<()> {
        if self.personal(value) || carries(self.prog, value) {
            return fail_help(
                &value.span,
                format!("a personal value cannot be given to a window by {by}"),
                "show it through a view, which only its subject sees whole",
            );
        }
        Ok(())
    }

    // Which row a path reaches is seen by whoever sees the row change, so a person's value does not choose it.
    fn which(&self, path: &Path) -> Result<()> {
        for step in &path.steps {
            if let Step::Index(i) = step
                && self.personal(i)
            {
                return fail_help(
                    &i.span,
                    format!("{} is personal, and which row changes would tell others something of it", show_expr(i)),
                    "find the row by an Id that is not personal",
                );
            }
        }
        Ok(())
    }

    fn write(&self, stmt: &Stmt, path: &Path, expr: &Expr, known: &Known, under: Option<&Under>) -> Result<()> {
        self.which(path)?;
        let mut theirs = None;
        if let Some(Step::Field { name, rec, .. }) = path.steps.last()
            && let Some(record) = rec.as_deref().and_then(|rec| self.prog.record(rec))
        {
            // The field that names whose a personal field is, written alone, would give what the row holds to someone
            // else.
            let named: Vec<&str> = record
                .fields
                .iter()
                .filter(|field| field.personal.as_deref() == Some(name.as_str()))
                .map(|field| field.name.as_str())
                .collect();
            if !named.is_empty() {
                let row = show_path(&Path {
                    root: path.root.clone(),
                    steps: path.steps[..path.steps.len() - 1].to_vec(),
                    span: path.span.clone(),
                });
                return fail_help(
                    &stmt.span,
                    format!(
                        "{name} says whose {} {}, and written alone it would give another person what is {}'s",
                        named.join(" and "),
                        if named.len() == 1 { "is" } else { "are" },
                        shown(&format!("{row}.{name}"))
                    ),
                    format!(
                        "write the row whole, with what is personal of the person it goes to: {row} <- {} {{ ... }}",
                        record.name
                    ),
                );
            }
            let subject =
                record.fields.iter().find(|field| field.name == *name).and_then(|field| field.personal.as_ref());
            if let Some(subject) = subject {
                let who = known.whose_field(path, subject);
                stays(known, expr, who.as_deref(), name)?;
                theirs = who;
            }
        }
        if theirs.is_none() && self.personal(expr) {
            return needs_field(self.prog, expr, &stmt.span);
        }
        // A field of the person the condition reads is sealed for everyone else, as what the condition read is.
        let same = |under: &Under| theirs.as_deref().is_some_and(|who| known.all_are(&under.people, who));
        refused(under.filter(|under| !same(under)), &stmt.span, &format!("write {}, which others see", show_path(path)))
    }

    // The effects a statement sends messages to, with what each is given.
    fn after(&self, stmt: &Stmt, after: &'a ast::After, known: &Known<'a>, under: Option<&Under>) -> Result<()> {
        if let ast::Wait::Worked(wait) = &after.wait
            && self.personal(wait)
        {
            return fail_help(
                &wait.span,
                "when a message is due is kept in the log as it is, where forget could not clear it",
                "send it at once with the personal value, and let the effect it goes to decide",
            );
        }
        if after.exec.is_some() {
            // `forget` clears the log and the state, and could not reach a row of another database.
            if let Some(arg) = after.args.iter().find(|arg| self.personal(arg)) {
                return fail_help(
                    &arg.span,
                    "a personal value is not written to a database, where forget could not clear it",
                    "write the person's Id, and keep what is personal in the program's state",
                );
            }
            refused(under, &stmt.span, &format!("write to {}", after.name))?;
        } else {
            self.sent(stmt, &after.name, &after.args, known, true)?;
            self.runs(&stmt.span, &after.name, &after.args, known, under, true)?;
        }
        for call in after.follows() {
            self.sent(stmt, &call.name, &call.args, known, true)?;
            self.runs(&stmt.span, &call.name, &call.args, known, under, true)?;
        }
        if after.key.as_ref().is_some_and(|key| self.personal(key)) {
            return fail_help(&stmt.span, NEEDS_FIELD, "a key is kept in the log as it is: key the message by an Id");
        }
        Ok(())
    }

    // A message or a call may carry a person's value to an effect that files it under the same person: its parameter in
    // that place is `personal x of p`, and the argument given for `p` is whose the value is. A message runs as the
    // clock, so `of caller` there would be the clock's.
    fn sent(&self, stmt: &Stmt, name: &str, given: &[Expr], known: &Known, message: bool) -> Result<()> {
        let params: Vec<&ast::Param> = self
            .prog
            .effect(name)
            .map(|callee| callee.params.iter().filter(|param| !param.secret).collect())
            .unwrap_or_default();
        for (at, arg) in given.iter().enumerate() {
            let of = params.get(at).and_then(|param| param.personal.as_deref());
            if message && of == Some("caller") {
                return fail_help(
                    &arg.span,
                    format!("a message runs as the clock, and {name} takes {} as its caller's", params[at].name),
                    format!("name the person: {name}(who: Id, personal {} of who: ...)", params[at].name),
                );
            }
            if !self.personal(arg) {
                continue;
            }
            let who = match of {
                Some("caller") => known.who(&Expr::new(arg.span.clone(), ExprKind::Name("caller".into()))),
                Some(of) => params
                    .iter()
                    .position(|param| param.name == of)
                    .and_then(|at| given.get(at))
                    .and_then(|who| known.who(who)),
                None => None,
            };
            let people = known.people(arg);
            if who.is_some_and(|who| known.all_are(&people, &who)) {
                continue;
            }
            let subject = people
                .filter(|people| people.len() == 1)
                .and_then(|people| people.into_iter().next())
                .map_or_else(|| "the person it belongs to".to_string(), |one| shown(&one));
            return Err(CompileError::new(stmt.span.clone(), NEEDS_FIELD)
                .help(format!("the effect it goes to takes it as personal ... of a parameter, given {subject} here")));
        }
        Ok(())
    }

    // An effect that a condition on a person's value decides to call, or to send a message to, is held to what the
    // branch is held to: it is read with what it is given, under the same condition.
    fn runs(
        &self,
        span: &Span,
        name: &str,
        args: &[Expr],
        known: &Known<'a>,
        under: Option<&Under>,
        message: bool,
    ) -> Result<()> {
        let (Some(under), Some(callee)) = (under, self.prog.effect(name)) else { return Ok(()) };
        if self.through.contains(&name) {
            return Ok(());
        }
        let refused = |why: &str| {
            let does = if message { "send" } else { "call" };
            fail_help(
                span,
                format!("a personal condition cannot {does} {name}, which does what one cannot: {why}"),
                HELP,
            )
        };
        // A call its `allow` refuses is a refusal of the call around it, which only one it let in cannot meet.
        if !message && !same_allow(self.effect, callee) {
            return refused("refuse by its allow");
        }
        let mut inner = known.within(message);
        for (param, arg) in callee.params.iter().filter(|param| !param.secret).zip(args) {
            inner.param_given(&param.name, known, arg);
        }
        for param in &callee.params {
            if let Some(of) = &param.personal {
                inner.personal_param(&param.name, of);
            }
        }
        let after = self.read.after(self.prog, &callee.name);
        let reached = Reached {
            name: &callee.name,
            known: inner.facts(),
            under: under.people.clone(),
            through: self.through.iter().copied().filter(|one| after.contains(one)).collect(),
        };
        if !self.read.found.borrow_mut().insert(reached) {
            return Ok(());
        }
        let mut through = self.through.clone();
        through.push(&callee.name);
        let walk = Walk { prog: self.prog, effect: callee, through, read: self.read };
        walk.block(&callee.body, &mut inner, Some(under))
            .or_else(|err| refused(err.reason.strip_prefix("a personal condition cannot ").unwrap_or(&err.reason)))
    }
}

const HELP: &str = "write a personal field of the same person, decide by what is not personal, publish a total with declassify, or let the person call the effect themselves";

// What a branch may not do under a condition that someone else's value decides.
fn refused(under: Option<&Under>, span: &Span, what: &str) -> Result<()> {
    let Some(under) = under else { return Ok(()) };
    let of = under.people.as_ref().and_then(|people| people.iter().next()).map(|one| shown(one));
    let of = of.map_or_else(|| "personal data".to_string(), |of| format!("personal data of {of}"));
    fail_help(span, format!("a personal condition cannot {what}"), format!("{} reads {of}: {HELP}", under.shown))
}

// The conditions a statement is under: of two, what both read.
fn joined(under: Option<&Under>, decided: Option<Under>) -> Option<Under> {
    match (under, decided) {
        (Some(one), Some(other)) => Some(Under {
            shown: format!("{} and {}", one.shown, other.shown),
            people: one.people.clone().zip(other.people).map(|(a, b)| a.into_iter().chain(b).collect()),
        }),
        (Some(one), None) => Some(one.clone()),
        (None, decided) => decided,
    }
}

// Whether a call of the second effect is let in wherever the first was.
fn same_allow(first: &ast::Effect, second: &ast::Effect) -> bool {
    let anyone = |e: &Expr| matches!(&e.kind, ExprKind::Name(n) if n == "anyone");
    match (allow_of(first), allow_of(second)) {
        (_, Some(allow)) if anyone(allow) => true,
        (Some(one), Some(other)) => {
            let who = |e: &Expr| conjuncts(e).iter().all(|part| names_caller(part));
            who(other) && show_expr(one) == show_expr(other)
        }
        _ => false,
    }
}

fn allow_of(effect: &ast::Effect) -> Option<&Expr> {
    effect.body.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::Allow(expr) => Some(expr),
        _ => None,
    })
}

// `caller == operator`, which reads nothing but who calls.
fn names_caller(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Binop { op, a, b }
        if op == "==" && [a, b].iter().all(|side| matches!(&side.kind, ExprKind::Name(n) if matches!(n.as_str(), "caller" | "operator" | "clock"))))
}

// Whether the effect's `allow` holds only for the clock or only for the operator: one of its conjuncts is `caller ==
// clock`, or `caller == operator`.
fn allows_only(effect: &ast::Effect, who: &str) -> bool {
    let Some(allow) = allow_of(effect) else { return false };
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

// A personal value written where it is no one's, said at the value itself when it is inside a literal.
fn needs_field(prog: &Program, e: &Expr, span: &Span) -> Result<()> {
    let within: Vec<&Expr> = match &e.kind {
        ExprKind::List(items) | ExprKind::Tuple(items) | ExprKind::Tag { args: items, .. } => items.iter().collect(),
        ExprKind::Entries(entries) => entries.iter().flat_map(|(key, value)| [key, value]).collect(),
        ExprKind::Some(inner) | ExprKind::Ok(inner) | ExprKind::Err(inner) => vec![inner],
        ExprKind::Record { name, fields, .. } => fields
            .iter()
            .filter(|field| personal_of(prog, Some(name), &field.name) != Some(true))
            .map(|field| &field.value)
            .collect(),
        _ => Vec::new(),
    };
    match within.into_iter().find(|one| whose(prog, one).is_some()) {
        Some(one) => needs_field(prog, one, &one.span),
        None => fail_help(
            span,
            NEEDS_FIELD,
            "say whose the field is in its record, personal note of owner: Text, with owner: Id, or publish a total of many with declassify",
        ),
    }
}
