//! The programs whose tests `skelpy test` runs, and whose benches `skelpy bench` does: the one of a file, or every one
//! under a folder. One that does not compile is said and kept, and the others run.

use crate::check::{entry_of, folder_of, join, lines_of, read_from};
use crate::reader::Reader;
use skelpy_core::check::program::Program;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::errors::render::{place, render_errors, render_found, render_note};
use skelpy_core::package::Failure;
use skelpy_core::package::read::{Reading, read_units};
use skelpy_core::syntax::ast::{Item, ItemKind};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::text::{counted, many};
use skelpy_core::value::json::Json;
use skelpy_core::value::number::grouped;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Narrow, Stopped};
use std::path::Path;
use std::sync::Arc;

/// What of its programs a command runs.
#[derive(Clone, Copy, Debug)]
pub enum Part {
    /// Their tests.
    Tests,
    /// Their benches.
    Benches,
}

impl Part {
    // One of them, as it is written.
    fn word(self) -> &'static str {
        match self {
            Part::Tests => "test",
            Part::Benches => "bench",
        }
    }

    fn written(self) -> &'static str {
        match self {
            Part::Tests => "test \"...\" { ... }",
            Part::Benches => "bench \"...\" { measure { ... } }",
        }
    }

    // Where they are among the items of a program.
    fn of(self, prog: &Program) -> &[usize] {
        match self {
            Part::Tests => &prog.tests,
            Part::Benches => &prog.benches,
        }
    }
}

/// What a command found in the programs it ran: said to who reads it as they run, and kept as JSON.
pub struct Programs {
    /// Who reads it.
    pub reader: Reader,
    part: Part,
    // The module, or the words of a name, of those that are asked for.
    only: Option<String>,
    // Whether they are asked for of one program.
    is_alone: bool,
    // The programs that ran, and how many tests or benches they had.
    ran: usize,
    count: usize,
    // Those that did not hold.
    failures: Vec<Json>,
    // Those that held with few of the values that were chosen for them.
    narrow: Vec<Json>,
    // The mistakes of the programs that do not compile.
    errors: Vec<Json>,
    not_run: usize,
}

/// A program that compiles, with those of its tests or of its benches that are asked for alone.
pub struct Compiled {
    /// The program.
    pub prog: Arc<Program>,
    /// Its file, as who reads names it.
    pub file: String,
    source: String,
    reading: Reading,
}

impl Programs {
    /// Nothing run yet, and which of the tests or of the benches are asked for.
    pub fn new(part: Part, reader: Reader, only: Option<&str>) -> Programs {
        Programs {
            reader,
            part,
            only: only.map(str::to_string),
            is_alone: false,
            ran: 0,
            count: 0,
            failures: Vec::new(),
            narrow: Vec::new(),
            errors: Vec::new(),
            not_run: 0,
        }
    }

    /// How many tests or benches did not hold.
    pub fn failed(&self) -> usize {
        self.failures.len()
    }

    /// Whether some were run, and every one held.
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty() && self.not_run == 0 && self.ran > 0
    }

    /// Runs the programs that a file or a folder names, each by `run`, and says what they came to.
    ///
    /// # Errors
    /// No program there, which is kept too.
    pub fn each(&mut self, target: &str, mut run: impl FnMut(&mut Programs, &Compiled)) -> Result<(), String> {
        let files = match programs_of(target) {
            Ok(files) => files,
            Err(why) => {
                self.unread(&why);
                return Err(why);
            }
        };
        self.is_alone = files.len() == 1;
        for path in &files {
            let Some(of) = self.compiled(path) else { continue };
            let count = self.part.of(&of.prog).len();
            if count > 0 {
                self.ran += 1;
                self.count += count;
                run(self, &of);
            } else if self.only.is_none() && !self.is_alone {
                self.reader.say(&format!("{}: no {}", of.file, many(self.part.word())));
            }
        }
        self.end(target);
        Ok(())
    }

    // The program of a file; one that does not compile is said and kept.
    fn compiled(&mut self, path: &str) -> Option<Compiled> {
        let (source, result, reading) = match read_from(&DiskTree::new(folder_of(path)), path, true) {
            Ok(read) => read,
            Err(why) => {
                self.not_run(&why);
                return None;
            }
        };
        let file = self.reader.name(path);
        match result {
            Ok(mut prog) => {
                if let Some(only) = &self.only {
                    let asked = self.part.of(&prog).iter().copied();
                    let asked = asked.filter(|at| is_asked(&prog.items[*at], path, only)).collect();
                    match self.part {
                        Part::Tests => prog.tests = asked,
                        Part::Benches => prog.benches = asked,
                    }
                }
                return Some(Compiled { prog: Arc::new(prog), file, source, reading });
            }
            Err(Failure::Said(why)) => self.not_run(&why),
            Err(Failure::Mistake(err)) => {
                let lines = lines_of(&source, &reading);
                let Json::List(mistakes) = diagnostics(&err, &file, &lines) else { unreachable!("a list of mistakes") };
                self.reader.warn(&render_errors(&err, &file, &lines, self.reader.pointers()));
                self.not_run += 1;
                self.errors.extend(mistakes);
            }
        }
        None
    }

    /// Says and keeps why a program did not run.
    pub fn not_run(&mut self, why: &str) {
        self.reader.warn(why);
        self.unread(why);
    }

    // What stopped a program from being read, kept as a mistake of no file.
    fn unread(&mut self, why: &str) {
        self.not_run += 1;
        self.errors.push(Json::Object(vec![("reason".into(), Json::Text(why.into()))]));
    }

    /// Says and keeps a test or a bench of a program that did not hold: where, and what was found there, with what more
    /// is known of the run that found it, in words after its name and in fields.
    pub fn failure(&mut self, of: &Compiled, name: &str, run: &str, stopped: &Stopped, more: Vec<(String, Json)>) {
        let Stopped { span, why, found, at: _ } = stopped;
        // A line between two that failed, as between two mistakes.
        let apart = if self.failures.is_empty() { "" } else { "\n" };
        let shown =
            render_found(&format!("\"{name}\"{run}: {why}"), span, found, &of.file, &lines_of(&of.source, &of.reading));
        self.reader.warn(&format!("{apart}{shown}"));
        let mut fields = vec![
            (self.part.word().to_string(), Json::Text(name.into())),
            ("file".into(), Json::Text(place(&of.file, span.file()))),
            ("line".into(), Json::Int(i64::from(span.line))),
            ("col".into(), Json::Int(i64::from(span.col))),
            ("reason".into(), Json::Text(why.clone())),
            ("found".into(), Json::List(found.iter().cloned().map(Json::Text).collect())),
        ];
        fields.extend(more);
        self.failures.push(Json::Object(fields));
    }

    /// Says and keeps a test that held with few of the values chosen for it, since what it was run with is then most often
    /// the smallest there are, and it says less than it seems to.
    pub fn narrow(&mut self, of: &Compiled, narrow: &Narrow) {
        let Narrow { test, span, made, kept } = narrow;
        let (kept_said, made_said) = (grouped(&kept.to_string(), ",", "."), grouped(&made.to_string(), ",", "."));
        let why = format!("\"{test}\" holds, with {kept_said} of the {made_said} values chosen for it");
        let help = "help: a where that leaves out most of them keeps the smallest, an empty list: take any value, and make \
                    one that holds of it on the first line of the test, let sorted = rows.sort()";
        let lines = lines_of(&of.source, &of.reading);
        self.reader.say(&render_note(&why, span, &[help.to_string()], &of.file, &lines));
        let whole = |n: u64| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
        self.narrow.push(Json::Object(vec![
            (self.part.word().to_string(), Json::Text(test.clone())),
            ("file".into(), Json::Text(place(&of.file, span.file()))),
            ("line".into(), Json::Int(i64::from(span.line))),
            ("col".into(), Json::Int(i64::from(span.col))),
            ("chosen".into(), whole(*made)),
            ("kept".into(), whole(*kept)),
        ]));
    }

    /// What they came to, as JSON, with what a command found of each of its benches, or how many tests ran.
    pub fn json(&self, benches: Option<Vec<Json>>) -> Json {
        let whole = |n: usize| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let mut fields = vec![
            ("ok".to_string(), Json::Bool(self.is_ok())),
            (many(self.part.word()), benches.map_or_else(|| whole(self.count), Json::List)),
            ("programs".into(), whole(self.ran)),
            ("failures".into(), Json::List(self.failures.clone())),
        ];
        // No bench has values chosen for it.
        if matches!(self.part, Part::Tests) {
            fields.push(("narrow".into(), Json::List(self.narrow.clone())));
        }
        fields.push(("errors".into(), Json::List(self.errors.clone())));
        Json::Object(fields)
    }

    // The last line: how many ran, and what did not.
    fn end(&mut self, target: &str) {
        let word = self.part.word();
        if self.ran == 0 {
            if self.not_run == 0 {
                let (target, written) = (self.reader.name(target), self.part.written());
                let said = match &self.only {
                    Some(only) => format!("no {word} in {target} is of a module {only}, or says it in its name"),
                    None => format!(
                        "no {} in {target}: write {written} in a file of the program, or in one beside it, app.test.sky",
                        many(word)
                    ),
                };
                self.reader.warn(&said);
            }
            return;
        }
        let failed = if self.failed() > 0 { format!(", {} failed", self.failed()) } else { String::new() };
        let others = match self.not_run {
            0 => String::new(),
            others => format!("; {} did not run", counted(others, "other program")),
        };
        let (count, programs) = (counted(self.count, word), counted(self.ran, "program"));
        self.reader.say(&format!("{count} in {programs}{failed}{others}"));
    }
}

// Whether a test or a bench is one of those `--only` asks for: of the module it names, whose test file is a part of it,
// or with its words in its name.
fn is_asked(item: &Item, entry: &str, only: &str) -> bool {
    let ItemKind::Test(test) = &item.kind else { return false };
    let entry = Path::new(entry).file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let module = item.span.file().unwrap_or(entry).strip_suffix(".sky");
    let module = module.map(|stem| stem.strip_suffix(".test").unwrap_or(stem).replace('/', "."));
    module.as_deref() == Some(only) || test.name.contains(only)
}

// The programs a file or a folder names: a folder with a sky.json that names its main is one, and any other folder holds
// programs.
fn programs_of(target: &str) -> Result<Vec<String>, String> {
    let at = Path::new(target);
    if !at.exists() {
        return Err(format!("no file or folder {target}"));
    }
    if at.is_dir() && !at.join("sky.json").exists() {
        return Ok(programs_under(target));
    }
    Ok(vec![entry_of(target)?])
}

/// The `.sky` files under a folder whose tests and benches run: not those of installed packages, of a build, or of hidden
/// folders, and not a file that another one imports, which is a module of that program and is tested with it.
fn programs_under(dir: &str) -> Vec<String> {
    let all = files_under(dir);
    let mut imported: Vec<String> = Vec::new();
    for path in &all {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let at = Path::new(path);
        let folder = at.parent().map_or_else(|| ".".to_string(), |dir| dir.to_string_lossy().into_owned());
        let folder = if folder.is_empty() { ".".to_string() } else { folder };
        let entry = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        // What is wrong in it is said when it is run, as a part of the program that imports it.
        let (_, reading) = read_units(&read_source(&text), &DiskTree::new(Path::new(&folder)), &entry, false);
        for (file, _) in &reading.sources {
            if file.ends_with(".sky") && *file != entry {
                imported.push(join(&folder, file));
            }
        }
    }
    all.into_iter().filter(|path| !imported.contains(path)).collect()
}

fn files_under(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries.filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
        })
        .unwrap_or_default();
    names.sort_by(|a, b| skelpy_core::text::order(a, b));
    let mut out = Vec::new();
    for name in names {
        if name.starts_with('.') || ["packages", "node_modules", "dist", "release"].contains(&name.as_str()) {
            continue;
        }
        let path = join(dir, &name);
        if Path::new(&path).is_dir() {
            out.extend(files_under(&path));
        } else if name.ends_with(".sky") && !name.ends_with(".test.sky") {
            // A test file is run with the module it tests, and is not a program.
            out.push(path);
        }
    }
    out
}
