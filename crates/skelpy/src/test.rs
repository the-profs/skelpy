//! `skelpy test`: run the tests of a program, or of every program under a folder, each test on a world of its own, and
//! say what failed.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{entry_of, folder_of, join, lines_of, read_from};
use crate::reader::Reader;
use skelpy_core::check::program::Program;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::errors::render::{place, render_errors, render_found};
use skelpy_core::package::Failure;
use skelpy_core::package::read::read_units;
use skelpy_core::syntax::ast::{Item, ItemKind};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::text::counted;
use skelpy_core::value::json::Json;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Broken, Ids, Simulated, Stopped, World};
use std::path::Path;
use std::sync::Arc;

/// Runs `skelpy test`.
pub fn run(args: &Parsed) -> End {
    let count = |flag: &str| args.value(flag).and_then(|count| count.parse().ok());
    let simulated = match Simulate::of(args.has("--simulate"), count("--runs"), count("--seed"), count("--nodes")) {
        Ok(simulated) => simulated,
        Err(why) => return End::Usage(Usage(why)),
    };
    let target = args.program.as_deref().unwrap_or(".");
    let mut report = Report::to(Reader::of(args), args.value("--only"));
    let done = report.programs(target, simulated.as_ref());
    if report.reader.is_json() {
        println!("{}", report.json().line());
    } else if let Err(why) = done {
        return End::Failed(why);
    }
    End::Code(u8::from(!report.is_ok()))
}

// The lines of a file of the program, by the name its places carry.
type Lines<'a> = dyn Fn(Option<&str>) -> Option<Vec<String>> + 'a;

/// How `--simulate` runs each test: so many times from the first seed, or once with one seed, saying its steps, on so
/// many nodes.
pub struct Simulate {
    nodes: usize,
    runs: u32,
    seed: Option<u32>,
}

impl Simulate {
    /// How the tests are run many times, when that is asked: a thousand times each, on one node, unless it is said.
    ///
    /// # Errors
    /// A number of it given when it is not asked, or one that is out of its bounds.
    pub fn of(
        asked: bool,
        runs: Option<u32>,
        seed: Option<u32>,
        nodes: Option<u32>,
    ) -> Result<Option<Simulate>, String> {
        if !asked {
            let none = runs.or(seed).or(nodes).is_none();
            return if none { Ok(None) } else { Err("--runs, --seed, and --nodes are for --simulate".into()) };
        }
        let (runs, nodes) = (runs.unwrap_or(1000), nodes.unwrap_or(1));
        if !(1..=26).contains(&nodes) {
            return Err("--nodes is from 1 to 26".into());
        }
        Ok(Some(Simulate { nodes: nodes as usize, runs, seed }))
    }

    // What the runs of each test of a program found.
    fn found(&self, prog: &Arc<Program>) -> Result<Vec<Simulated>, String> {
        let (runs, from) = self.seed.map_or((self.runs, 1), |seed| (1, seed));
        if self.nodes > 1 {
            return World::simulate_cluster(prog, runs, from, self.nodes);
        }
        Ok(World::simulate(prog, runs, from))
    }
}

/// What the tests came to: said to who reads it as they run, and kept as JSON.
#[derive(Default)]
pub struct Report {
    /// Who reads it.
    pub reader: Reader,
    // The module, or the words of a name, of the tests that are asked for.
    only: Option<String>,
    // Whether the tests asked for are of one program.
    is_alone: bool,
    programs: usize,
    tests: usize,
    failed: usize,
    failures: Vec<Json>,
    // The mistakes of the programs that do not compile, whose tests did not run.
    errors: Vec<Json>,
    uncompiled: usize,
}

impl Report {
    /// Nothing run yet, and which of the tests are asked for.
    pub fn to(reader: Reader, only: Option<&str>) -> Report {
        Report { reader, only: only.map(str::to_string), ..Report::default() }
    }

    fn is_ok(&self) -> bool {
        self.failed == 0 && self.uncompiled == 0 && self.programs > 0
    }

    /// Runs the tests of the programs a file or a folder names, and says what they came to.
    ///
    /// # Errors
    /// No program there, which is in the report too.
    pub fn programs(&mut self, target: &str, simulated: Option<&Simulate>) -> Result<(), String> {
        let files = match programs_of(target) {
            Ok(files) => files,
            Err(why) => {
                self.unread(&why);
                return Err(why);
            }
        };
        self.is_alone = files.len() == 1;
        for path in &files {
            self.program(path, simulated);
        }
        self.end(target);
        Ok(())
    }

    fn program(&mut self, path: &str, simulated: Option<&Simulate>) {
        let (source, result, reading) = match read_from(&DiskTree::new(folder_of(path)), path, true) {
            Ok(read) => read,
            Err(why) => return self.not_run(&why),
        };
        let (named, pointers) = (self.reader.name(path), self.reader.pointers());
        let lines = lines_of(&source, &reading);
        let prog = match result {
            Ok(mut prog) => {
                if let Some(only) = &self.only {
                    let tests = std::mem::take(&mut prog.tests);
                    prog.tests = tests.into_iter().filter(|at| is_asked(&prog.items[*at], path, only)).collect();
                }
                Arc::new(prog)
            }
            Err(Failure::Said(why)) => return self.not_run(&why),
            Err(Failure::Mistake(err)) => {
                let Json::List(mistakes) = diagnostics(&err, &named, &lines) else {
                    unreachable!("a list of mistakes")
                };
                self.reader.warn(&render_errors(&err, &named, &lines, pointers));
                self.uncompiled += 1;
                self.errors.extend(mistakes);
                return;
            }
        };
        if prog.tests.is_empty() {
            if self.only.is_none() && !self.is_alone {
                self.reader.say(&format!("{named}: no tests"));
            }
            return;
        }
        self.programs += 1;
        self.tests += prog.tests.len();
        let before = self.failed;
        let Some(simulated) = simulated else {
            for failed in World::run_tests(&prog, Ids::Random) {
                self.failure(&named, &failed.test, &failed.stopped, &lines, None);
            }
            if self.failed == before {
                self.reader.say(&format!("{named}: ok"));
            }
            return;
        };
        let results = match simulated.found(&prog) {
            Ok(results) => results,
            Err(why) => return self.not_run(&why),
        };
        for result in results {
            match (&result.broken, simulated.seed) {
                (Some(found), _) => {
                    self.failure(&named, &result.test, &found.stopped, &lines, Some((found, simulated)));
                }
                (None, Some(seed)) => {
                    self.reader.say(&format!("{named}: \"{}\" holds with seed {seed}", result.test));
                }
                (None, None) => {
                    self.reader.say(&format!("{named}: \"{}\" holds in {} runs", result.test, result.runs));
                }
            }
        }
    }

    // A program whose tests did not run.
    fn not_run(&mut self, why: &str) {
        self.reader.warn(why);
        self.unread(why);
    }

    // What stopped a program from being read, kept as a mistake of no file.
    fn unread(&mut self, why: &str) {
        self.uncompiled += 1;
        self.errors.push(Json::Object(vec![("reason".into(), Json::Text(why.into()))]));
    }

    // A test that did not hold: where, what was found there, and, of a seed, the steps that led there.
    fn failure(
        &mut self,
        path: &str,
        test: &str,
        stopped: &Stopped,
        lines: &Lines<'_>,
        run: Option<(&Broken, &Simulate)>,
    ) {
        self.failed += 1;
        let Stopped { span, why, found } = stopped;
        let mut fields = vec![("test".to_string(), Json::Text(test.into()))];
        fields.push(("file".into(), Json::Text(place(path, span.file()))));
        fields.push(("line".into(), Json::Int(i64::from(span.line))));
        fields.push(("col".into(), Json::Int(i64::from(span.col))));
        fields.push(("reason".into(), Json::Text(why.clone())));
        fields.push(("found".into(), Json::List(found.iter().cloned().map(Json::Text).collect())));
        if let Some((broken, _)) = run {
            fields.push(("seed".into(), Json::Int(i64::from(broken.seed))));
            fields.push(("steps".into(), Json::List(broken.trace.iter().cloned().map(Json::Text).collect())));
        }
        self.failures.push(Json::Object(fields));
        let of_seed = run.map_or_else(String::new, |(broken, _)| format!(", with seed {}", broken.seed));
        // A line between two that failed, as between two mistakes.
        let apart = if self.failed > 1 { "\n" } else { "" };
        let shown = render_found(&format!("\"{test}\"{of_seed}: {why}"), span, found, path, lines);
        self.reader.warn(&format!("{apart}{shown}"));
        let Some((broken, simulated)) = run else { return };
        // The seed that was asked for says all its steps, and one that was found the last, and how to see the others.
        let all = simulated.seed.is_some();
        let from = if all { 0 } else { broken.trace.len().saturating_sub(12) };
        let steps: Vec<String> = broken.trace[from..].iter().map(|step| format!("    {step}")).collect();
        let which = if all { "the steps" } else { "the last steps" };
        self.reader.warn(&format!("  {which}:\n{}", steps.join("\n")));
        if !all {
            let on = if simulated.nodes > 1 { format!(" --nodes {}", simulated.nodes) } else { String::new() };
            let again = format!("skelpy test {path} --simulate{on} --seed {}", broken.seed);
            self.reader.warn(&format!("  replay it: {again}"));
        }
    }

    /// What the tests came to, as JSON.
    pub fn json(&self) -> Json {
        let whole = |n: usize| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
        Json::Object(vec![
            ("ok".to_string(), Json::Bool(self.is_ok())),
            ("tests".into(), whole(self.tests)),
            ("programs".into(), whole(self.programs)),
            ("failures".into(), Json::List(self.failures.clone())),
            ("errors".into(), Json::List(self.errors.clone())),
        ])
    }

    // The last line: how many tests ran, and what did not.
    fn end(&mut self, target: &str) {
        if self.programs == 0 {
            if self.uncompiled == 0 {
                let target = self.reader.name(target);
                let said = match &self.only {
                    Some(only) => format!("no test in {target} is of a module {only}, or says it in its name"),
                    None => format!(
                        "no tests in {target}: write test \"...\" {{ ... }} in a file of the program, or in one beside it, app.test.sky"
                    ),
                };
                self.reader.warn(&said);
            }
            return;
        }
        let failed = if self.failed > 0 { format!(", {} failed", self.failed) } else { String::new() };
        let others = match self.uncompiled {
            0 => String::new(),
            others => format!("; {} did not run", counted(others, "other program")),
        };
        let (tests, programs) = (counted(self.tests, "test"), counted(self.programs, "program"));
        self.reader.say(&format!("{tests} in {programs}{failed}{others}"));
    }
}

// Whether a test is one of those `--only` asks for: of the module it names, whose test file is a part of it, or with its
// words in the test's name.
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

/// The `.sky` files under a folder that `test` runs: not those of installed packages, of a build, or of hidden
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
