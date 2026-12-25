//! The people's keys of a store ([design](../../../../docs/design/storage.md#the-store-of-the-rust-build)): slots of
//! 128 bytes, each a key or nothing. A key is written into a free slot, and deleted by writing its slot over with zeros
//! where it is, then made durable, so no other place on the disk holds it.

use super::keys::{Keys, person_of};
use super::takeover::key_bytes;
use crate::disk;
use skelpy_core::log::event::record;
use skelpy_core::log::frame::{Found, crc32, frame, read_value_frame};
use skelpy_core::value::Value;
use skelpy_core::value::codec::encode;
use skelpy_core::value::hex;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::path::Path;

/// The bytes of a slot.
pub const SLOT: usize = 128;
// The most bytes a subject has: 32 hex digits, `@`, and the end of a day, with room to spare.
const SUBJECT: usize = 79;

// What the subject of a slot that says whose keys the file holds begins with: `log `, and then the salt of the log.
const LOG: &str = "log ";

/// What a file of keys holds.
#[derive(Default)]
pub struct Held {
    keys: Keys,
    // The slot of each subject, the slots that are free, and how many there are.
    slots: HashMap<String, u64>,
    free: Vec<u64>,
    count: u64,
    // The logs whose keys the file holds, each by its salt, with the first event it holds the keys of.
    logs: HashMap<String, i64>,
}

/// The keys of a store, on disk.
pub struct KeyFile {
    file: File,
    held: Held,
}

// Where in a slot the first event its key seals is.
const FROM: usize = 1 + SUBJECT + 32;

// A slot that holds a key: a byte 1, the subject and zeros after it, the key's bytes, the first event it seals, zeros, and
// the sum of the rest.
fn slot_bytes(subject: &str, key: &[u8; 32], from: i64) -> [u8; SLOT] {
    let mut slot = [0u8; SLOT];
    slot[0] = 1;
    slot[1..=subject.len()].copy_from_slice(subject.as_bytes());
    slot[1 + SUBJECT..FROM].copy_from_slice(key);
    slot[FROM..FROM + 8].copy_from_slice(&from.to_le_bytes());
    let sum = crc32(&slot[..SLOT - 4], None);
    slot[SLOT - 4..].copy_from_slice(&sum.to_le_bytes());
    slot
}

impl Held {
    /// What the file of keys at a path holds, for what only looks at the log: nothing when it is not there.
    ///
    /// # Errors
    /// When the disk refuses, or a slot that holds a key does not sum.
    pub fn read(path: &Path) -> io::Result<Held> {
        match std::fs::read(path) {
            Ok(bytes) => Held::of(&bytes),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Held::default()),
            Err(err) => Err(err),
        }
    }

    fn of(bytes: &[u8]) -> io::Result<Held> {
        let mut held = Held::default();
        // A slot cut short by a crash held no key that a commit needed: a key is durable before the commit is.
        for (at, slot) in bytes.chunks(SLOT).enumerate() {
            let at = at as u64;
            held.count = at + 1;
            if slot.len() < SLOT || slot[0] == 0 {
                held.free.push(at);
                continue;
            }
            let sum = u32::from_le_bytes([slot[SLOT - 4], slot[SLOT - 3], slot[SLOT - 2], slot[SLOT - 1]]);
            if crc32(&slot[..SLOT - 4], None) != sum {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the key at slot {at} does not sum")));
            }
            let end = slot[1..=SUBJECT].iter().position(|byte| *byte == 0).unwrap_or(SUBJECT);
            let subject = String::from_utf8_lossy(&slot[1..=end]).into_owned();
            let mut from = [0u8; 8];
            from.copy_from_slice(&slot[FROM..FROM + 8]);
            held.took(&subject, &hex(&slot[1 + SUBJECT..FROM]), i64::from_le_bytes(from));
            held.slots.insert(subject, at);
        }
        Ok(held)
    }

    // What a slot says, in the place of what one of its subject said before.
    fn took(&mut self, subject: &str, key: &str, from: i64) {
        if let Some(salt) = subject.strip_prefix(LOG) {
            self.logs.insert(salt.to_string(), from);
        } else {
            self.keys.drop_one(subject);
            self.keys.adopt(subject, key, from);
        }
    }

    /// The keys, to open values with.
    #[must_use]
    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    /// The first event of the log of this salt that the file holds the keys of; none when it is not the file of its
    /// keys, as an empty one, or that of another log.
    #[must_use]
    pub fn from(&self, salt: &str) -> Option<i64> {
        self.logs.get(salt).copied()
    }

    /// The logs whose keys the file holds, each by its salt, with the first event it holds the keys of.
    pub fn logs(&self) -> impl Iterator<Item = (&str, i64)> {
        self.logs.iter().map(|(salt, from)| (salt.as_str(), *from))
    }

    /// Whether the file never held anything: one that was not there, or that was just made.
    #[must_use]
    pub fn is_new(&self) -> bool {
        self.count == 0
    }
}

impl KeyFile {
    /// The keys at a path, made when there are none, readable by their owner only.
    ///
    /// # Errors
    /// When the disk refuses, or a slot that holds a key does not sum.
    pub fn open(path: &Path) -> io::Result<KeyFile> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let made = !path.exists();
        let mut file = options.open(path)?;
        if made && let Some(folder) = path.parent() {
            disk::sync_dir(folder)?;
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(KeyFile { file, held: Held::of(&bytes)? })
    }

    /// What the file holds.
    #[must_use]
    pub fn held(&self) -> &Held {
        &self.held
    }

    /// The keys, to open values with.
    #[must_use]
    pub fn keys(&self) -> &Keys {
        &self.held.keys
    }

    /// The file said to hold the keys of the log of this salt, of its events from this one on; durable when `sync`
    /// returns.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn is_of(&mut self, salt: &str, from: i64) -> io::Result<()> {
        self.insert(&format!("{LOG}{salt}"), &[0; 32], from)
    }

    /// A key written with the first event it seals, in the place of the one the subject has, if any; durable when `sync`
    /// returns. A slot lies in one sector, so it holds the one or the other.
    ///
    /// # Errors
    /// When the subject is too long for a slot, or the disk refuses.
    pub fn insert(&mut self, subject: &str, key: &[u8; 32], from: i64) -> io::Result<()> {
        if subject.is_empty() || subject.len() > SUBJECT || subject.contains('\0') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{subject} is not the subject of a key")));
        }
        let held = &mut self.held;
        let had = held.slots.get(subject).copied();
        let at = had.or_else(|| held.free.pop()).unwrap_or_else(|| {
            held.count += 1;
            held.count - 1
        });
        if let Err(err) = disk::write_sector(&mut self.file, at * SLOT as u64, &slot_bytes(subject, key, from)) {
            if had.is_none() {
                held.free.push(at);
            }
            return Err(err);
        }
        held.slots.insert(subject.to_string(), at);
        held.took(subject, &hex(key), from);
        Ok(())
    }

    /// What was written, on disk.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn sync(&mut self) -> io::Result<()> {
        disk::sync(&self.file)
    }

    /// Keys deleted where they are, on disk when it returns.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn delete(&mut self, subjects: &[&str]) -> io::Result<()> {
        for subject in subjects {
            if let Some(at) = self.held.slots.get(*subject).copied() {
                disk::write_sector(&mut self.file, at * SLOT as u64, &[0u8; SLOT])?;
                self.held.slots.remove(*subject);
                self.held.free.push(at);
                self.held.keys.drop_one(subject);
            }
        }
        disk::sync(&self.file)
    }

    /// The keys of a log whose last event is `last` said to seal from the next at the latest, on the disk when it
    /// returns ([`Keys::from_the_next`]).
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn from_the_next(&mut self, last: i64) -> io::Result<()> {
        let changed = self.held.keys.from_the_next(last);
        if changed.is_empty() {
            return Ok(());
        }
        for subject in changed {
            if let Some(key) = self.keys().get(&subject).and_then(key_bytes) {
                self.insert(&subject, &key, last + 1)?;
            }
        }
        self.sync()
    }

    /// The keys of these people deleted, each person's own and those of the values they keep for a time.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn delete_people(&mut self, people: &[String]) -> io::Result<()> {
        let of_them = |subject: &&str| people.iter().any(|one| one == person_of(subject));
        let subjects: Vec<String> = self.keys().subjects().into_iter().filter(of_them).map(str::to_string).collect();
        self.delete(&subjects.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

/// The first bytes of the forgets begun.
pub const FORGETS: [u8; 4] = *b"SKF1";

/// The forgets begun and not ended, at a path: each subject with the event its forget is to be. A forget writes its
/// people here, then commits, then deletes their keys and writes them out of here; a crash between the log and the keys
/// leaves a forget the log holds, whose keys opening deletes, or one it does not, whose people keep their keys.
///
/// # Errors
/// When the disk refuses, or what is there does not sum.
pub fn read_forgets(path: &Path) -> io::Result<Vec<(String, i64)>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let unread = || io::Error::new(io::ErrorKind::InvalidData, format!("{} does not read", path.display()));
    if !bytes.starts_with(&FORGETS) {
        return Err(unread());
    }
    let Found::Frame(value, end) = read_value_frame(&bytes, 4, None) else {
        return Err(unread());
    };
    if end != bytes.len() {
        return Err(unread());
    }
    Ok(value
        .items()
        .iter()
        .filter_map(|item| match (item.field("subject"), item.field("seq")) {
            (Some(Value::Text(subject)), Some(Value::Int(seq))) => Some((subject.to_string(), *seq)),
            _ => None,
        })
        .collect())
}

/// The forgets begun, written whole, beside the file they take the place of, which is then renamed over it.
///
/// # Errors
/// When the disk refuses.
///
/// # Panics
/// Never: a list of forgets has bytes.
pub fn write_forgets(path: &Path, forgets: &[(String, i64)]) -> io::Result<()> {
    let items = forgets
        .iter()
        .map(|(subject, seq)| record(vec![("subject", Value::text(subject.as_str())), ("seq", Value::Int(*seq))]))
        .collect();
    let mut bytes = FORGETS.to_vec();
    bytes.extend_from_slice(&frame(&encode(&Value::List(items)).expect("a list has bytes"), None));
    crate::disk::replace_file(path, &bytes)
}
