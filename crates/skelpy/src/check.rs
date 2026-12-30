//! `skelpy check`: compile a program and say every mistake, without running it.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::fix::fix_program;
use crate::operate::logs_of;
use crate::reader::Reader;
use crate::site::{Site, refused};
use skelpy_core::check::program::Program;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::errors::render::{COMMAND, render_errors};
use skelpy_core::package::read::{
    Reading, files_of, front_in, manifest_in, read_units, resolve_as_written, resolve_program,
};
use skelpy_core::package::{Failure, Tree};
use skelpy_core::syntax::ast::{Secret, Source};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::text::counted;
use skelpy_core::value::json::Json;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::log::lost;
use skelpy_runtime::outside::Link;
use skelpy_runtime::outside::check::{Statement, problems_of, statements_of};
use skelpy_runtime::world::{SealedAway, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The `.sky` file of a program given by its folder, its sky.json, one of its views, or one of the modules it reads: the
/// `main` of its sky.json, and the front of a package. Written with `/`, as Skelpy writes every path it makes, so a
/// mistake says `app/app.sky` on every system.
///
/// # Errors
///
/// A folder without a sky.json, or one that holds neither a program's file nor a package's front.
pub fn entry_of(path: &str) -> Result<String, String> {
    let at = Path::new(path);
    // The manifest of a program names the program of its folder, as agents of the measure gave it.
    if at.file_name().is_some_and(|name| name == "sky.json") && at.is_file() {
        return entry_of(&folder_of(path).to_string_lossy());
    }
    if path.ends_with(".skyview") && at.is_file() {
        return entry_of_view(path);
    }
    if !at.is_dir() {
        return Ok(reader_of(at).unwrap_or_else(|| path.to_string()));
    }
    match main_in(at)? {
        Some(main) => Ok(join(path, &main)),
        None if at.join("sky.json").exists() => Err(format!(
            "{} names no main, and its folder has no lib.sky: a program says \"main\": \"app.sky\", and the front \
             of a package of several files is lib.sky",
            join(path, "sky.json")
        )),
        None => Err(format!(
            "{path} is a folder without sky.json: give the program's .sky file, or write \"main\" in its sky.json"
        )),
    }
}

/// The `.sky` file of the program a view is of, that of its folder or of the nearest one above, since none is a program
/// by itself. The view need not be there yet.
///
/// # Errors
/// As [`entry_of`] has.
pub fn entry_of_view(path: &str) -> Result<String, String> {
    entry_of(&program_folder(Path::new(path)).unwrap_or_else(|| folder_of(path)).to_string_lossy())
}

/// The file of the program a command is of: the one that it names, or without one that of this folder, or of the nearest
/// above with a `sky.json`.
///
/// # Errors
/// No program there, saying what to write.
pub fn entry_given(args: &Parsed) -> Result<String, String> {
    if let Some(given) = &args.program {
        return entry_of(given);
    }
    let Some(folder) = program_folder(Path::new("sky.json")) else {
        return Err("no program is given, and neither this folder nor one above has a sky.json: \
                    give the program first, by its .sky file or its folder"
            .into());
    };
    entry_of(&folder.to_string_lossy())
}

// The file of the program in a folder: the main its sky.json names, or the front of a package, which names none.
fn main_in(dir: &Path) -> Result<Option<String>, String> {
    let tree = DiskTree::new(dir);
    let manifest = match manifest_in(&tree) {
        Ok(manifest) => manifest,
        Err(Failure::Said(why)) => return Err(why),
        Err(Failure::Mistake(err)) => return Err(err.reason.clone()),
    };
    Ok(manifest.and_then(|manifest| manifest.main.clone().or_else(|| front_in(&tree, &manifest))))
}

// The folder of the program that a file is in, its own or the nearest one above with a sky.json, as the file is given: by
// its path from here, and from the root when it is above here.
fn program_folder(at: &Path) -> Option<PathBuf> {
    let above = |at: &Path| {
        let dir = at.parent()?.ancestors().find(|dir| dir.join("sky.json").is_file())?;
        Some(if dir.as_os_str().is_empty() { PathBuf::from(".") } else { dir.to_path_buf() })
    };
    above(at).or_else(|| if at.is_relative() { above(&std::path::absolute(at).ok()?) } else { None })
}

// The file of the program that reads a file as one of its modules, or as the test file beside one, so that it is checked
// as what it is: by itself, its imports of what the program knows would be mistakes. None of a file that is a program's
// own, or that no program reads. A program that cannot be read to its end is said to have it, since its mistake comes
// before any of this file.
fn reader_of(at: &Path) -> Option<String> {
    let dir = program_folder(at)?;
    let main = main_in(&dir).ok()??;
    let from = |at: &Path| std::path::absolute(at).ok();
    let within = from(at)?.strip_prefix(from(&dir)?).ok()?.to_string_lossy().replace('\\', "/");
    let text = std::fs::read_to_string(dir.join(&main)).ok().filter(|_| within != main)?;
    let (units, reading) = read_units(&read_source(&text), &DiskTree::new(&dir), &main, true);
    let read = units.is_err() || reading.sources.iter().any(|(file, _)| *file == within);
    read.then(|| join(&dir.to_string_lossy(), &main))
}

/// Two paths joined with `/`, `.` and empty parts left out and `..` taking the part before it away, as Node's `join`.
pub fn join(dir: &str, file: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let absolute = dir.starts_with('/');
    for part in dir.split(['/', '\\']).chain(file.split('/')) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// The program of a file, read as the compiler reads it, with every file of its folder it reads; with `tests`, the test
/// file beside each module is read as part of it.
pub fn read_program(file: &str, tests: bool) -> Result<(String, Result<Program, Failure>, Reading), String> {
    read_from(&DiskTree::new(folder_of(file)), file, tests)
}

/// The folder of a program's file, `.` for one named alone.
pub fn folder_of(file: &str) -> std::path::PathBuf {
    let dir = Path::new(file).parent().filter(|dir| !dir.as_os_str().is_empty());
    dir.map_or_else(|| ".".into(), Path::to_path_buf)
}

/// The program of a file, each file of its folder read from a tree of it.
pub fn read_from(
    tree: &dyn Tree,
    file: &str,
    tests: bool,
) -> Result<(String, Result<Program, Failure>, Reading), String> {
    let (source, entry) = entry_in(tree, file)?;
    let (result, reading) = resolve_program(&source, tree, &entry, tests);
    Ok((source, result, reading))
}

/// The text of a program's file, and its name in its folder.
pub fn entry_in(tree: &dyn Tree, file: &str) -> Result<(String, String), String> {
    let entry = Path::new(file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(text) = tree.read(&entry)? else { return Err(format!("no file {file}")) };
    Ok((read_source(&text), entry))
}

/// The lines of a file of the program by the name its places carry, the entry's for none.
pub fn lines_of<'a>(source: &'a str, reading: &'a Reading) -> impl Fn(Option<&str>) -> Option<Vec<String>> + 'a {
    move |file| {
        let text = match file {
            Some(file) => reading.source(file)?,
            None => source,
        };
        Some(text.split('\n').map(str::to_string).collect())
    }
}

/// The program of a file, checked, as every command that loads one reads it: a mistake in it is shown with its line,
/// and the command ends. With `tests`, its tests are read with it.
pub fn compiled(file: &str, tests: bool) -> Result<Program, End> {
    right(file, read_program(file, tests).map_err(End::Failed)?)
}

/// What was read of a program, when nothing in it is wrong: its mistakes are shown with their lines, and the command
/// ends.
pub fn right<T>(file: &str, (source, result, reading): (String, Result<T, Failure>, Reading)) -> Result<T, End> {
    result.map_err(|failure| Wrong::of(failure, file, &source, &reading).ends())
}

/// Why a program does not run: its mistakes, each shown with its line, or a file that could not be read.
pub enum Wrong {
    /// Its mistakes.
    Mistakes(String),
    /// A file.
    Unread(String),
}

impl Wrong {
    fn of(failure: Failure, file: &str, source: &str, reading: &Reading) -> Wrong {
        match failure {
            Failure::Said(why) => Wrong::Unread(why),
            Failure::Mistake(err) => Wrong::Mistakes(render_errors(&err, file, &lines_of(source, reading), &COMMAND)),
        }
    }

    /// Said on the terminal, as the end of a command.
    pub fn ends(self) -> End {
        match self {
            Wrong::Mistakes(said) => {
                eprintln!("{said}");
                End::Code(1)
            }
            Wrong::Unread(why) => End::Failed(why),
        }
    }

    /// What it says.
    pub fn said(self) -> String {
        match self {
            Wrong::Mistakes(said) | Wrong::Unread(said) => said,
        }
    }
}

/// The program of a file as `skelpy dev` runs it, its files read from a tree of its folder: with what is said of its
/// imports that nothing uses, which do not stop a program that is being written.
pub fn as_written(tree: &dyn Tree, file: &str) -> Result<(Program, Option<String>), Wrong> {
    let (source, entry) = entry_in(tree, file).map_err(Wrong::Unread)?;
    let (result, reading) = resolve_as_written(&source, tree, &entry, false);
    let (prog, unused) = result.map_err(|failure| Wrong::of(failure, file, &source, &reading))?;
    Ok((prog, unused.map(|unused| render_errors(&unused, file, &lines_of(&source, &reading), &COMMAND))))
}

/// Runs `skelpy check`.
pub fn run(args: &Parsed) -> End {
    if let Some(log) = args.value("--log").filter(|log| !Path::new(log).exists()) {
        return End::Usage(Usage(format!("{log} is not there")));
    }
    let mut report = Report::to(Reader::of(args));
    let done = entry_given(args).and_then(|file| {
        if args.has("--fix") {
            fix(&file, &mut report)?;
        }
        let tree = DiskTree::new(folder_of(&file));
        let asked = Asked { file: &file, tree: &tree, log: args.value("--log"), databases: args.has("--db") };
        check(&asked, &mut report)
    });
    if report.reader.is_json() {
        // What stopped the check is one more mistake, of no file: whoever reads this reads one JSON document whatever
        // was wrong.
        if let Err(why) = done {
            report.errors.push(Json::Object(vec![("reason".into(), Json::Text(why))]));
        }
        println!("{}", report.json().line());
        return End::Code(u8::from(!report.is_ok()));
    }
    match done {
        Ok(()) => End::Code(u8::from(!report.is_ok())),
        Err(why) => End::Failed(why),
    }
}

/// The log of a built server, read as `--log` reads one: its program was checked when it was built.
///
/// # Errors
/// No log is there.
pub fn of_log(site: &Site, reader: Reader) -> Result<End, End> {
    site.has_log()?;
    let mut report = Report::to(reader);
    check_log(&site.prog, &site.log, &mut report);
    if report.reader.is_json() {
        println!("{}", report.json().line());
    }
    Ok(End::Code(u8::from(!report.is_ok())))
}

/// What a check is of, and what it reads beside the program.
pub struct Asked<'a> {
    /// The program's file.
    pub file: &'a str,
    /// Its folder.
    pub tree: &'a dyn Tree,
    /// A log to read with it.
    pub log: Option<&'a str>,
    /// Whether its databases are asked about its statements.
    pub databases: bool,
}

/// What a check found, each part when it was asked for: said to who reads it as it is found, and kept as JSON.
#[derive(Default)]
pub struct Report {
    /// Who reads it.
    pub reader: Reader,
    errors: Vec<Json>,
    fixed: Option<Vec<Json>>,
    notes: Vec<String>,
    log: Option<LogRead>,
    databases: Option<Vec<DatabaseRead>>,
}

// A log the program was read against: how many events, or what of it the program would lose.
struct LogRead {
    file: String,
    read: Result<usize, Vec<String>>,
}

// A database the statements of the program were asked of: how many, what is wrong with each, or why it was not asked.
struct DatabaseRead {
    name: String,
    statements: usize,
    problems: Vec<Json>,
    unchecked: Option<String>,
}

impl Report {
    /// Nothing found yet.
    pub fn to(reader: Reader) -> Report {
        Report { reader, ..Report::default() }
    }

    fn is_ok(&self) -> bool {
        self.errors.is_empty()
            && self.log.as_ref().is_none_or(|log| log.read.is_ok())
            && self.databases.iter().flatten().all(DatabaseRead::is_ok)
    }

    fn note(&mut self, note: String) {
        self.reader.say(&format!("note: {note}"));
        self.notes.push(note);
    }

    /// What was found, as JSON.
    pub fn json(&self) -> Json {
        let texts = |all: &[String]| Json::List(all.iter().cloned().map(Json::Text).collect());
        let mut fields =
            vec![("ok".to_string(), Json::Bool(self.is_ok())), ("errors".into(), Json::List(self.errors.clone()))];
        if let Some(fixed) = &self.fixed {
            fields.push(("fixed".into(), Json::List(fixed.clone())));
        }
        if !self.notes.is_empty() {
            fields.push(("notes".into(), texts(&self.notes)));
        }
        if let Some(log) = &self.log {
            let mut said = vec![("file".to_string(), Json::Text(log.file.clone()))];
            said.push(("ok".into(), Json::Bool(log.read.is_ok())));
            said.push(match &log.read {
                Ok(events) => ("events".into(), whole(*events)),
                Err(problems) => ("problems".into(), texts(problems)),
            });
            fields.push(("log".into(), Json::Object(said)));
        }
        if let Some(databases) = &self.databases {
            fields.push(("databases".into(), Json::List(databases.iter().map(DatabaseRead::json).collect())));
        }
        Json::Object(fields)
    }
}

impl DatabaseRead {
    fn is_ok(&self) -> bool {
        self.problems.is_empty() && self.unchecked.is_none()
    }

    fn json(&self) -> Json {
        let mut fields = vec![("name".to_string(), Json::Text(self.name.clone()))];
        fields.push(("ok".into(), Json::Bool(self.is_ok())));
        fields.push(("statements".into(), whole(self.statements)));
        fields.push(("problems".into(), Json::List(self.problems.clone())));
        if let Some(why) = &self.unchecked {
            fields.push(("unchecked".into(), Json::Text(why.clone())));
        }
        Json::Object(fields)
    }
}

fn whole(n: usize) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

// A place of a file of the program with what is said of it, as JSON.
fn placed(file: &str, line: u32, col: u32, said: (&str, &str)) -> Json {
    Json::Object(vec![
        ("file".into(), Json::Text(file.into())),
        ("line".into(), Json::Int(i64::from(line))),
        ("col".into(), Json::Int(i64::from(col))),
        (said.0.into(), Json::Text(said.1.into())),
    ])
}

/// Makes the edits the compiler is sure of in a program's files, and says each.
///
/// # Errors
/// As [`fix_program`] has.
pub fn fix(file: &str, report: &mut Report) -> Result<(), String> {
    let (made, _, notes) = fix_program(file)?;
    for item in &made {
        report.reader.say(&format!("{}:{}:{}: {}", item.file, item.line, item.col, item.title));
    }
    if made.is_empty() {
        report.reader.say("nothing the compiler is sure how to mend");
    }
    report.fixed = Some(made.iter().map(|one| placed(&one.file, one.line, one.col, ("title", &one.title))).collect());
    for note in notes {
        report.note(note);
    }
    Ok(())
}

/// Checks a program, and what is asked beside it when it compiles. Its mistakes are in the report.
///
/// # Errors
/// A file that could not be read.
pub fn check(asked: &Asked<'_>, report: &mut Report) -> Result<(), String> {
    let file = asked.file;
    let named = report.reader.name(file);
    // With its tests, those of the files beside its modules too: a mistake in one is a mistake of the program.
    let (source, result, reading) = read_from(asked.tree, file, true)?;
    let prog = match result {
        Ok(prog) => prog,
        Err(Failure::Said(why)) => return Err(why),
        Err(Failure::Mistake(err)) => {
            let lines = lines_of(&source, &reading);
            report.reader.warn(&render_errors(&err, &named, &lines, report.reader.pointers()));
            let Json::List(all) = diagnostics(&err, &named, &lines) else { unreachable!("a list of mistakes") };
            report.errors = all;
            return Ok(());
        }
    };
    report.reader.say(&format!(
        "{named}: ok ({}, {})",
        counted(prog.screens.len(), "screen"),
        counted(prog.effects.len() - 1, "effect")
    ));
    for left in left_out(file, asked.tree, &reading) {
        report.note(left);
    }
    let prog = Arc::new(prog);
    if let Some(log) = asked.log {
        check_log(&prog, log, report);
    }
    if asked.databases {
        check_databases(&prog, file, report);
    }
    Ok(())
}

// `--log`: the log read as a server opens it, without its lock and without running what waits in it: what it refuses,
// this says. In a folder that holds the logs of several nodes, as that of a server on several cores does, each is read,
// and the events are those of them all.
fn check_log(prog: &Arc<Program>, log: &str, report: &mut Report) {
    let file = report.reader.name(log);
    let logs = match logs_of(Path::new(log)) {
        Ok((_, logs)) => logs,
        Err(why) => {
            report.reader.warn(&format!("{file}: {why}"));
            report.log = Some(LogRead { file, read: Err(vec![why]) });
            return;
        }
    };
    let (mut events, mut problems) = (0, Vec::new());
    for (_, log) in logs {
        match log_read(prog, &log.to_string_lossy(), report) {
            Ok(held) => events += held,
            Err(lines) => problems.extend(lines),
        }
    }
    report.log = Some(LogRead { file, read: if problems.is_empty() { Ok(events) } else { Err(problems) } });
}

// One log read whole: how many events it holds, or what the program refuses of it.
fn log_read(prog: &Arc<Program>, log: &str, report: &mut Report) -> Result<usize, Vec<String>> {
    let named = report.reader.name(log);
    match World::reading(prog, Path::new(log)) {
        Ok(world) => {
            let events = world.log().len();
            report.reader.say(&format!("{named}: the program reads it whole ({})", counted(events, "event")));
            let plain = world.held_plain();
            if plain > 0 {
                report.note(format!(
                    "{named}: {} of an earlier version hold what a call was given as it was, where forget cannot clear it: the server that opens it next seals them, and a copy made before is to be made again",
                    counted(plain, "event")
                ));
            }
            match world.sealed_away() {
                SealedAway::All => report.note(lost::lost(Path::new(log))),
                SealedAway::People(0) => {}
                SealedAway::People(people) => report.note(format!(
                    "{named}: what it holds of {} reads as forgotten, though nobody forgot them: {named}/keys lacks their keys, as a file kept from before they came does",
                    counted(people, "person")
                )),
            }
            Ok(events)
        }
        Err(problems) => {
            let problems = refused(prog, log, problems);
            let lines: Vec<String> = problems.iter().flat_map(|line| line.split('\n')).map(str::to_string).collect();
            for line in &lines {
                report.reader.warn(&format!("{named}: {line}"));
            }
            Err(lines)
        }
    }
}

// The files of code beside a program that are no part of it, of a folder that is one program's: a module that no file
// imports, and the tests of one that is not there. Of a file that is not the program of its folder, that it is not.
fn left_out(file: &str, tree: &dyn Tree, reading: &Reading) -> Vec<String> {
    let Ok(Some(main)) = main_in(&folder_of(file)) else { return Vec::new() };
    let entry = Path::new(file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    if entry != main {
        return vec![format!("{entry} is checked by itself: {main}, the program of its folder, does not import it")];
    }
    let read = |path: &str| path == entry || reading.own.iter().any(|one| one == path);
    let mut out = Vec::new();
    for path in files_of(tree, ".sky") {
        match path.strip_suffix(".test.sky") {
            Some(of) if read(&format!("{of}.sky")) => {}
            Some(of) => out.push(format!("{path} is not run: {of}.sky is no part of the program")),
            None if read(&path) => {}
            None => out.push(format!("{path} is no part of the program: no file imports it")),
        }
    }
    out
}

// `--db`: each statement asked of the database it names, as the server would reach it, the address read from the
// environment and a file of SQLite beside the program. A database not reached is said once, with none of its statements
// asked.
fn check_databases(prog: &Program, file: &str, report: &mut Report) {
    let statements = statements_of(prog);
    let mut all = Vec::new();
    for secret in prog.secrets() {
        if !matches!(secret.source, Source::Postgres | Source::Mysql | Source::Sqlite) {
            continue;
        }
        let mine: Vec<&Statement> = statements.iter().filter(|statement| statement.db == secret.name).collect();
        let (name, statements) = (secret.name.clone(), mine.len());
        let mut link = match reach(secret, file) {
            Ok(link) => link,
            Err(why) => {
                report.reader.warn(&format!("{name}: not checked, since {why}"));
                all.push(DatabaseRead { name, statements, problems: Vec::new(), unchecked: Some(why) });
                continue;
            }
        };
        let mut problems = Vec::new();
        for statement in &mine {
            let found = match link.describe(&statement.sql, statement.write) {
                Ok(description) => problems_of(prog, statement, &description),
                Err(why) => vec![why],
            };
            let at = statement.at.file().unwrap_or(file);
            let (row, col) = (statement.at.line, statement.at.col);
            for problem in &found {
                report.reader.warn(&format!("{at}:{row}:{col}: {name}: {problem}"));
                problems.push(placed(at, row, col, ("reason", problem)));
            }
        }
        let said = if problems.is_empty() { "ok".to_string() } else { counted(problems.len(), "mistake") };
        report.reader.say(&format!("{name}: {}, {said}", counted(statements, "statement")));
        all.push(DatabaseRead { name, statements, problems, unchecked: None });
    }
    report.databases = Some(all);
}

// A connection to a database, once it answers.
fn reach(secret: &Secret, file: &str) -> Result<Link, String> {
    let address = secret
        .file
        .clone()
        .or_else(|| std::env::var(&secret.env).ok())
        .filter(|address| !address.is_empty())
        .ok_or_else(|| format!("{} is not set", secret.env))?;
    let folder = folder_of(file);
    // A file of SQLite that is not there is not made by a check.
    if secret.source == Source::Sqlite && !folder.join(&address).exists() {
        return Err(format!("{address} is not there"));
    }
    let mut link = Link::open(secret, &address, &folder)?;
    link.describe("select 1", false)?;
    Ok(link)
}
