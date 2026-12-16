//! `skelpy test`: run the tests of a program, or of every program under a folder, each test on a world of its own, and
//! say what failed.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{compiled, entry_of, join};
use skelpy_core::check::program::Program;
use skelpy_core::package::read::read_units;
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Broken, Ids, World};
use std::path::Path;
use std::sync::Arc;

/// Runs `skelpy test`.
pub fn run(args: &Parsed) -> End {
    let target = args.pos.first().map_or(".", String::as_str);
    let simulating = args.has("--simulate");
    if !simulating && ["--runs", "--seed", "--nodes"].iter().any(|flag| args.has(flag)) {
        return End::Usage(Usage("--runs, --seed, and --nodes are for --simulate".into()));
    }
    let at = Path::new(target);
    if !at.exists() {
        return End::Failed(format!("no file or folder {target}"));
    }
    // A folder with a sky.json that names its main is one program; any other folder holds programs.
    let files = if at.is_dir() && at.join("sky.json").exists() {
        match entry_of(target) {
            Ok(file) => vec![file],
            Err(why) => return End::Failed(why),
        }
    } else if at.is_dir() {
        programs_under(target)
    } else {
        vec![target.to_string()]
    };
    let mut failed = 0;
    let mut tests = 0;
    let mut programs = 0;
    for path in &files {
        let prog = match compiled(path, true) {
            Ok(prog) => Arc::new(prog),
            Err(end) => return end,
        };
        if prog.tests.is_empty() {
            println!("{path}: no tests");
            continue;
        }
        programs += 1;
        tests += prog.tests.len();
        if simulating {
            match simulated(path, &prog, args) {
                Ok(broken) => failed += broken,
                Err(end) => return end,
            }
            continue;
        }
        let errors = World::run_tests(&prog, Ids::Random);
        for error in &errors {
            eprintln!("{path}: {error}");
        }
        failed += errors.len();
        if errors.is_empty() {
            println!("{path}: ok");
        }
    }
    if programs == 0 {
        eprintln!("no tests in {target}");
        return End::Code(1);
    }
    let plural = if programs == 1 { "" } else { "s" };
    let failures = if failed > 0 { format!(", {failed} failed") } else { String::new() };
    println!("{tests} tests in {programs} program{plural}{failures}");
    End::Code(u8::from(failed > 0))
}

/// A program's tests run under `--simulate`: each many times from the first seed, or once with the seed given, saying
/// its steps; how many broke.
fn simulated(path: &str, prog: &Arc<Program>, args: &Parsed) -> Result<usize, End> {
    let nodes: u32 = args.value("--nodes").map_or(1, |nodes| nodes.parse().unwrap_or(0));
    if !(1..=26).contains(&nodes) {
        return Err(End::Usage(Usage("--nodes is from 1 to 26".into())));
    }
    let count = usize::try_from(nodes).unwrap_or(1);
    let on = if nodes > 1 { format!(" --nodes {nodes}") } else { String::new() };
    let mut broken = 0;
    if let Some(seed) = args.value("--seed") {
        let seed: u32 = seed.parse().unwrap_or(0);
        let names = tests_of(prog);
        for (at, name) in names.iter().enumerate() {
            let found = if count > 1 {
                let run = World::simulate_cluster_test(prog, at, seed, count).map_err(End::Failed)?;
                run.reason.map(|reason| Broken { seed, reason, trace: run.trace })
            } else {
                World::simulate_test(prog, at, seed)
            };
            let Some(found) = found else {
                println!("{path}: \"{name}\" holds with seed {seed}");
                continue;
            };
            broken += 1;
            let steps: Vec<String> = found.trace.iter().map(|step| format!("  {step}")).collect();
            eprintln!("{path}: \"{name}\" breaks with seed {seed}: {}\n{}", found.reason, steps.join("\n"));
        }
        return Ok(broken);
    }
    let runs: u32 = args.value("--runs").map_or(1000, |runs| runs.parse().unwrap_or(1000));
    let results = if count > 1 {
        World::simulate_cluster(prog, runs, 1, count).map_err(End::Failed)?
    } else {
        World::simulate(prog, runs, 1)
    };
    for result in results {
        let Some(found) = result.broken else {
            println!("{path}: \"{}\" holds in {} runs", result.test, result.runs);
            continue;
        };
        broken += 1;
        let from = found.trace.len().saturating_sub(12);
        let steps: Vec<String> = found.trace[from..].iter().map(|step| format!("    {step}")).collect();
        eprintln!(
            "{path}: \"{}\" breaks with seed {}: {}\n  the last steps:\n{}\n  replay it: skelpy test {path} --simulate{on} --seed {}",
            result.test,
            found.seed,
            found.reason,
            steps.join("\n"),
            found.seed
        );
    }
    Ok(broken)
}

// The names of a program's tests, in their order.
fn tests_of(prog: &Program) -> Vec<String> {
    prog.tests
        .iter()
        .filter_map(|at| match &prog.item(*at).kind {
            ItemKind::Test(test) => Some(test.name.clone()),
            _ => None,
        })
        .collect()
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
        // A file that does not compile is reported when it is run.
        let (units, reading) = read_units(&read_source(&text), &DiskTree::new(Path::new(&folder)), &entry, false);
        if units.is_err() {
            continue;
        }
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
