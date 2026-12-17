//! The grammar of Skelpy, made from its specification (docs/spec/grammar.md): the grammars published from it, GBNF and
//! Lark, a recognizer that reads a text as they do, and texts written at random that a decoder held by them could
//! write. `cargo run -p skelpy-grammar` writes the published grammars; its tests hold the parser to the grammar.

pub mod core;
pub mod earley;
pub mod files;
pub mod publish;
pub mod read;
pub mod reread;
pub mod sample;

use std::path::{Path, PathBuf};

pub use crate::core::{Core, build_core};

/// The folder of the repository.
///
/// # Panics
/// When this crate is not two folders inside it.
#[must_use]
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the folder of the repository")
        .to_path_buf()
}

/// The specification the grammar is written in.
#[must_use]
pub fn spec() -> PathBuf {
    root().join("docs/spec/grammar.md")
}

/// The grammar of the specification.
///
/// # Panics
/// When the specification cannot be read, or breaks the notation.
#[must_use]
pub fn grammar_core() -> Core {
    let markdown = std::fs::read_to_string(spec()).expect("docs/spec/grammar.md");
    build_core(&markdown).unwrap_or_else(|said| panic!("{said}"))
}

/// Each published file, by its path, and what it holds: the GBNF of a module, of a view, and of an icon, then the Lark.
///
/// # Errors
/// When a rule cannot be written in a form.
pub fn published(core: &Core) -> Result<Vec<(PathBuf, String)>, String> {
    let dir = root().join("docs/spec/grammar");
    Ok(vec![
        (dir.join("skelpy.gbnf"), publish::to_gbnf(core, "module")?),
        (dir.join("view.gbnf"), publish::to_gbnf(core, "view")?),
        (dir.join("icon.gbnf"), publish::to_gbnf(core, "icon")?),
        (dir.join("skelpy.lark"), publish::to_lark(core)?),
    ])
}
