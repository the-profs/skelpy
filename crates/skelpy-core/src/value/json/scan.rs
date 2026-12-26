//! A text read as JSON, a token at a time: what JSON is, in one place for what reads it whole (`parse_json`) and for what
//! reads it as a kind (`read`).

use super::NotJson;
use crate::value::codec::VALUE_DEPTH;
use std::borrow::Cow;

/// How deep the lists and the objects of a JSON text read whole may be in one another: as deep as those of any value that
/// is written, of which a level is at most an object and a list, and not so deep that a reader runs out of its stack.
pub(super) const DEPTH_MOST: usize = 2 * VALUE_DEPTH;

/// A text of JSON, and where a reader is in it.
#[derive(Clone)]
pub(super) struct Scan<'t> {
    text: &'t str,
    at: usize,
}

impl<'t> Scan<'t> {
    pub(super) fn new(text: &'t str) -> Scan<'t> {
        Scan { text, at: 0 }
    }

    /// The byte that a value, or what is between two, starts with, after the space before it.
    pub(super) fn next(&mut self) -> Option<u8> {
        let bytes = self.text.as_bytes();
        loop {
            let byte = *bytes.get(self.at)?;
            if !matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                return Some(byte);
            }
            self.at += 1;
        }
    }

    /// Goes past a byte when it is what comes next.
    pub(super) fn eat(&mut self, byte: u8) -> bool {
        let there = self.next() == Some(byte);
        self.at += usize::from(there);
        there
    }

    /// Goes past `null`, `true`, or `false`, when it is what comes next.
    pub(super) fn word(&mut self, word: &str) -> Option<()> {
        self.next()?;
        let there = self.text.as_bytes()[self.at..].starts_with(word.as_bytes());
        self.at += if there { word.len() } else { 0 };
        there.then_some(())
    }

    /// What comes after an item of a list or a field of an object: whether there is another, or the sign that ends them.
    pub(super) fn more(&mut self, end: u8) -> Option<bool> {
        if self.eat(b',') {
            return Some(true);
        }
        self.eat(end).then_some(false)
    }

    /// The name of a field, and the `:` after it.
    pub(super) fn name(&mut self) -> Option<Cow<'t, str>> {
        if self.next() != Some(b'"') {
            return None;
        }
        let name = self.string()?;
        self.eat(b':').then_some(name)
    }

    /// A number, as it is written.
    pub(super) fn number(&mut self) -> Option<&'t str> {
        fn digits(bytes: &[u8], at: &mut usize) -> Option<()> {
            let from = *at;
            while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
            (*at > from).then_some(())
        }
        let bytes = self.text.as_bytes();
        let from = self.at;
        self.at += usize::from(bytes.get(self.at) == Some(&b'-'));
        if bytes.get(self.at) == Some(&b'0') {
            self.at += 1;
            if bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
                return None;
            }
        } else {
            digits(bytes, &mut self.at)?;
        }
        if bytes.get(self.at) == Some(&b'.') {
            self.at += 1;
            digits(bytes, &mut self.at)?;
        }
        if matches!(bytes.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            self.at += usize::from(matches!(bytes.get(self.at), Some(b'+' | b'-')));
            digits(bytes, &mut self.at)?;
        }
        Some(&self.text[from..self.at])
    }

    /// A text, which is part of what is read when nothing in it is escaped.
    pub(super) fn string(&mut self) -> Option<Cow<'t, str>> {
        self.at += 1;
        let from = self.at;
        if self.plain()? == b'"' {
            self.at += 1;
            return Some(Cow::Borrowed(&self.text[from..self.at - 1]));
        }
        let mut out = String::from(&self.text[from..self.at]);
        loop {
            // At a `\`, which every escape starts with.
            self.at += 1;
            self.escaped(&mut out)?;
            let from = self.at;
            let end = self.plain()?;
            out.push_str(&self.text[from..self.at]);
            if end == b'"' {
                self.at += 1;
                return Some(Cow::Owned(out));
            }
        }
    }

    // Goes to the end of the letters that are written as they are: the `"` or the `\` there.
    fn plain(&mut self) -> Option<u8> {
        let bytes = self.text.as_bytes();
        let many = bytes[self.at..].iter().position(|byte| matches!(byte, b'"' | b'\\') || *byte < 0x20);
        self.at = many.map_or(bytes.len(), |many| self.at + many);
        bytes.get(self.at).copied().filter(|byte| *byte >= 0x20)
    }

    // The letter an escape writes, after its `\`.
    fn escaped(&mut self, out: &mut String) -> Option<()> {
        let escaped = *self.text.as_bytes().get(self.at)?;
        self.at += 1;
        out.push(match escaped {
            b'"' | b'\\' | b'/' => char::from(escaped),
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.hex()?;
                // A pair of halves is one letter; a half alone is no letter, and is read as the one that stands for a
                // letter that is not there.
                if (0xD800..0xDC00).contains(&first) && self.text.as_bytes()[self.at..].starts_with(b"\\u") {
                    let back = self.at;
                    self.at += 2;
                    let second = self.hex()?;
                    if (0xDC00..0xE000).contains(&second) {
                        out.push(char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00))?);
                        return Some(());
                    }
                    self.at = back;
                }
                char::from_u32(first).unwrap_or('\u{fffd}')
            }
            _ => return None,
        });
        Some(())
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.text.as_bytes().get(self.at..self.at + 4)?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        self.at += 4;
        u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    }

    /// Goes past a value, whatever it is and however deep it nests.
    pub(super) fn skip(&mut self) -> Option<()> {
        // The sign that ends each list and each object that is open, the innermost last.
        let mut open = Vec::new();
        loop {
            match self.next()? {
                b'"' => drop(self.string()?),
                b'n' => self.word("null")?,
                b't' => self.word("true")?,
                b'f' => self.word("false")?,
                b'-' | b'0'..=b'9' => drop(self.number()?),
                start @ (b'[' | b'{') => {
                    self.at += 1;
                    let end = if start == b'[' { b']' } else { b'}' };
                    if !self.eat(end) {
                        open.push(end);
                        if end == b'}' {
                            self.name()?;
                        }
                        continue;
                    }
                }
                _ => return None,
            }
            loop {
                let Some(end) = open.last().copied() else { return Some(()) };
                if self.more(end)? {
                    if end == b'}' {
                        self.name()?;
                    }
                    break;
                }
                open.pop();
            }
        }
    }

    /// What reads the text whole gives, or where the text stops being JSON: one that `read` took for JSON is it when
    /// nothing comes after its value.
    pub(super) fn whole<T>(mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Result<T, NotJson> {
        let value = read(&mut self);
        let done = self.next().is_none();
        if let Some(value) = value.filter(|_| done) {
            return Ok(value);
        }
        if self.text.bytes().all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r')) {
            return Err(NotJson::Empty);
        }
        // The last place read may be inside a letter of several bytes.
        let at = (0..=self.at.min(self.text.len())).rev().find(|at| self.text.is_char_boundary(*at)).unwrap_or(0);
        let (read, rest) = self.text.split_at(at);
        let last = read.rsplit('\n').next().unwrap_or_default();
        let (line, col) = (read.matches('\n').count() + 1, last.chars().count() + 1);
        Err(NotJson::At { line, col, found: rest.chars().next() })
    }
}
