//! `skelpy place`: where each domain of a program runs on many nodes, what stays together, what is spread by row, and
//! why.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use skelpy_core::check::place::{place_text, plan};

/// Runs `skelpy place`.
pub fn run(args: &Parsed) -> End {
    if args.has("--nodes") {
        eprintln!(
            "skelpy: place --nodes is not in the build in Rust yet; the command is `bun src/serve/cli.ts place --nodes`"
        );
        return End::Code(2);
    }
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let prog = match compiled(&file, false) {
        Ok(prog) => prog,
        Err(end) => return end,
    };
    println!("{}", place_text(&prog, &plan(&prog), None));
    End::Code(0)
}
