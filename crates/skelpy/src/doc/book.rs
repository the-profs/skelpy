//! What the pages of `skelpy doc` say: each file of a program as a page, with its declarations, what the comment above
//! each says, what the compiler knows of it, and the tests that name it. Of a package, what it gives and no more: the
//! one that is documented, and each one that a program uses.

use super::code::{Code, Names};
use super::comment::{Block, Part, blocks, first_sentence};
use crate::check::{entry_in, folder_of};
use crate::map::{Fact, effect_facts, field_text, program_map, screen_facts, state_facts};
use crate::written::{all_lines, comment, own_lines};
use skelpy_core::check::modules::{Unit, canonical};
use skelpy_core::check::names::declared_name;
use skelpy_core::check::program::Program;
use skelpy_core::errors::suggest::nearest_in_modules;
use skelpy_core::package::Failure;
use skelpy_core::package::manifest::{FRONT, Manifest};
use skelpy_core::package::read::{Reading, manifest_in, read_all_units, resolve_as_written};
use skelpy_core::syntax::ast::{Item, ItemKind, Param};
use skelpy_core::syntax::parser::item_kind;
use skelpy_core::syntax::show::{show_expr, show_param, show_type};
use skelpy_core::text::{order, own_name};
use skelpy_core::value::json::Json;
use skelpy_runtime::disk::DiskTree;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

/// The page of the screens and the components of a program, which no module is named as.
pub const VIEWS: &str = "screens-and-components";

/// The most lines of a test that is shown whole beside what it names.
const EXAMPLE_LINES: usize = 24;

/// What the pages say.
pub struct Book {
    /// The name of the program or the package.
    pub title: String,
    /// Whether it is a package's.
    pub package: bool,
    /// A page for each file, the program's own first.
    pub pages: Vec<Page>,
    /// What the compiler makes sure of, as the map says it.
    pub guarantees: Vec<String>,
    /// Each name that a comment says and that is not there, with its place.
    pub lost: Vec<String>,
    /// The names of each file, which its declarations are written with.
    pub names: Vec<Names>,
    places: HashMap<String, Place>,
}

/// Where a declaration is: its page, and its place on it.
#[derive(Clone)]
pub struct Place {
    /// The name of the page.
    pub page: String,
    /// Its place there, empty for the page itself.
    pub anchor: String,
}

/// What a page is of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Of {
    /// A module of the program, or of the package.
    Module,
    /// The screens and the components of the program.
    Views,
    /// A package that the program uses, or a module of it.
    Used,
}

/// A page.
pub struct Page {
    /// What it is of.
    pub of: Of,
    /// Its name among the pages: the module's, empty for the program's own file.
    pub name: String,
    /// What it is called.
    pub title: String,
    /// The file it is of, when it is of one.
    pub file: Option<String>,
    /// What the first comment of the file says.
    pub said: String,
    /// The declarations, in the order of the file.
    pub declared: Vec<Declared>,
    /// The tests, and the benches.
    pub tests: Vec<Tested>,
    names: usize,
}

/// A declaration.
pub struct Declared {
    /// Its name in the whole program, `orders.place`.
    pub whole: String,
    /// Its name in its file.
    pub name: String,
    /// Its kind, `effect`.
    pub kind: &'static str,
    /// Its place on the page.
    pub anchor: String,
    /// Whether its file exports it.
    pub exported: bool,
    /// What the comment above it says.
    pub said: String,
    /// Its signature.
    pub head: String,
    /// All of it, as it is written, when the signature is not.
    pub source: Option<String>,
    /// Its file.
    pub file: String,
    /// The line it starts on.
    pub line: u32,
    /// What the compiler knows of it.
    pub facts: Vec<(String, String)>,
    /// The tests that name it.
    pub tests: Vec<At>,
    /// The names of its file.
    pub names: usize,
}

/// A test, or a bench.
pub struct Tested {
    /// Its name.
    pub name: String,
    /// Whether it is a bench.
    pub bench: bool,
    /// What the comment above it says.
    pub said: String,
    /// All of it, as it is written.
    pub source: String,
    /// Its file.
    pub file: String,
    /// The line it starts on.
    pub line: u32,
}

/// Where a test is: which of the pages, and which of its tests, from 0.
pub type At = (usize, usize);

/// Why a name was not found.
pub struct Unfound(pub String);

/// What was found by a name.
pub struct Found<'b> {
    book: &'b Book,
    declared: Vec<&'b Declared>,
    pages: Vec<&'b Page>,
}

/// The pages of the program or the package that a file is the first of, read as `skelpy check` reads it; or why it does
/// not compile, with what was read, which its mistakes are shown with.
///
/// # Errors
///
/// A file that could not be read.
pub fn read_book(file: &str) -> Result<(String, Result<Book, Failure>, Reading), String> {
    let tree = DiskTree::new(folder_of(file));
    let (source, entry) = entry_in(&tree, file)?;
    let (read, reading) = resolve_as_written(&source, &tree, &entry, true);
    let book = read.and_then(|(prog, _)| {
        let units = read_all_units(&source, &tree, &entry, true)?;
        let manifest = manifest_in(&tree)?;
        let named = manifest.as_ref().map(|manifest| manifest.name.clone()).filter(|name| !name.is_empty());
        let title = named.unwrap_or_else(|| entry.strip_suffix(".sky").unwrap_or(&entry).to_string());
        // The front of a package is the file of its folder that no program is.
        let package = manifest.filter(|manifest| manifest.main.is_none() && entry == FRONT);
        Ok(Reader { prog: &prog, source: &source, entry: &entry, reading: &reading }.book(
            title,
            package.as_ref(),
            &units,
        ))
    });
    Ok((source, book, reading))
}

// What a book is made of.
struct Reader<'a> {
    prog: &'a Program,
    source: &'a str,
    entry: &'a str,
    reading: &'a Reading,
}

// What the compiler knows of each declaration, by its name in the whole program.
type Facts = HashMap<String, Vec<(String, String)>>;

impl Reader<'_> {
    fn book(&self, title: String, package: Option<&Manifest>, units: &[Unit]) -> Book {
        let map = program_map(self.prog);
        let mut facts = self.facts(&map);
        let internal = package.and_then(|manifest| manifest.internal.clone()).unwrap_or_default();
        let views: Vec<&str> = units.iter().filter(|unit| unit.view && unit.pkg.is_none()).map(view_name).collect();
        let tags = tags(units);
        let mut pages: Vec<Page> = Vec::new();
        let mut names: Vec<Names> = Vec::new();
        // Every declaration, those of a package that it does not give too: a comment may name them.
        let mut declared: HashSet<String> = tags.keys().cloned().collect();
        let modules: HashSet<String> = units.iter().filter(|unit| !unit.view).map(|unit| unit.path.clone()).collect();
        for unit in units {
            declared.extend(
                unit.items.iter().filter_map(|item| Some(canonical(place_of(unit), declared_name(&item.kind)?))),
            );
            let icon = unit.file.as_ref().is_some_and(|file| file.ends_with(".svg"));
            if icon || unit.internal || unit.pkg.is_none() && internal.contains(&format!("{}.sky", unit.path)) {
                continue;
            }
            names.push(self.names_of(unit, &views, &tags));
            let (of, name) = match (&unit.pkg, unit.view) {
                (Some(pkg), true) => (Of::Used, pkg.clone()),
                (Some(_), false) => (Of::Used, unit.path.clone()),
                (None, true) if package.is_some() => (Of::Module, String::new()),
                (None, true) => (Of::Views, VIEWS.to_string()),
                (None, false) => (Of::Module, unit.path.clone()),
            };
            let at = pages.iter().position(|page| page.name == name).unwrap_or_else(|| {
                let title = match of {
                    Of::Views => "Screens and components".to_string(),
                    Of::Module if name.is_empty() => title.clone(),
                    Of::Module if package.is_some() => canonical(&title, &name),
                    _ => name.clone(),
                };
                let names = names.len() - 1;
                let (declared, tests) = (Vec::new(), Vec::new());
                pages.push(Page { of, name, title, file: None, said: String::new(), declared, tests, names });
                pages.len() - 1
            });
            self.add(unit, names.len() - 1, &mut pages[at], &mut facts);
        }
        pages.sort_by(|a, b| (a.of as u8).cmp(&(b.of as u8)).then_with(|| order(&a.name, &b.name)));
        for page in &mut pages {
            if page.of == Of::Used || package.is_some() {
                given(page, &names);
            }
            // What a window opens first is first.
            if page.of == Of::Views {
                page.declared.sort_by_key(|one| (one.kind != "screen", one.name.clone()));
            }
            anchor(&mut page.declared);
        }
        tie_tests(&mut pages, &names);
        let mut places = HashMap::new();
        for page in &pages {
            places.insert(page.name.clone(), Place { page: page.name.clone(), anchor: String::new() });
        }
        for page in &pages {
            for one in &page.declared {
                places.insert(one.whole.clone(), Place { page: page.name.clone(), anchor: one.anchor.clone() });
            }
        }
        let guarantees =
            if package.is_some() { Vec::new() } else { map.guarantees.into_iter().map(|one| one.text).collect() };
        let mut book = Book { title, package: package.is_some(), pages, guarantees, lost: Vec::new(), names, places };
        book.lost = book.lost_names(&declared, &modules);
        book
    }

    // The lines of a file, by the name its places carry.
    fn lines(&self, file: Option<&str>) -> Vec<&str> {
        file.map_or(self.source, |file| self.reading.source(file).unwrap_or_default()).split('\n').collect()
    }

    // Puts what a file declares on its page, and its tests.
    fn add(&self, unit: &Unit, names: usize, page: &mut Page, facts: &mut Facts) {
        let own: Option<&str> = unit.file.as_deref().or_else(|| unit.items.iter().find_map(|item| item.span.file()));
        // The tests of a module may be in a file beside it.
        let own = own.filter(|file| !file.ends_with(".test.sky"));
        let lines = self.lines(own);
        if !unit.view {
            page.names = names;
            page.file = Some(own.unwrap_or(self.entry).to_string());
            page.said = said_of_file(&lines, &unit.items);
        }
        let beside: Option<String> = unit
            .items
            .iter()
            .filter_map(|item| item.span.file())
            .find(|file| file.ends_with(".test.sky"))
            .map(str::to_string);
        let test_lines = self.lines(beside.as_deref());
        for item in &unit.items {
            let in_tests = item.span.file().is_some() && item.span.file() == beside.as_deref();
            let (lines, file) = if in_tests { (&test_lines, beside.as_deref()) } else { (&lines, own) };
            let file = file.unwrap_or(self.entry).to_string();
            let (first, last) = own_lines(item);
            let above = all_lines(lines, item).0;
            let said: Vec<&str> = lines[above..first].iter().filter_map(|line| comment(line)).collect();
            let said = if unit.view { said_of_view(&lines.join("\n")) } else { said.join("\n") };
            let line = item.lines.first;
            let source = plain(&lines[first..=last]);
            if let ItemKind::Test(test) = &item.kind {
                page.tests.push(Tested { name: test.name.clone(), bench: test.bench, said, source, file, line });
                continue;
            }
            if in_tests || !shown(item, unit) {
                continue;
            }
            let kind = item_kind(&item.kind);
            let name = name_of(&item.kind);
            let whole = canonical(place_of(unit), &name);
            let head = head_of(&item.kind, &source);
            let is_whole = unit.view || head == source;
            page.declared.push(Declared {
                facts: facts.remove(&whole).unwrap_or_default(),
                whole,
                name,
                kind,
                anchor: String::new(),
                exported: item.exported,
                said,
                head,
                source: (!is_whole).then_some(source),
                file,
                line,
                tests: Vec::new(),
                names,
            });
        }
    }

    // The names that a file has: its own, those it brings, and the views, which are names of the whole program.
    fn names_of(&self, unit: &Unit, views: &[&str], tags: &HashMap<String, String>) -> Names {
        let mut names = Names::default();
        for view in views {
            names.each.insert((*view).to_string(), (*view).to_string());
        }
        let first = unit.items.iter().find(|item| !item.kind.brings()).map(|item| item.span.file().map(str::to_string));
        if let Some(brought) = first.and_then(|file| self.prog.brought.get(&file)) {
            for (whole, name) in &brought.names {
                names.each.insert(name.clone(), tags.get(whole).unwrap_or(whole).clone());
            }
            names.modules.extend(brought.modules.iter().cloned());
        }
        for item in &unit.items {
            // What a person's data is kept for has names of its own.
            if let Some(name) = declared_name(&item.kind).filter(|_| !matches!(item.kind, ItemKind::Purpose(_))) {
                let whole = canonical(place_of(unit), name);
                if let ItemKind::Enum(one) = &item.kind {
                    for tag in one.names().filter(|tag| tags.contains_key(&canonical(&unit.path, tag))) {
                        names.each.insert(tag.to_string(), whole.clone());
                    }
                }
                names.each.insert(name.to_string(), whole);
            }
        }
        names
    }

    fn facts(&self, map: &crate::map::ProgramMap) -> Facts {
        let said =
            |facts: Vec<Fact>| facts.into_iter().map(|fact| (fact.of.to_string(), fact.said)).collect::<Vec<_>>();
        let mut out: Facts = HashMap::new();
        for effect in &map.effects {
            out.insert(effect.name.clone(), said(effect_facts(effect)));
        }
        for item in &map.state {
            out.insert(item.name.clone(), said(state_facts(item)));
        }
        for screen in &map.screens {
            let open = ("open to".to_string(), screen.allow.clone());
            out.insert(screen.name.clone(), std::iter::once(open).chain(said(screen_facts(screen))).collect());
        }
        for pure in map.pures.iter().filter(|pure| !pure.read_by.is_empty()) {
            out.insert(pure.name.clone(), vec![("read by".to_string(), pure.read_by.join("; "))]);
        }
        // Who sees a record is said where a window does, or where some of it is a person's.
        for field in map.fields.iter().filter(|field| field.personal.is_some() || !field.seen.is_empty()) {
            if let Some((record, name)) = field.name.rsplit_once('.') {
                out.entry(record.to_string()).or_default().push((name.to_string(), field_text(field)));
            }
        }
        let mut has: Vec<(&str, &str)> = Vec::new();
        for item in &self.prog.items {
            if let ItemKind::Implement(one) = &item.kind {
                has.push((&one.of.name, &one.interface.name));
            }
        }
        let mut tied: Vec<(&str, &str, Vec<&str>)> = Vec::new();
        for (kind, interface) in has {
            for (of, label, other) in [(kind, "has", interface), (interface, "had by", kind)] {
                match tied.iter_mut().find(|one| (one.0, one.1) == (of, label)) {
                    Some(one) => one.2.push(other),
                    None => tied.push((of, label, vec![other])),
                }
            }
        }
        for (of, label, others) in tied {
            out.entry(of.to_string()).or_default().push((label.to_string(), others.join("; ")));
        }
        out
    }
}

// The module that a declaration of a file is named with: a view is named as the program's own file names its own.
fn place_of(unit: &Unit) -> &str {
    if unit.view { unit.pkg.as_deref().unwrap_or_default() } else { &unit.path }
}

fn view_name(unit: &Unit) -> &str {
    own_name(&unit.path)
}

// The enum of each tag that is a name by itself, by the names of both in the whole program.
fn tags(units: &[Unit]) -> HashMap<String, String> {
    let of = |unit: &Unit| {
        let tags = skelpy_core::check::modules::tags_alone(&unit.items);
        let whole = |(tag, of): (&str, &str)| (canonical(&unit.path, tag), canonical(&unit.path, of));
        tags.into_iter().map(whole).collect::<Vec<_>>()
    };
    units.iter().filter(|unit| !unit.view).flat_map(of).collect()
}

// Whether a declaration is one that a page says. What an older log or an older version of the language needs is not, nor
// what a view brings for itself.
fn shown(item: &Item, unit: &Unit) -> bool {
    match &item.kind {
        ItemKind::Screen(_) | ItemKind::Component(_) => true,
        ItemKind::Shared(_)
        | ItemKind::Record(_)
        | ItemKind::Purpose(_)
        | ItemKind::View(_)
        | ItemKind::Message(_)
        | ItemKind::Pure(_)
        | ItemKind::Interface(_)
        | ItemKind::Implement(_)
        | ItemKind::Effect(_)
        | ItemKind::Tenant { .. }
        | ItemKind::Relation { .. }
        | ItemKind::Flow(_)
        | ItemKind::Enum(_)
        | ItemKind::Every(_)
        | ItemKind::Secret(_)
        | ItemKind::Gate(_)
        | ItemKind::Invariant(_)
        | ItemKind::LogKeep(_) => !unit.view,
        _ => false,
    }
}

// What a declaration is called on its page, one that has no name by what it is.
fn name_of(item: &ItemKind) -> String {
    match item {
        ItemKind::Implement(one) => format!("{} for {}", one.interface.name, show_type(&one.of)),
        ItemKind::Every(one) => format!("every {}", one.name),
        item => declared_name(item).map_or_else(|| item_kind(item).to_string(), str::to_string),
    }
}

// The signature of a declaration: a pure and an effect up to their body, a value up to what it starts as when that is
// of several lines, a view by what it takes, and any other whole.
fn head_of(item: &ItemKind, source: &str) -> String {
    let params = |params: &[Param]| params.iter().map(show_param).collect::<Vec<_>>().join(", ");
    match item {
        ItemKind::Pure(_) | ItemKind::Effect(_) => Code::read(source, false).until("{"),
        ItemKind::Shared(_) if source.contains('\n') => Code::read(source, false).until("="),
        ItemKind::Component(one) => format!("component {}({})", one.name, params(&one.params)),
        ItemKind::Screen(one) => {
            let allow = one.allow.as_ref().map(|allow| format!("\n  allow {}", show_expr(allow))).unwrap_or_default();
            let outside = if one.outside { "\n  outside tenant" } else { "" };
            format!("screen {}({}){allow}{outside}", one.name, params(&one.params))
        }
        _ => source.to_string(),
    }
}

// The lines of a declaration, those after the first as far in as they are from it.
fn plain(lines: &[&str]) -> String {
    let indent = lines.first().map_or(0, |line| line.len() - line.trim_start().len());
    let line = |line: &&str| {
        let spaces = line.len() - line.trim_start().len();
        line[spaces.min(indent)..].trim_end().to_string()
    };
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

// What a module says of itself: its first comment, when a blank line or what it brings follows, and no declaration that
// the comment is of.
fn said_of_file(lines: &[&str], items: &[Item]) -> String {
    let start = lines.iter().position(|line| !line.trim().is_empty()).unwrap_or(0);
    let said: Vec<&str> = lines[start..].iter().map_while(|line| comment(line)).collect();
    let next = start + said.len();
    let declares = |item: &Item| {
        !item.kind.brings()
            && own_lines(item).0 == next
            && item.span.file().is_none_or(|file| !file.ends_with(".test.sky"))
    };
    if items.iter().any(declares) { String::new() } else { said.join("\n") }
}

// What a view says of itself: the comment of its markup that it starts with.
fn said_of_view(text: &str) -> String {
    let said = text.trim_start().strip_prefix("<!--").and_then(|rest| rest.split_once("-->"));
    said.map(|(said, _)| said.trim().lines().map(str::trim).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

// Leaves on the page of a package what it gives: what it exports, how its kinds have interfaces, and the kinds that
// those are written with, which a program has values of.
fn given(page: &mut Page, names: &[Names]) {
    let mut gives: HashSet<String> = HashSet::new();
    let mut left: VecDeque<&Declared> =
        page.declared.iter().filter(|one| one.exported || one.kind == "implement").collect();
    while let Some(one) = left.pop_front() {
        if !gives.insert(one.whole.clone()) {
            continue;
        }
        let written_with = names[one.names].in_code(&one.code());
        let is_kind = |other: &&Declared| matches!(other.kind, "record" | "enum" | "interface");
        left.extend(page.declared.iter().filter(is_kind).filter(|other| written_with.contains(&other.whole)));
    }
    page.declared.retain(|one| gives.contains(&one.whole));
}

// Gives each declaration of a page its place there: its name, with its kind when the name is not one that code writes,
// and a number when more than one is called so.
fn anchor(declared: &mut [Declared]) {
    let mut taken: HashSet<String> = HashSet::new();
    for one in declared {
        let own = matches!(one.kind, "every" | "invariant" | "tenant" | "log keep" | "purpose" | "implement");
        let plain = |text: &str| {
            let sign = |ch: char| if ch.is_ascii_alphanumeric() || ch == '_' { ch } else { '-' };
            text.chars().map(sign).collect::<String>().trim_matches('-').to_string()
        };
        let base = match one.name.starts_with(one.kind) {
            true if own => plain(&one.name),
            false if own => format!("{}-{}", plain(one.kind), plain(&one.name)),
            _ => one.name.clone(),
        };
        let free = |anchor: &String| !taken.contains(anchor);
        let numbered = (2..).map(|n| format!("{base}-{n}"));
        let found = std::iter::once(base.clone()).chain(numbered).find(free).unwrap_or(base);
        taken.insert(found.clone());
        one.anchor = found;
    }
}

// Ties each declaration to the tests that name it.
fn tie_tests(pages: &mut [Page], names: &[Names]) {
    let mut tests: HashMap<String, Vec<At>> = HashMap::new();
    for (at, page) in pages.iter().enumerate() {
        for (n, test) in page.tests.iter().enumerate() {
            let words: BTreeSet<String> = names[page.names].in_code(&Code::read(&test.source, false));
            for whole in words {
                tests.entry(whole).or_default().push((at, n));
            }
        }
    }
    for one in pages.iter_mut().flat_map(|page| &mut page.declared) {
        one.tests = tests.get(&one.whole).cloned().unwrap_or_default();
    }
}

fn is_path(code: &str) -> bool {
    let word = |part: &str| {
        part.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
            && part.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    };
    code.split('.').all(word)
}

impl Declared {
    /// Its signature as code.
    pub fn code(&self) -> Code {
        let only_kinds = matches!(self.kind, "record" | "view" | "message" | "enum" | "interface");
        Code::read(&self.head, only_kinds)
    }

    fn json(&self, book: &Book) -> Json {
        let text = |text: &str| Json::Text(text.to_string());
        let facts = self
            .facts
            .iter()
            .map(|(of, said)| (of.clone(), if said.is_empty() { Json::Bool(true) } else { Json::Text(said.clone()) }));
        let tests = self.tests.iter().map(|at| text(&book.test(*at).name));
        Json::Object(vec![
            ("name".into(), text(&self.whole)),
            ("kind".into(), text(self.kind)),
            ("exported".into(), Json::Bool(self.exported)),
            ("signature".into(), text(&self.head)),
            ("says".into(), text(&self.said)),
            ("facts".into(), Json::Object(facts.collect())),
            ("tests".into(), Json::List(tests.collect())),
            ("file".into(), text(&self.file)),
            ("line".into(), Json::Int(i64::from(self.line))),
            ("source".into(), text(self.source.as_ref().unwrap_or(&self.head))),
        ])
    }

    fn text(&self, book: &Book) -> String {
        let mut out = format!("{}\n{}:{}", self.head, self.file, self.line);
        if !self.said.is_empty() {
            let _ = write!(out, "\n\n{}", self.said);
        }
        if !self.facts.is_empty() {
            out.push('\n');
        }
        for (of, said) in &self.facts {
            let _ = if said.is_empty() { write!(out, "\n- {of}") } else { write!(out, "\n- {of}: {said}") };
        }
        let example = book.example(self);
        if let Some(at) = example {
            let _ = write!(out, "\n\n{}", book.test(at).source);
        }
        let others: Vec<&At> = self.tests.iter().filter(|at| Some(**at) != example).collect();
        if !others.is_empty() {
            let also = if example.is_some() { "It is named too in" } else { "It is named in" };
            let _ = write!(out, "\n\n{also}:");
            for at in others {
                let _ = write!(out, "\n- {}", book.test(*at).name);
            }
        }
        out
    }

    // What it is, on one line of a list.
    fn listed(&self) -> String {
        let first = if self.head.contains('\n') {
            Code::read(&self.code().until("{"), false).on_a_line()
        } else {
            self.head.clone()
        };
        let says = first_sentence(&self.said);
        if says.is_empty() { format!("- {first}") } else { format!("- {first}: {says}") }
    }
}

impl Page {
    fn json(&self, book: &Book) -> Json {
        let text = |text: &str| Json::Text(text.to_string());
        let tested = |one: &Tested| {
            Json::Object(vec![
                ("name".into(), text(&one.name)),
                ("kind".into(), text(if one.bench { "bench" } else { "test" })),
                ("says".into(), text(&one.said)),
                ("file".into(), text(&one.file)),
                ("line".into(), Json::Int(i64::from(one.line))),
                ("source".into(), text(&one.source)),
            ])
        };
        Json::Object(vec![
            ("name".into(), text(&self.title)),
            ("file".into(), self.file.as_ref().map_or(Json::Null, |file| text(file))),
            ("used".into(), Json::Bool(self.of == Of::Used)),
            ("says".into(), text(&self.said)),
            ("declarations".into(), Json::List(self.declared.iter().map(|one| one.json(book)).collect())),
            ("tests".into(), Json::List(self.tests.iter().map(tested).collect())),
        ])
    }

    fn text(&self) -> String {
        let mut out = self.title.clone();
        if let Some(file) = &self.file {
            let _ = write!(out, "\n{file}");
        }
        if !self.said.is_empty() {
            let _ = write!(out, "\n\n{}", self.said);
        }
        if !self.declared.is_empty() {
            let _ = write!(out, "\n\n{}", self.declared.iter().map(Declared::listed).collect::<Vec<_>>().join("\n"));
        }
        out
    }
}

impl Found<'_> {
    /// As data: the declaration, or the module, or a list of them when the name is of more than one.
    pub fn json(&self) -> Json {
        let declared = self.declared.iter().map(|one| one.json(self.book));
        let mut all: Vec<Json> = declared.chain(self.pages.iter().map(|page| page.json(self.book))).collect();
        if all.len() == 1 { all.remove(0) } else { Json::List(all) }
    }

    /// As a person reads it on the terminal.
    pub fn text(&self) -> String {
        let declared = self.declared.iter().map(|one| one.text(self.book));
        declared.chain(self.pages.iter().map(|page| page.text())).collect::<Vec<_>>().join("\n\n\n")
    }
}

impl Book {
    /// All of it as data.
    pub fn json(&self) -> Json {
        let texts = |all: &[String]| Json::List(all.iter().cloned().map(Json::Text).collect());
        Json::Object(vec![
            ("name".into(), Json::Text(self.title.clone())),
            ("package".into(), Json::Bool(self.package)),
            ("modules".into(), Json::List(self.pages.iter().map(|page| page.json(self)).collect())),
            ("guarantees".into(), texts(&self.guarantees)),
            ("lost".into(), texts(&self.lost)),
        ])
    }

    /// Each file with what it declares, a line for each: what an agent reads first.
    pub fn text(&self) -> String {
        self.pages.iter().map(Page::text).collect::<Vec<_>>().join("\n\n\n")
    }

    /// Where a name of the whole program is on the pages.
    pub fn place(&self, whole: &str) -> Option<&Place> {
        self.places.get(whole)
    }

    /// The names of the file that a page is of.
    pub fn names_on(&self, page: &Page) -> &Names {
        &self.names[page.names]
    }

    /// Where what a comment writes as code is, when it is a name: `place`, `orders.place(...)`.
    pub fn named(&self, names: &Names, code: &str) -> Option<&Place> {
        let end = code.find(['(', '[']).unwrap_or(code.len());
        let path = &code[..end];
        if !is_path(path) {
            return None;
        }
        let parts: Vec<&str> = path.split('.').collect();
        let here = names.path(&parts).and_then(|(whole, _)| self.place(&whole));
        here.or_else(|| (1..=parts.len()).rev().find_map(|n| self.place(&parts[..n].join("."))))
    }

    /// The test that is shown whole with a declaration: the shortest of those that name it, which says the most of it
    /// alone.
    pub fn example(&self, one: &Declared) -> Option<At> {
        let lines = |at: &At| self.test(*at).source.lines().count();
        let tests = one.tests.iter().copied().filter(|at| !self.test(*at).bench && lines(at) <= EXAMPLE_LINES);
        tests.min_by_key(lines)
    }

    /// A test, by where it is.
    pub fn test(&self, (page, test): At) -> &Tested {
        &self.pages[page].tests[test]
    }

    /// What is declared, or a module, by its name in the whole program, or by its own name.
    pub fn find(&self, name: &str) -> Result<Found<'_>, Unfound> {
        // A package says its own names as a program that uses it does.
        let own = name.strip_prefix(&self.title).filter(|_| self.package);
        let own = own.and_then(|rest| if rest.is_empty() { Some(rest) } else { rest.strip_prefix('.') });
        let name = own.unwrap_or(name);
        let all = || self.pages.iter().flat_map(|page| &page.declared);
        let page = |page: &&Page| page.name == name || page.title == name;
        let pages: Vec<&Page> = self.pages.iter().filter(page).collect();
        let mut declared: Vec<&Declared> = all().filter(|one| one.whole == name).collect();
        if declared.is_empty() && pages.is_empty() {
            declared = all().filter(|one| one.name == name).collect();
        }
        if declared.is_empty() && pages.is_empty() {
            let names = all().map(|one| one.whole.as_str()).chain(self.pages.iter().map(|page| page.title.as_str()));
            let near =
                nearest_in_modules(name, names).map(|near| format!("; did you mean {near}?")).unwrap_or_default();
            return Err(Unfound(format!("nothing here is named {name}{near}")));
        }
        Ok(Found { book: self, declared, pages })
    }

    /// Each thing that is exported and that no comment says anything of, with its place.
    pub fn unsaid(&self) -> Vec<String> {
        let own = self.pages.iter().filter(|page| page.of != Of::Used).flat_map(|page| &page.declared);
        own.filter(|one| one.exported && one.said.is_empty())
            .map(|one| format!("{}:{}: no comment says what {} is, and it is exported", one.file, one.line, one.name))
            .collect()
    }

    // The names of a module that a comment says, `orders.plce`, and that are not there. Of any other word nothing says
    // that it is meant to be a name.
    fn lost_names(&self, declared: &HashSet<String>, modules: &HashSet<String>) -> Vec<String> {
        let mut out = Vec::new();
        let mut read = |said: &str, names: &Names, at: &str| {
            for code in codes(said) {
                let parts: Vec<&str> = code.split('.').collect();
                if parts.len() < 2 || !is_path(&code) || matches!(parts[parts.len() - 1], "sky" | "skyview") {
                    continue;
                }
                let through = names.path(&parts).filter(|_| !names.each.contains_key(parts[0])).map(|(whole, _)| whole);
                let whole = (1..parts.len()).rev().find(|n| modules.contains(&parts[..*n].join(".")));
                let whole = whole.filter(|_| !names.each.contains_key(parts[0])).map(|n| parts[..=n].join("."));
                let lost = |name: &Option<String>| {
                    name.as_ref().is_some_and(|name| !declared.contains(name) && !modules.contains(name))
                };
                if lost(&through) || through.is_none() && lost(&whole) {
                    out.push(format!("{at}: a comment names {code}, which is not there"));
                }
            }
        };
        for page in self.pages.iter().filter(|page| page.of != Of::Used) {
            if let Some(file) = &page.file {
                read(&page.said, &self.names[page.names], &format!("{file}:1"));
            }
            for one in &page.declared {
                read(&one.said, &self.names[one.names], &format!("{}:{}", one.file, one.line));
            }
            for test in &page.tests {
                read(&test.said, &self.names[page.names], &format!("{}:{}", test.file, test.line));
            }
        }
        out
    }
}

// What a comment writes as code on a line, ` before it and after it.
fn codes(said: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut read = |parts: Vec<Part>| {
        for part in parts {
            if let Part::Code(code) = part {
                out.push(code);
            }
        }
    };
    for block in blocks(said) {
        match block {
            Block::Lines(parts) => read(parts),
            Block::List { items, .. } => items.into_iter().for_each(&mut read),
            Block::Code { .. } => {}
        }
    }
    out
}
