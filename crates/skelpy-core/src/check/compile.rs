//! A program checked whole: its files linked, its passes run in phases, and what each finds said together. Inside a
//! phase, a mistake in one item or one pass does not stop the others, so every mistake the phase finds is reported
//! together; a phase runs only on what the phases before it accepted, so a later pass never reads a program that an
//! earlier one refused.

use super::effects::{Touched, show_identity};
use super::expand::{Made, check_components, derive, expand_ui};
use super::expr::{check_value_expr, is_database, waits_on};
use super::functions::{check_functions, settle_functions};
use super::lines::check_lines;
use super::markup::check_markup;
use super::modules::{Unit, link_modules};
use super::payload::{check_crossings, check_payload};
use super::personal::{check_owned, check_personal};
use super::program::{Program, Texts};
use super::pure::check_pures;
use super::purpose::check_purposes;
use super::relation::{makes_with_ties, settle_relations};
use super::replica::{check_lookups, check_mixed, check_reads};
use super::schema::check_migrates;
use super::screen::{check_flow, check_screen};
use super::shapes::{check_shapes, table_of};
use super::tenant::{check_tenant_screens, settle_tenant};
use super::typecheck::check_types;
use super::walk::{each_stmt, inner_blocks, item_exprs, stmt_exprs, walk_expr, walk_item, walk_stmts};
use crate::bounds;
use crate::errors::{CompileError, Found, Result, Span, fail, fail_help};
use crate::eval::code::Code;
use crate::eval::machine::Machine;
use crate::eval::{NoHooks, NoNames, Stop, places, places_of};
use crate::syntax::ast::{self, ExprKind, Item, ItemKind, Place, SType, SheetRole, Stmt, StmtKind, TUPLE, Ui, UiKind};
use crate::syntax::parser::parse;
use crate::syntax::show::{held_name, show_expr};
use crate::text::own_name;
use crate::value::time::write_duration;
use std::collections::{BTreeSet, HashMap, HashSet};

// Every program has one effect it does not write: `forget`, which the operator runs to forget a person, as `skelpy
// forget` does. It is the statement `forget` behind `allow caller == operator`, so it commits as any effect does.
// `forget` is a keyword, so a program cannot declare an effect of that name.
fn operator_forget() -> Item {
    let mut items =
        parse("effect operator_forget(subject: Id) {\n  allow caller == operator\n  forget subject\n}", None)
            .expect("the operator's forget");
    let mut item = items.remove(0);
    if let ItemKind::Effect(effect) = &mut item.kind {
        effect.name = "forget".into();
    }
    item
}

/// A program of one file, checked.
///
/// # Errors
///
/// Every mistake of the program.
pub fn compile(items: Vec<Item>) -> Result<Program> {
    link_modules(vec![Unit { items, ..Unit::default() }]).and_then(compile_linked).map_err(written)
}

/// A program of many files, checked: the files are linked first, each name resolved to its declaration.
///
/// # Errors
///
/// Every mistake of the program.
pub fn compile_units(units: Vec<Unit>) -> Result<Program> {
    link_modules(units).and_then(compile_linked).map_err(written)
}

// Each start of a shared, worked out as the program will when it starts: one that stops there, as a number its kind does
// not hold does, is a mistake of the program, and not a value it could begin with.
fn check_starts(prog: &Program) -> Result<()> {
    let mut found = Found::default();
    let mut code = Code::new(prog);
    for name in prog.shared.keys() {
        let shared = prog.shared_of(name).expect("a shared");
        let start = code.add(&shared.init, &[]);
        let why = match Machine::new().run(&code, start, Vec::new(), &mut NoHooks, &NoNames) {
            Err(Stop::Said(why)) => Some(why),
            Err(Stop::Spent) => Some(Stop::spent()),
            _ => None,
        };
        if let Some(why) = why {
            let reason = format!("the start of {name} stops: {why}");
            found.push(CompileError::new(shared.init.span.clone(), reason));
        }
    }
    found.settle()
}

// A pure, `min`, or `max` called on the last line of an effect is the effect's result, as any other expression there
// is: a line that reads as a call is one of an effect, and only the program says which of the two the name is.
fn settle_results(prog: &mut Program) {
    fn last(body: &mut [ast::Stmt], pures: &HashSet<String>) {
        let Some(stmt) = body.last_mut() else { return };
        match &mut stmt.kind {
            StmtKind::If { then, els, .. } => {
                last(then, pures);
                last(els, pures);
            }
            StmtKind::Call { name, args, as_: None, in_: None }
                if pures.contains(name) || matches!(name.as_str(), "min" | "max") =>
            {
                let kind = ast::ExprKind::Call {
                    name: std::mem::take(name),
                    args: std::mem::take(args),
                    as_: None,
                    in_: None,
                };
                stmt.kind = StmtKind::Result(ast::Expr::new(stmt.span.clone(), kind));
            }
            _ => {}
        }
    }
    // `check(order)?` on a line that is not the last goes on when there is something, and what it holds is let go.
    fn asked(body: &mut [ast::Stmt], tail: bool) {
        let count = body.len();
        for (at, stmt) in body.iter_mut().enumerate() {
            let tail = tail && at + 1 == count;
            if let StmtKind::Result(expr) = &mut stmt.kind
                && matches!(expr.kind, ast::ExprKind::Try(_))
                && !tail
            {
                let name = held_name(&show_expr(expr), 0);
                let expr = std::mem::replace(expr, ast::Expr::new(stmt.span.clone(), ast::ExprKind::None));
                stmt.kind = StmtKind::Let { name, expr };
            }
            let tail = tail && matches!(stmt.kind, StmtKind::If { .. });
            for block in super::walk::inner_blocks_mut(stmt) {
                asked(block, tail);
            }
        }
    }
    let pures = prog.pures.keys().map(str::to_string).collect();
    for item in &mut prog.items {
        if let ItemKind::Effect(effect) = &mut item.kind {
            last(&mut effect.body, &pures);
            asked(&mut effect.body, true);
        }
    }
}

// What an `s-for` walks by a name and its arguments is a flow, `all`, or what a pure gives, `days(3)`, a value read in
// place: only the program says which.
fn settle_walks(prog: &mut Program) {
    let pures: HashSet<String> = prog.pures.keys().map(str::to_string).collect();
    for item in &mut prog.items {
        let ui = match &mut item.kind {
            ItemKind::Screen(screen) => &mut screen.ui,
            ItemKind::Component(component) => &mut component.ui,
            _ => continue,
        };
        super::walk::each_ui_mut(ui, &mut |node| {
            let UiKind::For { head, .. } = &mut node.kind else { return };
            if !pures.contains(&head.flow) {
                return;
            }
            let name = std::mem::take(&mut head.flow);
            let args = std::mem::take(&mut head.args);
            let call = ast::ExprKind::Call { name, args, as_: None, in_: None };
            head.source = Some(ast::Expr::new(node.span.clone(), call));
        });
    }
}

// An entry of a map written, `prices[tea] <- 300`, or taken away, `drop prices[tea]`, is the map written with it or
// without it: a map is one value, held whole by the effect that writes it, and what the log and the windows are told is
// what changed in it.
fn settle_entries(prog: &mut Program) {
    let maps: HashSet<String> =
        prog.shared.keys().filter(|name| table_of(prog, name) == Some("Map")).map(str::to_string).collect();
    let tables: HashSet<String> =
        prog.shared.keys().filter(|name| table_of(prog, name).is_some()).map(str::to_string).collect();
    if tables.is_empty() {
        return;
    }
    let changed = |path: &mut ast::Path, method: &str, value: Option<ast::Expr>| {
        let Some(ast::Step::Index(key)) = path.steps.pop() else { unreachable!("an entry") };
        let args = std::iter::once(key).chain(value).collect();
        let recv = Box::new(ast::Expr::new(path.span.clone(), ast::ExprKind::Name(path.root.clone())));
        let kind =
            ast::ExprKind::Method { recv, name: method.into(), args, kind: None, as_: None, in_: None, purpose: None };
        ast::Expr::new(path.span.clone(), kind)
    };
    for item in &mut prog.items {
        let ItemKind::Effect(effect) = &mut item.kind else { continue };
        super::walk::each_stmt_mut(&mut effect.body, &mut |stmt| match &mut stmt.kind {
            StmtKind::Write { path, expr } if maps.contains(&path.root) && entry(path) => {
                let value = std::mem::replace(expr, ast::Expr::new(expr.span.clone(), ast::ExprKind::None));
                *expr = changed(path, "with", Some(value));
            }
            StmtKind::Drop(path) if tables.contains(&path.root) && entry(path) => {
                let expr = changed(path, "without", None);
                stmt.kind = StmtKind::Write { path: path.clone(), expr };
            }
            _ => {}
        });
    }
}

// Whether a path is an entry of what it names, `prices[tea]`.
fn entry(path: &ast::Path) -> bool {
    matches!(path.steps.as_slice(), [ast::Step::Index(_)])
}

// A mistake said with each local declared again under the name the program wrote.
fn written(mut err: CompileError) -> CompileError {
    use crate::errors::Replace;
    use crate::syntax::show::as_written;
    err.reason = as_written(&err.reason);
    err.help = err.help.map(|help| as_written(&help));
    for replace in &mut err.replace {
        if let Replace::Text { old, text, short, .. } = replace {
            *old = as_written(old);
            *text = as_written(text);
            if let Some((a, b)) = short {
                *a = as_written(a);
                *b = as_written(b);
            }
        }
    }
    err.all = err.all.into_iter().map(written).collect();
    err
}

#[allow(clippy::too_many_lines)]
fn compile_linked(mut items: Vec<Item>) -> Result<Program> {
    let mut found = Found::default();
    // A screen or a component of a `.sky` file is written with the nodes of before 3.9, which a view replaces.
    for item in &items {
        let (word, name) = match &item.kind {
            ItemKind::OldScreen(screen) => ("screen", &screen.name),
            ItemKind::OldComponent { name, .. } => ("component", name),
            _ => continue,
        };
        found.push(
            CompileError::new(
                item.span.clone(),
                format!(
                    "{word} {name} is written with the nodes of Skelpy, and a screen or a component is a .skyview file"
                ),
            )
            .help("skelpy check --fix moves it to a view, with what it looked like"),
        );
    }
    found.settle()?;
    items.push(operator_forget());
    let mut prog = index_items(items)?;
    settle_results(&mut prog);
    settle_entries(&mut prog);
    settle_walks(&mut prog);
    // The names the program's components, setups, and functions make, numbered from the first for each program.
    let made = Made::new();
    settle_functions(&mut prog, &made);
    found.attempt(check_lines(&prog));
    found.attempt(settle_tenant(&mut prog));
    found.attempt(settle_relations(&mut prog));
    found.attempt(super::domain::settle_domains(&mut prog));
    found.settle()?;
    let shown: Vec<usize> = prog.screens.values().chain(prog.components.values()).copied().collect();
    for at in shown {
        let result = match &mut prog.items[at].kind {
            ItemKind::Screen(screen) => derive(&screen.own, &mut screen.ui, &made),
            ItemKind::Component(component) => derive(&component.own, &mut component.ui, &made),
            _ => Ok(()),
        };
        found.attempt(result);
    }
    found.settle()?;
    found.attempt(check_components(&prog));
    found.attempt(check_was(&mut prog));
    found.attempt(check_retired(&mut prog));
    found.attempt(settle_log_keep(&mut prog));
    for item in &prog.items {
        found.attempt(check_bounds(item));
    }
    found.settle()?;
    let screens: Vec<usize> = prog.screens.values().copied().collect();
    for at in screens {
        let ui = match &mut prog.items[at].kind {
            ItemKind::Screen(screen) => std::mem::take(&mut screen.ui),
            _ => continue,
        };
        match expand_ui(ui, &prog, &made, 0, &[]) {
            Ok(mut ui) => {
                let span = prog.items[at].span.clone();
                let ItemKind::Screen(screen) = &mut prog.items[at].kind else { unreachable!() };
                // A screen's own values are kept as a component's are, around its nodes.
                let owns: Vec<(String, ast::Expr)> = screen
                    .own
                    .iter()
                    .filter_map(|own| match &own.kind {
                        StmtKind::Own { name, expr } => Some((name.clone(), expr.clone())),
                        _ => None,
                    })
                    .collect();
                if !owns.is_empty() {
                    ui = vec![Ui {
                        span,
                        kind: UiKind::Given { component: screen.name.clone(), props: Vec::new(), owns, children: ui },
                    }];
                }
                screen.ui = ui;
            }
            Err(err) => found.push(err),
        }
    }
    found.attempt(check_made(&prog));
    found.attempt(check_shapes(&prog));
    found.attempt(check_secrets(&prog));
    found.settle()?;
    // What a pure reads is known before an effect that calls one is checked.
    check_pures(&mut prog)?;
    found.attempt(check_effects(&prog));
    found.attempt(check_replicas(&prog));
    found.attempt(check_messages(&prog));
    for name in prog.views.keys() {
        found.attempt(check_lookups(&prog, prog.view(name).expect("a view")));
    }
    for name in prog.views.keys() {
        found.attempt(check_owned(&prog, prog.view(name).expect("a view")));
    }
    let screens: Vec<usize> = prog.screens.values().copied().collect();
    for &at in &screens {
        found.attempt(check_screen(&mut prog, at));
    }
    for &at in &screens {
        if let ItemKind::Screen(screen) = &prog.items[at].kind {
            found.attempt(check_markup(screen));
        }
    }
    found.attempt(check_tenant_screens(&prog));
    found.attempt(check_migrates(&mut prog));
    for (_, at) in prog.flows.iter() {
        if let ItemKind::Flow(flow) = &prog.items[*at].kind {
            found.attempt(check_flow(flow, &prog.items[*at].span, &prog));
        }
    }
    for item in &prog.items {
        let mut first = Ok(());
        walk_item(item, &mut |e| {
            if first.is_ok() {
                first = check_value_expr(e, &prog);
            }
        });
        found.attempt(first);
    }
    found.settle()?;
    check_types(&mut prog)?;
    check_functions(&prog)?;
    check_starts(&prog)?;
    // What an effect says it reads of a copy is checked once a copy mixed with what it copies has been refused.
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        found.attempt(check_reads(&prog, effect));
        found.attempt(check_payload(&prog, effect));
    }
    found.attempt(check_mixed(&prog));
    found.settle()?;
    // What is personal is known by the kinds, so it is checked once the kinds are known.
    check_personal(&mut prog)?;
    // A field's record is known once the kinds are, and with it what each use of a field is kept for.
    check_purposes(&mut prog)?;
    Ok(prog)
}

// The names of the program now: each declaration's, but a test's and an every's, which name no declaration.
fn current_names(prog: &Program) -> HashSet<String> {
    prog.items
        .iter()
        .filter(|item| !matches!(item.kind, ItemKind::Test(_) | ItemKind::Every(_)))
        .filter_map(|item| super::names::declared_name(&item.kind).map(str::to_string))
        .collect()
}

// `was` names what the log knew. A name it gives is not a name of the program now, it is given once, and a declaration
// is not given its own name.
fn check_was(prog: &mut Program) -> Result<()> {
    let current = current_names(prog);
    let mut renames: Vec<(String, String)> = Vec::new();
    let known = |renames: &[(String, String)], prog: &Program, name: &str| {
        renames
            .iter()
            .find(|(old, _)| old == name)
            .map(|(_, now)| now.clone())
            .or_else(|| prog.renames.get(name).cloned())
    };
    for item in &prog.items {
        let (name, was, held) = match &item.kind {
            ItemKind::Shared(one) => (&one.name, &one.was, None),
            ItemKind::Effect(one) => (&one.name, &one.was, None),
            ItemKind::Record(one) => (&one.name, &one.was, None),
            ItemKind::Enum(one) => (&one.name, &one.was, Some(one)),
            ItemKind::Secret(one) => (&one.name, &one.was, None),
            ItemKind::Gate(one) => (&one.name, &one.was, None),
            ItemKind::Screen(one) => (&one.name, &one.was, None),
            _ => continue,
        };
        for old in was.iter().flatten() {
            if old.implied
                && (old.name == *name || current.contains(&old.name) || known(&renames, prog, &old.name).is_some())
            {
                continue;
            }
            if old.name == *name {
                return fail(&old.span, format!("{name} is its own name, and was names one the log knew before"));
            }
            if current.contains(&old.name) {
                return fail_help(
                    &old.span,
                    format!("{} is a name of the program now, and the log would read it as {name}", old.name),
                    format!("rename the other one, or remove {} from was", old.name),
                );
            }
            if let Some(claimed) = known(&renames, prog, &old.name) {
                return fail_help(
                    &old.span,
                    format!("{} was already {claimed}", old.name),
                    "a name of the log becomes one declaration",
                );
            }
            renames.push((old.name.clone(), name.clone()));
            // An enum's tags were named by the module the enum was in: `Status was shop.Status` read `shop.Open` as its
            // `Open`.
            if let Some(held) = held {
                let before = old.name.rfind('.').map_or("", |at| &old.name[..=at]);
                for tag in held.names() {
                    let was_tag = format!("{before}{}", own_name(tag));
                    if was_tag != tag && !current.contains(&was_tag) && known(&renames, prog, &was_tag).is_none() {
                        renames.push((was_tag, tag.to_string()));
                    }
                }
            }
        }
    }
    for (old, now) in renames {
        prog.renames.insert(old, now);
    }
    Ok(())
}

// How many values an item holds at one time as it is written.
fn held_at_once(item: &Item) -> usize {
    match &item.kind {
        ItemKind::Effect(effect) => effect.params.len() + places_of(&effect.body),
        ItemKind::Test(test) => places_of(&test.body),
        _ => {
            let mut most = 0;
            item_exprs(item, &mut |e| most = most.max(places(e)));
            most
        }
    }
}

// What an item holds, and the bounds an effect or a secret says, each within the line no program crosses: `commits
// 256.kib`, `waits 5.s`, `steps 50_000_000`.
fn check_bounds(item: &Item) -> Result<()> {
    let mut wrong = Vec::new();
    if held_at_once(item) > bounds::HELD_AT_ONCE {
        let most = bounds::written_count(i64::try_from(bounds::HELD_AT_ONCE).unwrap_or(i64::MAX));
        wrong.push(
            CompileError::new(item.span.clone(), format!("this holds more than {most} values at one time"))
                .help("make it of parts, each a pure of its own; the items of a list count for nothing"),
        );
    }
    match &item.kind {
        ItemKind::Effect(effect) => {
            if let Some(bytes) = &effect.commits
                && !(bounds::COMMIT_BYTES_LEAST..=bounds::COMMIT_BYTES_MOST).contains(&bytes.value)
            {
                let least = bounds::written_size(bounds::COMMIT_BYTES_LEAST);
                let most = bounds::written_size(bounds::COMMIT_BYTES_MOST);
                let nearest = bytes.value.clamp(bounds::COMMIT_BYTES_LEAST, bounds::COMMIT_BYTES_MOST);
                wrong.push(bound_error(
                    bytes,
                    format!(
                        "effect {} commits from {least} to {most}, as one commit is one event sent to every window it reaches",
                        effect.name
                    ),
                    format!("effect {}(...) commits {}", effect.name, bounds::written_size(nearest)),
                    &bounds::written_size(nearest),
                ));
            }
            if let Some(ms) = &effect.waits
                && !(1..=bounds::WAIT_MS_MOST).contains(&ms.value)
            {
                wrong.push(bound_error(
                    ms,
                    format!(
                        "a call of effect {} waits from 1.ms to {}, as a call that waits holds its caller's window",
                        effect.name,
                        write_duration(bounds::WAIT_MS_MOST)
                    ),
                    format!(
                        "effect {}(...) waits {}",
                        effect.name,
                        write_duration(ms.value.clamp(1, bounds::WAIT_MS_MOST))
                    ),
                    &write_duration(ms.value.clamp(1, bounds::WAIT_MS_MOST)),
                ));
            }
            if let Some(steps) = &effect.steps
                && !(bounds::STEPS_LEAST..=bounds::STEPS_MOST).contains(&steps.value)
            {
                let nearest = bounds::written_count(steps.value.clamp(bounds::STEPS_LEAST, bounds::STEPS_MOST));
                wrong.push(bound_error(
                    steps,
                    format!(
                        "a call of effect {} takes from {} to {} steps, as no other call runs while it computes",
                        effect.name,
                        bounds::written_count(bounds::STEPS_LEAST),
                        bounds::written_count(bounds::STEPS_MOST)
                    ),
                    format!("effect {}(...) steps {nearest}", effect.name),
                    &nearest,
                ));
            }
        }
        ItemKind::Secret(secret) => {
            let (most, what) = if secret.source == ast::Source::Model {
                (bounds::MODEL_WAIT_MS_MOST, "model")
            } else {
                (bounds::SERVICE_WAIT_MS_MOST, "service")
            };
            if let Some(ms) = &secret.waits
                && !(1..=most).contains(&ms.value)
            {
                wrong.push(bound_error(
                    ms,
                    format!(
                        "secret {} waits for its {what} from 1.ms to {}, as a call that waits holds its caller's window",
                        secret.name,
                        write_duration(most)
                    ),
                    format!("secret {} = ... waits {}", secret.name, write_duration(ms.value.clamp(1, most))),
                    &write_duration(ms.value.clamp(1, most)),
                ));
            }
        }
        _ => {}
    }
    match wrong.len() {
        0 => Ok(()),
        1 => Err(wrong.remove(0)),
        _ => Err(CompileError::many(wrong)),
    }
}

/// A bound a program wrote out of its range: the mistake at the number, with the nearest number in range as what to
/// try, and the edit that writes it there.
pub(crate) fn bound_error(bound: &ast::Bound, reason: String, help: String, nearest: &str) -> CompileError {
    let mut err = CompileError::new(bound.span.clone(), reason).help(help);
    err.replace = vec![crate::errors::Replace::Text {
        span: bound.span.clone(),
        old: bound.written.clone(),
        text: nearest.to_string(),
        short: None,
    }];
    err
}

// `log keep 2.years`, once in a program, for thirty days at least.
fn settle_log_keep(prog: &mut Program) -> Result<()> {
    let mut said: Option<&Span> = None;
    for item in &prog.items {
        let ItemKind::LogKeep(keep) = &item.kind else { continue };
        if let Some(first) = said {
            return fail_help(
                &item.span,
                "a program says once how long its log is kept",
                format!("the first is on line {}", first.line),
            );
        }
        said = Some(&item.span);
        if bounds::whole_ms(*keep) < bounds::LOG_KEEP_MS_LEAST {
            return fail_help(
                &item.span,
                "a log keeps its events thirty days at least, as long as the ids of calls",
                "log keep 30.days",
            );
        }
        let ms = bounds::whole_ms(*keep);
        prog.log_keep = Some(ms);
    }
    Ok(())
}

// `retired` names what the log knew and the program gave up: not a name of the program now, nor one a `was` reads as
// one, and each once.
fn check_retired(prog: &mut Program) -> Result<()> {
    let current = current_names(prog);
    let mut retired: Vec<String> = Vec::new();
    for item in &prog.items {
        let ItemKind::Retired(names) = &item.kind else { continue };
        for one in names {
            let name = &one.name;
            if current.contains(name) {
                return fail_help(
                    &one.span,
                    format!("{name} is a name of the program, and retired names one the program gave up"),
                    format!("remove {name} from retired, or the declaration of {name}"),
                );
            }
            if let Some(now) = prog.renames.get(name) {
                return fail_help(
                    &one.span,
                    format!("{name} is read as {now}, by its was"),
                    format!("remove {name} from retired, or from the was of {now}"),
                );
            }
            if prog.retired.contains(name) || retired.contains(name) {
                return fail(&one.span, format!("{name} is already retired"));
            }
            retired.push(name.clone());
        }
    }
    for name in retired {
        prog.retired.insert(name, ());
    }
    Ok(())
}

fn index_items(items: Vec<Item>) -> Result<Program> {
    let mut prog = Program { items, ..Program::default() };
    for at in 0..prog.items.len() {
        let item = &prog.items[at];
        let address = match &item.kind {
            ItemKind::Asset { path, address: Some(address), .. }
            | ItemKind::Sheet { path, address: Some(address), .. } => Some((address.clone(), path.clone())),
            ItemKind::Widget(widget) => widget.address.clone().map(|address| (address, widget.path.clone())),
            _ => None,
        };
        if let Some((address, path)) = address {
            prog.assets.insert(address.clone(), path);
            if let ItemKind::Sheet { role, .. } = &item.kind {
                let list = if *role == SheetRole::Style { &mut prog.sheets } else { &mut prog.fonts };
                if !list.contains(&address) {
                    list.push(address);
                }
            }
        }
        let item = &prog.items[at];
        if let ItemKind::Texts { read: Some(read), .. } = &item.kind {
            let languages = read.table.iter().map(|(language, _)| language.clone()).collect();
            prog.texts.insert(read.set.clone(), Texts { languages, table: read.table.clone() });
        }
        let item = &prog.items[at];
        match &item.kind {
            ItemKind::Widget(one) => prog.widgets.insert(one.name.clone(), at),
            ItemKind::Shared(one) => prog.shared.insert(one.name.clone(), at),
            ItemKind::Record(one) => prog.records.insert(one.name.clone(), at),
            ItemKind::View(one) => prog.views.insert(one.name.clone(), at),
            ItemKind::Message(one) => prog.messages.insert(one.name.clone(), at),
            ItemKind::Pure(one) => prog.pures.insert(one.name.clone(), at),
            ItemKind::Effect(one) => prog.effects.insert(one.name.clone(), at),
            ItemKind::Screen(one) => prog.screens.insert(one.name.clone(), at),
            ItemKind::Flow(one) => prog.flows.insert(one.name.clone(), at),
            ItemKind::Enum(one) => {
                prog.enums.insert(one.name.clone(), at);
                for ast::Tag { name: tag, span, .. } in &one.tags {
                    let own = own_name(tag);
                    let capital = own.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && own.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                    if !capital {
                        return fail(span, format!("tag {tag} must be CapitalCase"));
                    }
                    if prog.tags.contains(tag) {
                        return fail(span, format!("tag {tag} is already declared"));
                    }
                    prog.tags.insert(tag.clone(), one.name.clone());
                }
            }
            ItemKind::Migrate(_) => prog.migrates.push(at),
            ItemKind::Every(_) => prog.everies.push(at),
            ItemKind::Gate(_) => prog.gates.push(at),
            ItemKind::Secret(_) => prog.secrets.push(at),
            ItemKind::Purpose(one) => prog.purposes.insert(one.name.clone(), at),
            ItemKind::Component(one) => prog.components.insert(one.name.clone(), at),
            ItemKind::Test(_) => prog.tests.push(at),
            ItemKind::Invariant(_) => prog.invariants.push(at),
            _ => {}
        }
    }
    Ok(prog)
}

// A value of a record has one of each of its fields in it, and a value of an enum all that one of its tags holds. So a
// record that holds itself, by itself or through others, can never be made, and neither can an enum whose every tag
// holds one of it. A tuple has one of each of its kinds too, and a `Result` one of its two; a `List`, a `Map`, or an
// `Option` may be empty, and ends the chain.
fn check_made(prog: &Program) -> Result<()> {
    // The declared kinds a value of a kind needs one of, and none of which can be made as far as is known.
    fn needs<'p>(prog: &Program, ty: &'p SType, made: &HashSet<&str>, out: &mut Vec<&'p SType>) {
        match ty.name.as_str() {
            TUPLE => ty.args.iter().for_each(|ty| needs(prog, ty, made, out)),
            "Result" => {
                let mut each = ty.args.iter().map(|ty| {
                    let mut held = Vec::new();
                    needs(prog, ty, made, &mut held);
                    held
                });
                let (done, not) = (each.next().unwrap_or_default(), each.next().unwrap_or_default());
                if !done.is_empty() && !not.is_empty() {
                    out.extend(done);
                    out.extend(not);
                }
            }
            name if made.contains(name) => {}
            name if prog.records.contains(name) || prog.enums.contains(name) => out.push(ty),
            _ => {}
        }
    }
    fn of<'p>(prog: &'p Program, name: &str, made: &HashSet<&str>) -> Vec<&'p SType> {
        let mut out = Vec::new();
        prog.parts_of(name).for_each(|ty| needs(prog, ty, made, &mut out));
        out
    }
    fn walk(
        prog: &Program,
        top: &str,
        name: &str,
        at: &Span,
        path: &mut Vec<String>,
        seen: &mut HashSet<String>,
        made: &HashSet<&str>,
    ) -> Result<()> {
        for ty in of(prog, name, made) {
            let next = &ty.name;
            if next == top {
                let mut chain = path.clone();
                chain.push(next.clone());
                let (span, reason) = if path.len() == 1 {
                    (&ty.span, format!("{top} cannot contain itself"))
                } else {
                    (at, format!("{top} contains itself: {}", chain.join(" -> ")))
                };
                let help = if prog.enums.contains(top) {
                    "give it a tag that holds none of it, or hold an Option or a List of it"
                } else {
                    "make one of the fields an Option or a List, or keep the Id of the other row"
                };
                return fail_help(span, reason, help);
            }
            if !seen.insert(next.clone()) {
                continue;
            }
            path.push(next.clone());
            let inner = if path.len() == 2 { &ty.span } else { at };
            walk(prog, top, next, inner, path, seen, made)?;
            path.pop();
        }
        Ok(())
    }
    let all: Vec<(&str, usize)> = prog.records.iter().chain(prog.enums.iter()).map(|(name, at)| (name, *at)).collect();
    let mut made: HashSet<&str> = HashSet::new();
    loop {
        let known = made.len();
        for (name, _) in &all {
            let one = prog.enum_of(name);
            let can = one.is_none() && of(prog, name, &made).is_empty()
                || one.is_some_and(|one| {
                    one.tags.iter().any(|tag| {
                        let mut held = Vec::new();
                        tag.holds.iter().for_each(|ty| needs(prog, ty, &made, &mut held));
                        held.is_empty()
                    })
                });
            if can {
                made.insert(name);
            }
        }
        if made.len() == known {
            break;
        }
    }
    for (name, at) in all.into_iter().filter(|(name, _)| !made.contains(name)) {
        walk(prog, name, name, prog.span(at), &mut vec![name.to_string()], &mut HashSet::new(), &made)?;
    }
    Ok(())
}

// What an effect asks of another system after it wrote, if anything: the place, and the system. The wait comes before
// the transaction, so every ask comes before the first write, the call of an effect among them, on each way through
// the body: a branch of an `if` that writes does not keep the other from asking.
fn asks_after_write<'p>(prog: &'p Program, stmts: &'p [Stmt], wrote: &mut bool) -> Option<(&'p Span, &'p str)> {
    for stmt in stmts {
        let mut calls = matches!(&stmt.kind, StmtKind::Call { name, .. } if prog.effects.contains(name));
        let mut found = None;
        for e in stmt_exprs(stmt) {
            walk_expr(e, &mut |e| {
                if let Some(secret) = waits_on(prog, e)
                    && *wrote
                    && found.is_none()
                {
                    found = Some((&e.span, secret.name.as_str()));
                }
                calls |= matches!(&e.kind, ExprKind::Call { name, .. } if prog.effects.contains(name));
            });
        }
        if found.is_some() {
            return found;
        }
        if calls || matches!(stmt.kind, StmtKind::Write { .. } | StmtKind::Drop(_)) {
            *wrote = true;
        }
        let before = *wrote;
        let mut after = before;
        for block in inner_blocks(stmt) {
            let mut inside = before;
            if let Some(found) = asks_after_write(prog, block, &mut inside) {
                return Some(found);
            }
            after |= inside;
        }
        *wrote = after;
    }
    None
}

// A secret parameter asks for a declared secret, which the server gives; it is not an argument. And an effect that asks
// another system waits for it before its transaction opens: it asks, and then it writes.
fn check_secrets(prog: &Program) -> Result<()> {
    // Each effect that waits, and what it waits for, said in its errors.
    let mut waiting: HashMap<String, String> = HashMap::new();
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        for param in &effect.params {
            if param.secret && prog.secret(&param.name).is_none() {
                return fail_help(
                    &param.span,
                    format!("{} is not a declared secret", param.name),
                    format!("declare it: secret {0} = env(\"NAME\") or connect(\"memory://{0}\")", param.name),
                );
            }
        }
        let mut waits: Vec<(String, bool)> = Vec::new();
        walk_stmts(&effect.body, &mut |e| {
            if let Some(secret) = waits_on(prog, e) {
                waits.push((secret.name.clone(), is_database(secret.source)));
            }
        });
        let Some((on, database)) = waits.into_iter().next() else { continue };
        if let Some((at, asked)) = asks_after_write(prog, &effect.body, &mut false) {
            return fail_help(
                at,
                format!("effect {name} asks {asked} after it writes, and the wait comes before the transaction"),
                "ask first, keep the answer with let, and write after",
            );
        }
        waiting.insert(name.to_string(), if database { "a database".into() } else { on });
    }
    // A call that waits for a database is run again once its rows are there. What runs it must be able to wait for it:
    // a window, the operator, the clock. Inside another effect's transaction, in a message that is delivered once by
    // its key, or behind a gate, it could not.
    for name in prog.effects.keys() {
        let mut found = Ok(());
        each_stmt(&prog.effect(name).expect("an effect").body, &mut |stmt| {
            if found.is_err() {
                return;
            }
            // A call of an effect that waits, as a statement or as a value, `let r = fetch(q)`.
            let mut called: Option<(&Span, &str)> = match &stmt.kind {
                StmtKind::Call { name, .. } if waiting.contains_key(name) => Some((&stmt.span, name.as_str())),
                _ => None,
            };
            for e in stmt_exprs(stmt) {
                walk_expr(e, &mut |e| {
                    if called.is_none()
                        && let ExprKind::Call { name, .. } = &e.kind
                        && waiting.contains_key(name)
                    {
                        called = Some((&e.span, name.as_str()));
                    }
                });
            }
            if let Some((at, name)) = called {
                found = fail_help(
                    at,
                    format!("{name} waits for {}, and an effect does not call it", waiting[name]),
                    "run it with after, or call it from a window",
                );
                return;
            }
            match &stmt.kind {
                StmtKind::After(after) if after.key.is_some() => {
                    let names = [
                        if after.exec.is_some() { "" } else { after.name.as_str() },
                        after.then.as_ref().map_or("", |one| one.name.as_str()),
                        after.compensate.as_ref().map_or("", |one| one.name.as_str()),
                    ];
                    if let Some(waits) = names.into_iter().find(|name| waiting.contains_key(*name)) {
                        found = fail_help(
                            &stmt.span,
                            format!("{waits} waits for {}, and a message with a key does not run it", waiting[waits]),
                            "send the message to an effect that does not wait, and wait from a window or with after without a key",
                        );
                    }
                }
                _ => {}
            }
        });
        found?;
    }
    for (item, gate) in prog.gates() {
        for call in &gate.calls {
            if let Some(on) = waiting.get(&call.name) {
                return fail_help(
                    &item.span,
                    format!("{} waits for {on}, and a gate does not run it", call.name),
                    "let the gate's effect run it with after",
                );
            }
        }
    }
    Ok(())
}

// An effect outside any organisation that makes one writes the organisation and its first rows, each new: they are the
// one organisation's, which nothing else reaches before the call commits. So they are one transaction, as a row is.
fn makes_organisation(prog: &Program, effect: &ast::Effect, identities: &BTreeSet<String>) -> bool {
    let Some(tenant) = &prog.tenant else { return false };
    if effect.place != Some(Place::Outside) {
        return false;
    }
    let rows: Vec<(&str, &str)> = identities.iter().map(|key| key.split_once('\0').unwrap_or((key, ""))).collect();
    if !rows.iter().all(|(_, who)| who.starts_with("fresh:")) {
        return false;
    }
    rows.iter().filter(|(collection, _)| *collection == tenant.collection).count() == 1
        && rows.iter().all(|(collection, _)| *collection == tenant.collection || tenant.scoped.contains(collection))
}

// An effect that makes the root of a domain with its first rows: one new root, and new rows of that domain.
fn makes_domain(prog: &Program, identities: &BTreeSet<String>) -> bool {
    let rows: Vec<(&str, &str)> = identities.iter().map(|key| key.split_once('\0').unwrap_or((key, ""))).collect();
    let roots: Vec<&str> = rows
        .iter()
        .filter(|(collection, _)| prog.domains.roots.contains(collection))
        .map(|(collection, _)| *collection)
        .collect();
    let [root] = roots.as_slice() else { return false };
    rows.iter().all(|(collection, who)| {
        who.starts_with("fresh:")
            && (collection == root || prog.domains.of(collection).is_some_and(|(roots, _)| roots == *root))
    })
}

fn check_effects(prog: &Program) -> Result<()> {
    let mut touched = Touched::new(prog);
    for (name, at) in prog.effects.iter() {
        let effect = prog.effect(name).expect("an effect");
        let span = prog.span(*at);
        if !matches!(effect.body.first().map(|stmt| &stmt.kind), Some(StmtKind::Allow(_))) {
            return fail(span, format!("effect {name} must start with allow"));
        }
        let found = touched.of(effect);
        if found.identities.len() > 1
            && !makes_organisation(prog, effect, &found.identities)
            && !makes_with_ties(prog, effect, &found.identities)
            && !makes_domain(prog, &found.identities)
        {
            let shown: Vec<String> = found.identities.iter().map(|key| show_identity(key)).collect();
            return fail(span, format!("effect {name} touches {}", shown.join(" and ")));
        }
        if let Some((missing, at)) = found.missing.first() {
            let locks: Vec<&str> = effect.locks.iter().map(String::as_str).chain([missing.as_str()]).collect();
            let write = format!("effect {name}(...) locks {}", locks.join(", "));
            let help = if prog.relations.values().any(|one| one.collection == *missing) {
                format!("a relation's rows are read whole, as a count reads them: {write}")
            } else {
                write
            };
            return fail_help(at, format!("effect {name} must lock {missing}"), help);
        }
        check_crossings(effect, prog)?;
    }
    Ok(())
}

fn check_replicas(prog: &Program) -> Result<()> {
    for (name, at) in prog.shared.iter() {
        let Some(of) = &prog.shared_of(name).expect("a shared").replica_of else { continue };
        let span = prog.span(*at);
        if of == name {
            return fail(span, format!("{name} cannot copy itself"));
        }
        let Some(source) = prog.shared_of(of) else { return fail(span, format!("unknown shared {of}")) };
        if source.replica_of.is_some() {
            return fail(span, format!("{of} is a replica"));
        }
    }
    Ok(())
}

// A view and a message are the two ways a row leaves the server, and each says who may have it and what of it.
fn check_messages(prog: &Program) -> Result<()> {
    let views = prog.views.iter().map(|(_, at)| *at);
    let messages = prog.messages.iter().map(|(_, at)| *at);
    for at in views.chain(messages) {
        let (kind, name, of, fields, allow) = match &prog.items[at].kind {
            ItemKind::View(one) => ("view", &one.name, &one.of, &one.fields, &one.allow),
            ItemKind::Message(one) => ("message", &one.name, &one.of, &one.fields, &one.allow),
            _ => continue,
        };
        let span = prog.span(at);
        if allow.is_none() {
            let verb = if kind == "view" { "see" } else { "have" };
            return fail_help(
                span,
                format!("{kind} {name} must allow"),
                format!("say who may {verb} it: allow anyone, or allow owner == caller"),
            );
        }
        let Some(record) = prog.record(of) else { return fail(span, format!("unknown record {of}")) };
        for field in fields {
            if !record.fields.iter().any(|one| one.name == *field) {
                return fail(span, format!("{field} is not a field of {of}"));
            }
        }
    }
    Ok(())
}
