//! `skelpy move orders.place billing.place`: a declaration moved to another module, with every file that names it
//! rewritten, and the `was` that keeps the log readable written on it. Nothing is written until the program, as it would
//! be after the move, compiles and its tests compile; an import that the move made and nothing uses is taken away, as
//! the compiler says. A view that names them is rewritten as a module is, in its setup and its template. See
//! docs/design/modules.md.

use crate::End;
use crate::args::Parsed;
use crate::check::{entry_given, folder_of};
use crate::form::Form;
use regex::Regex;
use skelpy_core::check::modules::{Unit, tags_alone, works_unnamed};
use skelpy_core::check::names::declared_name;
use skelpy_core::errors::suggest::nearest_in_modules;
use skelpy_core::errors::{CompileError, Span};
use skelpy_core::package::manifest::FRONT;
use skelpy_core::package::read::{manifest_in, read_all_units, read_units, resolve_program};
use skelpy_core::package::{Failure, Overlay, Tree};
use skelpy_core::syntax::ast::{Alias, Interface, Item, ItemKind};
use skelpy_core::syntax::lexer::{StrPart, Tok, TokKind, lex};
use skelpy_core::syntax::parser::{item_kind, parse};
use skelpy_core::syntax::view::{parse_view, view_code};
use skelpy_core::text::own_name;
use skelpy_runtime::disk::DiskTree;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, LazyLock};

/// A module's name: its path, in lower case.
static MODULE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*)?$").expect("a pattern"));

/// A declaration already exported, under its comments.
static EXPORTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\s*//.*\n)*\s*export\s").expect("a pattern"));
/// The comments and the indent before a declaration, where `export` goes.
static LEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^((?:\s*//.*\n)*\s*)").expect("a pattern"));

/// The names of an import that the compiler says nothing uses.
static LISTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^nothing in this file uses (.+) from ").expect("a pattern"));

/// The setup of a view, where its imports go when it has none.
static SETUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*<skelpy\b").expect("a pattern"));

/// The kinds whose name is in the log or in a window: they keep a `was`.
const STORED: [&str; 7] = ["shared", "effect", "record", "enum", "secret", "gate", "screen"];

/// What a move did: each file it writes, by its path, those it takes away, when nothing is left in them, and what it
/// says.
pub struct Moved {
    pub files: Vec<(String, String)>,
    pub emptied: Vec<String>,
    pub said: Vec<String>,
}

/// Why a move did not happen: a mistake of the move, said as it is, or a failure of the command.
pub enum MoveError {
    Said(String),
    Failed(String),
}

type Out<T> = Result<T, MoveError>;

fn said<T>(why: impl Into<String>) -> Out<T> {
    Err(MoveError::Said(why.into()))
}

fn shown(err: &CompileError, entry: &str) -> String {
    format!("{}:{}:{}: {}", err.span.file().unwrap_or(entry), err.span.line, err.span.col, err.reason)
}

fn file_of(module: &str, entry: &str) -> String {
    if module.is_empty() { entry.to_string() } else { format!("{}.sky", module.replace('.', "/")) }
}

// `orders.place` is the declaration `place` of the module `orders`; `place` alone is one of the program's file.
fn split(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(dot) => (name[..dot].to_string(), name[dot + 1..].to_string()),
        None => (String::new(), name.to_string()),
    }
}

fn is_view(file: &str) -> bool {
    file.ends_with(".skyview")
}

// The declarations of a file: a module's, or a view's setup.
fn items_of(text: &str, file: &str) -> Out<Vec<Item>> {
    let name: Arc<str> = file.into();
    let read = if is_view(file) { parse_view(text, &name) } else { parse(text, Some(&name)) };
    read.map_err(|err| MoveError::Said(shown(&err, file)))
}

// Every token of a file, those inside the holes of its texts too, each with its place in the text: of a module, the
// whole text; of a view, the code of its setup and of its template, where each piece is written.
fn tokens(text: &str, file: &str) -> Out<Vec<Tok>> {
    fn walk(list: Vec<Tok>, out: &mut Vec<Tok>) -> Out<()> {
        for tok in list {
            if tok.kind == TokKind::Eof {
                continue;
            }
            let holes: Vec<(String, skelpy_core::errors::Span)> = match &tok.kind {
                TokKind::Str { parts, .. } => parts
                    .iter()
                    .filter_map(|part| match part {
                        StrPart::Hole { src, span } => Some((src.clone(), span.clone())),
                        StrPart::Lit(_) => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            out.push(tok);
            for (src, span) in holes {
                walk(lex(&src, &span).map_err(|err| MoveError::Said(err.reason))?, out)?;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    if is_view(file) {
        let name: Arc<str> = file.into();
        for (src, at) in view_code(text, &name).map_err(|err| MoveError::Said(shown(&err, file)))? {
            walk(lex(&src, &at).map_err(|err| MoveError::Said(err.reason))?, &mut out)?;
        }
    } else {
        walk(lex(text, &Span::at(1, 1, None)).map_err(|err| MoveError::Said(err.reason))?, &mut out)?;
    }
    Ok(out)
}

// A token's text, for what has one: a name, a word, a symbol.
fn word(tok: &Tok) -> Option<&str> {
    match &tok.kind {
        TokKind::Id(s) | TokKind::Kw(s) | TokKind::Sym(s) => Some(s),
        _ => None,
    }
}

fn is_sym(tok: Option<&Tok>, sym: &str) -> bool {
    tok.is_some_and(|tok| matches!(&tok.kind, TokKind::Sym(s) if s == sym))
}

fn is_id(tok: &Tok) -> Option<&str> {
    match &tok.kind {
        TokKind::Id(s) => Some(s),
        _ => None,
    }
}

// The places of a text: the start of each line in bytes, and a place of a line and a column, counted in the units of
// JavaScript, as the lexer counts them, in bytes.
struct Places<'t> {
    text: &'t str,
    starts: Vec<usize>,
}

impl<'t> Places<'t> {
    fn new(text: &'t str) -> Places<'t> {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        Places { text, starts }
    }

    fn at(&self, line: u32, col: u32) -> usize {
        let start = self.starts.get(line as usize - 1).copied().unwrap_or(self.text.len());
        let mut units = 1;
        for (offset, ch) in self.text[start..].char_indices() {
            if units >= col {
                return start + offset;
            }
            units += u32::try_from(ch.len_utf16()).unwrap_or(1);
        }
        self.text.len()
    }

    fn of(&self, tok: &Tok) -> usize {
        self.at(tok.span.line, tok.span.col)
    }
}

#[derive(Clone)]
struct Edit {
    from: usize,
    to: usize,
    text: String,
}

fn apply(text: &str, edits: &[Edit]) -> String {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|edit| std::cmp::Reverse(edit.from));
    let mut out = text.to_string();
    for edit in sorted {
        out.replace_range(edit.from..edit.to, &edit.text);
    }
    out
}

static BLANK_RUNS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").expect("a pattern"));

// Lines left blank where something went, and none at the top.
fn tidy(text: &str) -> String {
    BLANK_RUNS.replace_all(text, "\n\n").trim_start_matches('\n').to_string()
}

// The lines a top-level declaration takes: from the comment lines just above it to the line before the next one,
// without the blank lines at its end.
fn item_lines(lines: &[&str], items: &[Item], item: &Item) -> Out<(usize, usize)> {
    let start = item.span.line as usize - 1;
    let later: Vec<usize> =
        items.iter().map(|other| other.span.line as usize - 1).filter(|line| *line > start).collect();
    if items.iter().any(|other| !std::ptr::eq(other, item) && other.span.line as usize - 1 == start) {
        return said(format!("line {} holds more than one declaration; write each on its own line first", start + 1));
    }
    let mut last = later.iter().min().copied().unwrap_or(lines.len()) - 1;
    let without = |mut last: usize, gone: fn(&str) -> bool| {
        while last > start && gone(lines[last].trim()) {
            last -= 1;
        }
        last
    };
    // A comment just above the next declaration is that one's, not this one's.
    last = without(last, str::is_empty);
    last = without(last, |line| line.starts_with("//"));
    last = without(last, str::is_empty);
    let mut first = start;
    while first > 0 && lines[first - 1].trim().starts_with("//") {
        first -= 1;
    }
    Ok((first, last))
}

static WAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bwas\s+[A-Za-z_][A-Za-z0-9_.]*(\s*,\s*[A-Za-z_][A-Za-z0-9_.]*)*").expect("a pattern")
});

// Where `was` goes: at the end of a declaration without a body, before the brace that opens one.
fn with_was(text: &str, kind: &str, old: &str) -> Out<String> {
    if let Some(has) = WAS.find(text) {
        return Ok(format!("{}, {old}{}", &text[..has.end()], &text[has.end()..]));
    }
    if kind == "shared" || kind == "secret" {
        return Ok(format!("{} was {old}", text.trim_end()));
    }
    let bytes = text.as_bytes();
    let (mut depth, mut quote, mut i) = (0i32, false, 0usize);
    while i < bytes.len() {
        let c = bytes[i];
        if quote {
            if c == b'\\' {
                i += 1;
            } else if c == b'"' {
                quote = false;
            }
        } else if c == b'"' {
            quote = true;
        } else if c == b'(' || c == b'[' {
            depth += 1;
        } else if c == b')' || c == b']' {
            depth -= 1;
        } else if c == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i = text[i..].find('\n').map_or(text.len(), |at| i + at);
        } else if c == b'{' && depth == 0 {
            return Ok(format!("{} was {old} {}", text[..i].trim_end(), &text[i..]));
        }
        i += 1;
    }
    said("the declaration has no body where was could go")
}

// An import of a module, or a `use` of a package, as the program writes it.
struct Import<'a> {
    of_package: bool,
    module: &'a str,
    as_: Option<&'a str>,
    names: Option<&'a [Alias]>,
    exported: bool,
}

fn import_text(item: &Import<'_>) -> String {
    let exported = if item.exported { "export " } else { "" };
    let head = format!("{exported}{} {}", if item.of_package { "use" } else { "import" }, item.module);
    match (item.names, item.as_) {
        (Some(names), _) => {
            let shown: Vec<String> = names
                .iter()
                .map(|n| if n.as_ == n.name { n.name.clone() } else { format!("{} as {}", n.name, n.as_) })
                .collect();
            format!("{head} {{ {} }}", shown.join(", "))
        }
        (None, Some(as_)) => format!("{head} as {as_}"),
        (None, None) => head,
    }
}

// An import that a file needs of what moved, or that what moved needs where it goes.
#[derive(Clone, PartialEq)]
struct Needed {
    of_package: bool,
    module: String,
    as_: Option<String>,
    names: Option<Vec<Alias>>,
    // What it brings is exported again, as the import it takes the place of did.
    exported: bool,
}

impl Needed {
    fn names(module: &str, names: Vec<Alias>) -> Needed {
        Needed { of_package: false, module: module.to_string(), as_: None, names: Some(names), exported: false }
    }

    // Each under its own name.
    fn plain<S: AsRef<str>>(module: &str, names: &[S]) -> Needed {
        let plain = |name: &S| Alias { name: name.as_ref().to_string(), as_: name.as_ref().to_string() };
        Needed::names(module, names.iter().map(plain).collect())
    }

    fn whole(module: &str, as_: Option<&str>) -> Needed {
        let as_ = as_.map(str::to_string);
        Needed { of_package: false, module: module.to_string(), as_, names: None, exported: false }
    }

    fn text(&self) -> String {
        import_text(&Import {
            of_package: self.of_package,
            module: &self.module,
            as_: self.as_.as_deref(),
            names: self.names.as_deref(),
            exported: self.exported,
        })
    }
}

// What an item brings to its file, from a module or from a package.
fn brought_by(item: &Item) -> Option<Import<'_>> {
    let (of_package, module, as_, names) = match &item.kind {
        ItemKind::Import { module, as_, names, .. } => (false, module, as_, names),
        ItemKind::Use { package, as_, names } => (true, package, as_, names),
        _ => return None,
    };
    Some(Import { of_package, module, as_: as_.as_deref(), names: names.as_deref(), exported: item.exported })
}

fn import_of(item: &Item) -> Option<Import<'_>> {
    brought_by(item).filter(|one| !one.of_package)
}

// The range of an import statement in its text, from `export` or `import` to its last token.
fn import_range(text: &str, toks: &[Tok], item: &Item, module: &str) -> Out<(usize, usize)> {
    let places = Places::new(text);
    let Some(index) = toks.iter().position(|tok| tok.span.line == item.span.line && tok.span.col == item.span.col)
    else {
        return said(format!("the import of {module} was not found where it is written"));
    };
    let mut start = index;
    if index > 0
        && matches!(&toks[index - 1].kind, TokKind::Id(s) if s == "export")
        && toks[index - 1].span.line == item.span.line
    {
        start = index - 1;
    }
    let mut end = index + 1;
    // The module's name, its dots, and `as alias` or `{ ... }`.
    while is_sym(toks.get(end + 1), ".") {
        end += 2;
    }
    match toks.get(end + 1).map(|tok| &tok.kind) {
        Some(TokKind::Kw(s)) if s == "as" => end += 2,
        Some(TokKind::Sym(s)) if s == "{" => {
            end += 1;
            while end < toks.len() && !is_sym(toks.get(end), "}") {
                end += 1;
            }
        }
        _ => {}
    }
    let Some(last) = toks.get(end) else {
        return said(format!("the import of {module} was not found where it is written"));
    };
    let length = word(last).map_or(1, str::len);
    Ok((places.of(&toks[start]), places.of(last) + length))
}

// A file with the imports it needs. Names of a module that it imports names of already join them; an import that it has
// is not written again; a new one goes after its last import or use, or at its top; in a view, inside its setup.
fn add_imports(text: &str, file: &str, needed: &[Needed]) -> Out<String> {
    let items = items_of(text, file)?;
    let toks = tokens(text, file)?;
    let mut edits: Vec<Edit> = Vec::new();
    let mut adds: Vec<Needed> = Vec::new();
    for one in needed {
        let same = |other: &Needed| {
            (other.of_package, &other.module, other.exported) == (one.of_package, &one.module, one.exported)
                && other.names.is_some() == one.names.is_some()
        };
        match (&one.names, adds.iter_mut().find(|other| same(other))) {
            (Some(names), Some(add)) => {
                let has = add.names.get_or_insert_default();
                let more: Vec<Alias> = names.iter().filter(|name| !has.contains(name)).cloned().collect();
                has.extend(more);
            }
            (None, Some(add)) if add == one => {}
            _ => adds.push(one.clone()),
        }
    }
    for item in &items {
        let Some(import) = brought_by(item) else { continue };
        let Some(at) = adds.iter().position(|add| {
            (add.of_package, add.module.as_str()) == (import.of_package, import.module)
                && add.exported == import.exported
                && add.names.is_some() == import.names.is_some()
                && (add.names.is_some() || add.as_.as_deref() == import.as_)
        }) else {
            continue;
        };
        let add = adds.remove(at);
        let (Some(has), Some(names)) = (import.names, add.names) else { continue };
        let more: Vec<Alias> = names.into_iter().filter(|name| !has.contains(name)).collect();
        if !more.is_empty() {
            let (from, to) = import_range(text, &toks, item, import.module)?;
            let all = [has, &more].concat();
            edits.push(Edit { from, to, text: import_text(&Import { names: Some(&all), ..import }) });
        }
    }
    let text = &apply(text, &edits);
    if adds.is_empty() {
        return Ok(text.clone());
    }
    // The names that joined an import may have written it again on fewer lines.
    let items = items_of(text, file)?;
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let heads: Vec<&Item> = items.iter().filter(|item| item.kind.brings()).collect();
    let indent = if is_view(file) { "  " } else { "" };
    let adds: Vec<String> = adds.iter().map(|add| format!("{indent}{}", add.text())).collect();
    if heads.is_empty() && is_view(file) {
        let at = lines.iter().position(|line| SETUP.is_match(line)).map_or(0, |at| at + 1);
        lines.splice(at..at, adds);
        return Ok(lines.join("\n"));
    }
    if heads.is_empty() {
        return Ok(format!("{}\n\n{text}", adds.join("\n")));
    }
    let after = heads.iter().map(|item| item.span.line as usize).max().unwrap_or(1);
    // An import may take more than one line: the new ones go after the line that closes it.
    let mut line = after - 1;
    while line + 1 < lines.len() && lines[line].contains('{') && !lines[line].contains('}') {
        line += 1;
    }
    lines.splice(line + 1..=line, adds);
    Ok(lines.join("\n"))
}

// An import taken away takes its line with it, with what indents it in the setup of a view; one written again keeps it.
fn line_of(text: &str, (from, to): (usize, usize), kept: bool) -> (usize, usize) {
    if kept {
        return (from, to);
    }
    let start = text[..from].rfind('\n').map_or(0, |at| at + 1);
    let end = text[to..].find('\n').map(|at| to + at);
    if !text[start..from].trim().is_empty() || !text[to..end.unwrap_or(text.len())].trim().is_empty() {
        return (from, to);
    }
    (start, end.map_or(text.len(), |end| end + 1))
}

// Where a file names one of `names` through a module's alias, `alias.name`: the offset of each alias.
fn qualified_uses(text: &str, file: &str, alias: &str, names: &[String]) -> Out<Vec<usize>> {
    let places = Places::new(text);
    let toks = tokens(text, file)?;
    let mut out = Vec::new();
    for i in 0..toks.len().saturating_sub(2) {
        let (a, b) = (&toks[i], &toks[i + 2]);
        if is_id(a) == Some(alias)
            && is_sym(toks.get(i + 1), ".")
            && is_id(b).is_some_and(|b| names.iter().any(|n| n == b))
        {
            out.push(places.of(a));
        }
    }
    Ok(out)
}

// A file as part of a module that it imported: it has the module's names by themselves, and no import of it.
fn as_part_of(text: &str, file: &str, module: &str) -> Out<String> {
    let places = Places::new(text);
    let toks = tokens(text, file)?;
    let mut edits: Vec<Edit> = Vec::new();
    for imp in &items_of(text, file)? {
        let Some(import) = import_of(imp).filter(|one| one.module == module) else { continue };
        let range = import_range(text, &toks, imp, module)?;
        let alias = import.as_.unwrap_or_else(|| own_name(module));
        for (i, tok) in toks.iter().enumerate() {
            let (at, Some(word)) = (places.of(tok), is_id(tok)) else { continue };
            if (range.0..range.1).contains(&at) || (i > 0 && is_sym(toks.get(i - 1), ".")) {
                continue;
            }
            match import.names {
                None if word == alias && is_sym(toks.get(i + 1), ".") => {
                    edits.push(Edit { from: at, to: at + alias.len() + 1, text: String::new() });
                }
                None => {}
                Some(listed) => {
                    if let Some(one) = listed.iter().find(|one| one.as_ == word && one.name != word) {
                        edits.push(Edit { from: at, to: at + word.len(), text: one.name.clone() });
                    }
                }
            }
        }
        let (from, to) = line_of(text, range, false);
        edits.push(Edit { from, to, text: String::new() });
    }
    Ok(tidy(&apply(text, &edits)))
}

// The texts of the program's files, as a move rewrites them: in the order they were read, each once.
#[derive(Default)]
struct Texts(Vec<(String, String)>);

impl Texts {
    fn get(&self, file: &str) -> Option<&str> {
        self.0.iter().find(|(one, _)| one == file).map(|(_, text)| text.as_str())
    }

    fn set(&mut self, file: &str, text: String) {
        match self.0.iter_mut().find(|(one, _)| one == file) {
            Some(slot) => slot.1 = text,
            None => self.0.push((file.to_string(), text)),
        }
    }
}

// Whether a declaration moves by its name: not a test, nor a job, whose name is not one a file says.
fn moves_by_name(kind: &ItemKind) -> bool {
    declared_name(kind).is_some() && !matches!(kind, ItemKind::Test(_) | ItemKind::Every(_))
}

// Whether a text calls a pure of an interface on a value, `x.area()`, which needs the interface as its name does, and
// does not write it.
fn calls_of(toks: &[Tok], interface: &Interface) -> bool {
    let calls = |pure: &str| {
        toks.windows(3)
            .any(|three| is_sym(three.first(), ".") && is_id(&three[1]) == Some(pure) && is_sym(three.get(2), "("))
    };
    interface.pures.iter().any(|pure| calls(&pure.name))
}

// The interfaces among the items of a file that a text calls a pure of.
fn called<'a>(toks: &[Tok], items: impl IntoIterator<Item = &'a Item>) -> Vec<&'a str> {
    let of = |item: &'a Item| match &item.kind {
        ItemKind::Interface(one) if calls_of(toks, one) => Some(one.name.as_str()),
        _ => None,
    };
    items.into_iter().filter_map(of).collect()
}

// The interfaces that a module gives to who imports it and that a text calls a pure of, by the names it gives them: its
// own, and those of another that it gives again.
fn called_of(toks: &[Tok], units: &[Unit], module: &str) -> Vec<String> {
    let Some(unit) = units.iter().find(|unit| unit.path == module) else { return Vec::new() };
    let mut out = Vec::new();
    for item in unit.items.iter().filter(|item| item.exported) {
        match &item.kind {
            ItemKind::Interface(one) if calls_of(toks, one) => out.push(one.name.clone()),
            ItemKind::Import { module, names: Some(names), .. } => {
                let theirs = called_of(toks, units, module);
                out.extend(names.iter().filter(|one| theirs.contains(&one.name)).map(|one| one.as_.clone()));
            }
            _ => {}
        }
    }
    out
}

/// `from` is one declaration or several of one module, `orders.place,orders.Order`, or a module, `orders`, which is all
/// that its file and its test file hold; `to` is the module they go to, `billing`, or, for one declaration, its name
/// there, `billing.place`, which keeps the name.
///
/// # Errors
/// A move that would not keep the program whole, said; or a failure of the disk.
#[allow(clippy::too_many_lines, reason = "the move as the first build makes it, step by step")]
fn move_declaration(tree: &dyn Tree, entry: &str, from: &str, to: &str) -> Out<Moved> {
    let Some(source) = tree.read(entry).map_err(MoveError::Failed)? else { return said(format!("no file {entry}")) };
    let (read, reading) = read_units(&source, tree, entry, true);
    if let Err(Failure::Mistake(err)) = &read {
        return said(shown(err, entry));
    }
    let units = match read_all_units(&source, tree, entry, false) {
        Ok(units) => units,
        Err(Failure::Mistake(err)) => return said(shown(&err, entry)),
        Err(Failure::Said(why)) => return said(why),
    };
    let mut texts = Texts(vec![(entry.to_string(), source.clone())]);
    for (file, text) in &reading.sources {
        if file != entry {
            texts.set(file, text.clone());
        }
    }
    // A module moves whole when it is named and is no declaration of the one it is in.
    let declares = |file: &str, name: &str| -> Out<bool> {
        let items = texts.get(file).map(|text| items_of(text, file)).transpose()?.unwrap_or_default();
        Ok(items.iter().any(|one| moves_by_name(&one.kind) && declared_name(&one.kind) == Some(name)))
    };
    let (of, last) = split(from);
    let whole = texts.get(&file_of(from, entry)).filter(|_| MODULE.is_match(from) && file_of(from, entry) != entry);
    let whole = if declares(&file_of(&of, entry), &last)? { None } else { whole };
    let (old_module, names) = if let Some(text) = whole {
        let items = items_of(text, &file_of(from, entry))?;
        let all = items.iter().filter(|one| moves_by_name(&one.kind)).filter_map(|one| declared_name(&one.kind));
        (from.to_string(), all.map(str::to_string).collect::<Vec<String>>())
    } else {
        let parts: Vec<(String, String)> = from.split(',').map(|one| split(one.trim())).collect();
        if parts.iter().any(|(module, _)| *module != parts[0].0) {
            return said("what moves together is in one module");
        }
        (parts[0].0.clone(), parts.iter().map(|(_, name)| name.clone()).collect())
    };
    let whole = whole.is_some();
    if names.is_empty() {
        return said(format!("{} declares nothing", file_of(&old_module, entry)));
    }
    let what = if whole { from.to_string() } else { names.join(", ") };
    let (to_module, to_name) = split(to);
    let now_module = if !whole && names.len() == 1 && to_name == names[0] { to_module } else { to.to_string() };
    if !MODULE.is_match(&now_module) {
        return said(format!(
            "{to} is not a module: a module is named by its path, in lower case, as billing or billing.invoices"
        ));
    }
    if old_module == now_module {
        return said(format!("{from} is in {} already", file_of(&old_module, entry)));
    }
    let old_file = file_of(&old_module, entry);
    let new_file = file_of(&now_module, entry);
    let Some(old_text) = texts.get(&old_file).map(str::to_string) else {
        return said(format!("{old_file} is not a file of the program"));
    };
    let old_items = items_of(&old_text, &old_file)?;
    let mut items: Vec<&Item> = Vec::new();
    for name in &names {
        let found =
            old_items.iter().find(|one| moves_by_name(&one.kind) && declared_name(&one.kind) == Some(name.as_str()));
        let Some(found) = found else {
            let mut all: Vec<String> = Vec::new();
            for (file, text) in
                texts.0.iter().filter(|(file, _)| file.ends_with(".sky") && !file.ends_with(".test.sky"))
            {
                let of = if file == entry { String::new() } else { file[..file.len() - 3].replace('/', ".") };
                let items = items_of(text, file)?;
                let names =
                    items.iter().filter(|one| moves_by_name(&one.kind)).filter_map(|one| declared_name(&one.kind));
                all.extend(names.map(|name| format!("{of}{name}")));
            }
            let near = nearest_in_modules(
                from.split(',').nth(items.len()).unwrap_or(name).trim(),
                all.iter().map(String::as_str),
            );
            let near = near.map(|near| format!("; did you mean {near}?")).unwrap_or_default();
            return said(format!("{old_file} has no declaration {name}{near}"));
        };
        items.push(found);
    }
    let canon = |name: &str| if old_module.is_empty() { name.to_string() } else { format!("{old_module}.{name}") };
    // The name of the package, when what is moved is of one: a program holds its names under it.
    let manifest = manifest_in(tree).ok().flatten().filter(|manifest| entry == FRONT && manifest.main.is_none());
    let package = manifest.as_ref().map(|manifest| manifest.name.clone());
    let held = |name: &str| package.as_ref().map_or_else(|| canon(name), |of| format!("{of}.{}", canon(name)));
    let name_of = |item: &Item| declared_name(&item.kind).unwrap_or("").to_string();
    // A tag that is a name of the file by itself comes with its enum: the enum that a word names, itself or by a tag.
    let mut tags = tags_alone(&old_items);
    tags.retain(|_, of| items.iter().any(|item| matches!(&item.kind, ItemKind::Enum(one) if one.name == *of)));
    let named_by = |word: &str| -> Option<String> {
        if names.iter().any(|name| name == word) {
            return Some(word.to_string());
        }
        tags.get(word).map(|of| (*of).to_string())
    };

    // What no one names moves with what it is about: a step of a record, and an invariant, a job, a test, or how a kind
    // has an interface when it names what moves and nothing that stays.
    let old_lines: Vec<&str> = old_text.split('\n').collect();
    let mut moved: Vec<&Item> = items.clone();
    for one in &old_items {
        let comes = match &one.kind {
            kind if kind.brings() || moves_by_name(kind) => false,
            _ if whole => true,
            ItemKind::Migrate(migrate) => names.contains(&migrate.record),
            ItemKind::Invariant(_) | ItemKind::Every(_) | ItemKind::Implement(_) | ItemKind::Test(_) => {
                let (first, last) = item_lines(&old_lines, &old_items, one)?;
                let toks = tokens(&old_lines[first..=last].join("\n"), &old_file)?;
                let words: BTreeSet<&str> = (0..toks.len())
                    .filter(|i| !(*i > 0 && is_sym(toks.get(i - 1), ".")))
                    .filter_map(|i| is_id(&toks[i]))
                    .collect();
                let stays = |other: &Item| {
                    moves_by_name(&other.kind)
                        && declared_name(&other.kind)
                            .is_some_and(|name| words.contains(name) && named_by(name).is_none())
                };
                words.iter().any(|word| named_by(word).is_some()) && !old_items.iter().any(stays)
            }
            _ => false,
        };
        if comes {
            moved.push(one);
        }
    }

    // The text that moves, with `was` where its name is stored, and `export` where another file will name it.
    let lines = old_lines;
    let ranges: Vec<(usize, usize)> =
        moved.iter().map(|one| item_lines(&lines, &old_items, one)).collect::<Out<_>>()?;
    let mut carried: Vec<String> = Vec::new();
    let mut written_there = String::new();
    for (one, (first, last)) in moved.iter().zip(&ranges) {
        let text = lines[*first..=*last].join("\n");
        written_there.push_str(&text);
        written_there.push('\n');
        let kind = item_kind(&one.kind);
        let stored = items.iter().any(|item| std::ptr::eq(*item, *one)) && STORED.contains(&kind);
        carried.push(if stored { with_was(&text, kind, &held(&name_of(one)))? } else { text });
    }
    let keep: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !ranges.iter().any(|(first, last)| i >= first && i <= last))
        .map(|(_, line)| *line)
        .collect();
    let mut rest = tidy(&keep.join("\n"));
    // A file that everything leaves takes its tests with it, and what is written above its first declaration.
    let goes = |one: &Item| one.kind.brings() && !one.exported || moved.iter().any(|item| std::ptr::eq(*item, one));
    let all_goes = !old_module.is_empty() && old_items.iter().all(goes);
    let mut heading = String::new();
    if all_goes {
        let taken: Vec<(usize, usize)> =
            old_items.iter().map(|one| item_lines(&lines, &old_items, one)).collect::<Out<_>>()?;
        let above =
            lines.iter().enumerate().filter(|(i, _)| !taken.iter().any(|(first, last)| i >= first && i <= last));
        heading = tidy(&above.map(|(_, line)| *line).collect::<Vec<_>>().join("\n")).trim_end().to_string();
        rest = String::new();
    }

    // Which files name them, and how: through an import of their names, or through their module.
    let new_alias = own_name(&now_module).to_string();
    let mut changed = Texts::default();
    let mut said_lines: Vec<String> = Vec::new();
    let mut needed_by: Vec<String> = Vec::new();
    // The files that no longer import the module that is left, since nothing they name is there.
    let mut left_by: VecDeque<String> = VecDeque::new();
    // A view names the program's own file by its name, as it imports any module.
    let entry_name = entry.strip_suffix(".sky").unwrap_or(entry).replace('/', ".");
    let module_of = |file: &str, module: &str| {
        if is_view(file) && module == entry_name { String::new() } else { module.to_string() }
    };
    let written = |file: &str, module: &str| {
        if is_view(file) && module.is_empty() { entry_name.clone() } else { module.to_string() }
    };
    for (file, text) in &texts.0 {
        if *file == old_file || *file == new_file || !(file.ends_with(".sky") || is_view(file)) {
            continue;
        }
        let file_items = items_of(text, file)?;
        let toks = tokens(text, file)?;
        let places = Places::new(text);
        let mut edits: Vec<Edit> = Vec::new();
        let mut adds: Vec<Needed> = Vec::new();
        for imp in &file_items {
            let Some(import) = import_of(imp) else { continue };
            if module_of(file, import.module) != old_module {
                continue;
            }
            if let Some(listed) = import.names {
                // A tag that is brought by its own name comes from where its enum is.
                let (taken, left): (Vec<Alias>, Vec<Alias>) =
                    listed.iter().cloned().partition(|n| named_by(&n.name).is_some());
                if taken.is_empty() {
                    continue;
                }
                let range = line_of(text, import_range(text, &toks, imp, import.module)?, !left.is_empty());
                let again =
                    if left.is_empty() { String::new() } else { import_text(&Import { names: Some(&left), ..import }) };
                edits.push(Edit { from: range.0, to: range.1, text: again });
                if left.is_empty() {
                    left_by.push_back(file.clone());
                }
                for name in taken.iter().filter_map(|n| named_by(&n.name)) {
                    if !needed_by.contains(&name) {
                        needed_by.push(name);
                    }
                }
                adds.push(Needed { exported: import.exported, ..Needed::names(&written(file, &now_module), taken) });
            } else {
                let alias = import.as_.unwrap_or_else(|| own_name(import.module)).to_string();
                let (mut uses, mut others) = (0, 0);
                for i in 0..toks.len().saturating_sub(2) {
                    let (a, b) = (&toks[i], &toks[i + 2]);
                    let b_word = match &b.kind {
                        TokKind::Id(s) | TokKind::Kw(s) => s.as_str(),
                        _ => continue,
                    };
                    if is_id(a) != Some(alias.as_str()) || !is_sym(toks.get(i + 1), ".") {
                        continue;
                    }
                    let Some(name) = named_by(b_word) else {
                        others += 1;
                        continue;
                    };
                    uses += 1;
                    if !needed_by.contains(&name) {
                        needed_by.push(name);
                    }
                    let at = places.of(a);
                    if text.get(at..at + alias.len()) != Some(alias.as_str()) {
                        return said(format!(
                            "{file}:{}: {alias}.{b_word} is not where it was read; rename it by hand",
                            a.span.line
                        ));
                    }
                    edits.push(Edit { from: at, to: at + alias.len(), text: new_alias.clone() });
                }
                let by_method = called(&toks, items.iter().copied());
                if !by_method.is_empty() {
                    adds.push(Needed::plain(&written(file, &now_module), &by_method));
                    needed_by.extend(by_method.into_iter().map(str::to_string));
                }
                // An import that names nothing is for what the module does by itself, which goes with the rest of it.
                if uses == 0 && !(all_goes && others == 0) {
                    continue;
                }
                let imported = file_items.iter().filter_map(import_of).any(|one| {
                    module_of(file, one.module) == now_module
                        && one.names.is_none()
                        && one.as_.unwrap_or(&new_alias) == new_alias
                });
                if !imported {
                    adds.push(Needed::whole(&written(file, &now_module), None));
                }
                if others == 0 {
                    let range = line_of(text, import_range(text, &toks, imp, import.module)?, false);
                    edits.push(Edit { from: range.0, to: range.1, text: String::new() });
                    left_by.push_back(file.clone());
                }
            }
        }
        if !edits.is_empty() || !adds.is_empty() {
            changed.set(file, add_imports(&tidy(&apply(text, &edits)), file, &adds)?);
            said_lines.push(format!("{file}: names them in {new_file}"));
        }
    }
    if now_module.is_empty() && !needed_by.is_empty() {
        return said(format!(
            "other files name {}, and no file imports {entry}; move to a module",
            needed_by.join(", ")
        ));
    }

    // The file they leave still names them, if anything there does; so may its test file.
    let uses_of = |text: &str| -> Out<Vec<String>> {
        let toks = tokens(text, "")?;
        let by_method = called(&toks, items.iter().copied());
        let bare = toks.iter().enumerate().filter(|(i, _)| !(*i > 0 && is_sym(toks.get(i - 1), ".")));
        let written: BTreeSet<String> = bare.filter_map(|(_, tok)| named_by(is_id(tok)?)).collect();
        Ok(names.iter().filter(|name| written.contains(*name) || by_method.contains(&name.as_str())).cloned().collect())
    };
    let still_used = uses_of(&rest)?;
    let test_file = if old_module.is_empty() {
        format!("{}.test.sky", entry.strip_suffix(".sky").unwrap_or(entry))
    } else {
        format!("{}.test.sky", old_module.replace('.', "/"))
    };
    let test_text = texts.get(&test_file).map(str::to_string);
    let test_uses = match &test_text {
        Some(text) if !all_goes || now_module.is_empty() => uses_of(text)?,
        _ => Vec::new(),
    };
    if let Some(test_text) = test_text.as_ref().filter(|_| all_goes && !now_module.is_empty()) {
        let new_test = format!("{}.test.sky", now_module.replace('.', "/"));
        if tree.read(&new_test).map_err(MoveError::Failed)?.is_some() {
            return said(format!(
                "{test_file} would go to {new_test}, which is there: put the tests of one in the other"
            ));
        }
        changed.set(&new_test, as_part_of(test_text, &test_file, &now_module)?);
        changed.set(&test_file, String::new());
    }
    if (!still_used.is_empty() || !test_uses.is_empty()) && now_module.is_empty() {
        let all: Vec<String> = still_used.iter().chain(&test_uses).cloned().collect();
        return said(format!("{old_file} still names {}, and a module does not import {entry}", all.join(", ")));
    }
    for (i, one) in items.iter().enumerate() {
        let name = name_of(one);
        let wanted =
            needed_by.contains(&name) || still_used.contains(&name) || test_uses.contains(&name) || one.exported;
        if wanted && !EXPORTED.is_match(&carried[i]) {
            carried[i] = LEAD.replace(&carried[i], "${1}export ").into_owned();
        }
    }
    // The front of a package keeps what it promises, and exports it from where it is now.
    let promised: Vec<String> = if package.is_some() && old_module.is_empty() {
        items.iter().filter(|one| one.exported).map(|one| name_of(one)).collect()
    } else {
        Vec::new()
    };
    if !promised.is_empty() {
        rest = add_imports(&rest, &old_file, &[Needed { exported: true, ..Needed::plain(&now_module, &promised) }])?;
    }
    let named_there: Vec<&String> = still_used.iter().filter(|name| !promised.contains(name)).collect();
    if !named_there.is_empty() {
        rest = add_imports(&rest, &old_file, &[Needed::plain(&now_module, &named_there)])?;
    }
    if let Some(test_text) = &test_text
        && !test_uses.is_empty()
    {
        changed.set(&test_file, add_imports(test_text, &test_file, &[Needed::plain(&now_module, &test_uses)])?);
    }

    // What the moved text names of the file it left comes with it, by an import of that file or of what it imported.
    // The name its `was` says is none of the file's.
    let carried_toks = tokens(&written_there, "")?;
    let dot_before = |i: usize| i > 0 && is_sym(carried_toks.get(i - 1), ".");
    let words: BTreeSet<&str> =
        carried_toks.iter().enumerate().filter(|(i, _)| !dot_before(*i)).filter_map(|(_, tok)| is_id(tok)).collect();
    let qualified: BTreeSet<&str> = carried_toks
        .iter()
        .enumerate()
        .filter(|(i, _)| is_sym(carried_toks.get(i + 1), "."))
        .filter_map(|(_, tok)| is_id(tok))
        .collect();
    let mut brought: Vec<Needed> = Vec::new();
    let own: Vec<&Item> = old_items
        .iter()
        .filter(|one| !moved.iter().any(|m| std::ptr::eq(*m, *one)) && moves_by_name(&one.kind))
        .collect();
    let mut from_old: Vec<String> =
        own.iter().map(|one| name_of(one)).filter(|name| words.contains(name.as_str())).collect();
    // The tags that are names of the file by themselves come with their enum.
    let alone = tags_alone(&old_items);
    for one in &own {
        if let ItemKind::Enum(found) = &one.kind
            && !from_old.contains(&found.name)
            && found.names().any(|tag| words.contains(tag) && alone.contains_key(tag))
        {
            from_old.push(found.name.clone());
        }
    }
    if !from_old.is_empty() {
        if old_module.is_empty() {
            let them = if from_old.len() == 1 { "it" } else { "them" };
            return said(format!(
                "what moves names {} of {entry}, which no module imports; move {them} too",
                from_old.join(", ")
            ));
        }
        let hidden: Vec<String> = own
            .iter()
            .filter(|one| from_old.contains(&name_of(one)) && !one.exported)
            .map(|one| name_of(one))
            .collect();
        let them = |all: &[String]| if all.len() == 1 { "it" } else { "them" };
        if !hidden.is_empty() {
            let them = them(&hidden);
            return said(format!(
                "what moves names {}, private to {old_file}; export {them}, or move {them} too",
                hidden.join(", ")
            ));
        }
        if !still_used.is_empty() {
            let together: Vec<String> = names.iter().chain(&from_old).map(|name| canon(name)).collect();
            return said(format!(
                "what moves names {} of {old_file}, which still names {}, and two files do not import each other; move {} too, in one command: {}",
                from_old.join(", "),
                still_used.join(", "),
                them(&from_old),
                together.join(",")
            ));
        }
    }
    // An interface that the moved text needs for its pures alone comes with it when it can: the text may call a method
    // of the same name that is none of its.
    if !old_module.is_empty() {
        for name in called(&carried_toks, own.iter().copied().filter(|one| one.exported)) {
            if !from_old.iter().any(|one| one == name) {
                from_old.push(name.to_string());
            }
        }
    }
    if !from_old.is_empty() {
        brought.push(Needed::plain(&old_module, &from_old));
    }
    // What works in a module though no one names it is of the program by an import: one that only the file that goes
    // has comes too.
    let only_here = |module: &str| -> Out<bool> {
        let file = file_of(module, entry);
        let items = texts.get(&file).map(|text| items_of(text, &file)).transpose()?.unwrap_or_default();
        let mut found = all_goes && items.iter().any(|one| works_unnamed(&one.kind));
        let others = texts.0.iter().filter(|(file, _)| file.ends_with(".sky") || is_view(file));
        for (file, text) in others.filter(|(file, _)| *file != old_file && *file != test_file) {
            found = found && !items_of(text, file)?.iter().filter_map(import_of).any(|one| one.module == module);
        }
        Ok(found)
    };
    for imp in old_items.iter().filter_map(import_of) {
        // What the file imported of the module the declarations go to is that module's own.
        if imp.module == now_module {
            continue;
        }
        let by_method = called_of(&carried_toks, &units, imp.module);
        if let Some(listed) = imp.names {
            let needed = |n: &&Alias| words.contains(n.as_.as_str()) || by_method.contains(&n.name);
            let taken: Vec<Alias> = listed.iter().filter(needed).cloned().collect();
            if !taken.is_empty() {
                brought.push(Needed::names(imp.module, taken));
            }
        } else if !by_method.is_empty()
            || qualified.contains(imp.as_.unwrap_or_else(|| own_name(imp.module)))
            || only_here(imp.module)?
        {
            brought.push(Needed::whole(imp.module, imp.as_));
        }
    }
    for one in old_items.iter().filter_map(brought_by).filter(|one| one.of_package) {
        let by_method = called_of(&carried_toks, &units, one.module);
        let needed = match one.names {
            Some(listed) => {
                let needed = |n: &&Alias| words.contains(n.as_.as_str()) || by_method.contains(&n.name);
                let taken: Vec<Alias> = listed.iter().filter(needed).cloned().collect();
                (!taken.is_empty()).then(|| Needed::names(one.module, taken))
            }
            None => (!by_method.is_empty() || qualified.contains(one.as_.unwrap_or_else(|| own_name(one.module))))
                .then(|| Needed::whole(one.module, one.as_)),
        };
        brought.extend(needed.map(|needed| Needed { of_package: true, ..needed }));
    }

    // In the order the file they leave has them.
    let mut in_order: Vec<usize> = (0..carried.len()).collect();
    in_order.sort_by_key(|at| ranges[*at].0);
    let heading = Some(heading.as_str()).filter(|heading| !heading.is_empty());
    let carried = heading.into_iter().chain(in_order.iter().map(|at| carried[*at].as_str()));
    let carried = carried.collect::<Vec<_>>().join("\n\n");
    let there = match texts.get(&new_file) {
        Some(text) => Some(text.to_string()),
        None => tree.read(&new_file).map_err(MoveError::Failed)?,
    };
    let new_text = match there {
        None => add_imports(&format!("{carried}\n"), &new_file, &brought)?,
        Some(there) => {
            let mut there_text = there.clone();
            let mut carried_text = carried;
            // The file they go to may import the module they leave whole, `import seats`: what it named through it,
            // `seats.give_back`, is now its own and named bare, and what the moved text names of the file it left is
            // named through that import, `seats.seats`, and not imported again by name, where it would hide the
            // module's name.
            let there_items = items_of(&there, &new_file)?;
            let whole = there_items
                .iter()
                .filter_map(import_of)
                .find(|one| one.module == old_module && one.names.is_none())
                .map(|one| one.as_.unwrap_or_else(|| own_name(&old_module)).to_string());
            if let Some(alias) = whole.filter(|_| !old_module.is_empty()) {
                let moving: Vec<String> =
                    names.iter().cloned().chain(tags.keys().map(|tag| (*tag).to_string())).collect();
                let edits: Vec<Edit> = qualified_uses(&there, &new_file, &alias, &moving)?
                    .into_iter()
                    .map(|at| Edit { from: at, to: at + alias.len() + 1, text: String::new() })
                    .collect();
                there_text = apply(&there, &edits);
                if !from_old.is_empty() {
                    let places = Places::new(&carried_text);
                    let toks = tokens(&carried_text, "")?;
                    let edits: Vec<Edit> = toks
                        .iter()
                        .enumerate()
                        .filter(|(i, tok)| {
                            is_id(tok).is_some_and(|s| from_old.iter().any(|n| n == s))
                                && !(*i > 0 && is_sym(toks.get(i - 1), "."))
                        })
                        .map(|(_, tok)| {
                            let at = places.of(tok);
                            Edit { from: at, to: at, text: format!("{alias}.") }
                        })
                        .collect();
                    carried_text = apply(&carried_text, &edits);
                    brought.retain(|one| one.module != old_module);
                }
            }
            // What it took by name of the module they leave is its own now.
            let there_items = items_of(&there_text, &new_file)?;
            let toks = tokens(&there_text, &new_file)?;
            let mut edits: Vec<Edit> = Vec::new();
            for imp in &there_items {
                let Some(import) = import_of(imp).filter(|one| one.module == old_module) else { continue };
                let Some(listed) = import.names else { continue };
                let left: Vec<Alias> =
                    listed.iter().filter(|n| !(names.contains(&n.name) && n.as_ == n.name)).cloned().collect();
                if left.len() < listed.len() {
                    let range = import_range(&there_text, &toks, imp, import.module)?;
                    let range = line_of(&there_text, range, !left.is_empty());
                    let again = Import { names: Some(&left), ..import };
                    let text = if left.is_empty() { String::new() } else { import_text(&again) };
                    edits.push(Edit { from: range.0, to: range.1, text });
                }
            }
            there_text = add_imports(&tidy(&apply(&there_text, &edits)), &new_file, &brought)?;
            format!("{}\n\n{carried_text}\n", there_text.trim_end())
        }
    };
    // The file they leave ends as a file ends, also when what moved was its last declaration.
    changed.set(&old_file, format!("{}\n", rest.trim_end()));
    changed.set(&new_file, new_text);
    let stored: Vec<String> =
        items.iter().filter(|one| STORED.contains(&item_kind(&one.kind))).map(|one| held(&name_of(one))).collect();
    let was = if stored.is_empty() { String::new() } else { format!(", with was {}", stored.join(", ")) };
    said_lines.insert(0, format!("{what} moved to {new_file}{was}"));

    // The program as it would be, compiled with its tests; imports the move added and nothing uses are taken away.
    let mut all: HashMap<String, String> = texts.0.iter().cloned().collect();
    for (file, text) in &changed.0 {
        all.insert(file.clone(), text.clone());
    }
    let mut is_brought = false;
    for round in 0.. {
        let memory = Overlay { tree, files: &all };
        let entry_text = all.get(entry).cloned().unwrap_or_default();
        let err = match resolve_program(&entry_text, &memory, entry, true).0 {
            Ok(_) => {
                // A module that no file imports is not part of the program, and what moved there would be lost: the
                // program imports what does something though no file names it, an effect that a window calls.
                let units = read_units(&entry_text, &memory, entry, false).0;
                if !units.as_ref().is_ok_and(|units| units.iter().any(|unit| unit.path == now_module)) {
                    if !is_brought && items.iter().any(|one| works_unnamed(&one.kind)) {
                        is_brought = true;
                        let text = add_imports(&entry_text, entry, &[Needed::whole(&now_module, None)])?;
                        all.insert(entry.to_string(), text.clone());
                        changed.set(entry, text);
                        said_lines.push(format!("{entry}: imports {now_module}, which no file names"));
                        continue;
                    }
                    return said(format!(
                        "no file would import {now_module}, so {what} would leave the program; nothing was written"
                    ));
                }
                // What works in the file they leave, though no one names it, is still part of the program: a file that
                // imported it for what moved goes on to.
                let left = items_of(&rest, &old_file)?;
                if old_module.is_empty()
                    || all_goes
                    || units.is_ok_and(|units| units.iter().any(|unit| unit.path == old_module))
                {
                    break;
                }
                left_by.make_contiguous().sort_by_key(|file| is_view(file));
                let importer = left_by.pop_front().filter(|_| left.iter().any(|one| works_unnamed(&one.kind)));
                let Some(file) = importer else {
                    if changed.get(&old_file).is_some_and(|text| !text.trim().is_empty()) {
                        changed.set(&old_file, left_alone(tree, &all, entry, &old_module)?);
                    }
                    said_lines.push(format!("{old_file}: no file imports it any more"));
                    break;
                };
                let text = all.get(&file).cloned().unwrap_or_default();
                let text = add_imports(&text, &file, &[Needed::whole(&old_module, None)])?;
                all.insert(file.clone(), text.clone());
                changed.set(&file, text);
                continue;
            }
            Err(Failure::Said(why)) => return Err(MoveError::Failed(why)),
            Err(Failure::Mistake(err)) => err,
        };
        let errors = err.into_each();
        let unused: Vec<&CompileError> = errors.iter().filter(|one| is_unused(one)).collect();
        if round > 3 || unused.is_empty() || unused.len() != errors.len() {
            // What was wrong before the move is no mistake of the move.
            let (errors, when) = match resolve_program(&source, tree, entry, true).0 {
                Err(Failure::Mistake(before)) => (
                    before.into_each(),
                    "the program does not compile as it is, and is mended before anything in it moves",
                ),
                _ => (errors, "after the move the program would not compile, so nothing was written"),
            };
            // An import that the move left with nothing to bring is none of what is wrong.
            let wrong: Vec<&CompileError> = errors.iter().filter(|one| !is_unused(one)).collect();
            let wrong = if wrong.is_empty() { errors.iter().collect() } else { wrong };
            let lines: Vec<String> = wrong.iter().map(|one| shown(one, entry)).collect();
            return said(format!("{when}:\n{}", lines.join("\n")));
        }
        for one in unused {
            let file = one.span.file().unwrap_or(entry).to_string();
            let Some(text) = all.get(&file).cloned() else { continue };
            let dropped = drop_unused(&text, &file, one)?;
            all.insert(file.clone(), dropped.clone());
            changed.set(&file, dropped);
        }
    }
    let internal = manifest.and_then(|manifest| manifest.internal).unwrap_or_default();
    if internal.contains(&old_file) && !internal.contains(&new_file) {
        said_lines.push(format!("sky.json: {old_file} is internal there, and {new_file} is not: write it there"));
    }
    // A file with nothing left in it goes, unless it is the program's own.
    let mut emptied = Vec::new();
    for file in [&old_file, &test_file] {
        if file != entry && changed.get(file).is_some_and(|text| text.trim().is_empty()) {
            changed.0.retain(|(one, _)| one != file);
            said_lines.push(if file == &test_file {
                format!("{file}: its tests are in {}.test.sky now", now_module.replace('.', "/"))
            } else {
                format!("{file}: nothing is left in it, so it is taken away")
            });
            emptied.push(file.clone());
        }
    }
    Ok(Moved { files: changed.0, emptied, said: said_lines })
}

fn is_unused(err: &CompileError) -> bool {
    err.reason.starts_with("nothing in this file uses ")
}

// What is left of a module that no file imports any more, without what it imports and no longer uses. Nothing checks
// it as it is: it is checked as if the program's file imported it.
fn left_alone(tree: &dyn Tree, files: &HashMap<String, String>, entry: &str, module: &str) -> Out<String> {
    let file = file_of(module, entry);
    let mut files = files.clone();
    let source = add_imports(files.get(entry).map_or("", String::as_str), entry, &[Needed::whole(module, None)])?;
    files.insert(entry.to_string(), source.clone());
    loop {
        let text = files.get(&file).cloned().unwrap_or_default();
        let Err(Failure::Mistake(err)) = resolve_program(&source, &Overlay { tree, files: &files }, entry, true).0
        else {
            return Ok(text);
        };
        let of_it = err.each().iter().find(|one| is_unused(one) && one.span.file() == Some(file.as_str()));
        let without = of_it.map_or(Ok(text.clone()), |one| drop_unused(&text, &file, one))?;
        if without == text {
            return Ok(text);
        }
        files.insert(file.clone(), without);
    }
}

// An import or a `use` the compiler says nothing uses, or the names of it that nothing uses, taken away.
fn drop_unused(text: &str, file: &str, error: &CompileError) -> Out<String> {
    let items = items_of(text, file)?;
    let Some(imp) = items
        .iter()
        .find(|one| one.kind.brings() && one.span.line == error.span.line && one.span.col == error.span.col)
    else {
        return Ok(text.to_string());
    };
    let Some(import) = brought_by(imp) else { return Ok(text.to_string()) };
    let toks = tokens(text, file)?;
    let range = import_range(text, &toks, imp, import.module)?;
    // A module that does something by itself is still imported, without its names.
    if error.help.as_ref().is_some_and(|help| help.starts_with("remove its names, ")) {
        let again = import_text(&Import { names: None, ..import });
        return Ok(apply(text, &[Edit { from: range.0, to: range.1, text: again }]));
    }
    let listed = LISTED.captures(&error.reason).and_then(|found| found.get(1)).map(|found| found.as_str().to_string());
    let (Some(names), Some(listed)) =
        (import.names, listed.filter(|_| !error.reason.starts_with("nothing in this file uses what")))
    else {
        let (from, to) = line_of(text, range, false);
        return Ok(tidy(&apply(text, &[Edit { from, to, text: String::new() }])));
    };
    let unused: Vec<&str> = listed.split(", ").collect();
    let left: Vec<Alias> = names.iter().filter(|n| !unused.contains(&n.as_.as_str())).cloned().collect();
    let (from, to) = line_of(text, range, !left.is_empty());
    let again = if left.is_empty() { String::new() } else { import_text(&Import { names: Some(&left), ..import }) };
    Ok(BLANK_RUNS.replace_all(&apply(text, &[Edit { from, to, text: again }]), "\n\n").into_owned())
}

// The files of a folder as the compiler reads them: a move works by the places it says.
struct AsRead(DiskTree);

impl Tree for AsRead {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        Ok(self.0.read(path)?.map(|raw| Form::read(&raw).0))
    }

    fn list(&self, dir: &str) -> Vec<String> {
        self.0.list(dir)
    }

    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        self.0.bytes(path)
    }

    fn at(&self, relative: &str) -> Option<Box<dyn Tree>> {
        self.0.at(relative)
    }
}

/// The move made in the folder of a program's file: each file written, in the form it had, those with nothing left in
/// them taken away, and what it did, said.
///
/// # Errors
/// A move that would not keep the program whole, said, with nothing written; or a failure of the disk.
pub fn move_in(file: &str, from: &str, to: &str) -> Out<Moved> {
    let dir = folder_of(file);
    let entry = Path::new(file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let tree = AsRead(DiskTree::new(&dir));
    let done = move_declaration(&tree, &entry, from, to)?;
    let form = |path: &str| tree.0.read(path).ok().flatten().map(|raw| Form::read(&raw).1);
    // A new file is written as the program's own is.
    let new = form(&entry).unwrap_or_default().beside();
    let failed = |full: &Path, why: &std::io::Error| MoveError::Failed(format!("{}: {why}", full.display()));
    for (path, text) in &done.files {
        let full = path.split('/').fold(dir.clone(), |at, part| at.join(part));
        full.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&full, form(path).unwrap_or(new).write(text)))
            .map_err(|why| failed(&full, &why))?;
    }
    for path in &done.emptied {
        let full = dir.join(path);
        std::fs::remove_file(&full).map_err(|why| failed(&full, &why))?;
    }
    Ok(done)
}

/// Runs `skelpy move`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_given(args) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    match move_in(&file, &args.pos[0], &args.pos[1]) {
        Ok(done) => {
            for line in &done.said {
                println!("{line}");
            }
            End::Code(0)
        }
        Err(MoveError::Said(why)) => {
            eprintln!("{why}");
            End::Code(1)
        }
        Err(MoveError::Failed(why)) => End::Failed(why),
    }
}
