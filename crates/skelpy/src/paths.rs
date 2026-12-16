//! Paths as the command line reads them: resolved from a folder with their `.` and `..` worked out and their links kept,
//! as Node's `path` does, and the way from one folder to another.

use std::path::{Component, Path, PathBuf};

/// A path with its `.` and `..` worked out, as a path resolved from a folder is: the links on the way are kept.
#[must_use]
pub fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// A path from a folder, worked out; one that is absolute is itself.
#[must_use]
pub fn resolve(from: &Path, path: &str) -> PathBuf {
    normal(&from.join(path))
}

/// The way from one folder to another, both absolute, written with the system's separator, and empty for the same
/// folder.
#[must_use]
pub fn relative(from: &Path, to: &Path) -> String {
    let a: Vec<Component<'_>> = from.components().collect();
    let b: Vec<Component<'_>> = to.components().collect();
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".to_string(); a.len() - same];
    parts.extend(b[same..].iter().map(|part| part.as_os_str().to_string_lossy().into_owned()));
    parts.join(std::path::MAIN_SEPARATOR_STR)
}

/// Whether a way from a folder leaves it: `..`, a way that starts with it, or another root.
#[must_use]
pub fn leaves(way: &str) -> bool {
    way == ".." || way.starts_with(&format!("..{}", std::path::MAIN_SEPARATOR)) || Path::new(way).is_absolute()
}

#[cfg(test)]
mod tests {
    use super::{leaves, relative};
    use std::path::Path;

    #[test]
    fn the_way_from_one_folder_to_another() {
        assert_eq!(
            relative(Path::new("/a/app"), Path::new("/a/shop.tax")),
            "../shop.tax".replace('/', std::path::MAIN_SEPARATOR_STR)
        );
        assert_eq!(relative(Path::new("/a/app"), Path::new("/a/app")), "");
        assert!(leaves(&relative(Path::new("/a/app"), Path::new("/a"))));
        assert!(!leaves(&relative(Path::new("/a"), Path::new("/a/app"))));
    }
}
