//! Every `sky` block of the documents is a program that compiles, and its tests pass. A block that is part of a
//! program, such as one `after` line, is marked `sky fragment` and only read. One marked `sky wrong` shows a mistake,
//! and does not compile. A `skyview` block is the views of the program of the `sky` block before it, its entry
//! `app.sky` unless the view imports another, each file after a line `<!-- path -->`.

use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Command;

const DOCUMENTS: [&str; 3] = ["README.md", "docs/guide.md", "docs/reference.md"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// A folder of its own for a block, with its files written into it.
fn folder(document: &str, line: usize, files: &[(String, String)]) -> PathBuf {
    let name = document.replace(['/', '.'], "-");
    let dir = std::env::temp_dir().join(format!("skelpy-documents-{}-{name}-{line}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("written");
    }
    dir
}

// What the command says of a folder: whether it did what it was asked, and what it said.
fn skelpy(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).current_dir(dir).output().expect("it runs");
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), said)
}

fn first_line(said: &str) -> &str {
    said.lines().find(|line| !line.trim().is_empty()).unwrap_or("")
}

// The files of a block of views and of the program before it: a view imports its program by the name of its entry,
// and each file of the block follows a line `<!-- path -->`, or the block is one view, `Home.skyview`.
fn view_files(entry: &str, body: &str) -> Vec<(String, String)> {
    let import = Regex::new(r"(?m)^\s*import ([a-z][a-z0-9_]*)\b").expect("a pattern");
    let marked = Regex::new(r"(?m)^<!-- (\S+) -->\n").expect("a pattern");
    let name = import.captures(body).map_or("app", |m| m.get(1).expect("a name").as_str()).to_string();
    let name = if body.contains(&format!("import {name}.")) { "app".to_string() } else { name };
    let mut files = vec![
        ("sky.json".to_string(), format!(r#"{{ "name": "app", "version": "0.1.0", "main": "{name}.sky" }}"#)),
        (format!("{name}.sky"), entry.to_string()),
    ];
    let marks: Vec<_> = marked.captures_iter(body).collect();
    if marks.is_empty() {
        files.push(("Home.skyview".into(), body.to_string()));
    }
    for (i, mark) in marks.iter().enumerate() {
        let start = mark.get(0).expect("a mark").end();
        let end = marks.get(i + 1).map_or(body.len(), |next| next.get(0).expect("a mark").start());
        files.push((mark[1].to_string(), body[start..end].to_string()));
    }
    files
}

#[test]
fn the_documents_show_programs_that_compile() {
    let block = Regex::new(r"(?ms)^```(sky|skyview)( fragment| wrong)?\n(.*?)^```$").expect("a pattern");
    let mut wrong = Vec::new();
    let mut seen = 0;
    for document in DOCUMENTS {
        let text = std::fs::read_to_string(root().join(document)).expect("the document");
        let mut entry = String::new();
        for found in block.captures_iter(&text) {
            let (kind, mark, body) = (&found[1], found.get(2).map_or("", |m| m.as_str()), &found[3]);
            if mark == " fragment" {
                continue;
            }
            seen += 1;
            let line = text[..found.get(0).expect("a match").start()].lines().count() + 1;
            if kind == "skyview" {
                let dir = folder(document, line, &view_files(&entry, body));
                let (ok, said) = skelpy(&dir, &["check", "."]);
                if mark == " wrong" && ok {
                    wrong.push(format!("{document}:{line}: a block marked wrong compiles"));
                } else if mark != " wrong" && !ok {
                    wrong.push(format!("{document}:{line}: {}", first_line(&said)));
                }
                let _ = std::fs::remove_dir_all(dir);
                continue;
            }
            if mark == " wrong" {
                // A screen of its own, so what the block shows is all that can be wrong.
                let dir =
                    folder(document, line, &[("app.sky".into(), format!("{body}\nscreen Shown {{ text \"x\" }}\n"))]);
                if skelpy(&dir, &["check", "app.sky"]).0 {
                    wrong.push(format!("{document}:{line}: a block marked wrong compiles"));
                }
                let _ = std::fs::remove_dir_all(dir);
                continue;
            }
            entry = body.to_string();
            let dir = folder(document, line, &[("app.sky".into(), entry.clone())]);
            let (ok, said) = skelpy(&dir, &["test", "app.sky"]);
            // A program with no test compiles, and has nothing to run.
            if !ok && !first_line(&said).starts_with("no tests in app.sky: ") {
                wrong.push(format!("{document}:{line}: {}", first_line(&said)));
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    assert!(seen > 15, "{seen} blocks");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// The kind of the first mistake `check --json` gives of a folder, or none when it compiles.
fn kind_of_mistake(dir: &Path, entry: &str) -> Option<String> {
    let (ok, said) = skelpy(dir, &["check", entry, "--json"]);
    if ok {
        return None;
    }
    let kind = Regex::new(r#""kind":"([a-z-]+)""#).expect("a pattern");
    Some(kind.captures(&said).map_or_else(|| format!("no kind: {}", first_line(&said)), |m| m[1].to_string()))
}

#[test]
fn every_page_of_the_mistakes_shows_its_mistake_and_the_program_mended() {
    let page = Regex::new(r"(?m)^## (\S+)$").expect("a pattern");
    let block = Regex::new(r"(?ms)^```(sky|skyview)( fragment| wrong)?\n(.*?)^```$").expect("a pattern");
    let text = std::fs::read_to_string(root().join("docs/errors.md")).expect("the document");
    let starts: Vec<(usize, String)> =
        page.captures_iter(&text).map(|m| (m.get(0).expect("a page").start(), m[1].to_string())).collect();
    let mut wrong = Vec::new();
    let mut shown = 0;
    for (i, (start, kind)) in starts.iter().enumerate() {
        let end = starts.get(i + 1).map_or(text.len(), |next| next.0);
        let body = &text[*start..end];
        // A block of views is of the program of the page's block before it, or of an empty one.
        let mut entry = String::new();
        for found in block.captures_iter(body) {
            let (language, mark, program) = (&found[1], found.get(2).map_or("", |m| m.as_str()), &found[3]);
            if mark == " fragment" {
                continue;
            }
            shown += 1;
            let line = text[..start + found.get(0).expect("a block").start()].lines().count() + 1;
            let (files, checked) = if language == "skyview" {
                (view_files(&entry, program), ".")
            } else {
                if mark.is_empty() {
                    entry = program.to_string();
                }
                (vec![("app.sky".to_string(), program.to_string())], "app.sky")
            };
            let dir = folder("docs/errors.md", line, &files);
            let found_kind = kind_of_mistake(&dir, checked);
            match (mark, found_kind) {
                (" wrong", None) => wrong.push(format!("errors.md:{line}: the program of {kind} compiles")),
                (" wrong", Some(other)) if other != *kind => {
                    wrong.push(format!("errors.md:{line}: the program of {kind} is refused as {other}"));
                }
                ("", Some(other)) => {
                    wrong.push(format!("errors.md:{line}: the program {kind} mends is refused: {other}"));
                }
                _ => {}
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    assert!(shown > 40, "{shown} blocks");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
