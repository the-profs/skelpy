//! The files of a program: its entry, the modules it imports, its views, the files its views import, the texts they
//! read, and the packages it uses, each held to its lock. What is read is linked into one program and checked.

// A file's kind is its extension as it is written, the same on every system: `a.SKY` is not a module.
#![allow(clippy::case_sensitive_file_extension_comparisons)]

pub mod manifest;
mod read;

pub use read::{Reading, resolve_program};

use crate::errors::CompileError;
use std::path::{Path, PathBuf};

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

/// The files of a folder: a program's, or a package's.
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

/// The files of a folder on the disk.
#[derive(Clone, Debug)]
pub struct DiskTree {
    root: PathBuf,
}

impl DiskTree {
    /// The folder at a path.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> DiskTree {
        DiskTree { root: root.into() }
    }

    fn full(&self, path: &str) -> PathBuf {
        path.split('/').filter(|part| !part.is_empty()).fold(self.root.clone(), |out, part| out.join(part))
    }

    fn file(&self, path: &str, most: u64) -> Result<Option<PathBuf>, String> {
        let full = self.full(path);
        let Ok(meta) = std::fs::metadata(&full) else { return Ok(None) };
        if !meta.is_file() {
            return Ok(None);
        }
        if meta.len() > most {
            return Err(format!("{path} is larger than {most} bytes"));
        }
        Ok(Some(full))
    }
}

impl Tree for DiskTree {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        let Some(full) = self.file(path, FILE_BYTES)? else { return Ok(None) };
        Ok(std::fs::read(full).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn list(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.full(dir)) else { return Vec::new() };
        let mut names: Vec<String> =
            entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        names.sort();
        names
    }

    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(full) = self.file(path, ASSET_BYTES)? else { return Ok(None) };
        Ok(std::fs::read(full).ok())
    }

    fn at(&self, relative: &str) -> Option<Box<dyn Tree>> {
        Some(Box::new(DiskTree { root: normal(&self.full(relative)) }))
    }
}

// A path with its `.` and `..` worked out, as a path resolved from a folder is.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Two texts in the order JavaScript sorts them, by their units of UTF-16.
#[must_use]
pub fn js_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
