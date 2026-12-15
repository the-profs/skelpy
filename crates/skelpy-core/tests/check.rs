//! The checker of the core held to what `skelpy check --json` of the TypeScript build says of each program of one file
//! in the conformance suite that imports nothing: what reads a program's other files is not ported yet.

use skelpy_core::check::compile::compile;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::json::Json;
use std::fs;
use std::path::{Path, PathBuf};

// A basic string of TOML, from after its opening quote: its text, and where it ends.
fn toml_string(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).expect("hex")).expect("a letter"));
                }
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    out
}

// Each case of one file whose step checks it, and what the TypeScript build printed.
fn cases(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in &entries {
        if path.is_dir() {
            cases(path, out);
        }
    }
    let case = dir.join("case.toml");
    let Ok(text) = fs::read_to_string(&case) else { return };
    let files: Vec<String> = entries
        .iter()
        .filter(|path| path.is_file())
        .filter_map(|path| path.file_name()?.to_str().map(str::to_string))
        .collect();
    if files.len() != 2 || !files.contains(&"app.sky".to_string()) {
        return;
    }
    let Ok(source) = fs::read_to_string(dir.join("app.sky")) else { return };
    if source
        .lines()
        .any(|line| line.starts_with("import ") || line.starts_with("use ") || line.starts_with("export import "))
    {
        return;
    }
    let Some(at) = text.find("run = [\"check\",\"app.sky\",\"--json\"]") else { return };
    let rest = &text[at..];
    let Some(stdout) = rest.find("\nstdout = \"") else { return };
    out.push((dir.to_path_buf(), toml_string(&rest[stdout + "\nstdout = \"".len()..])));
}

fn check(source: &str) -> String {
    let lines: Vec<String> = source.split('\n').map(str::to_string).collect();
    let result = parse(source, None).and_then(compile);
    let json = match result {
        Ok(_) => Json::Object(vec![("ok".into(), Json::Bool(true)), ("errors".into(), Json::List(Vec::new()))]),
        Err(err) => Json::Object(vec![
            ("ok".into(), Json::Bool(false)),
            ("errors".into(), diagnostics(&err, "app.sky", &|_| Some(lines.clone()))),
        ]),
    };
    format!("{}\n", json.line())
}

#[test]
fn each_program_of_one_file_is_checked_as_the_typescript_build_checks_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases");
    let mut found = Vec::new();
    cases(&root, &mut found);
    assert!(found.len() > 100, "the cases are there");
    let mut wrong = Vec::new();
    for (dir, want) in &found {
        let source = fs::read_to_string(dir.join("app.sky")).expect("app.sky");
        let got =
            std::thread::Builder::new().stack_size(64 << 20).spawn(move || check(&source)).expect("a thread").join();
        let got = got.unwrap_or_else(|_| "panicked\n".into());
        if got != *want {
            wrong.push(format!("{}\n  want {want}  got  {got}", dir.display()));
        }
    }
    let shown: Vec<&String> = wrong.iter().take(40).collect();
    assert!(
        wrong.is_empty(),
        "{} of {} differ:\n{}",
        wrong.len(),
        found.len(),
        shown.iter().map(|one| one.as_str()).collect::<Vec<_>>().join("\n")
    );
}
