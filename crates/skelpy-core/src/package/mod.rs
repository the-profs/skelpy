//! The files of a program: its entry, the modules it imports, its views, the files its views import, the texts they
//! read, and the packages it uses, each held to its lock. What is read is linked into one program and checked.

// A file's kind is its extension as it is written, the same on every system: `a.SKY` is not a module.
#![allow(clippy::case_sensitive_file_extension_comparisons)]

pub mod manifest;
pub mod read;

use crate::errors::CompileError;
use std::collections::{BTreeSet, HashMap};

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

/// The files of a program held in memory, by their paths written with `/`: the texts of its code, and the files its
/// views import, as they are. A built server serves the program it carries from one.
#[derive(Clone, Debug, Default)]
pub struct MapTree {
    /// The texts, by their paths.
    pub files: std::collections::BTreeMap<String, String>,
    /// The files the views import, by their paths, as they are.
    pub blobs: std::collections::BTreeMap<String, Vec<u8>>,
}

impl Tree for MapTree {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        Ok(self.files.get(path).cloned())
    }

    fn list(&self, dir: &str) -> Vec<String> {
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let mut names: Vec<String> = Vec::new();
        for path in self.files.keys().chain(self.blobs.keys()) {
            let Some(rest) = path.strip_prefix(&prefix) else { continue };
            // A file of the folder, or the first part of the path of a folder in it.
            let name = rest.split('/').next().unwrap_or(rest).to_string();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.sort();
        names
    }

    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.blobs.get(path).cloned().or_else(|| self.files.get(path).map(|text| text.as_bytes().to_vec())))
    }

    fn at(&self, _relative: &str) -> Option<Box<dyn Tree>> {
        None
    }
}

/// The files of a program as they would be, over the folder as it is: what a move would write, or a text an agent asks
/// about before it writes it.
pub struct Overlay<'a> {
    /// The folder as it is.
    pub tree: &'a dyn Tree,
    /// The texts of the files that are not as they are there, by their paths.
    pub files: &'a HashMap<String, String>,
}

impl Tree for Overlay<'_> {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        match self.files.get(path) {
            Some(text) => Ok(Some(text.clone())),
            None => self.tree.read(path),
        }
    }

    fn list(&self, dir: &str) -> Vec<String> {
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let mut names: BTreeSet<String> = self.tree.list(dir).into_iter().collect();
        for path in self.files.keys() {
            if let Some(rest) = path.strip_prefix(&prefix) {
                names.insert(rest.split('/').next().unwrap_or(rest).to_string());
            }
        }
        names.into_iter().collect()
    }

    // An asset a view names, a stylesheet or an image, is read as bytes, and is there as it is.
    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        match self.files.get(path) {
            Some(text) => Ok(Some(text.as_bytes().to_vec())),
            None => self.tree.bytes(path),
        }
    }

    fn at(&self, relative: &str) -> Option<Box<dyn Tree>> {
        self.tree.at(relative)
    }
}
