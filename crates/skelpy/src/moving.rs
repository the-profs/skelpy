//! `skelpy move orders.place billing.place`: a declaration moved to another module, with every file that names it
//! rewritten, and the `was` that keeps the log readable written on it. Nothing is written until the program, as it would
//! be after the move, compiles and its tests compile; an import that the move made and nothing uses is taken away, as
//! the compiler says. A view that names them is rewritten as a module is, in its setup and its template. See
//! docs/design/modules.md.

use crate::End;
use crate::args::Parsed;
use crate::check::entry_of;
use regex::Regex;
use skelpy_core::check::names::declared_name;
use skelpy_core::errors::CompileError;
use skelpy_core::package::read::{read_units, resolve_program};
use skelpy_core::package::{Failure, Tree};
use skelpy_core::syntax::ast::{Alias, Item, ItemKind};
use skelpy_core::syntax::lexer::{StrPart, Tok, TokKind, lex};
use skelpy_core::syntax::parser::{item_kind, parse};
use skelpy_core::syntax::view::{parse_view, view_code};
use skelpy_runtime::disk::DiskTree;
use std::collections::{BTreeSet, HashMap};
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

/// What a move did: each file it writes, by its path, and what it says.
pub struct Moved {
    pub files: Vec<(String, String)>,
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
    format!("{}:{}:{}: {}", err.span.file.as_deref().unwrap_or(entry), err.span.line, err.span.col, err.reason)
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

fn last_part(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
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
                walk(lex(&src, None, Some(&span)).map_err(|err| MoveError::Said(err.reason))?, out)?;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    if is_view(file) {
        let name: Arc<str> = file.into();
        for (src, at) in view_code(text, &name).map_err(|err| MoveError::Said(shown(&err, file)))? {
            walk(lex(&src, None, Some(&at)).map_err(|err| MoveError::Said(err.reason))?, &mut out)?;
        }
    } else {
        walk(lex(text, None, None).map_err(|err| MoveError::Said(err.reason))?, &mut out)?;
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
    while last > start && lines[last].trim().is_empty() {
        last -= 1;
    }
    // A comment just above the next declaration is that one's, not this one's.
    while last > start && lines[last].trim().starts_with("//") {
        last -= 1;
    }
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

// An import as the program writes it.
struct Import<'a> {
    module: &'a str,
    as_: Option<&'a str>,
    names: Option<&'a [Alias]>,
    exported: bool,
}

fn import_text(item: &Import<'_>) -> String {
    let head = format!("{}import {}", if item.exported { "export " } else { "" }, item.module);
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

fn plain(name: &str) -> Alias {
    Alias { name: name.to_string(), as_: name.to_string() }
}

fn by_names(module: &str, names: &[Alias]) -> String {
    import_text(&Import { module, as_: None, names: Some(names), exported: false })
}

fn import_of(item: &Item) -> Option<Import<'_>> {
    match &item.kind {
        ItemKind::Import { module, as_, names, .. } => {
            Some(Import { module, as_: as_.as_deref(), names: names.as_deref(), exported: item.exported })
        }
        _ => None,
    }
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
        && matches!(&toks[index - 1].kind, TokKind::Kw(s) if s == "export")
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

// Where a new import goes: after the last import or use of the file, or at its top; in a view, inside its setup.
fn add_imports(text: &str, items: &[Item], adds: &[String], file: &str) -> String {
    if adds.is_empty() {
        return text.to_string();
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let heads: Vec<&Item> =
        items.iter().filter(|item| matches!(item.kind, ItemKind::Import { .. } | ItemKind::Use { .. })).collect();
    let adds: Vec<String> =
        if is_view(file) { adds.iter().map(|add| format!("  {add}")).collect() } else { adds.to_vec() };
    if heads.is_empty() && is_view(file) {
        let at = lines.iter().position(|line| SETUP.is_match(line)).map_or(0, |at| at + 1);
        lines.splice(at..at, adds);
        return lines.join("\n");
    }
    if heads.is_empty() {
        return format!("{}\n\n{text}", adds.join("\n"));
    }
    let after = heads.iter().map(|item| item.span.line as usize).max().unwrap_or(1);
    // An import may take more than one line: the new ones go after the line that closes it.
    let mut line = after - 1;
    while line + 1 < lines.len() && lines[line].contains('{') && !lines[line].contains('}') {
        line += 1;
    }
    lines.splice(line + 1..=line, adds);
    lines.join("\n")
}

// An import taken away from a view takes its line with it, which its setup indents; one written again keeps it.
fn line_of(text: &str, file: &str, (from, to): (usize, usize), kept: bool) -> (usize, usize) {
    if kept || !is_view(file) {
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

/// The program's files as they would be, over the folder as it is.
struct Overlay<'a> {
    tree: &'a dyn Tree,
    files: &'a HashMap<String, String>,
}

impl Tree for Overlay<'_> {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        match self.files.get(path) {
            Some(text) => Ok(Some(text.clone())),
            None => self.tree.read(path),
        }
    }

    fn list(&self, dir: &str) -> Vec<String> {
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let mut names: BTreeSet<String> = self.tree.list(dir).into_iter().collect();
        for path in self.files.keys() {
            if let Some(rest) = path.strip_prefix(&prefix) {
                names.insert(rest.split('/').next().unwrap_or(rest).to_string());
            }
        }
        names.into_iter().collect()
    }

    // An asset a view names, a stylesheet or an image, is read as bytes, and is there as it is.
    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        match self.files.get(path) {
            Some(text) => Ok(Some(text.as_bytes().to_vec())),
            None => self.tree.bytes(path),
        }
    }

    fn at(&self, relative: &str) -> Option<Box<dyn Tree>> {
        self.tree.at(relative)
    }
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

/// `from` is one declaration or several of one module, `orders.place,orders.Order`; `to` is the module they go to,
/// `billing`, or, for one declaration, its name there, `billing.place`, which keeps the name.
///
/// # Errors
/// A move that would not keep the program whole, said; or a failure of the disk.
#[allow(clippy::too_many_lines, reason = "the move as the first build makes it, step by step")]
pub fn move_declaration(tree: &dyn Tree, entry: &str, from: &str, to: &str) -> Out<Moved> {
    let Some(source) = tree.read(entry).map_err(MoveError::Failed)? else { return said(format!("no file {entry}")) };
    let parts: Vec<(String, String)> = from.split(',').map(|one| split(one.trim())).collect();
    let old_module = parts[0].0.clone();
    if parts.iter().any(|(module, _)| *module != old_module) {
        return said("what moves together is in one module");
    }
    let names: Vec<String> = parts.iter().map(|(_, name)| name.clone()).collect();
    let (to_module, to_name) = split(to);
    let now_module = if names.len() == 1 && to_name == names[0] { to_module } else { to.to_string() };
    if !MODULE.is_match(&now_module) {
        return said(format!(
            "{to} is not a module: a module is named by its path, in lower case, as billing or billing.invoices"
        ));
    }
    if old_module == now_module {
        return said(format!("{from} is in {} already", file_of(&old_module, entry)));
    }
    let (read, reading) = read_units(&source, tree, entry, true);
    if let Err(Failure::Mistake(err)) = &read {
        return said(shown(err, entry));
    }
    let mut texts = Texts(vec![(entry.to_string(), source.clone())]);
    for (file, text) in &reading.sources {
        if file != entry {
            texts.set(file, text.clone());
        }
    }
    let old_file = file_of(&old_module, entry);
    let new_file = file_of(&now_module, entry);
    let Some(old_text) = texts.get(&old_file).map(str::to_string) else {
        return said(format!("{old_file} is not a file of the program"));
    };
    let old_items = items_of(&old_text, &old_file)?;
    let mut items: Vec<&Item> = Vec::new();
    for name in &names {
        let found = old_items.iter().find(|one| {
            !matches!(one.kind, ItemKind::Import { .. } | ItemKind::Use { .. } | ItemKind::Test(_) | ItemKind::Every(_))
                && declared_name(&one.kind) == Some(name.as_str())
        });
        let Some(found) = found else { return said(format!("{old_file} has no declaration {name}")) };
        items.push(found);
    }
    let mut moved: Vec<&Item> = items.clone();
    moved.extend(old_items.iter().filter(|one| matches!(&one.kind, ItemKind::Migrate(m) if names.contains(&m.record))));
    let canon = |name: &str| if old_module.is_empty() { name.to_string() } else { format!("{old_module}.{name}") };
    let name_of = |item: &Item| declared_name(&item.kind).unwrap_or("").to_string();

    // The text that moves, with `was` where its name is stored, and `export` where another file will name it.
    let lines: Vec<&str> = old_text.split('\n').collect();
    let ranges: Vec<(usize, usize)> =
        moved.iter().map(|one| item_lines(&lines, &old_items, one)).collect::<Out<_>>()?;
    let mut carried: Vec<String> = Vec::new();
    for (one, (first, last)) in moved.iter().zip(&ranges) {
        let text = lines[*first..=*last].join("\n");
        let kind = item_kind(&one.kind);
        let stored = items.iter().any(|item| std::ptr::eq(*item, *one)) && STORED.contains(&kind);
        carried.push(if stored { with_was(&text, kind, &canon(&name_of(one)))? } else { text });
    }
    let keep: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !ranges.iter().any(|(first, last)| i >= first && i <= last))
        .map(|(_, line)| *line)
        .collect();
    let mut rest = tidy(&keep.join("\n"));

    // Which files name them, and how: through an import of their names, or through their module.
    let new_alias = last_part(&now_module).to_string();
    let mut changed = Texts::default();
    let mut said_lines: Vec<String> = Vec::new();
    let mut needed_by: Vec<String> = Vec::new();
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
        let mut adds: Vec<String> = Vec::new();
        for imp in &file_items {
            let Some(import) = import_of(imp) else { continue };
            if module_of(file, import.module) != old_module {
                continue;
            }
            if let Some(listed) = import.names {
                let taken: Vec<Alias> = listed.iter().filter(|n| names.contains(&n.name)).cloned().collect();
                if taken.is_empty() {
                    continue;
                }
                let left: Vec<Alias> = listed.iter().filter(|n| !names.contains(&n.name)).cloned().collect();
                let range = line_of(text, file, import_range(text, &toks, imp, import.module)?, !left.is_empty());
                let again =
                    if left.is_empty() { String::new() } else { import_text(&Import { names: Some(&left), ..import }) };
                edits.push(Edit { from: range.0, to: range.1, text: again });
                adds.push(by_names(&written(file, &now_module), &taken));
                for n in &taken {
                    if !needed_by.contains(&n.name) {
                        needed_by.push(n.name.clone());
                    }
                }
            } else {
                let alias = import.as_.unwrap_or_else(|| last_part(import.module)).to_string();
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
                    if !names.iter().any(|n| n == b_word) {
                        others += 1;
                        continue;
                    }
                    uses += 1;
                    if !needed_by.iter().any(|n| n == b_word) {
                        needed_by.push(b_word.to_string());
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
                if uses == 0 {
                    continue;
                }
                let imported = file_items.iter().filter_map(import_of).any(|one| {
                    module_of(file, one.module) == now_module
                        && one.names.is_none()
                        && one.as_.unwrap_or(&new_alias) == new_alias
                });
                if !imported {
                    adds.push(import_text(&Import {
                        module: &written(file, &now_module),
                        as_: None,
                        names: None,
                        exported: false,
                    }));
                }
                if others == 0 {
                    let range = line_of(text, file, import_range(text, &toks, imp, import.module)?, false);
                    edits.push(Edit { from: range.0, to: range.1, text: String::new() });
                }
            }
        }
        if !edits.is_empty() || !adds.is_empty() {
            let next = tidy(&apply(text, &edits));
            let next_items = items_of(&next, file)?;
            changed.set(file, add_imports(&next, &next_items, &adds, file));
            said_lines.push(format!("{file}: names them in {new_file}"));
        }
    }
    if now_module.is_empty() && !needed_by.is_empty() {
        return said(format!(
            "other files name {}, and no file imports the program's own file; move to a module",
            needed_by.join(", ")
        ));
    }

    // The file they leave still names them, if anything there does; so may its test file.
    let uses_of = |text: &str| -> Out<Vec<String>> {
        let toks = tokens(text, "")?;
        Ok(names
            .iter()
            .filter(|name| {
                toks.iter()
                    .enumerate()
                    .any(|(i, tok)| is_id(tok) == Some(name.as_str()) && !(i > 0 && is_sym(toks.get(i - 1), ".")))
            })
            .cloned()
            .collect())
    };
    let still_used = uses_of(&rest)?;
    let test_file = if old_module.is_empty() {
        format!("{}.test.sky", entry.strip_suffix(".sky").unwrap_or(entry))
    } else {
        format!("{}.test.sky", old_module.replace('.', "/"))
    };
    let test_text = texts.get(&test_file).map(str::to_string);
    let test_uses = match &test_text {
        Some(text) => uses_of(text)?,
        None => Vec::new(),
    };
    if (!still_used.is_empty() || !test_uses.is_empty()) && now_module.is_empty() {
        let all: Vec<String> = still_used.iter().chain(&test_uses).cloned().collect();
        return said(format!(
            "{old_file} still names {}, and a module does not import the program's own file",
            all.join(", ")
        ));
    }
    for (i, one) in items.iter().enumerate() {
        let name = name_of(one);
        let wanted =
            needed_by.contains(&name) || still_used.contains(&name) || test_uses.contains(&name) || one.exported;
        if wanted && !EXPORTED.is_match(&carried[i]) {
            carried[i] = LEAD.replace(&carried[i], "${1}export ").into_owned();
        }
    }
    let to_import = |used: &[String]| by_names(&now_module, &used.iter().map(|name| plain(name)).collect::<Vec<_>>());
    if !still_used.is_empty() {
        let rest_items = items_of(&rest, &old_file)?;
        rest = add_imports(&rest, &rest_items, &[to_import(&still_used)], "");
    }
    if let Some(test_text) = &test_text
        && !test_uses.is_empty()
    {
        let test_items = items_of(test_text, &test_file)?;
        changed.set(&test_file, add_imports(test_text, &test_items, &[to_import(&test_uses)], ""));
    }

    // What the moved text names of the file it left comes with it, by an import of that file or of what it imported.
    let joined = carried.join("\n");
    let carried_toks = tokens(&joined, "")?;
    let dot_before = |i: usize| i > 0 && is_sym(carried_toks.get(i - 1), ".");
    let words: BTreeSet<&str> =
        carried_toks.iter().enumerate().filter(|(i, _)| !dot_before(*i)).filter_map(|(_, tok)| is_id(tok)).collect();
    let qualified: BTreeSet<&str> = carried_toks
        .iter()
        .enumerate()
        .filter(|(i, _)| is_sym(carried_toks.get(i + 1), "."))
        .filter_map(|(_, tok)| is_id(tok))
        .collect();
    let mut brought: Vec<String> = Vec::new();
    let own: Vec<&Item> = old_items
        .iter()
        .filter(|one| {
            !moved.iter().any(|m| std::ptr::eq(*m, *one))
                && declared_name(&one.kind).is_some()
                && !matches!(one.kind, ItemKind::Test(_) | ItemKind::Every(_))
        })
        .collect();
    let mut from_old: Vec<String> =
        own.iter().map(|one| name_of(one)).filter(|name| words.contains(name.as_str())).collect();
    // An enum's tags are names of the file too, and come with their enum.
    for one in &own {
        if let ItemKind::Enum(found) = &one.kind
            && !from_old.contains(&found.name)
            && found.tags.iter().any(|tag| words.contains(tag.as_str()))
        {
            from_old.push(found.name.clone());
        }
    }
    if !from_old.is_empty() {
        if old_module.is_empty() {
            let them = if from_old.len() == 1 { "it" } else { "them" };
            return said(format!(
                "what moves names {} of the program's own file, which no module imports; move {them} too",
                from_old.join(", ")
            ));
        }
        let hidden: Vec<String> = own
            .iter()
            .filter(|one| from_old.contains(&name_of(one)) && !one.exported)
            .map(|one| name_of(one))
            .collect();
        if !hidden.is_empty() {
            let them = if hidden.len() == 1 { "it" } else { "them" };
            return said(format!(
                "what moves names {}, private to {old_file}; export {them}, or move {them} too",
                hidden.join(", ")
            ));
        }
        brought.push(by_names(&old_module, &from_old.iter().map(|name| plain(name)).collect::<Vec<_>>()));
    }
    for imp in old_items.iter().filter_map(import_of) {
        // What the file imported of the module the declarations go to is that module's own.
        if imp.module == now_module {
            continue;
        }
        if let Some(listed) = imp.names {
            let taken: Vec<Alias> = listed.iter().filter(|n| words.contains(n.as_.as_str())).cloned().collect();
            if !taken.is_empty() {
                brought.push(by_names(imp.module, &taken));
            }
        } else if qualified.contains(imp.as_.unwrap_or_else(|| last_part(imp.module))) {
            brought.push(import_text(&Import { module: imp.module, as_: imp.as_, names: None, exported: false }));
        }
    }
    for one in &old_items {
        if let ItemKind::Use { package, names: listed, as_ } = &one.kind {
            let alias = as_.as_deref().unwrap_or_else(|| last_part(package));
            let by_name = listed.as_ref().is_some_and(|listed| listed.iter().any(|n| words.contains(n.as_.as_str())));
            if by_name || qualified.contains(alias) {
                said_lines.push(format!("{new_file}: write the use of {package} it needs, as {old_file} has it"));
            }
        }
    }

    let there = match texts.get(&new_file) {
        Some(text) => Some(text.to_string()),
        None => tree.read(&new_file).map_err(MoveError::Failed)?,
    };
    let new_text = match there {
        None => {
            let head = if brought.is_empty() { String::new() } else { format!("{}\n\n", brought.join("\n")) };
            format!("{head}{}\n", carried.join("\n\n"))
        }
        Some(there) => {
            let mut there_text = there.clone();
            let mut carried_text = carried.join("\n\n");
            let mut wanted = brought.clone();
            // The file they go to may import the module they leave whole, `import seats`: what it named through it,
            // `seats.give_back`, is now its own and named bare, and what the moved text names of the file it left is
            // named through that import, `seats.seats`, and not imported again by name, where it would hide the
            // module's name.
            let there_items = items_of(&there, &new_file)?;
            let whole = there_items
                .iter()
                .filter_map(import_of)
                .find(|one| one.module == old_module && one.names.is_none())
                .map(|one| one.as_.unwrap_or_else(|| last_part(&old_module)).to_string());
            if let Some(alias) = whole.filter(|_| !old_module.is_empty()) {
                let edits: Vec<Edit> = qualified_uses(&there, &new_file, &alias, &names)?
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
                    let by_name = by_names(&old_module, &from_old.iter().map(|name| plain(name)).collect::<Vec<_>>());
                    wanted.retain(|line| *line != by_name);
                }
            }
            let there_items = items_of(&there_text, &new_file)?;
            let present: Vec<String> = there_items.iter().filter_map(import_of).map(|one| import_text(&one)).collect();
            let missing: Vec<String> = wanted.into_iter().filter(|line| !present.contains(line)).collect();
            format!("{}\n\n{carried_text}\n", add_imports(&there_text, &there_items, &missing, "").trim_end())
        }
    };
    // The file they leave ends as a file ends, also when what moved was its last declaration.
    changed.set(&old_file, format!("{}\n", rest.trim_end()));
    changed.set(&new_file, new_text);
    let stored: Vec<String> =
        items.iter().filter(|one| STORED.contains(&item_kind(&one.kind))).map(|one| canon(&name_of(one))).collect();
    let was = if stored.is_empty() { String::new() } else { format!(", with was {}", stored.join(", ")) };
    said_lines.insert(0, format!("{} moved to {new_file}{was}", names.join(", ")));

    // The program as it would be, compiled with its tests; imports the move added and nothing uses are taken away.
    let mut all: HashMap<String, String> = texts.0.iter().cloned().collect();
    for (file, text) in &changed.0 {
        all.insert(file.clone(), text.clone());
    }
    for round in 0.. {
        let memory = Overlay { tree, files: &all };
        let entry_text = all.get(entry).cloned().unwrap_or_default();
        let err = match resolve_program(&entry_text, &memory, entry, true).0 {
            Ok(_) => {
                // A module that no file imports is not part of the program, and what moved there would be lost.
                let units = read_units(&entry_text, &memory, entry, false).0;
                if !units.is_ok_and(|units| units.iter().any(|unit| unit.path == now_module)) {
                    return said(format!(
                        "no file would import {now_module}, so {} would leave the program; nothing was written",
                        names.join(", ")
                    ));
                }
                break;
            }
            Err(Failure::Said(why)) => return Err(MoveError::Failed(why)),
            Err(Failure::Mistake(err)) => err,
        };
        let errors: Vec<CompileError> = if err.all.is_empty() { vec![err] } else { err.all.clone() };
        let unused: Vec<&CompileError> =
            errors.iter().filter(|one| one.reason.starts_with("nothing in this file uses ")).collect();
        if round > 3 || unused.is_empty() || unused.len() != errors.len() {
            let lines: Vec<String> = errors.iter().map(|one| shown(one, entry)).collect();
            return said(format!(
                "after the move the program would not compile, so nothing was written:\n{}",
                lines.join("\n")
            ));
        }
        for one in unused {
            let file = one.span.file.as_deref().unwrap_or(entry).to_string();
            let Some(text) = all.get(&file).cloned() else { continue };
            let dropped = drop_unused(&text, &file, one)?;
            all.insert(file.clone(), dropped.clone());
            changed.set(&file, dropped);
        }
    }
    Ok(Moved { files: changed.0, said: said_lines })
}

// An import the compiler says nothing uses, or the names of it that nothing uses, taken away.
fn drop_unused(text: &str, file: &str, error: &CompileError) -> Out<String> {
    let items = items_of(text, file)?;
    let Some(imp) = items.iter().find(|one| {
        matches!(one.kind, ItemKind::Import { .. })
            && one.span.line == error.span.line
            && one.span.col == error.span.col
    }) else {
        return Ok(text.to_string());
    };
    let Some(import) = import_of(imp) else { return Ok(text.to_string()) };
    let toks = tokens(text, file)?;
    let range = import_range(text, &toks, imp, import.module)?;
    let listed = LISTED.captures(&error.reason).and_then(|found| found.get(1)).map(|found| found.as_str().to_string());
    let (Some(names), Some(listed)) =
        (import.names, listed.filter(|_| !error.reason.starts_with("nothing in this file uses what")))
    else {
        let (from, to) = line_of(text, file, range, false);
        return Ok(tidy(&apply(text, &[Edit { from, to, text: String::new() }])));
    };
    let unused: Vec<&str> = listed.split(", ").collect();
    let left: Vec<Alias> = names.iter().filter(|n| !unused.contains(&n.as_.as_str())).cloned().collect();
    let (from, to) = line_of(text, file, range, !left.is_empty());
    let again = if left.is_empty() { String::new() } else { import_text(&Import { names: Some(&left), ..import }) };
    Ok(BLANK_RUNS.replace_all(&apply(text, &[Edit { from, to, text: again }]), "\n\n").into_owned())
}

/// Runs `skelpy move`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_of(&args.pos[2]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let at = Path::new(&file);
    let dir = at.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let entry = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let tree = DiskTree::new(dir);
    match move_declaration(&tree, &entry, &args.pos[0], &args.pos[1]) {
        Ok(done) => {
            for (path, text) in &done.files {
                let full = path.split('/').fold(dir.to_path_buf(), |at, part| at.join(part));
                let made =
                    full.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&full, text));
                if let Err(why) = made {
                    return End::Failed(format!("{}: {why}", full.display()));
                }
            }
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
