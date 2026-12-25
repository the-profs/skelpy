//! The move of a program's screens and components, written with the nodes of Skelpy, to `.skyview` files
//! (docs/design/views.md), which `skelpy check --fix` makes. Each node becomes an element with a class of its own name,
//! `<div class="sky-column">`, and its look a style, and `skelpy.css` gives those classes what the nodes looked like,
//! so a program that is moved looks as it did and can then be styled as its authors want. The modules lose their
//! screens and components, export what the views read of them, and the program becomes a folder with a `sky.json`.
//! What a view cannot say as the nodes did is said in `notes`, by its place, and not left out in silence.

use skelpy_core::check::modules::{Unit, tags_alone};
use skelpy_core::check::names::declared_name;
use skelpy_core::check::walk::{children, shapes};
use skelpy_core::package::Tree;
use skelpy_core::package::read::read_units;
use skelpy_core::syntax::ast::{
    Action, Expr, ExprKind, Item, ItemKind, Look, OldInput, OldUi, OldUiKind, Param, Part, Pattern, SType, Shape,
    ShapeKind, Stmt, StmtKind,
};
use skelpy_core::syntax::show::{show_expr, show_param, show_said};
use skelpy_core::text::order;
use skelpy_core::text::own_name;
use skelpy_core::value::json::{Json, js_number};
use std::collections::{HashMap, HashSet};

/// The stylesheet that gives the classes of the old nodes what the nodes looked like.
pub const SKELPY_CSS: &str = "/* What the nodes of Skelpy looked like, for the views moved from them. A view's own CSS may replace any of it. */
body { font: 16px/1.4 system-ui, sans-serif; margin: 2rem; }
.sky-page, .sky-page * { box-sizing: border-box; }
.sky-page :is(p, button, input) { margin: 0; }
.sky-page :is(button, input) { font: inherit; }
.sky-page button { cursor: pointer; text-align: center; }
.sky-column, .sky-row, .sky-scroll { display: flex; flex-wrap: wrap; width: 100%; gap: var(--gap, 0px); }
.sky-column, .sky-form { flex-direction: column; align-items: stretch; }
.sky-form { display: flex; gap: var(--gap, 0px); }
.sky-row { align-items: center; }
.sky-scroll { overflow: auto; max-height: 70vh; touch-action: pan-y; }
.sky-contents { display: contents; }
.sky-table { border-collapse: separate; border-spacing: 0 8px; width: 100%; }
.sky-layer { position: fixed; inset: 10vh 10vw auto; margin: 0; background: var(--paper, #fff); border: 1px solid #ccc; padding: 1rem; }
.sky-field { display: flex; flex-direction: column; gap: 0.2rem; }
.sky-field input { width: 100%; }
.sky-label { font-size: 0.9em; color: #555; }
.sky-hint { color: #a33; font-size: 0.9em; }
.sky-invalid { display: none; }
[aria-invalid=\"true\"] + .sky-invalid { display: block; }
@media (max-width: 640px) {
  .sky-row { flex-direction: column; }
  .sky-table :is(tr, td) { display: block; }
}
";

/// The files to write, each by its path in the program's folder, in the order they are made, and what a view could not
/// say as the nodes did.
#[derive(Default)]
pub struct Moved {
    /// The files, each with its text.
    pub files: Vec<(String, String)>,
    /// What was not kept as it was.
    pub notes: Vec<String>,
}

impl Moved {
    fn set(&mut self, file: String, text: String) {
        match self.files.iter_mut().find(|(one, _)| *one == file) {
            Some(slot) => slot.1 = text,
            None => self.files.push((file, text)),
        }
    }
}

fn is_drawn(item: &Item) -> bool {
    matches!(item.kind, ItemKind::OldScreen(_) | ItemKind::OldComponent { .. })
}

fn drawn_name(item: &Item) -> &str {
    match &item.kind {
        ItemKind::OldScreen(screen) => &screen.name,
        ItemKind::OldComponent { name, .. } => name,
        _ => "",
    }
}

fn qualified(module: &str, name: &str) -> String {
    if module.is_empty() { name.to_string() } else { format!("{module}.{name}") }
}

// The name of the view a screen or a component becomes: its words, each with a capital letter.
fn view_name(name: &str) -> String {
    name.split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect()
}

/// The files of the program of `entry` with its screens and components moved to views; no files when the program has
/// no screen or component written with nodes, or has a mistake of syntax, which hides them until it is mended.
///
/// # Errors
///
/// A program that cannot be read, two views that would have one name, or a text that cannot be written in an
/// attribute.
#[allow(clippy::too_many_lines)]
pub fn move_to_views(tree: &dyn Tree, entry: &str, name: &str) -> Result<Moved, String> {
    let Some(source) = tree.read(entry)? else { return Err(format!("{entry} is not there")) };
    let (units, _) = read_units(&source, tree, entry, false);
    let mut moved = Moved::default();
    let units = match units {
        Ok(units) => units,
        Err(skelpy_core::package::Failure::Said(why)) => return Err(why),
        Err(skelpy_core::package::Failure::Mistake(_)) => return Ok(moved),
    };
    let drawn_units: Vec<&Unit> =
        units.iter().filter(|unit| !unit.view && !unit.internal && unit.items.iter().any(is_drawn)).collect();
    if drawn_units.is_empty() {
        return Ok(moved);
    }
    let entry_name = entry.strip_suffix(".sky").unwrap_or(entry).replace('/', ".");
    let mut components: HashMap<String, &Item> = HashMap::new();
    for unit in &units {
        for item in &unit.items {
            if let ItemKind::OldComponent { name, .. } = &item.kind {
                components.insert(qualified(&unit.path, name), item);
            }
        }
    }
    // A view is named by its file, as its tag is, with a capital letter: `price_tag` is the view PriceTag. Two that
    // would be one name are said before anything is written.
    let mut named: HashMap<String, String> = HashMap::new();
    for unit in &drawn_units {
        for item in unit.items.iter().filter(|item| is_drawn(item)) {
            let full = qualified(&unit.path, drawn_name(item));
            if let Some(before) = named.get(&view_name(drawn_name(item))) {
                return Err(format!(
                    "{before} and {full} would both be the view {}; rename one of them first",
                    view_name(drawn_name(item))
                ));
            }
            named.insert(view_name(drawn_name(item)), full);
        }
    }
    // The first screen of the entry is the one at `/`.
    let home = units
        .iter()
        .find(|unit| unit.path.is_empty())
        .and_then(|unit| unit.items.iter().find(|item| matches!(item.kind, ItemKind::OldScreen(_))));
    for unit in &drawn_units {
        let file =
            if unit.path.is_empty() { entry.to_string() } else { format!("{}.sky", unit.path.replace('.', "/")) };
        let text = if unit.path.is_empty() { source.clone() } else { tree.read(&file)?.unwrap_or_default() };
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let folder = if unit.path.is_empty() { String::new() } else { format!("{}/", unit.path.replace('.', "/")) };
        let module_name = if unit.path.is_empty() { entry_name.clone() } else { unit.path.clone() };
        let mut exported: HashSet<String> = HashSet::new();
        let mut cut: Vec<(usize, usize)> = Vec::new();
        for item in unit.items.iter().filter(|item| is_drawn(item)) {
            cut.push(item_lines(&lines, &unit.items, item));
            let mut writer = Writer::new(unit, &module_name, &components, &file, &units);
            let view = writer.view(item, home.is_some_and(|home| std::ptr::eq(home, item)))?;
            moved.notes.append(&mut writer.notes);
            exported.extend(writer.exported);
            moved.set(format!("{folder}{}.skyview", view_name(drawn_name(item))), view);
        }
        // The module without its screens and components and the imports only they used, and with what the views read of
        // it exported.
        for item in &unit.items {
            match left_import(item, &unit.items, &lines, &cut, &units) {
                Left::Stays => {}
                Left::Goes => cut.push(import_lines(&lines, item)),
                Left::Kept(text) => {
                    let range = import_lines(&lines, item);
                    cut.push((range.0 + 1, range.1));
                    lines[range.0] = text;
                }
            }
        }
        let mut kept: Vec<String> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if cut.iter().any(|(first, last)| index >= *first && index <= *last) {
                continue;
            }
            let export = unit.items.iter().any(|one| {
                one.span.line as usize == index + 1
                    && declared_name(&one.kind).is_some_and(|name| exported.contains(name))
                    && !one.exported
            });
            if export {
                let indent = line.len() - line.trim_start().len();
                kept.push(format!("{}export {}", &line[..indent], &line[indent..]));
            } else {
                kept.push(line.clone());
            }
        }
        let mut joined = kept.join("\n");
        while joined.contains("\n\n\n") {
            joined = joined.replace("\n\n\n", "\n\n");
        }
        moved.set(file, joined);
    }
    if tree.read("sky.json")?.is_none() {
        let manifest = Json::Object(vec![
            ("name".into(), Json::Text(name.into())),
            ("version".into(), Json::Text("0.1.0".into())),
            ("main".into(), Json::Text(entry.into())),
        ]);
        moved.set("sky.json".into(), format!("{}\n", manifest.pretty()));
    }
    moved.set("skelpy.css".into(), SKELPY_CSS.into());
    Ok(moved)
}

// What is left of an import once the screens and components are moved: it stays as it is, it goes, or it is written
// again with the names still used.
enum Left {
    Stays,
    Goes,
    Kept(String),
}

// An import of a module that only its screens and components used: it goes when nothing left in the file names what it
// brings, and is written again with only the names still used when some are. What is left is read as words, outside comments, so an import is never taken from code that names it. An enum
// imported by name is used by its tags too.
fn left_import(item: &Item, items: &[Item], lines: &[String], cut: &[(usize, usize)], units: &[Unit]) -> Left {
    let (word, from, names, alias) = match &item.kind {
        ItemKind::Import { module, names, as_, .. } if !item.exported => ("import", module, names, as_),
        ItemKind::Use { package, names, as_ } => ("use", package, names, as_),
        _ => return Left::Stays,
    };
    if names.as_ref().is_some_and(Vec::is_empty) {
        return Left::Stays;
    }
    let own = import_lines(lines, item);
    let imports: Vec<(usize, usize)> = items
        .iter()
        .filter(|one| matches!(one.kind, ItemKind::Import { .. } | ItemKind::Use { .. }))
        .map(|one| import_lines(lines, one))
        .collect();
    let mut words: HashSet<String> = HashSet::new();
    for (index, line) in lines.iter().enumerate() {
        if imports.iter().chain(cut).any(|(first, last)| index >= *first && index <= *last) {
            continue;
        }
        let code = line.find("//").map_or(line.as_str(), |at| &line[..at]);
        let mut current = String::new();
        for c in code.chars().chain([' ']) {
            if c.is_ascii_alphanumeric() || c == '_' {
                if current.is_empty() && c.is_ascii_digit() {
                    continue;
                }
                current.push(c);
            } else if !current.is_empty() {
                words.insert(std::mem::take(&mut current));
            }
        }
    }
    let Some(names) = names else {
        let short = alias.clone().unwrap_or_else(|| own_name(from).to_string());
        return if words.contains(&short) { Left::Stays } else { Left::Goes };
    };
    let tags = units.iter().find(|unit| unit.path == *from).map(|unit| tags_alone(&unit.items)).unwrap_or_default();
    let used: Vec<_> = names
        .iter()
        .filter(|wanted| {
            words.contains(&wanted.as_) || tags.iter().any(|(tag, of)| **of == wanted.name && words.contains(*tag))
        })
        .collect();
    if used.len() == names.len() {
        return Left::Stays;
    }
    if used.is_empty() {
        return Left::Goes;
    }
    let indent: String = lines[own.0].chars().take_while(|c| c.is_whitespace()).collect();
    let listed: Vec<String> =
        used.iter()
            .map(|wanted| {
                if wanted.as_ == wanted.name {
                    wanted.name.clone()
                } else {
                    format!("{} as {}", wanted.name, wanted.as_)
                }
            })
            .collect();
    Left::Kept(format!("{indent}{word} {from} {{ {} }}", listed.join(", ")))
}

// The lines an import is written on: one, or until the brace that closes its names.
fn import_lines(lines: &[String], item: &Item) -> (usize, usize) {
    let first = item.span.line as usize - 1;
    let mut last = first;
    if lines[first].contains('{') {
        while last < lines.len() - 1 && !lines[last].contains('}') {
            last += 1;
        }
    }
    (first, last)
}

// The lines a declaration is written on, with the comments just above it, as `move` reads them.
fn item_lines(lines: &[String], items: &[Item], item: &Item) -> (usize, usize) {
    let start = item.span.line as usize - 1;
    let later = items.iter().map(|other| other.span.line as usize - 1).filter(|line| *line > start).min();
    let mut last = later.unwrap_or(lines.len()) - 1;
    while last > start && lines[last].trim().is_empty() {
        last -= 1;
    }
    while last > start && lines[last].trim().starts_with("//") {
        last -= 1;
    }
    let mut first = start;
    while first > 0 && lines[first - 1].trim().starts_with("//") {
        first -= 1;
    }
    (first, last)
}

// The flow whose rows a scroll holds: the first `for` over a flow inside it, through a table or a column.
fn window_of(ui: &[OldUi]) -> Option<String> {
    for node in ui {
        let inner = match &node.kind {
            OldUiKind::For { head, .. } => {
                if !head.flow.is_empty() {
                    return Some(head.flow.clone());
                }
                continue;
            }
            OldUiKind::If { then, els, .. } => window_of(&then.iter().chain(els).cloned().collect::<Vec<_>>()),
            OldUiKind::Line { children, .. } | OldUiKind::Block { children, .. } => window_of(children),
            _ => None,
        };
        if inner.is_some() {
            return inner;
        }
    }
    None
}

// The inputs of a screen, wherever they are in it.
fn inputs_of(ui: &[OldUi]) -> Vec<&OldInput> {
    ui.iter()
        .flat_map(|node| match &node.kind {
            OldUiKind::Input(input) => vec![input.as_ref()],
            OldUiKind::If { then, els, .. } => inputs_of(then).into_iter().chain(inputs_of(els)).collect(),
            OldUiKind::Line { children, .. } | OldUiKind::Block { children, .. } | OldUiKind::For { children, .. } => {
                inputs_of(children)
            }
            _ => Vec::new(),
        })
        .collect()
}

// The first button of a form that calls, which is its submit: not inside a component or another form.
fn first_call(nodes: &[OldUi]) -> Option<&OldUi> {
    for node in nodes {
        if let OldUiKind::Button { action: Action::Call { .. }, .. } = &node.kind {
            return Some(node);
        }
        let inner: Vec<&OldUi> = match &node.kind {
            OldUiKind::Component { .. } => continue,
            OldUiKind::Block { word, .. } if word == "form" => continue,
            OldUiKind::Line { children, .. } | OldUiKind::Block { children, .. } | OldUiKind::For { children, .. } => {
                children.iter().collect()
            }
            OldUiKind::If { then, els, .. } => then.iter().chain(els).collect(),
            _ => Vec::new(),
        };
        for child in inner {
            if let Some(found) = first_call(std::slice::from_ref(child)) {
                return Some(found);
            }
        }
    }
    None
}

// Whether a node is written as one element, which a component's root may be.
fn single(node: &OldUi) -> bool {
    !matches!(
        node.kind,
        OldUiKind::If { .. } | OldUiKind::For { .. } | OldUiKind::Component { .. } | OldUiKind::Input(_)
    )
}

// A text of the page: a character HTML reads as markup, and a brace a view reads as a hole, by its name.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '{' => out.push_str("&lbrace;"),
            '}' => out.push_str("&rbrace;"),
            other => out.push(other),
        }
    }
    out
}

// An expression as an attribute's value, with its quotes: between double quotes, or single ones when it holds a text,
// which Skelpy writes between double quotes.
fn q(code: &str) -> Result<String, String> {
    if !code.contains('"') {
        return Ok(format!("\"{code}\""));
    }
    if !code.contains('\'') {
        return Ok(format!("'{code}'"));
    }
    Err(format!("{code} holds both kinds of quotes, and is not written in an attribute"))
}

// One screen or component written as a view: its setup, with the imports of what it reads, and its template.
struct Writer<'a> {
    unit: &'a Unit,
    module_name: &'a str,
    components: &'a HashMap<String, &'a Item>,
    file: &'a str,
    units: &'a [Unit],
    // The names of the module that the view reads, which the module exports, and the imports it needs.
    exported: HashSet<String>,
    imports: Vec<(String, Option<Vec<String>>)>,
    views: Vec<String>,
    own: HashSet<String>,
    events: HashMap<String, String>,
    // The local whose `if` shows what is being written, which a layer's Escape sets to false.
    shown_by: Option<String>,
    uses_lines: Vec<String>,
    used_names: Vec<(String, Vec<String>)>,
    // The buttons that are their form's submit, found while the form is written.
    submitting: HashSet<usize>,
    notes: Vec<String>,
}

impl<'a> Writer<'a> {
    fn new(
        unit: &'a Unit,
        module_name: &'a str,
        components: &'a HashMap<String, &'a Item>,
        file: &'a str,
        units: &'a [Unit],
    ) -> Writer<'a> {
        let own = unit
            .items
            .iter()
            .filter(|item| !is_drawn(item))
            .filter_map(|item| declared_name(&item.kind).map(str::to_string))
            .collect();
        Writer {
            unit,
            module_name,
            components,
            file,
            units,
            exported: HashSet::new(),
            imports: Vec::new(),
            views: Vec::new(),
            own,
            events: HashMap::new(),
            shown_by: None,
            uses_lines: Vec::new(),
            used_names: Vec::new(),
            submitting: HashSet::new(),
            notes: Vec::new(),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn view(&mut self, item: &Item, home: bool) -> Result<String, String> {
        let (ui, params) = match &item.kind {
            ItemKind::OldScreen(screen) => (&screen.ui, &screen.params),
            ItemKind::OldComponent { ui, params, .. } => (ui, params),
            _ => unreachable!(),
        };
        let screen = match &item.kind {
            ItemKind::OldScreen(screen) => Some(screen),
            _ => None,
        };
        // An action a component is given is an event of its tag, `@more`, whose prop is `on_more`: known before its body
        // calls it.
        if screen.is_none() {
            for param in params {
                if param.ty.name == "Action" && !param.name.starts_with("on_") {
                    self.events.insert(param.name.clone(), format!("on_{}", param.name));
                }
            }
        }
        let mut body = Vec::new();
        for node in ui {
            body.push(self.node(node, "    ", false)?);
        }
        let body = body.join("\n");
        let root = if screen.is_some() {
            format!("  <main class=\"sky-page\">\n{body}\n  </main>")
        } else if ui.len() == 1 && single(&ui[0]) {
            body.split('\n').map(|line| line.strip_prefix("  ").unwrap_or(line)).collect::<Vec<_>>().join("\n")
        } else {
            format!("  <div class=\"sky-contents\">\n{body}\n  </div>")
        };
        let mut head: Vec<String> = Vec::new();
        if let Some(screen) = screen {
            if !params.is_empty() {
                head.push(format!("  params({})", params.iter().map(show_param).collect::<Vec<_>>().join(", ")));
            }
            if let Some(allow) = &screen.allow {
                head.push(format!("  allow {}", self.expr(allow)));
            }
            for stmt in screen.locals.iter().chain(&screen.presence) {
                head.push(format!("  {}", self.stmt(stmt)));
            }
            // An input held a local of its own name, which a view says.
            let mut declared: HashSet<String> = params.iter().map(|param| param.name.clone()).collect();
            for stmt in screen.locals.iter().chain(&screen.presence) {
                if let StmtKind::Local { name, .. } | StmtKind::Presence { name, .. } = &stmt.kind {
                    declared.insert(name.clone());
                }
            }
            for input in inputs_of(ui) {
                if declared.insert(input.name.clone()) {
                    head.push(format!("  local {} = {}", input.name, if input.int { "0" } else { "\"\"" }));
                }
            }
            // A screen whose name changes, as one of a module does, keeps the windows open on it by the name the log knew.
            let before = qualified(&self.unit.path, &screen.name);
            let mut was: Vec<String> = screen.was.iter().flatten().map(|one| one.name.clone()).collect();
            if view_name(&screen.name) != before {
                was.push(before);
            }
            if !was.is_empty() {
                head.push(format!("  was {}", was.join(", ")));
            }
            for param in params {
                self.ty(&param.ty);
            }
        } else {
            if !params.is_empty() {
                let shown: Vec<String> = params
                    .iter()
                    .map(|param| {
                        let renamed = Param {
                            name: self.events.get(&param.name).cloned().unwrap_or_else(|| param.name.clone()),
                            ..param.clone()
                        };
                        show_param(&renamed)
                    })
                    .collect();
                head.push(format!("  props({})", shown.join(", ")));
            }
            for param in params {
                self.ty(&param.ty);
            }
        }
        let mut setup: Vec<String> = Vec::new();
        for (module, names) in &self.imports {
            match names {
                Some(names) => {
                    let mut sorted = names.clone();
                    sorted.sort_by(|a, b| order(a, b));
                    setup.push(format!("  import {module} {{ {} }}", sorted.join(", ")));
                }
                None => setup.push(format!("  import {module}")),
            }
        }
        for line in &self.uses_lines {
            setup.push(format!("  {line}"));
        }
        for (package, names) in &self.used_names {
            let mut sorted = names.clone();
            sorted.sort_by(|a, b| order(a, b));
            setup.push(format!("  use {package} {{ {} }}", sorted.join(", ")));
        }
        let mut views = self.views.clone();
        views.sort_by(|a, b| order(a, b));
        for view in views {
            setup.push(format!("  import {view}"));
        }
        setup.push("  style \"skelpy.css\"".into());
        setup.extend(head);
        let open = if screen.is_some() {
            format!("<skelpy setup screen{}>", if home { " home" } else { "" })
        } else {
            "<skelpy setup>".into()
        };
        Ok(format!("{open}\n{}\n</skelpy>\n\n<template>\n{root}\n</template>\n", setup.join("\n")))
    }

    fn note(&mut self, line: u32, what: &str) {
        self.notes.push(format!("{}:{line}: {what}", self.file));
    }

    fn stmt(&mut self, stmt: &Stmt) -> String {
        match &stmt.kind {
            StmtKind::Local { name, ty, expr } => {
                format!("local {name}{} = {}", show_said(ty.as_ref()), self.expr(expr))
            }
            StmtKind::Presence { name, ty, expr, across } => {
                let across = if *across { " across" } else { "" };
                format!("presence {name}{} = {}{across}", show_said(ty.as_ref()), self.expr(expr))
            }
            _ => String::new(),
        }
    }

    // An expression as the view writes it, with what it names of its module imported.
    fn expr(&mut self, e: &Expr) -> String {
        self.names(e);
        show_expr(e)
    }

    fn names(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Name(name)
            | ExprKind::Call { name, .. }
            | ExprKind::Preview { name, .. }
            | ExprKind::Record { name, .. }
            | ExprKind::Pending(name)
            | ExprKind::Refusal(name)
            | ExprKind::Tag { name, .. }
            | ExprKind::Is { pattern: Pattern::Tag(name, _), .. } => self.uses(name),
            _ => {}
        }
        for shape in shapes(e) {
            self.shape(shape);
        }
        for child in children(e) {
            self.names(child);
        }
    }

    fn shape(&mut self, shape: &Shape) {
        if let ShapeKind::Tag(name, _) | ShapeKind::Record(name, _) = &shape.kind {
            self.uses(name);
        }
        shape.parts().into_iter().for_each(|part| self.shape(part));
    }

    fn ty(&mut self, ty: &SType) {
        self.uses(&ty.name);
        for arg in &ty.args {
            self.ty(arg);
        }
    }

    // A name the view reads: one of its module's, imported by name and exported; a member of a module the module
    // imports, by that import; or anything else, the language's own or bound in the view.
    fn uses(&mut self, name: &str) {
        let dot = name.find('.');
        if dot.is_none() {
            if self.own.contains(name) {
                self.exported.insert(name.to_string());
                let module = self.module_name.to_string();
                self.import_name(&module, name);
                return;
            }
            for item in &self.unit.items {
                let (module, names, from_use) = match &item.kind {
                    ItemKind::Import { module, names: Some(names), .. } => (module, names, false),
                    ItemKind::Use { package, names: Some(names), .. } => (package, names, true),
                    _ => continue,
                };
                let Some(found) = names.iter().find(|one| one.as_ == name) else { continue };
                let written = if found.name == found.as_ {
                    found.name.clone()
                } else {
                    format!("{} as {}", found.name, found.as_)
                };
                if from_use {
                    match self.used_names.iter_mut().find(|(one, _)| one == module) {
                        Some((_, names)) => {
                            if !names.contains(&written) {
                                names.push(written);
                            }
                        }
                        None => self.used_names.push((module.clone(), vec![written])),
                    }
                } else {
                    self.import_name(&module.clone(), &written);
                }
            }
        }
        // A module or a package by its name: `orders.place(2)`, or `orders` read as the receiver of a method.
        let alias = dot.map_or(name, |dot| &name[..dot]);
        for item in &self.unit.items {
            match &item.kind {
                // A package used by its name, `shop.base()`, is used by the view as the module used it.
                ItemKind::Use { package, names: None, as_ }
                    if as_.as_deref().unwrap_or_else(|| own_name(package)) == alias =>
                {
                    let line =
                        format!("use {package}{}", as_.as_ref().map(|as_| format!(" as {as_}")).unwrap_or_default());
                    if !self.uses_lines.contains(&line) {
                        self.uses_lines.push(line);
                    }
                }
                ItemKind::Import { module, names: None, as_, .. }
                    if as_.as_deref().unwrap_or_else(|| own_name(module)) == alias =>
                {
                    let last = own_name(module);
                    let key = match as_ {
                        Some(as_) if as_ != last => format!("{module} as {as_}"),
                        _ => module.clone(),
                    };
                    if !self.imports.iter().any(|(one, _)| *one == key) {
                        self.imports.push((key, None));
                    }
                }
                _ => {}
            }
        }
    }

    // Whether the pure a check names takes a parameter, found as the module finds it: its own, imported by name, or
    // through its module.
    fn takes_text(&self, name: &str) -> bool {
        let mut module = self.unit.path.clone();
        let mut member = name.to_string();
        if let Some(dot) = name.rfind('.') {
            let alias = &name[..dot];
            member = name[dot + 1..].to_string();
            module = self
                .unit
                .items
                .iter()
                .find_map(|item| match &item.kind {
                    ItemKind::Import { module, names: None, as_, .. }
                        if as_.as_deref().unwrap_or_else(|| own_name(module)) == alias =>
                    {
                        Some(module.clone())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| alias.to_string());
        } else if !self.own.contains(name) {
            for item in &self.unit.items {
                if let ItemKind::Import { module: from, names: Some(names), .. } = &item.kind
                    && let Some(found) = names.iter().find(|one| one.as_ == name)
                {
                    module.clone_from(from);
                    member.clone_from(&found.name);
                }
            }
        }
        let pure = self.units.iter().find(|unit| unit.path == module).and_then(|unit| {
            unit.items.iter().find_map(|item| match &item.kind {
                ItemKind::Pure(pure) if pure.name == member => Some(pure),
                _ => None,
            })
        });
        pure.is_none_or(|pure| !pure.params.is_empty())
    }

    fn import_name(&mut self, module: &str, name: &str) {
        match self.imports.iter_mut().find(|(one, _)| one == module) {
            Some((_, None)) => {}
            Some((_, Some(names))) => {
                if !names.iter().any(|one| one == name) {
                    names.push(name.to_string());
                }
            }
            None => self.imports.push((module.to_string(), Some(vec![name.to_string()]))),
        }
    }

    fn action(&mut self, action: &Action) -> String {
        match action {
            Action::Call { name, args, .. } => {
                if args.is_empty()
                    && let Some(event) = self.events.get(name)
                {
                    return event.clone();
                }
                self.uses(name);
                let shown: Vec<String> = args.iter().map(|arg| self.expr(arg)).collect();
                format!("{name}({})", shown.join(", "))
            }
            Action::Assign { name, expr, .. } => format!("{name} = {}", self.expr(expr)),
            Action::Go { name, args, .. } => {
                let target = self.screen_tag(name);
                if args.is_empty() {
                    format!("go {target}")
                } else {
                    let shown: Vec<String> = args.iter().map(|arg| self.expr(arg)).collect();
                    format!("go {target}({})", shown.join(", "))
                }
            }
            Action::Back(_) => "back".into(),
        }
    }

    // A screen or a component named from this module: of the same module, a view of the same folder; of another, a view
    // imported by its file.
    fn screen_tag(&mut self, name: &str) -> String {
        let Some(dot) = name.rfind('.') else { return view_name(name) };
        let alias = &name[..dot];
        let member = view_name(&name[dot + 1..]);
        let module = self
            .unit
            .items
            .iter()
            .find_map(|item| match &item.kind {
                ItemKind::Import { module, names: None, as_, .. }
                    if as_.as_deref().unwrap_or_else(|| own_name(module)) == alias =>
                {
                    Some(module.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| alias.to_string());
        let view = format!("{module}.{member}");
        if !self.views.contains(&view) {
            self.views.push(view);
        }
        member
    }

    fn look(look: Option<&Look>, extra: &[String]) -> String {
        let mut style: Vec<String> = extra.to_vec();
        if let Some(look) = look {
            if let Some(ink) = &look.ink {
                style.push(format!("color: {ink}"));
            }
            if let Some(paper) = &look.paper {
                style.push(format!("background: {paper}"));
                style.push("border: 0".into());
            }
            for (value, property) in [
                (look.pad, "padding"),
                (look.radius, "border-radius"),
                (look.size, "font-size"),
                (look.cap, "max-width"),
            ] {
                if let Some(value) = value {
                    style.push(format!("{property}: {value}px"));
                }
            }
            if let Some(grow) = look.grow {
                style.push(format!("flex-grow: {grow}"));
            }
        }
        let face =
            look.and_then(|look| look.face.as_ref()).map(|face| format!(" data-face=\"{face}\"")).unwrap_or_default();
        let styled = if style.is_empty() { String::new() } else { format!(" style=\"{}\"", style.join("; ")) };
        format!("{styled}{face}")
    }

    fn inner(&mut self, nodes: &[OldUi], pad: &str, in_table: bool) -> Result<String, String> {
        let mut out = Vec::new();
        for child in nodes {
            out.push(self.node(child, &format!("{pad}  "), in_table)?);
        }
        Ok(out.join("\n"))
    }

    #[allow(clippy::too_many_lines)]
    fn node(&mut self, node: &OldUi, pad: &str, in_table: bool) -> Result<String, String> {
        let look = node.look.as_ref();
        Ok(match &node.kind {
            OldUiKind::Line { word, gap, children } => {
                let gap = if *gap > 0 { vec![format!("--gap: {gap}px")] } else { Vec::new() };
                if word == "row" && in_table {
                    format!("{pad}<tr{}>\n{}\n{pad}</tr>", Self::look(look, &[]), self.inner(children, pad, true)?)
                } else {
                    format!(
                        "{pad}<div class=\"sky-{word}\"{}>\n{}\n{pad}</div>",
                        Self::look(look, &gap),
                        self.inner(children, pad, false)?
                    )
                }
            }
            OldUiKind::Block { word, children } => match word.as_str() {
                "scroll" => {
                    let flow = window_of(children).map(|flow| format!(" s-scroll=\"{flow}\"")).unwrap_or_default();
                    format!(
                        "{pad}<div class=\"sky-scroll\"{flow}{}>\n{}\n{pad}</div>",
                        Self::look(look, &[]),
                        self.inner(children, pad, in_table)?
                    )
                }
                "table" => format!(
                    "{pad}<table class=\"sky-table\"{}>\n{}\n{pad}</table>",
                    Self::look(look, &[]),
                    self.inner(children, pad, true)?
                ),
                "cell" if in_table => {
                    format!("{pad}<td{}>\n{}\n{pad}</td>", Self::look(look, &[]), self.inner(children, pad, false)?)
                }
                "cell" => {
                    format!("{pad}<div{}>\n{}\n{pad}</div>", Self::look(look, &[]), self.inner(children, pad, false)?)
                }
                "layer" => {
                    // A layer is a dialog: shown over the page with the focus, and Escape closes it, as it did, by the
                    // local that shows it, or by going back.
                    let close =
                        self.shown_by.as_ref().map_or_else(|| "back".to_string(), |local| format!("{local} = false"));
                    format!(
                        "{pad}<dialog class=\"sky-layer\" aria-modal=\"true\" @cancel=\"{close}\"{}>\n{}\n{pad}</dialog>",
                        Self::look(look, &[]),
                        self.inner(children, pad, in_table)?
                    )
                }
                _ => {
                    // Enter in an input of the form presses its first button that calls, which is the form's submit.
                    let submit = match first_call(children) {
                        Some(first) => {
                            let OldUiKind::Button { action, .. } = &first.kind else { unreachable!() };
                            self.submitting.insert(std::ptr::from_ref(first) as usize);
                            let action = self.action(action);
                            format!(" @submit={}", q(&action)?)
                        }
                        None => String::new(),
                    };
                    format!(
                        "{pad}<form class=\"sky-form\" role=\"form\" s-form{submit}{}>\n{}\n{pad}</form>",
                        Self::look(look, &[]),
                        self.inner(children, pad, in_table)?
                    )
                }
            },
            OldUiKind::Text(parts) => format!("{pad}<p{}>{}</p>", Self::look(look, &[]), self.parts(parts)),
            OldUiKind::Button { parts, action, .. } => {
                let label = self.parts(parts);
                if self.submitting.contains(&(std::ptr::from_ref(node) as usize)) {
                    format!("{pad}<button type=\"submit\"{}>{label}</button>", Self::look(look, &[]))
                } else {
                    let action = self.action(action);
                    format!(
                        "{pad}<button type=\"button\" @click={}{}>{label}</button>",
                        q(&action)?,
                        Self::look(look, &[])
                    )
                }
            }
            OldUiKind::If { cond, then, els } => {
                let shown = self.expr(cond);
                let outer = self.shown_by.take();
                self.shown_by = match &cond.kind {
                    ExprKind::Name(n) => Some(n.clone()),
                    _ => None,
                };
                let first = format!(
                    "{pad}<div class=\"sky-contents\" s-if={}>\n{}\n{pad}</div>",
                    q(&shown)?,
                    self.inner(then, pad, in_table)?
                );
                self.shown_by = outer;
                if els.is_empty() {
                    first
                } else {
                    format!(
                        "{first}\n{pad}<div class=\"sky-contents\" s-else>\n{}\n{pad}</div>",
                        self.inner(els, pad, in_table)?
                    )
                }
            }
            OldUiKind::For { head, children } => {
                let source = match &head.source {
                    Some(source) if head.flow.is_empty() => self.expr(source),
                    _ => {
                        let args: Vec<String> = head.args.iter().map(|arg| self.expr(arg)).collect();
                        if args.is_empty() { head.flow.clone() } else { format!("{}({})", head.flow, args.join(", ")) }
                    }
                };
                if !head.flow.is_empty() {
                    self.uses(&head.flow);
                }
                let key = head.key.as_ref().map(|key| format!(" key {}", self.expr(key))).unwrap_or_default();
                let line = format!("{} in {source}{key}", head.item);
                if in_table {
                    format!("{pad}<tbody s-for={}>\n{}\n{pad}</tbody>", q(&line)?, self.inner(children, pad, true)?)
                } else {
                    format!(
                        "{pad}<div class=\"sky-contents\" s-for={}>\n{}\n{pad}</div>",
                        q(&line)?,
                        self.inner(children, pad, in_table)?
                    )
                }
            }
            OldUiKind::Component { name, args } => {
                let tag = self.screen_tag(name);
                let full = if name.contains('.') { name.clone() } else { qualified(&self.unit.path, name) };
                let params: Vec<String> = match self.components.get(&full).map(|item| &item.kind) {
                    Some(ItemKind::OldComponent { params, .. }) => {
                        params.iter().map(|param| param.name.clone()).collect()
                    }
                    _ => Vec::new(),
                };
                let mut attrs: Vec<String> = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    let named = if arg.name.is_empty() {
                        params.get(index).cloned().unwrap_or_else(|| format!("arg{index}"))
                    } else {
                        arg.name.clone()
                    };
                    if let Some(action) = &arg.action {
                        let action = self.action(action);
                        attrs.push(format!(" @{}={}", named.strip_prefix("on_").unwrap_or(&named), q(&action)?));
                    } else if let Some(expr) = &arg.expr {
                        let shown = self.expr(expr);
                        attrs.push(format!(" :{named}={}", q(&shown)?));
                    }
                }
                format!("{pad}<{tag}{}{} />", attrs.concat(), Self::look(look, &[]))
            }
            OldUiKind::Input(input) => self.input(input, node, pad)?,
        })
    }

    fn input(&mut self, input: &OldInput, node: &OldUi, pad: &str) -> Result<String, String> {
        let name = &input.name;
        // The call is sent with Enter, or as it is typed after the pause of `live`; with a check, only when what is
        // typed passes it.
        let live =
            if input.live_ms > 0.0 { format!(" s-live=\"{}.ms\"", js_number(input.live_ms)) } else { String::new() };
        // A check takes the text that was typed, or nothing.
        let checked = input
            .check
            .as_ref()
            .map(|check| format!("{check}({})", if self.takes_text(check) { name.as_str() } else { "" }));
        let guard = checked.as_ref().map(|checked| format!(" when {checked}")).unwrap_or_default();
        let call = match &input.call {
            Some(call) => {
                let action = self.action(&Action::Call {
                    name: call.name.clone(),
                    args: call.args.clone(),
                    span: node.span.clone(),
                });
                format!(" @{}={}", if input.live_ms > 0.0 { "input" } else { "enter" }, q(&format!("{action}{guard}"))?)
            }
            None => String::new(),
        };
        if let Some(els) = &input.els {
            self.note(
                node.span.line,
                &format!(
                    "the input {name} called {} when what is typed stops passing its check, which a view does not do",
                    els.name
                ),
            );
        }
        let holder =
            input.placeholder.as_ref().map(|text| format!(" placeholder=\"{}\"", escape(text))).unwrap_or_default();
        let named = if input.label.is_some() { String::new() } else { format!(" aria-label=\"{}\"", escape(name)) };
        // What is typed and refused by its check is said under the input, tied to it, and marks it.
        let refused = checked.as_ref().map(|checked| format!("{name} != \"\" and not {checked}"));
        let marked = match &refused {
            Some(refused) => format!(" :aria-invalid={} aria-describedby=\"hint-{name}\"", q(refused)?),
            None => String::new(),
        };
        let numeric = if input.int { " inputmode=\"numeric\"" } else { "" };
        let field = format!(
            "<input s-model=\"{name}\"{holder}{named}{marked}{live}{call}{numeric}{} />",
            Self::look(node.look.as_ref(), &[])
        );
        let hint = match &refused {
            Some(refused) => format!(
                "\n{pad}  <p class=\"sky-hint\" id=\"hint-{name}\" s-if={}>{}</p>",
                q(refused)?,
                escape(input.hint.as_deref().unwrap_or(""))
            ),
            // An input of an Int that does not hold one is marked by the window, and its stylesheet shows the hint.
            None if input.int => format!(
                "\n{pad}  <p class=\"sky-hint sky-invalid\">{}</p>",
                escape(input.hint.as_deref().unwrap_or("a whole number"))
            ),
            None => String::new(),
        };
        if let Some(check) = &input.check {
            self.uses(check);
        }
        // An input that calls is emptied when its call commits, as a form's inputs are.
        let label = input
            .label
            .as_ref()
            .map(|label| format!("<span class=\"sky-label\">{}</span>", escape(label)))
            .unwrap_or_default();
        let form = if input.call.is_some() { " s-form" } else { "" };
        Ok(format!("{pad}<label class=\"sky-field\"{form}>{label}\n{pad}  {field}{hint}\n{pad}</label>"))
    }

    fn parts(&mut self, parts: &[Part]) -> String {
        parts
            .iter()
            .map(|part| match part {
                Part::Lit(s) => escape(s),
                Part::Expr(e) => format!("{{{}}}", self.expr(e)),
            })
            .collect()
    }
}
