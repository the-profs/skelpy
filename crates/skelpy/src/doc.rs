//! `skelpy doc`: the pages of a program or a package, made of what its files say already. The comment just above a
//! declaration is what its page says of it; its signature is as it is written; what the compiler knows of it, who may run
//! an effect and what changes a value, is said with it, as `skelpy map` says it; and its examples are the tests that name
//! it, which run. See docs/design/documentation.md.

mod book;
mod code;
mod comment;
mod fact;
mod lost;
mod page;
mod read;

use crate::End;
use crate::args::{Parsed, Usage};
use crate::check::{entry_given, folder_of, right};
use book::{Book, Lost};
use page::PageOf;
use skelpy_core::value::json::Json;
use skelpy_runtime::disk::replace_file;
use std::path::{Path, PathBuf};

pub use book::Unfound;
pub use read::read_book;

// Writes the pages in a folder, and takes away those of a file that is gone.
fn write(book: &Book, program: &Path, out: &Path) -> Result<usize, String> {
    let disk = |path: &Path, err: std::io::Error| format!("{}: {err}", path.display());
    std::fs::create_dir_all(out).map_err(|err| disk(out, err))?;
    let pages = page::pages(book);
    // In the folder of the program, a page of a file that is there no more is of what the program was called before.
    let real = |path: &Path| std::fs::canonicalize(path).map_err(|err| disk(path, err));
    let in_its_folder = real(out)?.starts_with(real(program)?);
    let was_this = |file: &str| in_its_folder && (file == book.entry || !program.join(file).exists());
    // Why the pages may not take the place of a file, or take it away.
    let kept = |path: &Path| match page::page_of(book, &std::fs::read_to_string(path).unwrap_or_default()) {
        None => Some("is not a page of skelpy doc".to_string()),
        Some(PageOf::Another(name, file)) if !was_this(file) => Some(format!("is a page of {name}, from {file}")),
        Some(_) => None,
    };
    for path in pages.iter().map(|(name, _)| out.join(name)).filter(|path| path.exists()) {
        if let Some(why) = kept(&path) {
            return Err(format!("{} {why}, and is left as it is: say another folder with --out", path.display()));
        }
    }
    for entry in std::fs::read_dir(out).map_err(|err| disk(out, err))? {
        let path = entry.map_err(|err| disk(out, err))?.path();
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let is_gone = name.ends_with(".html") && !pages.iter().any(|(page, _)| *page == name);
        if is_gone && kept(&path).is_none() {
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

// Whether each thing that is exported has a comment, and each name that a comment says is there.
fn check(book: &Book, file: &str, json: bool) -> End {
    let wrong: Vec<Lost> = book.unsaid();
    let wrong: Vec<&Lost> = book.lost.iter().chain(&wrong).collect();
    let is_right = wrong.is_empty();
    if json {
        let one = |one: &&Lost| {
            Json::Object(vec![
                ("file".into(), Json::Text(one.file.clone())),
                ("line".into(), Json::Int(i64::from(one.line))),
                ("reason".into(), Json::Text(one.why.clone())),
            ])
        };
        let errors = Json::List(wrong.iter().map(one).collect());
        println!("{}", Json::Object(vec![("ok".into(), Json::Bool(is_right)), ("errors".into(), errors)]).line());
    } else if is_right {
        println!("{file}: each thing it exports has a comment, and each name they say is there");
    }
    if !json {
        for one in wrong {
            eprintln!("{one}");
        }
    }
    End::Code(u8::from(!is_right))
}

/// Runs `skelpy doc`.
pub fn run(args: &Parsed) -> End {
    if let (true, Some(name)) = (args.has("--check"), args.pos.first()) {
        return End::Usage(Usage(format!(
            "doc --check reads every comment, and {name} is one name: say one or the other"
        )));
    }
    let file = match entry_given(args) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let book = match read_book(&file).map_err(End::Failed).and_then(|read| right(&file, read)) {
        Ok(book) => book,
        Err(end) => return end,
    };
    let json = args.has("--json");
    if args.has("--check") {
        return check(&book, &file, json);
    }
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
    let out = args.value("--out").map_or_else(|| folder_of(&file).join("doc"), PathBuf::from);
    match write(&book, &folder_of(&file), &out) {
        Ok(pages) => {
            let index = out.join(page::INDEX);
            println!("wrote {}: open {}", skelpy_core::text::counted(pages, "page"), index.display());
            End::Code(0)
        }
        Err(why) => End::Failed(why),
    }
}
