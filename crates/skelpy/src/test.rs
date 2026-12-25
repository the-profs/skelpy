//! `skelpy test`: run the tests of a program, or of every program under a folder, each test on a world of its own, and
//! say what failed.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{entry_of, folder_of, join, lines_of, read_from};
use skelpy_core::check::program::Program;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::errors::render::{COMMAND, place, render_errors, render_found};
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
    let target = args.pos.first().map_or(".", String::as_str);
    if !args.has("--simulate") && ["--runs", "--seed", "--nodes"].iter().any(|flag| args.has(flag)) {
        return End::Usage(Usage("--runs, --seed, and --nodes are for --simulate".into()));
    }
    let simulated = match Simulate::of(args) {
        Ok(simulated) => simulated,
        Err(end) => return end,
    };
    let at = Path::new(target);
    if !at.exists() {
        return End::Failed(format!("no file or folder {target}"));
    }
    // A folder with a sky.json that names its main is one program; any other folder holds programs.
    let files = if !at.is_dir() || at.join("sky.json").exists() {
        match entry_of(target) {
            Ok(file) => vec![file],
            Err(why) => return End::Failed(why),
        }
    } else {
        programs_under(target)
    };
    let only = args.value("--only").map(str::to_string);
    let mut report = Report { json: args.has("--json"), only, ..Report::default() };
    for path in &files {
        report.program(path, simulated.as_ref());
    }
    report.end(target)
}

// The lines of a file of the program, by the name its places carry.
type Lines<'a> = dyn Fn(Option<&str>) -> Option<Vec<String>> + 'a;

// How `--simulate` runs each test: so many times from the first seed, or once with one seed, saying its steps, on so
// many nodes.
struct Simulate {
    nodes: usize,
    runs: u32,
    seed: Option<u32>,
}

impl Simulate {
    fn of(args: &Parsed) -> Result<Option<Simulate>, End> {
        if !args.has("--simulate") {
            return Ok(None);
        }
        let nodes: usize = args.value("--nodes").map_or(1, |nodes| nodes.parse().unwrap_or(0));
        if !(1..=26).contains(&nodes) {
            return Err(End::Usage(Usage("--nodes is from 1 to 26".into())));
        }
        let runs = args.value("--runs").map_or(1000, |runs| runs.parse().unwrap_or(1000));
        Ok(Some(Simulate { nodes, runs, seed: args.value("--seed").map(|seed| seed.parse().unwrap_or(0)) }))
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

// What the tests came to: said on the terminal as they run, and as one JSON document at the end when that is asked.
#[derive(Default)]
struct Report {
    json: bool,
    // The module, or the words of a name, of the tests that are asked for.
    only: Option<String>,
    programs: usize,
    tests: usize,
    failed: usize,
    failures: Vec<Json>,
    // The mistakes of the programs that do not compile, whose tests did not run.
    errors: Vec<Json>,
    uncompiled: usize,
}

impl Report {
    fn say(&self, line: &str) {
        if !self.json {
            println!("{line}");
        }
    }

    fn warn(&self, line: &str) {
        if !self.json {
            eprintln!("{line}");
        }
    }

    fn program(&mut self, path: &str, simulated: Option<&Simulate>) {
        let (source, result, reading) = match read_from(&DiskTree::new(folder_of(path)), path, true) {
            Ok(read) => read,
            Err(why) => return self.not_run(&why, None),
        };
        let lines = lines_of(&source, &reading);
        let prog = match result {
            Ok(mut prog) => {
                if let Some(only) = &self.only {
                    let tests = std::mem::take(&mut prog.tests);
                    prog.tests = tests.into_iter().filter(|at| is_asked(&prog.items[*at], path, only)).collect();
                }
                Arc::new(prog)
            }
            Err(Failure::Said(why)) => return self.not_run(&why, None),
            Err(Failure::Mistake(err)) => {
                let Json::List(mistakes) = diagnostics(&err, path, &lines) else { unreachable!("a list of mistakes") };
                return self.not_run(&render_errors(&err, path, &lines, &COMMAND), Some(mistakes));
            }
        };
        if prog.tests.is_empty() {
            if self.only.is_some() {
                return;
            }
            return self.say(&format!("{path}: no tests"));
        }
        self.programs += 1;
        self.tests += prog.tests.len();
        let before = self.failed;
        let Some(simulated) = simulated else {
            for failed in World::run_tests(&prog, Ids::Random) {
                self.failure(path, &failed.test, &failed.stopped, &lines, None);
            }
            if self.failed == before {
                self.say(&format!("{path}: ok"));
            }
            return;
        };
        let results = match simulated.found(&prog) {
            Ok(results) => results,
            Err(why) => return self.not_run(&why, None),
        };
        for result in results {
            match (&result.broken, simulated.seed) {
                (Some(found), _) => {
                    self.failure(path, &result.test, &found.stopped, &lines, Some((found, simulated)));
                }
                (None, Some(seed)) => self.say(&format!("{path}: \"{}\" holds with seed {seed}", result.test)),
                (None, None) => self.say(&format!("{path}: \"{}\" holds in {} runs", result.test, result.runs)),
            }
        }
    }

    // A program whose tests did not run.
    fn not_run(&mut self, why: &str, mistakes: Option<Vec<Json>>) {
        self.uncompiled += 1;
        self.warn(why);
        self.errors
            .extend(mistakes.unwrap_or_else(|| vec![Json::Object(vec![("reason".into(), Json::Text(why.into()))])]));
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
        if self.json {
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
            return;
        }
        let of_seed = run.map_or_else(String::new, |(broken, _)| format!(", with seed {}", broken.seed));
        // A line between two that failed, as between two mistakes.
        let apart = if self.failed > 1 { "\n" } else { "" };
        eprintln!("{apart}{}", render_found(&format!("\"{test}\"{of_seed}: {why}"), span, found, path, lines));
        let Some((broken, simulated)) = run else { return };
        // The seed that was asked for says all its steps, and one that was found the last, and how to see the others.
        let all = simulated.seed.is_some();
        let from = if all { 0 } else { broken.trace.len().saturating_sub(12) };
        let steps: Vec<String> = broken.trace[from..].iter().map(|step| format!("    {step}")).collect();
        eprintln!("  {}:\n{}", if all { "the steps" } else { "the last steps" }, steps.join("\n"));
        if !all {
            let on = if simulated.nodes > 1 { format!(" --nodes {}", simulated.nodes) } else { String::new() };
            eprintln!("  replay it: skelpy test {path} --simulate{on} --seed {}", broken.seed);
        }
    }

    fn end(self, target: &str) -> End {
        let ok = self.failed == 0 && self.uncompiled == 0 && self.programs > 0;
        if self.json {
            let whole = |n: usize| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
            let fields = vec![
                ("ok".to_string(), Json::Bool(ok)),
                ("tests".into(), whole(self.tests)),
                ("programs".into(), whole(self.programs)),
                ("failures".into(), Json::List(self.failures)),
                ("errors".into(), Json::List(self.errors)),
            ];
            println!("{}", Json::Object(fields).line());
            return End::Code(u8::from(!ok));
        }
        if self.programs == 0 {
            if self.uncompiled == 0 {
                match self.only {
                    Some(only) => eprintln!("no test in {target} is of a module {only}, or says it in its name"),
                    None => eprintln!("no tests in {target}"),
                }
            }
            return End::Code(1);
        }
        let failed = if self.failed > 0 { format!(", {} failed", self.failed) } else { String::new() };
        let others = match self.uncompiled {
            0 => String::new(),
            others => format!("; {} did not run", counted(others, "other program")),
        };
        println!("{} in {}{failed}{others}", counted(self.tests, "test"), counted(self.programs, "program"));
        End::Code(u8::from(!ok))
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
