//! The files of a program, linked into one program. Each file is a module: its declarations are private unless it
//! exports them, and another file reaches them through an import. Every name of every file is resolved here, once,
//! to the name of its declaration in the whole program: the module's path, a dot, and its name (`orders.place`), or the
//! name alone for the program's entry file. The passes after this one see only those names (docs/design/modules.md).

use super::fresh::{Declared, declare_again};
use super::interfaces::{Seen, asked_name};
use super::names::{article, check_names, declared_name};
use super::steps::settle_steps;
use super::types::{Ask, is_kind};
use super::walk::{
    children_mut, each_stmt_mut, inner_blocks_mut, inner_uis_mut, line_shapes_mut, names_of, shapes_mut,
    stmt_exprs_mut, ui_actions_mut, ui_exprs_mut,
};
use crate::errors::suggest::slip;
use crate::errors::{CompileError, Replace, Span, Unused};
use crate::ordered::Ordered;
use crate::syntax::ast::{
    self, Action, Alias, As, Base, Expr, ExprKind, FUNCTION, Item, ItemKind, KindParam, Lambda, Param, Pattern, SELF,
    SType, Stmt, StmtKind, TAKEN, TUPLE, TextsRead, Ui, UiKind,
};
use crate::syntax::parser::{item_kind, parse};
use crate::text::{own_name, starts_upper};
use crate::value::json::{JSON, JSON_ENUM, is_json};
use std::collections::{BTreeSet, HashMap, HashSet};

/// A file of the program. `path` is its module name, `orders` or `billing.invoices`, and `""` for the entry; `file` is
/// where it is read from, for what is said about it; `internal` is a module of a package that only the package's own
/// files import; `view` is a `.skyview` file, whose screen or component is one name of the whole program; `pkg` is the
/// package it is of, none for a file of the program.
#[derive(Clone, Debug, Default)]
pub struct Unit {
    /// Its module name.
    pub path: String,
    /// Its items.
    pub items: Vec<Item>,
    /// Where it is read from, when it is not its module's path.
    pub file: Option<String>,
    /// Whether only its package's own files import it.
    pub internal: bool,
    /// Whether it is a view.
    pub view: bool,
    /// The package it is of.
    pub pkg: Option<String>,
}

// What a name of a file stands for: a declaration of some module. A tag says the enum it is of, and the enums of the
// file that have one of its name when more do; a record the kinds it takes, which a migration of it names; and an
// interface the pures it asks for.
#[derive(Clone, Debug)]
struct Decl {
    module: String,
    name: String,
    kind: String,
    exported: bool,
    tag: bool,
    of: Option<String>,
    among: Vec<String>,
    kinds: Vec<KindParam>,
    pures: Vec<String>,
    span: Option<Span>,
}

/// Whether a declaration does something in a program that no file names it in: state that the log keeps, an effect that
/// the operator may call, what the clock or a request from outside runs, a condition that every commit keeps, and how a
/// kind has an interface.
#[must_use]
pub const fn works_unnamed(kind: &ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Shared(_)
            | ItemKind::Effect(_)
            | ItemKind::Every(_)
            | ItemKind::Gate(_)
            | ItemKind::Invariant(_)
            | ItemKind::Implement(_)
    )
}

const STORED_FREE: &[&str] =
    &["test", "bench", "migrate", "every", "use", "import", "invariant", "sheet", "texts", "tenant"];

// The declarations whose kind is the word that starts them.
const EXPORT_WORDS: &[&str] =
    &["effect", "pure", "record", "enum", "interface", "shared", "view", "message", "flow", "purpose", "component"];

/// A name of the whole program: the module's path, a dot, and the name, or the name alone for the entry.
#[must_use]
pub fn canonical(module: &str, name: &str) -> String {
    if module.is_empty() { name.to_string() } else { format!("{module}.{name}") }
}

// A purpose's key among a file's names, apart from the names of values.
fn for_key(name: &str) -> String {
    format!("for {name}")
}

fn full(decl: &Decl) -> String {
    canonical(&decl.module, &decl.name)
}

fn folder(path: &str) -> &str {
    path.rfind('.').map_or("", |at| &path[..at])
}

/// The tags that a file names by themselves, each with its enum: `If`, where nothing else of the file is named so. A
/// tag that shares its name with one of another enum, or with a declaration, is named by its enum, `Token.If`.
#[must_use]
pub fn tags_alone(items: &[Item]) -> HashMap<&str, &str> {
    let enums = || items.iter().filter_map(|item| if let ItemKind::Enum(one) = &item.kind { Some(one) } else { None });
    let mut times: HashMap<&str, usize> = HashMap::new();
    let declared = items.iter().filter(|item| !STORED_FREE.contains(&item_kind(&item.kind)));
    for name in enums().flat_map(ast::Enum::names).chain(declared.filter_map(|item| declared_name(&item.kind))) {
        *times.entry(name).or_default() += 1;
    }
    enums().flat_map(|one| one.names().map(|tag| (tag, one.name.as_str()))).filter(|(tag, _)| times[tag] == 1).collect()
}

// A tag as a name of its enum: `Token.If`.
fn tag_key(of: &str, tag: &str) -> String {
    format!("{of}.{tag}")
}

// The declarations a file makes, by the name it gives them. An enum's tags are values of the whole program, each a name
// of its enum. One that is not a name of the file by itself is told apart by its enum while the program is checked, and
// is by its own name in the program that runs (`plain_tags`).
fn declared(unit: &Unit) -> Ordered<Decl> {
    let alone = tags_alone(&unit.items);
    let mut own: Ordered<Decl> = Ordered::default();
    let mut shared: Vec<(String, Decl)> = Vec::new();
    let mut set = |key: String, decl: Decl| own.insert(key, decl);
    for item in &unit.items {
        let kind = item_kind(&item.kind);
        let Some(name) = declared_name(&item.kind) else { continue };
        if STORED_FREE.contains(&kind) {
            continue;
        }
        // The screen or the component of a view is named as the program's entry names its own.
        let module = if unit.view && matches!(item.kind, ItemKind::Screen(_) | ItemKind::Component(_)) {
            unit.pkg.clone().unwrap_or_default()
        } else {
            unit.path.clone()
        };
        let key = if kind == "purpose" { for_key(name) } else { name.to_string() };
        let decl = Decl {
            module,
            name: name.to_string(),
            kind: kind.into(),
            exported: item.exported,
            tag: false,
            of: None,
            among: Vec::new(),
            kinds: if let ItemKind::Record(record) = &item.kind { record.kinds.clone() } else { Vec::new() },
            pures: if let ItemKind::Interface(one) = &item.kind {
                one.pures.iter().map(|pure| pure.name.clone()).collect()
            } else {
                Vec::new()
            },
            span: Some(item.span.clone()),
        };
        set(key, decl);
        if let ItemKind::Enum(e) = &item.kind {
            for tag in e.names() {
                let key = tag_key(&e.name, tag);
                let alone = alone.contains_key(tag);
                let decl = Decl {
                    module: unit.path.clone(),
                    name: if alone { tag.to_string() } else { key.clone() },
                    kind: "tag".into(),
                    exported: item.exported,
                    tag: true,
                    of: Some(e.name.clone()),
                    among: Vec::new(),
                    kinds: Vec::new(),
                    pures: Vec::new(),
                    span: None,
                };
                if alone {
                    set(tag.to_string(), decl.clone());
                } else {
                    shared.push((tag.to_string(), decl.clone()));
                }
                set(key, decl);
            }
        }
    }
    for (tag, decl) in shared {
        let of = decl.of.clone().expect("the enum of a tag");
        match own.get_mut(&tag) {
            Some(there) if there.tag => {
                there.exported |= decl.exported;
                there.among.push(of);
            }
            Some(_) => {}
            None => own.insert(tag, Decl { among: vec![of], ..decl }),
        }
    }
    own
}

// The names every file has of the language itself, as if it declared them: `Json`, the enum for JSON of any form, and its
// tags, each by it alone, since a program has tags of its own named as they are.
fn of_the_language(json: &Item) -> Vec<(String, Decl)> {
    let unit = Unit { items: vec![json.clone()], ..Unit::default() };
    let named = |key: &str| key == JSON || is_json(key);
    let all = declared(&unit);
    let own = all.iter().filter(|(key, _)| named(key));
    own.map(|(key, decl)| (key.to_string(), Decl { name: key.to_string(), span: None, ..decl.clone() })).collect()
}

struct Linker {
    // The file of each module, where it is not the module's path: a package's.
    files: HashMap<String, String>,
    errors: Vec<CompileError>,
    unused: Vec<Unused>,
    // The fields that each step of a migration makes, by its record and its version, which the step after it reads.
    made: HashMap<(String, i64), HashSet<String>>,
    // Whether a file names `Json` as a kind, or a tag of it: the program has the enum then.
    json: bool,
}

impl Linker {
    // A tag named by itself where more than one enum has it: `prefix` is the module it is named through.
    fn shared_tag(&mut self, span: &Span, tag: &str, prefix: &str, among: &[String]) {
        let of = among.iter().map(|one| format!("{prefix}{one}")).collect::<Vec<_>>().join(" and of ");
        let written = among.iter().map(|one| format!("{prefix}{one}.{tag}")).collect::<Vec<_>>().join(" or ");
        self.err(span, format!("{tag} is a tag of {of}"), Some(format!("say which: {written}")), Vec::new());
    }

    fn err(&mut self, span: &Span, reason: impl Into<String>, help: Option<String>, replace: Vec<Replace>) {
        let mut err = CompileError::new(span.clone(), reason);
        err.help = help;
        err.replace = replace;
        // A `match` names each tag in its cases and in the conditions they are run as.
        if !self.errors.iter().any(|known| known.span == err.span && known.reason == err.reason) {
            self.errors.push(err);
        }
    }

    // An import that nothing in its file uses the names of, with the edit that takes it away when there is one.
    fn unused(&mut self, import: &Item, names: &[&str], reason: String, help: String, replace: Vec<Replace>) {
        let err = CompileError { replace, ..CompileError::new(import.span.clone(), reason).help(help) };
        self.unused.push(Unused { names: names.iter().map(|name| (*name).to_string()).collect(), err });
    }

    fn file_of(&self, module: &str) -> String {
        if let Some(known) = self.files.get(module) {
            return known.clone();
        }
        if module.is_empty() { "the program's file".into() } else { format!("{}.sky", module.replace('.', "/")) }
    }

    // How a private declaration is made one another file may read: `export` before it, written out.
    fn export_help(&self, decl: &Decl) -> String {
        let what = if decl.tag {
            format!("enum {}", decl.of.clone().unwrap_or_default())
        } else {
            format!("{} {}", decl.kind, decl.name)
        };
        format!(
            "write export before it in {}, export {what}: another file reads only what a file exports",
            self.file_of(&decl.module)
        )
    }
}

// The edits that take names out of an import that brings others too: those at its end with the comma before them, and each
// of the rest with the comma after it.
fn without_names(import: &Item, wanted: &[Alias], unused: &[&str]) -> Vec<Replace> {
    let written = |one: &Alias| {
        if one.as_ == one.name { one.name.clone() } else { format!("{} as {}", one.name, one.as_) }
    };
    let goes = |one: &Alias| unused.contains(&one.as_.as_str());
    let kept = wanted.iter().rposition(|one| !goes(one)).map_or(0, |last| last + 1);
    let (before, end) = wanted.split_at(kept);
    let mut out: Vec<String> = before.iter().filter(|one| goes(one)).map(|one| format!("{}, ", written(one))).collect();
    if !end.is_empty() {
        out.push(format!(", {}", end.iter().map(written).collect::<Vec<_>>().join(", ")));
    }
    let taken = |old| Replace::Text { span: import.span.clone(), old, text: String::new(), short: None };
    out.into_iter().map(taken).collect()
}

// The edit that exports a declaration: `export` before the word that starts it, on the line where it is named.
fn export_edit(decl: &Decl) -> Vec<Replace> {
    match &decl.span {
        Some(span) if !decl.tag && EXPORT_WORDS.contains(&decl.kind.as_str()) => vec![Replace::Text {
            span: span.to(span.line, 1),
            old: decl.kind.clone(),
            text: format!("export {}", decl.kind),
            short: None,
        }],
        _ => Vec::new(),
    }
}

// The names of a file, each with what it stands for and the import that brought it, none for its own.
#[derive(Default)]
struct FileNames {
    names: Ordered<Decl>,
    origin: HashMap<String, Option<usize>>,
}

impl FileNames {
    fn get(&self, name: &str) -> Option<&Decl> {
        self.names.get(name)
    }

    fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn set(&mut self, name: &str, decl: Decl, origin: Option<usize>) {
        self.names.insert(name, decl);
        self.origin.insert(name.to_string(), origin);
    }
}

// The names a module gives, and those each file declares, each with its declaration, in the order they were first given.
type Exports = HashMap<String, Ordered<Decl>>;

fn get<'a>(list: &'a Ordered<Decl>, key: &str) -> Option<&'a Decl> {
    list.get(key)
}

/// The files of a program linked into one.
pub struct Linked {
    /// Every item, each name of it resolved to its declaration in the whole program, the entry's first.
    pub items: Vec<Item>,
    /// The interfaces that each file sees.
    pub seen: Seen,
    /// What each file brings by its imports, by the file, the entry's own by none.
    pub brought: HashMap<Option<String>, Brought>,
    /// The imports that nothing in their file uses: each a mistake, which hides none of what the program says.
    pub unused: Vec<Unused>,
    /// The mistakes of its names, each left as it is written where nothing says what it is.
    pub wrong: Vec<CompileError>,
}

/// What a file brings by its imports, as it writes it.
#[derive(Clone, Debug, Default)]
pub struct Brought {
    /// The name that the file gives to each thing it imports by its name, by what the program knows the thing as.
    pub names: HashMap<String, String>,
    /// What the file calls each module that it imports whole, and the module.
    pub modules: Vec<(String, String)>,
}

/// The files of a program linked into one.
///
/// # Errors
///
/// Every mistake of the names of the files: one alone, or all of them.
#[allow(clippy::too_many_lines)]
#[must_use]
pub fn link_modules(mut units: Vec<Unit>) -> Linked {
    // A local declared again takes a name of its own before any name is read. The names of the program's file are those
    // of the whole program, and a module that declares one of them inside does not mean it.
    let declares =
        |unit: &Unit| unit.items.iter().filter_map(|item| declared_name(&item.kind)).map(str::to_string).collect();
    let names: HashSet<String> = units.iter().find(|unit| unit.path.is_empty()).map(declares).unwrap_or_default();
    for unit in &mut units {
        declare_again(&mut unit.items, Declared { names: &names, in_module: !unit.path.is_empty() });
    }
    // A program that keeps organisations apart binds `tenant` in every file.
    let kept_apart =
        units.iter().any(|unit| unit.items.iter().any(|item| matches!(item.kind, ItemKind::Tenant { .. })));
    let mut linker =
        Linker { files: HashMap::new(), errors: Vec::new(), unused: Vec::new(), made: HashMap::new(), json: false };
    for unit in &units {
        if let Some(file) = &unit.file {
            linker.files.insert(unit.path.clone(), file.clone());
        }
    }
    for unit in &mut units {
        linker.errors.extend(settle_steps(&mut unit.items));
    }
    // The package of each module that is of one, and the modules that hold what works without being named, which an
    // import brings to the program: an import of one is used by itself.
    let packages: HashMap<String, String> =
        units.iter().filter_map(|unit| Some((unit.path.clone(), unit.pkg.clone()?))).collect();
    let working: HashSet<String> = (units.iter())
        .filter(|unit| unit.items.iter().any(|item| works_unnamed(&item.kind)))
        .map(|unit| unit.path.clone())
        .collect();
    let mut owns: HashMap<String, Ordered<Decl>> =
        units.iter().map(|unit| (unit.path.clone(), declared(unit))).collect();
    let mut json = parse(JSON_ENUM, None).expect("the enum of JSON").remove(0);
    let of_the_language = of_the_language(&json);
    let entry = owns.entry(String::new()).or_default();
    for (name, decl) in &of_the_language {
        entry.insert(name.clone(), decl.clone());
    }
    let mut exports: Exports = HashMap::new();
    // A view's screen or component is one name of the whole program, as the address of a screen is.
    let mut views: HashMap<String, Decl> = HashMap::new();
    let view_units: Vec<&Unit> = units.iter().filter(|unit| unit.view).collect();
    for unit in &view_units {
        let item = unit
            .items
            .iter()
            .find(|item| matches!(item.kind, ItemKind::Screen(_) | ItemKind::Component(_)))
            .expect("a view's screen or component");
        let name = declared_name(&item.kind).expect("a name");
        let decl = get(&owns[&unit.path], name).expect("its declaration").clone();
        views.insert(unit.path.clone(), decl);
        if unit.pkg.is_some() {
            continue;
        }
        let twin = view_units
            .iter()
            .find(|other| !std::ptr::eq(**other, *unit) && other.pkg.is_none() && own_name(&other.path) == name);
        match twin {
            Some(twin) if twin.path < unit.path => {
                let file = linker.file_of(&twin.path);
                linker.err(
                    &item.span,
                    format!("{name} is a view of {file} too, and a screen or a component has one name in the program"),
                    Some("rename one of the files".into()),
                    Vec::new(),
                );
            }
            _ => {
                if owns.get("").is_some_and(|own| get(own, name).is_some()) {
                    linker.err(
                        &item.span,
                        format!("{name} is a name of the program's entry too"),
                        Some("rename the file, or the declaration".into()),
                        Vec::new(),
                    );
                }
            }
        }
    }
    let view_names: HashMap<String, String> = view_units
        .iter()
        .filter(|unit| unit.pkg.is_none())
        .map(|unit| (views[&unit.path].name.clone(), unit.path.clone()))
        .collect();
    let mut addresses: HashMap<String, String> = HashMap::new();
    for unit in &view_units {
        for item in &unit.items {
            if let ItemKind::Asset { name, address: Some(address), .. } = &item.kind {
                addresses.insert(canonical(&unit.path, name), address.clone());
            }
        }
    }
    let homes: Vec<(&Span, &str)> = view_units
        .iter()
        .flat_map(|unit| unit.items.iter())
        .filter_map(|item| match &item.kind {
            ItemKind::Screen(screen) if screen.home => Some((&item.span, screen.name.as_str())),
            _ => None,
        })
        .collect();
    for (span, _) in homes.iter().skip(1) {
        let first = homes[0].1;
        linker.err(
            span,
            format!("{first} is the program's home already"),
            Some("say home of one screen".into()),
            Vec::new(),
        );
    }
    let view_set: Vec<(String, Option<String>)> =
        view_units.iter().map(|unit| (unit.path.clone(), unit.pkg.clone())).collect();

    // The units come with what they import before them, so the exports of a module are known when a file that imports
    // it is read, re-exports included.
    let mut out: Vec<Item> = Vec::new();
    let mut seen = Seen::new();
    let mut brought = HashMap::new();
    for mut unit in units {
        let own = &owns[&unit.path];
        let mut names = FileNames::default();
        let mut aliases: Vec<(String, String, Span)> = Vec::new();
        // A tag brought with its enum: using the tag uses the name the enum was brought by.
        let mut tag_of: HashMap<String, String> = HashMap::new();
        for (name, decl) in of_the_language.iter().map(|(name, decl)| (name.as_str(), decl)).chain(own.iter()) {
            names.set(name, decl.clone(), None);
        }
        let import_at: Vec<usize> = unit
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item.kind, ItemKind::Import { .. }))
            .map(|(at, _)| at)
            .collect();
        // A view sees the views of its folder without an import, as the files of one feature are written together.
        if unit.view {
            let here = folder(&unit.path).to_string();
            for (path, pkg) in &view_set {
                let decl = &views[path];
                if *path == unit.path || *pkg != unit.pkg || folder(path) != here || names.has(&decl.name) {
                    continue;
                }
                names.set(&decl.name.clone(), decl.clone(), None);
            }
        }
        // The names an import asked for and did not get: each has its mistake already.
        let mut failed: HashSet<String> = HashSet::new();
        for &at in &import_at {
            let item_span = unit.items[at].span.clone();
            let ItemKind::Import { module, as_, names: wanted, .. } = &unit.items[at].kind else { unreachable!() };
            let (module, as_, wanted) = (module.clone(), as_.clone(), wanted.clone());
            let bring = |linker: &mut Linker,
                         names: &mut FileNames,
                         tag_of: &mut HashMap<String, String>,
                         local: &str,
                         decl: &Decl| {
                if let Some(there) = names.get(local)
                    && !there.tag
                    && full(there) != full(decl)
                {
                    linker.err(
                        &item_span,
                        format!("{local} is already a name of this file"),
                        Some(format!("bring it under another name: {{ {local} as another }}")),
                        Vec::new(),
                    );
                    return;
                }
                names.set(local, decl.clone(), Some(at));
                tag_of.remove(local);
                // An enum brings its tags with it, each a name of the file as well when nothing else there has it.
                if decl.kind == "enum" {
                    for (key, tag_decl) in owns[&decl.module].iter() {
                        let Some(tag) = key.strip_prefix(&decl.name).and_then(|rest| rest.strip_prefix('.')) else {
                            continue;
                        };
                        match names.get(tag) {
                            Some(there) if !there.tag || full(there) == full(tag_decl) => {}
                            Some(there) => {
                                let mut among = there.among.clone();
                                if among.is_empty() {
                                    let of = tag_of.get(tag).or(there.of.as_ref());
                                    among.push(of.expect("the enum of a tag").clone());
                                }
                                among.push(local.to_string());
                                let origin = names.origin[tag];
                                names.set(tag, Decl { among, ..there.clone() }, origin);
                            }
                            None => {
                                names.set(tag, tag_decl.clone(), Some(at));
                                tag_of.insert(tag.to_string(), local.to_string());
                            }
                        }
                    }
                }
            };
            if let Some(view) = views.get(&module).cloned() {
                // A view is imported by its file, and used by the name of the file or the one `as` gives.
                if !unit.view {
                    let file = linker.file_of(&module);
                    linker.err(&item_span, format!("{file} is a view, and a module does not import one: the data does not depend on how it is shown"), Some("import the module from the view".into()), Vec::new());
                } else if wanted.is_some() {
                    linker.err(
                        &item_span,
                        "a view is imported whole, and named by its file",
                        Some(format!("import {module}")),
                        Vec::new(),
                    );
                } else {
                    let local = as_.clone().unwrap_or_else(|| view.name.clone());
                    if let ItemKind::Import { names: slot, as_: alias, .. } = &mut unit.items[at].kind {
                        *slot = Some(vec![Alias { name: view.name.clone(), as_: local.clone() }]);
                        *alias = None;
                    }
                    bring(&mut linker, &mut names, &mut tag_of, &local, &view);
                }
                continue;
            }
            let Some(theirs) = exports.get(&module).cloned() else { continue };
            if let Some(wanted) = &wanted {
                for one in wanted {
                    // A name brings what it names among the values, and the purpose of that name.
                    let found: Vec<Decl> = [get(&theirs, &one.name), get(&theirs, &for_key(&one.name))]
                        .into_iter()
                        .flatten()
                        .cloned()
                        .collect();
                    if found.is_empty() {
                        let theirs_own = owns.get(&module);
                        let key = if theirs_own.is_some_and(|o| get(o, &one.name).is_some()) {
                            one.name.clone()
                        } else {
                            for_key(&one.name)
                        };
                        let hidden = theirs_own.and_then(|o| get(o, &key)).cloned();
                        if let Some(hidden) = hidden {
                            let reason = format!("{} is private to {}", one.name, linker.file_of(&module));
                            let help = linker.export_help(&hidden);
                            linker.err(&item_span, reason, Some(help), export_edit(&hidden));
                        } else {
                            let near = slip(&item_span, &one.name, theirs.keys());
                            let source = if module.is_empty() { linker.file_of("") } else { module.clone() };
                            linker.err(&item_span, format!("{source} has no {}", one.name), near.help, near.replace);
                        }
                        // It is not brought in, so the file's uses of it are not counted, and are not said to be none.
                        failed.insert(one.as_.clone());
                        continue;
                    }
                    for decl in found {
                        if !decl.among.is_empty() {
                            linker.shared_tag(&item_span, &one.name, "", &decl.among);
                            failed.insert(one.as_.clone());
                            continue;
                        }
                        let local = if decl.kind == "purpose" { for_key(&one.as_) } else { one.as_.clone() };
                        bring(&mut linker, &mut names, &mut tag_of, &local, &decl);
                    }
                }
            } else {
                let alias = as_.clone().unwrap_or_else(|| own_name(&module).to_string());
                if names.has(&alias) || aliases.iter().any(|(name, _, _)| *name == alias) {
                    linker.err(
                        &item_span,
                        format!("{alias} is already a name of this file"),
                        Some(format!("name the module: import {module} as another")),
                        Vec::new(),
                    );
                } else {
                    aliases.push((alias, module.clone(), item_span.clone()));
                }
            }
        }

        // A name made inside a declaration does not take the place of one this file can see.
        let mut outside: Vec<(String, String)> = names
            .names
            .iter()
            .filter(|(name, _)| get(own, name).is_none())
            .map(|(name, decl)| (name.to_string(), decl.kind.clone()))
            .collect();
        for (alias, _, _) in &aliases {
            outside.push((alias.clone(), "module".into()));
        }
        // A view that reads texts reads them as `t`, and the state of its window as `offline`.
        let texts = unit.items.iter().find_map(|item| match &item.kind {
            ItemKind::Texts { paths, read } => Some((paths.clone(), read.clone())),
            _ => None,
        });
        if texts.is_some() {
            outside.push(("t".into(), "texts".into()));
        }
        if unit.view {
            outside.push(("offline".into(), "state of the window".into()));
        }
        let checked: Vec<Item> =
            unit.items.iter().filter(|item| !matches!(item.kind, ItemKind::Import { .. })).cloned().collect();
        let told = check_names(&checked, &outside, kept_apart);
        linker.errors.extend(told.found.all());
        drop(checked);

        let interfaces = seen_interfaces(&names, &aliases, &exports);
        let mut resolver = Resolver {
            module: unit.path.clone(),
            names: &names,
            aliases: &aliases,
            interfaces: &interfaces,
            exports: &exports,
            owns: &owns,
            used_from: BTreeSet::new(),
            used_alias: BTreeSet::new(),
            tag_of: &tag_of,
            view: unit.view,
            view_names: &view_names,
            addresses: &addresses,
            texts: texts.as_ref(),
            pkg: unit.pkg.clone(),
            packages: &packages,
            kinds: Vec::new(),
            whose: None,
            made: HashSet::new(),
            linker: &mut linker,
        };
        unit.items.iter().for_each(|item| resolver.makes(item));
        // The entry's declarations come first, so its first screen is the one a window opens on, unless a view says
        // that its screen is.
        let mut items = Vec::new();
        let mut imports = Vec::new();
        let mut hidden = told.hidden.into_iter();
        for item in std::mem::take(&mut unit.items) {
            if matches!(item.kind, ItemKind::Import { .. }) {
                imports.push(item);
            } else {
                let hidden = hidden.next().unwrap_or_default();
                // What it takes the name of is not said to be brought in for nothing: it may be what is meant.
                for name in &hidden {
                    resolver.note(name);
                }
                items.push(resolver.item(item, hidden));
            }
        }
        let used_from = std::mem::take(&mut resolver.used_from);
        let used_alias = std::mem::take(&mut resolver.used_alias);
        // A front of a folder may hold nothing but what it gives again.
        if let Some(first) = items.first().or(imports.first()) {
            let of = interfaces.into_iter().map(|(of, one)| (of, one.name)).collect();
            let file = first.span.file().map(str::to_string);
            seen.insert(file.clone(), of);
            let by_name = names.names.iter().filter(|(name, _)| names.origin.get(*name).is_some_and(Option::is_some));
            let by_name = by_name.map(|(name, decl)| (full(decl), name.to_string())).collect();
            let modules = aliases.iter().map(|(alias, module, _)| (alias.clone(), module.clone())).collect();
            brought.insert(file, Brought { names: by_name, modules });
        }
        let first = unit.path.is_empty()
            || items.iter().any(|item| matches!(&item.kind, ItemKind::Screen(screen) if screen.home));
        if first {
            out.splice(0..0, items);
        } else {
            out.extend(items);
        }
        let mut used_from = used_from;

        // What this module gives: what it exports, and what it brings in to give again.
        let mut mine: Ordered<Decl> = Ordered::default();
        for (name, decl) in own.iter().filter(|(_, decl)| decl.exported) {
            mine.insert(name, decl.clone());
        }
        for import in &imports {
            if !import.exported {
                continue;
            }
            let ItemKind::Import { module, names: wanted, .. } = &import.kind else { unreachable!() };
            let Some(wanted) = wanted else {
                linker.err(
                    &import.span,
                    "a module is given again name by name",
                    Some(format!("export import {module} {{ ... }}")),
                    Vec::new(),
                );
                continue;
            };
            for one in wanted {
                used_from.insert(one.as_.clone());
                for key in [one.as_.clone(), for_key(&one.as_)] {
                    if let Some(decl) = names.get(&key) {
                        mine.insert(key, decl.clone());
                    }
                }
            }
        }
        exports.insert(unit.path.clone(), mine);

        // An import that nothing in the file uses says something false about the file.
        for import in &imports {
            let ItemKind::Import { module, as_, names: wanted, from_use } = &import.kind else { unreachable!() };
            // `use shop.ui {}` takes a package for its style alone.
            if wanted.as_ref().is_some_and(Vec::is_empty) && *from_use {
                continue;
            }
            let word = if *from_use { "use" } else { "import" };
            let line = if import.exported { Vec::new() } else { vec![Replace::Line(import.span.clone())] };
            if let Some(wanted) = wanted {
                let unused: Vec<&str> = wanted
                    .iter()
                    .filter(|one| {
                        !used_from.contains(&one.as_)
                            && !used_from.contains(&for_key(&one.as_))
                            && !failed.contains(&one.as_)
                    })
                    .map(|one| one.as_.as_str())
                    .collect();
                // The program's file, which a view imports by its name, is named as the other messages name it.
                let source = if module.is_empty() { linker.file_of("") } else { module.clone() };
                if unused.len() == wanted.len() {
                    let verb = if *from_use { "takes" } else { "imports" };
                    // Without its names, the import still brings what the module does by itself.
                    let (help, line) = if working.contains(module) && !module.is_empty() {
                        (
                            format!(
                                "remove its names, {word} {module}, or all of it when another file imports {module}"
                            ),
                            Vec::new(),
                        )
                    } else {
                        (format!("remove the {word}"), line)
                    };
                    let reason = format!("nothing in this file uses what it {verb} from {source}");
                    linker.unused(import, &unused, reason, help, line);
                } else if !unused.is_empty() {
                    let them = if unused.len() == 1 { "it" } else { "them" };
                    let reason = format!("nothing in this file uses {} from {source}", unused.join(", "));
                    let edits = without_names(import, wanted, &unused);
                    linker.unused(import, &unused, reason, format!("remove {them} from the {word}"), edits);
                }
            } else {
                let alias = as_.clone().unwrap_or_else(|| own_name(module).to_string());
                if !used_alias.contains(&alias) && !working.contains(module) {
                    let reason = format!("nothing in this file uses {alias}");
                    linker.unused(import, &[&alias], reason, format!("remove the {word}"), line);
                }
            }
        }
    }
    if linker.json {
        // Its tags are by its name wherever they are read, as those of a module are by the module's.
        if let ItemKind::Enum(one) = &mut json.kind {
            for tag in &mut one.tags {
                tag.name = format!("{JSON}.{}", tag.name);
            }
        }
        out.push(json);
    }
    Linked { items: out, seen, brought, unused: linker.unused, wrong: linker.errors }
}

// An interface that a file sees: the name the file has for it, and the pures it asks for, which the file calls on the
// values that have it.
struct SeenInterface {
    name: String,
    pures: Vec<String>,
}

// The interfaces that a file sees, by their names in the program: its own, those it imports by their names, and those of
// the modules it imports.
fn seen_interfaces(
    names: &FileNames,
    aliases: &[(String, String, Span)],
    exports: &Exports,
) -> HashMap<String, SeenInterface> {
    let through = aliases.iter().flat_map(|(alias, module, _)| {
        let theirs = exports.get(module).into_iter().flat_map(Ordered::iter);
        theirs.map(move |(name, decl)| (format!("{alias}.{name}"), decl))
    });
    let own = names.names.iter().map(|(name, decl)| (name.to_string(), decl));
    (through.chain(own))
        .filter(|(_, decl)| decl.kind == "interface")
        .map(|(name, decl)| (full(decl), SeenInterface { name, pures: decl.pures.clone() }))
        .collect()
}

// A name written with dots, `shapes.Shape`, as the names it is.
fn dotted(of: &Expr) -> Option<String> {
    match &of.kind {
        ExprKind::Name(name) => Some(name.clone()),
        ExprKind::Field { a, name, .. } => Some(format!("{}.{name}", dotted(a)?)),
        _ => None,
    }
}

struct Resolver<'a> {
    module: String,
    names: &'a FileNames,
    aliases: &'a [(String, String, Span)],
    interfaces: &'a HashMap<String, SeenInterface>,
    exports: &'a Exports,
    owns: &'a HashMap<String, Ordered<Decl>>,
    used_from: BTreeSet<String>,
    used_alias: BTreeSet<String>,
    tag_of: &'a HashMap<String, String>,
    view: bool,
    // The name of each view of the program, and its path, which a file that uses it imports.
    view_names: &'a HashMap<String, String>,
    // The address of each file a view imports, by its name in the program.
    addresses: &'a HashMap<String, String>,
    // The texts of each language the file reads as `t`, when it reads some.
    texts: Option<&'a (Vec<String>, Option<TextsRead>)>,
    // The package whose view this is, which names its component.
    pkg: Option<String>,
    // The package of each module that is of one.
    packages: &'a HashMap<String, String>,
    // The kinds that the declaration being read takes.
    kinds: Vec<KindParam>,
    // The kind that the implementation being read is for, which `Self` names there.
    whose: Option<SType>,
    // The names that are what the declaration being read makes of them, whatever else this file has of that name: the
    // fields that a migration reads, each of a row as it was, which a record had before the file had another thing of
    // its name; and one that takes the name of another, a mistake that is said, after which it is read as it is meant.
    made: HashSet<String>,
    linker: &'a mut Linker,
}

impl Resolver<'_> {
    fn alias(&self, alias: &str) -> Option<&str> {
        self.aliases.iter().find(|(name, _, _)| name == alias).map(|(_, path, _)| path.as_str())
    }

    fn note(&mut self, local: &str) {
        if self.names.origin.get(local).is_some_and(Option::is_some) {
            let used = self.tag_of.get(local).cloned().unwrap_or_else(|| local.to_string());
            self.used_from.insert(used);
        }
    }

    // A method that an interface this file sees asks for, `x.area()`, uses what brought the interface.
    fn method(&mut self, pure: &str) {
        let interfaces = self.interfaces;
        for one in interfaces.values().filter(|one| one.pures.iter().any(|asked| asked == pure)) {
            match one.name.split_once('.') {
                Some((alias, _)) => _ = self.used_alias.insert(alias.to_string()),
                None => self.note(&one.name),
            }
        }
    }

    // A name of this file, or the name as it is when it is not one.
    fn plain(&mut self, name: &str, span: &Span) -> String {
        let names = self.names;
        let Some(decl) = names.get(name) else { return name.to_string() };
        if !decl.among.is_empty() {
            self.linker.shared_tag(span, name, "", &decl.among);
        }
        let resolved = full(decl);
        self.linker.json |= resolved == JSON;
        self.note(name);
        resolved
    }

    // `orders.place`: a name of a module this file imports.
    fn through(&mut self, alias: &str, member: &str, span: &Span) -> Option<String> {
        let target = self.alias(alias)?.to_string();
        if self.names.has(alias) {
            return None;
        }
        self.used_alias.insert(alias.to_string());
        let Some(decl) = self.exports.get(&target).and_then(|theirs| get(theirs, member)) else {
            let hidden = self.owns.get(&target).and_then(|own| get(own, member)).cloned();
            if let Some(hidden) = hidden {
                let reason = format!("{member} is private to {}", self.linker.file_of(&target));
                let help = self.linker.export_help(&hidden);
                self.linker.err(span, reason, Some(help), Vec::new());
            } else {
                // A slip of the keys in the member: `orders.plce` for `orders.place`.
                let near = slip(span, member, self.exports.get(&target).into_iter().flat_map(Ordered::keys));
                let named = if target.is_empty() { alias.to_string() } else { target.clone() };
                self.linker.err(span, format!("{named} has no {member}"), near.help, near.replace);
            }
            return Some(member.to_string());
        };
        if !decl.among.is_empty() {
            self.linker.shared_tag(span, member, &format!("{alias}."), &decl.among);
        }
        Some(full(decl))
    }

    // The enum that a name of this file or of a module it imports stands for: `Token`, `tokens.Token`.
    fn enum_named(&self, name: &str) -> Option<&Decl> {
        self.declaration(name).filter(|decl| decl.kind == "enum")
    }

    // `Token.If`: a tag by its enum, which `of` names.
    fn tag_of_enum(&mut self, of: &str, tag: &str, span: &Span) -> Option<String> {
        let one = self.enum_named(of)?.clone();
        self.reference(of, span);
        let owns = &self.owns[&one.module];
        if let Some(found) = get(owns, &tag_key(&one.name, tag)) {
            return Some(full(found));
        }
        let tags = owns.keys().filter_map(|key| key.strip_prefix(&one.name)?.strip_prefix('.'));
        let near = slip(span, tag, tags);
        self.linker.err(span, format!("{of} has no tag {tag}"), near.help, near.replace);
        Some(format!("{of}.{tag}"))
    }

    // A name written where a declaration is named, which may be reached through a module: `place`, `orders.place`.
    fn reference(&mut self, name: &str, span: &Span) -> String {
        let dot = name.find('.');
        // A view is one name of the program, and a file sees it only by its import or in its folder.
        if dot.is_none()
            && let Some(view) = self.view_names.get(name)
            && !self.names.has(name)
        {
            let help = if self.view {
                format!("import {view}")
            } else {
                "a module does not import a view: the data does not depend on how it is shown".into()
            };
            let reason = format!("{name} is the view {}, which this file does not import", self.linker.file_of(view));
            self.linker.err(span, reason, Some(help), Vec::new());
            return name.to_string();
        }
        let Some(dot) = dot else { return self.plain(name, span) };
        if let Some((of, tag)) = name.rsplit_once('.')
            && let Some(found) = self.tag_of_enum(of, tag, span)
        {
            return found;
        }
        let (alias, member) = (&name[..dot], &name[dot + 1..]);
        if member.contains('.') {
            let help =
                format!("import the module and use its last part: import {}", &name[..name.rfind('.').expect("a dot")]);
            self.linker.err(span, format!("{name} names a module inside a name"), Some(help), Vec::new());
            return name.to_string();
        }
        if let Some(found) = self.through(alias, member, span) {
            return found;
        }
        self.no_module(alias, member, span);
        name.to_string()
    }

    // The effect whose last call `pending` or `refusal` asks about. A method after the name reads as an effect of a
    // module, `refusal place.default("")`: what is asked goes in parentheses, and the method after them.
    fn call_asked(&mut self, word: &str, name: &str, span: &Span) -> String {
        if let Some((effect, method)) = name.rsplit_once('.')
            && self.declaration(effect).is_some_and(|decl| decl.kind == "effect")
        {
            let help = format!("({word} {effect}).{method}(...) asks it of what {word} {effect} gives");
            self.linker.err(span, format!("effect {effect} has no method {method}"), Some(help), Vec::new());
            return effect.to_string();
        }
        self.reference(name, span)
    }

    // A name through a module that the file does not import: the one it meant, of those that give what it names, or the
    // import to write. What is sent to a database, `shop.exec`, is named so by the secret of its connection.
    fn no_module(&mut self, alias: &str, member: &str, span: &Span) {
        let gives = |path: &str| self.exports.get(path).is_some_and(|theirs| get(theirs, member).is_some());
        let modules = self.aliases.iter().filter(|(_, path, _)| gives(path)).map(|(name, _, _)| name.as_str());
        let secrets = self.names.names.iter().filter(|(_, decl)| member == "exec" && decl.kind == "secret");
        let near = slip(span, alias, modules.chain(secrets.map(|(name, _)| name)));
        let help = near.help.unwrap_or_else(|| format!("import {alias}"));
        self.linker.err(span, format!("{alias} is not a module this file imports"), Some(help), near.replace);
    }

    // A purpose, by its name in this file or as `module.name`.
    fn purpose_ref(&mut self, name: &str, span: &Span) -> String {
        let Some(dot) = name.find('.') else {
            let key = for_key(name);
            let Some(decl) = self.names.get(&key) else { return name.to_string() };
            let resolved = full(decl);
            self.note(&key);
            return resolved;
        };
        let alias = &name[..dot];
        let target = self.alias(alias).map(str::to_string);
        let decl = target
            .as_ref()
            .and_then(|target| self.exports.get(target))
            .and_then(|theirs| get(theirs, &for_key(&name[dot + 1..])))
            .cloned();
        if target.is_some() {
            self.used_alias.insert(alias.to_string());
        }
        match (target, decl) {
            (Some(_), Some(decl)) => full(&decl),
            (Some(target), None) => {
                self.linker.err(span, format!("{target} exports no purpose {}", &name[dot + 1..]), None, Vec::new());
                name.to_string()
            }
            (None, _) => {
                self.no_module(alias, &for_key(&name[dot + 1..]), span);
                name.to_string()
            }
        }
    }

    fn ty(&mut self, t: &mut SType) {
        if let Some(of) = self.whose.as_ref().filter(|_| t.name == SELF && t.args.is_empty()) {
            // With its place, as what is wrong with the kind is wrong there, and not at each value of it.
            *t = of.clone();
            return;
        }
        if self.kinds.iter().any(|kind| kind.name == t.name) {
            t.name.insert(0, TAKEN);
        } else if t.name != TUPLE && t.name != FUNCTION {
            // The kinds of a tuple and of a function are named by no word of a file.
            t.name = self.reference(&t.name.clone(), &t.span.clone());
        }
        for arg in &mut t.args {
            self.ty(arg);
        }
    }

    // What each kind that a declaration takes asks for: an interface of the language, which no file declares, or one that
    // this file sees.
    fn asks(&mut self, kinds: &mut [KindParam]) {
        for one in kinds.iter_mut().flat_map(|kind| &mut kind.asks) {
            self.interface(one);
        }
    }

    fn interface(&mut self, one: &mut ast::Named) {
        if Ask::of(&one.name).is_none() {
            let of_the_language = || is_kind(&one.name).then(|| "kind".to_string());
            let kind = self.declaration(&one.name).map(|decl| decl.kind.clone()).or_else(of_the_language);
            one.name = self.reference(&one.name.clone(), &one.span);
            if let Some(kind) = kind.filter(|kind| kind != "interface") {
                let all = Ask::ALL.map(Ask::name).join(", ");
                let help = format!("an interface of the program, or one of the language: {all}");
                let reason = format!("{} is {} {kind}, and not an interface", one.name, article(&kind));
                self.linker.err(&one.span, reason, Some(help), Vec::new());
            }
        }
    }

    fn pure(&mut self, pure: &mut ast::Pure, span: &Span) {
        self.purposes(&mut pure.purposes, span);
        self.params(&mut pure.params);
        self.ty(&mut pure.ret);
        self.expr(&mut pure.body);
    }

    // In a package, how a kind has an interface is said where the one or the other is declared, so no two packages that
    // a program uses say it both.
    fn at_home(&mut self, one: &ast::Implement) {
        let Some(package) = self.packages.get(&self.module) else { return };
        let of = |name: &str| name.rsplit_once('.').and_then(|(module, _)| self.packages.get(module));
        if [&one.interface.name, &one.of.name].into_iter().any(|name| of(name) == Some(package)) {
            return;
        }
        let (interface, kind) = (own_name(&one.interface.name), own_name(&one.of.name));
        let reason = format!("{package} declares neither {interface} nor {kind}, and says how {kind} has {interface}");
        let help = "a package says it of a kind or of an interface of its own: another package could say it too";
        self.linker.err(&one.interface.span, reason, Some(help.into()), Vec::new());
    }

    fn params(&mut self, params: &mut [Param]) {
        for param in params {
            self.ty(&mut param.ty);
            // `db: secret` names the secret it asks for.
            if param.secret {
                param.name = self.plain(&param.name.clone(), &param.span.clone());
            }
        }
    }

    fn purposes(&mut self, purposes: &mut Option<Vec<String>>, span: &Span) {
        if let Some(list) = purposes {
            for name in list {
                *name = self.purpose_ref(&name.clone(), span);
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn item(&mut self, mut item: Item, hidden: HashSet<String>) -> Item {
        let span = item.span.clone();
        let module = self.module.clone();
        self.kinds = match &item.kind {
            ItemKind::Record(ast::Record { kinds, .. })
            | ItemKind::Enum(ast::Enum { kinds, .. })
            | ItemKind::Pure(ast::Pure { kinds, .. })
            | ItemKind::Implement(ast::Implement { kinds, .. }) => kinds.clone(),
            ItemKind::Interface(_) => vec![KindParam::named(SELF)],
            ItemKind::Migrate(migrate) => {
                self.declaration(&migrate.record).map(|decl| decl.kinds.clone()).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        if let ItemKind::Record(ast::Record { kinds, .. })
        | ItemKind::Enum(ast::Enum { kinds, .. })
        | ItemKind::Pure(ast::Pure { kinds, .. })
        | ItemKind::Implement(ast::Implement { kinds, .. }) = &mut item.kind
        {
            self.asks(kinds);
        }
        self.made = if let ItemKind::Migrate(step) = &item.kind { self.reads(step) } else { hidden };
        match &mut item.kind {
            ItemKind::Shared(shared) => {
                shared.name = canonical(&module, &shared.name);
                if let Some(ty) = &mut shared.ty {
                    self.ty(ty);
                }
                self.expr(&mut shared.init);
                if let Some(of) = &mut shared.replica_of {
                    *of = self.reference(&of.clone(), &span);
                }
            }
            ItemKind::Record(record) => {
                record.name = canonical(&module, &record.name);
                if let Some(of) = &mut record.of {
                    *of = self.reference(&of.clone(), &span);
                }
                for field in &mut record.fields {
                    self.ty(&mut field.ty);
                    let at = field.span.clone().unwrap_or_else(|| span.clone());
                    self.purposes(&mut field.purposes, &at);
                }
            }
            ItemKind::Migrate(migrate) => {
                migrate.record = self.reference(&migrate.record.clone(), &span);
                for param in migrate.reads.iter_mut().flatten() {
                    self.ty(&mut param.ty);
                }
                self.expr(&mut migrate.body);
            }
            ItemKind::View(view) => {
                view.name = canonical(&module, &view.name);
                self.ty(&mut view.of);
                for lookup in &mut view.lookups {
                    lookup.replica = self.reference(&lookup.replica.clone(), &lookup.span.clone());
                }
                for owned in &mut view.owned {
                    if let Some(relation) = &mut owned.relation {
                        *relation = self.plain(&relation.clone(), &span);
                    }
                }
                if let Some(allow) = &mut view.allow {
                    self.expr(allow);
                }
                self.purposes(&mut view.purposes, &span);
            }
            ItemKind::Message(message) => {
                message.name = canonical(&module, &message.name);
                self.ty(&mut message.of);
                if let Some(allow) = &mut message.allow {
                    self.expr(allow);
                }
                self.purposes(&mut message.purposes, &span);
            }
            ItemKind::Pure(pure) | ItemKind::Versioned(pure) => {
                pure.name = canonical(&module, &pure.name);
                self.pure(pure, &span);
            }
            ItemKind::Interface(one) => {
                one.name = canonical(&module, &one.name);
                for pure in &mut one.pures {
                    self.params(&mut pure.params);
                    self.ty(&mut pure.ret);
                }
            }
            ItemKind::Implement(one) => {
                if Ask::of(&one.interface.name).is_none() {
                    self.interface(&mut one.interface);
                }
                // The currency of an amount names no declaration.
                if one.of.name != "Money" {
                    self.ty(&mut one.of);
                }
                self.at_home(one);
                self.whose = Some(one.of.clone());
                for item in &mut one.pures {
                    if let ItemKind::Pure(pure) = &mut item.kind {
                        self.pure(pure, &item.span);
                    }
                }
                self.whose = None;
            }
            ItemKind::Effect(effect) => {
                effect.name = canonical(&module, &effect.name);
                self.params(&mut effect.params);
                if let Some(ret) = &mut effect.ret {
                    self.ty(ret);
                }
                for lock in &mut effect.locks {
                    lock.name = self.reference(&lock.name.clone(), &lock.span);
                }
                if let Some(domain) = &mut effect.domain {
                    domain.collection = self.reference(&domain.collection.clone(), &domain.span.clone());
                }
                self.purposes(&mut effect.purposes, &span);
                for read in &mut effect.reads {
                    read.name = self.reference(&read.name.clone(), &read.span.clone());
                    if let Some(key) = &mut read.key {
                        self.expr(key);
                    }
                }
                self.stmts(&mut effect.body);
            }
            ItemKind::Screen(screen) => {
                let module = if self.view { String::new() } else { module.clone() };
                screen.name = canonical(&module, &screen.name);
                self.params(&mut screen.params);
                for seen in &mut screen.sees {
                    *seen = self.reference(&seen.clone(), &span);
                }
                if let Some(allow) = &mut screen.allow {
                    self.expr(allow);
                }
                self.stmts(&mut screen.locals);
                self.stmts(&mut screen.presence);
                self.stmts(&mut screen.own);
                let kept = [&screen.locals, &screen.presence, &screen.own].into_iter().flatten();
                let names = names_of(&screen.params, kept);
                self.uis(&mut screen.ui, &names);
            }
            ItemKind::Flow(flow) => {
                flow.name = canonical(&module, &flow.name);
                flow.collection = self.reference(&flow.collection.clone(), &span);
                self.params(&mut flow.params);
                flow.view = self.reference(&flow.view.clone(), &span);
                if let Some(where_) = &mut flow.where_ {
                    self.expr(where_);
                }
            }
            ItemKind::Enum(e) => {
                let own = &self.owns[&self.module];
                for tag in &mut e.tags {
                    tag.name = full(get(own, &tag_key(&e.name, &tag.name)).expect("a tag the file declares"));
                    for ty in &mut tag.holds {
                        self.ty(ty);
                    }
                }
                e.name = canonical(&module, &e.name);
            }
            ItemKind::Test(test) => {
                if let Some(with) = &mut test.with {
                    for one in &mut with.values {
                        one.shape.iter_mut().for_each(|shape| self.shape(shape));
                        match &mut one.of {
                            ast::Among::Kind(kind) => self.ty(kind),
                            ast::Among::List(list) => self.expr(list),
                        }
                    }
                    with.where_.iter_mut().for_each(|where_| self.expr(where_));
                }
                self.stmts(&mut test.body);
            }
            ItemKind::Component(component) => {
                let module = if self.view { self.pkg.clone().unwrap_or_default() } else { module.clone() };
                component.name = canonical(&module, &component.name);
                self.params(&mut component.params);
                self.stmts(&mut component.own);
                let names = names_of(&component.params, component.own.iter());
                self.uis(&mut component.ui, &names);
            }
            ItemKind::Invariant(invariant) => self.expr(&mut invariant.expr),
            ItemKind::Every(every) => {
                every.name = self.reference(&every.name.clone(), &span);
                for arg in &mut every.args {
                    self.expr(arg);
                }
            }
            ItemKind::Secret(secret) => secret.name = canonical(&module, &secret.name),
            ItemKind::Gate(gate) => {
                gate.name = canonical(&module, &gate.name);
                gate.secret = self.reference(&gate.secret.clone(), &span);
                for call in &mut gate.calls {
                    call.name = self.reference(&call.name.clone(), &span);
                    for param in &mut call.params {
                        self.ty(&mut param.ty);
                    }
                }
            }
            ItemKind::Asset { name, .. } => *name = canonical(&module, name),
            ItemKind::Purpose(purpose) => purpose.name = canonical(&module, &purpose.name),
            ItemKind::Tenant { record, members } => {
                *record = self.reference(&record.clone(), &span);
                *members = self.reference(&members.clone(), &span);
            }
            ItemKind::Relation { name, record, collection, .. } => {
                *name = canonical(&module, name);
                *record = self.reference(&record.clone(), &span);
                *collection = self.reference(&collection.clone(), &span);
            }
            ItemKind::Widget(widget) => {
                widget.name = canonical(&module, &widget.name);
                for param in
                    widget.props.iter_mut().chain(widget.events.iter_mut().flat_map(|event| event.params.iter_mut()))
                {
                    self.ty(&mut param.ty);
                }
            }
            // A retired name is the log's, as `was` names it, and not a name of this file.
            ItemKind::Use { .. }
            | ItemKind::Import { .. }
            | ItemKind::Retired(_)
            | ItemKind::LogKeep(_)
            | ItemKind::Sheet { .. }
            | ItemKind::Texts { .. }
            | ItemKind::OldScreen(_)
            | ItemKind::OldComponent { .. } => {}
        }
        item
    }

    fn stmts(&mut self, body: &mut [Stmt]) {
        for stmt in body {
            self.stmt(stmt);
        }
    }

    fn is_module(&self, alias: &str) -> bool {
        self.alias(alias).is_some() && !self.names.has(alias) && !self.made.contains(alias)
    }

    // Notes the fields that a step of a migration makes, before any step is read: they are written in any order.
    fn makes(&mut self, item: &Item) {
        let ItemKind::Migrate(step) = &item.kind else { return };
        let ExprKind::Record { fields, .. } = &step.body.kind else { return };
        if let Some(record) = self.declaration(&step.record).map(full) {
            let names = fields.iter().map(|field| field.name.clone()).collect();
            self.linker.made.insert((record, step.to), names);
        }
    }

    // The fields that a step of a migration reads: those it says, or those that the step before it makes.
    fn reads(&self, step: &ast::Migrate) -> HashSet<String> {
        match &step.reads {
            Some(reads) => reads.iter().map(|param| param.name.clone()).collect(),
            None => self
                .declaration(&step.record)
                .and_then(|decl| self.linker.made.get(&(full(decl), step.from)))
                .cloned()
                .unwrap_or_default(),
        }
    }

    // Only the effects of the module that declares a `shared` write it or drop its rows.
    fn owned(&mut self, root: &str, span: &Span) {
        if let Some(path) = self.alias(root).filter(|_| !self.names.has(root)).map(str::to_string) {
            self.used_alias.insert(root.to_string());
            let reason = format!("the state of {} is written only by its own effects", self.linker.file_of(&path));
            self.linker.err(span, reason, Some(format!("call an effect that {path} exports")), Vec::new());
            return;
        }
        if let Some(decl) =
            self.names.get(root).filter(|decl| decl.kind == "shared" && decl.module != self.module).cloned()
        {
            self.note(root);
            let reason =
                format!("{root} belongs to {}, and only its effects write it", self.linker.file_of(&decl.module));
            self.linker.err(span, reason, Some(format!("call an effect that {} exports", decl.module)), Vec::new());
        }
    }

    // The tags and the records a shape names.
    fn shape(&mut self, one: &mut ast::Shape) {
        if let ast::ShapeKind::Tag(name, _) = &one.kind {
            self.covered(name, &one.span);
        }
        if let ast::ShapeKind::Tag(name, _) | ast::ShapeKind::Record(name, _) = &mut one.kind {
            *name = self.reference(&name.clone(), &one.span);
        }
        for part in one.parts_mut() {
            self.shape(part);
        }
    }

    // A statement, with each name resolved: the names it holds here, its expressions, and its blocks.
    fn stmt(&mut self, s: &mut Stmt) {
        let span = s.span.clone();
        if let Some(ty) = s.said_kind_mut() {
            self.ty(ty);
        }
        for shape in line_shapes_mut(s) {
            self.shape(shape);
        }
        match &mut s.kind {
            StmtKind::Write { path, .. } | StmtKind::Drop(path) => {
                let root = path.root.clone();
                self.owned(&root, &path.span.clone());
                path.root = self.plain(&root, &path.span.clone());
            }
            // `ok(id)` on a line is a value, the result of the effect, and so is a tag with what it holds.
            StmtKind::Call { name, args, as_: None, in_: None }
                if matches!(name.as_str(), "ok" | "err") && !self.names.has(name) || self.is_tag(name) =>
            {
                let call =
                    ExprKind::Call { name: std::mem::take(name), args: std::mem::take(args), as_: None, in_: None };
                s.kind = StmtKind::Result(Expr::new(span.clone(), call));
            }
            StmtKind::Call { name, args, as_, in_ } => {
                // `db.query(...)` on a line is a value, the result of the effect, and so is `Shape.area(x)`: only a module
                // makes a dotted call.
                let of_interface = name.rsplit_once('.').is_some_and(|(of, _)| self.is_interface(of));
                if let Some(dot) = name.find('.').filter(|dot| *dot > 0)
                    && (of_interface || !self.is_module(&name[..dot]))
                {
                    let parts: Vec<&str> = name.split('.').collect();
                    let mut recv = Expr::new(span.clone(), ExprKind::Name(parts[0].to_string()));
                    for part in &parts[1..parts.len() - 1] {
                        recv = Expr::new(
                            span.clone(),
                            ExprKind::Field {
                                a: Box::new(recv),
                                name: (*part).to_string(),
                                at: None,
                                rec: None,
                                blank: None,
                                base: Base::There,
                            },
                        );
                    }
                    let method = ExprKind::Method {
                        recv: Box::new(recv),
                        name: (*parts.last().expect("a part")).to_string(),
                        args: std::mem::take(args),
                        kind: None,
                        reads: None,
                        as_: as_.take(),
                        in_: in_.take().map(Box::new),
                        purpose: None,
                        of_text: false,
                    };
                    let mut expr = Expr::new(span.clone(), method);
                    self.expr(&mut expr);
                    s.kind = StmtKind::Result(expr);
                    return;
                }
                *name = self.reference(&name.clone(), &span);
            }
            // A screen of a view is a name of the whole program, and an effect sends a window to it without an import.
            StmtKind::Tell { op, arg, .. } if op == "go" => {
                if !self.view_names.contains_key(arg.as_str()) || self.names.has(arg) {
                    *arg = self.reference(&arg.clone(), &span);
                }
            }
            StmtKind::After(after) => {
                // A write to a database names a parameter of the effect, which is named as the secret it asks for; one that
                // the effect does not ask for is said with every other use of it.
                let said = after.name.split_once('.').map(|(conn, method)| (conn.to_string(), method.to_string()));
                if let Some((conn, _)) = &said
                    && self.names.get(conn).is_some_and(|decl| decl.kind == "secret")
                {
                    after.exec = Some(conn.clone());
                }
                if let (Some(conn), Some((_, method))) = (&mut after.exec, said) {
                    *conn = self.plain(&conn.clone(), &span);
                    after.name = format!("{conn}.{method}");
                } else {
                    after.name = self.reference(&after.name.clone(), &span);
                }
                for call in after.follows_mut() {
                    call.name = self.reference(&call.name.clone(), &span);
                }
            }
            StmtKind::Answers(answers) => {
                answers.asked.system = self.reference(&answers.asked.system.clone(), &span);
            }
            StmtKind::Stop { name, .. }
            | StmtKind::Database { name, .. }
            | StmtKind::GateCall { name, .. }
            | StmtKind::QueueFull { name, .. } => {
                *name = self.reference(&name.clone(), &span);
            }
            _ => {}
        }
        for e in stmt_exprs_mut(s) {
            self.expr(e);
        }
        for block in inner_blocks_mut(s) {
            self.stmts(block);
        }
    }

    // What a name, or one of a module this file imports, `shapes.Circle`, stands for.
    fn declaration(&self, name: &str) -> Option<&Decl> {
        let Some((of, member)) = name.rsplit_once('.') else { return self.names.get(name) };
        if self.is_module(of) {
            return self.exports.get(self.alias(of)?).and_then(|theirs| get(theirs, member));
        }
        let one = self.enum_named(of)?;
        get(&self.owns[&one.module], &tag_key(&one.name, member))
    }

    fn is_tag(&self, name: &str) -> bool {
        self.declaration(name).is_some_and(|decl| decl.tag)
    }

    fn is_interface(&self, name: &str) -> bool {
        self.declaration(name).is_some_and(|decl| decl.kind == "interface")
    }

    // A tag named by itself where the file has something else of that name: it is said by its enum.
    fn covered(&mut self, name: &str, span: &Span) {
        let Some(decl) = self.names.get(name).filter(|decl| !decl.tag) else { return };
        let enums = self.names.names.iter().filter(|(_, decl)| decl.kind == "enum");
        let mut tags = enums.filter(|(_, one)| self.owns[&one.module].contains(&tag_key(&one.name, name)));
        let Some((of, _)) = tags.next() else { return };
        let reason =
            format!("{name} is {} {} here, and the tag of {of} is {of}.{name}", article(&decl.kind), decl.kind);
        self.linker.err(span, reason, Some(format!("write {of}.{name}")), Vec::new());
    }

    // `Token.If`, or `tokens.Token.If`: a tag by its enum, when `of` names one.
    fn tag_by_enum(&mut self, of: &Expr, tag: &str, span: &Span) -> Option<String> {
        if starts_upper(tag) { self.tag_of_enum(&dotted(of)?, tag, span) } else { None }
    }

    // `Shape.area`, or `shapes.Shape.area`: a pure by the interface that asks for it, when `of` names one.
    fn asked(&mut self, of: &Expr, pure: &str, span: &Span) -> Option<String> {
        let name = dotted(of)?;
        let decl = self.declaration(&name).filter(|decl| decl.kind == "interface")?.clone();
        let interface = self.reference(&name, span);
        if !decl.pures.iter().any(|one| one == pure) {
            let near = slip(span, pure, decl.pures.iter().map(String::as_str));
            let all = || format!("{} asks for {}", decl.name, decl.pures.join(", "));
            let help = near.help.or_else(|| Some(all()));
            self.linker.err(span, format!("{} asks for no pure {pure}", decl.name), help, near.replace);
            return Some(asked_name(&interface, &decl.pures[0]));
        }
        Some(asked_name(&interface, pure))
    }

    // `t.key(...)`: a text of the files `texts` names, with an argument for each of its holes.
    fn phrase(&mut self, key: &str, args: Vec<Expr>, span: &Span) -> ExprKind {
        let (paths, read) = self.texts.expect("texts");
        let holes = read.as_ref().and_then(|read| read.holes_of(key));
        match holes {
            None => {
                let near = slip(span, key, read.iter().flat_map(|read| read.holes.iter().map(|(key, _)| key.as_str())));
                self.linker.err(span, format!("{} has no text {key}", paths[0]), near.help, near.replace);
            }
            Some(holes) if holes.len() != args.len() => {
                let said = match holes.len() {
                    0 => "no hole".to_string(),
                    1 => format!(
                        "the hole {}",
                        holes.iter().map(|hole| format!("{{{hole}}}")).collect::<Vec<_>>().join(", ")
                    ),
                    _ => format!(
                        "the holes {}",
                        holes.iter().map(|hole| format!("{{{hole}}}")).collect::<Vec<_>>().join(", ")
                    ),
                };
                let help = if holes.is_empty() { format!("t.{key}") } else { format!("t.{key}({})", holes.join(", ")) };
                self.linker.err(
                    span,
                    format!("t.{key} has {said}, and is given {}", args.len()),
                    Some(help),
                    Vec::new(),
                );
            }
            Some(_) => {}
        }
        ExprKind::Phrase {
            set: read.as_ref().map(|read| read.set.clone()).unwrap_or_default(),
            key: key.to_string(),
            args,
        }
    }

    // What a name alone reads.
    fn named(&mut self, name: &str, span: &Span) -> ExprKind {
        // `Json` by itself is what `Json.read` and `Json.write` are asked of, which need no enum.
        if self.made.contains(name) || name == JSON {
            return ExprKind::Name(name.to_string());
        }
        // `offline` in a view is the state of its window, which no name of the view hides.
        if name == "offline" && self.view && !self.names.has("offline") {
            return ExprKind::Offline;
        }
        let kind = self.names.get(name).map(|decl| decl.kind.clone()).unwrap_or_default();
        // The name of a file a view imports is its address.
        if kind == "asset"
            && let Some(decl) = self.names.get(name).cloned()
        {
            self.note(name);
            return ExprKind::Text(self.addresses.get(&full(&decl)).cloned().unwrap_or_default());
        }
        let found = self.plain(name, span);
        if kind == "pure" { named_pure(found, span) } else { ExprKind::Name(found) }
    }

    // What a name of a module this file imports reads, `orders.total`.
    fn member(&mut self, module: &str, name: &str, span: &Span) -> ExprKind {
        let target = self.alias(module).and_then(|target| self.exports.get(target));
        let pure = target.and_then(|own| get(own, name)).is_some_and(|decl| decl.kind == "pure");
        let found = self.through(module, name, span).unwrap_or_else(|| name.to_string());
        if pure { named_pure(found, span) } else { ExprKind::Name(found) }
    }

    // What `ok(id)` or `err(why)` makes.
    fn result(&mut self, word: &str, mut args: Vec<Expr>, span: &Span) -> ExprKind {
        if args.len() != 1 {
            let reason = format!("{word} takes 1 argument, found {}", args.len());
            self.linker.err(span, reason, Some(format!("{word}(id), {word}((id, total))")), Vec::new());
            return ExprKind::None;
        }
        let of = Box::new(args.remove(0));
        if word == "ok" { ExprKind::Ok(of) } else { ExprKind::Err(of) }
    }

    // What a call is given, with each name resolved.
    fn given(&mut self, args: &mut Vec<Expr>) -> Vec<Expr> {
        let mut args = std::mem::take(args);
        for arg in &mut args {
            self.expr(arg);
        }
        args
    }

    // An expression, with each name resolved: the names it holds here, and then its children.
    // What `members` of `p.members` names: a relation of this file, one it imports by its name, or the one of that name of
    // a module it imports.
    fn relation(&mut self, name: &str, span: &Span) -> String {
        let given = (self.aliases.iter()).find(|(_, path, _)| {
            (self.exports.get(path)).and_then(|theirs| get(theirs, name)).is_some_and(|one| one.kind == "relation")
        });
        match given {
            Some((alias, _, _)) if !self.names.has(name) => {
                self.through(alias, name, span).unwrap_or_else(|| name.to_string())
            }
            _ => self.plain(name, span),
        }
    }

    // What `a.name(...)` is when it is not a method of `a`: a tag by its enum, a text of the translations, what an
    // interface asks of a kind, `Shape.area(x)`, or the exported `place` of the module `orders`, `orders.place(3)`.
    fn not_a_method(
        &mut self,
        recv: &Expr,
        name: &str,
        args: &mut Vec<Expr>,
        (as_, in_): (&mut Option<As>, &mut Option<Box<Expr>>),
        span: &Span,
    ) -> Option<ExprKind> {
        if let Some(tag) = self.tag_by_enum(recv, name, span) {
            return Some(ExprKind::Tag { name: tag, args: self.given(args) });
        }
        let asked = self.asked(recv, name, span);
        let module = match &recv.kind {
            ExprKind::Name(root) if asked.is_none() && root == "t" && self.texts.is_some() => {
                let args = self.given(args);
                return Some(self.phrase(name, args, span));
            }
            ExprKind::Name(root) if asked.is_none() && self.is_module(root) => Some(root),
            _ => None,
        };
        if asked.is_none() && module.is_none() {
            return None;
        }
        let tag = as_.is_none() && in_.is_none() && module.is_some_and(|root| self.is_tag(&format!("{root}.{name}")));
        let name = asked.or_else(|| self.through(module?, name, span)).unwrap_or_else(|| name.to_string());
        let (args, as_, mut in_) = (self.given(args), as_.take(), in_.take());
        if let Some(place) = &mut in_ {
            self.expr(place);
        }
        Some(if tag { ExprKind::Tag { name, args } } else { ExprKind::Call { name, args, as_, in_ } })
    }

    fn expr(&mut self, e: &mut Expr) {
        let span = e.span.clone();
        match &mut e.kind {
            ExprKind::Name(name) => {
                let name = std::mem::take(name);
                self.covered(&name, &span);
                e.kind = self.named(&name, &span);
                return;
            }
            // `ok(id)` and `err(why)` make a Result, in a file that has nothing of its own of that name.
            ExprKind::Call { name, args, as_: None, in_: None }
                if matches!(name.as_str(), "ok" | "err") && !self.names.has(name) =>
            {
                let (word, args) = (std::mem::take(name), std::mem::take(args));
                e.kind = self.result(&word, args, &span);
            }
            ExprKind::Call { name, args, as_: None, in_: None } if self.is_tag(name) => {
                let (name, args) = (std::mem::take(name), std::mem::take(args));
                e.kind = ExprKind::Tag { name: self.reference(&name, &span), args };
            }
            ExprKind::Call { name, .. } | ExprKind::Is { pattern: Pattern::Tag(name, _), .. } => {
                self.covered(&name.clone(), &span);
                *name = self.reference(&name.clone(), &span);
            }
            ExprKind::Preview { name, .. } | ExprKind::Record { name, .. } => {
                *name = self.reference(&name.clone(), &span);
            }
            ExprKind::Asked(asked) => asked.system = self.reference(&asked.system.clone(), &span),
            ExprKind::Pending { name, .. } => *name = self.call_asked("pending", name, &span),
            ExprKind::Refusal { name, .. } => *name = self.call_asked("refusal", name, &span),
            ExprKind::Field { a, name, .. } => {
                if let Some(pure) = self.asked(a, name, &span) {
                    e.kind = named_pure(pure, &span);
                    return;
                }
                if let Some(tag) = self.tag_by_enum(a, name, &span) {
                    e.kind = ExprKind::Name(tag);
                    return;
                }
                if let ExprKind::Name(root) = &a.kind {
                    if root == "t" && self.texts.is_some() {
                        e.kind = self.phrase(&name.clone(), Vec::new(), &span);
                        return;
                    }
                    // `orders.total` is the exported `total` of the module `orders`.
                    if self.is_module(root) {
                        e.kind = self.member(&root.clone(), &name.clone(), &span);
                        return;
                    }
                }
            }
            ExprKind::Method { recv, name, args, kind, as_, in_, purpose, .. } => {
                if let Some(made) = self.not_a_method(recv, name, args, (as_, in_), &span) {
                    e.kind = made;
                    return;
                }
                self.method(name);
                if let Some(kind) = kind {
                    self.ty(kind);
                }
                if let Some(purpose) = purpose {
                    purpose.name = self.purpose_ref(&purpose.name.clone(), &purpose.span.clone());
                }
            }
            ExprKind::Lambda(it) => {
                for ty in it.params.iter_mut().filter_map(|param| param.ty.as_mut()) {
                    self.ty(ty);
                }
            }
            ExprKind::Block(lines) => each_stmt_mut(lines, &mut |line| {
                if let Some(ty) = line.said_kind_mut() {
                    self.ty(ty);
                }
                for shape in line_shapes_mut(line) {
                    self.shape(shape);
                }
            }),
            ExprKind::Related { relation, roles, .. } => {
                *relation = self.relation(relation, &span);
                for role in roles.iter_mut().flatten() {
                    *role = self.reference(&role.clone(), &span);
                }
            }
            _ => {}
        }
        for shape in shapes_mut(e) {
            self.shape(shape);
        }
        for child in children_mut(e) {
            self.expr(child);
        }
    }

    fn action(&mut self, action: &mut Action) {
        if let Action::Call { name, span, .. } | Action::Go { name, span, .. } = action {
            *name = self.reference(&name.clone(), &span.clone());
        }
    }

    // A node of a screen, with each name resolved: the names it holds here, its expressions, and the nodes it holds.
    // `loops` are the names of the view and of the rows of the `for`s above, each a value and not a flow.
    fn ui(&mut self, node: &mut Ui, loops: &BTreeSet<String>) {
        let span = node.span.clone();
        let mut inside = loops.clone();
        match &mut node.kind {
            UiKind::For { head, .. } => {
                // `for tag in row.tags`, with `row` the row of a `for` above, and `for entry in prices.entries()` or
                // `for entry in shop.prices.entries()`, of a value of the program or of a module, walk a value and not a
                // flow, which a module holds itself.
                let (root, inner) = head.flow.split_once('.').unwrap_or((&head.flow, ""));
                if loops.contains(root) || (!inner.is_empty() && self.names.has(root)) || inner.contains('.') {
                    head.flow.clear();
                    head.args.clear();
                } else if !head.flow.is_empty() {
                    head.source = None;
                    head.flow = self.reference(&head.flow.clone(), &span);
                }
                head.shape.iter_mut().for_each(|shape| self.shape(shape));
                inside.insert(head.item.clone());
            }
            UiKind::Component { name, .. } => *name = self.reference(&name.clone(), &span),
            UiKind::El(el) => {
                if let Some(scroll) = &mut el.scroll {
                    *scroll = self.reference(&scroll.clone(), &span);
                }
            }
            _ => {}
        }
        for action in ui_actions_mut(node) {
            self.action(action);
        }
        for e in ui_exprs_mut(node) {
            self.expr(e);
        }
        for inner in inner_uis_mut(node) {
            self.uis(inner, &inside);
        }
    }

    fn uis(&mut self, nodes: &mut [Ui], loops: &BTreeSet<String>) {
        for node in nodes {
            self.ui(node, loops);
        }
    }
}

// A pure read as a value, `rows.filter(is_open)`: the function that calls it. No local hides the name of a pure of its
// own file, and one of another file may have the name of a pure of the entry, so which of the two a name is, is told here
// alone. What the function is given is written once every pure is known (`functions.rs`).
fn named_pure(name: String, span: &Span) -> ExprKind {
    let call = ExprKind::Call { name, args: Vec::new(), as_: None, in_: None };
    ExprKind::Lambda(Box::new(Lambda { params: Vec::new(), body: Expr::new(span.clone(), call) }))
}
