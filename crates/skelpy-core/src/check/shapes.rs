//! A statement the program cannot carry out is refused where it is written. The runtime has a closed list of things
//! that it does, and a line outside it used to be skipped without a word: a write to a field of a shared record, a
//! `drop` of something that is not a row, a `local` inside an effect. This is that list.

use super::expr::{makes_id, reject_of_an_effect};
use super::lines::foreign_word;
use super::program::Program;
use super::pure::read_by_pures;
use super::walk::{
    each_stmt, each_ui, free_names, idents, inner_blocks, stmt_exprs, walk_expr, walk_item, walk_own, walk_stmts,
};
use crate::errors::suggest::did_you_mean;
use crate::errors::{CompileError, Found, Result, Span, fail, fail_help};
use crate::syntax::ast::{
    As, Expr, ExprKind, FieldValue, Item, ItemKind, NO_NAME, Path, Step, Stmt, StmtKind, Test, TriedWith, UiKind,
};
use crate::syntax::parser::{item_kind, stmt_kind};
use crate::syntax::show::{quoted, show_caller, show_expr, show_type, written_name};
use std::collections::{BTreeSet, HashMap};

fn not_in_effect(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "session" => "a session is made in a test",
        "close" => "a session is closed in a test",
        "database" => "a test gives a connection a database of its own",
        "answers" => "a test says what a model or a service answers",
        "expect" => "a test says what is so; an effect refuses what is not, `if not so { reject \"why\" }`",
        "at" => "a test goes on at another time; an effect sends a message that comes then, `after 5.min remind(id)`",
        "measure" => "a bench takes the time of a block, `bench \"...\" { measure { ... } }`",
        "atOnce" => "a test makes calls at the same moment; an effect calls one after another, in one commit",
        "gateCall" => "a test says what another system sends to a gate",
        "queueFull" => "a test says that a queue is full",
        "expectEnd" => "an `expect reject` or an `expect failure` follows a call in a test",
        "local" => "a `local` belongs to a screen",
        "presence" => "`presence` belongs to a screen",
        _ => return None,
    })
}

fn not_in_test(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "local" => "a `local` belongs to a screen",
        "presence" => "`presence` belongs to a screen",
        "allow" => "`allow` begins an effect, a view, a message, or a screen",
        // Each is of a call that commits, and a test is none.
        "tell" => "an effect tells the window that calls it; a test calls the effect",
        "after" => {
            "an effect sends a message when it commits; a test calls the effect, and `at 5.s { ... }` goes on from then"
        }
        "stop" => "an effect stops what was sent; a test calls the effect",
        "forget" => "an effect forgets a person, `forget caller`; a test calls the effect",
        _ => return None,
    })
}

// What is measured of a bench: one block of its lines, `measure { ... }`, which holds what the program does. What it
// starts from is on the lines before it, and what is so once it has run after it. Its last line, or the last one of each
// branch of its last `if`, or of its last `for`, may be a value alone, which is worked out and let go: the lines that
// are.
fn measured<'a>(prog: &Program, at: &Span, test: &'a Test) -> Result<Vec<&'a Stmt>> {
    fn values<'a>(body: &'a [Stmt], found: &mut Vec<&'a Stmt>) {
        match body.last() {
            Some(last) if matches!(last.kind, StmtKind::Result(_)) => found.push(last),
            Some(Stmt { kind: StmtKind::Each { body, .. }, .. }) => values(body, found),
            Some(Stmt { kind: StmtKind::If { then, els, .. }, .. }) => {
                values(then, found);
                values(els, found);
            }
            _ => {}
        }
    }
    const WRITTEN: &str = "measure { ... } around the lines whose time is taken";
    let outer: Vec<&Stmt> = test.body.iter().filter(|line| matches!(line.kind, StmtKind::Measure { .. })).collect();
    let mut inner = Ok(());
    each_stmt(&test.body, &mut |stmt| {
        if matches!(stmt.kind, StmtKind::Measure { .. }) && !outer.iter().any(|one| std::ptr::eq(*one, stmt)) {
            first(&mut inner, || {
                fail_help(&stmt.span, "a measure is a line of its bench, and in no other block", WRITTEN)
            });
        }
    });
    inner?;
    let body = match outer[..] {
        [Stmt { kind: StmtKind::Measure { body }, .. }] => body,
        [_, second, ..] => {
            let help = "write another bench for it";
            return fail_help(&second.span, "a bench measures one block, and this is the second", help);
        }
        _ => return fail_help(at, "a bench measures a block of its lines, and this one measures none", WRITTEN),
    };
    let mut wrong = Ok(());
    each_stmt(body, &mut |stmt| {
        let starts = matches!(&stmt.kind, StmtKind::Assign { name, .. }
            if prog.shared.contains(name) || prog.secret(name).is_some());
        let help = match stmt_kind(&stmt.kind) {
            "expect" | "expectEnd" => "say it after the block",
            "session" | "close" | "database" | "answers" | "queueFull" => "say it on a line before the block",
            _ if starts => "say it on a line before the block",
            _ => return,
        };
        let said = "a measure holds what the program does, and no other line of a bench";
        first(&mut wrong, || fail_help(&stmt.span, said, help));
    });
    wrong?;
    if body.is_empty() {
        let help = "measure { sorted(cards) }";
        return fail_help(&outer[0].span, "a measure holds the lines whose time is taken", help);
    }
    let mut found = Vec::new();
    values(body, &mut found);
    Ok(found)
}

// What a test starts from is said once, `stock = 5`, so not on a line of a `for`, whose turns come one after another.
fn starts_once(prog: &Program, test: &Test, of: &str) -> Result<()> {
    let mut found = Ok(());
    each_stmt(&test.body, &mut |outer| {
        let StmtKind::Each { body, .. } = &outer.kind else { return };
        each_stmt(body, &mut |stmt| {
            if let StmtKind::Assign { name, .. } = &stmt.kind
                && (prog.shared.contains(name) || prog.secret(name).is_some())
            {
                let wrong =
                    format!("{name} = sets what the {of} starts from, and each turn of a for would set it again");
                first(&mut found, || fail_help(&stmt.span, wrong, format!("move it above line {}", outer.span.line)));
            }
        });
    });
    found
}

// A window is closed by the name that opened it, `session anna`, and one of a person that the test holds the `Id` of was
// opened by a call that is made as them, without one.
fn names_of_windows(test: &Test) -> Result<()> {
    let of_the_test = test.with.iter().flat_map(|with| &with.values).map(|one| written_name(&one.name));
    let (mut held, mut found) = (of_the_test.collect::<BTreeSet<&str>>(), Ok(()));
    each_stmt(&test.body, &mut |stmt| match &stmt.kind {
        StmtKind::Let { name, .. } => {
            held.insert(written_name(name));
        }
        StmtKind::Close(name) if held.contains(&**name) => first(&mut found, || {
            let wrong = format!("{name} is a value of the test, and a window is closed by the name it was opened with");
            fail_help(&stmt.span, wrong, "session anna opens one with a name, and close session anna closes it")
        }),
        _ => {}
    });
    found
}

// The effect a line of a test calls, and who it says calls it, whether or not it names what the call gives.
fn called<'a>(prog: &Program, stmt: &'a Stmt) -> Option<(&'a str, Option<&'a As>)> {
    match &stmt.kind {
        StmtKind::Call { name, as_, .. } => Some((name, as_.as_ref())),
        StmtKind::Let { expr, .. } => match &expr.kind {
            ExprKind::Call { name, as_, .. } if prog.effects.contains(name) => Some((name, as_.as_ref())),
            _ => None,
        },
        _ => None,
    }
}

// A message of a gate, in a test, `gate stripe key "evt_1" { paid(...) }`, as the gate takes it: one call, once for its
// key, of an effect the gate names, whose caller is the gate.
fn message_of_a_gate(prog: &Program, at: &Span, name: &str, key: &str, body: &[Stmt]) -> Result<()> {
    let Some((_, gate)) = prog.gates().find(|(_, gate)| gate.name == name) else {
        return Err(CompileError {
            help: did_you_mean(name, prog.gates().map(|(_, gate)| &*gate.name)),
            ..CompileError::new(at.clone(), format!("{name} is not a gate of this program"))
        });
    };
    let takes: Vec<String> = gate.calls.iter().map(|call| format!("{}(...)", call.name)).collect();
    let mut calls = Vec::new();
    each_stmt(body, &mut |stmt| calls.extend(called(prog, stmt).map(|call| (call, &stmt.span))));
    let [((effect, as_), line)] = calls[..] else {
        let made = if calls.is_empty() { "none".to_string() } else { calls.len().to_string() };
        let wrong = format!("a message of {name} makes one call, and this one makes {made}");
        let first = takes.first().map_or("", String::as_str);
        let help = if calls.is_empty() {
            format!("gate {name} key {} {{ {first} }}", quoted(key))
        } else {
            format!("a block for each call, with a key of its own: gate {name} key \"...\" {{ {first} }}")
        };
        return fail_help(at, wrong, help);
    };
    if !gate.calls.iter().any(|call| call.name == effect) {
        let help = format!("gate {name} takes {}, and nothing else", takes.join(", "));
        return fail_help(line, format!("a message of {name} does not call {effect}"), help);
    }
    if let Some(as_) = as_ {
        let help = format!("{effect}(...), whose caller is {name}");
        let wrong = format!("a message of {name} calls as {name}, and not as {}", show_caller(as_));
        return fail_help(line, wrong, help);
    }
    Ok(())
}

// The calls of `at once { ... }`, in a test: two or more, or one for each of a list, `for bid in bids { ... }`; each as
// the window that makes it, or a message of a gate; and none reads what another gives, which is known once each has
// ended.
fn made_at_once(prog: &Program, at: &Span, body: &[Stmt]) -> Result<()> {
    calls_at_once(prog, body, false, &mut Vec::new())?;
    if body.len() < 2 && !matches!(body, [Stmt { kind: StmtKind::Each { .. }, .. }]) {
        let help = "write the call on a line of its own, or another beside it: buy(go) as anna  buy(go) as bruno";
        return fail_help(at, "at once is of two calls or more", help);
    }
    Ok(())
}

// Some of those calls, all or those of a `for`, after others that gave these names.
fn calls_at_once<'a>(prog: &Program, body: &'a [Stmt], in_for: bool, given: &mut Vec<&'a str>) -> Result<()> {
    for line in body {
        let made = called(prog, line);
        if let Some((effect, None)) = made {
            let help = format!("{effect}(...) as anna");
            return fail_help(&line.span, "a call made at once says whose window makes it", help);
        }
        // The block of a gate's message is its call, and no other line.
        let of_a_gate = matches!(&line.kind, StmtKind::GateCall { body, .. }
            if body.len() == 1 && called(prog, &body[0]).is_some());
        let each = if let StmtKind::Each { body, .. } = &line.kind { Some(body) } else { None };
        // What a call of a `for` is given may be worked out from its item on a line before it.
        let of_the_item = in_for && matches!(line.kind, StmtKind::Let { .. });
        if made.is_none() && !of_a_gate && each.is_none() && !of_the_item {
            let help = "at once { buy(go) as anna  buy(go) as bruno }, and what is so once each has ended after it";
            return fail_help(&line.span, "at once holds calls, and nothing else", help);
        }
        let mut read = None;
        walk_stmts(std::slice::from_ref(line), &mut |expr| {
            if let ExprKind::Name(name) = &expr.kind
                && given.contains(&name.as_str())
            {
                read.get_or_insert((name, &expr.span));
            }
        });
        if let Some((name, at)) = read {
            let wrong = format!("{name} is what a call made at once gives, and is known once each has ended");
            return fail_help(at, wrong, "read it after the block, or make that call on a line before it");
        }
        if let Some(body) = each {
            calls_at_once(prog, body, true, given)?;
        }
        if made.is_some()
            && let StmtKind::Let { name, .. } = &line.kind
        {
            if in_for && written_name(name) != NO_NAME {
                let wrong = format!("{name} would be what each call of the for gives, and holds one value");
                return fail_help(
                    &line.span,
                    wrong,
                    "make the calls without a name, and read what they did after the block",
                );
            }
            given.push(name);
        }
    }
    Ok(())
}

// A first mistake found while walking, kept until the walk ends.
fn first(found: &mut Result<()>, check: impl FnOnce() -> Result<()>) {
    if found.is_ok() {
        *found = check();
    }
}

/// Checks that each statement is one the program can carry out, where it is written, and adds the first of each item
/// that is not to `found`.
pub fn check_shapes(prog: &Program, found: &mut Found) {
    // The names a screen keeps for its own window: what an effect may change with `=`.
    let mut window_names: Vec<String> = Vec::new();
    for item in &prog.items {
        let ItemKind::Screen(screen) = &item.kind else { continue };
        for stmt in screen.locals.iter().chain(&screen.presence) {
            if let StmtKind::Local { name, .. } | StmtKind::Presence { name, .. } = &stmt.kind
                && !window_names.contains(name)
            {
                window_names.push(name.clone());
            }
        }
    }
    for item in &prog.items {
        found.attempt(item_shapes(prog, item, &window_names));
    }
    found.attempt(effect_cycles(prog));
}

// The first statement of an item that the program cannot carry out where it is.
#[allow(clippy::too_many_lines)]
fn item_shapes(prog: &Program, item: &Item, window_names: &[String]) -> Result<()> {
    let mut found = Ok(());
    match &item.kind {
        ItemKind::Effect(effect) => {
            foreign_words(&effect.body)?;
            let mut made: BTreeSet<String> = effect.params.iter().map(|param| param.name.clone()).collect();
            each_stmt(&effect.body, &mut |stmt| {
                first(&mut found, || {
                    if let StmtKind::Let { name, .. } = &stmt.kind {
                        made.insert(name.clone());
                    }
                    if let StmtKind::Assign { name, .. } = &stmt.kind {
                        assignment(prog, name, &stmt.span, window_names, &made)?;
                    }
                    let kind = stmt_kind(&stmt.kind);
                    if let Some(why) = not_in_effect(kind) {
                        let said = match kind {
                            "expectEnd" => "how a call ended",
                            "answers" => "an answer of another system",
                            "at" => "another time",
                            "atOnce" => "at once",
                            "gateCall" => "a message of a gate",
                            "queueFull" => "a full queue",
                            other => other,
                        };
                        return fail_help(&stmt.span, format!("{said} cannot be in an effect"), why);
                    }
                    statement(prog, stmt)?;
                    if let StmtKind::Allow(expr) = &stmt.kind {
                        no_effect_call(prog, expr, None)?;
                    }
                    if let StmtKind::For { item, body, .. } = &stmt.kind {
                        for_body(item, body)?;
                    }
                    Ok(())
                });
            });
            std::mem::replace(&mut found, Ok(()))?;
            results(&effect.body, true)?;
            early_ends(prog, &effect.body, &mut Changed::default())?;
        }
        ItemKind::Test(test) => {
            let of = item_kind(&item.kind);
            test.with.iter().try_for_each(|with| tried(prog, with, of))?;
            let values = if test.bench { measured(prog, &item.span, test)? } else { Vec::new() };
            starts_once(prog, test, of)?;
            names_of_windows(test)?;
            // `stock = 5` says what the state starts from, before anything happens to it; afterwards only effects
            // change it.
            let mut acted: Option<u32> = None;
            each_stmt(&test.body, &mut |stmt| {
                first(&mut found, || {
                    if values.iter().any(|value| std::ptr::eq(*value, stmt)) {
                        return Ok(());
                    }
                    if let StmtKind::Result(value) = &stmt.kind {
                        if let ExprKind::Method { recv, .. } = &value.kind
                            && let ExprKind::Name(name) = &recv.kind
                            && let Some(help) = prog.import_of(&recv.span, name)
                        {
                            return fail_help(&recv.span, format!("unknown name {name}"), help);
                        }
                        return fail_help(
                            &stmt.span,
                            format!("a value on a line of its own does nothing in a {of}"),
                            if test.bench {
                                "check it, expect ..., or measure what works it out, as the last line of the measure"
                            } else {
                                "check it: expect ..."
                            },
                        );
                    }
                    let kind = stmt_kind(&stmt.kind);
                    if let Some(why) = not_in_test(kind) {
                        return fail_help(&stmt.span, format!("{kind} cannot be in a {of}"), why);
                    }
                    if kind == "measure" && !test.bench {
                        let why = "a bench takes the time of a block: bench \"...\" { measure { ... } }";
                        return fail_help(&stmt.span, "measure cannot be in a test", why);
                    }
                    if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
                        return fail_help(
                            &stmt.span,
                            format!("a {of} does not write {}: an effect does", path.root),
                            format!(
                                "say what the {of} starts from on its first lines, {} = value, or call an effect that writes it",
                                path.root
                            ),
                        );
                    }
                    if let StmtKind::Assign { name, .. } = &stmt.kind
                        && (prog.shared.contains(name) || prog.secret(name).is_some())
                        && let Some(line) = acted
                    {
                        return fail_help(
                            &stmt.span,
                            format!(
                                "{name} = sets what the {of} starts from, and line {line} has already called an effect"
                            ),
                            format!("move it above line {line}"),
                        );
                    }
                    if let StmtKind::GateCall { name, key, body } = &stmt.kind {
                        message_of_a_gate(prog, &stmt.span, name, key, body)?;
                    }
                    if let StmtKind::AtOnce { body } = &stmt.kind {
                        made_at_once(prog, &stmt.span, body)?;
                    }
                    if let StmtKind::QueueFull { name, .. } = &stmt.kind
                        && !prog.shared.contains(name)
                    {
                        return Err(CompileError {
                            help: did_you_mean(name, prog.shared.keys()),
                            ..CompileError::new(
                                stmt.span.clone(),
                                format!("{name} is not shared state, and has no queue"),
                            )
                        });
                    }
                    let acts = matches!(
                        stmt.kind,
                        StmtKind::GateCall { .. }
                            | StmtKind::At { .. }
                            | StmtKind::AtOnce { .. }
                            | StmtKind::Measure { .. }
                            | StmtKind::QueueFull { .. }
                    ) || called(prog, stmt).is_some();
                    if acted.is_none() && acts {
                        acted = Some(stmt.span.line);
                    }
                    statement(prog, stmt)
                });
            });
            std::mem::replace(&mut found, Ok(()))?;
        }
        ItemKind::View(view) => {
            if let Some(allow) = &view.allow {
                no_effect_call(prog, allow, None)?;
            }
        }
        ItemKind::Message(message) => {
            if let Some(allow) = &message.allow {
                no_effect_call(prog, allow, None)?;
            }
        }
        ItemKind::Screen(screen) => {
            if let Some(allow) = &screen.allow {
                no_effect_call(prog, allow, None)?;
            }
        }
        ItemKind::Invariant(invariant) => {
            no_effect_call(prog, &invariant.expr, Some("an invariant reads the state and does not change it"))?;
        }
        _ => {}
    }
    // A new identity is made, and a total published, by an effect, which the log keeps; what is read again at each
    // start does neither.
    if matches!(
        item.kind,
        ItemKind::Shared(_)
            | ItemKind::View(_)
            | ItemKind::Message(_)
            | ItemKind::Flow(_)
            | ItemKind::Migrate(_)
            | ItemKind::Invariant(_)
    ) {
        walk_item(item, &mut |e| first(&mut found, || reject_of_an_effect(prog, e)));
        std::mem::replace(&mut found, Ok(()))?;
    }
    // Why a call was refused is the window's: a screen reads it, as it reads what is pending.
    refusals(item)
}

fn refusals(item: &Item) -> Result<()> {
    if matches!(item.kind, ItemKind::Screen(_) | ItemKind::Component(_)) {
        return Ok(());
    }
    let mut found = Ok(());
    walk_item(item, &mut |e| {
        if let ExprKind::Refusal { name, .. } = &e.kind {
            first(&mut found, || {
                fail_help(
                    &e.span,
                    format!("refusal {name} is what a window was told, and a screen reads it"),
                    format!("if refusal {name} is some(why) {{ text \"{{why}}\" }}"),
                )
            });
        }
    });
    found
}

// A loop of calls, by the calls each effect makes: the first that calls back.
fn cycles(calls: &[(String, Vec<(String, Span)>)]) -> Result<()> {
    let by_name: HashMap<&str, &Vec<(String, Span)>> = calls.iter().map(|(name, made)| (name.as_str(), made)).collect();
    let mut state: HashMap<String, bool> = HashMap::new();
    let mut path: Vec<String> = Vec::new();
    for (name, _) in calls {
        if !state.contains_key(name) {
            visit(name, &by_name, &mut state, &mut path)?;
        }
    }
    Ok(())
}

// One effect of a loop of calls, walked from: the first call back to one on the path.
fn visit(
    name: &str,
    by_name: &HashMap<&str, &Vec<(String, Span)>>,
    state: &mut HashMap<String, bool>,
    path: &mut Vec<String>,
) -> Result<()> {
    state.insert(name.to_string(), true);
    path.push(name.to_string());
    for (callee, span) in by_name.get(name).map_or(&[][..], |made| made.as_slice()) {
        match state.get(callee) {
            Some(true) => {
                let at = path.iter().position(|one| one == callee).expect("on the path");
                let mut chain: Vec<&str> = path[at..].iter().map(String::as_str).collect();
                chain.push(callee);
                return fail_help(
                    span,
                    format!("effect {name} calls {callee}, which calls back: {}", chain.join(" -> ")),
                    "an effect that calls itself never finishes; run the later one with `after`",
                );
            }
            Some(false) => {}
            None => visit(callee, by_name, state, path)?,
        }
    }
    path.pop();
    state.insert(name.to_string(), false);
    Ok(())
}

// An effect that calls an effect runs it in the same commit. A loop of such calls has no end, so it is refused. Running
// one later with `after` is not a call and is not a loop.
fn effect_cycles(prog: &Program) -> Result<()> {
    let mut calls = Vec::new();
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        let mut made = Vec::new();
        each_stmt(&effect.body, &mut |stmt| {
            if let StmtKind::Call { name, .. } = &stmt.kind
                && prog.effects.contains(name)
            {
                made.push((name.clone(), stmt.span.clone()));
            }
            let mut in_expr = |e: &Expr| {
                walk_expr(e, &mut |node| {
                    if let ExprKind::Call { name, .. } = &node.kind
                        && prog.effects.contains(name)
                    {
                        made.push((name.clone(), node.span.clone()));
                    }
                });
            };
            match &stmt.kind {
                StmtKind::Let { expr, .. }
                | StmtKind::Assign { expr, .. }
                | StmtKind::Result(expr)
                | StmtKind::Return(Some(expr))
                | StmtKind::Write { expr, .. } => in_expr(expr),
                StmtKind::If { cond, .. } => in_expr(cond),
                _ => {}
            }
        });
        calls.push((name.to_string(), made));
    }
    cycles(&calls)
}

// What a `for` in an effect may do with each item: send a message, refuse, make a name, ask, and write the row the
// effect writes anyway. A row of each item is another row, written by a message to the effect that holds it, with a
// key made from the item, which goes once for the item however often the `for` runs, or with an `Id` made in the
// `for`, which is a new one at each turn: either way each of them is one intention.
fn for_body(item: &str, body: &[Stmt]) -> Result<()> {
    // The item, and each name made from it in the body; and each `Id` made in the body.
    let mut row: BTreeSet<String> = BTreeSet::from([item.to_string()]);
    let mut made: BTreeSet<String> = BTreeSet::new();
    let mut found = Ok(());
    each_stmt(body, &mut |stmt| {
        first(&mut found, || {
            let from_row = |row: &BTreeSet<String>, e: &Expr| {
                free_names(e, &BTreeSet::new()).iter().any(|name| row.contains(name))
            };
            if matches!(stmt.kind, StmtKind::For { .. }) {
                return fail_help(
                    &stmt.span,
                    "a for inside a for",
                    "send a message for each item, and walk the inner list in the effect it calls",
                );
            }
            if !matches!(
                stmt.kind,
                StmtKind::After(_)
                    | StmtKind::Let { .. }
                    | StmtKind::If { .. }
                    | StmtKind::Cases { .. }
                    | StmtKind::Unmatched
                    | StmtKind::Reject(_)
                    | StmtKind::Return(_)
                    | StmtKind::Write { .. }
            ) {
                let what = match &stmt.kind {
                    StmtKind::Call { .. } => "a call of an effect",
                    other => stmt_kind(other),
                };
                return fail_help(
                    &stmt.span,
                    format!("{what} cannot be in a for"),
                    "a for sends a message for each item, after 0.ms ... key item.id, and writes only the row the effect writes anyway",
                );
            }
            if let StmtKind::Let { name, expr, .. } = &stmt.kind {
                if from_row(&row, expr) {
                    row.insert(name.clone());
                } else if makes_id(expr) {
                    made.insert(name.clone());
                }
            }
            if let StmtKind::Write { path, .. } = &stmt.kind
                && let Some(Step::Index(index)) = path.steps.iter().find(|step| matches!(step, Step::Index(_)))
                && from_row(&row, index)
            {
                return fail_help(
                    &path.span,
                    format!("a for writes the same row each time, and {} at each {item} is another row", path.root),
                    format!("send a message for each: after 0.ms ... key {item}.id"),
                );
            }
            if let StmtKind::After(after) = &stmt.kind
                && let Some(key) = &after.key
                && !from_row(&row, key)
                && !from_row(&made, key)
            {
                return fail_help(
                    &key.span,
                    format!(
                        "a message sent in a for has a key made from {item}, or an Id made in the for, so each is its \
                         own intention"
                    ),
                    format!(
                        "key {item}.id goes once for each {item}, however often the for runs; let sent = Id.new() in \
                         the for, and key sent, goes each time it runs"
                    ),
                );
            }
            Ok(())
        });
    });
    found
}

// `=` changes what a screen keeps for its window, a `local` or a `presence`. `<-` is the only write of shared state,
// and a name that the effect made is not changed.
fn assignment(prog: &Program, name: &str, span: &Span, window_names: &[String], made: &BTreeSet<String>) -> Result<()> {
    if prog.shared.contains(name) {
        return fail_help(
            span,
            format!("{name} is shared, and `=` does not write shared state"),
            format!("write it with `{name} <- value`"),
        );
    }
    if made.contains(name) {
        return fail_help(
            span,
            format!("{name} is made in this effect, and a name that is made is not changed"),
            "make another with `let`",
        );
    }
    if !window_names.iter().any(|one| one == name) {
        let near = did_you_mean(name, window_names.iter().map(String::as_str));
        return fail_help(
            span,
            format!("{name} is not a local or a presence of any screen"),
            near.unwrap_or_else(|| "`=` changes a `local` or a `presence` of the screen".into()),
        );
    }
    Ok(())
}

// A word of another language before what it says, `return total` and `var total = 1`, is read as a value on a line of its
// own, and what follows it as another line.
fn foreign_words(body: &[Stmt]) -> Result<()> {
    for (at, stmt) in body.iter().enumerate() {
        if at + 1 < body.len() {
            foreign_word(stmt)?;
        }
        inner_blocks(stmt).into_iter().try_for_each(|block| foreign_words(block))?;
    }
    Ok(())
}

// A value on a line of its own is what an effect gives back, so it is its last line, or the last line of the branches
// of its last `if`. Anywhere else it would be computed and dropped.
fn results(body: &[Stmt], tail: bool) -> Result<()> {
    for (i, stmt) in body.iter().enumerate() {
        let last = tail && i == body.len() - 1;
        if matches!(stmt.kind, StmtKind::Result(_)) && !last {
            return fail_help(
                &stmt.span,
                "a value on a line of its own does nothing here",
                "write it with <-, or make it the last line of the effect, which gives it back",
            );
        }
        // The last line of each branch of the last `if` is the last line too; a line of another block is not.
        let is_if = matches!(stmt.kind, StmtKind::If { .. });
        for block in inner_blocks(stmt) {
            results(block, is_if && last)?;
        }
    }
    Ok(())
}

// What an effect has done before a statement: whether it changed something, and the name of what a call that may have
// changed something gave, which `?` may ask at once, with whether something was changed before the call.
#[derive(Clone, Default)]
struct Changed<'a> {
    before: bool,
    call: Option<(&'a str, bool)>,
}

// Whether an effect writes, sends, or tells something, itself or by an effect it calls.
fn changes(prog: &Program, body: &[Stmt], seen: &mut BTreeSet<String>) -> bool {
    let mut found = false;
    each_stmt(body, &mut |stmt| {
        let called = match &stmt.kind {
            StmtKind::Call { name, .. }
            | StmtKind::Let { expr: Expr { kind: ExprKind::Call { name, .. }, .. }, .. } => Some(name),
            _ => None,
        };
        found = found
            || matches!(
                stmt.kind,
                StmtKind::Write { .. }
                    | StmtKind::Drop(_)
                    | StmtKind::After(_)
                    | StmtKind::Stop { .. }
                    | StmtKind::Forget(_)
                    | StmtKind::Tell { .. }
                    | StmtKind::Assign { .. }
            )
            || called.is_some_and(|name| {
                seen.insert(name.clone()) && prog.effect(name).is_some_and(|effect| changes(prog, &effect.body, seen))
            });
    });
    found
}

// A `?` that finds nothing ends an effect with a result, and what the effect changed before is kept: so it comes before
// the first change, and an effect that ends early has done nothing. One that must undo what it did rejects.
fn early_ends<'a>(prog: &Program, body: &'a [Stmt], changed: &mut Changed<'a>) -> Result<()> {
    for stmt in body {
        for e in stmt_exprs(stmt) {
            let mut found = Ok(());
            walk_own(e, &mut |e| {
                let ExprKind::Try(of) = &e.kind else { return };
                let before = match (&of.kind, changed.call) {
                    (ExprKind::Name(name), Some((held, before))) if name == held => before,
                    _ => changed.before,
                };
                if before {
                    first(&mut found, || {
                        fail_help(
                            &e.span,
                            "this ? may end the effect after it has changed something, which would be kept",
                            "ask it before the first change, or match it, and reject what cannot be done, which keeps nothing",
                        )
                    });
                }
            });
            found?;
        }
        let own = |stmt: &'a Stmt| changes(prog, std::slice::from_ref(stmt), &mut BTreeSet::new());
        match &stmt.kind {
            StmtKind::If { then, els, .. } => {
                let mut other = changed.clone();
                early_ends(prog, then, changed)?;
                early_ends(prog, els, &mut other)?;
                changed.before |= other.before;
            }
            // Each round of a `for` comes after the ones before it.
            StmtKind::For { body, .. } => {
                changed.before |= changes(prog, body, &mut BTreeSet::new());
                early_ends(prog, body, changed)?;
            }
            StmtKind::Let { name, .. } if own(stmt) => {
                changed.call = Some((name, changed.before));
                changed.before = true;
            }
            _ => changed.before |= own(stmt),
        }
    }
    Ok(())
}

fn statement(prog: &Program, stmt: &Stmt) -> Result<()> {
    match &stmt.kind {
        StmtKind::Write { path, expr, .. } => write_path(prog, path, expr),
        StmtKind::Drop(path) => drop_path(prog, path),
        StmtKind::Tell { op, arg, args, .. } => gesture(prog, &stmt.span, op, arg, args),
        _ => Ok(()),
    }
}

// What an effect can ask of the window is a closed list, and each has the arguments it needs.
fn gesture(prog: &Program, span: &Span, op: &str, arg: &str, args: &[Expr]) -> Result<()> {
    if op == "go" {
        if !prog.screens.contains(arg) {
            return fail_help(span, format!("tell go names a screen, and {arg} is not one"), "tell go Detail(id)");
        }
        return Ok(());
    }
    let download = op == "download";
    if args.len() > usize::from(download) {
        let err = CompileError::new(
            span.clone(),
            format!("tell {op} takes {}", if download { "one text" } else { "no arguments" }),
        );
        return Err(if download { err.help("tell download \"report.csv\"(text)") } else { err });
    }
    match op {
        "back" if !arg.is_empty() => fail_help(span, "tell back takes nothing", "tell back"),
        "scroll" if arg != "top" && arg != "bottom" => {
            fail_help(span, "tell scroll goes to \"top\" or \"bottom\"", "tell scroll \"bottom\"")
        }
        "back" | "scroll" => Ok(()),
        "focus" => {
            if arg.is_empty() {
                return fail_help(span, "tell focus names an input", "tell focus \"name\"");
            }
            let inputs = input_names(prog);
            if !inputs.iter().any(|one| one == arg) {
                let err = CompileError::new(span.clone(), format!("no screen has an input named {arg}"));
                return Err(match did_you_mean(arg, inputs.iter().map(String::as_str)) {
                    Some(near) => err.help(near),
                    None => err,
                });
            }
            Ok(())
        }
        "download" => {
            if arg.is_empty() {
                return fail_help(span, "tell download names the file", "tell download \"report.csv\"(text)");
            }
            if args.len() != 1 {
                return fail_help(
                    span,
                    "tell download gives the text of the file",
                    format!("tell download \"{arg}\"(text)"),
                );
            }
            Ok(())
        }
        _ => fail_help(
            span,
            format!("{op} is not something to tell a window"),
            "the gestures are go, back, scroll, focus, and download",
        ),
    }
}

// What inputs are bound to, each as its view writes it: a name, or a field of what it holds, `draft.item`.
fn input_names(prog: &Program) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for at in prog.screens.values() {
        let ItemKind::Screen(screen) = &prog.items[*at].kind else { continue };
        each_ui(&screen.ui, &mut |node| {
            if let UiKind::El(el) = &node.kind
                && let Some(model) = &el.model
                && let name = model.written()
                && !names.contains(&name)
            {
                names.push(name);
            }
        });
    }
    names
}

fn write_path(prog: &Program, path: &Path, expr: &Expr) -> Result<()> {
    let root = &path.root;
    if path.steps.is_empty() {
        return Ok(());
    }
    let Some(shared) = prog.shared_of(root) else {
        return fail_help(
            &path.span,
            format!("{root} is not shared state"),
            "a path is written only on a `shared` name: a row `rows[id]`, a field of a row `rows[id].field`, or a field of a shared record `record.field`",
        );
    };
    let collection = matches!(shared.init.kind, ExprKind::List(_));
    match &path.steps[0] {
        Step::Field { name, .. } => {
            if collection {
                return fail_help(
                    &path.span,
                    format!("{root} is a collection and has no fields of its own"),
                    format!("write a row, {root}[id].{name}"),
                );
            }
            if path.steps.len() > 1 {
                return fail_help(
                    &path.span,
                    "a write goes one field deep",
                    format!("write {root}.{name} as a whole, or its own field one line at a time"),
                );
            }
            Ok(())
        }
        Step::Index(key) => {
            if !collection {
                if let Some(table) = table_of(prog, root) {
                    let key = show_expr(key);
                    return Err(if table == "Set" {
                        CompileError::new(
                            path.span.clone(),
                            format!("{root} is a set, whose values have none of their own"),
                        )
                        .help(format!("{root} <- {root}.with({key}), or drop {root}[{key}]"))
                    } else {
                        CompileError::new(
                            path.span.clone(),
                            format!("an entry of {root} is one value, and is written whole"),
                        )
                        .help(format!("{root}[{key}] <- value"))
                    });
                }
                return fail_help(
                    &path.span,
                    format!("{root} is not a collection and has no rows"),
                    format!("write {root} or a field of it, {root}.field"),
                );
            }
            if path.steps.len() > 2 || path.steps.get(1).is_some_and(|step| !matches!(step, Step::Field { .. })) {
                return fail_help(
                    &path.span,
                    "a write names a row, or one field of a row",
                    format!("{root}[id] <- row or {root}[id].field <- value"),
                );
            }
            if path.steps.len() == 1
                && let ExprKind::Record { name, fields, .. } = &expr.kind
            {
                return keyed_row(prog, root, key, name, fields, &expr.span);
            }
            Ok(())
        }
    }
}

// A row is found by its `id`, so the record that a collection holds says one, and the row written at a key has that key.
fn keyed_row(prog: &Program, root: &str, key: &Expr, name: &str, fields: &[FieldValue], span: &Span) -> Result<()> {
    let Some(record) = prog.record(name) else { return Ok(()) };
    let Some(declared) = record.fields.iter().find(|field| field.name == "id") else {
        return fail_help(
            span,
            format!("{name} is kept in {root} and has no id"),
            format!("a row is found by its id: add `id: Id` to record {name}"),
        );
    };
    if declared.ty.name != "Id" {
        return fail_help(
            span,
            format!("the id of {name} is {}, and a row's id is an Id", show_type(&declared.ty)),
            "write `id: Id`",
        );
    }
    if let Some(given) = fields.iter().find(|field| field.name == "id")
        && let (ExprKind::Name(at), ExprKind::Name(id)) = (&key.kind, &given.value.kind)
        && at != id
    {
        let place = given.at.clone().unwrap_or_else(|| span.clone());
        return fail_help(
            &place,
            format!("the row written at {root}[{at}] has the id {id}"),
            format!("a row's id is the key it is written at: use `id: {at}`"),
        );
    }
    Ok(())
}

/// Whether a shared value is a map or a set, `Map` or `Set`, by the kind it says or how it starts.
pub fn table_of(prog: &Program, name: &str) -> Option<&'static str> {
    let shared = prog.shared_of(name)?;
    let of = match (&shared.ty, &shared.init.kind) {
        (Some(ty), _) => ty.name.as_str(),
        (None, ExprKind::Entries(_)) => "Map",
        (None, ExprKind::Method { recv, name, .. }) if name == "of" => match &recv.kind {
            ExprKind::Name(kind) => kind.as_str(),
            _ => return None,
        },
        _ => return None,
    };
    ["Map", "Set"].into_iter().find(|table| *table == of)
}

fn drop_path(prog: &Program, path: &Path) -> Result<()> {
    let list = prog.shared_of(&path.root).is_some_and(|shared| matches!(shared.init.kind, ExprKind::List(_)));
    if !list || path.steps.len() != 1 || !matches!(path.steps[0], Step::Index(_)) {
        return fail_help(&path.span, "a drop names a row of a collection, or an entry of a map", "drop rows[id]");
    }
    Ok(())
}

// What a test or a bench is tried with is chosen before it starts, from values and pures.
fn tried(prog: &Program, with: &TriedWith, of: &str) -> Result<()> {
    let mut found = Ok(());
    for e in with.exprs() {
        walk_expr(e, &mut |e| first(&mut found, || reject_of_an_effect(prog, e)));
        let read = idents(e).into_iter().find(|name| prog.shared.contains(name) || prog.secret(name).is_some());
        if let Some(name) = read.or_else(|| read_by_pures(prog, e).first().map(ToString::to_string)) {
            return fail_help(
                &e.span,
                format!("{name} is read here, and what a {of} is tried with is chosen before it starts"),
                format!("choose it from values and pures alone, and read {name} on a line of the {of}"),
            );
        }
    }
    found
}

// `allow` says who may, and it reads. An effect that is called from it would run in the middle of the question.
fn no_effect_call(prog: &Program, expr: &Expr, why: Option<&str>) -> Result<()> {
    let mut found = Ok(());
    walk_expr(expr, &mut |e| {
        if let ExprKind::Call { name, .. } = &e.kind
            && prog.effects.contains(name)
        {
            first(&mut found, || match why {
                Some(why) => fail(&e.span, format!("{name} is an effect, and {why}")),
                None => fail_help(
                    &e.span,
                    format!("{name} is an effect, and an allow reads and does not call one"),
                    "call it in the body, after allow",
                ),
            });
        }
    });
    found
}
