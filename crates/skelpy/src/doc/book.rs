//! What the pages of `skelpy doc` say: each file of a program as a page, with its declarations, what the comment above
//! each says, what the compiler knows of it, and the tests that name it; as text and as data, and how one is found by its
//! name.

use super::code::{Code, Names};
use super::comment::first_sentence;
use super::lost::path_of;
use skelpy_core::errors::suggest::nearest_in_modules;
use skelpy_core::text::own_name;
use skelpy_core::value::json::Json;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

/// The most lines of a test that is shown whole beside what it names.
const EXAMPLE_LINES: usize = 24;

/// What the pages say.
pub struct Book {
    /// The name of the program or the package.
    pub title: String,
    /// The first of its files.
    pub entry: String,
    /// The version of the package.
    pub version: Option<String>,
    /// Whether it is a package's.
    pub package: bool,
    /// A page for each file, the program's own first.
    pub pages: Vec<Page>,
    /// What the compiler makes sure of, as the map says it.
    pub guarantees: Vec<String>,
    /// Each name that a comment says and that is not there.
    pub lost: Vec<Lost>,
    /// The names of each file, which its declarations are written with.
    pub names: Vec<Names>,
    /// Where each name of the whole program is.
    pub places: HashMap<String, Place>,
    /// What a name that a module gives stands for, when it is of another.
    pub again: Arc<HashMap<String, String>>,
}

/// What a comment lacks, or says that is not so, with the line it is at.
pub struct Lost {
    /// The file.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
    /// What is wrong.
    pub why: String,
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
    /// The version of the package it is of, when the program uses it.
    pub version: Option<String>,
    /// The file it is of, when it is of one.
    pub file: Option<String>,
    /// What the first comment of the file says, and the line it starts on.
    pub said: String,
    pub said_at: u32,
    /// What it gives again of other files that have a page: the name it gives it by, and its own.
    pub again: Vec<(String, String)>,
    /// The declarations, in the order of the file.
    pub declared: Vec<Declared>,
    /// The tests, and the benches.
    pub tests: Vec<Tested>,
    /// The names of its file.
    pub names: usize,
}

/// The kind of what a person's data is kept for, whose names are apart from those of the program.
pub const PURPOSE: &str = "purpose";

/// A declaration.
pub struct Declared {
    /// Its name in the whole program, `orders.place`: the one that the module of the page gives it by.
    pub whole: String,
    /// The name it has where it is written, which code says it by; none of one that code does not name, `invariant`.
    pub own: Option<String>,
    /// Its name in its file.
    pub name: String,
    /// Its kind, `effect`.
    pub kind: &'static str,
    /// Its place on the page.
    pub anchor: String,
    /// Whether its file exports it.
    pub exported: bool,
    /// What the comment above it says, and the line that starts on.
    pub said: String,
    pub said_at: u32,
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
    /// Of how a kind has an interface, the interface and the kind.
    pub ties: Vec<String>,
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
    /// What the comment above it says, and the line that starts on.
    pub said: String,
    pub said_at: u32,
    /// All of it, as it is written.
    pub source: String,
    /// Its file.
    pub file: String,
    /// The line it starts on.
    pub line: u32,
    /// The names of its file.
    pub names: usize,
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

impl Declared {
    /// The same, by the name that another module gives it by.
    pub fn given_as(self, whole: &str) -> Declared {
        let name = own_name(whole).to_string();
        let head = self.head.replacen(&format!("{} {}", self.kind, self.name), &format!("{} {name}", self.kind), 1);
        Declared { whole: whole.to_string(), exported: true, head, name, ..self }
    }

    /// Whether it has no name but what it is: `invariant`, and `every tick`, which says so first.
    pub fn called_by_kind(&self) -> bool {
        self.name == self.kind || self.kind == "every"
    }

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
        let version = self.version.as_ref().map(|version| ("version".into(), text(version)));
        let again = self.again.iter().map(|(name, _)| text(name)).collect();
        let named = std::iter::once(("name".into(), text(&self.title))).chain(version);
        Json::Object(
            named
                .chain([
                    ("file".into(), self.file.as_ref().map_or(Json::Null, |file| text(file))),
                    ("used".into(), Json::Bool(self.of == Of::Used)),
                    ("says".into(), text(&self.said)),
                    ("again".into(), Json::List(again)),
                    ("declarations".into(), Json::List(self.declared.iter().map(|one| one.json(book)).collect())),
                    ("tests".into(), Json::List(self.tests.iter().map(tested).collect())),
                ])
                .collect(),
        )
    }

    fn text(&self) -> String {
        let mut out = self.title.clone();
        if let Some(version) = &self.version {
            let _ = write!(out, " {version}");
        }
        if let Some(file) = &self.file {
            let _ = write!(out, "\n{file}");
        }
        if !self.said.is_empty() {
            let _ = write!(out, "\n\n{}", self.said);
        }
        if !self.again.is_empty() {
            let names: Vec<&str> = self.again.iter().map(|(name, _)| name.as_str()).collect();
            let _ = write!(out, "\n\nIt gives again {}", names.join(", "));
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
        let version = self.version.clone().map(|version| ("version".into(), Json::Text(version)));
        let lost = self.lost.iter().map(|one| Json::Text(one.to_string())).collect();
        let named = std::iter::once(("name".into(), Json::Text(self.title.clone()))).chain(version);
        Json::Object(
            named
                .chain([
                    ("package".into(), Json::Bool(self.package)),
                    ("modules".into(), Json::List(self.pages.iter().map(|page| page.json(self)).collect())),
                    ("guarantees".into(), texts(&self.guarantees)),
                    ("lost".into(), Json::List(lost)),
                ])
                .collect(),
        )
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

    /// Where what a comment writes as code is, when it is a name: `place`, `orders.place(...)`. One word is a name of
    /// the file or none; of more, one of any module that the file may import.
    pub fn named(&self, names: &Names, code: &str) -> Option<&Place> {
        let parts: Vec<&str> = path_of(code)?.split('.').collect();
        if let [module] = parts[..]
            && let Some(module) = names.modules.get(module).filter(|_| !names.each.contains_key(module))
        {
            return self.place(module);
        }
        if let Some((whole, _)) = names.path(&parts) {
            return self.place(&whole);
        }
        let whole = |n: usize| match &names.pkg {
            Some(pkg) if parts[0] != *pkg => format!("{pkg}.{}", parts[..n].join(".")),
            None if self.package && parts[0] == self.title => parts[1..n].join("."),
            _ => parts[..n].join("."),
        };
        (2..=parts.len()).rev().find_map(|n| self.place(&whole(n)))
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
        let own = self.again.get(name).map_or(name, String::as_str);
        let is_it = |one: &&Declared| one.whole == name || one.own.as_deref() == Some(own);
        let mut declared: Vec<&Declared> = all().filter(is_it).collect();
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

    /// Each thing that is exported and that no comment says anything of.
    pub fn unsaid(&self) -> Vec<Lost> {
        let own = self.pages.iter().filter(|page| page.of != Of::Used).flat_map(|page| &page.declared);
        let unsaid = own.filter(|one| one.exported && one.said.is_empty()).map(|one| {
            let why = format!("no comment says what {} is, and it is exported", one.name);
            Lost { file: one.file.clone(), line: one.line, why }
        });
        unsaid.collect()
    }
}

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.why)
    }
}
