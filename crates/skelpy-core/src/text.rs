//! Texts as every build of Skelpy reads them: in one order, and with the same spaces around them, whatever the
//! language a build is written in.

use std::cmp::Ordering;

/// Two texts in their order: by their units of UTF-16, as the first build sorted them, so names, members, and the
/// values `min` and `max` compare come in the same order in every build.
#[must_use]
pub fn order(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    // The bytes of UTF-8 are in the same order as the units of UTF-16, but for a character of two units, whose bytes
    // start at F0, which goes before one of a single unit from U+E000 on, whose bytes start at EE or EF.
    // What they begin with alike is passed eight bytes at a time.
    let alike = a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0).take_while(|(x, y)| x == y).count() * 8;
    match a[alike..].iter().zip(&b[alike..]).find(|(x, y)| x != y) {
        Some((x, y)) if *x >= 0xee && *y >= 0xee && (*x >= 0xf0) != (*y >= 0xf0) => y.cmp(x),
        Some((x, y)) => x.cmp(y),
        None => a.len().cmp(&b.len()),
    }
}

/// Whether a character is a space that `trim` takes away: the spaces and the ends of lines of ECMAScript (its
/// `WhiteSpace` and `LineTerminator`), which are not Unicode's `White_Space`: U+FEFF is one and U+0085 is not.
#[must_use]
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// A text without the spaces at its ends (`is_space`).
#[must_use]
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// So many of a thing, in words: `1 event`, `2 events`, `2 people`.
#[must_use]
pub fn counted(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {}", many(word)) }
}

/// The word for more than one of a thing: `events`, `benches`, `people`.
#[must_use]
pub fn many(word: &str) -> String {
    match word {
        "person" => "people".into(),
        _ if word.ends_with("ch") => format!("{word}es"),
        _ => format!("{word}s"),
    }
}

/// A name of a program without the module that declares it: `orders.Paid` is the `Paid` of `orders`.
#[must_use]
pub fn own_name(name: &str) -> &str {
    name.rfind('.').map_or(name, |dot| &name[dot + 1..])
}

/// Whether a name starts with a capital letter, as those of records, enums, tags, views, and screens do.
#[must_use]
pub fn starts_upper(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::{order, trim};
    use std::cmp::Ordering;

    #[test]
    fn texts_are_ordered_by_their_units_of_utf16() {
        // U+FF5E is one unit, above the two of U+1F600, though its code point is below.
        assert_eq!(order("\u{ff5e}", "\u{1f600}"), Ordering::Greater);
        assert_eq!(order("a", "b"), Ordering::Less);
        assert_eq!(order("ab", "a"), Ordering::Greater);
        let texts =
            ["", "a", "é", "\u{d7ff}", "\u{e000}", "\u{ff5e}", "\u{ffff}", "\u{10000}", "\u{1f600}", "\u{10ffff}"];
        for a in texts.iter().flat_map(|a| texts.map(|end| format!("{a}{end}"))) {
            for b in texts.iter().flat_map(|b| texts.map(|end| format!("{b}{end}"))) {
                assert_eq!(order(&a, &b), a.encode_utf16().cmp(b.encode_utf16()), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn trim_takes_the_spaces_of_ecmascript() {
        assert_eq!(trim("\u{feff} a b\u{3000}\n"), "a b");
        assert_eq!(trim("\u{85}a\u{85}"), "\u{85}a\u{85}");
    }
}
