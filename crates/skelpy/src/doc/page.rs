//! The pages as HTML: each whole by itself, with no script and nothing read from elsewhere, so a folder of them opens
//! from a disk, from a server of files, or from an archive.

use super::MARK;
use super::book::{At, Book, Declared, Of, Page, Place, Tested};
use super::code::{Code, Names, escape};
use super::comment::{Block, Part, blocks, first_sentence};
use skelpy_core::text::{many, order};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// The first page.
pub const INDEX: &str = "index.html";

/// The page of every name, which no module is named as.
const EVERY: &str = "every-name.html";

const STYLE: &str = "
:root { color-scheme: light dark; --ink: #1c1d21; --soft: #5d6069; --line: #dfe0e5; --back: #fff; --code: #f5f5f8;
  --link: #1f56c4; --word: #7a2f9c; --text: #1e6b3a; }
@media (prefers-color-scheme: dark) { :root { --ink: #e6e7eb; --soft: #a0a3ad; --line: #35373e; --back: #17181b;
  --code: #1f2125; --link: #8ab1ff; --word: #d3a2ee; --text: #8fd3a5; } }
* { box-sizing: border-box; }
body { margin: 0; font: 16px/1.55 system-ui, sans-serif; color: var(--ink); background: var(--back); }
a { color: var(--link); text-decoration: none; }
a:hover, a:focus-visible { text-decoration: underline; }
.all { display: grid; grid-template-columns: 15rem minmax(0, 1fr); max-width: 76rem; margin: 0 auto; }
nav { padding: 1.5rem 1rem 1.5rem 1.5rem; font-size: .9rem;
  position: sticky; top: 0; align-self: start; max-height: 100vh; overflow-y: auto; overflow-wrap: anywhere; }
nav ul { list-style: none; margin: 0 0 1rem; padding: 0; }
nav li { padding: .15rem 0; }
nav p { margin: 0 0 .25rem; color: var(--soft); }
nav [aria-current] { font-weight: 600; color: var(--ink); }
main { padding: 1.5rem 2rem 4rem; min-width: 0; min-height: 100vh; border-left: 1px solid var(--line); }
h1 { font-size: 1.7rem; line-height: 1.25; margin: 0 0 .25rem; overflow-wrap: anywhere; }
h2 { font-size: 1.2rem; margin: 2.5rem 0 .75rem; }
h3 { font-size: 1.1rem; margin: 0 0 .5rem; overflow-wrap: anywhere; }
h3 a { color: inherit; }
h4 { font-size: .9rem; margin: 1rem 0 .25rem; color: var(--soft); font-weight: 600; }
section { border-top: 1px solid var(--line); padding: 1.25rem 0; }
section:target { box-shadow: -.75rem 0 var(--back), -1rem 0 var(--link); }
small, .file { color: var(--soft); font-size: .85rem; font-weight: 400; }
.file { float: right; }
pre { margin: .5rem 0; padding: .75rem 1rem; background: var(--code); border-radius: 6px; overflow-x: auto;
  font: .87rem/1.5 ui-monospace, monospace; tab-size: 2; }
code { font: .9em ui-monospace, monospace; background: var(--code); border-radius: 4px; padding: .1em .3em; }
pre b { color: var(--word); font-weight: 400; }
pre q { color: var(--text); quotes: none; }
pre i { color: var(--soft); font-style: normal; }
pre a { text-decoration: underline; text-decoration-color: var(--line); text-underline-offset: 3px; }
dl { margin: .75rem 0; display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: .25rem 1rem;
  font-size: .92rem; }
dt { color: var(--soft); max-width: 16rem; }
dt:only-of-type:last-child, dt.alone { grid-column: 1 / -1; }
dd { margin: 0; overflow-wrap: anywhere; }
table { border-collapse: collapse; width: 100%; }
td { border-top: 1px solid var(--line); padding: .4rem 1rem .4rem 0; vertical-align: top; }
td:first-child { white-space: nowrap; width: 12rem; }
summary { cursor: pointer; color: var(--soft); font-size: .9rem; }
@media (max-width: 48rem) { .all { display: block; } nav { position: static; max-height: none;
  border-bottom: 1px solid var(--line); padding: 1rem; } main { padding: 1rem; border: 0; min-height: 0; } .file { float: none; display: block; }
  dl { display: block; } dt { margin-top: .5rem; max-width: none; } td, td:first-child { display: block; border: 0;
  white-space: normal; padding: 0; overflow-wrap: anywhere; } td:first-child { padding-top: .6rem; } }
@media print { nav, summary { display: none; } .all { display: block; } }
";

/// The file of a page: the program's own is the first, and no name of a module has a `-` in it.
fn file_of(name: &str) -> String {
    match name {
        "" => INDEX.to_string(),
        "index" => "index-module.html".to_string(),
        name => format!("{name}.html"),
    }
}

/// Each page, by the name of its file.
pub fn pages(book: &Book) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = book
        .pages
        .iter()
        .enumerate()
        .map(|(at, page)| (file_of(&page.name), Writer { book, page }.whole(at)))
        .collect();
    out.push((EVERY.to_string(), every_name(book)));
    out
}

// What is around what a page says: the pages there are, by what they are of.
fn around(book: &Book, title: &str, here: &str, main: &str) -> String {
    let link = |file: &str, says: &str| {
        let current = if file == here { " aria-current=\"page\"" } else { "" };
        format!("<li><a href=\"{file}\"{current}>{}</a></li>\n", escape(says))
    };
    let mut nav = String::new();
    for (of, says) in [(Of::Module, ""), (Of::Views, ""), (Of::Used, "Packages it uses")] {
        let pages: Vec<&Page> = book.pages.iter().filter(|page| page.of == of).collect();
        if pages.is_empty() {
            continue;
        }
        if !says.is_empty() {
            let _ = writeln!(nav, "<p>{says}</p>");
        }
        nav.push_str("<ul>\n");
        nav.extend(pages.iter().map(|page| link(&file_of(&page.name), &page.title)));
        nav.push_str("</ul>\n");
    }
    let whole =
        if title == book.title { escape(title) } else { format!("{} - {}", escape(title), escape(&book.title)) };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{whole}</title>\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n{MARK}\n\
         <style>{STYLE}</style>\n</head>\n<body>\n<div class=\"all\">\n<nav aria-label=\"Pages\">\n{nav}<ul>\n{}</ul>\n\
         </nav>\n<main>\n{main}</main>\n</div>\n</body>\n</html>\n",
        link(EVERY, "Every name"),
    )
}

// The kind of a declaration, beside its name: one with no name of its own is called by its kind already.
fn kind_beside(one: &Declared) -> &str {
    if one.name.starts_with(one.kind) { "" } else { one.kind }
}

// What is said in small beside a name, of what there is to say.
fn beside(said: &[&str]) -> String {
    let said: Vec<&str> = said.iter().copied().filter(|one| !one.is_empty()).collect();
    if said.is_empty() { String::new() } else { format!(" <small>{}</small>", said.join(" ")) }
}

// Every declaration by its own name, so a page finds what a person knows only by name.
fn every_name(book: &Book) -> String {
    let mut all: Vec<(&Page, &Declared)> =
        book.pages.iter().flat_map(|page| page.declared.iter().map(move |one| (page, one))).collect();
    all.sort_by(|a, b| {
        let small = |one: &Declared| one.name.to_lowercase();
        order(&small(a.1), &small(b.1)).then_with(|| order(&a.1.whole, &b.1.whole))
    });
    let mut main = String::from("<h1>Every name</h1>\n<table>\n");
    for (page, one) in all {
        let file = file_of(&page.name);
        let whole = page.name.is_empty() || page.of == Of::Views;
        let of = if whole { String::new() } else { format!("of {}", page.title) };
        let says = in_line(book, &book.names[one.names], &first_sentence(&one.said), EVERY);
        let _ = writeln!(
            main,
            "<tr><td><a href=\"{file}#{}\">{}</a>{}</td><td>{says}</td></tr>",
            escape(&one.anchor),
            escape(&one.name),
            beside(&[kind_beside(one), &of]),
        );
    }
    main.push_str("</table>\n");
    around(book, "Every name", EVERY, &main)
}

// Where a place is from a page.
fn href(place: &Place, here: &str) -> String {
    let file = file_of(&place.page);
    let anchor = if place.anchor.is_empty() { String::new() } else { format!("#{}", place.anchor) };
    if file == here && !anchor.is_empty() { anchor } else { format!("{file}{anchor}") }
}

// What a line of a comment says.
fn line(book: &Book, names: &Names, parts: &[Part], here: &str) -> String {
    let mut out = String::new();
    for part in parts {
        let _ = match part {
            Part::Text(text) => write!(out, "{}", escape(text)),
            Part::Strong(text) => write!(out, "<strong>{}</strong>", escape(text)),
            Part::Link(says, to) => write!(out, "<a href=\"{}\">{}</a>", escape(to), escape(says)),
            Part::Code(code) => match book.named(names, code) {
                Some(place) => {
                    write!(out, "<a href=\"{}\"><code>{}</code></a>", escape(&href(place, here)), escape(code))
                }
                None => write!(out, "<code>{}</code>", escape(code)),
            },
        };
    }
    out
}

// A sentence of a comment, in a list.
fn in_line(book: &Book, names: &Names, sentence: &str, here: &str) -> String {
    match blocks(sentence).first() {
        Some(Block::Lines(parts)) => line(book, names, parts, here),
        _ => escape(sentence),
    }
}

struct Writer<'b> {
    book: &'b Book,
    page: &'b Page,
}

impl Writer<'_> {
    fn whole(&self, at: usize) -> String {
        let (book, page) = (self.book, self.page);
        let here = file_of(&page.name);
        let mut main = format!("<h1>{}</h1>\n", escape(&page.title));
        // The file of the program itself, and of a module, whose name does not say the folders it is in.
        if let Some(file) = &page.file {
            let _ = writeln!(main, "<small>{}</small>", escape(file));
        }
        main.push_str(&self.comment(&page.said, book.names_on(page)));
        if at == 0 {
            main.push_str(&self.files());
        }
        main.push_str(&self.here());
        if !page.declared.is_empty() {
            main.push_str("<h2>What it declares</h2>\n");
        }
        main.extend(page.declared.iter().map(|one| self.declared(one)));
        if !page.tests.is_empty() {
            main.push_str("<h2 id=\"its-tests\">Tests</h2>\n");
            main.extend(page.tests.iter().enumerate().map(|(n, test)| self.test(n, test)));
        }
        if at == 0 && !book.guarantees.is_empty() {
            main.push_str("<h2 id=\"what-holds\">What the compiler makes sure of</h2>\n<ul>\n");
            for one in &book.guarantees {
                let _ = writeln!(main, "<li>{}</li>", self.fact(one));
            }
            main.push_str("</ul>\n");
        }
        around(book, &page.title, &here, &main)
    }

    // The other files, on the first page.
    fn files(&self) -> String {
        let others: Vec<&Page> = self.book.pages.iter().skip(1).filter(|page| page.of != Of::Used).collect();
        if others.is_empty() {
            return String::new();
        }
        let mut out = String::from("<h2>Its files</h2>\n<table>\n");
        for page in others {
            let says = match page.of {
                Of::Views => page.declared.iter().map(|one| escape(&one.name)).collect::<Vec<_>>().join(", "),
                _ => in_line(self.book, self.book.names_on(page), &first_sentence(&page.said), INDEX),
            };
            let (file, title) = (file_of(&page.name), escape(&page.title));
            let _ = writeln!(out, "<tr><td><a href=\"{file}\">{title}</a></td><td>{says}</td></tr>");
        }
        out.push_str("</table>\n");
        out
    }

    // What is on this page, by its kind, when it is more than a few.
    fn here(&self) -> String {
        let declared = &self.page.declared;
        if declared.len() < 4 {
            return String::new();
        }
        let kinds: BTreeSet<&str> = declared.iter().map(|one| one.kind).collect();
        let mut out = String::from("<h2>On this page</h2>\n<dl>\n");
        for kind in kinds {
            let of_kind: Vec<&Declared> = declared.iter().filter(|one| one.kind == kind).collect();
            let label = match kind {
                "every" => "on the clock".to_string(),
                "shared" | "log keep" => kind.to_string(),
                kind if of_kind.len() == 1 => kind.to_string(),
                kind => many(kind),
            };
            let links = of_kind.iter().map(|one| {
                let name = if kind == "every" { one.name.trim_start_matches("every ") } else { &one.name };
                format!("<a href=\"#{}\">{}</a>", escape(&one.anchor), escape(name))
            });
            let _ = writeln!(out, "<dt>{label}</dt><dd>{}</dd>", links.collect::<Vec<_>>().join(", "));
        }
        out.push_str("</dl>\n");
        out
    }

    fn declared(&self, one: &Declared) -> String {
        let names = &self.book.names[one.names];
        let anchor = escape(&one.anchor);
        let mut out = format!(
            "<section id=\"{anchor}\">\n<span class=\"file\">{}:{}</span>\n<h3><a href=\"#{anchor}\">{}</a>{}</h3>\n",
            escape(&one.file),
            one.line,
            escape(&one.name),
            beside(&[kind_beside(one)]),
        );
        out.push_str(&self.code(&one.code(), names, &one.whole));
        out.push_str(&self.comment(&one.said, names));
        if !one.facts.is_empty() {
            out.push_str("<dl>\n");
            for (of, said) in &one.facts {
                let _ = if said.is_empty() {
                    writeln!(out, "<dt class=\"alone\">{}</dt>", escape(of))
                } else {
                    writeln!(out, "<dt>{}</dt><dd>{}</dd>", escape(of), self.fact(said))
                };
            }
            out.push_str("</dl>\n");
        }
        let example = self.book.example(one);
        if let Some(at) = example {
            // Its names are those of the file that it is in.
            let names = self.book.names_on(&self.book.pages[at.0]);
            let code = Code::read(&self.book.test(at).source, false);
            let _ = writeln!(out, "<h4>A test of it</h4>\n{}", self.code(&code, names, &one.whole));
        }
        let others: Vec<String> =
            one.tests.iter().filter(|at| Some(**at) != example).map(|at| self.link(*at)).collect();
        if !others.is_empty() {
            let _ = writeln!(out, "<h4>Named in</h4>\n<ul>\n{}\n</ul>", others.join("\n"));
        }
        if let Some(source) = &one.source {
            let code = self.code(&Code::read(source, false), names, &one.whole);
            let _ = writeln!(out, "<details><summary>All of it</summary>\n{code}</details>");
        }
        out.push_str("</section>\n");
        out
    }

    // A link to a test, on the page of its module.
    fn link(&self, at: At) -> String {
        let test = self.book.test(at);
        let place = Place { page: self.book.pages[at.0].name.clone(), anchor: format!("test-{}", at.1 + 1) };
        let to = escape(&href(&place, &file_of(&self.page.name)));
        let bench = if test.bench { " <small>bench</small>" } else { "" };
        format!("<li><a href=\"{to}\">{}</a>{bench}</li>", escape(&test.name))
    }

    fn test(&self, n: usize, test: &Tested) -> String {
        let names = self.book.names_on(self.page);
        let bench = if test.bench { " <small>bench</small>" } else { "" };
        let id = format!("test-{}", n + 1);
        let mut out = format!(
            "<section id=\"{id}\">\n<span class=\"file\">{}:{}</span>\n<h3><a href=\"#{id}\">{}</a>{bench}</h3>\n",
            escape(&test.file),
            test.line,
            escape(&test.name),
        );
        out.push_str(&self.comment(&test.said, names));
        out.push_str(&self.code(&Code::read(&test.source, false), names, ""));
        out.push_str("</section>\n");
        out
    }

    // Code of a declaration, `of`, which its own name does not lead away from.
    fn code(&self, code: &Code, names: &Names, of: &str) -> String {
        let here = file_of(&self.page.name);
        let place = |whole: &str| self.book.place(whole).filter(|_| whole != of).map(|place| href(place, &here));
        format!("<pre>{}</pre>\n", code.html(names, place))
    }

    fn comment(&self, said: &str, names: &Names) -> String {
        let here = file_of(&self.page.name);
        let line = |parts: &[Part]| line(self.book, names, parts, &here);
        let mut out = String::new();
        for block in blocks(said) {
            match block {
                Block::Lines(parts) => {
                    let _ = writeln!(out, "<p>{}</p>", line(&parts));
                }
                Block::List { numbered, items } => {
                    let tag = if numbered { "ol" } else { "ul" };
                    let items: Vec<String> = items.iter().map(|item| format!("<li>{}</li>", line(item))).collect();
                    let _ = writeln!(out, "<{tag}>\n{}\n</{tag}>", items.join("\n"));
                }
                Block::Code { text, skelpy: true } => {
                    out.push_str(&self.code(&Code::read(&text, false), names, ""));
                }
                Block::Code { text, .. } => {
                    let _ = writeln!(out, "<pre>{}</pre>", escape(&text));
                }
            }
        }
        out
    }

    // What the compiler knows, with a link on each name of the program that it says.
    fn fact(&self, said: &str) -> String {
        let here = file_of(&self.page.name);
        let mut out = String::new();
        let mut rest = said;
        while !rest.is_empty() {
            let is_name = |ch: char| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.';
            let end = rest.find(|ch| !is_name(ch)).unwrap_or(rest.len());
            if end == 0 {
                let end = rest.find(is_name).unwrap_or(rest.len());
                out.push_str(&escape(&rest[..end]));
                rest = &rest[end..];
                continue;
            }
            let word = rest[..end].trim_end_matches('.');
            // The longest part of it that is a name: `orders.Order.total` is a field of `orders.Order`.
            let ends = word.match_indices('.').map(|(at, _)| at).chain([word.len()]).collect::<Vec<_>>();
            let found = ends.into_iter().rev().find_map(|end| Some((end, self.book.place(&word[..end])?)));
            // The module of a name is no name by itself in what is said.
            match found.filter(|(_, place)| !place.anchor.is_empty()) {
                Some((end, place)) => {
                    let to = escape(&href(place, &here));
                    let _ = write!(out, "<a href=\"{to}\">{}</a>{}", escape(&word[..end]), escape(&word[end..]));
                }
                None => out.push_str(&escape(word)),
            }
            out.push_str(&rest[word.len()..end]);
            rest = &rest[end..];
        }
        out
    }
}
