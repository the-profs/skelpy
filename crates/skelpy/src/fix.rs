//! `skelpy check --fix`: the edits the compiler is sure of, made in the program's files, and the program checked again,
//! until it compiles or no sure edit is left. Only the program's own files are written, never a package's, and each
//! keeps its byte order mark and its line endings.

use crate::check::read_program;
use crate::views::move_to_views;
use skelpy_core::errors::fix::{Edit, apply_edits, fix_of};
use skelpy_core::package::Failure;
use skelpy_core::package::read::read_units;
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use std::path::Path;

/// An edit made, as `--fix` says it: where, and what it does.
pub struct Made {
    /// The file.
    pub file: String,
    /// The line.
    pub line: u32,
    /// The column.
    pub col: u32,
    /// What it does.
    pub title: String,
}

// At most so many rounds: a round mends what it can, and the next check may find a mistake that one hid.
const ROUNDS: usize = 10;

/// The sure edits made in the program of `path`, round after round, and whether it compiles after them; and what a
/// screen moved to a view could not keep as it was.
///
/// # Errors
///
/// A program of one file whose screens would become files of a folder it shares with others, or a file that cannot be
/// read or written.
pub fn fix_program(path: &str) -> Result<(Vec<Made>, bool, Vec<String>), String> {
    let at = Path::new(path);
    let dir = at.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let entry = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    // The screens of nodes are moved first, since a program that has them does not compile, then the sure edits: an
    // import only the screens used, and the program's own mistakes.
    let mut made = Vec::new();
    let mut notes = move_screens(dir, &entry, &mut made)?;
    let mut ok = rounds(path, dir, &entry, &mut made)?;
    // A mistake of syntax hid the screens until it was mended.
    if !ok && !made.is_empty() {
        let before = made.len();
        notes.extend(move_screens(dir, &entry, &mut made)?);
        if made.len() > before {
            ok = rounds(path, dir, &entry, &mut made)?;
        }
    }
    Ok((made, ok, notes))
}

// Screens and components written with nodes are moved to views (docs/design/views.md), and the program becomes a
// folder with a sky.json.
fn move_screens(dir: &Path, entry: &str, made: &mut Vec<Made>) -> Result<Vec<String>, String> {
    let tree = DiskTree::new(dir);
    let source =
        read_source(&String::from_utf8_lossy(&std::fs::read(dir.join(entry)).map_err(|_| format!("no file {entry}"))?));
    if !dir.join("sky.json").exists() {
        // The folder becomes the program's, so a program of one file among others is moved to a folder of its own
        // first. A file of tests is its module's: `courses.test.sky` of `courses.sky`.
        let (units, reading) = read_units(&source, &tree, entry, false);
        let mine = |name: &str| name == entry || reading.own.iter().any(|one| one == name);
        let moveable = units.is_ok_and(|units| {
            units.iter().any(|unit| {
                unit.items
                    .iter()
                    .any(|item| matches!(item.kind, ItemKind::OldScreen(_) | ItemKind::OldComponent { .. }))
            })
        });
        let mut others: Vec<String> = std::fs::read_dir(dir)
            .map(|entries| entries.flatten().filter_map(|one| one.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        others.retain(|name| {
            name.ends_with(".sky")
                && !mine(name)
                && !mine(&name.strip_suffix(".test.sky").map_or_else(|| name.clone(), |stem| format!("{stem}.sky")))
        });
        others.sort();
        if !others.is_empty() && moveable {
            return Err(format!(
                "{entry} shares its folder with {}, and its screens become files of its folder: move it to a folder of its own first",
                others.join(", ")
            ));
        }
    }
    let folder = std::fs::canonicalize(dir)
        .ok()
        .and_then(|full| full.file_name().map(|name| name.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let moved = move_to_views(&tree, entry, &folder)?;
    for (file, text) in &moved.files {
        let full = file.split('/').fold(dir.to_path_buf(), |out, part| out.join(part));
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("{file}: {err}"))?;
        }
        std::fs::write(&full, text).map_err(|err| format!("{file}: {err}"))?;
        let title = if file.ends_with(".skyview") {
            "a screen or a component written as a view"
        } else if file.ends_with(".sky") {
            "its screens and components moved to views"
        } else {
            "written for the views"
        };
        made.push(Made { file: file.clone(), line: 1, col: 1, title: title.into() });
    }
    Ok(moved.notes)
}

fn rounds(path: &str, dir: &Path, entry: &str, made: &mut Vec<Made>) -> Result<bool, String> {
    for _ in 0..ROUNDS {
        let (source, result, reading) = read_program(path, false)?;
        let err = match result {
            Ok(_) => return Ok(true),
            Err(Failure::Said(why)) => return Err(why),
            Err(Failure::Mistake(err)) => err,
        };
        let lines_of = |file: Option<&str>| {
            let text = match file {
                Some(file) => reading.source(file)?,
                None => source.as_str(),
            };
            Some(text.split('\n').map(str::to_string).collect())
        };
        // The edits of each file of the program: the entry and its modules. A file of a package, also one required by
        // its path inside the program's folder, is not the program's to change.
        let mine = |file: &str| file == entry || reading.own.iter().any(|one| one == file);
        let mut by_file: Vec<(String, Vec<(Edit, String)>)> = Vec::new();
        let all = if err.all.is_empty() { std::slice::from_ref(&err) } else { err.all.as_slice() };
        // An edit is in its mistake's file, or in the file it names, where a name is declared; a fix is made whole or not
        // at all, so one with an edit in a file that is not the program's is left.
        for error in all {
            let Some(fix) = fix_of(error, &lines_of, entry) else { continue };
            let own = error.span.file.as_deref().unwrap_or(entry).to_string();
            if !fix.edits.iter().all(|edit| mine(edit.file.as_deref().unwrap_or(&own))) {
                continue;
            }
            for edit in fix.edits {
                let file = edit.file.clone().unwrap_or_else(|| own.clone());
                match by_file.iter_mut().find(|(one, _)| *one == file) {
                    Some((_, edits)) => edits.push((edit, fix.title.clone())),
                    None => by_file.push((file, vec![(edit, fix.title.clone())])),
                }
            }
        }
        if by_file.is_empty() {
            return Ok(false);
        }
        let mut changed = false;
        for (file, edits) in by_file {
            let full = file.split('/').fold(dir.to_path_buf(), |out, part| out.join(part));
            let Ok(bytes) = std::fs::read(&full) else { continue };
            let raw = String::from_utf8_lossy(&bytes).into_owned();
            let bom = if raw.starts_with('\u{feff}') { "\u{feff}" } else { "" };
            let crlf = raw.contains("\r\n");
            let only: Vec<Edit> = edits.iter().map(|(edit, _)| edit.clone()).collect();
            let (text, done) = apply_edits(&read_source(&raw), &only);
            if done.is_empty() {
                continue;
            }
            let text = if crlf { text.replace('\n', "\r\n") } else { text };
            std::fs::write(&full, format!("{bom}{text}")).map_err(|err| format!("{file}: {err}"))?;
            changed = true;
            // Only what was made is said: an edit that overlapped another waits for the next round.
            for edit in done {
                let title =
                    edits.iter().find(|(one, _)| *one == edit).map(|(_, title)| title.clone()).unwrap_or_default();
                made.push(Made { file: file.clone(), line: edit.line, col: edit.col, title });
            }
        }
        if !changed {
            return Ok(false);
        }
    }
    Ok(false)
}
