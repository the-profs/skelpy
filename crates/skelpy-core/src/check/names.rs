//! Each name means one thing. A top-level name is declared once, whatever it names, and a name made inside an effect,
//! a pure, a screen, a flow, a component, or a test does not take the place of another name that can be seen from
//! there: not a declared one, not one made before it, and not one the language binds. So `caller` is always the caller,
//! and `n <- n + 1` is always the shared `n`.

use super::interfaces::{taking, without};
use super::types::{Ask, is_kind};
use super::walk::{children, holds_lines, inner_blocks, inner_uis, stmt_exprs, ui_exprs};
use crate::errors::{Found, Result, Span, fail, fail_help};
use crate::syntax::ast::{
    self, Among, Expr, ExprKind, Implement, Item, ItemKind, KindParam, NO_NAME, Param, SELF, Shape, Stmt, StmtKind,
    Tried, TriedWith, Ui, UiKind,
};
use crate::syntax::parser::item_kind;
use crate::syntax::show::{is_held, written_name};
use std::collections::{HashMap, HashSet};

// The names the runtime binds before a program runs. `tenant` is one in a program that keeps organisations apart, and
// a name like any other in one that does not.
const BOUND: &[(&str, &str)] = &[
    ("caller", "the identity of whoever is calling"),
    ("operator", "the identity of the operator"),
    ("clock", "the identity of the clock"),
    ("now", "the time of the event an effect makes"),
];
const TENANT: (&str, &str) = ("tenant", "the organisation a call runs in");

// `min(a, b)` and `max(a, b)` are forms of an expression, so a pure of one of these names would be read as the form.
const FORMS: &[&str] = &["min", "max"];

struct Declared {
    kind: String,
    span: Span,
}

struct Names {
    reserved: Vec<(&'static str, &'static str)>,
    globals: HashMap<String, Declared>,
}

impl Names {
    fn reserved(&self, name: &str) -> Option<&'static str> {
        self.reserved.iter().find(|(word, _)| *word == name).map(|(_, said)| *said)
    }
}

/// The article of a word, as a mistake says it: `an effect`, `a pure`.
pub(super) fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }
}

/// The name an item declares, when it declares one a program reads.
#[must_use]
pub fn declared_name(item: &ItemKind) -> Option<&str> {
    Some(match item {
        ItemKind::Shared(ast::Shared { name, .. })
        | ItemKind::Record(ast::Record { name, .. })
        | ItemKind::View(ast::View { name, .. })
        | ItemKind::Message(ast::Message { name, .. })
        | ItemKind::Pure(ast::Pure { name, .. })
        | ItemKind::Versioned(ast::Pure { name, .. })
        | ItemKind::Interface(ast::Interface { name, .. })
        | ItemKind::Effect(ast::Effect { name, .. })
        | ItemKind::Flow(ast::Flow { name, .. })
        | ItemKind::Enum(ast::Enum { name, .. })
        | ItemKind::Component(ast::Component { name, .. })
        | ItemKind::OldComponent { name, .. }
        | ItemKind::Asset { name, .. }
        | ItemKind::Widget(ast::Widget { name, .. })
        | ItemKind::Gate(ast::Gate { name, .. })
        | ItemKind::Relation { name, .. }
        | ItemKind::Purpose(ast::Purpose { name, .. })
        | ItemKind::Every(ast::Every { name, .. })
        | ItemKind::Test(ast::Test { name, .. }) => name,
        ItemKind::Screen(screen) => &screen.name,
        ItemKind::OldScreen(screen) => &screen.name,
        ItemKind::Secret(secret) => &secret.name,
        _ => return None,
    })
}

/// What the names of a file are: the mistakes of each, and those that an item gives something it makes and that something
/// else has, which are what it makes for whatever reads the item after.
pub struct Named {
    /// Every mistake.
    pub found: Found,
    /// The names each item takes so, in the order of the items.
    pub hidden: Vec<HashSet<String>>,
}

/// Each name means one thing, in the items of one file. `outside` holds the names a file sees from other files, by
/// what they are, so a name made inside cannot take one.
#[must_use]
pub fn check_names(items: &[Item], outside: &[(String, String)], tenant: bool) -> Named {
    let mut reserved = BOUND.to_vec();
    if tenant {
        reserved.push(TENANT);
    }
    let mut names = Names { reserved, globals: HashMap::new() };
    let mut found = Found::default();
    declare(&mut names, items, &mut found);
    for (name, kind) in outside {
        names.globals.entry(name.clone()).or_insert(Declared { kind: kind.clone(), span: Span::default() });
    }
    let hidden = items.iter().map(|item| check_item(&names, item, &mut found)).collect();
    Named { found, hidden }
}

// The names that are made inside an item.
fn check_item(names: &Names, item: &Item, found: &mut Found) -> HashSet<String> {
    let (mut here, mut hidden) = (Scope::default(), HashSet::new());
    let mut scope = Scoped { names, found, hidden: &mut hidden, scopes: vec![&mut here] };
    if let ItemKind::Record(ast::Record { kinds, .. })
    | ItemKind::Enum(ast::Enum { kinds, .. })
    | ItemKind::Pure(ast::Pure { kinds, .. }) = &item.kind
    {
        scope.kinds(kinds);
    }
    match &item.kind {
        ItemKind::Interface(one) => {
            scope.make(SELF, &item.span, "kind taken", true, false);
            for pure in &one.pures {
                scope.inner(|inner| inner.params(&pure.params));
            }
        }
        ItemKind::Implement(one) => {
            scope.whole(one);
            scope.make(SELF, &one.of.span, "kind taken", true, false);
            for pure in &one.pures {
                let ItemKind::Pure(pure) = &pure.kind else { continue };
                scope.inner(|inner| {
                    inner.params(&pure.params);
                    inner.expr(&pure.body);
                });
            }
        }
        ItemKind::Pure(pure) => {
            scope.params(&pure.params);
            scope.expr(&pure.body);
        }
        ItemKind::Effect(effect) => {
            scope.params(&effect.params);
            scope.stmts(&effect.body);
        }
        ItemKind::Flow(flow) => {
            scope.params(&flow.params);
            flow.where_.iter().for_each(|where_| scope.expr(where_));
        }
        ItemKind::Component(component) => {
            scope.params(&component.params);
            scope.stmts(&component.own);
            scope.ui(&component.ui);
        }
        ItemKind::Screen(screen) => {
            scope.params(&screen.params);
            scope.stmts(&screen.locals);
            scope.stmts(&screen.presence);
            scope.stmts(&screen.own);
            screen.allow.iter().for_each(|allow| scope.expr(allow));
            scope.ui(&screen.ui);
        }
        ItemKind::Test(test) => {
            test.with.iter().for_each(|with| scope.tried(with));
            scope.stmts(&test.body);
        }
        ItemKind::Invariant(invariant) => scope.expr(&invariant.expr),
        // Without lines, what a start or a migration names inside it is read as it always was: a log knows a
        // migration by what it says, and a name declared after it is no reason to change it.
        ItemKind::Shared(ast::Shared { init: e, .. }) | ItemKind::Migrate(ast::Migrate { body: e, .. })
            if holds_lines(e) =>
        {
            scope.expr(e);
        }
        ItemKind::View(ast::View { allow: Some(allow), .. })
        | ItemKind::Message(ast::Message { allow: Some(allow), .. }) => scope.expr(allow),
        ItemKind::Gate(gate) => {
            let told = names_of_a_gate(gate, &item.span, scope.found);
            scope.found.attempt(told);
        }
        _ => {}
    }
    hidden
}

// A gate has a name the log can hold beside its keys, keeps those as long as another system may send a message again,
// and names each parameter of a call once.
fn names_of_a_gate(gate: &ast::Gate, span: &Span, found: &mut Found) -> Result<()> {
    // The log keeps the keys of the messages between effects under `cross`, beside the keys of the gates.
    if gate.name == "cross" {
        return fail_help(
            span,
            "cross names the keys of the messages between effects in the log, and is not a gate's name",
            "gate payments ...",
        );
    }
    for call in &gate.calls {
        let params: Vec<(&str, &Span)> = call.params.iter().map(|p| (p.name.as_str(), &p.span)).collect();
        once(&params, "parameter", "", found);
    }
    // Another system sends a message again for days, so a gate keeps its keys a day at least; and a server
    // holds them as long as they are kept, so a year at most.
    let keep = gate.keep.map(crate::bounds::whole_ms);
    if keep.is_some_and(|keep| keep < crate::bounds::GATE_KEEP_MS_LEAST) {
        return fail_help(
            span,
            format!(
                "gate {} keeps its keys a day at least, as another system sends a message again for days",
                gate.name
            ),
            format!("gate {} ... keep 30.days", gate.name),
        );
    }
    if keep.is_some_and(|keep| keep > crate::bounds::GATE_KEEP_MS_MOST) {
        return fail_help(
            span,
            format!(
                "gate {} keeps its keys a year at most, as a server holds each key as long as it is kept",
                gate.name
            ),
            format!("gate {} ... keep 365.days", gate.name),
        );
    }
    Ok(())
}

fn declare(names: &mut Names, items: &[Item], found: &mut Found) {
    let mut tests: HashMap<(&str, &str), &Span> = HashMap::new();
    // A purpose is read only after `for`, so its name is apart from the names of values.
    let mut purposes: HashMap<&str, &Span> = HashMap::new();
    for item in items {
        match &item.kind {
            ItemKind::Purpose(purpose) => {
                if let Some(first) = purposes.get(purpose.name.as_str()) {
                    found.err(
                        &item.span,
                        format!("{} is already declared as a purpose", purpose.name),
                        Some(format!("the first one is on line {}", first.line)),
                    );
                    continue;
                }
                purposes.insert(&purpose.name, &item.span);
                continue;
            }
            ItemKind::Use { .. }
            | ItemKind::Import { .. }
            | ItemKind::Implement(_)
            | ItemKind::Migrate(_)
            | ItemKind::Every(_)
            | ItemKind::Invariant(_)
            | ItemKind::Sheet { .. }
            | ItemKind::Texts { .. }
            | ItemKind::Tenant { .. }
            | ItemKind::Retired(_)
            | ItemKind::LogKeep(_) => continue,
            ItemKind::Test(test) => {
                let kind = item_kind(&item.kind);
                if let Some(first) = tests.get(&(kind, test.name.as_str())) {
                    found.err(
                        &item.span,
                        format!("a {kind} named \"{}\" is already on line {}", test.name, first.line),
                        None,
                    );
                    continue;
                }
                tests.insert((kind, &test.name), &item.span);
                continue;
            }
            _ => {}
        }
        let kind = match &item.kind {
            ItemKind::Shared(shared) if shared.replica_of.is_some() => "replica",
            other => item_kind(other),
        };
        let name = declared_name(&item.kind).unwrap_or_default();
        found.attempt(add(names, name, kind, &item.span));
        match &item.kind {
            ItemKind::Enum(e) => {
                let tags: Vec<(&str, &Span)> = e.tags.iter().map(|tag| (tag.name.as_str(), &tag.span)).collect();
                once(&tags, "tag", &format!(" of {}", e.name), found);
            }
            ItemKind::Interface(one) => {
                let pures: Vec<(&str, &Span)> = one.pures.iter().map(|pure| (pure.name.as_str(), &pure.span)).collect();
                once(&pures, "pure", &format!(" of {}", one.name), found);
            }
            ItemKind::Record(record) => {
                let fields: Vec<(&str, &Span)> = record.fields.iter().map(|f| (f.name.as_str(), &item.span)).collect();
                once(&fields, "field", &format!(" of {}", record.name), found);
            }
            ItemKind::View(view) => {
                let read = view.lookups.iter().map(|lookup| (lookup.name.as_str(), &lookup.span));
                let shown: Vec<(&str, &Span)> =
                    view.fields.iter().map(|field| (field.name.as_str(), &field.span)).chain(read).collect();
                once(&shown, "field", &format!(" of {}", view.name), found);
            }
            ItemKind::Message(message) => {
                let shown: Vec<(&str, &Span)> =
                    message.fields.iter().map(|field| (field.name.as_str(), &field.span)).collect();
                once(&shown, "field", &format!(" of {}", message.name), found);
            }
            _ => {}
        }
    }
    // A tag is a name of its enum, `Token.If`, and of the file as well when nothing else there has it.
    for item in items {
        let ItemKind::Enum(e) = &item.kind else { continue };
        for tag in &e.tags {
            if let Some(said) = names.reserved(&tag.name) {
                found.err(&tag.span, format!("{} is {said}, and a tag cannot take its name", tag.name), None);
                continue;
            }
            let declared = Declared { kind: "tag".to_string(), span: tag.span.clone() };
            names.globals.entry(tag.name.clone()).or_insert(declared);
        }
    }
}

fn add(names: &mut Names, name: &str, kind: &str, span: &Span) -> Result<()> {
    if let Some(said) = names.reserved(name) {
        return fail(span, format!("{name} is {said}, and a {kind} cannot take its name"));
    }
    if FORMS.contains(&name) && kind == "pure" {
        return fail_help(
            span,
            format!("{name} is a form of the language, and a pure cannot take its name"),
            "choose another name",
        );
    }
    if (name == "min" || name == "max") && kind == "effect" {
        return fail_help(
            span,
            format!("{name} is a form of the language, and an effect cannot take its name"),
            "choose another name",
        );
    }
    if matches!(kind, "record" | "enum" | "interface" | "view" | "message") && is_kind(name) {
        return fail_help(
            span,
            format!("{name} is a kind of the language, and no {kind} takes its name"),
            "choose another name",
        );
    }
    if kind == "interface" && Ask::of(name).is_some() {
        return fail_help(
            span,
            format!("{name} is an interface of the language, and no other takes its name"),
            "choose another name",
        );
    }
    if let Some(first) = names.globals.get(name) {
        return fail_help(
            span,
            format!("{name} is already declared as {} {}", article(&first.kind), first.kind),
            format!("the first one is on line {}", first.span.line),
        );
    }
    names.globals.insert(name.to_string(), Declared { kind: kind.to_string(), span: span.clone() });
    Ok(())
}

// A list of names that must differ from each other.
fn once(names: &[(&str, &Span)], what: &str, of: &str, found: &mut Found) {
    let mut seen = HashSet::new();
    for (name, span) in names {
        if !seen.insert(*name) {
            found.err(span, format!("{name} is given twice as a {what}{of}"), None);
        }
    }
}

// The names made in a scope, as the checker holds them, and as the program wrote them with whether a `let` may declare
// one again: a parameter's, a `let`'s, or a row's may be, a session's or a screen's own value's may not.
#[derive(Default)]
struct Scope {
    names: HashSet<String>,
    written: HashMap<String, bool>,
}

// The scopes from the item's to the innermost, and the names declared at the top.
struct Scoped<'a, 'b> {
    names: &'a Names,
    found: &'b mut Found,
    // The names taken here that something else has.
    hidden: &'b mut HashSet<String>,
    scopes: Vec<&'b mut Scope>,
}

impl Scoped<'_, '_> {
    fn has(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.names.contains(name))
    }

    // Whether a name as the program wrote it can be seen: by anything, or by what a `let` may not declare again.
    fn has_written(&self, name: &str, fixed_only: bool) -> bool {
        self.scopes.iter().any(|scope| scope.written.get(name).is_some_and(|again| !(fixed_only && *again)))
    }

    // A name made here: a parameter, a `let`, a loop variable, a name a pattern holds. Each is held to what can be seen
    // as the program wrote it, a local bound again (`fresh.rs`) by the name it was written with; a `let` alone may take
    // the place of a local that can be seen, which `fresh.rs` gave it a name of its own for, and not of a session or of
    // anything else made here.
    fn make(&mut self, held: &str, span: &Span, what: &str, remember: bool, asks: bool) {
        let scope = self.scopes.last_mut().expect("a scope");
        // A value a `match` or a `?` reads, under a name no program writes, hides nothing and is hidden by nothing.
        if is_held(held) {
            scope.names.insert(held.to_string());
            return;
        }
        let name = written_name(held);
        // `_` is written where a name goes and none is wanted, as many times as that is.
        if name == NO_NAME {
            return;
        }
        let hides = if what == "variable" {
            self.has(held) || self.has_written(name, true)
        } else {
            self.has_written(name, false)
        };
        if let Some(said) = self.names.reserved(name) {
            let reason = format!("{name} is {said}, and a {what} cannot take its name");
            self.found.err(span, reason, Some("use another name".to_string()));
        } else if let Some(global) = self.names.globals.get(name).filter(|_| !asks) {
            self.hidden.insert(name.to_string());
            self.found.err(
                span,
                format!(
                    "{name} is already {} {}, and {} {what} of that name would hide it",
                    article(&global.kind),
                    global.kind,
                    article(what)
                ),
                Some(format!("use another name for the {what}")),
            );
        } else if hides {
            self.found.err(
                span,
                format!("{name} is already made here, and a {what} of that name would hide it"),
                Some(format!("use another name for the {what}")),
            );
        }
        if remember {
            let scope = self.scopes.last_mut().expect("a scope");
            scope.names.insert(held.to_string());
            let again = matches!(what, "parameter" | "variable" | "loop variable" | "function's variable");
            scope.written.insert(name.to_string(), again);
        }
    }

    // The names a shape gives. What reads one reads its place of the whole by now, so each is remembered as written
    // alone: a `let` inside may take it again, as it may a local's.
    fn parts(&mut self, shape: Option<&Shape>, what: &str) {
        for part in shape.map(Shape::names).unwrap_or_default() {
            self.make(&part.name, &part.at, what, false, false);
            self.scopes.last_mut().expect("a scope").written.insert(part.name, true);
        }
    }

    // A scope inside this one, for a block, for what `inside` reads there.
    fn inner(&mut self, inside: impl FnOnce(&mut Scoped<'_, '_>)) {
        let mut scope = Scope::default();
        let mut scopes: Vec<&mut Scope> = self.scopes.iter_mut().map(|scope| &mut **scope).collect();
        scopes.push(&mut scope);
        inside(&mut Scoped { names: self.names, found: self.found, hidden: self.hidden, scopes });
    }

    // The kinds a declaration takes, each a name of its own beside the kinds that can be seen from there.
    fn kinds(&mut self, kinds: &[KindParam]) {
        for KindParam { name, span, .. } in kinds {
            if is_kind(name) {
                self.found.err(
                    span,
                    format!("{name} is a kind of the language, and no kind taken has its name"),
                    Some("choose another name, such as T".into()),
                );
                continue;
            }
            self.make(name, span, "kind taken", true, false);
        }
    }

    // The kinds an implementation takes, which are those of the kind it is for, whatever each is.
    fn whole(&mut self, one: &Implement) {
        let is = |name: &str| is_kind(name) || self.names.globals.contains_key(name);
        if let Some(said) = one.kinds.iter().find(|kind| is(&kind.name)) {
            let (of, interface) = (&one.of.name, &one.interface.name);
            if let Some((reason, help)) = without(of, interface) {
                return self.found.err(&one.of.span, reason, Some(help));
            }
            let kinds = |also| taking(of, one.kinds.len(), also);
            return self.found.err(
                &said.span,
                format!(
                    "{interface} is implemented for every {of}, whatever it holds, and not for one of {}",
                    said.name
                ),
                Some(format!(
                    "implement {interface} for {of}{}, or for {of}{} where what it holds has it",
                    kinds(None),
                    kinds(Some(interface))
                )),
            );
        }
        self.kinds(&one.kinds);
    }

    fn params(&mut self, params: &[Param]) {
        for param in params {
            // `db: secret` is how an effect asks for the secret `db`, so it names a declared secret on purpose.
            let asks =
                param.secret && self.names.globals.get(&param.name).is_some_and(|global| global.kind == "secret");
            self.make(&param.name, &param.span, "parameter", true, asks);
        }
    }

    // What a test is tried with, each value read by those after it.
    fn tried(&mut self, with: &TriedWith) {
        for Tried { name, shape, span, of } in &with.values {
            if let Among::List(list) = of {
                self.expr(list);
            }
            self.make(name, span, "parameter", true, false);
            // The names of a shape are made by a `let` each, first in the test, and here they are held to the others
            // that it is tried with.
            for part in shape.as_deref().map(Shape::names).unwrap_or_default() {
                if self.has_written(&part.name, false) {
                    self.make(&part.name, &part.at, "parameter", false, false);
                }
                self.scopes.last_mut().expect("a scope").written.insert(part.name, true);
            }
        }
        with.where_.iter().for_each(|where_| self.expr(where_));
    }

    fn stmts(&mut self, body: &[Stmt]) {
        for stmt in body {
            self.stmt(stmt);
        }
    }

    // What a statement makes is made after its expressions are read, and each block it holds is a scope of its own.
    fn stmt(&mut self, stmt: &Stmt) {
        for e in stmt_exprs(stmt) {
            self.expr(e);
        }
        let made = match &stmt.kind {
            StmtKind::Let { name, .. } | StmtKind::Var { name, .. } => Some((name, "variable")),
            StmtKind::Local { name, .. } => Some((name, "local")),
            StmtKind::Presence { name, .. } => Some((name, "presence")),
            StmtKind::Session(name) => Some((name, "session")),
            StmtKind::Own { name, .. } => Some((name, "own value")),
            StmtKind::Derived { name, .. } => Some((name, "derived value")),
            _ => None,
        };
        if let Some((name, what)) = made {
            self.make(name, &stmt.span, what, true, false);
        }
        // What the calls of `at once` give is read after it.
        if let StmtKind::AtOnce { body } = &stmt.kind {
            return self.stmts(body);
        }
        for block in inner_blocks(stmt) {
            self.inner(|inner| {
                // A `for` makes its row for its body.
                if let StmtKind::For { item, .. } | StmtKind::Each { item, .. } = &stmt.kind {
                    inner.make(item, &stmt.span, "loop variable", true, false);
                }
                inner.stmts(block);
            });
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Block(lines) => self.inner(|inner| inner.stmts(lines)),
            ExprKind::Lambda(it) => self.inner(|inner| {
                for param in &it.params {
                    inner.make(&param.name, &param.span, "function's variable", true, false);
                    inner.parts(param.shape.as_deref(), "function's variable");
                }
                inner.expr(&it.body);
            }),
            ExprKind::Is { a, pattern } => {
                self.expr(a);
                // What a pattern names lasts for the rest of the `and` or the block it guards, so it is checked
                // against what can be seen and is not kept: two tests in a row may name the same thing.
                pattern.named().for_each(|name| self.make(name, &e.span, "held value", false, false));
            }
            ExprKind::Name(name) if written_name(name) == NO_NAME => self.found.err(
                &e.span,
                "_ stands where a name is not wanted, and names nothing",
                Some("give what is read a name: |row| row.open".into()),
            ),
            _ => {
                for child in children(e) {
                    self.expr(child);
                }
            }
        }
    }

    // A `for` makes its row for its key and its children; each branch of an `if` is a scope of its own.
    fn ui(&mut self, nodes: &[Ui]) {
        for node in nodes {
            if let UiKind::For { head, .. } = &node.kind {
                // The row is made for the `for`'s key and its children; what it walks is read beside them, where no
                // name a program writes there can be the row's.
                self.inner(|row| {
                    row.make(&head.item, &node.span, "loop variable", true, false);
                    row.parts(head.shape.as_deref(), "loop variable");
                    for e in ui_exprs(node) {
                        row.expr(e);
                    }
                    for inner in inner_uis(node) {
                        row.ui(inner);
                    }
                });
                continue;
            }
            for e in ui_exprs(node) {
                self.expr(e);
            }
            if let UiKind::If { then, els, .. } = &node.kind {
                self.inner(|inner| inner.ui(then));
                self.inner(|inner| inner.ui(els));
            } else {
                for inner in inner_uis(node) {
                    self.ui(inner);
                }
            }
        }
    }
}
