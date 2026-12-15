//! The bytes of a value, read as `docs/spec/values.md` says, and shown as its text, so a case says in words what a
//! frame holds. This reader is the suite's own, written from the specification and not from a build of Skelpy, so it
//! measures every build the same way; `conformance/spec/values.json` holds the examples it and the builds agree on.

use std::fmt::Write;

/// Why bytes are not a value.
#[derive(Debug, PartialEq, Eq)]
pub struct NotAValue(pub String);

/// The text of the one value the bytes hold; what is left after it is refused.
pub fn text_of(bytes: &[u8]) -> Result<String, NotAValue> {
    let mut reader = Reader { bytes, at: 0 };
    let mut out = String::new();
    reader.value(&mut out)?;
    if reader.at != bytes.len() {
        return Err(NotAValue(format!("{} bytes after the value", bytes.len() - reader.at)));
    }
    Ok(out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], NotAValue> {
        if n > self.bytes.len() - self.at {
            return Err(NotAValue(format!(
                "{n} bytes asked at {}, and {} are left",
                self.at,
                self.bytes.len() - self.at
            )));
        }
        let piece = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(piece)
    }

    fn u8(&mut self) -> Result<u8, NotAValue> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<usize, NotAValue> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    fn i64(&mut self) -> Result<i64, NotAValue> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }

    fn text(&mut self) -> Result<String, NotAValue> {
        let n = self.u32()?;
        let bytes = self.take(n)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| NotAValue("a text that is not UTF-8".to_string()))
    }

    // A count of items, which cannot be more than the bytes left, as each takes one at least.
    fn count(&mut self) -> Result<usize, NotAValue> {
        let n = self.u32()?;
        if n > self.bytes.len() - self.at {
            return Err(NotAValue(format!("{n} items, and {} bytes are left", self.bytes.len() - self.at)));
        }
        Ok(n)
    }

    fn value(&mut self, out: &mut String) -> Result<(), NotAValue> {
        let kind = self.u8()?;
        match kind {
            0 => out.push_str("none"),
            1 => out.push_str(if self.u8()? == 1 { "true" } else { "false" }),
            2 => {
                let n = self.i64()?;
                let _ = write!(out, "{n}");
            }
            3 => {
                let text = self.text()?;
                out.push_str(&quoted(&text));
            }
            4 => {
                out.push('#');
                for byte in self.take(16)? {
                    let _ = write!(out, "{byte:02x}");
                }
            }
            5 => {
                let amount = self.i64()?;
                let currency = self.text()?;
                let _ = write!(out, "money({amount}, {})", quoted(&currency));
            }
            6 => {
                let n = self.count()?;
                out.push('[');
                for i in 0..n {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.value(out)?;
                }
                out.push(']');
            }
            7 => self.fields(out)?,
            8 => {
                let name = self.text()?;
                let _ = write!(out, ".{name}");
            }
            9 => {
                out.push_str("some(");
                self.value(out)?;
                out.push(')');
            }
            10 | 15 => {
                let until = if kind == 15 { Some(self.i64()?) } else { None };
                out.push_str("personal(");
                self.value(out)?;
                out.push_str(", ");
                self.value(out)?;
                if let Some(day) = until {
                    let _ = write!(out, ", until {day}");
                }
                out.push(')');
            }
            11 => out.push_str("forgotten"),
            12 => {
                let name = self.text()?;
                let version = self.i64()?;
                let _ = write!(out, "{name}@{version}");
                self.fields(out)?;
            }
            13 => out.push_str("sealed"),
            14 | 16 => {
                let until = if kind == 16 { Some(self.i64()?) } else { None };
                out.push_str("locked(");
                self.value(out)?;
                let n = self.u32()?;
                self.take(n)?;
                let _ = write!(out, ", {n} bytes");
                if let Some(day) = until {
                    let _ = write!(out, ", until {day}");
                }
                out.push(')');
            }
            other => return Err(NotAValue(format!("no kind is the byte {other}"))),
        }
        Ok(())
    }

    fn fields(&mut self, out: &mut String) -> Result<(), NotAValue> {
        let n = self.count()?;
        out.push('{');
        for i in 0..n {
            if i > 0 {
                out.push_str(", ");
            }
            let name = self.text()?;
            let _ = write!(out, "{name}: ");
            self.value(out)?;
        }
        out.push('}');
        Ok(())
    }
}

// A text in double quotes, escaped as JSON escapes it.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Spec {
        values: Vec<Example>,
        refused: Vec<Refused>,
    }
    #[derive(Deserialize)]
    struct Example {
        text: String,
        hex: String,
    }
    #[derive(Deserialize)]
    struct Refused {
        why: String,
        hex: String,
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex")).collect()
    }

    fn spec() -> Spec {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../spec/values.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("the examples are there")).expect("they are JSON")
    }

    #[test]
    fn every_example_reads_as_its_text() {
        let spec = spec();
        assert!(spec.values.len() > 20);
        for example in &spec.values {
            assert_eq!(text_of(&bytes(&example.hex)).as_deref(), Ok(example.text.as_str()), "{}", example.hex);
        }
    }

    #[test]
    fn bytes_that_are_not_a_value_are_refused() {
        for example in spec().refused {
            assert!(text_of(&bytes(&example.hex)).is_err(), "{}", example.why);
        }
    }

    #[test]
    fn a_bool_not_written_as_one_is_false() {
        assert_eq!(text_of(&[1, 2]).as_deref(), Ok("false"));
    }
}
