//! Writes the published grammars from docs/spec/grammar.md: `cargo run -p skelpy-grammar`. With `--check`, writes
//! nothing and exits 1 when one is not what the specification makes. `verdicts` prints, for each file of the programs
//! of the conformance suite, its rule, whether the grammar takes it, and its path, for a check by another reader of
//! them.

use std::process::ExitCode;

use skelpy_grammar::earley::Recognizer;
use skelpy_grammar::files::program_files;
use skelpy_grammar::{grammar_core, published, root};

fn main() -> ExitCode {
    let core = grammar_core();
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("verdicts") {
        let recognizer = Recognizer::new(&core);
        for file in program_files(&root().join("conformance/cases")) {
            let text = std::fs::read_to_string(&file.path).expect("a file of the cases");
            let read = if recognizer.read(file.entry, &text).ok() { "takes" } else { "refuses" };
            println!("{}\t{read}\t{}", file.entry, file.path.display());
        }
        return ExitCode::SUCCESS;
    }
    let files = match published(&core) {
        Ok(files) => files,
        Err(said) => {
            eprintln!("{said}");
            return ExitCode::FAILURE;
        }
    };
    let mut stale = 0;
    for (path, text) in files {
        if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
            continue;
        }
        if mode.as_deref() == Some("--check") {
            eprintln!("{} is not what docs/spec/grammar.md makes: run cargo run -p skelpy-grammar", path.display());
            stale += 1;
        } else {
            std::fs::write(&path, text).expect("the published grammar is written");
        }
    }
    if stale > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
