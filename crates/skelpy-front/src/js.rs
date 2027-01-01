//! JavaScript, as the compiler writes it.

use std::fmt::Write;

/// A text as JavaScript writes one, between double quotes.
pub(crate) fn text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for letter in text.chars() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // What ends a line of a script, or may not stand in one as it is, and what a page could read as the end
            // of its script.
            '<' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(letter));
            }
            control if u32::from(control) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The HTML of a template as JavaScript writes a text, between single quotes: its tags are left as they are, but
/// where a page that holds the script could read the end of it, or the start of a comment.
pub(crate) fn html(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 2);
    out.push('\'');
    for (at, letter) in html.char_indices() {
        let rest = &html.as_bytes()[at + letter.len_utf8()..];
        let starts = |with: &[u8]| rest.len() >= with.len() && rest[..with.len()].eq_ignore_ascii_case(with);
        match letter {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '<' if starts(b"/script") || starts(b"!--") => out.push_str("\\x3c"),
            '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(letter));
            }
            control if u32::from(control) < 0x20 && control != '\t' => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::{html, text};

    #[test]
    fn the_html_of_a_template_keeps_its_tags_and_ends_no_script() {
        assert_eq!(html("<p class=\"a\">it's</p><!>"), "'<p class=\"a\">it\\'s</p><!>'");
        assert_eq!(html("<b title=\"</ScRipt><!--\">a\\b\n</b>"), "'<b title=\"\\x3c/ScRipt>\\x3c!--\">a\\\\b\\n</b>'");
    }

    #[test]
    fn a_text_is_written_so_that_javascript_reads_the_same_text() {
        assert_eq!(text("tea"), "\"tea\"");
        assert_eq!(text("a \"b\" \\ c"), "\"a \\\"b\\\" \\\\ c\"");
        assert_eq!(text("line\nnext\ttab\r"), "\"line\\nnext\\ttab\\r\"");
        assert_eq!(text("</script>"), "\"\\u003c/script>\"");
        assert_eq!(text("\u{2028}\u{2029}\u{1}"), "\"\\u2028\\u2029\\u0001\"");
        assert_eq!(text("è 茶 🍵"), "\"è 茶 🍵\"");
    }
}
