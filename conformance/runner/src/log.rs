//! A log in the form of the store, read as its specification says it, `docs/spec/log.md#the-store`, and by nothing of
//! the build's: what a step `log` of a case compares. Each frame is checked as it is read, its sum, its place, and the
//! order of its fields, and a person's value is opened with their key, so a log that reads here is one that every
//! build reads.

use crate::value::{self, Value};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::digest::{SHA256, digest};
use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

// The format of the log a store holds, of one that holds an archive too, and of one that holds, with an archive or
// without, values of the newer kinds: the numbers besides `int`, a time, a day, bytes, a tuple, a map, and the rest.
const FORMAT: i64 = 4;
const ARCHIVED: i64 = 5;
const NEWER: i64 = 6;

/// The text of a store: a line for its root, its archive when it has one, each frame after it in order, each
/// checkpoint, and each key, as a case says them; or what in it does not read.
pub fn read(folder: &Path) -> Result<String, String> {
    let (keys, keys_of) = keys(&folder.join("keys"))?;
    let mut out = String::new();
    let bytes = std::fs::read(folder.join("root")).map_err(|err| format!("root: {err}"))?;
    let (root, length) = frame(framed(&bytes, *b"SKR1", "root")?, None).map_err(|why| format!("root: {why}"))?;
    if 4 + length != bytes.len() {
        return Err("root: bytes after its frame".to_string());
    }
    if text_field(&root, "k") != Some("skelpy-log") {
        return Err("root: its k is not skelpy-log".to_string());
    }
    sorted(&root, "root")?;
    // A store with an archive is of format 5 and its root holds the archive's anchor; one without is of format 4; and
    // the root of one of format 6 holds the anchor, or `none`.
    let format = int_field(&root, "format");
    match (format, root.field("archive").is_some()) {
        (Some(FORMAT), false) | (Some(ARCHIVED | NEWER), true) => {}
        (Some(FORMAT), true) => {
            return Err(format!("root: an archive in a log of format {FORMAT}, which is of format {ARCHIVED}"));
        }
        (Some(format @ (ARCHIVED | NEWER)), false) => {
            return Err(format!("root: a log of format {format} without its archive"));
        }
        _ => {
            return Err(format!(
                "root: a log of format {}, and a store is of format {FORMAT}, {ARCHIVED} with an archive, or {NEWER} with values of newer kinds",
                root.field("format").map_or_else(|| "none".to_string(), Value::text)
            ));
        }
    }
    let anchor = anchor(&root)?;
    // Each device by the hash of its token, never the token.
    if let Some(Value::Rec(_, accounts)) = root.field("accounts") {
        for (hash, id) in accounts {
            if hash.len() != 64 || !hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
                return Err(format!("root: a device by {hash}, which is not the hash of a token"));
            }
            if !matches!(id, Value::Id(_)) {
                return Err(format!("root: the device {hash} is of {}, which is not an Id", id.text()));
            }
        }
    }
    forgot(&root, "root")?;
    let salt = salt(&root)?;
    let mut reader =
        Events { keys: &keys, seq: 0, time: i64::MIN, frames: 0, gap: false, removed: false, newer: false };
    let _ = writeln!(out, "root {}", root.text());
    let archived = if anchor.is_some() || folder.join("archive").is_dir() {
        archive(&folder.join("archive"), anchor, &salt, &mut reader, &mut out)?
    } else {
        Vec::new()
    };
    segments(&folder.join("segments"), &salt, &mut reader, &mut out)?;
    if reader.newer && format != Some(NEWER) {
        return Err(format!("root: values of kinds that only a log of format {NEWER} holds"));
    }
    // The root says where the log stood when it was last written whole, and its frames are all still after it.
    let whole = int_field(&root, "seq").ok_or("root: it has no seq")?;
    if whole > reader.seq {
        return Err(format!("root: written whole at event {whole}, and the log has {}", reader.seq));
    }
    let kept = names(&folder.join("checkpoints"))?;
    if kept.len() > 2 {
        return Err(format!("checkpoints: {} of them, and two are kept", kept.len()));
    }
    checkpoints(&folder.join("checkpoints"), &kept, "", reader.frames, reader.seq, &mut out)?;
    checkpoints(&folder.join("archive"), &archived, "archived ", reader.frames, reader.seq, &mut out)?;
    keys_named(&root, &keys_of, folder.join("keys").exists(), &mut out)?;
    for (subject, _) in sorted_keys(&keys) {
        let _ = writeln!(out, "key {subject}");
    }
    Ok(out)
}

// The bytes after a file's magic.
fn framed<'a>(bytes: &'a [u8], magic: [u8; 4], what: &str) -> Result<&'a [u8], String> {
    bytes
        .strip_prefix(&magic)
        .ok_or_else(|| format!("{what}: it does not begin with {}", String::from_utf8_lossy(&magic)))
}

// One frame at the start of the bytes, summed with the salt when there is one: its value, a record, and its length.
fn frame(bytes: &[u8], salt: Option<&[u8; 16]>) -> Result<(Value, usize), Cut> {
    let Some(length) = bytes.get(..4) else { return Err(Cut::Short) };
    let length = u32::from_le_bytes([length[0], length[1], length[2], length[3]]) as usize;
    let (value, length) = sized_frame(bytes, length, salt)?;
    if !matches!(value, Value::Rec(None, _)) {
        return Err(Cut::Wrong("its value is not a record".to_string()));
    }
    Ok((value, length))
}

// The bit of the length of a frame of a segment that says the frame is the first of a write.
const FIRST: u32 = 1 << 31;

// One frame of a segment at the start of the bytes, and whether it says it is the first of a write: the highest bit
// of its length, which is no part of how long the value is. In a segment of a build before, whose writes do not say
// where they begin, the bit says nothing.
fn log_frame(bytes: &[u8], salt: &[u8; 16], marked: bool) -> Result<(Value, usize, bool), Cut> {
    let Some(length) = bytes.get(..4) else { return Err(Cut::Short) };
    let said = u32::from_le_bytes([length[0], length[1], length[2], length[3]]);
    let first = marked && said & FIRST != 0;
    let (value, length) = sized_frame(bytes, (said & !FIRST) as usize, Some(salt))?;
    if !matches!(value, Value::Rec(None, _)) {
        return Err(Cut::Wrong("its value is not a record".to_string()));
    }
    Ok((value, length, first))
}

// The frame at the start of the bytes whose value takes this many of them: its sum is of the salt, when there is one,
// and of the four bytes of the length as they are written and the value's.
fn sized_frame(bytes: &[u8], length: usize, salt: Option<&[u8; 16]>) -> Result<(Value, usize), Cut> {
    let Some(body) = bytes.get(4..4 + length) else { return Err(Cut::Short) };
    let Some(sum) = bytes.get(4 + length..8 + length) else { return Err(Cut::Short) };
    let mut crc = Crc::new();
    if let Some(salt) = salt {
        crc.add(salt);
    }
    crc.add(&bytes[..4 + length]);
    if crc.end() != u32::from_le_bytes([sum[0], sum[1], sum[2], sum[3]]) {
        return Err(Cut::Wrong("its sum is wrong".to_string()));
    }
    let value = value::decode(body).map_err(|why| Cut::Wrong(why.0))?;
    Ok((value, 8 + length))
}

// Why a frame does not read: it is cut short at the end of the bytes, or it is not one.
enum Cut {
    Short,
    Wrong(String),
}

impl std::fmt::Display for Cut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Cut::Short => f.write_str("it is cut short"),
            Cut::Wrong(why) => f.write_str(why),
        }
    }
}

// The salt of the root, its 32 hex digits as 16 bytes.
fn salt(root: &Value) -> Result<[u8; 16], String> {
    let text = text_field(root, "salt").ok_or("root: it has no salt")?;
    let mut salt = [0; 16];
    if text.len() != 32 {
        return Err(format!("root: a salt of {} digits", text.len()));
    }
    for (at, byte) in salt.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).map_err(|_| format!("root: the salt {text}"))?;
    }
    Ok(salt)
}

// What is read of the frames after the root, as they come.
struct Events<'a> {
    keys: &'a HashMap<String, Key>,
    // The last event read, and its time.
    seq: i64,
    time: i64,
    // How many frames after the root were read, or, after a segment of the archive, where the chain says it ends.
    frames: u64,
    // Whether the next event may come after a gap, as it may after events removed; and whether the segment being read
    // is one they were removed from.
    gap: bool,
    removed: bool,
    // Whether an event holds a value of a kind that only a log of format 6 does.
    newer: bool,
}

impl Events<'_> {
    // The line of one frame after the root, and the event it holds, if it holds one.
    fn line(&mut self, value: &Value) -> Result<(String, Option<i64>), String> {
        let at = self.frames + 1;
        sorted(value, &format!("frame {at}"))?;
        self.frames = at;
        match text_field(value, "k") {
            Some("account") => Ok((format!("account {}", value.text()), None)),
            Some(other) => Err(format!("frame {at}: a frame whose k is {other}")),
            None => {
                let seq = int_field(value, "seq").ok_or_else(|| format!("frame {at}: an event without its seq"))?;
                let follows = if self.gap { seq > self.seq } else { seq == self.seq + 1 };
                if !follows {
                    return Err(format!("frame {at}: event {seq} after event {}", self.seq));
                }
                let time = int_field(value, "time").ok_or_else(|| format!("event {seq}: no time"))?;
                if time < self.time {
                    return Err(format!(
                        "event {seq}: committed at {time}, before the event before it, at {}",
                        self.time
                    ));
                }
                self.seq = seq;
                self.time = time;
                self.gap = self.removed;
                let opened = self.opened(value, seq).map_err(|why| format!("event {seq}: {why}"))?;
                self.newer |= opened.has_newer_kinds();
                Ok((format!("#{seq} {}", opened.text()), Some(seq)))
            }
        }
    }

    fn each_opened(&self, items: &[Value], at: i64) -> Result<Vec<Value>, String> {
        items.iter().map(|item| self.opened(item, at)).collect()
    }

    // A value of an event with each person's value in it opened with their key, or forgotten when the key is gone, or was
    // made after the event in place of the one that sealed it.
    fn opened(&self, value: &Value, at: i64) -> Result<Value, String> {
        Ok(match value {
            Value::List(items) => Value::List(self.each_opened(items, at)?),
            Value::Tuple(items) => Value::Tuple(self.each_opened(items, at)?),
            Value::Held(name, held) => Value::Held(name.clone(), self.each_opened(held, at)?),
            // A person's value is no key, so those of a map are as they are, and a set holds nothing to open.
            Value::Map(entries) => Value::Map(
                entries
                    .iter()
                    .map(|(key, value)| Ok((key.clone(), self.opened(value, at)?)))
                    .collect::<Result<_, String>>()?,
            ),
            Value::Rec(ty, fields) => Value::Rec(
                ty.clone(),
                fields
                    .iter()
                    .map(|(name, value)| Ok((name.clone(), self.opened(value, at)?)))
                    .collect::<Result<_, String>>()?,
            ),
            Value::Some(inner) => Value::Some(Box::new(self.opened(inner, at)?)),
            Value::Ok(inner) => Value::Ok(Box::new(self.opened(inner, at)?)),
            Value::Err(inner) => Value::Err(Box::new(self.opened(inner, at)?)),
            // A log of format 4 seals each person's value with their key, and keeps none as it is but one written
            // before its subject was known, which has no key.
            Value::Personal(owner, ..) if matches!(**owner, Value::Id(_)) => {
                return Err(format!("a value of {} as it is, not sealed", owner.text()));
            }
            Value::Personal(owner, inner, until) => {
                Value::Personal(owner.clone(), Box::new(self.opened(inner, at)?), *until)
            }
            Value::Locked(owner, sealed, until) => {
                // A value of several people is of each, in the order of their hex, and opens while each has a key.
                let people: Vec<&Value> = match &**owner {
                    Value::List(people) => people.iter().collect(),
                    one => vec![one],
                };
                let mut subjects = Vec::with_capacity(people.len());
                for person in people {
                    let Value::Id(id) = person else { return Err(format!("a locked value of {}", owner.text())) };
                    let mut subject = id.iter().fold(String::new(), |mut hex, byte| {
                        let _ = write!(hex, "{byte:02x}");
                        hex
                    });
                    if let Some(day) = until {
                        let _ = write!(subject, "@{day}");
                    }
                    subjects.push(subject);
                }
                if !subjects.is_sorted() {
                    return Err(format!("the people of a value out of their order: {}", owner.text()));
                }
                let keys: Option<Vec<&[u8; 32]>> = subjects
                    .iter()
                    .map(|subject| self.keys.get(subject).filter(|(_, from)| *from <= at).map(|(key, _)| key))
                    .collect();
                let subject = subjects.join("+");
                match keys {
                    None => Value::Forgotten,
                    Some(keys) => {
                        let bytes = open(&keys, &subject, sealed)
                            .ok_or_else(|| format!("the value of {subject} does not open"))?;
                        let inner =
                            value::decode(&bytes).map_err(|why| format!("the value of {subject}: {}", why.0))?;
                        Value::Personal(owner.clone(), Box::new(inner), *until)
                    }
                }
            }
            other => other.clone(),
        })
    }
}

// The bytes a person's value sealed: AES-256-GCM, with the SHA-256 of `skelpy personal value`, a byte 0, and the
// person's key, or, of several people's, of `skelpy people's value`, a byte 0, and each of their keys; the subject as
// additional data; and the nonce, the tag, and then the bytes.
fn open(keys: &[&[u8; 32]], subject: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    let mut material =
        if keys.len() == 1 { b"skelpy personal value\0".to_vec() } else { b"skelpy people's value\0".to_vec() };
    for key in keys {
        material.extend_from_slice(*key);
    }
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, digest(&SHA256, &material).as_ref()).ok()?);
    let (nonce, rest) = sealed.split_at_checked(12)?;
    let (tag, bytes) = rest.split_at_checked(16)?;
    let mut buffer = [bytes, tag].concat();
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let opened = key.open_in_place(nonce, Aad::from(subject.as_bytes()), &mut buffer).ok()?;
    Some(opened.to_vec())
}

// Each segment in the order of its first frame, each continuing the one before it, with its index when it is not the
// last; and of the last, what a crash cut at its end. The room of the next segment, made ahead of it, holds no frame
// and is passed over.
fn segments(folder: &Path, salt: &[u8; 16], events: &mut Events, out: &mut String) -> Result<(), String> {
    let mut segments = Vec::new();
    for name in names(folder)? {
        match Path::new(&name).extension().and_then(|extension| extension.to_str()) {
            _ if name == "ahead" || name == "ahead.tmp" => {}
            Some("seg") => segments.push(name),
            Some("idx") => {}
            Some("find") => finder(&folder.join(&name), &format!("segments/{name}"))?,
            _ => return Err(format!("segments: a file {name}")),
        }
    }
    let count = segments.len();
    for (at, name) in segments.iter().enumerate() {
        let last = at + 1 == count;
        let number = &name[..name.len() - ".seg".len()];
        let bytes = std::fs::read(folder.join(name)).map_err(|err| format!("{name}: {err}"))?;
        let held = segment(name, number, &bytes, salt, events, last, out)?;
        if !last {
            indexed(folder, number, number, &held)?;
        }
    }
    Ok(())
}

// The frames of one segment, which begins at the frame after the last read, each read and its line written; and the
// events it holds, each its `seq`, the place of its frame, and its `time`. Only the last segment may be cut at its end,
// and only the last, when its writes say where they begin, may be longer than its frames, by zeros: the room made for
// them ahead.
fn segment(
    name: &str,
    number: &str,
    bytes: &[u8],
    salt: &[u8; 16],
    events: &mut Events,
    last: bool,
    out: &mut String,
) -> Result<Vec<(u64, u64, i64)>, String> {
    let marked = bytes.starts_with(b"SKS2");
    let body = framed(bytes, if marked { *b"SKS2" } else { *b"SKS1" }, name)?;
    let first = u64_at(body, 0).ok_or_else(|| format!("{name}: no number"))?;
    if number.len() != 16 || number.parse::<u64>() != Ok(first) {
        return Err(format!("{name}: its first frame is {first}"));
    }
    if first != events.frames + 1 {
        return Err(format!("{name}: it begins at frame {first}, after frame {}", events.frames));
    }
    let mut place = 12;
    let mut held = Vec::new();
    while place < bytes.len() {
        let why = match log_frame(&bytes[place..], salt, marked) {
            Ok((value, length, _)) => {
                let (line, seq) = events.line(&value)?;
                out.push_str(&line);
                out.push('\n');
                if let Some(seq) = seq.and_then(|seq| u64::try_from(seq).ok()) {
                    held.push((seq, place as u64, events.time));
                }
                place += length;
                continue;
            }
            Err(why) => why,
        };
        // What was written ends where only zeros follow, the room made ahead of the frames: eight or more, or
        // nothing but zeros, however few. Fewer after other bytes are of what a crash left of a frame.
        let rest = &bytes[place..];
        let zeros = rest.iter().rev().take_while(|byte| **byte == 0).count();
        let written = if marked && (zeros >= 8 || zeros == rest.len()) { &rest[..rest.len() - zeros] } else { rest };
        if last && written.is_empty() {
            break;
        }
        // A write a crash cut, never answered, at the end of the last segment: no write reads after it.
        if !last || reads_after(rest, written.len(), salt, marked) {
            return Err(format!("{name}: frame {}: {why}", events.frames + 1));
        }
        let _ = writeln!(out, "cut {} bytes, {why}", written.len());
        break;
    }
    Ok(held)
}

// The index of a segment: for each event it holds, in order, its `seq` and the place of its frame, two `u64`s.
fn indexed(folder: &Path, number: &str, what: &str, held: &[(u64, u64, i64)]) -> Result<(), String> {
    let idx = std::fs::read(folder.join(format!("{number}.idx"))).map_err(|err| format!("{what}.idx: {err}"))?;
    let written: Vec<(u64, u64)> =
        idx.chunks(16).map(|pair| (u64_at(pair, 0).unwrap_or(u64::MAX), u64_at(pair, 8).unwrap_or(u64::MAX))).collect();
    let index: Vec<(u64, u64)> = held.iter().map(|&(seq, place, _)| (seq, place)).collect();
    if idx.len() % 16 != 0 || written != index {
        return Err(format!("{what}.idx: it is not the events of its segment and their places"));
    }
    Ok(())
}

// The anchor of the archive in the root, `{records, link}`: how many records the chain held, and the link of the last.
fn anchor(root: &Value) -> Result<Option<(u64, [u8; 32])>, String> {
    let Some(archive) = root.field("archive").filter(|archive| **archive != Value::None) else { return Ok(None) };
    sorted(archive, "root: its archive")?;
    let records = int_field(archive, "records")
        .and_then(|records| u64::try_from(records).ok())
        .ok_or_else(|| format!("root: an archive of {} records", archive.text()))?;
    let link = text_field(archive, "link")
        .and_then(unhex)
        .ok_or_else(|| format!("root: an archive whose link is not 64 small hex digits, {}", archive.text()))?;
    Ok(Some((records, link)))
}

// One record of the chain, of 144 bytes, as its table says it.
#[derive(Clone, Debug)]
struct Record {
    kind: u8,
    first: u64,
    frames: u64,
    seqs: (u64, u64),
    times: (i64, i64),
    events: u64,
    kept: u64,
    bytes: u64,
    hash: [u8; 32],
    link: [u8; 32],
}

// The records of `archive/chain`, after its magic, each checked against the link of the one before it.
fn chain(bytes: &[u8]) -> Result<Vec<Record>, String> {
    let body = framed(bytes, *b"SKA1", "archive/chain")?;
    if body.len() % 144 != 0 {
        return Err("archive/chain: a record cut short".to_string());
    }
    let mut records: Vec<Record> = Vec::new();
    for (at, bytes) in body.chunks_exact(144).enumerate() {
        let number = at + 1;
        if bytes[1..8].iter().any(|byte| *byte != 0) {
            return Err(format!("archive/chain: record {number} has other than zeros in its bytes 1 to 7"));
        }
        if !matches!(bytes[0], 1 | 2) {
            return Err(format!("archive/chain: record {number} is of kind {}", bytes[0]));
        }
        let before = records.last().map_or([0; 32], |record| record.link);
        let link = sha256(&[&before, &bytes[..112]].concat());
        if link != bytes[112..144] {
            return Err(format!("archive/chain: record {number} does not hold its link"));
        }
        let word = |at| u64_at(bytes, at).unwrap_or_default();
        let (mut hash, mut written) = ([0; 32], [0; 32]);
        hash.copy_from_slice(&bytes[80..112]);
        written.copy_from_slice(&bytes[112..144]);
        records.push(Record {
            kind: bytes[0],
            first: word(8),
            frames: word(16),
            seqs: (word(24), word(32)),
            times: (word(40).cast_signed(), word(48).cast_signed()),
            events: word(56),
            kept: word(64),
            bytes: word(72),
            hash,
            link: written,
        });
    }
    Ok(records)
}

// The records the root counts are there, and the last of them has the link the root holds; a record after them is one
// whose root a stop did not write. A root of no archive counts none.
fn anchored(records: &[Record], anchor: Option<(u64, [u8; 32])>) -> Result<(), String> {
    let (count, link) = anchor.unwrap_or((0, [0; 32]));
    let Some(at) = count.checked_sub(1) else {
        return if link == [0; 32] {
            Ok(())
        } else {
            Err(format!("root: an archive of no records, whose link is {}", hex(&link)))
        };
    };
    let record = usize::try_from(at)
        .ok()
        .and_then(|at| records.get(at))
        .ok_or_else(|| format!("root: an archive of {count} records, and its chain holds {}", records.len()))?;
    if record.link != link {
        return Err(format!(
            "root: an archive whose record {count} has the link {}, not {}",
            hex(&record.link),
            hex(&link)
        ));
    }
    Ok(())
}

// A segment of the archive, as its records say it: its kind 1 record, and its latest.
struct Archived {
    then: Record,
    now: Record,
    removed: bool,
}

// The segments of the chain in order, the first at frame 1 and each at the `first + frames` of the one before; a
// record of kind 2 is of a segment already archived, and holds as many events and frames as it did, and no more now.
fn archived(records: &[Record]) -> Result<Vec<Archived>, String> {
    let mut segments: Vec<Archived> = Vec::new();
    let mut next = 1;
    for (at, record) in records.iter().enumerate() {
        let number = at + 1;
        if record.kind == 1 {
            if record.first != next {
                return Err(format!(
                    "archive/chain: record {number} archives frame {}, and frame {next} is next",
                    record.first
                ));
            }
            if record.frames == 0 {
                return Err(format!("archive/chain: record {number} archives a segment of no frames"));
            }
            if record.kept != record.events {
                return Err(format!(
                    "archive/chain: record {number} archives {} events and keeps {}",
                    record.events, record.kept
                ));
            }
            next = record
                .first
                .checked_add(record.frames)
                .ok_or_else(|| format!("archive/chain: record {number} has too many frames"))?;
            segments.push(Archived { then: record.clone(), now: record.clone(), removed: false });
        } else {
            let segment = segments.iter_mut().find(|segment| segment.then.first == record.first).ok_or_else(|| {
                format!(
                    "archive/chain: record {number} removes events from frame {}, which is not archived",
                    record.first
                )
            })?;
            if record.events != segment.then.events || record.frames != segment.then.frames {
                return Err(format!(
                    "archive/chain: record {number} is not of the segment archived at frame {}",
                    record.first
                ));
            }
            if record.kept > record.events {
                return Err(format!(
                    "archive/chain: record {number} keeps {} of {} events",
                    record.kept, record.events
                ));
            }
            segment.now = record.clone();
            segment.removed = true;
        }
    }
    Ok(segments)
}

// The archive: its chain, checked against the root; a line for it and one for each record; then the frames of its
// segments in order, each file what its latest record says; and the names of its checkpoints.
fn archive(
    folder: &Path,
    anchor: Option<(u64, [u8; 32])>,
    salt: &[u8; 16],
    events: &mut Events,
    out: &mut String,
) -> Result<Vec<String>, String> {
    let records = match std::fs::read(folder.join("chain")) {
        Ok(bytes) => chain(&bytes)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(format!("archive/chain: {err}")),
    };
    anchored(&records, anchor)?;
    let segments = archived(&records)?;
    let (mut files, mut indexes, mut checkpoints) = (Vec::new(), Vec::new(), Vec::new());
    for name in names(folder)? {
        let (number, extension) = name.split_once('.').unwrap_or((&name, ""));
        let numbered = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        // A checkpoint is named by its frame, or by its frame and its time.
        let timed = extension
            .strip_suffix(".ckp")
            .is_some_and(|time| !time.is_empty() && time.bytes().all(|byte| byte.is_ascii_digit()));
        match extension {
            _ if name == "chain" => {}
            _ if name == "kept" => kept(&folder.join("kept"))?,
            // What a stop left half written, which the log finishes when it next opens to be written.
            _ if name == "pending" => {}
            "find" if numbered => finder(&folder.join(&name), &format!("archive/{name}"))?,
            "seg" if numbered => files.push(name),
            "idx" if numbered => indexes.push(number.to_string()),
            "ckp" if numbered => checkpoints.push(name),
            _ if numbered && timed => checkpoints.push(name),
            _ => return Err(format!("archive: a file {name}")),
        }
    }
    let link = records.last().map_or([0; 32], |record| record.link);
    let _ = writeln!(out, "archive {} records, {} segments, sealed {}", records.len(), segments.len(), hex(&link));
    for (at, record) in records.iter().enumerate() {
        let _ = writeln!(
            out,
            "archive record {}: kind {}, frames {}..{}, events {} of {}, {} bytes",
            at + 1,
            record.kind,
            record.first,
            record.first + record.frames - 1,
            record.kept,
            record.events,
            record.bytes
        );
    }
    for Archived { then: archived, now, removed } in &segments {
        let number = format!("{:016}", archived.first);
        let name = format!("archive/{number}.seg");
        let at = files.iter().position(|file| *file == format!("{number}.seg"));
        let indexed_too = indexes.iter().position(|index| *index == number);
        events.frames = archived.first - 1;
        events.removed = *removed && now.kept < now.events;
        events.gap |= events.removed;
        let held = if now.bytes == 0 {
            if at.is_some() || indexed_too.is_some() {
                return Err(format!("{name}: there, and its record says its files are deleted"));
            }
            if now.hash != sha256(&[]) {
                return Err(format!("{name}: deleted, and its record holds a hash of bytes"));
            }
            Vec::new()
        } else {
            let at =
                at.ok_or_else(|| format!("{name}: not there, and its record says it holds {} bytes", now.bytes))?;
            files.remove(at);
            let bytes = std::fs::read(folder.join(format!("{number}.seg"))).map_err(|err| format!("{name}: {err}"))?;
            if bytes.len() as u64 != now.bytes {
                return Err(format!("{name}: {} bytes, and its record says {}", bytes.len(), now.bytes));
            }
            if sha256(&bytes) != now.hash {
                return Err(format!("{name}: its hash is not the one its record holds"));
            }
            let held = segment(&name, &number, &bytes, salt, events, false, out)?;
            let index = indexed_too.ok_or_else(|| format!("archive/{number}.idx: not there"))?;
            indexes.remove(index);
            indexed(folder, &number, &format!("archive/{number}"), &held)?;
            held
        };
        events.removed = false;
        // Removing events breaks the count of frames inside a segment, and the chain says where the next begins.
        let end = archived.first + archived.frames - 1;
        if !removed && events.frames != end {
            return Err(format!("{name}: it ends at frame {}, and its record says {end}", events.frames));
        }
        events.frames = end;
        if held.len() as u64 != now.kept {
            return Err(format!("{name}: {} events, and its record says {}", held.len(), now.kept));
        }
        let seqs = (held.first().map_or(0, |event| event.0), held.last().map_or(0, |event| event.0));
        let times = held.first().zip(held.last()).map(|(first, last)| (first.2, last.2));
        if !removed && (seqs != archived.seqs || times.is_some_and(|times| times != archived.times)) {
            return Err(format!("{name}: its events are not the ones its record says"));
        }
    }
    if let Some(file) = files.first() {
        return Err(format!("archive/{file}: a segment with no record"));
    }
    if let Some(index) = indexes.first() {
        return Err(format!("archive/{index}.idx: an index with no segment"));
    }
    Ok(checkpoints)
}

// `archive/kept`, what the events a retention kept in each segment depend on: `SKK1`, then frames summed with no salt,
// each `{first, hash, subjects, until}`; one cut short at the end is a write a stop cut. Nothing of the log is read from
// it, and it says nothing of the log's text.
fn kept(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|err| format!("archive/kept: {err}"))?;
    let mut body = framed(&bytes, *b"SKK1", "archive/kept")?;
    while !body.is_empty() {
        let (note, length) = match frame(body, None) {
            Ok(found) => found,
            Err(Cut::Short) => break,
            Err(Cut::Wrong(why)) => return Err(format!("archive/kept: {why}")),
        };
        sorted(&note, "archive/kept")?;
        let subjects = matches!(note.field("subjects"), Some(Value::List(subjects)) if subjects.iter().all(|subject| matches!(subject, Value::Text(subject) if is_subject(subject))));
        if int_field(&note, "first").is_none() || text_field(&note, "hash").and_then(unhex).is_none() || !subjects {
            return Err(format!("archive/kept: {} is not a note of a segment", note.text()));
        }
        body = &body[length..];
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    hash.copy_from_slice(digest(&SHA256, bytes).as_ref());
    hash
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

// 64 small hex digits, as 32 bytes.
fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut bytes = [0; 32];
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

// Whether a write reads that begins after the first byte and where what was written ends: then what does not read
// before it is damage, not a cut. Where the writes say where they begin, a write is a frame that says it is the first
// of one: the frames of the write that was cut may read after the one that does not, a disk writing the parts of a
// write in any order. In a segment of a build before, it is any frame. A frame may end in zeros, which are counted
// with those after it: it is read from all the bytes there are.
fn reads_after(bytes: &[u8], written: usize, salt: &[u8; 16], marked: bool) -> bool {
    (1..written.saturating_sub(7))
        .any(|at| log_frame(&bytes[at..], salt, marked).is_ok_and(|(.., first)| first || !marked))
}

// The checkpoints of a folder, each of a frame and an event the log has, its value a checkpoint of that event; each
// line after the word that tells those of the archive from the others.
fn checkpoints(
    folder: &Path,
    names: &[String],
    word: &str,
    frames: u64,
    seq: i64,
    out: &mut String,
) -> Result<(), String> {
    for name in names {
        let name = name.as_str();
        let bytes = std::fs::read(folder.join(name)).map_err(|err| format!("{name}: {err}"))?;
        let body = framed(&bytes, *b"SKC1", name)?;
        let (Some(last), Some(event)) = (u64_at(body, 0), u64_at(body, 8)) else {
            return Err(format!("{name}: no frame and event"));
        };
        let stem = name.strip_suffix(".ckp").unwrap_or(name);
        let (number, time) = stem.split_once('.').map_or((stem, None), |(number, time)| (number, Some(time)));
        if number.parse::<u64>().ok() != Some(last) {
            return Err(format!("{name}: a checkpoint of frame {last}"));
        }
        let (value, length) = frame(&body[16..], None).map_err(|why| format!("{name}: {why}"))?;
        if 16 + length != body.len() {
            return Err(format!("{name}: bytes after its frame"));
        }
        let event_seq = i64::try_from(event).map_err(|_| format!("{name}: a checkpoint of event {event}"))?;
        if text_field(&value, "k") != Some("checkpoint") || int_field(&value, "seq") != Some(event_seq) {
            return Err(format!("{name}: it is not a checkpoint of event {event}"));
        }
        if let Some(time) = time
            && time.parse::<i64>().ok() != int_field(&value, "time")
        {
            return Err(format!("{name}: named by a time that is not the checkpoint's"));
        }
        if last > frames || event_seq > seq {
            return Err(format!("{name}: a checkpoint of frame {last}, event {event}, which the log does not have"));
        }
        forgot(&value, name)?;
        let _ = writeln!(out, "{word}checkpoint of frame {last}, event {event}");
    }
    Ok(())
}

// A key, and the first event it seals a value of.
type Key = ([u8; 32], i64);

// The line of the logs whose keys the file says it holds, each by its salt. The root of a log that sealed a value says
// so, and then the file beside it, when there is one, as there is not in a copy, names the log.
fn keys_named(root: &Value, of: &[(String, i64)], there: bool, out: &mut String) -> Result<(), String> {
    let own = text_field(root, "salt").unwrap_or_default();
    let sealed = matches!(root.field("sealed"), Some(Value::Bool(true)));
    let named = of.iter().any(|(salt, _)| *salt == own);
    if there && sealed != named {
        return Err(format!("keys: the root says sealed {sealed}, and the file is that of the log's keys: {named}"));
    }
    for (salt, from) in of {
        let whose = if *salt == own { "the log" } else { "another log" };
        let _ = writeln!(out, "keys of {whose}, from event {from}");
    }
    Ok(())
}

// The keys of the store by their subject, and the logs whose keys they are: slots of 128 bytes, each a key, `log ` and
// the salt of a log with no key, or zeros; one cut short at the end holds none.
#[allow(clippy::type_complexity)]
fn keys(path: &Path) -> Result<(HashMap<String, Key>, Vec<(String, i64)>), String> {
    let bytes = std::fs::read(path).unwrap_or_default();
    let mut keys = HashMap::new();
    let mut of = Vec::new();
    for (at, slot) in bytes.chunks_exact(128).enumerate() {
        if slot.iter().all(|byte| *byte == 0) {
            continue;
        }
        let mut crc = Crc::new();
        crc.add(&slot[..124]);
        if slot[0] != 1 || crc.end().to_le_bytes() != slot[124..] || slot[120..124].iter().any(|byte| *byte != 0) {
            return Err(format!("keys: slot {at} is not a key"));
        }
        let end = slot[1..80].iter().position(|byte| *byte == 0).map_or(80, |end| end + 1);
        if slot[end..80].iter().any(|byte| *byte != 0) {
            return Err(format!("keys: slot {at} has bytes after its subject"));
        }
        let subject = std::str::from_utf8(&slot[1..end]).map_err(|_| format!("keys: slot {at}"))?.to_string();
        let mut key = [0; 32];
        key.copy_from_slice(&slot[80..112]);
        let from = i64::from_le_bytes(slot[112..120].try_into().expect("eight bytes"));
        if let Some(salt) = subject.strip_prefix("log ").filter(|salt| is_subject(salt) && !salt.contains('@')) {
            if key != [0; 32] {
                return Err(format!("keys: slot {at} names a log, and holds a key"));
            }
            of.push((salt.to_string(), from));
            continue;
        }
        if !is_subject(&subject) {
            return Err(format!("keys: slot {at} holds the subject {subject}"));
        }
        if keys.insert(subject.clone(), (key, from)).is_some() {
            return Err(format!("keys: {subject} twice"));
        }
    }
    of.sort();
    Ok((keys, of))
}

// 32 small hex digits, then, for a value kept for a time, `@` and the end of its day.
fn is_subject(subject: &str) -> bool {
    let (id, day) = subject.split_once('@').map_or((subject, None), |(id, day)| (id, Some(day)));
    id.len() == 32
        && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && day.is_none_or(|day| !day.is_empty() && day.bytes().all(|byte| byte.is_ascii_digit()))
}

fn sorted_keys(keys: &HashMap<String, Key>) -> Vec<(&String, &Key)> {
    let mut sorted: Vec<_> = keys.iter().collect();
    sorted.sort();
    sorted
}

// The names of the files of a folder, in order; none when it is not there.
// A finder (docs/spec/log.md, "A finder"): its magic, the segment it is of, and a length that is what its count says.
fn finder(path: &Path, name: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|err| format!("{name}: {err}"))?;
    let number: u64 = name.rsplit('/').next().and_then(|file| file.split('.').next()?.parse().ok()).unwrap_or(0);
    let word = |at: usize| bytes.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes")));
    if !bytes.starts_with(b"SKN1") {
        return Err(format!("{name}: not a finder"));
    }
    let (Some(first), Some(count)) = (word(4), word(12)) else { return Err(format!("{name}: cut short")) };
    if first != number {
        return Err(format!("{name}: of the segment at frame {first}"));
    }
    let stretches = count.div_ceil(256);
    let length = usize::try_from(20 + stretches * 8 + count * 16).unwrap_or(usize::MAX);
    if bytes.len() != length {
        return Err(format!("{name}: {} bytes, and {count} entries are {length}", bytes.len()));
    }
    Ok(())
}

fn names(folder: &Path) -> Result<Vec<String>, String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Ok(Vec::new()) };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| format!("{}: {err}", folder.display()))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

// A record the log makes has its fields in the order of their names, compared by their characters, each once.
fn sorted(value: &Value, what: &str) -> Result<(), String> {
    let Value::Rec(None, fields) = value else { return Err(format!("{what}: not a record")) };
    if let Some(pair) = fields.windows(2).find(|pair| pair[0].0 >= pair[1].0) {
        return Err(format!("{what}: its field {} before {}", pair[0].0, pair[1].0));
    }
    Ok(())
}

// Whom a root or a checkpoint says the log forgot, `forgotten` those not found in it since and `returned` those who
// were: each person once, by their `Id`, with the event of their last forget, which is one the holder is of or after.
// One that names the forgotten alone was written before a forget was said with its event, and says its own.
fn forgot(holder: &Value, what: &str) -> Result<(), String> {
    let seq = int_field(holder, "seq").unwrap_or(0);
    let mut people: Vec<&str> = Vec::new();
    for (field, alone) in [("forgotten", true), ("returned", false)] {
        let Some(Value::List(said)) = holder.field(field) else { continue };
        for one in said {
            let person = match one {
                Value::Text(person) if alone => person,
                Value::List(pair) => match pair.as_slice() {
                    [Value::Text(person), Value::Int(event)] if (0..=seq).contains(event) => person,
                    _ => return Err(format!("{what}: {field} holds {}, and it is of event {seq}", one.text())),
                },
                _ => return Err(format!("{what}: {field} holds {}, which is no person and event", one.text())),
            };
            if !is_subject(person) || person.contains('@') {
                return Err(format!("{what}: {person} is {field}, and is not an Id"));
            }
            if people.contains(&person.as_str()) {
                return Err(format!("{what}: {person} is said forgotten twice"));
            }
            people.push(person);
        }
    }
    Ok(())
}

fn text_field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    match value.field(name) {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    }
}

fn int_field(value: &Value, name: &str) -> Option<i64> {
    match value.field(name) {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    }
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    bytes.get(at..at + 8).map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

// The CRC-32 of zlib and PNG: the polynomial 0xEDB88320 reflected, begun at 0xFFFFFFFF, its last value inverted.
struct Crc(u32);

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut n: u32 = 0;
    while n < 256 {
        let mut c = n;
        let mut bit = 0;
        while bit < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            bit += 1;
        }
        table[n as usize] = c;
        n += 1;
    }
    table
};

impl Crc {
    fn new() -> Crc {
        Crc(0xFFFF_FFFF)
    }

    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = TABLE[((self.0 ^ u32::from(*byte)) & 0xFF) as usize] ^ (self.0 >> 8);
        }
    }

    fn end(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A frame of the value a text writes, summed with the salt when there is one.
    fn framed_text(text: &str, salt: Option<&[u8; 16]>) -> Vec<u8> {
        let value = value::bytes_of(text).unwrap();
        let mut bytes = u32::try_from(value.len()).unwrap().to_le_bytes().to_vec();
        bytes.extend_from_slice(&value);
        let mut crc = Crc::new();
        if let Some(salt) = salt {
            crc.add(salt);
        }
        crc.add(&bytes);
        bytes.extend_from_slice(&crc.end().to_le_bytes());
        bytes
    }

    const SALT: [u8; 16] = [7; 16];

    // A segment whose first frame is `first`, of the events given as their `seq` and `time`, and its index.
    fn segment_of(first: u64, held: &[(i64, i64)]) -> (Vec<u8>, Vec<u8>) {
        let mut bytes = b"SKS1".to_vec();
        bytes.extend_from_slice(&first.to_le_bytes());
        let mut index = Vec::new();
        for (seq, time) in held {
            index.extend_from_slice(&u64::try_from(*seq).unwrap().to_le_bytes());
            index.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            bytes.extend_from_slice(&framed_text(&format!("{{seq: {seq}, time: {time}}}"), Some(&SALT)));
        }
        (bytes, index)
    }

    // A record of the chain after the link given, and its bytes.
    fn record_of(
        before: &[u8; 32],
        kind: u8,
        first: u64,
        frames: u64,
        held: &[(i64, i64)],
        kept: u64,
        file: &[u8],
    ) -> Vec<u8> {
        let mut bytes = vec![kind, 0, 0, 0, 0, 0, 0, 0];
        let seqs = held.first().zip(held.last()).map_or((0, 0), |(a, b)| (a.0, b.0));
        let times = held.first().zip(held.last()).map_or((0, 0), |(a, b)| (a.1, b.1));
        for word in [
            first,
            frames,
            seqs.0.cast_unsigned(),
            seqs.1.cast_unsigned(),
            times.0.cast_unsigned(),
            times.1.cast_unsigned(),
            held.len() as u64,
            kept,
            file.len() as u64,
        ] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&sha256(file));
        let link = sha256(&[before.as_slice(), &bytes].concat());
        bytes.extend_from_slice(&link);
        bytes
    }

    // The root of a store whose archive has as many records as given, the last of that link.
    fn root_of(link: &str, records: u64) -> Vec<u8> {
        let salt = hex(&SALT);
        let mut root = b"SKR1".to_vec();
        root.extend_from_slice(&framed_text(
            &format!(
                "{{archive: {{link: \"{link}\", records: {records}}}, format: 5, k: \"skelpy-log\", salt: \"{salt}\", seq: 0}}"
            ),
            None,
        ));
        root
    }

    // A store of five events: two segments archived, of events 1 and 2 and of event 3, and the last, of 4 and 5.
    fn store(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("skelpy-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for sub in ["segments", "archive", "checkpoints"] {
            std::fs::create_dir_all(folder.join(sub)).unwrap();
        }
        let (one, one_idx) = segment_of(1, &[(1, 10), (2, 20)]);
        let (two, two_idx) = segment_of(3, &[(3, 30)]);
        let (last, _) = segment_of(4, &[(4, 40), (5, 50)]);
        let first = record_of(&[0; 32], 1, 1, 2, &[(1, 10), (2, 20)], 2, &one);
        let second = record_of(first[112..].try_into().unwrap(), 1, 3, 1, &[(3, 30)], 1, &two);
        let link = hex(&second[112..]);
        let mut chain = b"SKA1".to_vec();
        chain.extend_from_slice(&first);
        chain.extend_from_slice(&second);
        let root = root_of(&link, 2);
        let files: [(&str, &[u8]); 7] = [
            ("root", &root),
            ("archive/chain", &chain),
            ("archive/0000000000000001.seg", &one),
            ("archive/0000000000000001.idx", &one_idx),
            ("archive/0000000000000003.seg", &two),
            ("archive/0000000000000003.idx", &two_idx),
            ("segments/0000000000000004.seg", &last),
        ];
        for (path, bytes) in files {
            std::fs::write(folder.join(path), bytes).unwrap();
        }
        folder
    }

    #[test]
    fn an_archive_is_read_before_the_segments() {
        let folder = store("read");
        let read = read(&folder).unwrap();
        let lines: Vec<&str> = read.lines().skip(1).collect();
        let record = |at: usize| {
            hex(&std::fs::read(folder.join("archive/chain")).unwrap()[4 + 144 * at + 112..4 + 144 * (at + 1)])
        };
        assert_eq!(lines[0], format!("archive 2 records, 2 segments, sealed {}", record(1)));
        assert_eq!(lines[1], "archive record 1: kind 1, frames 1..2, events 2 of 2, 104 bytes");
        assert_eq!(lines[2], "archive record 2: kind 1, frames 3..3, events 1 of 1, 58 bytes");
        assert_eq!(
            lines[3..],
            [
                "#1 {seq: 1, time: 10}",
                "#2 {seq: 2, time: 20}",
                "#3 {seq: 3, time: 30}",
                "#4 {seq: 4, time: 40}",
                "#5 {seq: 5, time: 50}"
            ]
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    // A frame of an event as `framed_text` makes it, which says it is the first of a write.
    fn first_frame(seq: i64, time: i64) -> Vec<u8> {
        let value = value::bytes_of(&format!("{{seq: {seq}, time: {time}}}")).unwrap();
        let mut bytes = (u32::try_from(value.len()).unwrap() | FIRST).to_le_bytes().to_vec();
        bytes.extend_from_slice(&value);
        let mut crc = Crc::new();
        crc.add(&SALT);
        crc.add(&bytes);
        bytes.extend_from_slice(&crc.end().to_le_bytes());
        bytes
    }

    // The last segment of a store whose writes say where they begin: a write of event 4, and one of events 5 and 6.
    // It reads the same with the room made ahead after its frames; what a crash left of its last write is cut from
    // the first frame that does not read, though the frame after it reads; and a frame that does not read before a
    // later write is damage.
    #[test]
    fn a_segment_whose_writes_say_where_they_begin_is_read_by_them() {
        let folder = store("writes");
        let path = folder.join("segments/0000000000000004.seg");
        let (four, five) = (first_frame(4, 40), first_frame(5, 50));
        let six = framed_text("{seq: 6, time: 60}", Some(&SALT));
        let head = [b"SKS2".as_slice(), &4u64.to_le_bytes()].concat();
        let whole = [head.as_slice(), &four, &five, &six].concat();
        let lines = |read: &str| read.lines().skip(7).map(str::to_string).collect::<Vec<_>>();
        std::fs::write(&path, &whole).unwrap();
        let read_whole = read(&folder).unwrap();
        assert_eq!(lines(&read_whole), ["#4 {seq: 4, time: 40}", "#5 {seq: 5, time: 50}", "#6 {seq: 6, time: 60}"]);
        // The room made ahead, however little is left of it, and the room of the next segment beside it, change
        // nothing of what is read.
        std::fs::write(folder.join("segments/ahead"), [0; 64]).unwrap();
        std::fs::write(folder.join("segments/ahead.tmp"), [0; 8]).unwrap();
        for room in [5, 4096] {
            std::fs::write(&path, [whole.as_slice(), &vec![0; room]].concat()).unwrap();
            assert_eq!(read(&folder).unwrap(), read_whole, "{room}");
        }
        // The first part of the last write never reached the disk, and the frame after it did.
        let gone = [head.as_slice(), &four, &vec![0; five.len()], &six, &[0; 4096]].concat();
        std::fs::write(&path, &gone).unwrap();
        let cut = format!("cut {} bytes, its sum is wrong", five.len() + six.len());
        assert_eq!(lines(&read(&folder).unwrap()), ["#4 {seq: 4, time: 40}".to_string(), cut]);
        // A frame of the write before it that does not read was not cut by a crash: the last write began after it.
        let mut damaged = whole.clone();
        damaged[head.len() + 6] ^= 1;
        std::fs::write(&path, &damaged).unwrap();
        assert_eq!(read(&folder).unwrap_err(), "0000000000000004.seg: frame 4: its sum is wrong");
        // The bit is of the frame's sum: put on a frame that is not the first of a write, the frame does not read.
        let mut put = whole.clone();
        put[head.len() + four.len() + five.len() + 3] |= 0x80;
        std::fs::write(&path, &put).unwrap();
        assert_eq!(lines(&read(&folder).unwrap())[2], format!("cut {} bytes, its sum is wrong", six.len()));
        // A later write whose sum ends in a zero, with room after it, is found all the same: the zero is counted with
        // those of the room, and the frame is read from all the bytes there are.
        let ends_in_zero = (0..100_000).map(|time| first_frame(5, time)).find(|frame| frame.ends_with(&[0])).unwrap();
        let mut damaged = [head.as_slice(), &four, &ends_in_zero, &[0; 4096]].concat();
        damaged[head.len() + 6] ^= 1;
        std::fs::write(&path, &damaged).unwrap();
        assert_eq!(read(&folder).unwrap_err(), "0000000000000004.seg: frame 4: its sum is wrong");
        // In a segment of a build before, the bit says nothing, and is no part of the length there either.
        let before = [b"SKS1".as_slice(), &4u64.to_le_bytes(), &four].concat();
        std::fs::write(&path, &before).unwrap();
        assert_eq!(lines(&read(&folder).unwrap()), ["#4 {seq: 4, time: 40}"]);
        // What a crash left of a frame may end in zeros, fewer than a frame takes: they are of what is cut.
        std::fs::write(&path, [whole.as_slice(), &[9, 9, 0, 0]].concat()).unwrap();
        assert!(lines(&read(&folder).unwrap())[3].starts_with("cut 4 bytes, "));
        // And zeros after the frames of a segment of a build before are no room: what a crash left of a write.
        let plain = framed_text("{seq: 4, time: 40}", Some(&SALT));
        std::fs::write(&path, [b"SKS1".as_slice(), &4u64.to_le_bytes(), &plain, &[0; 16]].concat()).unwrap();
        let read_before = lines(&read(&folder).unwrap());
        assert_eq!(read_before[0], "#4 {seq: 4, time: 40}");
        assert!(read_before[1].starts_with("cut 16 bytes, "), "{read_before:?}");
        // Only the last segment has room: zeros after the frames of one that another follows are no frames.
        std::fs::write(&path, [whole.as_slice(), &[0; 64]].concat()).unwrap();
        let next = [b"SKS2".as_slice(), &7u64.to_le_bytes()].concat();
        std::fs::write(folder.join("segments/0000000000000007.seg"), next).unwrap();
        let told = read(&folder).unwrap_err();
        assert!(told.starts_with("0000000000000004.seg: frame 7: "), "{told}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_byte_changed_in_the_archive_is_told() {
        let folder = store("segment");
        let path = folder.join("archive/0000000000000003.seg");
        let mut bytes = std::fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(
            read(&folder).unwrap_err(),
            "archive/0000000000000003.seg: its hash is not the one its record holds"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_record_changed_cut_or_taken_away_is_told() {
        let folder = store("chain");
        let path = folder.join("archive/chain");
        let chain = std::fs::read(&path).unwrap();
        let mut changed = chain.clone();
        changed[4 + 56] = 3;
        std::fs::write(&path, &changed).unwrap();
        assert_eq!(read(&folder).unwrap_err(), "archive/chain: record 1 does not hold its link");
        std::fs::write(&path, &chain[..chain.len() - 1]).unwrap();
        assert_eq!(read(&folder).unwrap_err(), "archive/chain: a record cut short");
        std::fs::write(&path, &chain[..4 + 144]).unwrap();
        assert_eq!(read(&folder).unwrap_err(), "root: an archive of 2 records, and its chain holds 1");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_segment_with_no_record_is_told() {
        let folder = store("stray");
        std::fs::write(folder.join("archive/0000000000000009.seg"), b"SKS1").unwrap();
        assert_eq!(read(&folder).unwrap_err(), "archive/0000000000000009.seg: a segment with no record");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn events_removed_leave_a_gap_the_chain_says() {
        let (one, _) = segment_of(1, &[(1, 10), (2, 20)]);
        let (kept, _) = segment_of(1, &[(2, 20)]);
        let first = record_of(&[0; 32], 1, 1, 2, &[(1, 10), (2, 20)], 2, &one);
        let mut second = record_of(first[112..].try_into().unwrap(), 2, 1, 2, &[(1, 10), (2, 20)], 1, &kept);
        let records = chain(&[b"SKA1".as_slice(), &first, &second].concat()).unwrap();
        let segments = archived(&records).unwrap();
        assert!(segments[0].removed && segments[0].now.kept == 1 && segments[0].now.bytes == kept.len() as u64);
        // A record of kind 2 of a segment not archived, sealed with a link of its own, is still refused.
        second[8] = 5;
        let link = sha256(&[&first[112..], &second[..112]].concat());
        second[112..].copy_from_slice(&link);
        let records = chain(&[b"SKA1".as_slice(), &first, &second].concat()).unwrap();
        assert_eq!(
            archived(&records).err().unwrap(),
            "archive/chain: record 2 removes events from frame 5, which is not archived"
        );
    }

    #[test]
    fn a_segment_events_were_removed_from_is_read_by_its_chain() {
        let folder = store("removed");
        let mut chain = std::fs::read(folder.join("archive/chain")).unwrap();
        let (kept, kept_idx) = segment_of(1, &[(2, 20)]);
        let third = record_of(chain[chain.len() - 32..].try_into().unwrap(), 2, 1, 2, &[(1, 10), (2, 20)], 1, &kept);
        chain.extend_from_slice(&third);
        std::fs::write(folder.join("archive/chain"), &chain).unwrap();
        std::fs::write(folder.join("archive/0000000000000001.seg"), &kept).unwrap();
        std::fs::write(folder.join("archive/0000000000000001.idx"), &kept_idx).unwrap();
        std::fs::write(folder.join("root"), root_of(&hex(&third[112..]), 3)).unwrap();
        let read = read(&folder).unwrap();
        let lines: Vec<&str> = read.lines().skip(4).collect();
        assert_eq!(lines[0], "archive record 3: kind 2, frames 1..2, events 1 of 2, 58 bytes");
        assert_eq!(lines[1..3], ["#2 {seq: 2, time: 20}", "#3 {seq: 3, time: 30}"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_gap_is_let_only_where_events_were_removed() {
        let keys = HashMap::new();
        let mut events = Events { keys: &keys, seq: 1, time: 0, frames: 1, gap: false, removed: false, newer: false };
        let event = value::decode(&value::bytes_of("{seq: 3, time: 0}").unwrap()).unwrap();
        assert_eq!(events.line(&event).unwrap_err(), "frame 2: event 3 after event 1");
        events.gap = true;
        assert!(events.line(&event).is_ok());
        assert_eq!(events.line(&event).unwrap_err(), "frame 4: event 3 after event 3");
    }

    #[test]
    fn a_persons_value_is_opened_wherever_it_is() {
        let keys = HashMap::new();
        let events = Events { keys: &keys, seq: 0, time: 0, frames: 0, gap: false, removed: false, newer: false };
        let locked = || Value::Locked(Box::new(Value::Id([0; 16])), vec![0; 28], None);
        let held = Value::Tuple(vec![Value::Int(1), Value::List(vec![locked()])]);
        let opened = events.opened(&Value::Map(vec![(Value::Int(1), held), (Value::Int(2), locked())]), 1).unwrap();
        // The person's key is gone, so what it sealed is forgotten.
        assert_eq!(opened.text(), "map(1: tuple(1, [forgotten]), 2: forgotten)");
    }

    #[test]
    fn a_format_and_an_archive_go_together() {
        let folder = store("format");
        let path = folder.join("root");
        let salt = hex(&SALT);
        let mut root = b"SKR1".to_vec();
        root.extend_from_slice(&framed_text(
            &format!("{{format: 5, k: \"skelpy-log\", salt: \"{salt}\", seq: 0}}"),
            None,
        ));
        std::fs::write(&path, root).unwrap();
        assert_eq!(read(&folder).unwrap_err(), "root: a log of format 5 without its archive");
        // One of format 6 says that it has none, and is refused when it says nothing.
        for (archive, wrong) in [("", Some("root: a log of format 6 without its archive")), ("archive: none, ", None)] {
            let mut root = b"SKR1".to_vec();
            root.extend_from_slice(&framed_text(
                &format!("{{{archive}format: 6, k: \"skelpy-log\", salt: \"{salt}\", seq: 0}}"),
                None,
            ));
            std::fs::write(&path, root).unwrap();
            assert_eq!(read(&folder).err().as_deref(), wrong);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_forgotten_are_each_said_once_by_their_id_with_an_event_the_holder_has() {
        let (anna, bruno) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
        let said = |fields: &str| {
            let bytes = value::bytes_of(&format!("{{{fields}, seq: 7}}")).unwrap();
            forgot(&value::decode(&bytes).unwrap(), "root")
        };
        assert_eq!(said(&format!("forgotten: [[\"{anna}\", 7]], returned: [[\"{bruno}\", 0]]")), Ok(()));
        // One that names the forgotten alone, as a build before wrote it.
        assert_eq!(said(&format!("forgotten: [\"{anna}\", \"{bruno}\"]")), Ok(()));
        for (fields, wrong) in [
            (format!("forgotten: [[\"{anna}\", 8]]"), "and it is of event 7"),
            (format!("forgotten: [[\"{anna}\", -1]]"), "and it is of event 7"),
            (format!("forgotten: [[\"{anna}\"]]"), "and it is of event 7"),
            (format!("forgotten: [[\"{anna}\", 2]], returned: [\"{bruno}\"]"), "which is no person and event"),
            (format!("forgotten: [[\"{anna}\", 2]], returned: [[\"{anna}\", 2]]"), "is said forgotten twice"),
            (format!("forgotten: [[\"{anna}\", 2], [\"{anna}\", 3]]"), "is said forgotten twice"),
            (format!("forgotten: [[\"{anna}@1700000000000\", 2]]"), "and is not an Id"),
            ("forgotten: [[\"anna\", 2]]".to_string(), "and is not an Id"),
        ] {
            let told = said(&fields).unwrap_err();
            assert!(told.starts_with("root: ") && told.ends_with(wrong), "{fields}: {told}");
        }
    }

    #[test]
    fn the_sum_is_the_crc_of_zlib() {
        let mut crc = Crc::new();
        crc.add(b"123456789");
        assert_eq!(crc.end(), 0xCBF4_3926);
    }

    #[test]
    fn a_subject_is_an_id_and_perhaps_its_day() {
        assert!(is_subject("0123456789abcdef0123456789abcdef"));
        assert!(is_subject("0123456789abcdef0123456789abcdef@1700000000000"));
        assert!(!is_subject("0123456789ABCDEF0123456789abcdef"));
        assert!(!is_subject("0123456789abcdef0123456789abcdef@"));
    }
}
