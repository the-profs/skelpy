//! The people's keys (docs/spec/log.md, "The keys", and "A person's value"): each person's value in the log is sealed
//! with AES-256-GCM under a key made from their key, so deleting the key, as `forget` does, leaves the value unreadable
//! in the log and in every copy of it.

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use skelpy_core::hash::Sha256;
use skelpy_core::log::sqlite::{Database, Unread};
use skelpy_core::map::Map;
use skelpy_core::value::{Locked, Personal, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The keys of the people of a log, each as 64 small hex digits, by its subject: the 32 small hex digits of a
/// person's `Id`, or, for a value the program keeps for a time, those digits, `@`, and the end of its day.
#[derive(Default)]
pub struct Keys {
    by_subject: HashMap<String, String>,
    // The name of a world that is the same on every machine, whose keys are made from it.
    origin: Option<String>,
    // The subjects whose keys were made since they were last taken, which a store writes before the events sealed
    // with them.
    fresh: Vec<String>,
    // The subjects whose keys were let go of since they were last taken, which a store deletes once the log holds what
    // cleared them.
    gone: Vec<String>,
    // The key AES-256 takes for each subject, worked out once: a log holds many values of one person, each sealed or
    // opened with it. A key deleted takes its own away.
    sealers: Mutex<Map<String, Arc<LessSafeKey>>>,
}

impl Clone for Keys {
    fn clone(&self) -> Keys {
        Keys {
            by_subject: self.by_subject.clone(),
            origin: self.origin.clone(),
            fresh: self.fresh.clone(),
            gone: self.gone.clone(),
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
                keys.adopt(subject, key);
            }
        }
        Ok(keys)
    }

    /// The key of a subject.
    #[must_use]
    pub fn get(&self, subject: &str) -> Option<&str> {
        self.by_subject.get(subject).map(String::as_str)
    }

    /// The key of a subject, made from the system's randomness when it has none.
    ///
    /// # Panics
    /// When the system gives no randomness, which leaves nothing to seal a person's value with.
    pub fn make(&mut self, subject: &str) -> &str {
        if !self.by_subject.contains_key(subject) {
            self.fresh.push(subject.to_string());
        }
        let origin = self.origin.as_deref();
        self.by_subject.entry(subject.to_string()).or_insert_with(|| {
            if let Some(origin) = origin {
                let digest = ring::digest::digest(&ring::digest::SHA256, format!("{origin}:{subject}").as_bytes());
                return skelpy_core::value::hex(digest.as_ref());
            }
            let mut bytes = [0u8; 32];
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
                .expect("the system's randomness");
            skelpy_core::value::hex(&bytes)
        })
    }

    /// The keys of people forgotten deleted, with the keys of their values kept for a time.
    pub fn drop_people(&mut self, people: &[String]) {
        self.let_go(|subject| {
            let person = subject.split_once('@').map_or(subject, |(person, _)| person);
            people.iter().any(|gone| gone == person)
        });
    }

    /// The keys of the days that ended by `now` deleted: what the program kept for a time with them is gone.
    pub fn expire(&mut self, now: i64) {
        self.let_go(|subject| {
            subject.split_once('@').is_some_and(|(_, day)| day.parse::<i64>().is_ok_and(|day| day <= now))
        });
    }

    // The keys of the subjects that go deleted, with what was worked out of them, and kept to be deleted on disk.
    fn let_go(&mut self, goes: impl Fn(&str) -> bool) {
        let sealers = self.sealers.get_mut().unwrap_or_else(PoisonError::into_inner);
        let gone = &mut self.gone;
        self.by_subject.retain(|subject, _| {
            if goes(subject) {
                sealers.remove(subject.as_str());
                gone.push(subject.clone());
                false
            } else {
                true
            }
        });
    }

    /// The subjects whose keys were let go of since this was last asked, each once.
    pub fn take_gone(&mut self) -> Vec<String> {
        std::mem::take(&mut self.gone)
    }

    /// The subjects whose keys were made since this was last asked, each once.
    pub fn take_fresh(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fresh)
    }

    /// A key brought from elsewhere, kept unless the subject has one.
    pub fn adopt(&mut self, subject: &str, key: &str) {
        self.by_subject.entry(subject.to_string()).or_insert_with(|| key.to_string());
    }

    /// The subjects that have a key, in their order.
    #[must_use]
    pub fn subjects(&self) -> Vec<&str> {
        let mut subjects: Vec<&str> = self.by_subject.keys().map(String::as_str).collect();
        subjects.sort_unstable();
        subjects
    }

    // The key AES-256 takes for a subject: the SHA-256 of `skelpy personal value`, a byte 0, and the key's bytes.
    fn sealing(&self, subject: &str) -> Option<Arc<LessSafeKey>> {
        let mut sealers = self.sealers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sealer) = sealers.get(subject) {
            return Some(sealer.clone());
        }
        let key = self.get(subject)?;
        let bytes: Option<Vec<u8>> =
            (0..key.len()).step_by(2).map(|at| u8::from_str_radix(key.get(at..at + 2)?, 16).ok()).collect();
        let mut hash = Sha256::new();
        hash.update(b"skelpy personal value\0");
        hash.update(bytes?);
        let unbound = UnboundKey::new(&AES_256_GCM, &hash.finish()).ok()?;
        let sealer = Arc::new(LessSafeKey::new(unbound));
        sealers.insert(subject.to_string(), sealer.clone());
        Some(sealer)
    }
}

/// The subject of a person's value: the hex of whose it is, and, for one kept for a time, `@` and the end of its day.
#[must_use]
pub fn subject_of(whose: &Value, until: Option<i64>) -> Option<String> {
    let Value::Id(_) = whose else { return None };
    Some(match until {
        Some(day) => format!("{}@{day}", whose.key()),
        None => whose.key(),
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

/// A value as the log writes it to disk: each person's value sealed with their key, made when they have none, by AES-256
/// in GCM with a random nonce and the subject as what it binds, its bytes the nonce, the tag, and what is sealed.
///
/// # Panics
/// When the system gives no randomness, without which nothing is sealed.
pub fn lock_value(value: &Value, keys: &mut Keys) -> Value {
    match value {
        Value::Personal(personal) => {
            let Some(subject) = subject_of(&personal.subject, personal.until) else { return value.clone() };
            keys.make(&subject);
            let Some(key) = keys.sealing(&subject) else { return value.clone() };
            let nonce = nonce();
            let Ok(mut held) = skelpy_core::value::codec::encode(&personal.value) else { return value.clone() };
            let Ok(tag) = key.seal_in_place_separate_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(subject.as_bytes()),
                &mut held,
            ) else {
                return value.clone();
            };
            let mut sealed = nonce.to_vec();
            sealed.extend_from_slice(tag.as_ref());
            sealed.extend_from_slice(&held);
            Value::Locked(Arc::new(Locked { subject: personal.subject.clone(), sealed, until: personal.until }))
        }
        Value::List(_) | Value::Rec(_) | Value::Some(_) => {
            value.clone().map_children(&mut |child| lock_value(&child, keys))
        }
        other => other.clone(),
    }
}

/// A value as the log reads it from disk: each sealed value opened with its subject's key, and one whose key is gone
/// read as `forgotten`.
///
/// # Errors
/// When a sealed value does not open with the key it names, which this log did not write.
pub fn open_value(value: &Value, keys: &Keys) -> Result<Value, Sealed> {
    match value {
        Value::Locked(locked) => {
            let subject = subject_of(&locked.subject, locked.until);
            let key = subject.as_deref().and_then(|subject| keys.sealing(subject));
            let (Some(subject), Some(key)) = (subject, key) else { return Ok(Value::Forgotten) };
            if locked.sealed.len() < 28 {
                return Ok(Value::Forgotten);
            }
            let refused = || Sealed("a person's value in the log does not open with their key".into());
            // The bytes are the nonce, the tag, and what is sealed; the cipher takes what is sealed and the tag after it.
            let nonce = Nonce::try_assume_unique_for_key(&locked.sealed[..12]).map_err(|_| refused())?;
            let mut held: Vec<u8> = locked.sealed[28..].iter().chain(&locked.sealed[12..28]).copied().collect();
            let opened = key.open_in_place(nonce, Aad::from(subject.as_bytes()), &mut held).map_err(|_| refused())?;
            let inner = skelpy_core::value::codec::decode(opened).map_err(|_| refused())?;
            Ok(Value::Personal(Arc::new(Personal {
                subject: locked.subject.clone(),
                value: inner,
                until: locked.until,
                readers: Vec::new(),
            })))
        }
        Value::List(_) | Value::Rec(_) | Value::Some(_) | Value::Personal(_) => {
            let mut failed = None;
            let opened = value.clone().map_children(&mut |child| match open_value(&child, keys) {
                Ok(opened) => opened,
                Err(err) => {
                    failed.get_or_insert(err);
                    child
                }
            });
            failed.map_or(Ok(opened), Err)
        }
        other => Ok(other.clone()),
    }
}
