//! A world kept on disk (docs/design/storage.md, "The store of the Rust build"): opened from its store, or from a log
//! of the first build, which is taken over into one; each commit's event appended to the store and made durable before
//! the commit is answered, each person's value in it sealed with their key, which is on disk before the event is; and
//! a forget, which writes again the events it cleared where they are, and deletes its people's keys once the log holds
//! it.

use super::checkpoint::renamed;
use super::journal::{events_of, readable};
use super::{Ids, LogWork, Outcome, World};
use crate::disk;
use crate::log::archive::Archive;
use crate::log::before;
use crate::log::find;
use crate::log::keyfile::{KeyFile, read_forgets, write_forgets};
use crate::log::keys::{Keys, Sealed, lock_value, open_value, opens_personal};
use crate::log::lock::{Held, Lock};
use crate::log::lost;
use crate::log::restore::{self, Replaced};
use crate::log::store::{
    Checkpoint, Checkpointed, Opened, Reading, Ready, SEGMENT_BYTES, Store, Trouble, checkpoint_spacing, new_salt,
    ready_segments, write_checkpoint,
};
use crate::log::takeover::{key_bytes, take_over};
use skelpy_core::check::program::Program;
use skelpy_core::check::schema::{RecordHeader, logged_records, schema_header};
use skelpy_core::log::checkpoint::{CheckpointData, checkpoint_of, checkpoint_value};
use skelpy_core::log::earlier::Earlier;
use skelpy_core::log::event::{Event, LOG_FORMAT, event_from, event_value, int_of, record, text_of};
use skelpy_core::log::frame::frame_kind;
use skelpy_core::log::kinds::kind_hashes;
use skelpy_core::log::rename::rename_event;
use skelpy_core::log::why::value_path;
use skelpy_core::text::counted;
use skelpy_core::value::codec;
use skelpy_core::value::personal::{redact, subjects};
use skelpy_core::value::{Rec, Value, hex};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// A copy of a log that was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    /// What it holds, in bytes.
    pub bytes: u64,
    /// Where it is.
    pub path: String,
    /// The copy that was there, when it holds what this one does not.
    pub replaced: Option<Replaced>,
}

// What the thread that writes a checkpoint off the world's thread did: the checkpoint, how many bytes the log grows
// by before the next, and the full segments before it that it made ready for the archive.
struct Written {
    checkpoint: Checkpointed,
    spacing: u64,
    ready: Vec<Ready>,
}

/// A checkpoint being written off the world's thread, and what the world does once it is there. The thread writes
/// none when the state holds a value of a person who has no key: the world makes the key, and writes that checkpoint
/// itself.
struct Aside {
    // What the thread says once it is done with the log, and before it frees what it held of the state, which takes
    // it as long as the state is large and which nothing waits for.
    written: Option<std::sync::mpsc::Receiver<Result<Option<Written>, String>>>,
    // What the world stands on once it is old enough.
    base: super::checkpoint::Base,
    // How many of the events and of the bytes counted to the next checkpoint it stands for.
    since: usize,
    grown: u64,
}

impl Drop for Aside {
    // One let go of before it is there is waited for: nothing writes in the folder of a log after the world that held
    // it let go of it.
    fn drop(&mut self) {
        if let Some(written) = self.written.take() {
            let _ = written.recv();
        }
    }
}

/// Where a world keeps its log, and how much of it is there.
pub(crate) struct Disk {
    // The checkpoint being written off the world's thread, when there is one, and the store, which may have a thread
    // writing beside a segment: the first let go of, so each thread is done before the lock is let go of, and nothing
    // writes in the folder of a log after another process may hold it.
    aside: Option<Aside>,
    store: Store,
    path: PathBuf,
    // The log's one writer: this process, until the world is dropped.
    lock: Arc<Lock>,
    keys: KeyFile,
    // How many of the world's events are on disk, and the number and the time of the last of them.
    durable: usize,
    last: (i64, i64),
    // A checkpoint is written once this many events and as many bytes as the last checkpoint came after it, so a large
    // state is not written again for each few small events, and opening reads at most about twice the state.
    every: usize,
    since: usize,
    grown: u64,
    last_checkpoint: u64,
    // The next checkpoint is written by the world's thread, whatever the world has its threads do: the one a thread
    // was to write needed a key made.
    here_once: bool,
    // What the root on the disk says of the program that wrote the last event, and what it is to say once this one
    // writes one; and whether it says something else than it is to, that, its format, its gates, or the people of the
    // devices, which it held before they were frames. It is written again before the next event is.
    says: Says,
    program: Says,
    root_behind: bool,
    // Whether the log is one that the version of the program before reads, and not once this one wrote in it: it is kept
    // as it is before that, and this is why, as the server's log says it.
    unlike: Option<&'static str>,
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

// The store of a server's log: what is slow of it is done by threads of its own, and the room of its next segment is
// kept made ahead (`World::log_off_world`).
fn off_world(store: &mut Store) {
    store.write_beside_off();
    store.make_room_ahead();
}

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

// What the root of a log says of a program: its records, and the kind of each name it shares.
#[derive(Clone, PartialEq)]
struct Says {
    header: Value,
    kinds: Value,
}

// The process a log's holder names.
fn holder_pid(said: Option<&str>) -> Option<String> {
    match skelpy_core::value::json::parse_json(said?).ok()? {
        skelpy_core::value::json::Json::Object(fields) => {
            fields.into_iter().find(|(name, _)| name == "pid").map(|(_, pid)| pid.line())
        }
        _ => None,
    }
}

// The log's lock, or why it was not taken: a log another process holds is not opened, and says which process that is.
fn locked(path: &Path, lock: Result<Lock, Held>) -> Result<Arc<Lock>, Vec<String>> {
    lock.map(Arc::new).map_err(|held| match held {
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

pub(super) fn trouble(path: &Path) -> impl Fn(Trouble) -> String + '_ {
    move |err| format!("{}: {err}", path.display())
}

pub(super) fn io_trouble(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |err| format!("{}: {err}", path.display())
}

// A forget the log holds whose keys were not deleted, as when the process stopped between the two, deletes them now;
// one the log does not hold was never answered, and its people keep their keys. Whether there was one of the first.
pub(super) fn forgets_finished(path: &Path, keys: &mut KeyFile, last: i64) -> std::io::Result<bool> {
    let forgets = read_forgets(&path.join("forgets"))?;
    if forgets.is_empty() {
        return Ok(false);
    }
    let held: Vec<String> = forgets.into_iter().filter(|(_, seq)| *seq <= last).map(|(person, _)| person).collect();
    keys.delete_people(&held)?;
    write_forgets(&path.join("forgets"), &[])?;
    Ok(!held.is_empty())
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
        World::new(prog.clone(), ids).on_log(path, Duration::ZERO)
    }

    /// This world, as it starts, on its log, as `open` opens one: a log that a command writes to, or that a server
    /// opens or gives to a new version, is waited for, `within` at most.
    ///
    /// # Errors
    /// As `open`.
    pub fn on_log(self, path: &Path, within: Duration) -> Result<World, Vec<String>> {
        let taken = take_over(path).map_err(|why| vec![why])?;
        disk::make_dir(path).map_err(|err| vec![io_trouble(path)(err)])?;
        let mut world = self.on_locked(path, locked(path, Lock::take(path, within))?)?;
        // The log in the form of the build that wrote it is kept beside the store as it was.
        if taken.is_some()
            && let Some(disk) = &mut world.disk
        {
            disk.unlike = None;
        }
        if let Some(lost) = taken.map(|taken| taken.lost).filter(|lost| *lost > 0) {
            world.server_log(format!("log: lost {}", counted(lost, "event")));
        }
        Ok(world)
    }

    // A world on a new log, made in its folder.
    fn begin_log(mut self, path: &Path, lock: Arc<Lock>) -> Result<World, Vec<String>> {
        let root = self.log_root(&new_salt(), false, None, &Says::of(&self.prog), (self.st.seq, self.st.time));
        let store = Store::create(path, &root).map_err(|err| vec![trouble(path)(err)])?;
        let keys = KeyFile::open(&path.join("keys")).map_err(|err| vec![io_trouble(path)(err)])?;
        self.disk = Some(Disk::new(&self.prog, path, lock, store, keys, 0, (self.st.seq, self.st.time)));
        Ok(self)
    }

    /// This world, as it starts, on the log the server that held it gave to this process, waited for `within` at most.
    ///
    /// # Errors
    /// As `open`.
    pub fn on_given(self, path: &Path, within: Duration) -> Result<World, Vec<String>> {
        self.on_locked(path, locked(path, Lock::given(path, within))?)
    }

    /// This world, as it starts, on the log whose lock this process holds, as one that takes the place of another on
    /// the same log is opened.
    ///
    /// # Errors
    /// As `open`.
    pub fn on_locked(self, path: &Path, lock: Arc<Lock>) -> Result<World, Vec<String>> {
        let mut world = self;
        let prog = &world.prog.clone();
        restore::finish(path).map_err(|err| vec![io_trouble(path)(err)])?;
        if !path.join("root").exists() {
            return world.begin_log(path, lock);
        }
        world.upgraded(path).map_err(|why| vec![why])?;
        let (store, mut opened) = Store::open(path, Reading::FromCheckpoint).map_err(|err| vec![trouble(path)(err)])?;
        // What a stop cut from the end is said, whichever build wrote it: no commit it held was answered.
        if let Some(cut) = &opened.cut {
            world.server_log(format!("log: trimmed {} bytes, lost {}", cut.bytes, counted(cut.frames, "event")));
        }
        readable(&opened.root)?;
        // What a node writes is for the others too: a process that does not know them would leave them without it.
        let of_node = text_of(&opened.root, "node").to_string();
        if !of_node.is_empty() && world.node.is_none() {
            return Err(vec![format!(
                "{} is the log of {of_node}, a node of a cluster: give SKELPY_NODES, SKELPY_NODE, and SKELPY_CLUSTER_KEY as its server has them",
                path.display()
            )]);
        }
        let node_new = world.node.as_ref().is_some_and(|node| node.placed.own != of_node);
        let (mut keys, recovered) = world.own_keys(path, &opened)?;
        // The last checkpoint stands for the events before it; one that does not read is passed over for the one before
        // it, of `checkpoints/` and then of the archive, and with none the log is read whole: none is ever needed to be
        // right, but in a log whose archive no longer holds every event, where one is, and where events were removed
        // after one, it is not read from.
        let fits = |checkpoint: &Checkpoint| {
            let at = i64::try_from(checkpoint.seq).unwrap_or(i64::MAX);
            let value = open_value(&checkpoint.value, keys.keys(), at).ok()?;
            checkpoint_of(&value).filter(|start| u64::try_from(start.seq).ok() == Some(checkpoint.seq))
        };
        let removed_after = |store: &Store, seq: u64| store.archive().is_some_and(|archive| archive.removed_after(seq));
        let mut spacing = opened.checkpoint.as_ref().map_or(0, |one| spacing_of(&one.value));
        let first = opened.checkpoint.as_ref().filter(|one| !removed_after(&store, one.seq)).and_then(&fits);
        let (store, start) = match first {
            Some(start) => (store, Some(renamed(prog, &start))),
            None if opened.checkpoint.is_none() && store.archive().is_none() => (store, None),
            None => {
                // Each checkpoint read only when it is the newest left to try, its event read from its head first.
                let files = store.checkpoint_files().map_err(|err| vec![trouble(path)(err)])?;
                let found = files.into_iter().find_map(|file| {
                    file.seq().filter(|seq| !removed_after(&store, *seq))?;
                    let one = file.read().ok().flatten()?;
                    fits(&one).map(|start| (one.n, spacing_of(&one.value), start))
                });
                let removed = store.archive().is_some_and(crate::log::archive::Archive::removed_any);
                drop(store);
                match found {
                    Some((n, bytes, start)) => {
                        spacing = bytes;
                        let (store, after) =
                            Store::open(path, Reading::After(n)).map_err(|err| vec![trouble(path)(err)])?;
                        opened = after;
                        (store, Some(renamed(prog, &start)))
                    }
                    None if removed => {
                        return Err(vec![format!(
                            "{}: no checkpoint of the log reads, and its archive no longer holds every event, as the program keeps them for a time: put back a copy with the command restore",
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
        let counted = crate::log::archive::anchor_of(&opened.root).ok().flatten().map_or(0, |(count, _)| count);
        let unsealed = store.archive().is_some_and(|archive| archive.head().0 != counted);
        let events = events_of(prog, &opened.frames, keys.keys())?;
        // A key made after the last event of the log, in one a copy was put back in place of, seals from the next.
        let last = opened.last_seq().max(int_of(&opened.root, "seq")).max(start.as_ref().map_or(0, |start| start.seq));
        keys.from_the_next(last).map_err(|err| vec![io_trouble(path)(err)])?;
        world.keys = keys.keys().clone();
        world.read_whole(&opened.root, start.as_ref(), events)?;
        let people = People::of(&opened, start.as_ref());
        world.next_id = world.next_id.max(people.next);
        let people_in_root = !people.unsaved.is_empty();
        world.devices.accounts = people.accounts;
        world.devices.unsaved = people.unsaved;
        let durable = world.st.log.len();
        // A gate the log did not know is new to the program, and the root says its identity from now on.
        let known = super::journal::root_of(&opened.root).gates;
        let gates_new = world.st.gates.iter().any(|(name, _)| !known.iter().any(|(held, _)| **held == **name));
        let mut disk = Disk::new(prog, path, lock, store, keys, durable, (world.st.seq, world.st.time));
        // What the log grew by since its last checkpoint counts whoever wrote it, so one written to by hand, a process
        // for each call, has its checkpoints too.
        disk.since = opened.frames.len();
        disk.grown = opened.grown;
        disk.last_checkpoint = spacing;
        // A root of another program than this one, of the records it has now or of their fields, is written again before
        // the first event of this program is, and not before: one that only opens the log changes nothing of it.
        disk.read_root(&opened.root, gates_new || people_in_root || node_new);
        world.disk = Some(disk);
        // The checkpoint may hold where people's values are in events archived after it was written.
        world.drop_archived_marks();
        if unsealed {
            world.seal_root().map_err(|why| vec![why])?;
        }
        // A forget a stop cut between its keys and the removal of the events of the archive that held nothing else that
        // opens has them removed now: the segments whose kept events held its keys are looked at again.
        if recovered
            && world.prog.log_keep.is_some()
            && let Err(why) = world.archive_old(Vec::new())
        {
            world.server_log(format!("the log's old segments could not be archived: {why}"));
        }
        Ok(world)
    }

    // The keys of the log at a path, before anything is opened with them: without those a stop left of a forget the log
    // holds, and whether there were any, and without those of people forgotten since the file beside the log was kept,
    // when it was put back. Refused when it is not the file of the log's keys.
    fn own_keys(&mut self, path: &Path, opened: &Opened) -> Result<(KeyFile, bool), Vec<String>> {
        let trouble = |err| vec![io_trouble(path)(err)];
        let Some(mut keys) = lost::own_keys(path, &opened.root).map_err(trouble)? else {
            return Err(vec![lost::lost(path)]);
        };
        let recovered = forgets_finished(path, &mut keys, opened.last_seq()).map_err(trouble)?;
        let old = lost::old_deleted(&mut keys, &opened.root).map_err(trouble)?;
        if old > 0 {
            let old = counted(old, "key");
            self.server_log(format!("keys: {old} of people forgotten since the file was kept, deleted again"));
        }
        Ok((keys, recovered))
    }

    // The root of the log: its form, its salt, the records and the kinds it holds, and where it stands; and whether a
    // person's value was ever sealed in it, so the file of its keys is missed when it is not there.
    fn log_root(&self, salt: &str, sealed: bool, archive: Option<&Archive>, says: &Says, last: (i64, i64)) -> Value {
        let mut forgotten: Vec<&String> = self.st.forget_done.iter().collect();
        forgotten.sort_unstable();
        let gates = self.st.gates.iter().map(|(name, id)| (name.clone(), id.clone())).collect();
        record(vec![
            ("k", Value::text("skelpy-log")),
            ("salt", Value::text(salt)),
            ("sealed", Value::Bool(sealed)),
            ("format", Value::Int(LOG_FORMAT)),
            ("header", says.header.clone()),
            ("kinds", says.kinds.clone()),
            ("next", Value::Int(i64::from(self.next_id))),
            // The last event the disk holds: a commit being written is after the root it follows.
            ("seq", Value::Int(last.0)),
            ("time", Value::Int(last.1)),
            // The people of the devices are frames of the log, each as they came, and none is in its root.
            ("accounts", Value::Rec(Rec::empty())),
            ("gates", Value::Rec(Rec::sorted(gates))),
            ("events", Value::List(Vec::new().into())),
            (
                "every",
                Value::Rec(Rec::sorted(
                    self.placed.iter().map(|(key, at)| (key.as_str().into(), Value::Int(*at))).collect(),
                )),
            ),
            ("forgotten", Value::List(forgotten.into_iter().map(|key| Value::text(key.as_str())).collect())),
            ("node", self.node.as_ref().map_or(Value::None, |node| Value::text(node.placed.own.as_str()))),
            // The root of a store with an archive seals its chain.
            ("archive", archive.map_or(Value::None, Archive::anchor)),
        ])
    }

    // The root written again for the first event this program writes: it says its records and its kinds from now on. A
    // log with events of a program that said others is kept as it is first.
    fn renew_root(&mut self) -> Result<(), String> {
        let mut kept = None;
        if let Some(disk) = &mut self.disk {
            if let Some(why) = disk.unlike.filter(|_| disk.last.0 > 0) {
                before::keep(&disk.path, disk.store.written()).map_err(io_trouble(&disk.path))?;
                kept = Some((why, before::before_of(&disk.path), disk.last.0));
            }
            disk.says = disk.program.clone();
        }
        self.seal_root()?;
        if let Some(disk) = &mut self.disk {
            (disk.root_behind, disk.unlike) = (false, None);
        }
        if let Some((why, kept, last)) = kept {
            self.server_log(format!(
                "{why}: the log as that one left it, up to event {last}, is kept in {}, which restore puts back for it",
                kept.display()
            ));
        }
        Ok(())
    }

    /// When the jobs of `every` were first had by a server, said by the root of the log.
    pub(crate) fn say_jobs(&mut self) {
        if let Err(why) = self.seal_root() {
            self.disk_refused(why);
        }
    }

    // A write of the log the disk refused: this world commits nothing after it, and keeps what other systems answer.
    pub(super) fn disk_refused(&mut self, why: String) {
        // The log is read again as it is.
        self.end_checkpoint();
        self.server_log(format!("the log could not be written: {why}"));
        self.disk_failed = Some(Refused { why, held: true });
        self.answered_meanwhile.get_or_insert_default();
    }

    // The root written again, with what it says of the world and the archive's seal as they are now: once the people of
    // the devices a root before it may hold are on the disk as frames, since it holds none.
    fn seal_root(&mut self) -> Result<(), String> {
        if let Some(disk) = &mut self.disk
            && !self.devices.unsaved.is_empty()
        {
            disk.append(&self.devices.unsaved)?;
            self.devices.unsaved.clear();
        }
        let Some(disk) = &self.disk else { return Ok(()) };
        let salt = disk.salt();
        let sealed = disk.keys.held().from(&salt).is_some();
        let root = self.log_root(&salt, sealed, disk.store.archive(), &disk.says, disk.last);
        if let Some(disk) = &mut self.disk {
            disk.store.write_root(&root).map_err(trouble(&disk.path))?;
        }
        Ok(())
    }

    /// A device that came, with its person, or went, said in the log: a frame of its own, on the disk with the commits
    /// of its turn, so a person who comes costs what a person is.
    pub(crate) fn save_account(&mut self, device: &str, id: Option<&Value>) {
        self.devices.unsaved.push(account_frame(device, id, i64::from(self.next_id)));
    }

    /// The log closed, once what was committed is on disk, for another world to open it: this one goes on in memory,
    /// and commits nothing it can keep until the log is opened again. The lock of the log, which this process still
    /// holds: none in a world that keeps no log.
    pub fn close_log(&mut self) -> Option<Arc<Lock>> {
        let holding = std::mem::replace(&mut self.holding, false);
        self.persist();
        self.holding = holding;
        self.wait_for_checkpoint();
        let disk = self.disk.take()?;
        self.answered_meanwhile.get_or_insert_default();
        Some(disk.lock)
    }

    /// The log opened again by the world that closed it, when the one it was closed for could not open it: it is as the
    /// world left it.
    ///
    /// # Errors
    /// When one that held it meanwhile wrote to it, so the world is no longer the log's, or when the disk refuses.
    pub fn reopen_log(&mut self, path: &Path, lock: Arc<Lock>) -> Result<(), Vec<String>> {
        let (store, opened) = Store::open(path, Reading::FromCheckpoint).map_err(|err| vec![trouble(path)(err)])?;
        let keys = KeyFile::open(&path.join("keys")).map_err(|err| vec![io_trouble(path)(err)])?;
        // What is on the disk is what the log holds, the last event read from it: an event the world holds after it,
        // which no write made durable, is written with the next commit, and is never taken as written.
        let last = opened.last_seq();
        if last > self.st.seq {
            return Err(vec![format!("{} was written since this process let go of it", path.display())]);
        }
        let durable = self.st.log.partition_point(|event| event.seq <= last);
        let time = self.st.log[..durable].last().map_or_else(|| int_of(&opened.root, "time"), |event| event.time);
        let mut disk = Disk::new(&self.prog, path, lock, store, keys, durable, (last, time));
        if self.log_work == LogWork::OffWorld {
            off_world(&mut disk.store);
        }
        disk.read_root(&opened.root, false);
        disk.since = opened.frames.len();
        disk.grown = opened.grown;
        disk.last_checkpoint = opened.checkpoint.as_ref().map_or(0, |one| spacing_of(&one.value));
        self.disk = Some(disk);
        if self.disk_failed.is_none() {
            self.give_answers();
        }
        Ok(())
    }

    // What other systems answered while this world could commit nothing given to the calls that waited for it.
    fn give_answers(&mut self) {
        for (ticket, answer) in self.answered_meanwhile.take().unwrap_or_default() {
            self.answered(ticket, answer);
        }
    }

    /// The lock of the log, which this process holds: none in a world that keeps no log.
    #[must_use]
    pub fn lock(&self) -> Option<Arc<Lock>> {
        self.disk.as_ref().map(|disk| disk.lock.clone())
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

    /// A copy of the log, as it is at its last commit, at a path: in a folder that is there, under the log's own name.
    /// A copy that is there gives up its place once the new one is whole, and is kept beside it when it holds what the
    /// new one does not, as what a restore takes the place of is; anything else that is there stays.
    ///
    /// # Errors
    /// When the world keeps no log, the path is the log itself or what another process writes, holds something that
    /// is not a log, or the disk refuses.
    pub fn copy_log(&self, dest: &str) -> Result<Copied, String> {
        let Some(own) = &self.disk else { return Err("no log is kept".into()) };
        let given = Path::new(dest);
        let to = match (given.is_dir() && !given.join("root").is_file(), own.path.file_name()) {
            (true, Some(name)) => given.join(name),
            _ => given.to_path_buf(),
        };
        let shown = to.display().to_string();
        let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
        if same(&to, &own.path) {
            return Err(format!("{shown} is the log itself"));
        }
        if to.exists() {
            if !to.join("root").is_file() {
                return Err(format!("{shown} is there and is not a log; a copy does not replace it"));
            }
            // A live log is not replaced behind the back of the process that writes it.
            match Lock::take(&to, Duration::ZERO) {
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
        let named = to.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let (made, old) = (to.with_file_name(format!("{named}.copy")), to.with_file_name(format!("{named}.old")));
        disk::remove_all(&made).map_err(io_trouble(&made))?;
        own.store.copy_to(&made).map_err(trouble(&made))?;
        let mut replaced = None;
        if to.exists() {
            replaced = restore::replaced(&to, &made, restore::Keep::Lacked);
            disk::remove_all(&old).map_err(io_trouble(&old))?;
            let aside = replaced.as_ref().map_or(&old, |replaced| &replaced.path);
            disk::rename(&to, aside).map_err(io_trouble(&to))?;
        }
        disk::rename(&made, &to).map_err(io_trouble(&to))?;
        disk::remove_all(&old).map_err(io_trouble(&old))?;
        if let Some(folder) = to.parent().filter(|folder| !folder.as_os_str().is_empty()) {
            disk::sync_dir(folder).map_err(io_trouble(&to))?;
        }
        Ok(Copied { bytes: bytes_under(&to), path: shown, replaced })
    }

    /// The commits of a server's turn held in memory until `write_held` writes them, so they share one wait for the
    /// disk; the server answers none of them before.
    pub fn hold_commits(&mut self) {
        self.holding = true;
    }

    /// A server keeps the slow work of its log off the world's thread (docs/design/disk.md, "What the world's thread
    /// is spared"). The state a checkpoint is of is held as it was at its last commit, which copies nothing: what a
    /// later commit changes is made beside what it does not. A thread of its own seals it and writes it, and reads what
    /// archiving the segments before it reads of them; the world goes on meanwhile, however large its state is. The
    /// index and the finder of a segment that became full are written by a thread too, and the events a checkpoint
    /// lets go of are freed by one. Without this each is done when the commit that made it due returns, as a command
    /// and a test expect it. And the room of the next segment is made ahead by a thread, so a commit waits for its
    /// own bytes ("A commit that waits for its own bytes").
    pub fn log_off_world(&mut self) {
        self.log_work = LogWork::OffWorld;
        if let Some(disk) = &mut self.disk {
            off_world(&mut disk.store);
        }
    }

    /// The commits held since the last turn, on disk at once, with one wait for the disk; then a checkpoint, when one is
    /// due, some of the places of people's values the archive took let go of, and what the commits sent, which goes
    /// out once they are on disk.
    ///
    /// # Errors
    /// When the log could not be written: it takes no more commits, none of those held may be answered, and nothing of
    /// this world is shown to anyone, until its log is read again.
    pub fn write_held(&mut self) -> Result<(), String> {
        let holding = std::mem::replace(&mut self.holding, false);
        self.persist();
        if self.disk_failed.is_none() {
            self.maybe_checkpoint();
            self.let_go_of_marks();
            if self.delivery.auto
                && let Err(thrown) = self.deliver_crossings()
            {
                self.server_log(thrown.said().to_string());
            }
        }
        self.holding = holding;
        match &self.disk_failed {
            Some(refused) if refused.held => Err(refused.why.clone()),
            _ => Ok(()),
        }
    }

    /// What was committed, on disk before it is answered. A log that could not be written takes no more commits, and is
    /// not written to again: what it holds is what it held at the last commit that was answered.
    pub(crate) fn persist(&mut self) {
        // A forget ends what a turn holds: it is on the disk, and the keys it deletes are gone from it, before anything
        // is written after it, so a person who comes back in the same turn has a key of their own, and no event is ever
        // sealed with a key the disk does not hold.
        if (self.holding && self.forgetting.is_empty()) || self.disk_failed.is_some() {
            return;
        }
        if let Err(why) = self.save() {
            self.disk_refused(why);
        }
    }

    /// Why the log could not be written, after which the world commits nothing: none while it can.
    #[must_use]
    pub fn unwritten(&self) -> Option<&str> {
        self.disk_failed.as_ref().map(|refused| refused.why.as_str())
    }

    /// Whether the log is to be read again before anything is written to it: this world holds what the disk refused, or
    /// what the disk refused was left half made at the log's end.
    #[must_use]
    pub fn to_read_again(&self) -> bool {
        self.disk_failed.as_ref().is_some_and(|refused| refused.held)
    }

    /// The disk asked whether it takes the log again, by a write that changes nothing of it, once this world is what the
    /// log holds: then the calls whose answers were kept go on. False while it does not.
    pub fn write_again(&mut self) -> bool {
        if self.disk_failed.is_none() || self.to_read_again() {
            return self.disk_failed.is_none();
        }
        if self.seal_root().is_err() {
            let in_doubt = self.disk.as_ref().is_some_and(|disk| disk.store.in_doubt());
            if let Some(refused) = &mut self.disk_failed {
                refused.held = in_doubt;
            }
            return false;
        }
        self.disk_failed = None;
        self.server_log("the log is written again");
        self.give_answers();
        self.take_up();
        true
    }

    // What the world before, whose log this one read again or took over, could not write: this one holds none of it, and
    // commits nothing before the disk takes the log.
    pub(super) fn goes_on_refused(&mut self, before: &mut World) {
        let Some(refused) = before.disk_failed.take() else { return };
        self.disk_failed = Some(Refused { held: false, ..refused });
        self.answered_meanwhile = before.answered_meanwhile.take();
        // What was said to be done may be what was refused.
        for woken in &mut self.woken {
            woken.outcome = Outcome::Failed("unavailable".into());
        }
    }

    // Of a program that says how long its log is kept, the archive's segments whose kept events held a forgotten
    // person's values, or that held the events the forget cleared, looked at again, and, once old enough, their events
    // that now hold nothing of a person's that opens removed: whether the archive changed.
    fn prune_forgotten(&mut self, people: &[String], seqs: &[u64]) -> Result<bool, Trouble> {
        let (Some(keep), false) = (self.prog.log_keep, people.is_empty() && seqs.is_empty()) else { return Ok(false) };
        let now = self.st.now();
        let World { disk, keys, .. } = self;
        let Some(disk) = disk else { return Ok(false) };
        if disk.store.archive().is_none() {
            return Ok(false);
        }
        let holds = |subject: &str| keys.get(subject).is_some();
        disk.store.forgotten(people, seqs, now, &holds)?;
        disk.store.prune(now.saturating_sub(keep), now, &holds, &mut |frame| !opens_personal(frame, keys, now))
    }

    // The events this world committed since it last wrote, on disk: the keys of the people in them first, then the
    /// events, sealed; for a forget among them, the events it cleared written again, and its people's keys deleted once
    /// the log holds it.
    fn save(&mut self) -> Result<(), String> {
        let forgetting = std::mem::take(&mut self.forgetting);
        let redacted = std::mem::take(&mut self.redacted);
        let redacted_base = std::mem::take(&mut self.redacted_base);
        // A forget takes away the checkpoints, which hold what it clears: one being written off this thread is there
        // first, and goes with them. It is not taken: the world would let go of the events before it, the cleared ones
        // among them, which are then not written again, and would seal a root that says the person forgotten before
        // the log holds the forget.
        if !(forgetting.is_empty() && redacted.is_empty() && redacted_base.is_empty()) {
            self.end_checkpoint();
        }
        let Some(disk) = &self.disk else {
            // A world in memory keeps its keys and its people nowhere else; one that let go of its log for a new version
            // writes the keys that came and went meanwhile, and who came, when it takes the log back.
            if self.answered_meanwhile.is_none() {
                self.keys.take_gone();
                self.keys.take_fresh();
                self.devices.unsaved.clear();
            }
            return Ok(());
        };
        let nothing = redacted.is_empty() && redacted_base.is_empty() && self.devices.unsaved.is_empty();
        if disk.durable >= self.st.log.len() && nothing && !self.keys.any_gone() {
            return Ok(());
        }
        // An event the archive holds is not written again: the person's key, deleted, is what clears it there, and the
        // chain that seals it holds.
        // Asked only of a forget's events; the archive keeps it as a number, updated as segments are archived.
        let archived = if redacted.is_empty() && redacted_base.is_empty() {
            0
        } else {
            self.disk.as_ref().map_or(0, |disk| disk.store.archived_until())
        };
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
        let frames: Vec<Value> =
            fresh.iter().map(|event| lock_value(&event_value(event), &mut self.keys, event.seq)).collect();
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
            .map(|(seq, value)| (seq, lock_value(&value, &mut self.keys, i64::try_from(seq).unwrap_or(i64::MAX))))
            .collect();
        let last = fresh.last().map_or(self.st.seq, |event| event.seq);
        let cleared_any = !cleared.is_empty();
        let Some(disk) = &mut self.disk else { return Ok(()) };
        let path = disk.path.clone();
        disk.write_keys(&mut self.keys).map_err(io_trouble(&path))?;
        // The people a forget clears, said before the log holds it, so a crash between the two is finished when the log
        // opens.
        if !forgetting.is_empty() {
            let planned: Vec<(String, i64)> = forgetting.iter().map(|subject| (subject.clone(), last)).collect();
            write_forgets(&path.join("forgets"), &planned).map_err(io_trouble(&path))?;
        }
        // The root says the records and the kinds of the program before the first of its events is there.
        if self.disk.as_ref().is_some_and(|disk| disk.root_behind) {
            // It is of the events before this commit, which has forgotten nobody until the log holds it.
            let begun: Vec<&String> =
                forgetting.iter().filter(|person| self.st.forget_done.remove(person.as_str())).collect();
            let renewed = self.renew_root();
            self.st.forget_done.extend(begun.into_iter().cloned());
            renewed?;
        }
        let Some(disk) = &mut self.disk else { return Ok(()) };
        let people = self.devices.unsaved.len();
        self.devices.unsaved.extend(frames);
        if !self.devices.unsaved.is_empty() {
            let appended = disk.append(&self.devices.unsaved);
            // The people who came are written by the next write the disk takes; an event it refused is no event.
            self.devices.unsaved.truncate(if appended.is_err() { people } else { 0 });
            appended?;
        }
        disk.durable = self.st.log.len();
        disk.last = (self.st.seq, self.st.time);
        // The events a forget cleared, written again once the forget is on disk: a stop before leaves them sealed with
        // keys that opening the log deletes, as the forgets begun say, so nothing of the person is read either way. The
        // checkpoints, which hold what it cleared, are taken away, and one of the state after it written first, so the
        // log always opens from a checkpoint of its own and a server never reads its archive to open.
        if !cleared.is_empty() {
            let fresh = if cleared_any { self.forget_checkpoint().map_err(trouble(&path))? } else { None };
            let Some(disk) = &mut self.disk else { return Ok(()) };
            let seqs: Vec<u64> = cleared.iter().map(|(seq, _)| *seq).collect();
            let mut by_seq: std::collections::HashMap<u64, Value> = cleared.into_iter().collect();
            disk.store
                .rewrite_keeping(&seqs, fresh, &mut |old| {
                    let seq = old.field("seq").and_then(|seq| match seq {
                        Value::Int(seq) => u64::try_from(*seq).ok(),
                        _ => None,
                    });
                    seq.and_then(|seq| by_seq.remove(&seq)).unwrap_or(old)
                })
                .map_err(trouble(&path))?;
        }
        self.delete_gone_keys()?;
        let sealed = self.prune_forgotten(&forgetting, &in_archive).map_err(trouble(&path))?;
        if !forgetting.is_empty() || sealed {
            write_forgets(&path.join("forgets"), &[]).map_err(io_trouble(&path))?;
            self.seal_root()?;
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
            if self.answered_meanwhile.is_none() {
                self.keys.take_gone();
            }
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

    // The checkpoint being written off this thread waited for, and not taken: the world does not stand on it, and
    // archives nothing by it. It is a checkpoint of the log like another, which opens from it.
    fn end_checkpoint(&mut self) {
        if let Some(disk) = &mut self.disk {
            disk.aside = None;
        }
    }

    // The checkpoint being written off this thread waited for, and taken, before the log is let go of.
    fn wait_for_checkpoint(&mut self) {
        if let Err(why) = self.checkpoint_landed(true) {
            self.server_log(format!("a checkpoint could not be written: {why}"));
        }
    }

    // The checkpoint being written off this thread taken, once it is there: waited for when `wait` says so. Whether
    // none is being written any more. One that could not be written is tried again after as many events as a
    // checkpoint is taken after, and not at each commit, since each try holds the state and seals it.
    fn checkpoint_landed(&mut self, wait: bool) -> Result<bool, String> {
        let Some(disk) = &mut self.disk else { return Ok(true) };
        let Some(aside) = &mut disk.aside else { return Ok(true) };
        // A thread that stopped without saying anything said nothing, and says nothing more.
        let said = match aside.written.take() {
            Some(written) if wait => written.recv().ok(),
            Some(written) => match written.try_recv() {
                Ok(said) => Some(said),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    aside.written = Some(written);
                    return Ok(false);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
            },
            None => None,
        };
        let base = std::mem::take(&mut aside.base);
        let (since, grown) = (aside.since, aside.grown);
        disk.aside = None;
        match said {
            Some(Ok(Some(written))) => {
                disk.store.checkpointed(&written.checkpoint);
                self.checkpointed(base, written.spacing, since, grown, written.ready);
                Ok(true)
            }
            Some(Ok(None)) => {
                disk.here_once = true;
                Ok(true)
            }
            Some(Err(why)) => {
                disk.since = 0;
                Err(why)
            }
            None => {
                disk.since = 0;
                Err(format!("{}: the thread that wrote it stopped", disk.path.display()))
            }
        }
    }

    fn checkpoint(&mut self) -> Result<(), String> {
        // One being written off this thread is waited for by no commit: the next is taken once it is there.
        if !self.checkpoint_landed(false)? {
            return Ok(());
        }
        let Some(disk) = &self.disk else { return Ok(()) };
        // A checkpoint is of the commits on disk, and of no commit held; its records are those the root says.
        let held = disk.durable < self.st.log.len() || !self.devices.unsaved.is_empty() || disk.root_behind;
        if disk.since < disk.every || disk.grown < disk.last_checkpoint || held {
            return Ok(());
        }
        self.let_go_of_old_answers();
        let now = self.st.now();
        self.gate_keys.let_go(now);
        let kept = self.checkpoint_kept();
        let base = kept.base();
        let at = self.st.seq;
        let seq = u64::try_from(at).unwrap_or(0);
        let Some(disk) = &mut self.disk else { return Ok(()) };
        let n = disk.store.next() - 1;
        let (since, grown) = (disk.since, disk.grown);
        if self.log_work == LogWork::OffWorld && !std::mem::take(&mut disk.here_once) {
            // The state is held as it is now, and the keys as they are: what the world changes of either from here on
            // is not in what the thread seals and writes. A key the world made for a call that did not commit is the
            // world's to write, and none of the state's.
            let mut keys = self.keys.held();
            let (store, path) = (disk.store.dir().to_path_buf(), disk.path.clone());
            // The full segments are as they are until a forget, which waits for this checkpoint first.
            let (full, salt) = (disk.store.full_segments(), disk.store.salt().map(<[u8]>::to_vec));
            let (say, written) = std::sync::mpsc::sync_channel(1);
            let write = move || {
                let plain = checkpoint_value(&kept.written());
                let made = Checkpoint { n, seq, value: lock_value(&plain, &mut keys, at) };
                // Each person of a state has the key its events were sealed with. A key made here would be one the
                // log does not hold, and what it sealed would open for nobody: the world makes it, and keeps it.
                let said = if keys.take_fresh().is_empty() {
                    let spacing = spacing_of(&made.value);
                    // What archiving the segments before it reads of them is read here too, and not by the world.
                    let ready = |checkpoint| Written {
                        checkpoint,
                        spacing,
                        ready: ready_segments(&store, &full, salt.as_deref()),
                    };
                    write_checkpoint(&store, &made).map(ready).map(Some).map_err(trouble(&path))
                } else {
                    Ok(None)
                };
                // The keys are the world's alone again before it hears of the checkpoint, so what it changed of them
                // meanwhile is put among them at its next change, and no longer kept beside them. And the checkpoint
                // is said before the state the thread held is freed, which nothing waits for: the thread is done
                // with the log.
                drop(keys);
                let _ = say.send(said);
            };
            let writing = std::thread::Builder::new()
                .name("skelpy-checkpoint".into())
                .stack_size(crate::THREAD_STACK)
                .spawn(write);
            return match writing {
                Ok(_) => {
                    disk.aside = Some(Aside { written: Some(written), base, since, grown });
                    Ok(())
                }
                // Not tried again at each turn: after as many events as a checkpoint waits for.
                Err(err) => {
                    disk.since = 0;
                    Err(format!("{}: no thread to write it: {err}", disk.path.display()))
                }
            };
        }
        let value = lock_value(&checkpoint_value(&kept.written()), &mut self.keys, at);
        let Some(disk) = &mut self.disk else { return Ok(()) };
        disk.store.checkpoint(&Checkpoint { n, seq, value: value.clone() }).map_err(trouble(&disk.path))?;
        self.checkpointed(base, spacing_of(&value), since, grown, Vec::new());
        Ok(())
    }

    // A checkpoint is there: the log counts to the next from what it stands for, the world stands from now on on the
    // last checkpoint old enough, as one opened from it does, and the segments before it are archived, those that were
    // made ready for it off this thread as they are.
    fn checkpointed(
        &mut self,
        base: super::checkpoint::Base,
        spacing: u64,
        since: usize,
        grown: u64,
        ready: Vec<Ready>,
    ) {
        let Some(disk) = &mut self.disk else { return };
        disk.since = disk.since.saturating_sub(since);
        disk.grown = disk.grown.saturating_sub(grown);
        disk.last_checkpoint = spacing;
        disk.written.push_back(base);
        let old = self.st.seq - disk.kept_events;
        let mut stand = None;
        while disk.written.front().is_some_and(|base| base.seq <= old) {
            stand = disk.written.pop_front();
        }
        if let Some(base) = stand {
            self.rebase(base);
        }
        // The archive is never needed for the log to be right: one not written now is said, and written at the next
        // checkpoint, or finished when the log is next opened. Once its root seals what it archived, where people's
        // values are in the events archived is let go of: a forget clears them there by deleting their keys.
        match self.archive_old(ready) {
            Ok(()) => self.drop_archived_marks(),
            Err(why) => {
                if let Some(disk) = &mut self.disk {
                    disk.store.stop_archiving();
                }
                self.server_log(format!("the log's old segments could not be archived: {why}"));
            }
        }
    }

    // The checkpoint a forget writes of the state after it, before it takes the others away: the frame it is of.
    fn forget_checkpoint(&mut self) -> Result<Option<u64>, Trouble> {
        let Some(disk) = &self.disk else { return Ok(None) };
        if disk.durable < self.st.log.len() {
            return Ok(None);
        }
        let value = lock_value(&checkpoint_value(&self.checkpoint_kept().written()), &mut self.keys, self.st.seq);
        let Some(disk) = &mut self.disk else { return Ok(None) };
        let n = disk.store.next() - 1;
        let seq = u64::try_from(self.st.seq).unwrap_or(0);
        disk.store.checkpoint(&Checkpoint { n, seq, value: value.clone() })?;
        disk.since = 0;
        disk.grown = 0;
        disk.last_checkpoint = spacing_of(&value);
        Ok(Some(n))
    }

    // The segments of the log that come before the checkpoints it opens from, moved into the archive and sealed; of a
    // program that says how long its log is kept, one checkpoint a day or so kept with them, the events of the archive
    // older than that which hold nothing of a person's that still opens removed, from the segments nothing was removed
    // from since what they depend on changed, with the checkpoints of the archive no longer needed; and the root,
    // which seals the archive, written again when it changed. What it costs is of the segments archived since the last
    // time and of those to look at again, never of the whole archive. A panic in it is said as its failure, and the
    // store archives nothing more until the log is opened again, since what it held of the archive may be half
    // changed; the log is written on.
    fn archive_old(&mut self, ready: Vec<Ready>) -> Result<(), String> {
        let keep = self.prog.log_keep;
        let now = self.st.now();
        let World { disk, keys, .. } = self;
        let Some(disk) = disk else { return Ok(()) };
        let path = disk.path.clone();
        before::let_go(&path).map_err(io_trouble(&path))?;
        let store = &mut disk.store;
        let pass = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<bool, Trouble> {
            let mut changed = store.archive_segments(keep.map(checkpoint_spacing), ready)?;
            // The segments a build before finders archived are given one, a segment's worth of bytes a pass, so `why`
            // and `person` read of them only the events they look up.
            store.find_unfound(SEGMENT_BYTES)?;
            if let Some(keep) = keep {
                let before = now.saturating_sub(keep);
                let holds = |subject: &str| keys.get(subject).is_some();
                changed |= store.prune(before, now, &holds, &mut |frame| !opens_personal(frame, keys, now))?;
                if changed {
                    store.forget_old_checkpoints(before)?;
                }
            }
            Ok(changed)
        }));
        let changed = match pass {
            Ok(changed) => changed.map_err(trouble(&path))?,
            Err(panicked) => {
                let said = panicked
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panicked.downcast_ref::<&str>().copied())
                    .unwrap_or("a panic");
                return Err(format!("{}: archiving stopped: {said}", path.display()));
            }
        };
        if changed {
            self.seal_root()?;
        }
        Ok(())
    }

    // The events up to a checkpoint let go of: the store holds them, read from it when something asks for the whole
    // history, the answer of a call made again, or what a forget clears. Where people's values are in them stays the
    // world's, with where they are in the events it holds.
    fn rebase(&mut self, base: super::checkpoint::Base) {
        let gone = self.st.log.partition_point(|event| event.seq <= base.seq);
        if gone == 0 {
            return;
        }
        // The events kept are moved, and not those let go of, which are the more: to where there is room for as many
        // again, so the next ones are added without moving them once more.
        let mut kept = Vec::with_capacity((self.st.log.len() - gone) * 2);
        kept.extend(self.st.log.drain(gone..));
        let let_go = std::mem::replace(&mut self.st.log, kept);
        self.free(let_go);
        if let Some(disk) = &mut self.disk {
            disk.durable -= gone;
        }
        self.base = Some(base);
    }

    /// What the world let go of freed. Of a large state it is much, and freeing it takes as long as it is much: a
    /// server does it off the world's thread, as it writes the checkpoint that stands for the events it lets go of.
    pub(super) fn free(&self, let_go: impl Send + 'static) {
        if self.log_work == LogWork::OffWorld {
            let _ = std::thread::Builder::new().name("skelpy-free".into()).spawn(move || drop(let_go));
        }
    }

    // The events before the checkpoint that a forget cleared, read from the store, opened, and cleared of the person.
    fn cleared_base(&self, redacted: &[(i64, Value)]) -> Result<Vec<(u64, Value)>, String> {
        let Some(disk) = &self.disk else { return Ok(Vec::new()) };
        let mut out: Vec<(u64, Event)> = Vec::new();
        let earlier = Earlier::of(&self.prog);
        for (seq, id) in redacted {
            let Ok(at) = u64::try_from(*seq) else { continue };
            let place = if let Some(place) = out.iter().position(|(held, _)| *held == at) {
                place
            } else {
                let Some(frame) = disk.store.event(at).map_err(trouble(&disk.path))? else { continue };
                let opened = open_value(&frame, &self.keys, *seq).map_err(|Sealed(why)| why)?;
                let event = rename_event(&self.prog.renames, &event_from(&opened));
                out.push((at, earlier.event(event)));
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
        let frame = self.store()?.event(u64::try_from(seq).ok()?).ok()??;
        let opened = open_value(&frame, &self.keys, seq).ok()?;
        Some(event_from(&opened).result)
    }

    /// Every event of the log, those before the checkpoint the world opened from read from its store, for what reads the
    /// whole history and changes nothing.
    ///
    /// # Errors
    /// When the store does not read.
    pub fn history(&self) -> Result<Vec<Event>, String> {
        let (Some(store), Some(base)) = (self.store(), &self.base) else { return Ok(self.st.log.clone()) };
        let frames = store.events_until(u64::try_from(base.seq).unwrap_or(0)).map_err(trouble(store.dir()))?;
        let mut events = events_of(&self.prog, &frames, &self.keys).map_err(|why| why.join("\n"))?;
        events.extend(self.st.log.iter().cloned());
        Ok(events)
    }

    // The store the events before the world's checkpoint are read from: its log's, or the one it only looks at.
    fn store(&self) -> Option<&Store> {
        self.disk.as_ref().map(|disk| &disk.store).or(self.looked.as_ref())
    }

    /// The last event the log's archive held when its segments were archived; 0 without one.
    pub(crate) fn archived_until(&self) -> i64 {
        self.store().map_or(0, |store| i64::try_from(store.archived_until()).unwrap_or(i64::MAX))
    }

    // The events of the log one of these hashes may find (`crate::log::find`): of those before the checkpoint the world
    // stands on, those the store finds, each read alone; and then each the world holds. What asks holds each to what it
    // asked.
    fn events_found(&self, hashes: &[u64]) -> Result<Vec<Event>, String> {
        let (Some(store), Some(base)) = (self.store(), &self.base) else { return Ok(self.st.log.clone()) };
        let frames = store.found(hashes, u64::try_from(base.seq).unwrap_or(0)).map_err(trouble(store.dir()))?;
        let mut events = events_of(&self.prog, &frames, &self.keys).map_err(|why| why.join("\n"))?;
        events.extend(self.st.log.iter().cloned());
        Ok(events)
    }

    /// The events of the log that may have changed the value a path names, which `why_history` says the changes of:
    /// read of the events before the world's checkpoint are only those that wrote the name, or the row, under any name
    /// it had.
    ///
    /// # Errors
    /// A path that is not a value of the program, or a store that does not read.
    pub fn wrote(&self, path: &str) -> Result<Vec<Event>, String> {
        let found = value_path(&self.prog, path)?;
        let mut names = vec![found.name.as_str()];
        names.extend(self.prog.renames.before(&found.name));
        let hashes: Vec<u64> = match &found.id {
            Some(id) => names.iter().flat_map(|name| [find::row(name, id), find::whole(name)]).collect(),
            None => names.iter().map(|name| find::wrote(name)).collect(),
        };
        self.events_found(&hashes)
    }

    /// The events of the calls a person made, in order: read of the events before the world's checkpoint are only
    /// those they called.
    ///
    /// # Errors
    /// When the store does not read.
    pub fn calls_of(&self, who: &Value) -> Result<Vec<Event>, String> {
        let mut events = self.events_found(&[find::caller(&who.key())])?;
        events.retain(|event| event.caller == *who);
        Ok(events)
    }

    /// The events that hold a value of a person, in order, wherever in them it is: read of the events before the world's
    /// checkpoint are only those a segment's finder says hold one.
    ///
    /// # Errors
    /// When the store does not read.
    pub fn events_with(&self, who: &Value) -> Result<Vec<Event>, String> {
        let mut events = self.events_found(&[find::person(&who.key())])?;
        events.retain(|event| {
            let parts = [&event.writes, &event.args, &event.result, &event.answers, &event.schedule];
            parts.into_iter().any(|part| subjects(part).contains(who))
        });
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

    /// Which log the world's commits are numbered in: the salt of its root, the same after a restart and in a log put
    /// back from a copy of it, or, of a world on no disk, a number drawn when its log began.
    #[must_use]
    pub fn log_name(&self) -> String {
        let salt = self.disk.as_ref().map(Disk::salt);
        salt.unwrap_or_else(|| self.begun.to_string())
    }

    /// The events after which the world's store takes a checkpoint, when it has grown by as many bytes as the last one
    /// too.
    pub fn checkpoint_every(&mut self, events: usize) {
        if let Some(disk) = &mut self.disk {
            disk.every = events.max(1);
        }
    }
}

// How many bytes the log grows by before the checkpoint after this one: its own, but for where people's values are in
// the events, which are of the events since the archive and would put checkpoints further apart the further apart they
// are.
fn spacing_of(checkpoint: &Value) -> u64 {
    let size = |value: &Value| codec::size(value).map_or(0, |size| size as u64);
    let marks =
        checkpoint.field("marks").map_or(0, |marks| size(marks).saturating_sub(size(&Value::List(Vec::new().into()))));
    (size(checkpoint) + 8).saturating_sub(marks)
}

impl Disk {
    fn new(
        prog: &Program,
        path: &Path,
        lock: Arc<Lock>,
        store: Store,
        keys: KeyFile,
        durable: usize,
        last: (i64, i64),
    ) -> Disk {
        Disk {
            aside: None,
            path: path.to_path_buf(),
            lock,
            store,
            keys,
            durable,
            last,
            every: CHECKPOINT_EVERY,
            since: 0,
            grown: 0,
            last_checkpoint: 0,
            here_once: false,
            says: Says::of(prog),
            program: Says::of(prog),
            root_behind: false,
            unlike: None,
            written: std::collections::VecDeque::new(),
            kept_events: KEPT_EVENTS,
        }
    }
}

/// A write of the log the disk refused.
pub(super) struct Refused {
    why: String,
    // Whether the log is to be read again: the world holds what was refused, or the log's end is in doubt.
    held: bool,
}

impl Disk {
    // What the root on the disk says, and whether it is to say something else: `more` when it is for what it says of the
    // world.
    fn read_root(&mut self, root: &Value, more: bool) {
        let said = |name: &str| root.field(name).cloned().unwrap_or(Value::None);
        self.says = Says { header: said("header"), kinds: said("kinds") };
        // A stop between the first key and the root that says it leaves a root that does not.
        let unsaid = self.keys.held().from(&self.salt()).is_some() && said("sealed") != Value::Bool(true);
        self.unlike = if int_of(root, "format") < LOG_FORMAT {
            Some("an earlier version of skelpy wrote the log, and does not read what this one writes")
        } else if self.says == self.program {
            None
        } else {
            Some("this program says other records or kinds than the one before it")
        };
        self.root_behind = more || unsaid || self.unlike.is_some();
    }

    // The keys made since the world last wrote, on disk before any event sealed with them, so an event that is durable
    // always opens, with no wait for the disk when there are none.
    fn write_keys(&mut self, keys: &mut Keys) -> std::io::Result<()> {
        let subjects = keys.take_fresh();
        if subjects.is_empty() {
            return Ok(());
        }
        for subject in &subjects {
            if let Some(key) = keys.get(subject).and_then(key_bytes) {
                self.keys.insert(subject, &key, keys.from(subject))?;
            }
        }
        // The first key of the log: the file says whose keys it holds, and the root, before the event is there, that the
        // log has them.
        let salt = self.salt();
        if self.keys.held().from(&salt).is_none() {
            self.keys.is_of(&salt, 0)?;
            self.root_behind = true;
        }
        self.keys.sync()
    }

    // The salt of the log, by which its keys know it.
    fn salt(&self) -> String {
        self.store.salt().map(hex).unwrap_or_default()
    }

    // Frames appended to the log, on the disk when it returns, and counted to its next checkpoint.
    fn append(&mut self, frames: &[Value]) -> Result<(), String> {
        let bytes = self.store.append(frames).map_err(trouble(&self.path))?;
        self.store.sync().map_err(trouble(&self.path))?;
        self.since += frames.len();
        self.grown += bytes;
        Ok(())
    }
}

impl Says {
    fn of(prog: &Program) -> Says {
        let item = |item: &RecordHeader| {
            let fields = item.fields.iter().flatten().map(|field| Value::text(field.as_str())).collect();
            let mut said = vec![
                ("name", Value::text(item.name.as_str())),
                ("version", Value::Int(item.version)),
                ("hash", Value::text(item.hash.as_str())),
                ("fields", Value::List(fields)),
            ];
            if !item.kinds.is_empty() {
                said.push(("kinds", Value::List(item.kinds.iter().map(|kind| Value::text(kind.as_str())).collect())));
            }
            record(said)
        };
        // A record that no log of the program holds a row of is none of what the log says: one more, or one changed,
        // leaves the log as it was.
        let logged = logged_records(prog);
        let records = schema_header(prog).into_iter().filter(|record| logged.contains(record.name.as_str()));
        let kinds = kind_hashes(prog).into_iter().map(|(name, hash)| (name.into(), Value::text(hash))).collect();
        Says {
            header: Value::List(records.map(|record| item(&record)).collect()),
            kinds: Value::Rec(Rec::sorted(kinds)),
        }
    }
}

// The people of the devices of a log as it opens.
struct People {
    accounts: HashMap<String, Value>,
    // Those the root holds, as one written before they were frames does: each becomes a frame before it is written again.
    unsaved: Vec<Value>,
    // The next identity to hand out after the last who came.
    next: u32,
}

impl People {
    // Those the last checkpoint holds, or an earlier root, and each who came or went after, in the order of the frames.
    fn of(opened: &Opened, start: Option<&CheckpointData>) -> People {
        let mut accounts: HashMap<String, Value> = start
            .iter()
            .flat_map(|start| start.accounts.iter().map(|(device, id)| (device.to_string(), id.clone())))
            .collect();
        let mut unsaved = Vec::new();
        if let Some(Value::Rec(held)) = opened.root.field("accounts")
            && !held.is_empty()
        {
            accounts = held.iter().map(|(device, id)| (device.to_string(), id.clone())).collect();
            unsaved = held.iter().map(|(device, id)| account_frame(device, Some(id), 0)).collect();
        }
        let mut next = 0;
        for frame in opened.frames.iter().filter(|frame| frame_kind(frame) == "account") {
            let device = text_of(frame, "token").to_string();
            match frame.field("id") {
                Some(id @ Value::Id(_)) => accounts.insert(device, id.clone()),
                _ => accounts.remove(&device),
            };
            next = next.max(u32::try_from(int_of(frame, "next")).unwrap_or(0));
        }
        People { accounts, unsaved, next }
    }
}

// A device that came, with its person, or that went, as a frame of the log.
fn account_frame(device: &str, id: Option<&Value>, next: i64) -> Value {
    record(vec![
        ("k", Value::text("account")),
        ("token", Value::text(device)),
        ("id", id.cloned().unwrap_or(Value::None)),
        ("next", Value::Int(next)),
    ])
}
