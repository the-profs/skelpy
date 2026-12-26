//! `skelpy doc`: the pages of a program or a package, made of what its files say already. The comment just above a
//! declaration is what its page says of it; its signature is as it is written; what the compiler knows of it, who may run
//! an effect and what changes a value, is said with it, as `skelpy map` says it; and its examples are the tests that name
//! it, which run. See docs/design/documentation.md.

mod book;
mod code;
mod comment;
mod page;

use crate::End;
use crate::args::Parsed;
use crate::check::{entry_given, folder_of, right};
use book::Book;
use skelpy_runtime::disk::replace_file;
use std::path::{Path, PathBuf};

pub use book::{Unfound, read_book};

// What each page says made it, so that no other file is written over or taken away.
const MARK: &str = "<meta name=\"generator\" content=\"skelpy doc\">";

// Writes the pages in a folder, and takes away those of a declaration's file that is gone.
fn write(book: &Book, out: &Path) -> Result<usize, String> {
    let disk = |path: &Path, err: std::io::Error| format!("{}: {err}", path.display());
    std::fs::create_dir_all(out).map_err(|err| disk(out, err))?;
    let pages = page::pages(book);
    let ours = |path: &Path| std::fs::read_to_string(path).is_ok_and(|text| text.contains(MARK));
    for (name, _) in &pages {
        let path = out.join(name);
        if path.exists() && !ours(&path) {
            return Err(format!(
                "{} is not a page of skelpy doc, and is left as it is: say another folder with --out",
                path.display()
            ));
        }
    }
    for entry in std::fs::read_dir(out).map_err(|err| disk(out, err))? {
        let path = entry.map_err(|err| disk(out, err))?.path();
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if name.ends_with(".html") && !pages.iter().any(|(page, _)| *page == name) && ours(&path) {
            std::fs::remove_file(&path).map_err(|err| disk(&path, err))?;
        }
    }
    for (name, text) in &pages {
        let path = out.join(name);
        // One that says what it said is not written again, so what watches the folder sees only what changed.
        if std::fs::read_to_string(&path).is_ok_and(|there| there == *text) {
            continue;
        }
        replace_file(&path, text.as_bytes()).map_err(|err| disk(&path, err))?;
    }
    Ok(pages.len())
}

/// Runs `skelpy doc`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_given(args) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let book = match read_book(&file).map_err(End::Failed).and_then(|read| right(&file, read)) {
        Ok(book) => book,
        Err(end) => return end,
    };
    let json = args.has("--json");
    if let Some(name) = args.pos.first() {
        return match book.find(name) {
            Ok(found) => {
                println!("{}", if json { found.json().pretty() } else { found.text() });
                End::Code(0)
            }
            Err(Unfound(why)) => End::Failed(why),
        };
    }
    if json {
        println!("{}", book.json().pretty());
        return End::Code(0);
    }
    for line in &book.lost {
        eprintln!("{line}");
    }
    if args.has("--check") {
        let missing = book.unsaid();
        for line in &missing {
            eprintln!("{line}");
        }
        if missing.is_empty() && book.lost.is_empty() {
            println!("{file}: each thing it exports has a comment, and each name they say is there");
            return End::Code(0);
        }
        return End::Code(1);
    }
    let out = args.value("--out").map_or_else(|| folder_of(&file).join("doc"), PathBuf::from);
    match write(&book, &out) {
        Ok(pages) => {
            let index = out.join(page::INDEX);
            println!("wrote {}: open {}", skelpy_core::text::counted(pages, "page"), index.display());
            End::Code(0)
        }
        Err(why) => End::Failed(why),
    }
}
