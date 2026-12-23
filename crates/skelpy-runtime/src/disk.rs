//! A folder on the disk, as the core reads a program's files: the command's and the server's.

use skelpy_core::package::{ASSET_BYTES, FILE_BYTES, Tree};
use std::fs::{self, File};
use std::io::{self, Write as _};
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

    /// Where a path of the folder is on the disk.
    #[must_use]
    pub fn full(&self, path: &str) -> PathBuf {
        path.split('/').filter(|part| !part.is_empty()).fold(self.root.clone(), |out, part| out.join(part))
    }

    /// The folder at a path from this one.
    #[must_use]
    pub fn beside(&self, relative: &str) -> DiskTree {
        DiskTree { root: normal(&self.full(relative)) }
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
        Some(Box::new(self.beside(relative)))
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

/// A file written whole beside the one it takes the place of, made durable, and renamed over it.
///
/// # Errors
/// What the disk said.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".tmp");
    let beside = PathBuf::from(beside);
    {
        let mut file = File::create(&beside)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&beside, path)?;
    sync_dir(path.parent().unwrap_or(Path::new(".")))
}

/// What a folder holds, its new names and those it lost, made durable where the system allows it.
///
/// # Errors
/// What the disk said.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}
