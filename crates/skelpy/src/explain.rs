//! `skelpy explain`: the page of a kind of mistake, as `check` names it, what it means and the program mended; with no
//! name, the list. The pages are compiled into the binary, so what they say is what this version of the compiler does.

use crate::End;
use crate::args::Parsed;
use skelpy_core::errors::suggest::nearest;

/// The pages of the kinds of mistakes, each a part of the file that starts with `## ` and its name.
const ERRORS: &str = include_str!("../../../docs/errors.md");

/// A page: the name of the mistake, its title, the first sentence of what it says, and its text.
pub struct Page {
    pub code: String,
    pub title: String,
    pub text: String,
}

// The file in its parts: what comes before the pages, and each page.
fn parts() -> Vec<&'static str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut at = 0;
    for line in ERRORS.split_inclusive('\n') {
        if line.starts_with("## ") {
            parts.push(&ERRORS[start..at]);
            start = at;
        }
        at += line.len();
    }
    parts.push(&ERRORS[start..]);
    parts
}

/// The pages, in the order of the file.
#[must_use]
pub fn error_pages() -> Vec<Page> {
    parts()
        .into_iter()
        .skip(1)
        .map(|part| {
            let code = part[3..].split_whitespace().next().unwrap_or("").to_string();
            let first = part.split('\n').skip(1).find(|line| !line.trim().is_empty()).unwrap_or("");
            let first = first.strip_suffix('.').unwrap_or(first);
            let title = first.split(". ").next().unwrap_or(first).to_string();
            Page { code, title, text: part.trim().to_string() }
        })
        .collect()
}

/// What `skelpy explain` and the documentation say before the pages: how fixes and pages are given.
#[must_use]
pub fn errors_intro() -> &'static str {
    parts().first().copied().unwrap_or("").trim()
}

/// Runs `skelpy explain`.
pub fn run(args: &Parsed) -> End {
    let pages = error_pages();
    let Some(wanted) = args.pos.first() else {
        println!("{}\n", errors_intro());
        for page in &pages {
            println!("{:<24} {}", page.code, page.title);
        }
        return End::Code(0);
    };
    let Some(page) = pages.iter().find(|page| page.code == *wanted) else {
        let near = nearest(wanted, pages.iter().map(|page| page.code.as_str()))
            .map(|near| format!("; did you mean {near}?"))
            .unwrap_or_default();
        return End::Failed(format!("no mistake is named {wanted}{near}; skelpy explain lists them"));
    };
    println!("{}", page.text);
    End::Code(0)
}
