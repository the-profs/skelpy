//! A part of an address, as a browser writes and reads it: the address of a screen, and the cookie of a device.

use std::fmt::Write as _;

/// A part of an address as `encodeURIComponent` writes it: each byte of UTF-8 but the letters, the digits, and
/// `-_.!~*'()` as `%` and two capital hex digits.
#[must_use]
pub fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// A part of an address with each `%` and two hex digits read as the byte they say, as `decodeURIComponent` reads it:
/// none when a `%` is not followed by two, or the bytes are not UTF-8.
#[must_use]
pub fn decode_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let pair = text.get(at + 1..at + 3).filter(|pair| pair.bytes().all(|b| b.is_ascii_hexdigit()))?;
            out.push(u8::from_str_radix(pair, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A text as a part of a path of an address: `encode_component` of it, but for `.` and `..`, which a browser takes for
/// this folder and the one above it however they are written, and so are written after a `~`; and a text that is one of
/// them after some `~`, after one more.
#[must_use]
pub fn encode_segment(text: &str) -> String {
    let encoded = encode_component(text);
    if is_dots(&encoded) { format!("~{encoded}") } else { encoded }
}

/// The text a part of a path holds, as `encode_segment` writes it: none when it does not decode.
#[must_use]
pub fn decode_segment(part: &str) -> Option<String> {
    let text = decode_component(part)?;
    Some(if is_dots(&text) { text.strip_prefix('~').map_or(text.clone(), str::to_string) } else { text })
}

fn is_dots(text: &str) -> bool {
    matches!(text.trim_start_matches('~'), "." | "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_goes_there_and_back() {
        assert_eq!(encode_component("a b/ç~"), "a%20b%2F%C3%A7~");
        assert_eq!(decode_component("a%20b%2F%C3%A7~").as_deref(), Some("a b/ç~"));
        assert_eq!(decode_component("%E0"), None);
        assert_eq!(decode_component("%2"), None);
        assert_eq!(decode_component("%+1"), None);
        for text in [".", "..", "~.", "~~..", "...", "~a", "~", "a b"] {
            let part = encode_segment(text);
            assert!(!matches!(part.as_str(), "." | ".."), "{part}");
            assert_eq!(decode_segment(&part).as_deref(), Some(text));
        }
        assert_eq!(encode_segment("..."), "...");
    }
}
