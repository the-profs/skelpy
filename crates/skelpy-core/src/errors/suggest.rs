//! The name a person probably meant, out of the names the program has.

use super::{CompileError, Replace, Span};
use crate::syntax::show::written_name;

// Edits to turn one word into the other, where two letters swapped count as one slip.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in table.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in table[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (table[i - 1][j] + 1).min(table[i][j - 1] + 1).min(table[i - 1][j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(table[i - 2][j - 2] + 1);
            }
            table[i][j] = best;
        }
    }
    table[a.len()][b.len()]
}

// Whether a name, the last part of a module's, starts with a capital, as a kind does.
fn has_capital(name: &str) -> bool {
    name.rsplit('.').next().is_some_and(|last| last.starts_with(char::is_uppercase))
}

/// The nearest of `names` when it is close enough to be a slip of the keys and not another word, as the program wrote
/// it: a local bound again is its name as written (`show::written_name`), one name with the local it was bound again
/// over, so `t` and the `t` bound again are one name and not two as near.
pub fn nearest<'a>(word: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    // JavaScript rounds a half up: a word of 4 letters takes 1, one of 5 takes 2.
    let letters = word.chars().count();
    // One letter for another is another name, and no slip: `a` is not `b`, though it is `A`.
    let limit = if letters == 1 { 0 } else { ((letters * 2 + 3) / 6).max(1) };
    let lower = word.to_lowercase();
    let mut best = None;
    let mut best_distance = limit + 1;
    for name in names.into_iter().map(written_name) {
        if name == word {
            continue;
        }
        let apart = distance(&lower, &name.to_lowercase());
        // A kind is written with a capital and a value without: `Tool` is no slip of `tools`, though `tool` is one of
        // `Tool`.
        if apart > 0 && has_capital(word) != has_capital(name) {
            continue;
        }
        if apart < best_distance {
            best = Some(name);
            best_distance = apart;
        }
    }
    best
}

/// The nearest of names that are written with their module, `seats.add_seats`, to a word that may leave it out, as
/// `add_seats` and `add_seat` do.
pub fn nearest_in_modules<'a>(word: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let names: Vec<&str> = names.into_iter().collect();
    // As much of a name's end as the word has parts.
    let parts = word.matches('.').count() + 1;
    let end = |name: &'a str| name.rmatch_indices('.').nth(parts - 1).map_or(name, |(at, _)| &name[at + 1..]);
    let of = |found: &str| names.iter().copied().find(|name| end(name) == found);
    of(word)
        .or_else(|| nearest(word, names.iter().copied()))
        .or_else(|| of(nearest(word, names.iter().copied().map(end))?))
}

/// `did you mean ...?` for the nearest name, when there is one.
pub fn did_you_mean<'a>(word: &str, names: impl IntoIterator<Item = &'a str>) -> Option<String> {
    nearest(word, names).map(|found| format!("did you mean `{found}`?"))
}

/// What a slip of the keys says: what to try, and the edit that makes it when the compiler is sure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slip {
    /// What to try.
    pub help: Option<String>,
    /// The edit.
    pub replace: Vec<Replace>,
}

impl Slip {
    /// The mistake that a word is, with what the slip says of it.
    #[must_use]
    pub fn told(self, span: &Span, reason: impl Into<String>) -> CompileError {
        CompileError { help: self.help, replace: self.replace, ..CompileError::new(span.clone(), reason) }
    }
}

// Whether a word is a name with one slip, or with two in one place of it. Letters that differ here and there are another
// word: `plus_days` is not `plus_years`, though it is near enough to ask. So is a word whose first letter is another, and
// a short one with any letter changed: `Tool` is not `Bool`, nor `rate` `date`. So is a word whose digits are others:
// `log2` is no slip of `log`, nor `log10` of `log1p`.
fn is_a_slip(word: &str, name: &str, apart: usize) -> bool {
    let (word, name): (Vec<char>, Vec<char>) = (word.chars().collect(), name.chars().collect());
    let (mut letters, mut others) = (word.clone(), name.clone());
    letters.sort_unstable();
    others.sort_unstable();
    let digits = |letters: &[char]| letters.iter().filter(|c| c.is_ascii_digit()).copied().collect::<String>();
    if digits(&word) != digits(&name) {
        return false;
    }
    let changed = apart == 1 && word.len() == name.len() && letters != others;
    if changed && (word.len() < 5 || word.first() != name.first()) {
        return false;
    }
    let start = word.iter().zip(&name).take_while(|(a, b)| a == b).count();
    let end = word[start..].iter().rev().zip(name[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    apart < 2 || apart == 2 && word.len().max(name.len()) - start - end < 4
}

/// A slip of the keys the compiler is sure of: one name nearest, no other as near, and no other word. The help says it,
/// and the edit makes it, the word for the name at the place of the mistake.
pub fn slip<'a>(span: &Span, word: &str, names: impl IntoIterator<Item = &'a str>) -> Slip {
    let all: Vec<&str> = names.into_iter().map(written_name).collect();
    let Some(found) = nearest(word, all.iter().copied()) else { return Slip::default() };
    let help = Some(format!("did you mean `{found}`?"));
    let lower = word.to_lowercase();
    let apart = distance(&lower, &found.to_lowercase());
    let tied =
        all.iter().any(|name| *name != found && *name != word && distance(&lower, &name.to_lowercase()) == apart);
    if tied || !is_a_slip(&lower, &found.to_lowercase(), apart) {
        return Slip { help, replace: Vec::new() };
    }
    // A name of a module is written in its file by its last part: `place` for `orders.place`.
    let cut = match (word.rfind('.'), found.rfind('.')) {
        (Some(a), Some(b)) => a.min(b),
        _ => 0,
    };
    let same = cut > 0 && word[..cut] == found[..cut];
    let short = same.then(|| (word[cut + 1..].to_string(), found[cut + 1..].to_string()));
    let replace = vec![Replace::Text { span: span.clone(), old: word.to_string(), text: found.to_string(), short }];
    Slip { help, replace }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_name_is_a_slip_of_the_keys() {
        assert_eq!(nearest("lable", ["label", "price"]), Some("label"));
        assert_eq!(nearest("totally", ["label"]), None);
        assert_eq!(nearest("stokc", ["stock"]), Some("stock"));
        assert_eq!(nearest("b", ["a"]), None);
        assert_eq!(nearest("A", ["a"]), Some("a"));
        assert_eq!(nearest("b.Tool", ["b.tools"]), None, "a kind and a value");
        assert_eq!(nearest("b.tool", ["b.Tool"]), Some("b.Tool"));
        let effects = ["buy", "seats.add_seats", "shop.seats.take"];
        assert_eq!(nearest_in_modules("add_seats", effects), Some("seats.add_seats"));
        assert_eq!(nearest_in_modules("add_seat", effects), Some("seats.add_seats"));
        assert_eq!(nearest_in_modules("seat.take", effects), Some("shop.seats.take"));
        assert_eq!(nearest_in_modules("bui", effects), Some("buy"));
        assert_eq!(nearest_in_modules("leave", effects), None);
        let span = Span::default();
        assert_eq!(slip(&span, "lable", ["label"]).replace.len(), 1);
        assert!(slip(&span, "cat", ["bat", "rat"]).replace.is_empty());
        for (word, name) in [("log", "log2"), ("log1p", "log10"), ("exp2", "exp"), ("rate_2", "rate_1")] {
            assert!(slip(&span, word, [name]).replace.is_empty(), "{word} and {name}");
        }
        assert_eq!(slip(&span, "quantitiy", ["quantity"]).replace.len(), 1);
        assert_eq!(slip(&span, "recepits", ["receipts"]).replace.len(), 1, "two slips in one place");
    }

    #[test]
    fn a_word_near_a_name_that_is_no_slip_of_it_is_asked_and_not_changed() {
        let span = Span::default();
        let pairs = [("plus_days", "plus_years"), ("open_orders", "own_order"), ("Tool", "Bool"), ("rate", "date")];
        for (word, name) in pairs {
            let found = slip(&span, word, [name]);
            assert_eq!(found.help, Some(format!("did you mean `{name}`?")));
            assert_eq!(found.replace, Vec::new(), "{word}");
        }
    }

    #[test]
    fn a_local_bound_again_is_one_name_with_the_one_before_and_is_said_as_written() {
        let again = format!("total{}1", crate::syntax::show::AGAIN);
        let span = Span::default();
        let found = slip(&span, "totl", ["total", again.as_str()]);
        assert_eq!(found.help.as_deref(), Some("did you mean `total`?"));
        assert_eq!(found.replace.len(), 1, "the two are one name, so no other is as near");
        assert_eq!(nearest("totl", [again.as_str()]), Some("total"));
    }
}
