//! The names in what the compiler knows of a declaration, which the map says as text: `cuts.cut, when grams > 1`.

use super::book::{Book, PURPOSE, Place};
use super::code::Names;
use std::collections::HashMap;

/// What says the interfaces that a kind has, and the kinds that have an interface.
pub const HAS: &str = "has";
pub const HAD_BY: &str = "had by";

/// What the guarantees are, among the facts.
pub const WHAT_HOLDS: &str = "what holds";

// What a word of a fact says before it that the word is a declaration.
const SAID_BEFORE: [&str; 12] = [
    "view ",
    "flow ",
    "screen ",
    "effect ",
    "pure ",
    "gate ",
    "from ",
    "through ",
    "count of ",
    "sum of ",
    "written to ",
    "why ",
];

// What says the purposes that a person's data is kept for.
const KEPT_FOR: &str = "kept for ";

// What says that the names after it, one or more, are declarations.
const LISTED_AFTER: [&str; 6] = [KEPT_FOR, " on ", "the windows of ", "each row of ", "outside any: ", "across every "];

fn is_name(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'
}

// The words of a fact that may be names, each with where it starts. A text is what the program says, and no name.
fn words(said: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(ch) = said[at..].chars().next() {
        let rest = &said[at..];
        if ch == '"' {
            let mut escaped = false;
            let end = rest[1..].find(|ch: char| {
                let ends = ch == '"' && !escaped;
                escaped = ch == '\\' && !escaped;
                ends
            });
            at = end.map_or(said.len(), |end| at + end + 2);
        } else if is_name(ch) {
            let word = &rest[..rest.find(|ch| !is_name(ch)).unwrap_or(rest.len())];
            out.push((at, word.trim_end_matches('.')));
            at += word.len();
        } else {
            at += ch.len_utf8();
        }
    }
    out
}

// The parts of a word that start it and may be a name, the longest first: `orders.Order.total` is a field of
// `orders.Order`.
fn starts_of(word: &str) -> impl Iterator<Item = &str> {
    std::iter::once(word).chain(word.rmatch_indices('.').map(|(at, _)| &word[..at]))
}

/// A fact with each name as a package gives it, in place of the one it has in a file that the package keeps inside.
pub fn as_given(said: &str, given: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut done = 0;
    for (at, word) in words(said) {
        if let Some((own, name)) = starts_of(word).find_map(|own| Some((own, given.get(own)?))) {
            out.push_str(&said[done..at]);
            out.push_str(name);
            done = at + own.len();
        }
    }
    out + &said[done..]
}

/// Where a fact names declarations, and the place of each. A fact is said in names of the whole program, among words
/// that may be those of a declaration too: `window` in `a window or skelpy call`, and a parameter of an effect, which a
/// value of another file may be called as. So a word is a name where the fact is known to say one: in a condition, one
/// that the file may name; in a list, the first of each item; and anywhere, what the word before it says is one.
pub fn named_in<'b>(book: &'b Book, of: &str, said: &str, names: &Names) -> Vec<(usize, usize, &'b Place)> {
    let asks = matches!(of, "allowed when" | "open to" | "refuses" | "works in" | "schedules");
    let of_a_system = of.ends_with(" a database") || of.ends_with(" another system");
    let lists = of_a_system
        || matches!(
            of,
            "holds whole" | "changes" | "calls" | "changed by" | "shown on" | "shows" | HAS | HAD_BY | WHAT_HOLDS
        )
        || of.starts_with("reads a copy");
    let mut out = Vec::new();
    for (at, word) in words(said) {
        let (before, after) = (&said[..at], &said[at + word.len()..]);
        // Whether it is one of the names that these words say a list of.
        let is_of = |list: &str| {
            let since = before.rsplit_once(list).map(|(_, since)| since.rsplit(": ").next().unwrap_or(since));
            since.is_some_and(|since| since.split(", ").all(|one| one.chars().all(is_name)))
        };
        let found = if is_of(KEPT_FOR) {
            book.place(&format!("{PURPOSE} {word}")).map(|place| (word, place))
        } else {
            starts_of(word).find_map(|whole| Some((whole, book.place(whole)?)))
        };
        // The module of a name is no name by itself in what is said.
        let Some((whole, place)) = found.filter(|(_, place)| !place.anchor.is_empty()) else { continue };
        // What is asked of a system is in its own words, and what is done with the answer is after them.
        let of_a_system = of_a_system && !before.rsplit("; ").next().is_some_and(|one| one.contains(" once by "));
        let begins = before.is_empty() || before.ends_with("; ");
        let starts = begins || before.ends_with(", ") && !of_a_system;
        let alone = after.is_empty() || after.starts_with([',', ';', ':', '(']) || after.starts_with(" (");
        let is_one = if asks {
            names.knows(whole)
        } else {
            lists && (starts && alone || begins && of == WHAT_HOLDS)
                || !of_a_system
                    && (whole.contains('.')
                        || after.starts_with('(') && names.knows(whole)
                        || SAID_BEFORE.iter().any(|said| before.ends_with(said))
                        || LISTED_AFTER.iter().any(|said| is_of(said)))
        };
        if is_one {
            out.push((at, at + whole.len(), place));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(names: &[&str]) -> Book {
        let place = |name: &&str| (name.to_string(), Place { page: String::new(), anchor: name.to_string() });
        Book {
            title: String::new(),
            entry: String::new(),
            version: None,
            package: false,
            pages: Vec::new(),
            guarantees: Vec::new(),
            lost: Vec::new(),
            names: Vec::new(),
            places: names.iter().map(place).collect(),
            again: std::sync::Arc::default(),
        }
    }

    // The names of a fact that lead somewhere, on the page of the program's own file.
    fn led(of: &str, said: &str) -> Vec<String> {
        let names =
            ["pile", "cut", "cuts.cut", "cuts.Stone", "window", "Shelf", "is_wide", "sorting", "purpose teaching"];
        let book = book(&names);
        let read = Names { each: HashMap::from([("pile".into(), "pile".into())]), ..Names::default() };
        named_in(&book, of, said, &read).into_iter().map(|(from, to, _)| said[from..to].to_string()).collect()
    }

    #[test]
    fn a_list_names_what_each_item_starts_with() {
        assert_eq!(led("changes", "pile, cuts.cut"), ["pile", "cuts.cut"]);
        assert_eq!(led("changed by", "cut (rows of its caller); cuts.cut"), ["cut", "cuts.cut"]);
        assert_eq!(led("run by", "a window or skelpy call"), Vec::<String>::new());
    }

    #[test]
    fn a_condition_names_what_the_file_may_name() {
        assert_eq!(led("refuses", "\"no pile \\\" of pile\", when pile.is_empty and cuts.cut > 1"), ["pile"]);
        assert_eq!(led("allowed when", "cut == caller"), ["cut"]);
    }

    #[test]
    fn a_word_that_says_what_is_after_it_names_it() {
        assert_eq!(
            led("grams", "seen by anyone, through view cuts.Stone on Shelf, Shelf"),
            ["cuts.Stone", "Shelf", "Shelf"]
        );
        assert_eq!(led(WHAT_HOLDS, "pile reaches the windows of Shelf, and no window of it"), ["pile", "Shelf"]);
        assert_eq!(led("name", "personal data of cut, kept for teaching, sorting"), ["teaching"]);
    }

    #[test]
    fn what_is_asked_of_a_system_is_in_its_own_words() {
        let said = "pile: insert into cuts.cut (window) values ($1) once by id then cuts.cut else nothing";
        assert_eq!(led("writes to a database", said), ["pile", "cuts.cut"]);
        assert_eq!(led("reads from a database", "pile: select cuts.cut from cut"), ["pile"]);
    }

    #[test]
    fn a_fact_says_what_is_kept_inside_as_the_package_gives_it() {
        let given = HashMap::from([("table.Row".to_string(), "Row".to_string())]);
        assert_eq!(as_given("table.Row.n; my.table.Row, \"table.Row\"", &given), "Row.n; my.table.Row, \"table.Row\"");
    }
}
