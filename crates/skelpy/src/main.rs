//! The `skelpy` command of the new base. Until the switch (docs/foundation-roadmap.md, step B12) the released
//! command is the TypeScript build in `src/`; this one grows step by step, held by the conformance suite.

use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("skelpy {}", skelpy_server::VERSION);
        return ExitCode::SUCCESS;
    }
    eprintln!("skelpy: this build in Rust is not complete yet; the command is `bun src/serve/cli.ts`");
    ExitCode::from(2)
}
