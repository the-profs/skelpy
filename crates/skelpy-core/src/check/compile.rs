//! A program checked whole: its files linked, its passes run in phases, and what each finds said together. Inside a
//! phase, a mistake in one item or one pass does not stop the others, so every mistake the phase finds is reported
//! together; a phase runs only on what the phases before it accepted, so a later pass never reads a program that an
//! earlier one refused.

use super::copies::settle_copies;
use super::domain::check_reached;
use super::effects::{Touched, show_identity};
use super::endless::check_made;
use super::expand::{Made, check_components, derive, expand_ui};
use super::expr::{asks_first, check_value_expr, is_database, waits_on};
use super::functions::{check_functions, settle_functions};
use super::growing::check_turns;
use super::interfaces::{Seen, asks, settle_interfaces};
use super::lines::check_lines;
use super::markup::check_markup;
use super::modules::{Brought, Linked, Unit, link_modules};
use super::payload::{check_crossings, check_payload};
use super::personal::{check_owned, check_personal};
use super::plain::{plain_tag, plain_tags};
use super::program::{Program, Texts};
use super::pure::{check_pures, check_signed};
use super::purpose::check_purposes;
use super::refusals::check_refusals;
use super::relation::{makes_with_ties, settle_relations};
use super::replica::{check_lookups, check_mixed, check_reads};
use super::schema::check_migrates;
use super::screen::{check_flow, check_screen};
use super::shapes::{check_shapes, table_of};
use super::tenant::{check_tenant_screens, settle_tenant};
use super::typecheck::check_types;
use super::versions::{call_pures, write_versions};
use super::walk::{each_stmt, inner_blocks, item_exprs, stmt_exprs, walk_expr, walk_item, walk_stmts};
use crate::bounds;
use crate::errors::{CompileError, Found, Replace, Result, Span, fail, fail_help};
use crate::eval::code::Code;
use crate::eval::constants::Alone;
use crate::eval::machine::Machine;
use crate::eval::{NoHooks, NoNames, Stop, places, places_of};
use crate::ordered::Ordered;
use crate::syntax::ast::{self, ExprKind, Item, ItemKind, OwnValue, Place, SheetRole, Stmt, StmtKind, Ui, UiKind};
use crate::syntax::parser::parse;
use crate::syntax::show::{held_name, show_expr, written_name};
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
    compile_units(vec![Unit { items, ..Unit::default() }])
}

/// A program of many files, checked: the files are linked first, each name resolved to its declaration.
///
/// # Errors
///
/// Every mistake of the program.
pub fn compile_units(units: Vec<Unit>) -> Result<Program> {
    let (prog, unused) = compile_as_written(units)?;
    unused.map_or(Ok(prog), Err)
}

/// A program of many files as it is while it is written: one whose only mistakes are imports that nothing uses, which a
/// program that runs may have for as long as the line that will use them is not there, is given with them.
///
/// # Errors
///
/// Every mistake of the program, when it has any other.
pub fn compile_as_written(units: Vec<Unit>) -> Result<(Program, Option<CompileError>)> {
    let Linked { items, seen, brought, unused, wrong } = link_modules(units);
    let mut found = Found::default();
    let is_linked = wrong.is_empty();
    for err in wrong {
        found.push(err);
    }
    let prog = compile_linked(items, seen, brought).map_err(|err| found.beside(Err(err)));
    found.unused(unused);
    match (prog, found.settle().map_err(written)) {
        (Ok(prog), Ok(())) => Ok((prog, None)),
        // Of a program that is right, only what it imports is left to say.
        (Ok(prog), Err(unused)) if is_linked => Ok((prog, Some(unused))),
        (_, wrong) => Err(wrong.expect_err("a program that is not right has a mistake")),
    }
}

// Each start of a shared, worked out as the program will when it starts: one that stops there, as a number its kind does
// not hold does, is a mistake of the program, and not a value it could begin with.
fn check_starts(prog: &Program) -> Result<()> {
    let mut found = Found::default();
    let mut code = Code::new(prog);
    // A pure that takes nothing is worked out as the code is made, and what stops it then stops it wherever it is called.
    for (name, came) in code.alone() {
        if let (Alone::Stops(why), Some(at)) = (came, prog.pures.get(name)) {
            let reason = format!("{} takes nothing, and stops whenever it is called: {why}", written_name(name));
            let help = "a pure that takes nothing gives one value, which is worked out as the program is compiled";
            found.push(CompileError::new(prog.items[*at].span.clone(), reason).help(help));
        }
    }
    for name in prog.shared.keys() {
        let shared = prog.shared_of(name).expect("a shared");
        let start = code.add(&shared.init, &[]);
        let why = match Machine::new().run(&code, start, Vec::new(), &mut NoHooks, &NoNames) {
            Err(Stop::Said(why)) => Some(why),
            Err(Stop::Spent(at)) => Some(Stop::spent(&at)),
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
// is, and on the last line of what a bench measures the value it works out: a line that reads as a call is one of an
// effect, and only the program says which of the two the name is. A call of an effect that gives a result is one too,
// in an effect that says it gives one: what it gave is named, and given.
fn settle_results(prog: &mut Program) {
    // The call of an effect as a line of its own, and what it gave.
    fn called(span: &Span, name: String, args: Vec<ast::Expr>) -> (ast::Stmt, ast::Expr) {
        let expr = ast::Expr::new(span.clone(), ast::ExprKind::Call { name, args, as_: None, in_: None });
        let name = held_name(&show_expr(&expr), 0);
        let given = ast::Expr::new(span.clone(), ast::ExprKind::Name(name.clone()));
        (ast::Stmt { span: span.clone(), kind: StmtKind::Let { name, shape: None, ty: None, expr } }, given)
    }
    fn last(body: &mut Vec<ast::Stmt>, pures: &HashSet<String>, giving: Option<&HashSet<String>>) {
        let Some(stmt) = body.last_mut() else { return };
        match &mut stmt.kind {
            StmtKind::If { then, els, .. } => {
                last(then, pures, giving);
                last(els, pures, giving);
            }
            StmtKind::Call { name, args, as_: None, in_: None }
                if giving.is_some_and(|giving| giving.contains(name)) =>
            {
                let (line, given) = called(&stmt.span, std::mem::take(name), std::mem::take(args));
                stmt.kind = StmtKind::Result(given);
                body.insert(body.len() - 1, line);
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
    // `return place(order)`, which ends its lines.
    fn returned(body: &mut Vec<ast::Stmt>, effects: &HashSet<String>) {
        body.iter_mut().flat_map(super::walk::inner_blocks_mut).for_each(|block| returned(block, effects));
        if let Some(ast::Stmt { span, kind: StmtKind::Return(Some(value)) }) = body.last_mut()
            && let ast::ExprKind::Call { name, args, as_: None, in_: None } = &mut value.kind
            && effects.contains(name)
        {
            let (line, given) = called(span, std::mem::take(name), std::mem::take(args));
            *value = given;
            body.insert(body.len() - 1, line);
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
                stmt.kind = StmtKind::Let { name, shape: None, ty: None, expr };
            }
            let tail = tail && matches!(stmt.kind, StmtKind::If { .. });
            for block in super::walk::inner_blocks_mut(stmt) {
                asked(block, tail);
            }
        }
    }
    let pures = prog.pures.keys().map(str::to_string).collect();
    let effects = prog.effects.keys().map(str::to_string).collect();
    let gives = |name: &&str| prog.effect(name).is_some_and(|effect| effect.ret.is_some());
    let giving: HashSet<String> = prog.effects.keys().filter(gives).map(str::to_string).collect();
    for item in &mut prog.items {
        if let ItemKind::Effect(effect) = &mut item.kind {
            last(&mut effect.body, &pures, effect.ret.is_some().then_some(&giving));
            returned(&mut effect.body, &effects);
            asked(&mut effect.body, true);
        }
        if let ItemKind::Test(test) = &mut item.kind {
            // What a bench measures may end with a value, and in a test no line is one.
            for line in &mut test.body {
                if let StmtKind::Measure { body } = &mut line.kind {
                    last(body, &pures, None);
                }
            }
            asked(&mut test.body, false);
        }
    }
}

// What a view reads by a name and its arguments is the rows of a flow, `named(search)`, or what a pure gives, `days(3)`,
// a value read in place: only the program says which.
fn settle_calls(prog: &mut Program) {
    let pures: HashSet<String> = prog.pures.keys().map(str::to_string).collect();
    let flows: HashSet<String> = prog.flows.keys().map(str::to_string).collect();
    let mut rows = |e: &mut ast::Expr| {
        if let ast::ExprKind::Call { name, args, as_: None, in_: None } = &mut e.kind
            && flows.contains(name)
        {
            let (flow, args) = (std::mem::take(name), std::mem::take(args));
            e.kind = ast::ExprKind::Rows { held: flow.clone(), flow, args, by: Vec::new() };
        }
    };
    for item in &mut prog.items {
        let (ui, stmts) = match &mut item.kind {
            ItemKind::Screen(screen) => {
                let ast::Screen { ui, locals, presence, own, .. } = &mut **screen;
                (ui, vec![locals, presence, own])
            }
            ItemKind::Component(component) => (&mut component.ui, vec![&mut component.own]),
            _ => continue,
        };
        for stmts in stmts {
            super::walk::walk_stmts_mut(stmts, &mut rows);
        }
        super::walk::walk_ui_mut(ui, &mut rows);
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
        let kind = ast::ExprKind::Method {
            recv,
            name: method.into(),
            args,
            kind: None,
            reads: None,
            as_: None,
            in_: None,
            purpose: None,
            of_text: false,
        };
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

// A program whose pures ask something of the kinds they take is read as it is written, which finds the kinds that each
// use of one gives, and then with a pure of its own for each of those kinds (`versions.rs`).
fn compile_linked(items: Vec<Item>, seen: Seen, brought: HashMap<Option<String>, Brought>) -> Result<Program> {
    let mut found = Found::default();
    let mut prog = settled(items, seen, brought, &mut found)?;
    let mut prog = if asks(&prog) {
        let written = checked(prog.clone(), &mut found)?;
        let made = write_versions(&mut prog, &written)?;
        checked(prog, &mut found).map_err(|err| made.told(err))?
    } else {
        checked(prog, &mut found)?
    };
    plain_tags(&mut prog);
    Ok(prog)
}

// The items of a program, each name of them known, and what a line or a node says made what it stands for.
#[allow(clippy::too_many_lines)]
fn settled(
    mut items: Vec<Item>,
    seen: Seen,
    brought: HashMap<Option<String>, Brought>,
    found: &mut Found,
) -> Result<Program> {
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
    let interfaces = settle_interfaces(&mut items, seen)?;
    let mut prog = Program { interfaces, brought, ..index_items(items)? };
    found.attempt(settle_copies(&mut prog));
    settle_results(&mut prog);
    settle_entries(&mut prog);
    settle_calls(&mut prog);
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
        let mut ui = expand_ui(ui, &prog, &made, 0, &[], found);
        let span = prog.items[at].span.clone();
        let ItemKind::Screen(screen) = &mut prog.items[at].kind else { unreachable!() };
        // A screen's own values are kept as a component's are, around its nodes.
        let owns: Vec<OwnValue> = screen
            .own
            .iter()
            .filter_map(|own| match &own.kind {
                StmtKind::Own { name, ty, expr } => {
                    Some(OwnValue { name: name.clone(), ty: ty.clone(), expr: expr.clone() })
                }
                _ => None,
            })
            .collect();
        if !owns.is_empty() {
            let kind = UiKind::Given { component: screen.name.clone(), props: Vec::new(), owns, children: ui };
            ui = vec![Ui { span, kind }];
        }
        screen.ui = ui;
    }
    Ok(prog)
}

// A program checked, with what the checks find of it, and what was found of it before. What is known only of the program
// that runs, where a call of a pure of an interface is of one pure, is checked in the second reading of a program that
// is read twice.
fn checked(mut prog: Program, found: &mut Found) -> Result<Program> {
    let runs = !asks(&prog);
    if runs && let Err(wrong) = check_reached(&prog) {
        found.push(wrong);
        found.settle()?;
    }
    found.attempt(check_turns(&prog));
    found.attempt(check_made(&prog));
    check_shapes(&prog, found);
    check_asked(&prog, found);
    found.attempt(check_secrets(&prog));
    check_pures(&prog, found);
    check_effects(&prog, found);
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
    // The kinds are asked for beside what is wrong already, so that a mistake is not told only once another is mended.
    let kinds = check_types(&mut prog);
    let known = kinds.is_ok();
    found.beside(kinds);
    if !known {
        found.settle()?;
    }
    let mut after = Found::default();
    after.attempt(check_was_tags(&mut prog));
    call_pures(&mut prog);
    after.attempt(check_functions(&prog));
    let signed = check_signed(&prog);
    // A start that checks a signature is one that nothing works out.
    if runs && signed.is_ok() {
        after.attempt(check_starts(&prog));
    }
    after.attempt(signed);
    check_touched(&prog, &mut after);
    // What an effect says it reads of a copy is checked once a copy mixed with what it copies has been refused.
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        after.attempt(check_reads(&prog, effect));
        after.attempt(check_payload(&prog, effect));
    }
    for name in prog.screens.keys() {
        after.attempt(check_refusals(&prog, name));
    }
    after.attempt(check_mixed(&prog));
    found.beside(after.settle());
    found.settle()?;
    // What is personal is known by the kinds, so it is checked once the kinds are known.
    check_personal(&mut prog)?;
    // A field's record is known once the kinds are, and with it what each use of a field is kept for.
    check_purposes(&mut prog)?;
    // The constants were worked out of the program as it was before these two wrote in it: the first code made of the
    // program as it is now works them out, and each one after it reads them.
    prog.constants = std::sync::OnceLock::new();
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
    let mut names: Ordered<String> = Ordered::default();
    for item in &prog.items {
        let (name, was) = match &item.kind {
            ItemKind::Shared(one) => (&one.name, &one.was),
            ItemKind::Effect(one) => (&one.name, &one.was),
            ItemKind::Record(one) => (&one.name, &one.was),
            ItemKind::Enum(one) => (&one.name, &one.was),
            ItemKind::Secret(one) => (&one.name, &one.was),
            ItemKind::Gate(one) => (&one.name, &one.was),
            ItemKind::Screen(one) => (&one.name, &one.was),
            _ => continue,
        };
        for old in was.iter().flatten() {
            if old.implied && (old.name == *name || current.contains(&old.name) || names.contains(&old.name)) {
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
            if let Some(claimed) = names.get(&old.name) {
                return fail_help(
                    &old.span,
                    format!("{} was already {claimed}", old.name),
                    "a name of the log becomes one declaration",
                );
            }
            names.insert(old.name.clone(), name.clone());
        }
    }
    prog.renames.names = names;
    Ok(())
}

// An enum's tags were named by the module the enum was in: `Status was shop.Status` reads `shop.Open` as its `Open`. The
// log writes a tag without its enum, so one that another enum has there would be read as both. Only the enums that a log
// holds are asked for: the ones in a shared value, and in what an effect takes and gives.
fn check_was_tags(prog: &mut Program) -> Result<()> {
    let effects = prog.effects.keys().filter_map(|name| prog.effect(name));
    let called = effects.flat_map(|one| one.params.iter().map(|param| &param.ty).chain(&one.ret));
    let held = prog.reached(prog.kept.values().chain(called));
    let held: Vec<&ast::Enum> =
        prog.enums.keys().filter(|name| held.contains(name)).filter_map(|name| prog.enum_of(name)).collect();
    let mut now: HashMap<String, &str> = HashMap::new();
    for one in &held {
        now.extend(one.names().map(|tag| (plain_tag(&one.name, tag), one.name.as_str())));
    }
    let mut tags: Ordered<String> = Ordered::default();
    for one in &held {
        for (old, tag) in one.was.iter().flatten().flat_map(|old| one.names().map(move |tag| (old, tag))) {
            let (was, is) = (plain_tag(&old.name, tag), plain_tag(&one.name, tag));
            if was == is || prog.renames.names.get(&old.name) != Some(&one.name) {
                continue;
            }
            let read = tags.get(&was).filter(|read| **read != is).map(|read| format!("is read as {read}"));
            if let Some(taken) = now.get(&was).map(|of| format!("is a tag of {of} now")).or(read) {
                return fail_help(
                    &old.span,
                    format!("the log would read {was} as {is}, and {was} {taken}"),
                    "keep the enums that share a tag in one module, as the log writes a tag by its module",
                );
            }
            tags.insert(was, is);
        }
    }
    prog.renames.tags = tags;
    Ok(())
}

// How many values an item holds at one time as it is written.
fn held_at_once(item: &Item) -> usize {
    match &item.kind {
        ItemKind::Effect(effect) => effect.params.len() + places_of(&effect.body),
        ItemKind::Test(test) => test.with.as_ref().map_or(0, |with| with.values.len()) + places_of(&test.body),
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
            if let Some(now) = prog.renames.names.get(name) {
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
            ItemKind::Test(test) => {
                if test.bench {
                    prog.benches.push(at);
                } else {
                    prog.tests.push(at);
                }
            }
            ItemKind::Invariant(_) => prog.invariants.push(at),
            _ => {}
        }
    }
    Ok(prog)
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

// An effect that uses a secret asks for it, `effect pay(bank: secret, cents: Int)`, so what it reaches outside is read
// where it is declared, as what it locks is.
fn check_asked(prog: &Program, found: &mut Found) {
    for (name, item) in prog.effects.iter() {
        let effect = prog.effect(name).expect("an effect");
        let mut asked: HashSet<&str> =
            effect.params.iter().filter(|param| param.secret).map(|param| param.name.as_str()).collect();
        let mut uses: Vec<(&Span, &str)> = Vec::new();
        walk_stmts(&effect.body, &mut |e| {
            if let ExprKind::Name(used) = &e.kind
                && prog.secret(used).is_some()
            {
                uses.push((&e.span, used));
            }
        });
        each_stmt(&effect.body, &mut |stmt| {
            if let StmtKind::After(after) = &stmt.kind
                && let Some(conn) = &after.exec
            {
                uses.push((&stmt.span, conn));
            }
        });
        for (at, used) in uses {
            if !asked.insert(used) {
                continue;
            }
            let (own, secret) = (own_name(name), own_name(used));
            let rest = if effect.params.is_empty() { "" } else { ", ..." };
            let mut err =
                CompileError::new(at.clone(), format!("{own} uses the secret {secret} and does not ask for it"))
                    .help(format!("effect {own}({secret}: secret{rest})"));
            err.replace.push(Replace::Text {
                span: prog.span(*item).clone(),
                old: format!("{own}("),
                text: match effect.params.first() {
                    None => format!("{own}({secret}: secret"),
                    Some(next) if next.span.line > prog.span(*item).line => format!("{own}({secret}: secret,"),
                    Some(_) => format!("{own}({secret}: secret, "),
                },
                short: None,
            });
            found.push(err);
        }
    }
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
        let Some(secret) = asks_first(prog, name) else { continue };
        let on = if is_database(secret.source) { "a database".to_string() } else { secret.name.clone() };
        if let Some((at, asked)) = asks_after_write(prog, &effect.body, &mut false) {
            return fail_help(
                at,
                format!("effect {name} asks {asked} after it writes, and the wait comes before the transaction"),
                "ask first, keep the answer with let, and write after",
            );
        }
        waiting.insert(name.to_string(), on);
    }
    // A call that waits for another system is run again once its answer is there. What runs it must be able to wait for
    // it: a window, the operator, the clock, a message. Inside another effect's transaction, in the `else` of a message
    // or the `then` of a write, which follow what was done at once, or behind a gate, it could not.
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
                    let follow = [
                        ("the then of a write", after.then.as_ref().filter(|_| after.exec.is_some())),
                        ("an else", after.undo()),
                    ];
                    let waits = follow.into_iter().find_map(|(what, one)| {
                        let name = &one?.name;
                        waiting.get(name).map(|on| format!("{name} waits for {on}, and {what} does not run it"))
                    });
                    if let Some(reason) = waits {
                        found = fail_help(&stmt.span, reason, "let the effect it names run it with after");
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

// What each effect says of itself: who may call it, what it locks, and what each message it sends is taken once by.
fn check_effects(prog: &Program, found: &mut Found) {
    for (name, at) in prog.effects.iter() {
        let effect = prog.effect(name).expect("an effect");
        if !matches!(effect.body.first().map(|stmt| &stmt.kind), Some(StmtKind::Allow(_))) {
            found.err(prog.span(*at), format!("effect {name} must start with allow"), None);
        }
        for lock in effect.locks.iter().filter(|lock| !prog.shared.contains(&lock.name)) {
            found.push(prog.unknown("shared", &lock.name, &lock.span, prog.shared.keys()));
        }
        found.attempt(check_crossings(effect, prog));
    }
}

// What each effect touches: one row, or what it locks. It is known once each name an effect reads is, and each pure it
// calls: a row found by a name that is mistyped is no row of another.
fn check_touched(prog: &Program, found: &mut Found) {
    let mut touched = Touched::new(prog);
    for (name, at) in prog.effects.iter() {
        let effect = prog.effect(name).expect("an effect");
        let does = touched.of(effect);
        if does.identities.len() > 1
            && !makes_organisation(prog, effect, &does.identities)
            && !makes_with_ties(prog, effect, &does.identities)
            && !makes_domain(prog, &does.identities)
        {
            let shown: Vec<String> = does.identities.iter().map(|key| show_identity(key)).collect();
            // What it reads is held whole rather than what it writes, which others write too.
            let mut written: HashSet<&str> = HashSet::new();
            each_stmt(&effect.body, &mut |stmt| {
                if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
                    written.insert(&path.root);
                }
            });
            let mut lists = does.identities.iter().filter_map(|key| key.split('\0').next());
            let one = lists.clone().find(|list| !written.contains(list)).or_else(|| lists.next()).unwrap_or_default();
            found.err(
                prog.span(*at),
                format!("effect {name} touches {}", shown.join(" and ")),
                Some(format!(
                    "write the second row in a message, with after, or hold its collection whole, effect {name}(...) locks {one}, so that calls take turns"
                )),
            );
            continue;
        }
        // Each says all that the effect is to lock, so that what it says is written once.
        let locks: Vec<&str> = effect.locks.iter().map(|lock| lock.name.as_str()).collect();
        let locks: Vec<&str> = locks.into_iter().chain(does.missing.iter().map(|(list, _)| list.as_str())).collect();
        let write = format!("effect {name}(...) locks {}", locks.join(" locks "));
        for (missing, at) in &does.missing {
            let help = if prog.relations.values().any(|one| one.collection == *missing) {
                format!("a relation's rows are read whole, as a count reads them: {write}")
            } else {
                write.clone()
            };
            found.err(at, format!("effect {name} must lock {missing}"), Some(help));
        }
    }
}

fn check_replicas(prog: &Program) -> Result<()> {
    for (name, at) in prog.shared.iter() {
        let Some(of) = &prog.shared_of(name).expect("a shared").replica_of else { continue };
        let span = prog.span(*at);
        if of == name {
            return fail(span, format!("{name} cannot copy itself"));
        }
        let Some(source) = prog.shared_of(of) else { return Err(prog.unknown("shared", of, span, prog.shared.keys())) };
        if source.replica_of.is_some() {
            return fail(span, format!("{of} is a replica"));
        }
    }
    Ok(())
}

// A view and a message are the two ways a row leaves the server, and each says who may have it and what of it.
fn check_messages(prog: &Program) -> Result<()> {
    let mut found = Found::default();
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
            let help = format!("say who may {verb} it: allow anyone, or allow owner == caller");
            found.err(span, format!("{kind} {name} must allow"), Some(help));
        }
        let Some(record) = prog.record(&of.name) else {
            found.push(prog.unknown("record", &of.name, &of.span, prog.records.keys()));
            continue;
        };
        for field in fields {
            if !record.fields.iter().any(|one| one.name == field.name) {
                found.push(prog.not_a_field(&field.name, record, &field.span));
            }
        }
    }
    found.settle()
}
