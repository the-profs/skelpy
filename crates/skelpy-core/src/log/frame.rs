//! The frames of a log (docs/spec/log.md, "A frame"): a value, its length before it, and its sum after it, the CRC-32
//! of the log's salt, the length, and the value's bytes. What a log holds is told by its frames, whatever it is kept in.
//! The highest bit of the length of a frame of a log says the frame is the first of a write, each frame before which
//! was on the disk when it was written: what a write that a crash cut left is told by it from damage.

use crate::value::Value;
use crate::value::codec::decode;

/// The first bytes of the file of 0.3.
pub const MAGIC: [u8; 4] = *b"SKL3";
/// The first bytes of the file of a build before 0.3, which has no count of events.
pub const MAGIC_V2: [u8; 4] = *b"SKL2";

// The first byte of a record's bytes: every frame holds one.
const REC: u8 = 7;

// The bit of a frame's length that says the frame is the first of a write.
const FIRST: u32 = 1 << 31;

/// The CRC-32 of zlib and PNG of the salt, when there is one, and then the bytes, with the processor's instructions for
/// it where it has them.
#[must_use]
pub fn crc32(bytes: &[u8], salt: Option<&[u8]>) -> u32 {
    let mut sum = crc32fast::Hasher::new();
    sum.update(salt.unwrap_or_default());
    sum.update(bytes);
    sum.finalize()
}

/// The bytes of a frame of a value's bytes, summed with the salt.
///
/// # Panics
/// When the value's bytes are longer than 32 bits count, which a value never is.
#[must_use]
pub fn frame(payload: &[u8], salt: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&u32::try_from(payload.len()).expect("a value within 4 GiB").to_le_bytes());
    out.extend_from_slice(payload);
    let sum = crc32(&out, salt);
    out.extend_from_slice(&sum.to_le_bytes());
    out
}

/// Which frame is written, which says what its length is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framed {
    /// A value kept beside a log, as its root and a checkpoint are: the length is the whole `u32`.
    Beside,
    /// A frame of a log that is not the first of a write: the length is 31 bits.
    Log,
    /// The first frame of a write to a log, which the highest bit of its length says.
    First,
}

/// A frame of a value, summed with the salt, written after what a buffer holds, its bytes made once and in place.
///
/// # Errors
/// When the value has no bytes, or more than its length counts; the buffer is then as it was.
pub fn frame_into(
    value: &Value,
    salt: Option<&[u8]>,
    framed: Framed,
    out: &mut Vec<u8>,
) -> Result<(), crate::value::codec::TooLong> {
    frame_with(salt, framed, out, |out| crate::value::codec::encode_into(value, out))
}

/// A frame of the bytes of a value that `value` writes after what it is given, as `frame_into` makes one of a value.
///
/// # Errors
/// When `value` says there are no bytes, or there are more than a frame's length counts; the buffer is then as it was.
pub fn frame_with(
    salt: Option<&[u8]>,
    framed: Framed,
    out: &mut Vec<u8>,
    value: impl FnOnce(&mut Vec<u8>) -> Result<(), crate::value::codec::TooLong>,
) -> Result<(), crate::value::codec::TooLong> {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    let written = value(out).and_then(|()| {
        u32::try_from(out.len() - start - 4)
            .ok()
            .filter(|length| framed == Framed::Beside || length & FIRST == 0)
            .ok_or(crate::value::codec::TooLong)
    });
    let length = match written {
        Ok(length) => length,
        Err(err) => {
            out.truncate(start);
            return Err(err);
        }
    };
    let said = if framed == Framed::First { length | FIRST } else { length };
    out[start..start + 4].copy_from_slice(&said.to_le_bytes());
    let sum = crc32(&out[start..], salt);
    out.extend_from_slice(&sum.to_le_bytes());
    Ok(())
}

/// Whether the frame at a place of a log's bytes says it is the first of a write.
#[must_use]
pub fn begins_write(bytes: &[u8], at: usize) -> bool {
    bytes.len().saturating_sub(at) >= 4 && u32_at(bytes, at) & FIRST != 0
}

/// How many bytes the value of the frame at a place of a log's bytes takes, as its length says it; none where there
/// are too few bytes for a length.
#[must_use]
pub fn frame_length(bytes: &[u8], at: usize) -> Option<usize> {
    (bytes.len().saturating_sub(at) >= 4).then(|| log_length(bytes, at))
}

// The length the frame of a log says at a place, without the bit that says it is the first of a write.
fn log_length(bytes: &[u8], at: usize) -> usize {
    (u32_at(bytes, at) & !FIRST) as usize
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Whether a value is one a log holds: a record that is its root, a person who came, a person's key, or an event.
#[must_use]
pub fn log_value(value: &Value) -> bool {
    if !matches!(value, Value::Rec(_)) {
        return false;
    }
    if let Some(Value::Text(kind)) = value.field("k")
        && matches!(&**kind, "skelpy-log" | "account" | "key")
    {
        return true;
    }
    matches!(value.field("seq"), Some(Value::Int(_))) && matches!(value.field("name"), Some(Value::Text(_)))
}

/// What is at a place of a log's bytes.
#[derive(Debug, PartialEq)]
pub enum Found {
    /// A frame, its value, and where the next begins.
    Frame(Value, usize),
    /// Something that is not a frame.
    Not,
    /// Too few bytes for the frame its length says: the end, cut.
    Short,
}

/// What is at a place of a log's bytes, summed with the salt: a frame of the log, which holds a record the log holds.
#[must_use]
pub fn read_frame(bytes: &[u8], at: usize, salt: Option<&[u8]>) -> Found {
    // Every frame holds a record, so a place whose first byte is not one is not a frame, and its sum is not worked out:
    // looking for the next frame after damage tries every byte, and must not sum the rest of the bytes at each.
    if bytes.len().saturating_sub(at) < 8 || bytes.len() - at - 8 < log_length(bytes, at) {
        return Found::Short;
    }
    let length = log_length(bytes, at);
    if length == 0 || bytes[at + 4] != REC {
        return Found::Not;
    }
    match value_frame(bytes, at, length, salt) {
        Found::Frame(value, next) if log_value(&value) => Found::Frame(value, next),
        Found::Frame(..) => Found::Not,
        other => other,
    }
}

/// What is at a place of a log's bytes, as `read_frame` says it, without making its value: for a frame, the number of
/// the event it holds, if it holds one, and where the next begins. Its sum is checked, and its bytes walked as a value
/// is, so damage is found as `read_frame` finds it; what is passed over this way costs its sum and a walk, and no value.
#[must_use]
pub fn skim_frame(bytes: &[u8], at: usize, salt: Option<&[u8]>) -> Skimmed {
    if bytes.len().saturating_sub(at) < 8 || bytes.len() - at - 8 < log_length(bytes, at) {
        return Skimmed::Short;
    }
    let length = log_length(bytes, at);
    if length == 0 || bytes[at + 4] != REC {
        return Skimmed::Not;
    }
    let end = at + 4 + length;
    if crc32(&bytes[at..end], salt) != u32_at(bytes, end) {
        return Skimmed::Not;
    }
    match crate::value::codec::int_field(&bytes[at + 4..end], "seq") {
        Ok(seq) => Skimmed::Frame(seq.and_then(|seq| u64::try_from(seq).ok()), end + 4),
        Err(_) => Skimmed::Not,
    }
}

/// What is at a place of a log's bytes, skimmed.
#[derive(Debug, PartialEq, Eq)]
pub enum Skimmed {
    /// A frame: the event it holds, if it holds one, and where the next begins.
    Frame(Option<u64>, usize),
    /// Something that is not a frame.
    Not,
    /// Too few bytes for the frame its length says: the end, cut.
    Short,
}

/// A frame of any value at a place of bytes, summed with the salt, as a checkpoint and the files beside a log keep one.
#[must_use]
pub fn read_value_frame(bytes: &[u8], at: usize, salt: Option<&[u8]>) -> Found {
    if bytes.len().saturating_sub(at) < 8 {
        return Found::Short;
    }
    let length = u32_at(bytes, at) as usize;
    if bytes.len() - at - 8 < length {
        return Found::Short;
    }
    value_frame(bytes, at, length, salt)
}

// The frame at a place whose value takes this many bytes, all of which are there.
fn value_frame(bytes: &[u8], at: usize, length: usize, salt: Option<&[u8]>) -> Found {
    let end = at + 4 + length;
    if crc32(&bytes[at..end], salt) != u32_at(bytes, end) {
        return Found::Not;
    }
    match decode(&bytes[at + 4..end]) {
        Ok(value) => Found::Frame(value, end + 4),
        Err(_) => Found::Not,
    }
}

/// The salt a root says, as its bytes; none when it says none, in a log of format 2.
#[must_use]
pub fn salt_of(root: &Value) -> Option<Vec<u8>> {
    let Some(Value::Text(salt)) = root.field("salt") else { return None };
    if salt.is_empty() || salt.len() % 2 != 0 {
        return None;
    }
    (0..salt.len()).step_by(2).map(|at| u8::from_str_radix(salt.get(at..at + 2)?, 16).ok()).collect()
}

/// What a frame is: `skelpy-log` for the root, `account` for a person who came, `key` for a person's key, and nothing
/// for an event.
#[must_use]
pub fn frame_kind(value: &Value) -> &str {
    match value.field("k") {
        Some(Value::Text(kind)) => kind,
        _ => "",
    }
}

/// The frames of a log's bytes, read from the start.
#[derive(Debug, PartialEq)]
pub struct Scanned {
    /// The values of the frames, the root first.
    pub values: Vec<Value>,
    /// Where the frames that read end.
    pub end: usize,
    /// How many events were lost: the frames after the end, cut by a crash, or, when more, how many the log says were
    /// committed and are not there.
    pub lost: usize,
}

/// Why a log's bytes do not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage(pub String);

// How many frames the bytes after the end look to hold, each by its length, however far it can be followed.
fn count_tail(bytes: &[u8], from: usize) -> usize {
    let mut records = 0;
    let mut at = from;
    while at < bytes.len() {
        records += 1;
        if bytes.len() - at < 8 {
            break;
        }
        let length = u32_at(bytes, at) as usize;
        let next = at.saturating_add(8).saturating_add(length);
        if length > bytes.len() || next > bytes.len() || next <= at {
            break;
        }
        at = next;
    }
    records
}

fn lost_events(bytes: &[u8], values: &[Value], end: usize, committed: Option<usize>) -> usize {
    let loaded = values.iter().filter(|value| !matches!(frame_kind(value), "skelpy-log" | "account")).count();
    let tail = if end < bytes.len() { count_tail(bytes, end) } else { 0 };
    let missing = committed.map_or(0, |committed| committed.saturating_sub(loaded));
    missing.max(tail)
}

fn later_frame(bytes: &[u8], from: usize, salt: Option<&[u8]>) -> bool {
    (from..bytes.len().saturating_sub(7)).any(|at| matches!(read_frame(bytes, at, salt), Found::Frame(..)))
}

/// The frames of the file of 0.3, or of a build before it, read from the start: a frame cut short at the end is a
/// write a crash cut, and is left out; anything else that does not read, with a frame after it, is damage.
///
/// # Errors
/// When the log is damaged: its root does not read, or a frame does not and one after it does.
pub fn scan_frames(bytes: &[u8]) -> Result<Scanned, Damage> {
    let counted = bytes.starts_with(&MAGIC);
    if counted && bytes.len() < 8 {
        return Ok(Scanned { values: Vec::new(), end: 0, lost: usize::from(!bytes.is_empty()) });
    }
    let committed = counted.then(|| u32_at(bytes, 4) as usize);
    let mut values: Vec<Value> = Vec::new();
    let mut at = if counted { 8 } else { 4 };
    let mut salt: Option<Vec<u8>> = None;
    while at < bytes.len() {
        let summed = if values.is_empty() { None } else { salt.as_deref() };
        match read_frame(bytes, at, summed) {
            Found::Frame(value, next) => {
                if values.is_empty() {
                    salt = salt_of(&value);
                }
                values.push(value);
                at = next;
            }
            found => {
                // The first frame says the salt of all the others, so a whole first frame that does not sum is damage
                // at the start, and none of the others can be read. One that is cut short is the first write, cut.
                if values.is_empty() && found == Found::Not {
                    return Err(Damage(format!("the start of the log is unreadable, at byte {at}")));
                }
                if later_frame(bytes, at + 1, salt.as_deref()) {
                    return Err(Damage(format!("unreadable log record at byte {at}")));
                }
                let lost = lost_events(bytes, &values, at, committed);
                return Ok(Scanned { values, end: at, lost });
            }
        }
    }
    let lost = lost_events(bytes, &values, at, committed);
    Ok(Scanned { values, end: at, lost })
}

/// The values of a log of a build before 0.1.0, one after another, with neither length nor sum, the root first; a
/// value that does not read ends them.
#[must_use]
pub fn legacy_frames(bytes: &[u8]) -> Scanned {
    let (values, end) = crate::value::codec::decode_all(bytes);
    Scanned { values, end, lost: usize::from(end < bytes.len()) }
}

/// Whether bytes are a log of frames, of 0.3 or the build before it.
#[must_use]
pub fn framed(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC) || bytes.starts_with(&MAGIC_V2)
}

#[cfg(test)]
mod tests {
    use super::{
        Found, Framed, Skimmed, begins_write, crc32, frame, frame_into, frame_length, read_frame, read_value_frame,
        skim_frame,
    };
    use crate::value::codec::encode;
    use crate::value::{Rec, Value};

    #[test]
    fn the_sum_is_the_crc_of_zlib() {
        assert_eq!(crc32(b"123456789", None), 0xCBF4_3926);
        assert_eq!(crc32(b"6789", Some(b"12345")), 0xCBF4_3926);
        // A frame written in place is the frame of the value's bytes.
        let value = Value::Rec(Rec::sorted(vec![("seq".into(), Value::Int(4))]));
        let mut out = b"before".to_vec();
        frame_into(&value, Some(b"salt"), Framed::Log, &mut out).expect("a frame");
        assert_eq!(out, [&b"before"[..], &frame(&encode(&value).expect("bytes"), Some(b"salt"))].concat());
        // One kept beside a log is the same bytes, and is read with a length of all its bits.
        let mut beside = Vec::new();
        frame_into(&value, Some(b"salt"), Framed::Beside, &mut beside).expect("a frame");
        assert_eq!(beside, out[6..]);
        assert_eq!(read_value_frame(&beside, 0, Some(b"salt")), Found::Frame(value, beside.len()));
    }

    #[test]
    fn a_frame_reads_back_only_with_its_salt() {
        let event = Value::Rec(Rec::sorted(vec![("name".into(), Value::text("bump")), ("seq".into(), Value::Int(1))]));
        let bytes = frame(&encode(&event).expect("a value"), Some(b"salt"));
        assert_eq!(read_frame(&bytes, 0, Some(b"salt")), Found::Frame(event, bytes.len()));
        assert_eq!(read_frame(&bytes, 0, None), Found::Not);
        assert_eq!(read_frame(&bytes[..bytes.len() - 1], 0, Some(b"salt")), Found::Short);
    }

    // The first frame of a write says so in its length, which its sum covers: it reads as the frame of the same value
    // that is not the first, and with the bit put on or taken away it is no frame.
    #[test]
    fn the_first_frame_of_a_write_says_so_and_reads_as_any_other() {
        let event = Value::Rec(Rec::sorted(vec![("name".into(), Value::text("bump")), ("seq".into(), Value::Int(1))]));
        let salt = Some(&b"salt"[..]);
        let (mut first, mut other) = (Vec::new(), Vec::new());
        frame_into(&event, salt, Framed::First, &mut first).expect("a frame");
        frame_into(&event, salt, Framed::Log, &mut other).expect("a frame");
        assert!(begins_write(&first, 0) && !begins_write(&other, 0) && !begins_write(&first[..3], 0));
        assert_eq!((first.len(), frame_length(&first, 0)), (other.len(), frame_length(&other, 0)));
        assert_eq!(frame_length(&first, 0), Some(first.len() - 8));
        for bytes in [&first, &other] {
            assert_eq!(read_frame(bytes, 0, salt), Found::Frame(event.clone(), bytes.len()));
            assert_eq!(skim_frame(bytes, 0, salt), Skimmed::Frame(Some(1), bytes.len()));
        }
        first[3] &= 0x7f;
        other[3] |= 0x80;
        for bytes in [&first, &other] {
            assert_eq!(read_frame(bytes, 0, salt), Found::Not);
            assert_eq!(skim_frame(bytes, 0, salt), Skimmed::Not);
        }
    }
}
