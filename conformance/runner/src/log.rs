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

// The format of the log a store holds.
const FORMAT: i64 = 4;

/// The text of a store: a line for its root, each frame after it in order, each checkpoint, each key, and each forget
/// begun and not ended, as a case says them; or what in it does not read.
pub fn read(folder: &Path) -> Result<String, String> {
    let keys = keys(&folder.join("keys"))?;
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
    if int_field(&root, "format") != Some(FORMAT) {
        return Err(format!(
            "root: a log of format {}, and a store is of format {FORMAT}",
            root.field("format").map_or_else(|| "none".to_string(), Value::text)
        ));
    }
    // Each device by the hash of its token, never the token, and each person forgotten by their `Id`.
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
    if let Some(Value::List(people)) = root.field("forgotten")
        && let Some(person) =
            people.iter().find(|person| !matches!(person, Value::Text(hex) if is_subject(hex) && !hex.contains('@')))
    {
        return Err(format!("root: {} is forgotten, and is not an Id", person.text()));
    }
    let salt = salt(&root)?;
    let mut reader = Events { keys: &keys, seq: 0, time: i64::MIN, frames: 0 };
    let _ = writeln!(out, "root {}", root.text());
    segments(&folder.join("segments"), &salt, &mut reader, &mut out)?;
    // The root says where the log stood when it was last written whole, and its frames are all still after it.
    let whole = int_field(&root, "seq").ok_or("root: it has no seq")?;
    if whole > reader.seq {
        return Err(format!("root: written whole at event {whole}, and the log has {}", reader.seq));
    }
    checkpoints(&folder.join("checkpoints"), reader.frames, reader.seq, &mut out)?;
    for (subject, _) in sorted_keys(&keys) {
        let _ = writeln!(out, "key {subject}");
    }
    forgets(&folder.join("forgets"), &mut out)?;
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
    let (value, length) = any_frame(bytes, salt)?;
    if !matches!(value, Value::Rec(None, _)) {
        return Err(Cut::Wrong("its value is not a record".to_string()));
    }
    Ok((value, length))
}

// One frame whose value may be other than a record, as the forgets begun are a list.
fn any_frame(bytes: &[u8], salt: Option<&[u8; 16]>) -> Result<(Value, usize), Cut> {
    let Some(length) = bytes.get(..4) else { return Err(Cut::Short) };
    let length = u32::from_le_bytes([length[0], length[1], length[2], length[3]]) as usize;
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
    keys: &'a HashMap<String, [u8; 32]>,
    // The last event read, and its time.
    seq: i64,
    time: i64,
    // How many frames after the root were read.
    frames: u64,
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
                if seq != self.seq + 1 {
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
                let opened = self.opened(value).map_err(|why| format!("event {seq}: {why}"))?;
                Ok((format!("#{seq} {}", opened.text()), Some(seq)))
            }
        }
    }

    // A value with each person's value in it opened with their key, or forgotten when the key is gone.
    fn opened(&self, value: &Value) -> Result<Value, String> {
        Ok(match value {
            Value::List(items) => Value::List(items.iter().map(|item| self.opened(item)).collect::<Result<_, _>>()?),
            Value::Rec(ty, fields) => Value::Rec(
                ty.clone(),
                fields
                    .iter()
                    .map(|(name, value)| Ok((name.clone(), self.opened(value)?)))
                    .collect::<Result<_, String>>()?,
            ),
            Value::Some(inner) => Value::Some(Box::new(self.opened(inner)?)),
            // A log of format 4 seals each person's value with their key, and keeps none as it is but one written
            // before its subject was known, which has no key.
            Value::Personal(owner, ..) if matches!(**owner, Value::Id(_)) => {
                return Err(format!("a value of {} as it is, not sealed", owner.text()));
            }
            Value::Personal(owner, inner, until) => {
                Value::Personal(owner.clone(), Box::new(self.opened(inner)?), *until)
            }
            Value::Locked(owner, sealed, until) => {
                let Value::Id(id) = **owner else { return Err(format!("a locked value of {}", owner.text())) };
                let mut subject = id.iter().fold(String::new(), |mut hex, byte| {
                    let _ = write!(hex, "{byte:02x}");
                    hex
                });
                if let Some(day) = until {
                    let _ = write!(subject, "@{day}");
                }
                match self.keys.get(&subject) {
                    None => Value::Forgotten,
                    Some(key) => {
                        let bytes = open(key, &subject, sealed)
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
// person's key; the subject as additional data; and the nonce, the tag, and then the bytes.
fn open(key: &[u8; 32], subject: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    let mut material = b"skelpy personal value\0".to_vec();
    material.extend_from_slice(key);
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, digest(&SHA256, &material).as_ref()).ok()?);
    let (nonce, rest) = sealed.split_at_checked(12)?;
    let (tag, bytes) = rest.split_at_checked(16)?;
    let mut buffer = [bytes, tag].concat();
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let opened = key.open_in_place(nonce, Aad::from(subject.as_bytes()), &mut buffer).ok()?;
    Some(opened.to_vec())
}

// Each segment in the order of its first frame, each continuing the one before it, with its index when it is not the
// last; and of the last, what a crash cut at its end.
fn segments(folder: &Path, salt: &[u8; 16], events: &mut Events, out: &mut String) -> Result<(), String> {
    let mut segments = Vec::new();
    for name in names(folder)? {
        match Path::new(&name).extension().and_then(|extension| extension.to_str()) {
            Some("seg") => segments.push(name),
            Some("idx") => {}
            _ => return Err(format!("segments: a file {name}")),
        }
    }
    let count = segments.len();
    for (at, name) in segments.iter().enumerate() {
        let last = at + 1 == count;
        let number = &name[..name.len() - ".seg".len()];
        let bytes = std::fs::read(folder.join(name)).map_err(|err| format!("{name}: {err}"))?;
        let body = framed(&bytes, *b"SKS1", name)?;
        let first = u64_at(body, 0).ok_or_else(|| format!("{name}: no number"))?;
        if number.len() != 16 || number.parse::<u64>() != Ok(first) {
            return Err(format!("{name}: its first frame is {first}"));
        }
        if first != events.frames + 1 {
            return Err(format!("{name}: it begins at frame {first}, after frame {}", events.frames));
        }
        let mut place = 12;
        let mut index = Vec::new();
        while place < bytes.len() {
            match frame(&bytes[place..], Some(salt)) {
                Ok((value, length)) => {
                    let (line, seq) = events.line(&value)?;
                    out.push_str(&line);
                    out.push('\n');
                    if let Some(seq) = seq.and_then(|seq| u64::try_from(seq).ok()) {
                        index.push((seq, place as u64));
                    }
                    place += length;
                }
                // A write a crash cut, never answered, at the end of the last segment: nothing reads after it.
                Err(why) if last && !reads_after(&bytes[place..], salt) => {
                    let _ = writeln!(out, "cut {} bytes, {why}", bytes.len() - place);
                    break;
                }
                Err(why) => return Err(format!("{name}: frame {}: {why}", events.frames + 1)),
            }
        }
        if !last {
            let idx =
                std::fs::read(folder.join(format!("{number}.idx"))).map_err(|err| format!("{number}.idx: {err}"))?;
            let written: Vec<(u64, u64)> = idx
                .chunks(16)
                .map(|pair| (u64_at(pair, 0).unwrap_or(u64::MAX), u64_at(pair, 8).unwrap_or(u64::MAX)))
                .collect();
            if idx.len() % 16 != 0 || written != index {
                return Err(format!("{number}.idx: it is not the events of its segment and their places"));
            }
        }
    }
    Ok(())
}

// Whether a frame reads anywhere after the first byte: then what does not read before it is damage, not a cut.
fn reads_after(bytes: &[u8], salt: &[u8; 16]) -> bool {
    (1..bytes.len()).any(|at| frame(&bytes[at..], Some(salt)).is_ok())
}

// The checkpoints, each of a frame and an event the log has, its value a checkpoint of that event; two at most.
fn checkpoints(folder: &Path, frames: u64, seq: i64, out: &mut String) -> Result<(), String> {
    let names = names(folder)?;
    if names.len() > 2 {
        return Err(format!("checkpoints: {} of them, and two are kept", names.len()));
    }
    for name in names {
        let bytes = std::fs::read(folder.join(&name)).map_err(|err| format!("{name}: {err}"))?;
        let body = framed(&bytes, *b"SKC1", &name)?;
        let (Some(last), Some(event)) = (u64_at(body, 0), u64_at(body, 8)) else {
            return Err(format!("{name}: no frame and event"));
        };
        if name.strip_suffix(".ckp").and_then(|number| number.parse::<u64>().ok()) != Some(last) {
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
        if last > frames || event_seq > seq {
            return Err(format!("{name}: a checkpoint of frame {last}, event {event}, which the log does not have"));
        }
        let _ = writeln!(out, "checkpoint of frame {last}, event {event}");
    }
    Ok(())
}

// The forgets begun and not ended, each `{subject, seq}`.
fn forgets(path: &Path, out: &mut String) -> Result<(), String> {
    let Ok(bytes) = std::fs::read(path) else { return Ok(()) };
    let (value, length) =
        any_frame(framed(&bytes, *b"SKF1", "forgets")?, None).map_err(|why| format!("forgets: {why}"))?;
    if 4 + length != bytes.len() {
        return Err("forgets: bytes after its frame".to_string());
    }
    let Value::List(items) = &value else { return Err("forgets: not a list".to_string()) };
    for item in items {
        sorted(item, "forgets")?;
        match (text_field(item, "subject"), int_field(item, "seq")) {
            (Some(subject), Some(seq)) if is_subject(subject) => {
                let _ = writeln!(out, "forget {subject} at event {seq}");
            }
            _ => return Err(format!("forgets: {} is not a subject and its event", item.text())),
        }
    }
    Ok(())
}

// The keys of the store by their subject: slots of 128 bytes, each a key or zeros; one cut short at the end holds none.
fn keys(path: &Path) -> Result<HashMap<String, [u8; 32]>, String> {
    let bytes = std::fs::read(path).unwrap_or_default();
    let mut keys = HashMap::new();
    for (at, slot) in bytes.chunks_exact(128).enumerate() {
        if slot.iter().all(|byte| *byte == 0) {
            continue;
        }
        let mut crc = Crc::new();
        crc.add(&slot[..124]);
        if slot[0] != 1 || crc.end().to_le_bytes() != slot[124..] || slot[112..124].iter().any(|byte| *byte != 0) {
            return Err(format!("keys: slot {at} is not a key"));
        }
        let end = slot[1..80].iter().position(|byte| *byte == 0).map_or(80, |end| end + 1);
        if slot[end..80].iter().any(|byte| *byte != 0) {
            return Err(format!("keys: slot {at} has bytes after its subject"));
        }
        let subject = std::str::from_utf8(&slot[1..end]).map_err(|_| format!("keys: slot {at}"))?.to_string();
        if !is_subject(&subject) {
            return Err(format!("keys: slot {at} holds the subject {subject}"));
        }
        let mut key = [0; 32];
        key.copy_from_slice(&slot[80..112]);
        if keys.insert(subject.clone(), key).is_some() {
            return Err(format!("keys: {subject} twice"));
        }
    }
    Ok(keys)
}

// 32 small hex digits, then, for a value kept for a time, `@` and the end of its day.
fn is_subject(subject: &str) -> bool {
    let (id, day) = subject.split_once('@').map_or((subject, None), |(id, day)| (id, Some(day)));
    id.len() == 32
        && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && day.is_none_or(|day| !day.is_empty() && day.bytes().all(|byte| byte.is_ascii_digit()))
}

fn sorted_keys(keys: &HashMap<String, [u8; 32]>) -> Vec<(&String, &[u8; 32])> {
    let mut sorted: Vec<_> = keys.iter().collect();
    sorted.sort();
    sorted
}

// The names of the files of a folder, in order; none when it is not there.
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
