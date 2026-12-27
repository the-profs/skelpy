//! Makes the pages of `skelpy doc` from the files of a program: what each declares, the comment above it, what the
//! compiler knows of it, and the tests that name it. Of a package, what it gives and no more.

use super::book::{At, Book, Declared, Of, PURPOSE, Page, Place, Tested};
use super::code::{Code, Names};
use super::fact::{HAD_BY, HAS, as_given};
use super::lost::Known;
use crate::check::{entry_in, folder_of};
use crate::map::{Fact, ProgramMap, effect_facts, field_text, program_map, screen_facts, state_facts};
use crate::written::{all_lines, comment, own_lines};
use skelpy_core::check::modules::{Unit, canonical, tags_alone};
use skelpy_core::check::names::declared_name;
use skelpy_core::check::program::Program;
use skelpy_core::package::manifest::{FRONT, Manifest, check_manifest};
use skelpy_core::package::read::{Reading, json_in, manifest_in, read_all_units, resolve_as_written};
use skelpy_core::package::{Failure, Tree};
use skelpy_core::syntax::ast::{Item, ItemKind, Param};
use skelpy_core::syntax::parser::item_kind;
use skelpy_core::syntax::show::{show_expr, show_param, show_type};
use skelpy_core::text::{order, own_name};
use skelpy_runtime::disk::DiskTree;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// The page of the screens and the components of a program, which no module is named as.
const VIEWS: &str = "screens-and-components";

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
        // The front of a package is the file of its folder that no program is.
        let package = manifest.as_ref().is_some_and(|manifest| manifest.main.is_none() && entry == FRONT);
        let reader = Reader { prog: &prog, source: &source, entry: &entry, reading: &reading, package, tree: &tree };
        Ok(reader.book(manifest.as_ref(), &units))
    });
    Ok((source, book, reading))
}

// What a book is made of.
struct Reader<'a> {
    prog: &'a Program,
    source: &'a str,
    entry: &'a str,
    reading: &'a Reading,
    // Whether it is of a package.
    package: bool,
    tree: &'a DiskTree,
}

// What the compiler knows of each declaration, by its name in the whole program.
type Facts = HashMap<String, Vec<(String, String)>>;

// What a file declares, and its tests.
struct Written {
    file: String,
    said: String,
    said_at: u32,
    declared: Vec<Declared>,
    tests: Vec<Tested>,
}

impl Reader<'_> {
    fn book(&self, manifest: Option<&Manifest>, units: &[Unit]) -> Book {
        let title = manifest.map(|manifest| manifest.name.clone()).filter(|name| !name.is_empty());
        let title = title.unwrap_or_else(|| self.entry.strip_suffix(".sky").unwrap_or(self.entry).to_string());
        let internal = manifest.filter(|_| self.package).and_then(|manifest| manifest.internal.clone());
        let internal = internal.unwrap_or_default();
        let map = program_map(self.prog);
        let mut facts = self.facts(&map);
        let views: Vec<&str> = units.iter().filter(|unit| unit.view && unit.pkg.is_none()).map(view_name).collect();
        let tags = tags(units);
        let given = self.given_again(units);
        let again: Arc<HashMap<String, String>> = Arc::new(given.iter().cloned().chain(tags.clone()).collect());
        let known = Known::of(self.prog, units, &tags);
        let mut pages: Vec<Page> = Vec::new();
        let mut names: Vec<Names> = Vec::new();
        // What is written in the files that a package keeps to itself.
        let (mut kept, mut kept_tests) = (Vec::new(), Vec::new());
        for unit in units.iter().filter(|unit| !unit.file.as_ref().is_some_and(|file| file.ends_with(".svg"))) {
            let at = names.len();
            names.push(self.names_of(unit, &views, &tags, &again));
            let written = self.written(unit, at, &mut facts);
            if unit.internal || unit.pkg.is_none() && internal.contains(&format!("{}.sky", unit.path)) {
                kept.extend(written.declared);
                kept_tests.extend(written.tests);
                continue;
            }
            let page = self.page_of(unit, &title, at, &mut pages);
            if !unit.view {
                page.names = at;
                page.file = Some(written.file);
                (page.said, page.said_at) = (written.said, written.said_at);
                page.again = given.iter().filter(|(name, _)| module_of(name) == unit.path).cloned().collect();
            }
            page.declared.extend(written.declared);
            page.tests.extend(written.tests);
        }
        pages.sort_by(|a, b| (a.of as u8).cmp(&(b.of as u8)).then_with(|| order(&a.name, &b.name)));
        let inside = self.leave_what_is_given(&mut pages, kept, kept_tests, &names);
        for page in &mut pages {
            // What a window opens first is first.
            if page.of == Of::Views {
                page.declared.sort_by_key(|one| (one.kind != "screen", one.name.clone()));
            }
            anchor(&mut page.declared);
        }
        tie_tests(&mut pages, &names);
        let places = places(&pages, &given);
        for page in &mut pages {
            page.again.retain(|(_, own)| !page.declared.iter().any(|one| one.own.as_ref() == Some(own)));
        }
        let guarantees = if self.package {
            Vec::new()
        } else {
            map.guarantees.iter().map(|one| as_given(&one.text, &inside)).collect()
        };
        let version = manifest.filter(|_| self.package).map(|manifest| manifest.version.clone());
        let lost = known.lost(&pages, &names, self.package.then_some(&*title));
        let entry = self.entry.to_string();
        Book { title, entry, version, package: self.package, pages, guarantees, lost, names, places, again }
    }

    // The page that a file is on, made when it is the first of it.
    fn page_of<'p>(&self, unit: &Unit, title: &str, names: usize, pages: &'p mut Vec<Page>) -> &'p mut Page {
        let (of, name) = match (&unit.pkg, unit.view) {
            (Some(pkg), true) => (Of::Used, pkg.clone()),
            (Some(_), false) => (Of::Used, unit.path.clone()),
            (None, true) if self.package => (Of::Module, String::new()),
            (None, true) => (Of::Views, VIEWS.to_string()),
            (None, false) => (Of::Module, unit.path.clone()),
        };
        let at = pages.iter().position(|page| page.name == name).unwrap_or_else(|| {
            let title = match of {
                Of::Views => "Screens and components".to_string(),
                Of::Module if name.is_empty() => title.to_string(),
                Of::Module if self.package => canonical(title, &name),
                _ => name.clone(),
            };
            let version = unit.pkg.as_ref().filter(|pkg| **pkg == name).and_then(|_| self.version_of(unit));
            pages.push(Page {
                of,
                name,
                title,
                version,
                file: None,
                said: String::new(),
                said_at: 1,
                again: Vec::new(),
                declared: Vec::new(),
                tests: Vec::new(),
                names,
            });
            pages.len() - 1
        });
        &mut pages[at]
    }

    // The version of a package that the program uses, as the `sky.json` beside its files says it.
    fn version_of(&self, unit: &Unit) -> Option<String> {
        let (folder, _) = unit.file.as_ref()?.rsplit_once('/')?;
        let manifest = format!("{folder}/sky.json");
        let text = self.tree.read(&manifest).ok()??;
        check_manifest(&json_in(&text, &manifest).ok()?, false).ok().map(|manifest| manifest.version)
    }

    // The file a module is written in, by the name its places carry.
    fn file_of(&self, unit: &Unit) -> String {
        match &unit.file {
            Some(file) => file.clone(),
            None if unit.path.is_empty() => self.entry.to_string(),
            None => format!("{}.sky", unit.path.replace('.', "/")),
        }
    }

    // The lines of a file, by the same name.
    fn lines(&self, file: &str) -> Vec<&str> {
        let source = if file == self.entry { Some(self.source) } else { self.reading.source(file) };
        source.unwrap_or_default().split('\n').collect()
    }

    // What a file declares, and its tests, which may be in a file beside it.
    fn written(&self, unit: &Unit, names: usize, facts: &mut Facts) -> Written {
        let own = self.file_of(unit);
        let lines = self.lines(&own);
        let beside = unit.items.iter().filter_map(|item| item.span.file()).find(|file| file.ends_with(".test.sky"));
        let test_lines = beside.map(|file| self.lines(file)).unwrap_or_default();
        let in_tests = |item: &Item| beside.is_some() && item.span.file() == beside;
        let (said, said_at) = if unit.view { Default::default() } else { said_of_file(&lines, &unit.items) };
        let mut out = Written { file: own.clone(), said, said_at, declared: Vec::new(), tests: Vec::new() };
        for item in &unit.items {
            let (lines, file) =
                if in_tests(item) { (&test_lines, beside.unwrap_or_default()) } else { (&lines, &*own) };
            let source = source_of(lines, item);
            let (said, said_at) = if unit.view {
                said_of_view(lines)
            } else {
                let (above, first) = (all_lines(lines, item).0, own_lines(item).0);
                (said_by(&lines[above..first]), line_number(above))
            };
            let (file, line) = (file.to_string(), item.lines.first);
            if let ItemKind::Test(test) = &item.kind {
                let (name, bench) = (test.name.clone(), test.bench);
                out.tests.push(Tested { name, bench, said, said_at, source, file, line, names });
                continue;
            }
            if in_tests(item) || !shown(item, unit) {
                continue;
            }
            let name = name_of(&item.kind);
            let whole = canonical(place_of(unit), &name);
            let head = head_of(&item.kind, &source);
            let is_whole = unit.view || head == source;
            let own = name_in_code(&item.kind).map(|_| whole.clone());
            out.declared.push(Declared {
                facts: own.as_ref().and_then(|own| facts.remove(own)).unwrap_or_default(),
                kind: item_kind(&item.kind),
                anchor: String::new(),
                // Any page of a program that uses a package may hold its components.
                exported: item.exported || unit.view && (self.package || unit.pkg.is_some()),
                source: (!is_whole).then_some(source),
                tests: Vec::new(),
                ties: self.ties(item),
                own,
                whole,
                name,
                said,
                said_at,
                head,
                file,
                line,
                names,
            });
        }
        out
    }

    // Of how a kind has an interface, the two, by their names in the whole program.
    fn ties(&self, item: &Item) -> Vec<String> {
        let same = |other: &&Item| other.span == item.span && matches!(other.kind, ItemKind::Implement(_));
        match self.prog.items.iter().find(same).map(|item| &item.kind) {
            Some(ItemKind::Implement(one)) => vec![one.interface.name.clone(), one.of.name.clone()],
            _ => Vec::new(),
        }
    }

    // The names that a file has: its own, those it brings, and the views, which are names of the whole program.
    fn names_of(
        &self,
        unit: &Unit,
        views: &[&str],
        tags: &HashMap<String, String>,
        again: &Arc<HashMap<String, String>>,
    ) -> Names {
        let again = again.clone();
        let mut names = Names { module: unit.path.clone(), pkg: unit.pkg.clone(), again, ..Names::default() };
        for view in views {
            names.each.insert((*view).to_string(), (*view).to_string());
        }
        if let Some(brought) = self.brought(unit) {
            for (whole, name) in &brought.names {
                names.each.insert(name.clone(), tags.get(whole).unwrap_or(whole).clone());
            }
            names.modules.extend(brought.modules.iter().cloned());
        }
        for item in &unit.items {
            if let Some(name) = name_in_code(&item.kind) {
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

    // What the imports of a file bring, which is kept by the name that its places carry: none for the program's own.
    fn brought(&self, unit: &Unit) -> Option<&skelpy_core::check::modules::Brought> {
        let file = if unit.path.is_empty() { None } else { Some(self.file_of(unit)) };
        self.prog.brought.get(&file)
    }

    // What each module gives again, `export import billing.invoices { Invoice }`: the name it gives it by, and the one
    // it has where it is written.
    fn given_again(&self, units: &[Unit]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for unit in units.iter().filter(|unit| !unit.view) {
            let Some(brought) = self.brought(unit) else { continue };
            for item in unit.items.iter().filter(|item| item.exported) {
                let ItemKind::Import { names: Some(names), .. } = &item.kind else { continue };
                for one in names {
                    if let Some((own, _)) = brought.names.iter().find(|(_, name)| **name == one.as_) {
                        out.push((canonical(&unit.path, &one.as_), own.clone()));
                    }
                }
            }
        }
        out
    }

    // Leaves on the pages of packages what they give: what they export, a file that is kept inside giving it too, the
    // kinds that those are written with, which a program has values of, and how the kinds that are there have interfaces.
    fn leave_what_is_given(
        &self,
        pages: &mut [Page],
        mut kept: Vec<Declared>,
        tests: Vec<Tested>,
        names: &[Names],
    ) -> HashMap<String, String> {
        let of_packages = |page: &&mut Page| page.of == Of::Used || self.package;
        let mut gives: HashSet<String> = HashSet::new();
        let mut again: HashMap<String, String> = HashMap::new();
        for page in pages.iter_mut().filter(of_packages) {
            for (name, own) in &page.again {
                if let Some(at) = kept.iter().position(|one| one.own.as_ref() == Some(own)) {
                    let one = kept.remove(at).given_as(name);
                    again.insert(own.clone(), name.clone());
                    page.declared.push(one);
                }
            }
            let mut left: VecDeque<usize> = (0..page.declared.len()).filter(|at| page.declared[*at].exported).collect();
            while let Some(at) = left.pop_front() {
                let one = &page.declared[at];
                if !one.own.as_ref().is_some_and(|own| gives.insert(own.clone())) {
                    continue;
                }
                let written_with = names[one.names].in_code(&one.code());
                let is_with = |one: &Declared| {
                    matches!(one.kind, "record" | "enum" | "interface")
                        && one.own.as_ref().is_some_and(|own| written_with.contains(own))
                };
                left.extend((0..page.declared.len()).filter(|at| is_with(&page.declared[*at])));
                while let Some(at) = kept.iter().position(is_with) {
                    left.push_back(page.declared.len());
                    page.declared.push(kept.remove(at));
                }
            }
        }
        // A kind of another package, or of the language, is no less there.
        let own = pages.iter().flat_map(|page| &page.declared).chain(&kept).filter_map(|one| one.own.clone());
        let own: HashSet<String> = own.collect();
        let is_there = |name: &String| gives.contains(name) || !own.contains(name);
        for page in pages.iter_mut().filter(of_packages) {
            page.declared.retain(|one| match &one.own {
                Some(own) => gives.contains(own),
                None => one.kind == "implement" && one.ties.iter().all(is_there),
            });
            for one in &mut page.declared {
                for (_, said) in one.facts.iter_mut().filter(|(of, _)| matches!(&**of, HAS | HAD_BY)) {
                    let there = said.split("; ").filter(|name| is_there(&name.to_string()));
                    *said = there.collect::<Vec<_>>().join("; ");
                }
                one.facts.retain(|(_, said)| !said.is_empty());
            }
        }
        // What is kept inside is said by the name that the package gives it, which is the one that others say.
        for one in pages.iter_mut().flat_map(|page| &mut page.declared) {
            for (_, said) in &mut one.facts {
                *said = as_given(said, &again);
            }
        }
        // A test of a file that is kept inside is an example of what that file gives.
        for test in tests {
            let says = names[test.names].in_code(&Code::read(&test.source, false));
            let is_of =
                |one: &Declared| one.names == test.names && one.own.as_ref().is_some_and(|own| says.contains(own));
            if let Some(page) = pages.iter_mut().find(|page| page.declared.iter().any(is_of)) {
                page.tests.push(test);
            }
        }
        again
    }

    fn facts(&self, map: &ProgramMap) -> Facts {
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
            for (of, label, other) in [(kind, HAS, interface), (interface, HAD_BY, kind)] {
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

// The module that a name of the whole program is of.
fn module_of(whole: &str) -> &str {
    whole.rsplit_once('.').map_or("", |(module, _)| module)
}

// The enum of each tag that is a name by itself, by the names of both in the whole program.
fn tags(units: &[Unit]) -> HashMap<String, String> {
    let of = |unit: &Unit| {
        let whole = |(tag, of): (&str, &str)| (canonical(&unit.path, tag), canonical(&unit.path, of));
        tags_alone(&unit.items).into_iter().map(whole).collect::<Vec<_>>()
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

// The name that code says a declaration by. What a person's data is kept for has names of its own, which nothing else is
// named by, and a job of the clock is named by the effect that it runs.
fn name_in_code(item: &ItemKind) -> Option<&str> {
    declared_name(item).filter(|_| !matches!(item, ItemKind::Purpose(_) | ItemKind::Every(_)))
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

// A declaration as it is written: its lines, as far in as they are from the first.
fn source_of(lines: &[&str], item: &Item) -> String {
    let (first, last) = own_lines(item);
    let indent = lines[first].len() - lines[first].trim_start().len();
    let plain = |line: &&str| {
        let spaces = line.len() - line.trim_start().len();
        line[spaces.min(indent)..].trim_end().to_string()
    };
    lines[first..=last].iter().map(plain).collect::<Vec<_>>().join("\n")
}

// What the lines of a comment say.
fn said_by(lines: &[&str]) -> String {
    lines.iter().filter_map(|line| comment(line)).collect::<Vec<_>>().join("\n")
}

fn line_number(at: usize) -> u32 {
    u32::try_from(at + 1).unwrap_or(u32::MAX)
}

// What a module says of itself, and from which line: its first comment, when a blank line or what it brings follows, and
// no declaration that the comment is of.
fn said_of_file(lines: &[&str], items: &[Item]) -> (String, u32) {
    let start = lines.iter().position(|line| !line.trim().is_empty()).unwrap_or(0);
    let next = start + lines[start..].iter().take_while(|line| comment(line).is_some()).count();
    let declares = |item: &Item| {
        !item.kind.brings()
            && own_lines(item).0 == next
            && item.span.file().is_none_or(|file| !file.ends_with(".test.sky"))
    };
    let said = if items.iter().any(declares) { String::new() } else { said_by(&lines[start..next]) };
    (said, line_number(start))
}

// What a view says of itself, and from which line: the comment of its markup that it starts with.
fn said_of_view(lines: &[&str]) -> (String, u32) {
    let start = lines.iter().position(|line| !line.trim().is_empty()).unwrap_or(0);
    let text = lines[start..].join("\n");
    let Some((said, _)) = text.trim_start().strip_prefix("<!--").and_then(|rest| rest.split_once("-->")) else {
        return Default::default();
    };
    let blank = said.lines().take_while(|line| line.trim().is_empty()).count();
    (said.trim().lines().map(str::trim).collect::<Vec<_>>().join("\n"), line_number(start + blank))
}

// Gives each declaration of a page its place there: its name, with its kind when the name is not one that code writes,
// and a number when more than one is called so.
fn anchor(declared: &mut [Declared]) {
    let mut taken: HashSet<String> = HashSet::new();
    for one in declared {
        let plain = |text: &str| {
            let sign = |ch: char| if ch.is_ascii_alphanumeric() || ch == '_' { ch } else { '-' };
            text.chars().map(sign).collect::<String>().trim_matches('-').to_string()
        };
        let base = match &one.own {
            Some(_) => one.name.clone(),
            None if one.called_by_kind() => plain(&one.name),
            None => format!("{}-{}", plain(one.kind), plain(&one.name)),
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
            let words: BTreeSet<String> = names[test.names].in_code(&Code::read(&test.source, false));
            for whole in words {
                tests.entry(whole).or_default().push((at, n));
            }
        }
    }
    for one in pages.iter_mut().flat_map(|page| &mut page.declared) {
        one.tests = one.own.as_ref().and_then(|own| tests.get(own)).cloned().unwrap_or_default();
    }
}

// Where each name of the whole program is, the ones that a module gives again too.
fn places(pages: &[Page], given: &[(String, String)]) -> HashMap<String, Place> {
    let mut out = HashMap::new();
    for page in pages {
        out.insert(page.name.clone(), Place { page: page.name.clone(), anchor: String::new() });
    }
    for page in pages {
        for one in &page.declared {
            let place = Place { page: page.name.clone(), anchor: one.anchor.clone() };
            // What a person's data is kept for has names of its own, so its place is by its kind too.
            let name = one.own.clone().or_else(|| (one.kind == PURPOSE).then(|| format!("{PURPOSE} {}", one.whole)));
            out.extend(name.map(|name| (name, place)));
        }
    }
    let again: Vec<(String, Place)> =
        given.iter().filter_map(|(name, own)| Some((name.clone(), out.get(own)?.clone()))).collect();
    out.extend(again);
    out
}
