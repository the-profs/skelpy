//! The files of the programs of the conformance suite that the grammar is of, each with its rule: a module, a view,
//! or an icon of an `icons` folder.

use std::path::{Path, PathBuf};

/// A file of a program, read from a rule.
#[derive(Clone, Debug)]
pub struct ProgramFile {
    /// Where it is.
    pub path: PathBuf,
    /// Its path from the folder it was found in, with `/` on every system, as the compiler names a file.
    pub name: String,
    /// Its rule: `module`, `view`, or `icon`.
    pub entry: &'static str,
}

/// The rule of a file, by its path: `module`, `view`, `icon`, or none.
#[must_use]
pub fn entry_of(path: &str) -> Option<&'static str> {
    let extension = Path::new(path).extension().and_then(|ext| ext.to_str());
    match extension {
        Some("sky") => Some("module"),
        Some("skyview") => Some("view"),
        Some("svg") if path.starts_with("icons/") || path.contains("/icons/") => Some("icon"),
        _ => None,
    }
}

/// The files of the programs under a folder, in the order of the UTF-16 of their names.
///
/// # Panics
/// When the folder cannot be read.
#[must_use]
pub fn program_files(root: &Path) -> Vec<ProgramFile> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<ProgramFile>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())).flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
                continue;
            }
            let name = path.strip_prefix(root).expect("under the folder").to_string_lossy().replace('\\', "/");
            if let Some(entry) = entry_of(&name) {
                out.push(ProgramFile { path, name, entry });
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
    out
}
