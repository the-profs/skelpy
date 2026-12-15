//! The files of a program: its entry, the modules it imports, its views, the files its views import, the texts they
//! read, and the packages it uses, each held to its lock. What is read is linked into one program and checked.

// A file's kind is its extension as it is written, the same on every system: `a.SKY` is not a module.
#![allow(clippy::case_sensitive_file_extension_comparisons)]

pub mod manifest;
mod read;

pub use read::{Reading, resolve_program};

use crate::errors::CompileError;

/// The largest file of code a program or a package holds.
pub const FILE_BYTES: u64 = 1 << 20;

/// The largest file a view imports: a picture, a font, or a stylesheet.
pub const ASSET_BYTES: u64 = 8 << 20;

/// The largest manifest.
pub const MANIFEST_BYTES: usize = 64 << 10;

/// Why a program could not be read: a mistake in it, at its place, or a failure said in one line, as a file too large
/// or a manifest that is not one.
#[derive(Clone, Debug)]
pub enum Failure {
    /// A mistake in the program.
    Mistake(CompileError),
    /// A failure, said.
    Said(String),
}

impl From<CompileError> for Failure {
    fn from(err: CompileError) -> Failure {
        Failure::Mistake(err)
    }
}

/// The files of a folder: a program's, or a package's. The core reads no disk: what reads one is given to it, as the
/// command's and the server's tree of a folder on the disk is.
pub trait Tree {
    /// The text of a file, none when it is not one.
    ///
    /// # Errors
    ///
    /// A file larger than a file of code may be.
    fn read(&self, path: &str) -> Result<Option<String>, String>;

    /// The names in a folder, none when it is not one, in the order of their names.
    fn list(&self, dir: &str) -> Vec<String>;

    /// The bytes of a file, none when it is not one.
    ///
    /// # Errors
    ///
    /// A file larger than a file a view imports may be.
    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String>;

    /// The folder at a path from this one, when the tree is on a disk.
    fn at(&self, relative: &str) -> Option<Box<dyn Tree>>;
}

/// Two texts in the order JavaScript sorts them, by their units of UTF-16.
#[must_use]
pub fn js_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
