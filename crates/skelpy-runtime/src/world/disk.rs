//! A world kept on disk (docs/design/storage.md, "The store of the Rust build"): opened from its store, or from a log
//! of the first build, which is taken over into one; each commit's event appended to the store and made durable before
//! the commit is answered, each person's value in it sealed with their key, which is on disk before the event is; and
//! a forget, which writes again the events it cleared where they are, and deletes its people's keys once the log holds
//! it.

use super::checkpoint::renamed;
use super::journal::{events_of, readable};
use super::{Ids, World};
use crate::log::keyfile::{KeyFile, read_forgets, write_forgets};
use crate::log::keys::{Sealed, lock_value, open_value, opens_personal};
use crate::log::lock::{Held, Lock};
use crate::log::store::{Checkpoint, Reading, Store, Trouble};
use crate::log::takeover::{key_bytes, take_over};
use skelpy_core::check::program::Program;
use skelpy_core::check::schema::schema_header;
use skelpy_core::log::checkpoint::{checkpoint_of, checkpoint_value};
use skelpy_core::log::event::{Event, LOG_FORMAT, STORE_FORMAT, event_from, event_value, record};
use skelpy_core::log::rename::rename_event;
use skelpy_core::value::codec;
use skelpy_core::value::personal::redact;
use skelpy_core::value::{Rec, Value, hex};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a world keeps its log, and how much of it is there.
pub(crate) struct Disk {
    path: PathBuf,
    // The log's one writer: this process, until the world is dropped.
    lock: Lock,
    store: Store,
    keys: KeyFile,
    // How many of the world's events are on disk.
    durable: usize,
    // Whether every key the world holds was written, after which only the keys made since are.
    keys_written: bool,
    // A checkpoint is written once this many events and as many bytes as the last checkpoint came after it, so a large
    // state is not written again for each few small events, and opening reads at most about twice the state.
    every: usize,
    since: usize,
    grown: u64,
    last_checkpoint: u64,
    // What each checkpoint this world wrote stands for, the oldest first: the world lets go of the events before the
    // last of them that is at least `kept_events` events old, so a server that runs long holds in memory the events
    // since about then and not every event since it started, and a window that comes back after a moment, or a call
    // made again, still finds what it missed in memory.
    written: std::collections::VecDeque<super::checkpoint::Base>,
    kept_events: i64,
}

/// The events after which a store takes a checkpoint, unless a world says otherwise.
const CHECKPOINT_EVERY: usize = 1000;

/// How many of the last events a world on its store keeps in memory at least, when it lets go of those before, unless
/// a world says otherwise: a window that comes back within them is sent what it missed, and not its screen whole.
const KEPT_EVENTS: i64 = 10_000;

// The bytes of the files under a folder.
fn bytes_under(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|entry| {
                let path = entry.path();
                if path.is_dir() { bytes_under(&path) } else { entry.metadata().map_or(0, |meta| meta.len()) }
            })
            .sum()
    })
}

// The process a log's holder names.
fn holder_pid(said: Option<&str>) -> Option<String> {
    match skelpy_core::value::json::parse_json(said?)? {
        skelpy_core::value::json::Json::Object(fields) => {
            fields.into_iter().find(|(name, _)| name == "pid").map(|(_, pid)| pid.line())
        }
        _ => None,
    }
}

// The log's lock, taken: a log another process holds is not opened, and says which process that is.
fn locked(path: &Path) -> Result<Lock, Vec<String>> {
    Lock::take(path).map_err(|held| match held {
        Held::By(said) => {
            let pid = holder_pid(said.as_deref());
            match pid {
                Some(pid) => vec![format!("{} is open in process {pid}", path.display())],
                None => vec![format!("{} is open in another process", path.display())],
            }
        }
        Held::Io(err) => vec![io_trouble(path)(err)],
    })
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
        World::open_as(prog, path, World::new(prog.clone(), ids))
    }

    /// A world that is a node of a cluster, on its log, as `open` opens one.
    ///
    /// # Errors
    /// As `open`.
    pub fn open_node(
        prog: &Arc<Program>,
        path: &Path,
        ids: Ids,
        placed: Arc<crate::cluster::Placed>,
    ) -> Result<World, Vec<String>> {
        World::open_as(prog, path, World::on_node(prog.clone(), ids, placed, None, None))
    }

    // A world, as it starts, on its log.
    fn open_as(prog: &Arc<Program>, path: &Path, made: World) -> Result<World, Vec<String>> {
        take_over(path).map_err(|why| vec![why])?;
        let mut world = made;
        if !path.exists() {
            let mut salt = [0u8; 16];
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut salt)
                .expect("the system's randomness");
            let root = world.log_root(&hex(&salt));
            let store = Store::create(path, &root).map_err(|err| vec![trouble(path)(err)])?;
            let lock = locked(path)?;
            let keys = KeyFile::open(&path.join("keys")).map_err(|err| vec![io_trouble(path)(err)])?;
            world.disk = Some(Disk::new(path, lock, store, keys, 0));
            return Ok(world);
        }
        let lock = locked(path)?;
        let (store, mut opened) = Store::open(path, Reading::FromCheckpoint).map_err(|err| vec![trouble(path)(err)])?;
        readable(prog, &opened.root)?;
        let mut keys = KeyFile::open(&path.join("keys")).map_err(|err| vec![io_trouble(path)(err)])?;
        // The last checkpoint stands for the events before it; one that does not read is passed over for the one before
        // it, of `checkpoints/` and then of the archive, and with none the log is read whole: none is ever needed to be
        // right, but in a log whose archive no longer holds every event, where one is, and where events were removed
        // after one, it is not read from.
        let fits = |checkpoint: &Checkpoint| {
            let value = open_value(&checkpoint.value, keys.keys()).ok()?;
            checkpoint_of(&value).filter(|start| u64::try_from(start.seq).ok() == Some(checkpoint.seq))
        };
        let removed_after = |store: &Store, seq: u64| store.archive().is_some_and(|archive| archive.removed_after(seq));
        let first = opened.checkpoint.as_ref().filter(|one| !removed_after(&store, one.seq)).and_then(&fits);
        let (store, start) = match first {
            Some(start) => (store, Some(renamed(prog, &start))),
            None if opened.checkpoint.is_none() && store.archive().is_none() => (store, None),
            None => {
                let found = store
                    .checkpoints()
                    .map_err(|err| vec![trouble(path)(err)])?
                    .into_iter()
                    .filter(|one| !removed_after(&store, one.seq))
                    .find_map(|one| fits(&one).map(|start| (one.n, start)));
                let removed = store.archive().is_some_and(crate::log::archive::Archive::removed_any);
                drop(store);
                match found {
                    Some((n, start)) => {
                        let (store, after) =
                            Store::open(path, Reading::After(n)).map_err(|err| vec![trouble(path)(err)])?;
                        opened = after;
                        (store, Some(renamed(prog, &start)))
                    }
                    None if removed => {
                        return Err(vec![format!(
                            "{}: no checkpoint of the log reads, and its archive no longer holds every event, as the program keeps them for a time: put back a copy with skelpy restore",
                            path.display()
                        )]);
                    }
                    None => {
                        let (store, whole) =
                            Store::open(path, Reading::Whole).map_err(|err| vec![trouble(path)(err)])?;
                        opened = whole;
                        (store, None)
                    }
                }
            }
        };
        // A root a stop did not write after the archive's last records seals them now.
        let unsealed = store.archive().is_some_and(|archive| {
            let counted = opened
                .root
                .field("archive")
                .and_then(|anchor| match anchor.field("records") {
                    Some(Value::Int(count)) => usize::try_from(*count).ok(),
                    _ => None,
                })
                .unwrap_or(0);
            archive.head().0 != counted
        });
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
        world.read_whole(&opened.root, start.as_ref(), events)?;
        // The people of the devices, as the root holds them.
        if let Some(Value::Rec(accounts)) = opened.root.field("accounts") {
            world.devices.accounts = accounts.iter().map(|(key, id)| (key.to_string(), id.clone())).collect();
        }
        let durable = world.st.log.len();
        let salt = match opened.root.field("salt") {
            Some(Value::Text(salt)) => salt.to_string(),
            _ => String::new(),
        };
        // A gate the log did not know is new to the program, and the root says its identity from now on.
        let known = super::journal::root_of(&opened.root).gates;
        let gates_new = world.st.gates.iter().any(|(name, _)| !known.iter().any(|(held, _)| **held == **name));
        world.disk = Some(Disk::new(path, lock, store, keys, durable));
        if gates_new || unsealed {
            let root = world.log_root(&salt);
            world.write_root(&root).map_err(|why| vec![why])?;
        }
        Ok(world)
    }

    // The root of the log: its form, its salt, the records it holds, where it stands, and the people the server knows.
    fn log_root(&self, salt: &str) -> Value {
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
        // A store with an archive is of the format that has one, and its root seals the archive's chain.
        let archive = self.disk.as_ref().and_then(|disk| disk.store.archive());
        let format = if archive.is_some() { LOG_FORMAT } else { STORE_FORMAT };
        let mut fields = vec![
            ("k", Value::text("skelpy-log")),
            ("salt", Value::text(salt)),
            ("format", Value::Int(format)),
            ("header", Value::List(header.into())),
            ("next", Value::Int(i64::from(self.next_id))),
            ("seq", Value::Int(self.st.seq)),
            ("time", Value::Int(self.st.time)),
            ("accounts", self.accounts_value()),
            (
                "gates",
                Value::Rec(Rec::sorted(self.st.gates.iter().map(|(name, id)| (name.clone(), id.clone())).collect())),
            ),
            ("events", Value::List(Vec::new().into())),
            ("forgotten", Value::List(forgotten.into_iter().map(|key| Value::text(key.as_str())).collect())),
        ];
        if let Some(archive) = archive {
            fields.push(("archive", archive.anchor()));
        }
        record(fields)
    }

    /// The people of the devices written with the log, which the next server that opens it knows: a device that came or
    /// went is said in the root, whole. A root that cannot be written is said, and the log takes no more commits.
    pub(crate) fn save_accounts(&mut self) {
        let Some(disk) = &self.disk else { return };
        let salt = disk.store_salt().map(|salt| hex(&salt)).unwrap_or_default();
        let root = self.log_root(&salt);
        if let Err(why) = self.write_root(&root) {
            self.server_log(format!("the log could not be written: {why}"));
            self.disk_failed = Some(why);
        }
    }

    fn write_root(&mut self, root: &Value) -> Result<(), String> {
        let Some(disk) = &mut self.disk else { return Ok(()) };
        disk.store.write_root(root).map_err(trouble(&disk.path))
    }

    /// The log let go of, once what was committed is on disk, as a server does that hands it to a new version: the world
    /// goes on in memory, and commits nothing it can keep until the log is opened again.
    pub fn close_log(&mut self) {
        let holding = std::mem::replace(&mut self.holding, false);
        self.persist();
        self.holding = holding;
        self.disk = None;
    }

    /// The log opened again by the world that let go of it, when the new version it was handed to could not open it:
    /// it is as the world left it.
    ///
    /// # Errors
    /// When another process holds it, or the disk refuses.
    pub fn reopen_log(&mut self, path: &Path) -> Result<(), Vec<String>> {
        let lock = locked(path)?;
        let (store, _) = Store::open(path, Reading::FromCheckpoint).map_err(|err| vec![trouble(path)(err)])?;
        let keys = KeyFile::open(&path.join("keys")).map_err(|err| vec![io_trouble(path)(err)])?;
        let mut disk = Disk::new(path, lock, store, keys, self.st.log.len());
        // Every key the world holds was written before it let go.
        disk.keys_written = true;
        self.disk = Some(disk);
        Ok(())
    }

    /// What the holder of the log says of itself, as JSON, for another process that wants the log: its process, and
    /// for a server, where its operator's route answers and the port on which it gives the log to a new version.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn announce(&self, json: &str) -> Result<(), String> {
        let Some(disk) = &self.disk else { return Ok(()) };
        disk.lock.announce(json).map_err(|err| io_trouble(&disk.path)(err))
    }

    /// A copy of the log, as it is at its last commit, at a path: in a folder that is there, under the log's own name;
    /// a log that is there is replaced, and anything else that is there is not. What it holds, in bytes, and where.
    ///
    /// # Errors
    /// When the world keeps no log, the path is the log itself or what another process writes, holds something that
    /// is not a log, or the disk refuses.
    pub fn copy_log(&self, dest: &str) -> Result<(u64, String), String> {
        let Some(disk) = &self.disk else { return Err("no log is kept".into()) };
        let given = Path::new(dest);
        let to = match (given.is_dir() && !given.join("root").is_file(), disk.path.file_name()) {
            (true, Some(name)) => given.join(name),
            _ => given.to_path_buf(),
        };
        let shown = to.display().to_string();
        let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
        if same(&to, &disk.path) {
            return Err(format!("{shown} is the log itself"));
        }
        if to.exists() {
            if !to.join("root").is_file() {
                return Err(format!("{shown} is there and is not a log; a copy does not replace it"));
            }
            // A live log is not replaced behind the back of the process that writes it.
            match Lock::take(&to) {
                Ok(lock) => drop(lock),
                Err(Held::By(said)) => {
                    let pid = holder_pid(said.as_deref()).unwrap_or_else(|| "another".into());
                    return Err(format!(
                        "{shown} is the log that process {pid} is writing; a copy does not replace it"
                    ));
                }
                Err(Held::Io(err)) => return Err(io_trouble(&to)(err)),
            }
        }
        let made = to
            .with_file_name(format!("{}.copy", to.file_name().map(|name| name.to_string_lossy()).unwrap_or_default()));
        if made.exists() {
            std::fs::remove_dir_all(&made).map_err(io_trouble(&made))?;
        }
        disk.store.copy_to(&made).map_err(trouble(&made))?;
        if to.exists() {
            std::fs::remove_dir_all(&to).map_err(io_trouble(&to))?;
        }
        std::fs::rename(&made, &to).map_err(io_trouble(&to))?;
        Ok((bytes_under(&to), shown))
    }

    /// The commits of a server's turn held in memory until `write_held` writes them, so they share one wait for the
    /// disk; the server answers none of them before.
    pub fn hold_commits(&mut self) {
        self.holding = true;
    }

    /// The commits held since the last turn, on disk at once, with one wait for the disk; then a checkpoint, when one is
    /// due, and what they sent, which goes out once they are on disk.
    ///
    /// # Errors
    /// When the log could not be written: it takes no more commits, and none of those held may be answered.
    pub fn write_held(&mut self) -> Result<(), String> {
        let holding = std::mem::replace(&mut self.holding, false);
        self.persist();
        let written = if let Some(why) = &self.disk_failed {
            Err(why.clone())
        } else {
            self.maybe_checkpoint();
            if self.delivery.auto
                && let Err(thrown) = self.deliver_crossings()
            {
                self.server_log(thrown.said().to_string());
            }
            Ok(())
        };
        self.holding = holding;
        written
    }

    /// What was committed, on disk before it is answered. A log that cannot be written takes no more commits.
    pub(crate) fn persist(&mut self) {
        if self.holding {
            return;
        }
        if let Err(why) = self.save() {
            self.server_log(format!("the log could not be written: {why}"));
            self.disk_failed = Some(why);
        }
    }

    // Of a program that says how long its log is kept, the archive's segments that held a forgotten person's events, once
    // old enough, lose the events that now hold nothing of a person's: whether the archive changed.
    fn prune_forgotten(&mut self, seqs: &[u64]) -> Result<bool, Trouble> {
        let (Some(keep), false) = (self.prog.log_keep, seqs.is_empty()) else { return Ok(false) };
        let now = self.st.now();
        let World { disk, keys, .. } = self;
        let Some(disk) = disk else { return Ok(false) };
        disk.store.remove_old(now.saturating_sub(keep), Some(seqs), &mut |frame| !opens_personal(frame, keys, now))
    }

    // The events this world committed since it last wrote, on disk: the keys of the people in them first, then the
    /// events, sealed; for a forget among them, the events it cleared written again, and its people's keys deleted once
    /// the log holds it.
    fn save(&mut self) -> Result<(), String> {
        let forgetting = std::mem::take(&mut self.forgetting);
        let redacted = std::mem::take(&mut self.redacted);
        let redacted_base = std::mem::take(&mut self.redacted_base);
        let Some(disk) = &self.disk else { return Ok(()) };
        if disk.durable >= self.st.log.len() && redacted.is_empty() && redacted_base.is_empty() {
            return Ok(());
        }
        // An event the archive holds is not written again: the person's key, deleted, is what clears it there, and the
        // chain that seals it holds.
        let archived = self.disk.as_ref().map_or(0, |disk| disk.store.archived_until());
        let (in_archive, redacted_base): (Vec<_>, Vec<_>) =
            redacted_base.into_iter().partition(|(seq, _)| u64::try_from(*seq).is_ok_and(|seq| seq <= archived));
        let base_cleared = self.cleared_base(&redacted_base)?;
        // The archived events the forget cleared, whether the world held them or only the store did.
        let mut in_archive: Vec<u64> = in_archive
            .iter()
            .map(|(seq, _)| *seq)
            .chain(redacted.iter().copied())
            .filter_map(|seq| u64::try_from(seq).ok())
            .filter(|seq| *seq <= archived)
            .collect();
        in_archive.sort_unstable();
        in_archive.dedup();
        let fresh: Vec<Event> = self.st.log[disk.durable..].to_vec();
        let frames: Vec<Value> = fresh.iter().map(|event| lock_value(&event_value(event), &mut self.keys)).collect();
        let cleared: Vec<(u64, Value)> = redacted
            .iter()
            .filter_map(|seq| {
                let at = self.st.log.binary_search_by_key(seq, |event| event.seq).ok()?;
                Some((u64::try_from(*seq).ok()?, event_value(&self.st.log[at])))
            })
            .collect();
        let cleared: Vec<(u64, Value)> = cleared
            .into_iter()
            .chain(base_cleared)
            .map(|(seq, value)| (seq, lock_value(&value, &mut self.keys)))
            .collect();
        let last = fresh.last().map_or(self.st.seq, |event| event.seq);
        let cleared_any = !cleared.is_empty();
        let Some(disk) = &mut self.disk else { return Ok(()) };
        let path = disk.path.clone();
        // A key is on disk before any event sealed with it, so an event that is durable always opens: every key the
        // first time a world writes, and then those made since, with no wait for the disk when there are none.
        let fresh = self.keys.take_fresh();
        let subjects: Vec<String> =
            if disk.keys_written { fresh } else { self.keys.subjects().into_iter().map(str::to_string).collect() };
        for subject in &subjects {
            if let Some(key) = self.keys.get(subject).and_then(key_bytes) {
                disk.keys.insert(subject, &key).map_err(io_trouble(&path))?;
            }
        }
        if !subjects.is_empty() {
            disk.keys.sync().map_err(io_trouble(&path))?;
        }
        disk.keys_written = true;
        // The people a forget clears, said before the log holds it, so a crash between the two is finished when the log
        // opens.
        if !forgetting.is_empty() {
            let planned: Vec<(String, i64)> = forgetting.iter().map(|subject| (subject.clone(), last)).collect();
            write_forgets(&path.join("forgets"), &planned).map_err(io_trouble(&path))?;
        }
        disk.store.append(&frames).map_err(trouble(&path))?;
        disk.store.sync().map_err(trouble(&path))?;
        // The events a forget cleared, written again once the forget is on disk: a stop before leaves them sealed with
        // keys that opening the log deletes, as the forgets begun say, so nothing of the person is read either way.
        if !cleared.is_empty() {
            let seqs: Vec<u64> = cleared.iter().map(|(seq, _)| *seq).collect();
            let mut by_seq: std::collections::HashMap<u64, Value> = cleared.into_iter().collect();
            disk.store
                .rewrite(&seqs, &mut |old| {
                    let seq = old.field("seq").and_then(|seq| match seq {
                        Value::Int(seq) => u64::try_from(*seq).ok(),
                        _ => None,
                    });
                    seq.and_then(|seq| by_seq.remove(&seq)).unwrap_or(old)
                })
                .map_err(trouble(&path))?;
        }
        disk.durable = self.st.log.len();
        disk.since += frames.len();
        disk.grown += frames.iter().map(|frame| codec::size(frame).map_or(0, |size| size as u64 + 8)).sum::<u64>();
        if cleared_any {
            // A forget took the checkpoints away, since they held what it cleared.
            disk.since = disk.every;
            disk.last_checkpoint = 0;
        }
        self.delete_gone_keys()?;
        let sealed = self.prune_forgotten(&in_archive).map_err(trouble(&path))?;
        let Some(disk) = &mut self.disk else { return Ok(()) };
        if !forgetting.is_empty() || sealed {
            write_forgets(&path.join("forgets"), &[]).map_err(io_trouble(&path))?;
            let salt = match disk.store_salt() {
                Some(salt) => hex(&salt),
                None => String::new(),
            };
            let root = self.log_root(&salt);
            self.write_root(&root)?;
        }
        Ok(())
    }

    /// The keys the world let go of, a forget's people's and those of the days a value was kept for that ended, deleted
    /// from the disk: called once the log holds what cleared them.
    ///
    /// # Errors
    /// When the disk refuses.
    pub(crate) fn delete_gone_keys(&mut self) -> Result<(), String> {
        let Some(disk) = &mut self.disk else {
            self.keys.take_gone();
            return Ok(());
        };
        let gone: Vec<String> = self
            .keys
            .take_gone()
            .into_iter()
            .filter(|subject| self.keys.get(subject).is_none() && disk.keys.keys().get(subject).is_some())
            .collect();
        if !gone.is_empty() {
            let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
            disk.keys.delete(&gone).map_err(io_trouble(&disk.path))?;
        }
        Ok(())
    }

    /// A checkpoint, when as many events and as many bytes as the last one came after it: taken between turns, when
    /// what was committed is on disk and the state is the state after it, with nothing half done.
    pub(crate) fn maybe_checkpoint(&mut self) {
        if let Err(why) = self.checkpoint() {
            // A checkpoint is never needed to be right: one not written is said, and the log is read without it.
            self.server_log(format!("a checkpoint could not be written: {why}"));
        }
    }

    fn checkpoint(&mut self) -> Result<(), String> {
        let Some(disk) = &self.disk else { return Ok(()) };
        // A checkpoint is of the commits on disk, and of no commit held.
        if disk.since < disk.every || disk.grown < disk.last_checkpoint || disk.durable < self.st.log.len() {
            return Ok(());
        }
        self.let_go_of_old_answers();
        let now = self.st.now();
        self.gate_keys.let_go(now);
        let data = self.checkpoint_data();
        let value = lock_value(&checkpoint_value(&data), &mut self.keys);
        let Some(disk) = &mut self.disk else { return Ok(()) };
        let n = disk.store.next() - 1;
        let seq = u64::try_from(self.st.seq).unwrap_or(0);
        disk.store.checkpoint(&Checkpoint { n, seq, value: value.clone() }).map_err(trouble(&disk.path))?;
        disk.since = 0;
        disk.grown = 0;
        disk.last_checkpoint = codec::size(&value).map_or(0, |size| size as u64 + 8);
        // The world stands from now on on the last checkpoint old enough, as one opened from it does.
        let written = super::checkpoint::Base {
            count: data.events,
            seq: data.seq,
            marks: std::collections::HashMap::new(),
            every_last: data.every_last.iter().map(|(key, at)| (key.to_string(), *at)).collect(),
        };
        disk.written.push_back(written);
        let old = self.st.seq - disk.kept_events;
        let mut stand = None;
        while disk.written.front().is_some_and(|base| base.seq <= old) {
            stand = disk.written.pop_front();
        }
        if let Some(base) = stand {
            self.rebase(base);
        }
        // The archive is never needed for the log to be right: one not written now is said, and written at the next
        // checkpoint, or finished when the log is next opened.
        if let Err(why) = self.archive_old() {
            self.server_log(format!("the log's old segments could not be archived: {why}"));
        }
        Ok(())
    }

    // The segments of the log that come before the checkpoints it opens from, moved into the archive and sealed; of a
    // program that says how long its log is kept, the events of the archive older than that which hold nothing of a
    // person's that still opens removed, with the checkpoints of the archive no longer needed; and the root, which seals
    // the archive, written again when it changed.
    fn archive_old(&mut self) -> Result<(), String> {
        let keep = self.prog.log_keep;
        let now = self.st.now();
        let World { disk, keys, .. } = self;
        let Some(disk) = disk else { return Ok(()) };
        let path = disk.path.clone();
        let mut changed = disk.store.archive_old(keep.is_some()).map_err(trouble(&path))?;
        if let Some(keep) = keep {
            let before = now.saturating_sub(keep);
            changed |= disk
                .store
                .remove_old(before, None, &mut |frame| !opens_personal(frame, keys, now))
                .map_err(trouble(&path))?;
            if changed {
                disk.store.forget_old_checkpoints(before).map_err(trouble(&path))?;
            }
        }
        if changed {
            self.seal_root()?;
        }
        Ok(())
    }

    // The root written again, with the archive's seal as it is now.
    fn seal_root(&mut self) -> Result<(), String> {
        let Some(disk) = &self.disk else { return Ok(()) };
        let salt = disk.store_salt().map(|salt| hex(&salt)).unwrap_or_default();
        let root = self.log_root(&salt);
        self.write_root(&root)
    }

    // The events up to a checkpoint let go of: the store holds them, read from it when something asks for the whole
    // history, the answer of a call made again, or what a forget clears, and what they say of the people in them is
    // the world's marks of them as they are now.
    fn rebase(&mut self, mut base: super::checkpoint::Base) {
        let gone = self.st.log.partition_point(|event| event.seq <= base.seq);
        if gone == 0 {
            return;
        }
        for (subject, places) in &self.st.marks {
            let before: Vec<String> = places
                .iter()
                .filter(|place| {
                    place
                        .strip_prefix("log:")
                        .and_then(|rest| rest.split(':').next()?.parse::<i64>().ok())
                        .is_some_and(|seq| seq <= base.seq)
                })
                .cloned()
                .collect();
            if !before.is_empty() {
                base.marks.insert(subject.clone(), before);
            }
        }
        self.st.log.drain(..gone);
        if let Some(disk) = &mut self.disk {
            disk.durable -= gone;
        }
        self.base = Some(base);
    }

    // The events before the checkpoint that a forget cleared, read from the store, opened, and cleared of the person.
    fn cleared_base(&self, redacted: &[(i64, Value)]) -> Result<Vec<(u64, Value)>, String> {
        let Some(disk) = &self.disk else { return Ok(Vec::new()) };
        let mut out: Vec<(u64, Event)> = Vec::new();
        for (seq, id) in redacted {
            let Ok(at) = u64::try_from(*seq) else { continue };
            let place = if let Some(place) = out.iter().position(|(held, _)| *held == at) {
                place
            } else {
                let Some(frame) = disk.store.event(at).map_err(trouble(&disk.path))? else { continue };
                let opened = open_value(&frame, &self.keys).map_err(|Sealed(why)| why)?;
                out.push((at, rename_event(&self.prog.renames, &event_from(&opened))));
                out.len() - 1
            };
            let event = &mut out[place].1;
            for part in [
                &mut event.writes,
                &mut event.args,
                &mut event.result,
                &mut event.declassify,
                &mut event.schedule,
                &mut event.answers,
            ] {
                *part = redact(part.clone(), id);
            }
        }
        Ok(out.into_iter().map(|(seq, event)| (seq, event_value(&event))).collect())
    }

    /// What the event of a number gave back, read from the store and opened: for a call made again whose event the
    /// world let go of.
    pub(crate) fn stored_result(&self, seq: i64) -> Option<Value> {
        let disk = self.disk.as_ref()?;
        let frame = disk.store.event(u64::try_from(seq).ok()?).ok()??;
        let opened = open_value(&frame, &self.keys).ok()?;
        Some(event_from(&opened).result)
    }

    /// Every event of the log, those before the checkpoint the world opened from read from its store, for what reads the
    /// whole history and changes nothing.
    ///
    /// # Errors
    /// When the store does not read.
    pub fn history(&self) -> Result<Vec<Event>, String> {
        let (Some(disk), Some(base)) = (&self.disk, &self.base) else { return Ok(self.st.log.clone()) };
        let frames = disk.store.events_until(u64::try_from(base.seq).unwrap_or(0)).map_err(trouble(&disk.path))?;
        let mut events = events_of(&self.prog, &frames, &self.keys).map_err(|why| why.join("\n"))?;
        events.extend(self.st.log.iter().cloned());
        Ok(events)
    }

    /// How many of the last events the world keeps in memory at least, once it lets go of those a checkpoint stands
    /// for.
    pub fn keep_events(&mut self, events: i64) {
        if let Some(disk) = &mut self.disk {
            disk.kept_events = events.max(0);
        }
    }

    /// Segments of the world's store of this many bytes, so a test sees many and the archive, as a log of years does.
    pub fn segment_bytes(&mut self, bytes: u64) {
        if let Some(disk) = &mut self.disk {
            disk.store.set_segment_bytes(bytes.max(64));
        }
    }

    /// The events after which the world's store takes a checkpoint, when it has grown by as many bytes as the last one
    /// too.
    pub fn checkpoint_every(&mut self, events: usize) {
        if let Some(disk) = &mut self.disk {
            disk.every = events.max(1);
        }
    }
}

impl Disk {
    fn new(path: &Path, lock: Lock, store: Store, keys: KeyFile, durable: usize) -> Disk {
        Disk {
            path: path.to_path_buf(),
            lock,
            store,
            keys,
            durable,
            keys_written: false,
            every: CHECKPOINT_EVERY,
            since: 0,
            grown: 0,
            last_checkpoint: 0,
            written: std::collections::VecDeque::new(),
            kept_events: KEPT_EVENTS,
        }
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
