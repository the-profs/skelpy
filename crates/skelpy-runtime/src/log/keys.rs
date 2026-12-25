//! The people's keys (docs/spec/log.md, "The keys", and "A person's value"): each person's value in the log is sealed
//! with AES-256-GCM under a key made from their key, so deleting the key, as `forget` does, leaves the value unreadable
//! in the log and in every copy of it.
//!
//! A person forgotten who comes back has a new key, and what was sealed with the one deleted, in the archive or in a copy,
//! is still there under the same name. So a key says the first event it seals, and a value of an event before it was
//! sealed with a key that is gone: it reads as forgotten, and is not taken for damage. A key of a day is let go of when
//! the day ends, and none is made for a day that ended.

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use skelpy_core::hash::Sha256;
use skelpy_core::log::event::int_of;
use skelpy_core::log::sqlite::{Database, Unread};
use skelpy_core::map::Map;
use skelpy_core::value::personal::people_of;
use skelpy_core::value::{Locked, Personal, Value};

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The keys of the people of a log, each as 64 small hex digits, by its subject: the 32 small hex digits of a
/// person's `Id`, or, for a value the program keeps for a time, those digits, `@`, and the end of its day.
pub struct Keys {
    by_subject: Map<String, Key>,
    // The name of a world that is the same on every machine, whose keys are made from it.
    origin: Option<String>,
    // The subjects whose keys were made since they were last taken, which a store writes before the events sealed
    // with them.
    fresh: Vec<String>,
    // The subjects whose keys were let go of since they were last taken, which a store deletes once the log holds what
    // cleared them.
    gone: Vec<String>,
    // The ends of the days a value is kept until, each with how many subjects have a key for it: the first is when the
    // clock is next to clear what was kept.
    days: std::collections::BTreeMap<i64, usize>,
    // The time up to which the days ended have had their keys let go of: a value kept until one of them is written as
    // forgotten, wherever it is still held.
    ended: i64,
    // The key AES-256 takes for each subject, worked out once: a log holds many values of one person, each sealed or
    // opened with it. A key deleted takes its own away.
    sealers: Mutex<Map<String, Arc<LessSafeKey>>>,
}

// A key, as 64 small hex digits, and the first event it seals a value of.
#[derive(Clone, Debug)]
struct Key {
    hex: String,
    from: i64,
}

impl Default for Keys {
    fn default() -> Keys {
        Keys {
            by_subject: Map::default(),
            origin: None,
            fresh: Vec::new(),
            gone: Vec::new(),
            days: std::collections::BTreeMap::new(),
            ended: i64::MIN,
            sealers: Mutex::default(),
        }
    }
}

impl Clone for Keys {
    fn clone(&self) -> Keys {
        Keys {
            by_subject: self.by_subject.clone(),
            origin: self.origin.clone(),
            fresh: self.fresh.clone(),
            gone: self.gone.clone(),
            days: self.days.clone(),
            ended: self.ended,
            sealers: Mutex::default(),
        }
    }
}

/// Why a person's value does not open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed(pub String);

impl Keys {
    /// No keys.
    #[must_use]
    pub fn new() -> Keys {
        Keys::default()
    }

    /// No keys, each made from the name of a world that is to be the same on every machine, as one made from a seed:
    /// the SHA-256 of its name and the person's.
    #[must_use]
    pub fn seeded(origin: &str) -> Keys {
        Keys { origin: Some(origin.to_string()), ..Keys::default() }
    }

    /// The keys a database of SQLite holds, as the first build kept them beside its log.
    ///
    /// # Errors
    /// When the database does not read.
    pub fn from_sqlite(file: &[u8]) -> Result<Keys, Unread> {
        let db = Database::open(file, None)?;
        let mut keys = Keys::new();
        for row in db.table("keys")?.unwrap_or_default() {
            if let (Some(subject), Some(key)) =
                (row.columns.first().and_then(|c| c.text()), row.columns.get(1).and_then(|c| c.text()))
            {
                keys.adopt(subject, key, 0);
            }
        }
        Ok(keys)
    }

    /// The key of a subject.
    #[must_use]
    pub fn get(&self, subject: &str) -> Option<&str> {
        self.by_subject.get(subject).map(|key| key.hex.as_str())
    }

    /// The first event the key of a subject seals a value of: a value of one before it was sealed with a key deleted
    /// since. 0 for a key that was never made again, and for one of a log that did not say it.
    #[must_use]
    pub fn from(&self, subject: &str) -> i64 {
        self.by_subject.get(subject).map_or(0, |key| key.from)
    }

    /// The first event each person's keys seal a value of: of a person who has none, nothing opens, and nothing of an
    /// event before it.
    #[must_use]
    pub fn first_sealed(&self) -> HashMap<&str, i64> {
        let mut first: HashMap<&str, i64> = HashMap::new();
        for (subject, key) in &self.by_subject {
            let from = first.entry(person_of(subject)).or_insert(key.from);
            *from = (*from).min(key.from);
        }
        first
    }

    /// The key of a subject that the event `at`, or a checkpoint of it, is sealed with, made from the system's
    /// randomness when it has none; none for a day that ended, whose key is gone for good.
    ///
    /// # Panics
    /// When the system gives no randomness, which leaves nothing to seal a person's value with.
    pub fn make(&mut self, subject: &str, at: i64) -> Option<&str> {
        if day_of(subject).is_some_and(|day| day <= self.ended) {
            return None;
        }
        if !self.by_subject.contains_key(subject) {
            self.fresh.push(subject.to_string());
            self.count_day(subject, true);
        }
        let origin = self.origin.as_deref();
        let key = self.by_subject.entry(subject.to_string()).or_insert_with(|| {
            if let Some(origin) = origin {
                let digest = ring::digest::digest(&ring::digest::SHA256, format!("{origin}:{subject}").as_bytes());
                return Key { hex: skelpy_core::value::hex(digest.as_ref()), from: at };
            }
            let mut bytes = [0u8; 32];
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
                .expect("the system's randomness");
            Key { hex: skelpy_core::value::hex(&bytes), from: at }
        });
        Some(&key.hex)
    }

    /// The keys of people forgotten deleted, with the keys of their values kept for a time.
    pub fn drop_people(&mut self, people: &[String]) {
        self.let_go(|subject| people.iter().any(|gone| gone == person_of(subject)));
    }

    /// The subjects of the people among these, forgotten by the event `by`, whose keys were made before it: of a file of
    /// keys kept from before their forget, and put back. The key of one who came back was made after it, and 0 is what
    /// a build that did not say when it made a key left.
    #[must_use]
    pub fn from_before(&self, forgotten: &[String], by: i64) -> Vec<String> {
        let back = |(subject, key): (&String, &Key)| {
            let old = (1..=by).contains(&key.from) && forgotten.iter().any(|person| person == person_of(subject));
            old.then(|| subject.clone())
        };
        if forgotten.is_empty() { Vec::new() } else { self.by_subject.iter().filter_map(back).collect() }
    }

    /// The keys of the days that ended by `now` deleted: what the program kept for a time with them is gone, and what of
    /// it is written after is written as forgotten.
    pub fn expire(&mut self, now: i64) {
        self.ended = self.ended.max(now);
        // No key is gone while the first day has not ended, and the keys are not looked through.
        if self.next_day().is_none_or(|day| day > now) {
            return;
        }
        self.let_go(|subject| day_of(subject).is_some_and(|day| day <= now));
    }

    // The key of a subject taken away, and nothing said of it: another takes its place.
    pub(crate) fn drop_one(&mut self, subject: &str) {
        if self.by_subject.remove(subject).is_some() {
            self.count_day(subject, false);
            self.sealers.get_mut().unwrap_or_else(PoisonError::into_inner).remove(subject);
        }
    }

    // The keys of the subjects that go deleted, with what was worked out of them, and kept to be deleted on disk.
    fn let_go(&mut self, goes: impl Fn(&str) -> bool) {
        let sealers = self.sealers.get_mut().unwrap_or_else(PoisonError::into_inner);
        let mut went = Vec::new();
        self.by_subject.retain(|subject, _| {
            if goes(subject) {
                sealers.remove(subject.as_str());
                went.push(subject.clone());
                false
            } else {
                true
            }
        });
        for subject in &went {
            self.count_day(subject, false);
        }
        self.gone.extend(went);
    }

    /// The subjects whose keys were let go of since this was last asked, each once.
    pub fn take_gone(&mut self) -> Vec<String> {
        std::mem::take(&mut self.gone)
    }

    /// Whether a key was let go of that a store has not deleted yet.
    #[must_use]
    pub fn any_gone(&self) -> bool {
        !self.gone.is_empty()
    }

    /// The subjects whose keys were made since this was last asked, each once.
    pub fn take_fresh(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fresh)
    }

    /// A key brought from elsewhere, kept unless the subject has one, with the first event it seals.
    pub fn adopt(&mut self, subject: &str, key: &str, from: i64) {
        if !self.by_subject.contains_key(subject) {
            self.by_subject.insert(subject.to_string(), Key { hex: key.to_string(), from });
            self.count_day(subject, true);
        }
    }

    /// The keys of a log whose last event is `last` taken as sealing from the next at the latest: one made after it, in a
    /// log a copy was then put back in place of, seals what comes next. The subjects of those that changed.
    pub fn from_the_next(&mut self, last: i64) -> Vec<String> {
        let mut changed = Vec::new();
        for (subject, key) in &mut self.by_subject {
            if key.from > last + 1 {
                key.from = last + 1;
                changed.push(subject.clone());
            }
        }
        changed
    }

    // A key of a day, counted when it comes and when it goes.
    fn count_day(&mut self, subject: &str, comes: bool) {
        let Some(day) = day_of(subject) else { return };
        if comes {
            *self.days.entry(day).or_default() += 1;
        } else if let Some(count) = self.days.get_mut(&day) {
            *count -= 1;
            if *count == 0 {
                self.days.remove(&day);
            }
        }
    }

    /// The end of the first day a value is kept until, when the clock is next to clear what was kept: none when no
    /// value is kept for a time.
    #[must_use]
    pub fn next_day(&self) -> Option<i64> {
        self.days.keys().next().copied()
    }

    /// The subjects that have a key, in their order.
    #[must_use]
    pub fn subjects(&self) -> Vec<&str> {
        let mut subjects: Vec<&str> = self.by_subject.keys().map(String::as_str).collect();
        subjects.sort_unstable();
        subjects
    }

    // The key AES-256 takes for a value of these subjects of the event `at`, none when one of them has no key, or has one
    // made after the event: of one, the SHA-256 of `skelpy personal value`, a byte 0, and the key's bytes; of several, the
    // SHA-256 of `skelpy people's value`, a byte 0, and the bytes of each of their keys in their order, so without one of
    // the keys it cannot be made again.
    fn sealing(&self, subjects: &[String], at: i64) -> Option<Arc<LessSafeKey>> {
        if subjects.iter().any(|subject| self.from(subject) > at) {
            return None;
        }
        let subject = match subjects {
            [] => return None,
            [one] => one,
            many => {
                let keys: Option<Vec<Vec<u8>>> = many.iter().map(|subject| self.bytes_of(subject)).collect();
                return sealer(b"skelpy people's value\0", &keys?).map(Arc::new);
            }
        };
        let mut sealers = self.sealers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sealer) = sealers.get(subject) {
            return Some(sealer.clone());
        }
        let sealer = Arc::new(sealer(b"skelpy personal value\0", &[self.bytes_of(subject)?])?);
        sealers.insert(subject.clone(), sealer.clone());
        Some(sealer)
    }

    // The bytes of a subject's key.
    fn bytes_of(&self, subject: &str) -> Option<Vec<u8>> {
        let key = self.get(subject)?;
        (0..key.len()).step_by(2).map(|at| u8::from_str_radix(key.get(at..at + 2)?, 16).ok()).collect()
    }
}

fn sealer(what: &[u8], keys: &[Vec<u8>]) -> Option<LessSafeKey> {
    let mut hash = Sha256::new();
    hash.update(what);
    for key in keys {
        hash.update(key);
    }
    Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &hash.finish()).ok()?))
}

/// The person of a subject: its hex, before the end of a day.
#[must_use]
pub fn person_of(subject: &str) -> &str {
    subject.split_once('@').map_or(subject, |(person, _)| person)
}

// The end of the day of a subject's key, for a value kept for a time.
fn day_of(subject: &str) -> Option<i64> {
    subject.split_once('@').and_then(|(_, day)| day.parse().ok())
}

/// The subjects of a person's value: the hex of whose it is, of each when it is several people's, and, for one kept for
/// a time, `@` and the end of its day; none when it is not a person's yet.
#[must_use]
pub fn subjects_of(whose: &Value, until: Option<i64>) -> Vec<String> {
    let people = people_of(whose);
    if !people.iter().all(|one| matches!(one, Value::Id(_))) {
        return Vec::new();
    }
    let subject = |person: &Value| match until {
        Some(day) => format!("{}@{day}", person.key()),
        None => person.key(),
    };
    people.into_iter().map(subject).collect()
}

/// Whether a value as the log keeps it holds a person's value that still opens: one sealed with keys the log still
/// holds and that sealed the event, and, of one kept for a time, whose day has not ended by `now`. An event that holds
/// none holds nothing of a person's, which a retention may remove.
#[must_use]
pub fn opens_personal(event: &Value, keys: &Keys, now: i64) -> bool {
    let at = int_of(event, "seq");
    event.any(&|item| match item {
        Value::Locked(locked) => {
            let subjects = subjects_of(&locked.subject, locked.until);
            locked.until.is_none_or(|until| until > now)
                && !subjects.is_empty()
                && subjects.iter().all(|subject| keys.get(subject).is_some() && keys.from(subject) <= at)
        }
        Value::Personal(_) => true,
        _ => false,
    })
}

// A nonce of 12 bytes, never one given before: the system's randomness, asked for 4 KiB at a time and given out in
// pieces that are never given again, so sealing a person's value does not ask the system each time.
fn nonce() -> [u8; 12] {
    const HELD: usize = 4096 - 4096 % 12;
    thread_local! {
        static RANDOM: std::cell::RefCell<([u8; HELD], usize)> = const { std::cell::RefCell::new(([0; HELD], HELD)) };
    }
    RANDOM.with_borrow_mut(|(held, at)| {
        if *at == HELD {
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), held).expect("the system's randomness");
            *at = 0;
        }
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&held[*at..*at + 12]);
        // What was given is not kept, so nothing holds it once it is used.
        held[*at..*at + 12].fill(0);
        *at += 12;
        nonce
    })
}

/// A value as the log writes it to disk, in the event `at` or a checkpoint of it: each person's value sealed with their
/// key, made when they have none, by AES-256 in GCM with a random nonce and the subject as what it binds, its bytes the
/// nonce, the tag, and what is sealed; one kept until a day that ended, `forgotten`. What a person's value holds of
/// another's is sealed with the other's key within it, so a forget of either clears what is theirs.
///
/// # Panics
/// When the system gives no randomness, without which nothing is sealed.
pub fn lock_value(value: &Value, keys: &mut Keys, at: i64) -> Value {
    locked(value, keys, at).unwrap_or_else(|| value.clone())
}

// A value sealed as `lock_value` seals it, or none when it holds nothing of a person's: most of what a log holds, which
// is then not copied. Whatever holds others is walked, so a person's value is sealed wherever it is.
fn locked(value: &Value, keys: &mut Keys, at: i64) -> Option<Value> {
    let Value::Personal(personal) = value else { return value.map_changed(&mut |child| locked(child, keys, at)) };
    let within = locked(&personal.value, keys, at);
    let subjects = subjects_of(&personal.subject, personal.until);
    if subjects.is_empty() {
        return within.map(|value| Value::Personal(Arc::new(Personal { value, ..(**personal).clone() })));
    }
    if subjects.iter().any(|subject| keys.make(subject, at).is_none()) {
        return Some(Value::Forgotten);
    }
    let Some(key) = keys.sealing(&subjects, at) else { return Some(Value::Forgotten) };
    let nonce = nonce();
    let mut held = skelpy_core::value::codec::encode(within.as_ref().unwrap_or(&personal.value)).ok()?;
    let tag = key
        .seal_in_place_separate_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(subjects.join("+").as_bytes()),
            &mut held,
        )
        .ok()?;
    let mut sealed = nonce.to_vec();
    sealed.extend_from_slice(tag.as_ref());
    sealed.extend_from_slice(&held);
    Some(Value::Locked(Arc::new(Locked { subject: personal.subject.clone(), sealed, until: personal.until })))
}

/// A value as the log reads it from disk, of the event `at` or of a checkpoint of it: each sealed value opened with its
/// subject's key, and one whose key is gone, or was made after the event in place of the one that sealed it, read as
/// `forgotten`.
///
/// # Errors
/// When a sealed value does not open with the key it names, which this log did not write.
pub fn open_value(value: &Value, keys: &Keys, at: i64) -> Result<Value, Sealed> {
    match value {
        Value::Locked(locked) => {
            let subjects = subjects_of(&locked.subject, locked.until);
            let Some(key) = keys.sealing(&subjects, at) else { return Ok(Value::Forgotten) };
            if locked.sealed.len() < 28 {
                return Ok(Value::Forgotten);
            }
            let refused = || Sealed("a person's value in the log does not open with their key".into());
            // The bytes are the nonce, the tag, and what is sealed; the cipher takes what is sealed and the tag after it.
            let nonce = Nonce::try_assume_unique_for_key(&locked.sealed[..12]).map_err(|_| refused())?;
            let mut held: Vec<u8> = locked.sealed[28..].iter().chain(&locked.sealed[12..28]).copied().collect();
            let opened =
                key.open_in_place(nonce, Aad::from(subjects.join("+").as_bytes()), &mut held).map_err(|_| refused())?;
            let inner = skelpy_core::value::codec::decode(opened).map_err(|_| refused())?;
            Ok(Value::Personal(Arc::new(Personal {
                subject: locked.subject.clone(),
                value: open_value(&inner, keys, at)?,
                until: locked.until,
                readers: Vec::new(),
            })))
        }
        other => {
            let mut failed = None;
            let opened = opened(other, keys, at, &mut failed);
            failed.map_or_else(|| Ok(opened.unwrap_or_else(|| other.clone())), Err)
        }
    }
}

// What a value holds opened, or none when it holds nothing sealed, and is then not copied.
fn opened(value: &Value, keys: &Keys, at: i64, failed: &mut Option<Sealed>) -> Option<Value> {
    value.map_changed(&mut |child| match child {
        Value::Locked(_) => match open_value(child, keys, at) {
            Ok(opened) => Some(opened),
            Err(err) => {
                failed.get_or_insert(err);
                None
            }
        },
        other => opened(other, keys, at, failed),
    })
}
