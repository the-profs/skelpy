//! `skelpy check`: compile a program and say every mistake, without running it.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::fix::fix_program;
use skelpy_core::check::program::Program;
use skelpy_core::errors::CompileError;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::errors::render::{COMMAND, render_errors};
use skelpy_core::package::manifest::check_manifest;
use skelpy_core::package::read::{Reading, resolve_program};
use skelpy_core::package::{Failure, Tree};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::World;
use std::path::Path;
use std::sync::Arc;

/// The `.sky` file of a program given by its folder, its sky.json, or one of its views: the `main` of its sky.json.
/// Written with `/`, as Skelpy writes every path it makes, so a mistake says `app/app.sky` on every system.
///
/// # Errors
///
/// A folder without a sky.json, or one whose sky.json names no main.
pub fn entry_of(path: &str) -> Result<String, String> {
    let at = Path::new(path);
    // The manifest or a view of a program names the program of its folder, as agents of the measure gave them.
    let named = at.file_name().is_some_and(|name| name == "sky.json") || path.ends_with(".skyview");
    if named && at.is_file() {
        let folder = at
            .parent()
            .map(|dir| dir.to_string_lossy().into_owned())
            .filter(|dir| !dir.is_empty())
            .unwrap_or_else(|| ".".into());
        return entry_of(&folder);
    }
    if !at.is_dir() {
        return Ok(path.to_string());
    }
    let manifest_path = join(path, "sky.json");
    let Ok(text) = std::fs::read_to_string(at.join("sky.json")) else {
        return Err(format!(
            "{path} is a folder without sky.json: give the program's .sky file, or write \"main\" in its sky.json"
        ));
    };
    let json = parse_json(&read_source(&text)).ok_or_else(|| "sky.json is not JSON".to_string())?;
    let manifest = check_manifest(&json, true)?;
    let Some(main) = manifest.main else {
        return Err(format!("{manifest_path} has no main: write \"main\": \"app.sky\", the program's file"));
    };
    Ok(join(path, &main))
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

// The program of a file, each file of its folder read from a tree of it.
fn read_from(tree: &dyn Tree, file: &str, tests: bool) -> Result<(String, Result<Program, Failure>, Reading), String> {
    let entry = Path::new(file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(text) = tree.read(&entry)? else { return Err(format!("no file {file}")) };
    let source = read_source(&text);
    let (result, reading) = resolve_program(&source, tree, &entry, tests);
    Ok((source, result, reading))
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
    compiled_from(&DiskTree::new(folder_of(file)), file, tests).map_err(Wrong::ends)
}

/// Why a program does not run: its mistakes, each shown with its line, or a file that could not be read.
pub enum Wrong {
    /// Its mistakes.
    Mistakes(String),
    /// A file.
    Unread(String),
}

impl Wrong {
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

/// The program of a file, checked, its files read from a tree of its folder.
pub fn compiled_from(tree: &dyn Tree, file: &str, tests: bool) -> Result<Program, Wrong> {
    let (source, result, reading) = read_from(tree, file, tests).map_err(Wrong::Unread)?;
    result.map_err(|failure| match failure {
        Failure::Said(why) => Wrong::Unread(why),
        Failure::Mistake(err) => Wrong::Mistakes(render_errors(&err, file, &lines_of(&source, &reading), &COMMAND)),
    })
}

/// Runs `skelpy check`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    if args.has("--fix") {
        let (made, _, notes) = match fix_program(&file) {
            Ok(fixed) => fixed,
            Err(why) => return End::Failed(why),
        };
        for item in &made {
            println!("{}:{}:{}: {}", item.file, item.line, item.col, item.title);
        }
        for note in &notes {
            println!("note: {note}");
        }
        if made.is_empty() {
            println!("nothing the compiler is sure how to mend");
        }
    }
    let (source, result, reading) = match read_program(&file, false) {
        Ok(read) => read,
        Err(why) => return End::Failed(why),
    };
    let mistake = |err: &CompileError| -> String { render_errors(err, &file, &lines_of(&source, &reading), &COMMAND) };
    if args.has("--json") {
        let errors = match result {
            Ok(_) => Vec::new(),
            Err(Failure::Said(why)) => return End::Failed(why),
            Err(Failure::Mistake(err)) => match diagnostics(&err, &file, &lines_of(&source, &reading)) {
                Json::List(all) => all,
                _ => unreachable!(),
            },
        };
        let ok = errors.is_empty();
        println!("{}", Json::Object(vec![("ok".into(), Json::Bool(ok)), ("errors".into(), Json::List(errors))]).line());
        return End::Code(u8::from(!ok));
    }
    let prog = match result {
        Ok(prog) => prog,
        Err(Failure::Said(why)) => return End::Failed(why),
        Err(Failure::Mistake(err)) => {
            eprintln!("{}", mistake(&err));
            return End::Code(1);
        }
    };
    let count = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    println!("{file}: ok ({}, {})", count(prog.screens.len(), "screen"), count(prog.effects.len() - 1, "effect"));
    let prog = Arc::new(prog);
    if let Some(log) = args.value("--log") {
        if !Path::new(log).exists() {
            return End::Usage(Usage(format!("{log} is not there")));
        }
        // Read as a server opens it, without its lock and without running what waits in it: what it refuses, this
        // says.
        match World::reading(&prog, Path::new(log)) {
            Ok(world) => {
                println!("{log}: the program reads it whole ({})", count(world.log().len(), "event"));
                let plain = world.held_plain();
                if plain > 0 {
                    println!(
                        "{log}: {} of an earlier version hold what a call was given as it was, where forget cannot clear it: the server that opens it next seals them, and a copy made before is to be made again",
                        count(plain, "event")
                    );
                }
            }
            Err(lines) => {
                for line in lines.iter().flat_map(|line| line.split('\n')) {
                    eprintln!("{log}: {line}");
                }
                return End::Code(1);
            }
        }
    }
    if !args.has("--db") {
        return End::Code(0);
    }
    End::Code(u8::from(check_databases(&prog, &file) > 0))
}

// `--db`: each statement asked of the database it names, as the server would reach it, the address read from the
// environment and a file of SQLite beside the program; how many mistakes there were, a database not reached among them,
// said once, as one, with none of its statements asked.
fn check_databases(prog: &Program, file: &str) -> usize {
    use skelpy_core::syntax::ast::Source;
    use skelpy_runtime::outside::Link;
    use skelpy_runtime::outside::check::{problems_of, statements_of};
    let statements = statements_of(prog);
    let mut problems = 0;
    for secret in prog.secrets() {
        if !matches!(secret.source, Source::Postgres | Source::Mysql | Source::Sqlite) {
            continue;
        }
        let mine: Vec<_> = statements.iter().filter(|statement| statement.db == secret.name).collect();
        let address =
            secret.file.clone().or_else(|| std::env::var(&secret.env).ok()).filter(|address| !address.is_empty());
        let Some(address) = address else {
            eprintln!("{}: not checked, since {} is not set", secret.name, secret.env);
            problems += 1;
            continue;
        };
        let folder = Path::new(file).parent().map_or_else(|| Path::new(".").to_path_buf(), Path::to_path_buf);
        // A file of SQLite that is not there is not made by a check.
        if secret.source == Source::Sqlite && !folder.join(&address).exists() {
            eprintln!("{}: not checked, since {address} is not there", secret.name);
            problems += 1;
            continue;
        }
        let reached =
            Link::open(secret, &address, &folder).and_then(|mut link| link.describe("select 1", false).map(|_| link));
        let mut link = match reached {
            Ok(link) => link,
            Err(why) => {
                eprintln!("{}: not checked, since {why}", secret.name);
                problems += 1;
                continue;
            }
        };
        let mut wrong = 0;
        for statement in &mine {
            let found = match link.describe(&statement.sql, statement.write) {
                Ok(description) => problems_of(prog, statement, &description),
                Err(why) => vec![why],
            };
            let at = statement.at.file.as_deref().unwrap_or(file);
            for problem in &found {
                eprintln!("{at}:{}:{}: {}: {problem}", statement.at.line, statement.at.col, secret.name);
            }
            wrong += found.len();
        }
        let plural = if mine.len() == 1 { "" } else { "s" };
        let said =
            if wrong == 0 { "ok".to_string() } else { format!("{wrong} mistake{}", if wrong == 1 { "" } else { "s" }) };
        println!("{}: {} statement{plural}, {said}", secret.name, mine.len());
        problems += wrong;
    }
    problems
}
