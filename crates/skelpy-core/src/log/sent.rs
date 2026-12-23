//! What a log remembers of the messages it sent and took ([the messages sent](../../../../docs/spec/log.md#the-messages-sent)):
//! of each key, what it was sent with first, so the same message is not sent again and another under its key is told
//! apart, and whether it was taken, so one that comes twice runs once. A key is remembered for a year from the last hour
//! it was sent or taken in (`crate::bounds::MESSAGE_KEEP_MS`) and then let go of, so what a server holds of its messages
//! is bounded by those of a year and not by every one it ever sent.
//!
//! A key is kept as the 16 bytes of its hash, by the name it starts with, so an effect renamed keeps its messages; with
//! 8 bytes of the hash of its arguments, 8 of that of the call that used it last, and its hour. Whether a key is known is one look in a table, and depends on
//! the time asked at and on nothing else, so a log read again knows at each event what the server that wrote it did.

use super::rename::Renames;
use crate::bounds::MESSAGE_KEEP_MS;
use crate::hash::Sha256;
use crate::map::Map;
use std::collections::BTreeMap;

/// The time a message's key is kept by: an hour.
const HOUR_MS: i64 = 3_600_000;
/// The bytes of a key in a checkpoint: its hash, that of its arguments, that of the call that used it last, its hour, and
/// what is known of it.
const ENTRY: usize = 37;
/// How often what is past its time is swept out of the tables.
const SWEEP_MS: i64 = 86_400_000;

const HASHED: u8 = 1;
const DONE: u8 = 2;
const CALLED: u8 = 4;

// What is known of a key: the hash of the arguments it was first sent with, when it was sent from here, that of the call
// that used it last, and whether it was taken; and the hour it was last sent or taken in, counted since the epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Known {
    args: u64,
    by: u64,
    hour: u32,
    says: u8,
}

/// The messages a log sent and took.
#[derive(Clone, Debug, Default)]
pub struct Sent {
    names: Map<String, Map<u128, Known>>,
    // The time what is asked is asked at, and when the tables are next swept.
    now: i64,
    sweep: i64,
}

// The name a key starts with, and the hash of the rest of it: of `place|t:a`, `place`; of the mark of a message sent
// again with other values, `~<hash>:place|t:a`, `place` too, with the hash among the rest; of a key with no name, none.
fn split(key: &str) -> (&str, u128) {
    let (mark, key) = match key.strip_prefix('~').and_then(|_| key.find(':')) {
        Some(colon) => key.split_at(colon + 1),
        None => ("", key),
    };
    let (name, rest) = key.find('|').map_or(("", key), |bar| key.split_at(bar));
    let mut hash = Sha256::new();
    hash.update(mark.as_bytes());
    hash.update(rest.as_bytes());
    let digest = hash.finish();
    let mut first = [0u8; 16];
    first.copy_from_slice(&digest[..16]);
    (name, u128::from_be_bytes(first))
}

// The first 8 bytes of a hash of arguments, which is hex; of any other text, of the text's own hash.
fn args_of(hash: &str) -> u64 {
    hash.get(..16).and_then(|head| u64::from_str_radix(head, 16).ok()).unwrap_or_else(|| {
        let mut own = Sha256::new();
        own.update(hash.as_bytes());
        let mut first = [0u8; 8];
        first.copy_from_slice(&own.finish()[..8]);
        u64::from_be_bytes(first)
    })
}

fn hour_of(at: i64) -> u32 {
    u32::try_from(at.div_euclid(HOUR_MS)).unwrap_or(if at < 0 { 0 } else { u32::MAX })
}

impl Known {
    // Whether it is still kept: its whole hour is not older than a key is kept.
    fn kept(self, now: i64) -> bool {
        (i64::from(self.hour) + 1).saturating_mul(HOUR_MS).saturating_add(MESSAGE_KEEP_MS) > now
    }
}

impl Sent {
    /// The time goes on to that of an event or of a call: what is asked is asked at it, and what is past its time by then
    /// is let go of.
    pub fn pass(&mut self, now: i64) {
        self.now = self.now.max(now);
        if self.now < self.sweep {
            return;
        }
        let now = self.now;
        self.names.retain(|_, keys| {
            keys.retain(|_, known| known.kept(now));
            // A table emptied of most of what it held gives the room back.
            if keys.capacity() > 1024 && keys.len() < keys.capacity() / 4 {
                keys.shrink_to(keys.len() * 2);
            }
            !keys.is_empty()
        });
        self.sweep = now.saturating_add(SWEEP_MS);
    }

    fn known(&self, key: &str) -> Option<Known> {
        let (name, id) = split(key);
        self.names.get(name)?.get(&id).copied().filter(|known| known.kept(self.now))
    }

    // What is known of a key changed, now.
    fn note(&mut self, key: &str, says: u8, change: impl FnOnce(&mut Known)) {
        let (name, id) = split(key);
        let now = self.now;
        if !self.names.contains_key(name) {
            self.names.insert(name.to_string(), Map::default());
        }
        let Some(keys) = self.names.get_mut(name) else { return };
        let known = keys.entry(id).or_insert(Known { args: 0, by: 0, hour: 0, says: 0 });
        if !known.kept(now) {
            *known = Known { args: 0, by: 0, hour: 0, says: 0 };
        }
        known.says |= says;
        change(known);
        known.hour = known.hour.max(hour_of(now));
    }

    /// Whether a message with a key was sent from here with these arguments, by their hash; none when it was not sent.
    #[must_use]
    pub fn same(&self, key: &str, hash: &str) -> Option<bool> {
        self.known(key).filter(|known| known.says & HASHED != 0).map(|known| known.args == args_of(hash))
    }

    /// A message sent with a key, and the hash of its arguments, unless one was before it.
    pub fn send(&mut self, key: &str, hash: &str) {
        if self.same(key, hash).is_none() {
            self.note(key, HASHED, |known| known.args = args_of(hash));
        }
    }

    /// Whether the call that used a key last was this one, by the hash of what it is; none when no call is known.
    #[must_use]
    pub fn called_by(&self, key: &str, call: &str) -> Option<bool> {
        self.known(key).filter(|known| known.says & CALLED != 0).map(|known| known.by == args_of(call))
    }

    /// A key used by a call, by the hash of what the call is, whether it sent the message or found it sent.
    pub fn call(&mut self, key: &str, call: &str) {
        self.note(key, CALLED, |known| known.by = args_of(call));
    }

    /// Whether the message of a key, or of the mark of a conflict, was taken.
    #[must_use]
    pub fn done(&self, key: &str) -> bool {
        self.known(key).is_some_and(|known| known.says & DONE != 0)
    }

    /// The message of a key, or of the mark of a conflict, taken.
    pub fn take(&mut self, key: &str) {
        self.note(key, DONE, |_| ());
    }

    /// How many keys are held, those past their time and not yet swept out among them.
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.values().map(Map::len).sum()
    }

    /// Whether none is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// What is held, as a checkpoint keeps it: by each name, its keys one after another in the order of their hashes,
    /// each its hash, that of its arguments, and that of the call that used it last, big-endian, its hour, little-endian,
    /// and a byte, 1 when it was sent from here, 2 when it was taken, and 4 when that call is known.
    #[must_use]
    pub fn entries(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        for (name, keys) in &self.names {
            let mut held: Vec<(u128, Known)> =
                keys.iter().filter(|(_, known)| known.kept(self.now)).map(|(id, known)| (*id, *known)).collect();
            held.sort_unstable_by_key(|(id, _)| *id);
            let mut bytes = Vec::with_capacity(held.len() * ENTRY);
            for (id, known) in held {
                bytes.extend_from_slice(&id.to_be_bytes());
                bytes.extend_from_slice(&known.args.to_be_bytes());
                bytes.extend_from_slice(&known.by.to_be_bytes());
                bytes.extend_from_slice(&known.hour.to_le_bytes());
                bytes.push(known.says);
            }
            if !bytes.is_empty() {
                out.insert(name.clone(), bytes);
            }
        }
        out
    }

    /// What a checkpoint of a time held, under the names the program gives now.
    #[must_use]
    pub fn from_entries<'e>(
        entries: impl IntoIterator<Item = (&'e str, &'e [u8])>,
        renames: &Renames,
        now: i64,
    ) -> Sent {
        let mut sent = Sent { now, ..Sent::default() };
        for (name, bytes) in entries {
            let name = renames.get(name).map_or(name, String::as_str);
            let keys = sent.names.entry(name.to_string()).or_default();
            keys.reserve(bytes.len() / ENTRY);
            for entry in bytes.chunks_exact(ENTRY) {
                let (mut id, mut args, mut by, mut hour) = ([0u8; 16], [0u8; 8], [0u8; 8], [0u8; 4]);
                id.copy_from_slice(&entry[..16]);
                args.copy_from_slice(&entry[16..24]);
                by.copy_from_slice(&entry[24..32]);
                hour.copy_from_slice(&entry[32..36]);
                let known = Known {
                    args: u64::from_be_bytes(args),
                    by: u64::from_be_bytes(by),
                    hour: u32::from_le_bytes(hour),
                    says: entry[36],
                };
                keys.insert(u128::from_be_bytes(id), known);
            }
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::{HOUR_MS, MESSAGE_KEEP_MS, Renames, Sent};
    use crate::log::event::conflict_mark;

    const HASH: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const OTHER: &str = "10112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn a_key_is_known_for_a_year_from_the_hour_it_was_last_used_in_and_then_is_new() {
        let mut sent = Sent::default();
        let start = 500_000 * HOUR_MS;
        sent.pass(start + 5);
        sent.send("place|t:a", HASH);
        assert_eq!((sent.same("place|t:a", HASH), sent.same("place|t:a", OTHER)), (Some(true), Some(false)));
        assert_eq!(sent.same("place|t:b", HASH), None);
        // Sent again, it is the first that is known; taken two hours after, it is known from then.
        sent.send("place|t:a", OTHER);
        assert_eq!(sent.same("place|t:a", HASH), Some(true));
        sent.pass(start + 2 * HOUR_MS);
        assert!(!sent.done("place|t:a"));
        sent.take("place|t:a");
        sent.pass(start + 3 * HOUR_MS + MESSAGE_KEEP_MS - 1);
        assert!(sent.done("place|t:a") && sent.same("place|t:a", HASH) == Some(true));
        sent.pass(start + 3 * HOUR_MS + MESSAGE_KEEP_MS);
        assert!(!sent.done("place|t:a") && sent.same("place|t:a", HASH).is_none());
        // It is new, and nothing of what it was is known with it.
        sent.send("place|t:a", OTHER);
        assert!(!sent.done("place|t:a") && sent.same("place|t:a", OTHER) == Some(true));
        sent.pass(start + 4 * MESSAGE_KEEP_MS);
        assert!(sent.is_empty(), "what is past its time is swept out");
    }

    #[test]
    fn what_a_checkpoint_keeps_is_read_back_under_the_names_of_now() {
        let mut sent = Sent::default();
        sent.pass(500_000 * HOUR_MS);
        sent.send("place|t:a", HASH);
        sent.take("place|t:a");
        sent.call("place|t:a", OTHER);
        sent.take(&conflict_mark("place|t:a", OTHER));
        sent.take("f:00ff");
        let entries = sent.entries();
        let mut renames = Renames::default();
        renames.insert("place", "put".to_string());
        let read = Sent::from_entries(entries.iter().map(|(name, keys)| (&**name, &**keys)), &renames, sent.now);
        assert!(read.done("put|t:a") && read.done(&conflict_mark("put|t:a", OTHER)) && read.done("f:00ff"));
        assert!(!read.done("place|t:a") && !read.done(&conflict_mark("put|t:a", HASH)));
        assert_eq!(read.same("put|t:a", HASH), Some(true));
        assert_eq!((read.called_by("put|t:a", OTHER), read.called_by("put|t:a", HASH)), (Some(true), Some(false)));
        assert_eq!(read.called_by("f:00ff", HASH), None);
        assert_eq!((read.len(), entries.values().map(Vec::len).sum::<usize>()), (3, 3 * super::ENTRY));
    }
}
