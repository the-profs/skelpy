//! The people's keys (docs/spec/log.md, "The keys", and "A person's value"): each person's value in the log is sealed
//! with AES-256-GCM under a key made from their key, so deleting the key, as `forget` does, leaves the value unreadable
//! in the log and in every copy of it.
//!
//! A person forgotten who comes back has a new key, and what was sealed with the one deleted, in the archive or in a copy,
//! is still there under the same name. So a key says the first event it seals, and a value of an event before it was
//! sealed with a key that is gone: it reads as forgotten, and is not taken for damage. A key of a day is let go of when
//! the day ends, and none is made for a day that ended.

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use skelpy_core::hash::{Sha256, sha256_hex};
use skelpy_core::log::event::int_of;
use skelpy_core::log::sqlite::{Database, Unread};
use skelpy_core::map::Map;
use skelpy_core::value::codec::Seals;
use skelpy_core::value::personal::{Forgotten, people_of};
use skelpy_core::value::{Locked, Personal, Value};

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The keys of the people of a log, each as 64 small hex digits, by its subject: the 32 small hex digits of a
/// person's `Id`, or, for a value the program keeps for a time, those digits, `@`, and the end of its day.
pub struct Keys {
    // The keys, as whoever was given them to seal a checkpoint with holds them too, without a copy of them. While it
    // does, what this world changes of them is kept beside them in `since`, by subject: the key made or changed, and
    // none for one let go of. So nothing this world does with its keys costs every key, and who holds them sees
    // them as they were given.
    by_subject: Arc<Map<String, Key>>,
    since: Map<String, Option<Key>>,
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
            by_subject: Arc::default(),
            since: Map::default(),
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
    // A copy of each key: what holds it is to change its keys as it likes, for as long as it likes.
    fn clone(&self) -> Keys {
        let mut all = (*self.by_subject).clone();
        for (subject, key) in &self.since {
            match key {
                Some(key) => all.insert(subject.clone(), key.clone()),
                None => all.remove(subject),
            };
        }
        Keys {
            by_subject: Arc::new(all),
            since: Map::default(),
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

    /// The keys as they are now, for a thread that seals a checkpoint with them while the world goes on: held as the
    /// world holds them and not copied, however many they are, and none of them to be written as made since they were
    /// last taken, which are the world's to write.
    #[must_use]
    pub fn held(&mut self) -> Keys {
        self.alone();
        Keys {
            by_subject: self.by_subject.clone(),
            since: self.since.clone(),
            origin: self.origin.clone(),
            fresh: Vec::new(),
            gone: Vec::new(),
            days: self.days.clone(),
            ended: self.ended,
            sealers: Mutex::default(),
        }
    }

    fn key(&self, subject: &str) -> Option<&Key> {
        match self.since.get(subject) {
            Some(changed) => changed.as_ref(),
            None => self.by_subject.get(subject),
        }
    }

    fn all(&self) -> impl Iterator<Item = (&String, &Key)> {
        let as_held = self.by_subject.iter().filter(|(subject, _)| !self.since.contains_key(*subject));
        as_held.chain(self.since.iter().filter_map(|(subject, key)| Some((subject, key.as_ref()?))))
    }

    // The keys, when they are this world's alone, with what changed while they were not put among them; none while
    // a thread holds them too.
    fn alone(&mut self) -> Option<&mut Map<String, Key>> {
        let all = Arc::get_mut(&mut self.by_subject)?;
        // What held the changes is given back with them: it was as large as the most that changed at once.
        for (subject, key) in std::mem::take(&mut self.since) {
            match key {
                Some(key) => all.insert(subject, key),
                None => all.remove(&subject),
            };
        }
        Some(all)
    }

    // The keys of some subjects from now on, none for one that is let go of: changed among the keys when they are
    // this world's alone, and kept beside them while a thread holds them too.
    fn change(&mut self, changes: impl IntoIterator<Item = (String, Option<Key>)>) {
        match self.alone() {
            Some(all) => {
                for (subject, key) in changes {
                    match key {
                        Some(key) => all.insert(subject, key),
                        None => all.remove(&subject),
                    };
                }
            }
            None => self.since.extend(changes),
        }
    }

    /// The key of a subject.
    #[must_use]
    pub fn get(&self, subject: &str) -> Option<&str> {
        self.key(subject).map(|key| key.hex.as_str())
    }

    /// The first event the key of a subject seals a value of: a value of one before it was sealed with a key deleted
    /// since. 0 for a key that was never made again, and for one of a log that did not say it.
    #[must_use]
    pub fn from(&self, subject: &str) -> i64 {
        self.key(subject).map_or(0, |key| key.from)
    }

    /// The first event each person's keys seal a value of: of a person who has none, nothing opens, and nothing of an
    /// event before it.
    #[must_use]
    pub fn first_sealed(&self) -> HashMap<&str, i64> {
        let mut first: HashMap<&str, i64> = HashMap::new();
        for (subject, key) in self.all() {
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
        if self.key(subject).is_none() {
            let hex = if let Some(origin) = &self.origin {
                sha256_hex(format!("{origin}:{subject}"))
            } else {
                let mut bytes = [0u8; 32];
                ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
                    .expect("the system's randomness");
                skelpy_core::value::hex(&bytes)
            };
            self.fresh.push(subject.to_string());
            self.count_day(subject, true);
            self.change([(subject.to_string(), Some(Key { hex, from: at }))]);
        }
        self.get(subject)
    }

    /// The subjects of a person that have a key, their own and theirs for each day a value is kept until: found each by
    /// its name, whatever number of keys there are.
    #[must_use]
    pub fn held_of(&self, person: &str) -> Vec<String> {
        let days = self.days.keys().map(|day| format!("{person}@{day}"));
        std::iter::once(person.to_string()).chain(days).filter(|subject| self.key(subject).is_some()).collect()
    }

    /// The keys of people forgotten deleted, with the keys of their values kept for a time.
    pub fn drop_people(&mut self, people: &[String]) {
        let went = people.iter().flat_map(|person| self.held_of(person)).collect();
        self.let_go(went);
    }

    /// The subjects whose keys were made up to the event of their person's last forget, as the log says it of each:
    /// those a stop left of a forget, between its event and its keys, and those of a file of keys kept from before a
    /// forget and put back. A key made for the person since says a later event, whether they came back with it or a
    /// call that committed nothing made it, and 0 is what a build that did not say when it made a key left.
    #[must_use]
    pub fn from_before(&self, forgot: &Forgotten) -> Vec<String> {
        let old = |(subject, key): (&String, &Key)| {
            let by = forgot.last(person_of(subject))?;
            (1..=by).contains(&key.from).then(|| subject.clone())
        };
        if forgot.is_empty() { Vec::new() } else { self.all().filter_map(old).collect() }
    }

    /// Whether a key does not say when it was made, as a build before format 6 left it.
    #[must_use]
    pub fn any_undated(&self) -> bool {
        self.all().any(|(_, key)| key.from == 0)
    }

    /// The keys of the days that ended by `now` deleted: what the program kept for a time with them is gone, and what of
    /// it is written after is written as forgotten.
    pub fn expire(&mut self, now: i64) {
        self.ended = self.ended.max(now);
        // No key is gone while the first day has not ended, and the keys are not looked through.
        if self.next_day().is_none_or(|day| day > now) {
            return;
        }
        let ended = |subject: &&String| day_of(subject).is_some_and(|day| day <= now);
        let went = self.all().map(|(subject, _)| subject).filter(ended).cloned().collect();
        self.let_go(went);
    }

    // The key of a subject taken away, and nothing said of it: another takes its place.
    pub(crate) fn drop_one(&mut self, subject: &str) {
        if self.key(subject).is_some() {
            self.change([(subject.to_string(), None)]);
            self.count_day(subject, false);
            self.sealers.get_mut().unwrap_or_else(PoisonError::into_inner).remove(subject);
        }
    }

    // The keys of these subjects deleted, with what was worked out of them, and kept to be deleted on disk.
    fn let_go(&mut self, went: Vec<String>) {
        self.change(went.iter().map(|subject| (subject.clone(), None)));
        let sealers = self.sealers.get_mut().unwrap_or_else(PoisonError::into_inner);
        for subject in &went {
            sealers.remove(subject);
        }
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

    /// The subjects whose keys were made since this was last asked, or say another event since, each once.
    pub fn take_fresh(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fresh)
    }

    /// A key brought from elsewhere, kept unless the subject has one, with the first event it seals.
    pub fn adopt(&mut self, subject: &str, key: &str, from: i64) {
        if self.key(subject).is_none() {
            self.change([(subject.to_string(), Some(Key { hex: key.to_string(), from }))]);
            self.count_day(subject, true);
        }
    }

    /// The keys of a log whose last event is `last` taken as sealing from the next at the latest: one made after it, in a
    /// log a copy was then put back in place of, seals what comes next. The subjects of those that changed.
    pub fn from_the_next(&mut self, last: i64) -> Vec<String> {
        let later = |(subject, key): (&String, &Key)| {
            (key.from > last + 1).then(|| (subject.clone(), Some(Key { hex: key.hex.clone(), from: last + 1 })))
        };
        let changed: Vec<(String, Option<Key>)> = self.all().filter_map(later).collect();
        let subjects: Vec<String> = changed.iter().map(|(subject, _)| subject.clone()).collect();
        self.change(changed);
        subjects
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
        let mut subjects: Vec<&str> = self.all().map(|(subject, _)| subject.as_str()).collect();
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
    let subjects = subjects_of(&personal.subject, personal.until);
    if subjects.is_empty() {
        let within = locked(&personal.value, keys, at);
        return within.map(|value| Value::Personal(Arc::new(Personal { value, ..(**personal).clone() })));
    }
    sealed_with(personal, &subjects, keys, at)
}

// A value of these people sealed with their key, what it holds of another's sealed first with the other's within it:
// forgotten when one of them has no key and is given none, and none when it has no bytes.
fn sealed_with(personal: &Personal, subjects: &[String], keys: &mut Keys, at: i64) -> Option<Value> {
    let mut held = Vec::new();
    let mut within = Sealer::new(&mut *keys, at);
    let written = skelpy_core::value::codec::encode_sealing(&personal.value, &mut held, &mut within);
    if subjects.iter().any(|subject| keys.make(subject, at).is_none()) {
        return Some(Value::Forgotten);
    }
    let Some(key) = keys.sealing(subjects, at) else { return Some(Value::Forgotten) };
    written.ok()?;
    let nonce = nonce();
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

/// What seals each person's value of an event as the event is written (`codec::encode_sealing`), as `lock_value` seals
/// them in a value: the log then writes an event without a value of it being made and walked first.
pub struct Sealer<'k> {
    keys: &'k mut Keys,
    at: i64,
    /// Whose each sealed value that was written is, as the value says it: what the event is found by.
    pub people: Vec<Value>,
}

impl<'k> Sealer<'k> {
    /// What seals the values of the event `at` with these keys.
    pub fn new(keys: &'k mut Keys, at: i64) -> Sealer<'k> {
        Sealer { keys, at, people: Vec::new() }
    }
}

impl Seals for Sealer<'_> {
    fn sealed(&mut self, personal: &Personal) -> Option<Value> {
        let subjects = subjects_of(&personal.subject, personal.until);
        if subjects.is_empty() {
            return None;
        }
        sealed_with(personal, &subjects, self.keys, self.at)
    }

    fn wrote(&mut self, locked: &Locked) {
        self.people.push(locked.subject.clone());
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use skelpy_core::value::personal::DAY;

    #[test]
    fn the_keys_a_thread_holds_are_not_copied_and_are_as_they_were_whatever_the_world_does_with_its_own() {
        let mut keys = Keys::seeded("a world");
        let (anna, bruno, carla) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
        let annas = keys.make(&anna, 1).map(str::to_string);
        let kept = format!("{bruno}@{}", 5 * DAY);
        keys.make(&kept, 2);

        // Held, they are the keys the world has, with no copy made of them, and none of them is to be written.
        let mut held = keys.held();
        assert!(Arc::ptr_eq(&keys.by_subject, &held.by_subject));
        assert!(held.take_fresh().is_empty());
        assert_eq!(keys.take_fresh(), [anna.clone(), kept.clone()]);
        assert_eq!((held.get(&anna), held.from(&kept)), (annas.as_deref(), 2));

        // A key the world makes while they are held is the world's alone, at the cost of that key; and one made by
        // who holds them is theirs alone.
        keys.make(&carla, 3);
        assert!(Arc::ptr_eq(&keys.by_subject, &held.by_subject) && keys.since.len() == 1);
        assert!(held.get(&carla).is_none() && keys.get(&carla).is_some() && keys.from(&carla) == 3);
        let later = format!("{carla}@{}", 9 * DAY);
        assert!(held.make(&later, 3).is_some() && keys.get(&later).is_none());
        assert_eq!(held.take_fresh(), std::slice::from_ref(&later));
        // Every key of the world is found, the one made since among them, and a copy of them has each.
        assert_eq!(keys.subjects(), [anna.as_str(), kept.as_str(), carla.as_str()]);
        assert_eq!(keys.first_sealed().get(carla.as_str()), Some(&3));
        assert_eq!(keys.clone().subjects(), keys.subjects());

        // A key the world lets go of while they are held is still held, and gone for the world, at the cost of that
        // key: no copy of the others is made for it, nor for one made since that is let go of.
        keys.drop_people(&["d".repeat(32)]);
        assert!(Arc::ptr_eq(&keys.by_subject, &held.by_subject) && keys.since.len() == 1);
        keys.expire(5 * DAY);
        assert!(Arc::ptr_eq(&keys.by_subject, &held.by_subject) && keys.since.len() == 2);
        assert!(keys.get(&kept).is_none() && held.get(&kept).is_some());
        assert_eq!((keys.take_gone(), keys.next_day(), held.next_day()), (vec![kept.clone()], None, Some(5 * DAY)));
        assert_eq!((keys.from(&kept), keys.first_sealed().get(bruno.as_str())), (0, None));
        keys.drop_people(std::slice::from_ref(&carla));
        assert!(keys.get(&carla).is_none() && keys.get(&anna) == annas.as_deref());
        assert_eq!(keys.take_gone(), std::slice::from_ref(&carla));
        assert_eq!((keys.subjects(), keys.clone().subjects()), (vec![anna.as_str()], vec![anna.as_str()]));
        assert_eq!(held.subjects(), [anna.as_str(), kept.as_str(), later.as_str()]);

        // One let go of who comes back while they are held has a key made then, and the one held is the old; no key
        // is made for a day that ended, held or not.
        assert!(keys.make(&kept, 2).is_none() && held.get(&kept).is_some());
        keys.drop_people(std::slice::from_ref(&anna));
        assert!(keys.subjects().is_empty() && keys.from(&anna) == 0 && held.from(&anna) == 1);
        assert!(keys.make(&anna, 6).is_some());
        assert_eq!((keys.from(&anna), held.from(&anna), keys.subjects()), (6, 1, vec![anna.as_str()]));
        assert!(Arc::ptr_eq(&keys.by_subject, &held.by_subject));
        assert_eq!((keys.take_gone(), keys.take_fresh()), (vec![anna.clone()], vec![carla.clone(), anna.clone()]));

        // A key brought from elsewhere while they are held, and what is changed or taken of it after; one that is
        // held is changed beside the others, and stays as it was for who holds it.
        keys.adopt(&bruno, &"0".repeat(64), 7);
        let mut changed = keys.from_the_next(3);
        changed.sort_unstable();
        assert_eq!(changed, [anna.clone(), bruno.clone()]);
        assert_eq!((keys.from(&bruno), held.get(&bruno), keys.from(&anna), held.from(&anna)), (4, None, 4, 1));
        assert!(Arc::ptr_eq(&keys.by_subject, &held.by_subject));
        keys.drop_one(&bruno);
        assert!(keys.get(&bruno).is_none() && keys.subjects() == [anna.as_str()]);

        // Held once more while they are held, they are as the world has them now.
        let other = keys.held();
        assert!(Arc::ptr_eq(&other.by_subject, &held.by_subject));
        assert_eq!((other.subjects(), other.from(&anna), other.get(&anna)), (vec![anna.as_str()], 4, keys.get(&anna)));

        // Once no one else holds them, what changed is among the keys again, and nothing is beside them.
        drop((held, other));
        keys.make(&bruno, 9);
        let again = keys.held();
        assert!(keys.since.is_empty() && Arc::ptr_eq(&keys.by_subject, &again.by_subject));
        assert_eq!(again.subjects(), [anna.as_str(), bruno.as_str()]);
        assert_eq!((again.from(&anna), keys.by_subject.len(), again.get(&kept), again.get(&carla)), (4, 2, None, None));
    }

    #[test]
    fn the_keys_of_a_person_are_found_by_their_names_and_those_a_forget_left_by_the_event_each_says() {
        let mut keys = Keys::seeded("a world");
        let (anna, bruno, carla) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
        let day = |person: &str, days: i64| format!("{person}@{}", days * DAY);
        // A person's own key and theirs of each day a value of theirs is kept until, among those of many others.
        keys.make(&anna, 3);
        keys.make(&day(&anna, 5), 4);
        keys.make(&day(&anna, 9), 8);
        keys.make(&bruno, 6);
        keys.make(&day(&carla, 5), 7);
        for other in 0..300 {
            keys.make(&format!("{other:032x}"), 2);
        }
        let mut hers = keys.held_of(&anna);
        hers.sort();
        assert_eq!(hers, [anna.clone(), day(&anna, 5), day(&anna, 9)]);
        assert_eq!(keys.held_of(&carla), [day(&carla, 5)]);
        assert!(keys.held_of(&"d".repeat(32)).is_empty());
        // Those made up to the event of each one's last forget: of anna the seventh, so the key of the ninth day, made
        // for the eighth, is one she was given since, as is every key of hers whether or not she was found again; of
        // bruno the fifth, before his was made.
        for back in [false, true] {
            let mut forgot = Forgotten::default();
            forgot.said(&anna, 7, back);
            forgot.said(&bruno, 5, false);
            forgot.said(&"e".repeat(32), 9, false);
            let mut old = keys.from_before(&forgot);
            old.sort();
            assert_eq!(old, [anna.clone(), day(&anna, 5)]);
        }
        assert!(keys.from_before(&Forgotten::default()).is_empty());
        // A forget lets go of every key of its person, and of no other's.
        keys.take_fresh();
        keys.drop_people(&[anna.clone(), "d".repeat(32)]);
        let mut gone = keys.take_gone();
        gone.sort();
        assert_eq!(gone, [anna.clone(), day(&anna, 5), day(&anna, 9)]);
        assert!(keys.held_of(&anna).is_empty() && keys.subjects().len() == 302);
        // Forgotten by the ninth event, she is made a key by a call that commits nothing, for the tenth: it is none
        // her forget left, whenever she comes back with it.
        keys.make(&anna, 10);
        let mut forgot = Forgotten::default();
        forgot.said(&anna, 9, false);
        assert!(keys.from_before(&forgot).is_empty());
        forgot.said(&anna, 10, false);
        assert_eq!(keys.from_before(&forgot), std::slice::from_ref(&anna), "a key of the forget's own event is");
    }

    #[test]
    fn an_event_sealed_as_it_is_written_is_the_event_sealed_before_it_is_written() {
        use crate::log::find::{caller, person, row, terms, terms_of, whole, wrote};
        use skelpy_core::log::event::{event_from, event_into, event_value, record};
        use skelpy_core::value::codec::decode;

        let id = |byte: u8| Value::Id([byte; 16]);
        let (anna, bruno, carla) = (id(1), id(2), id(3));
        let theirs = |subject: &Value, value: Value, until: Option<i64>| {
            Value::Personal(Arc::new(Personal { subject: subject.clone(), value, until, readers: Vec::new() }))
        };
        let list = |items: Vec<Value>| Value::List(items.into());
        let text = |text: &str| Value::text(text);
        // A person's value: alone, of two people, kept for a time, kept until a day that ended, of no one said, within
        // another's, and already sealed; and a row named by an id that is a person's, beside one named plainly.
        let both = list(vec![anna.clone(), bruno.clone()]);
        let within =
            theirs(&anna, record(vec![("note", text("a move")), ("from", theirs(&carla, text("c3"), None))]), None);
        let mut before = Keys::seeded("a world");
        before.expire(2 * DAY);
        let sealed_before = lock_value(&theirs(&bruno, text("kept from before"), None), &mut before, 4);
        let patch =
            |id: Value| record(vec![("id", id), ("before", Value::None), ("after", theirs(&bruno, text("b2"), None))]);
        let rows =
            |ids: Vec<Value>| record(vec![("k", text("rows")), ("rows", list(ids.into_iter().map(patch).collect()))]);
        let event = event_from(&record(vec![
            ("seq", Value::Int(5)),
            ("time", Value::Int(3 * DAY)),
            ("caller", carla.clone()),
            ("name", text("place_stone")),
            (
                "args",
                list(vec![
                    theirs(&anna, text("d4"), None),
                    theirs(&both, Value::Int(7), None),
                    theirs(&anna, text("for a week"), Some(9 * DAY)),
                    theirs(&anna, text("for a day that ended"), Some(DAY)),
                    theirs(&Value::None, list(vec![theirs(&bruno, text("of no one said"), None)]), None),
                    within,
                    sealed_before,
                    text("plain"),
                ]),
            ),
            ("result", theirs(&carla, Value::Bool(true), None)),
            (
                "writes",
                record(vec![
                    ("stones", rows(vec![id(9), theirs(&anna, id(8), None)])),
                    ("moves", rows(vec![id(7)])),
                    ("score", text("whole")),
                ]),
            ),
        ]));

        // Sealed before it is written, as a checkpoint's values are, and as it is written: the keys made are the same
        // and in the same order, and each reads as the same event.
        let value_sealed = lock_value(&event_value(&event), &mut before, event.seq);
        let mut keys = Keys::seeded("a world");
        keys.expire(2 * DAY);
        assert!(matches!(lock_value(&theirs(&bruno, text("kept from before"), None), &mut keys, 4), Value::Locked(_)));
        let mut sealer = Sealer::new(&mut keys, event.seq);
        let mut bytes = Vec::new();
        event_into(&event, &mut bytes, &mut sealer).expect("bytes");
        let people = std::mem::take(&mut sealer.people);
        let written = decode(&bytes).expect("a value");
        assert_eq!((keys.take_fresh(), keys.subjects()), (before.take_fresh(), before.subjects()));
        let opened = open_value(&written, &keys, event.seq).expect("opened");
        assert_eq!(opened, open_value(&value_sealed, &before, event.seq).expect("opened"));
        // Nothing of a person's is left as it was: what is written holds no person's value but the one no one is
        // said of, which holds another's sealed, and the one whose day ended is forgotten.
        let args = written.field("args").map(Value::items).expect("the arguments");
        assert!(args.iter().take(3).all(|arg| matches!(arg, Value::Locked(_))));
        assert_eq!(args.get(3), Some(&Value::Forgotten));
        assert!(
            matches!(args.get(4), Some(Value::Personal(of_no_one)) if !of_no_one.value.any(&|v| matches!(v, Value::Personal(_))))
        );
        assert!(!written.any(&|held| matches!(held, Value::Text(text) if &**text == "d4" || &**text == "c3")));
        assert_eq!(event_from(&opened).args.items().get(5), event.args.items().get(5), "another's within one's");
        // Another's within one's is sealed with the other's key inside it: once that key is gone, it is forgotten where
        // it is, and what is around it still reads.
        let mut without = keys.clone();
        without.drop_people(&[carla.key()]);
        let around = open_value(&written, &without, event.seq).expect("opened");
        let note = |around: &Value| match around.field("args").map(Value::items).and_then(|args| args.get(5).cloned()) {
            Some(Value::Personal(annas)) => (annas.value.field("note").cloned(), annas.value.field("from").cloned()),
            other => panic!("anna's note, not {other:?}"),
        };
        assert_eq!(note(&around), (Some(text("a move")), Some(Value::Forgotten)));

        // What finds it, from what it held as it was written, is what its frame says: whoever's sealed values it
        // holds, not the one within another's, and the row whose id is a person's by its name whole.
        let found = terms(Some(&event.caller), &people, Some(&event.writes));
        assert_eq!(found, terms_of(&written));
        assert_eq!(found, terms_of(&value_sealed));
        let has = |hash: u64| found.binary_search(&hash).is_ok();
        assert!(has(caller(&carla.key())) && has(person(&anna.key())) && has(person(&bruno.key())));
        assert!(has(person(&carla.key())), "what it gave back is the caller's");
        assert!(has(row("stones", &id(9).key())) && has(whole("stones")) && !has(row("stones", &id(8).key())));
        assert!(has(row("moves", &id(7).key())) && !has(whole("moves")) && has(whole("score")) && has(wrote("score")));
    }
}
