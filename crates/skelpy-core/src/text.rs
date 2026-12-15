//! Texts as every build of Skelpy reads them: in one order, and with the same spaces around them, whatever the
//! language a build is written in.

use std::cmp::Ordering;

/// Two texts in their order: by their units of UTF-16, as the first build sorted them, so names, members, and the
/// values `min` and `max` compare come in the same order in every build.
#[must_use]
pub fn order(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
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
    }

    #[test]
    fn trim_takes_the_spaces_of_ecmascript() {
        assert_eq!(trim("\u{feff} a b\u{3000}\n"), "a b");
        assert_eq!(trim("\u{85}a\u{85}"), "\u{85}a\u{85}");
    }
}
