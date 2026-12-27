//! The names that a comment writes and that are not there: of all that a file says, what its comments say is the one
//! part that the compiler does not hold.

use super::book::{Lost, Of, Page};
use super::code::Names;
use super::comment::codes;
use skelpy_core::check::modules::{Unit, canonical};
use skelpy_core::check::names::declared_name;
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::text::own_name;
use std::collections::{HashMap, HashSet};

/// The endings of files, which a comment names as it does what a module holds: `prices.csv` beside a module `prices`.
const FILES: [&str; 30] = [
    "css", "csv", "db", "gif", "gz", "html", "ico", "jpg", "js", "json", "lock", "log", "md", "mp3", "mp4", "pdf",
    "png", "py", "rs", "sh", "sky", "skyview", "sql", "svg", "toml", "ts", "txt", "xml", "yaml", "zip",
];

/// What there is to name in a program, each by its name in the whole of it.
pub struct Known {
    // Every declaration and every tag, those of a package that it keeps to itself too: a comment may name them.
    declared: HashSet<String>,
    modules: HashSet<String>,
    // What a kind holds by a name: the tags of an enum, the fields of a record, of a view, and of a message, and what
    // the interfaces that it has ask for.
    held: HashMap<String, HashSet<String>>,
}

impl Known {
    pub fn of(prog: &Program, units: &[Unit], tags: &HashMap<String, String>) -> Known {
        let mut declared: HashSet<String> = tags.keys().cloned().collect();
        for unit in units {
            let module = if unit.view { unit.pkg.as_deref().unwrap_or_default() } else { &unit.path };
            let names = unit.items.iter().filter_map(|item| declared_name(&item.kind));
            declared.extend(names.map(|name| canonical(module, name)));
        }
        let modules = units.iter().filter(|unit| !unit.view).map(|unit| unit.path.clone()).collect();
        let mut held: HashMap<String, HashSet<String>> = HashMap::new();
        let mut holds = |of: &str, names: &mut dyn Iterator<Item = &str>| {
            held.entry(of.to_string()).or_default().extend(names.map(|name| own_name(name).to_string()));
        };
        for item in &prog.items {
            match &item.kind {
                ItemKind::Enum(one) => holds(&one.name, &mut one.names()),
                ItemKind::Record(one) => holds(&one.name, &mut one.fields.iter().map(|field| &*field.name)),
                ItemKind::View(one) => {
                    let looked = one.lookups.iter().map(|lookup| &*lookup.name);
                    let owned = one.owned.iter().map(|owned| &*owned.name);
                    holds(&one.name, &mut one.fields.iter().map(|field| &*field.name).chain(looked).chain(owned));
                }
                ItemKind::Message(one) => holds(&one.name, &mut one.fields.iter().map(|field| &*field.name)),
                ItemKind::Interface(one) => holds(&one.name, &mut one.pures.iter().map(|pure| &*pure.name)),
                ItemKind::Implement(one) => {
                    let pures = one.pures.iter().filter_map(|pure| declared_name(&pure.kind));
                    holds(&one.of.name, &mut pures.collect::<Vec<_>>().into_iter());
                }
                _ => {}
            }
        }
        Known { declared, modules, held }
    }

    /// The names that the comments of the pages say and that are not there, each with its place. A package's own files
    /// may name what it gives as a program that uses it does, by the name of the `package` first.
    pub fn lost(&self, pages: &[Page], names: &[Names], package: Option<&str>) -> Vec<Lost> {
        let mut out = Vec::new();
        let mut read = |said: &str, names: &Names, file: &str, from: u32| {
            for code in codes(said) {
                if !self.lacks(names, &code, package) {
                    continue;
                }
                let at = said.lines().position(|line| line.contains(&format!("`{code}"))).unwrap_or(0);
                let line = from + u32::try_from(at).unwrap_or(0);
                let why = format!("a comment names {code}, which is not there");
                out.push(Lost { file: file.to_string(), line, why });
            }
        };
        for page in pages.iter().filter(|page| page.of != Of::Used) {
            if let Some(file) = &page.file {
                read(&page.said, &names[page.names], file, page.said_at);
            }
            for one in &page.declared {
                read(&one.said, &names[one.names], &one.file, one.said_at);
            }
            for test in &page.tests {
                read(&test.said, &names[test.names], &test.file, test.said_at);
            }
        }
        out
    }

    // Whether a piece of code of a comment is a name of a module, `orders.plce`, or of what a kind holds, `Size.Bloc`,
    // that is not there. Of any other nothing says that it is meant to be a name.
    fn lacks(&self, names: &Names, code: &str, package: Option<&str>) -> bool {
        let Some(path) = path_of(code) else { return false };
        let mut parts: Vec<&str> = path.split('.').collect();
        if parts.len() > 2 && Some(parts[0]) == package {
            parts.remove(0);
        }
        let [first, .., last] = parts[..] else { return false };
        let is_there = |whole: &str| self.declared.contains(whole) || self.modules.contains(whole);
        let found = names.path(&parts).or_else(|| {
            let n = (1..parts.len()).rev().find(|n| self.modules.contains(&parts[..*n].join(".")))?;
            Some((names.own(parts[..=n].join(".")), n + 1))
        });
        let Some((whole, said)) = found else { return false };
        if !is_there(&whole) {
            return !FILES.contains(&last);
        }
        let Some(held) = self.held.get(&whole) else { return false };
        // A tag that is a name by itself holds nothing by a name.
        let is_tag = said == 1 && held.contains(first) && first != own_name(&whole);
        !is_tag && parts.get(said).is_some_and(|name| !held.contains(*name))
    }
}

/// The name that a piece of code starts with, when it is one: `place` of `place(...)`, `orders.place`.
pub fn path_of(code: &str) -> Option<&str> {
    let word = |part: &str| {
        part.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
            && part.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    };
    let path = &code[..code.find(['(', '[']).unwrap_or(code.len())];
    path.split('.').all(word).then_some(path)
}
