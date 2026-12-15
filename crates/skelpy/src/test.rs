//! `skelpy test`: run the tests of a program, or of every program under a folder, each test on a world of its own, and
//! say what failed.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{compiled, entry_of, join};
use skelpy_core::package::read::read_units;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Ids, World};
use std::path::Path;
use std::sync::Arc;

/// Runs `skelpy test`.
pub fn run(args: &Parsed) -> End {
    let target = args.pos.first().map_or(".", String::as_str);
    if args.has("--simulate") {
        eprintln!(
            "skelpy: test --simulate is not in the build in Rust yet; the command is `bun src/serve/cli.ts test --simulate`"
        );
        return End::Code(2);
    }
    if ["--runs", "--seed", "--nodes"].iter().any(|flag| args.has(flag)) {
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
        let (units, reading) = read_units(&read_source(&text), &DiskTree::new(Path::new(&folder)), &entry);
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
