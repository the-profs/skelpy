//! A folder on the disk, as the core reads a program's files: the command's and the server's.

use skelpy_core::package::{ASSET_BYTES, FILE_BYTES, Tree};
use std::path::{Path, PathBuf};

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
