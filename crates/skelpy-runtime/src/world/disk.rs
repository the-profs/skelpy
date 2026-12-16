//! A world kept on disk (docs/design/storage.md, "The store of the Rust build"): opened from its store, or from a log
//! of the first build, which is taken over into one; each commit's event appended to the store and made durable before
//! the commit is answered, each person's value in it sealed with their key, which is on disk before the event is; and
//! a forget, which writes again the events it cleared where they are, and deletes its people's keys once the log holds
//! it.

use super::journal::{events_of, readable};
use super::{Ids, World};
use crate::log::keyfile::{KeyFile, read_forgets, write_forgets};
use crate::log::keys::lock_value;
use crate::log::store::{Reading, Store, Trouble};
use crate::log::takeover::{key_bytes, take_over};
use skelpy_core::check::program::Program;
use skelpy_core::check::schema::schema_header;
use skelpy_core::log::event::{Event, LOG_FORMAT, event_value, record};
use skelpy_core::value::{Rec, Value, hex};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a world keeps its log, and how much of it is there.
pub(crate) struct Disk {
    path: PathBuf,
    store: Store,
    keys: KeyFile,
    // The people of the devices, as the root holds them, which the server writes.
    accounts: Value,
    // How many of the world's events are on disk.
    durable: usize,
}

fn trouble(path: &Path) -> impl Fn(Trouble) -> String + '_ {
    move |err| format!("{}: {err}", path.display())
}

fn io_trouble(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |err| format!("{}: {err}", path.display())
}

impl World {
    /// A world on its log at a path: a store, made when there is none, or a log of the first build, taken over into one;
    /// with identities handed out as `ids` says.
    ///
    /// # Errors
    /// When the log is damaged, is of a newer format, holds what the program would lose, or the disk refuses.
    ///
    /// # Panics
    /// When the system gives no randomness, of which a new log's salt is made.
    pub fn open(prog: &Arc<Program>, path: &Path, ids: Ids) -> Result<World, Vec<String>> {
        take_over(path).map_err(|why| vec![why])?;
        let mut world = World::new(prog.clone(), ids);
        if !path.exists() {
            let mut salt = [0u8; 16];
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut salt)
                .expect("the system's randomness");
            let accounts = Value::Rec(Arc::new(Rec::default()));
            let root = world.log_root(&hex(&salt), &accounts);
            let store = Store::create(path, &root).map_err(|err| vec![trouble(path)(err)])?;
            let keys = KeyFile::open(&path.join("keys")).map_err(|err| vec![io_trouble(path)(err)])?;
            world.disk = Some(Disk { path: path.to_path_buf(), store, keys, accounts, durable: 0 });
            return Ok(world);
        }
        let (store, opened) = Store::open(path, Reading::Whole).map_err(|err| vec![trouble(path)(err)])?;
        readable(prog, &opened.root)?;
        let mut keys = KeyFile::open(&path.join("keys")).map_err(|err| vec![io_trouble(path)(err)])?;
        let events = events_of(prog, &opened.frames, keys.keys())?;
        // A forget the log holds whose keys were not deleted, as when the process stopped between the two, deletes them
        // now; one the log does not hold was never answered, and its people keep their keys.
        let last = events.iter().map(|event| event.seq).max().unwrap_or(0);
        let forgets = read_forgets(&path.join("forgets")).map_err(|err| vec![io_trouble(path)(err)])?;
        if !forgets.is_empty() {
            let held: Vec<&str> =
                forgets.iter().filter(|(_, seq)| *seq <= last).map(|(subject, _)| subject.as_str()).collect();
            let subjects = people_keys(&keys, &held);
            let subjects: Vec<&str> = subjects.iter().map(String::as_str).collect();
            keys.delete(&subjects).map_err(|err| vec![io_trouble(path)(err)])?;
            write_forgets(&path.join("forgets"), &[]).map_err(|err| vec![io_trouble(path)(err)])?;
        }
        world.keys = keys.keys().clone();
        world.read_whole(&opened.root, events)?;
        let accounts = opened.root.field("accounts").cloned().unwrap_or_else(|| Value::Rec(Arc::new(Rec::default())));
        let durable = world.st.log.len();
        let salt = match opened.root.field("salt") {
            Some(Value::Text(salt)) => salt.to_string(),
            _ => String::new(),
        };
        // A gate the log did not know is new to the program, and the root says its identity from now on.
        let known = super::journal::root_of(&opened.root).gates;
        let gates_new = world.st.gates.iter().any(|(name, _)| !known.iter().any(|(held, _)| **held == **name));
        world.disk = Some(Disk { path: path.to_path_buf(), store, keys, accounts, durable });
        if gates_new {
            let root =
                world.log_root(&salt, &world.disk.as_ref().map(|disk| disk.accounts.clone()).unwrap_or_default());
            world.write_root(&root).map_err(|why| vec![why])?;
        }
        Ok(world)
    }

    // The root of the log: its form, its salt, the records it holds, where it stands, and the people the server knows.
    fn log_root(&self, salt: &str, accounts: &Value) -> Value {
        let header: Vec<Value> = schema_header(&self.prog)
            .iter()
            .map(|item| {
                record(vec![
                    ("name", Value::text(item.name.as_str())),
                    ("version", Value::Int(item.version)),
                    ("hash", Value::text(item.hash.as_str())),
                    (
                        "fields",
                        Value::List(item.fields.iter().flatten().map(|field| Value::text(field.as_str())).collect()),
                    ),
                ])
            })
            .collect();
        let mut forgotten: Vec<&String> = self.st.forget_done.iter().collect();
        forgotten.sort_unstable();
        record(vec![
            ("k", Value::text("skelpy-log")),
            ("salt", Value::text(salt)),
            ("format", Value::Int(LOG_FORMAT)),
            ("header", Value::List(header.into())),
            ("next", Value::Int(i64::from(self.next_id))),
            ("seq", Value::Int(self.st.seq)),
            ("time", Value::Int(self.st.time)),
            ("accounts", accounts.clone()),
            (
                "gates",
                Value::Rec(Arc::new(Rec::sorted(
                    self.st.gates.iter().map(|(name, id)| (name.clone(), id.clone())).collect(),
                ))),
            ),
            ("events", Value::List(Vec::new().into())),
            ("forgotten", Value::List(forgotten.into_iter().map(|key| Value::text(key.as_str())).collect())),
        ])
    }

    fn write_root(&mut self, root: &Value) -> Result<(), String> {
        let Some(disk) = &mut self.disk else { return Ok(()) };
        disk.store.write_root(root).map_err(trouble(&disk.path))
    }

    /// What was committed, on disk before it is answered. A log that cannot be written takes no more commits.
    pub(crate) fn persist(&mut self) {
        if let Err(why) = self.save() {
            self.server_log(format!("the log could not be written: {why}"));
            self.disk_failed = Some(why);
        }
    }

    // The events this world committed since it last wrote, on disk: the keys of the people in them first, then the
    /// events, sealed; for a forget among them, the events it cleared written again, and its people's keys deleted once
    /// the log holds it.
    fn save(&mut self) -> Result<(), String> {
        let forgetting = std::mem::take(&mut self.forgetting);
        let redacted = std::mem::take(&mut self.redacted);
        let Some(disk) = &self.disk else { return Ok(()) };
        if disk.durable >= self.st.log.len() && redacted.is_empty() {
            return Ok(());
        }
        let fresh: Vec<Event> = self.st.log[disk.durable..].to_vec();
        let frames: Vec<Value> = fresh.iter().map(|event| lock_value(&event_value(event), &mut self.keys)).collect();
        let cleared: Vec<(u64, Value)> = redacted
            .iter()
            .filter_map(|seq| {
                let at = self.st.log.binary_search_by_key(seq, |event| event.seq).ok()?;
                Some((u64::try_from(*seq).ok()?, event_value(&self.st.log[at])))
            })
            .collect();
        let cleared: Vec<(u64, Value)> =
            cleared.into_iter().map(|(seq, value)| (seq, lock_value(&value, &mut self.keys))).collect();
        let last = fresh.last().map_or(self.st.seq, |event| event.seq);
        let Some(disk) = &mut self.disk else { return Ok(()) };
        let path = disk.path.clone();
        // A key is on disk before any event sealed with it, so an event that is durable always opens.
        for subject in self.keys.subjects() {
            if let Some(key) = self.keys.get(subject).and_then(key_bytes) {
                disk.keys.insert(subject, &key).map_err(io_trouble(&path))?;
            }
        }
        disk.keys.sync().map_err(io_trouble(&path))?;
        // The people a forget clears, said before the log holds it, so a crash between the two is finished when the log
        // opens.
        if !forgetting.is_empty() {
            let planned: Vec<(String, i64)> = forgetting.iter().map(|subject| (subject.clone(), last)).collect();
            write_forgets(&path.join("forgets"), &planned).map_err(io_trouble(&path))?;
        }
        if !cleared.is_empty() {
            let seqs: Vec<u64> = cleared.iter().map(|(seq, _)| *seq).collect();
            disk.store
                .rewrite(&seqs, &mut |old| {
                    let seq = old.field("seq").and_then(|seq| match seq {
                        Value::Int(seq) => u64::try_from(*seq).ok(),
                        _ => None,
                    });
                    cleared.iter().find(|(at, _)| Some(*at) == seq).map_or(old, |(_, value)| value.clone())
                })
                .map_err(trouble(&path))?;
        }
        disk.store.append(&frames).map_err(trouble(&path))?;
        disk.store.sync().map_err(trouble(&path))?;
        disk.durable = self.st.log.len();
        // The keys the world let go of, a forget's people's and those of the days a value was kept for that ended, are
        // deleted once the log holds what cleared them.
        let gone: Vec<String> = disk
            .keys
            .keys()
            .subjects()
            .into_iter()
            .filter(|subject| self.keys.get(subject).is_none())
            .map(str::to_string)
            .collect();
        if !gone.is_empty() {
            let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
            disk.keys.delete(&gone).map_err(io_trouble(&path))?;
        }
        if !forgetting.is_empty() {
            write_forgets(&path.join("forgets"), &[]).map_err(io_trouble(&path))?;
            let salt = match disk.store_salt() {
                Some(salt) => hex(&salt),
                None => String::new(),
            };
            let accounts = disk.accounts.clone();
            let root = self.log_root(&salt, &accounts);
            self.write_root(&root)?;
        }
        Ok(())
    }
}

impl Disk {
    fn store_salt(&self) -> Option<Vec<u8>> {
        self.store.salt().map(<[u8]>::to_vec)
    }
}

// The subjects of the keys of these people: each person's own, and each of a value they keep for a time.
fn people_keys(keys: &KeyFile, people: &[&str]) -> Vec<String> {
    keys.keys()
        .subjects()
        .into_iter()
        .filter(|subject| people.contains(&subject.split('@').next().unwrap_or(subject)))
        .map(str::to_string)
        .collect()
}
