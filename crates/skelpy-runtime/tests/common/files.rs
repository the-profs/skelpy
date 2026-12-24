//! What the files of a log hold.

use std::path::Path;

/// Whether any file under a folder holds a text. The files a process locks hold nothing, and some systems let no other
/// read them.
pub fn on_disk(dir: &Path, text: &str) -> bool {
    std::fs::read_dir(dir).expect("a folder").flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return on_disk(&path, text);
        }
        let locked = matches!(entry.file_name().to_str(), Some("lock" | "handing"));
        !locked && std::fs::read(&path).expect("a file").windows(text.len()).any(|window| window == text.as_bytes())
    })
}
