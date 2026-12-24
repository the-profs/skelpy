//! A log an earlier build wrote, written once as this one writes it (docs/design/personal.md, "A log written before"):
//! an event of a call that wrote, sent, or gave back anything of a person's held what the call was given, what it gave
//! back, and what other systems answered it as they came, where a forget could not clear them. Each is sealed now as the
//! values of the people the event is of.
//!
//! The log is written whole beside itself and takes its own place at one step, as a copy put back does
//! (`log::restore`): a stop before the step leaves the log as it was, to be written again when it is next opened, and one
//! after it is finished then.

use super::World;
use super::compile::Compiled;
use super::disk::{forgets_finished, io_trouble, trouble};
use super::hash_args;
use crate::disk;
use crate::log::keyfile::KeyFile;
use crate::log::keys::{Keys, Sealed, lock_value, open_value};
use crate::log::restore;
use crate::log::store::{Reading, Store, read_root};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::{
    CROSS, Event, LOG_FORMAT, PendingJob, apply_schedule, event_from, event_value, int_of, list_of, same_args,
    set_field, text_of,
};
use skelpy_core::log::frame::frame_kind;
use skelpy_core::value::personal::{Filed, Mark, day_after, seal_value};
use skelpy_core::value::{Personal, Rec, Value, hex};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

// The events the log makes itself, whose arguments are the people and the times they are about, which it reads.
const ITS_OWN: [&str; 7] = ["ack", "close", "else", "forget", "keep", "sent", "then"];

// How many frames are written at once.
const AT_ONCE: usize = 1024;

/// The writing of the events of a log, in their order, as this build writes them.
struct Upgrade<'a> {
    prog: &'a Program,
    c: &'a Compiled,
    keys: Keys,
    // The jobs waiting, each as its event sent it and as it is written now: an event of the clock ran those of its effect
    // and its arguments, and says so now.
    jobs: Vec<(PendingJob, PendingJob)>,
    // The keys of messages that held a person's text, each with what is in its place, by the key as it was.
    names: HashMap<String, String>,
    // The hash of a message whose arguments are sealed now, by its key and the hash it had.
    hashes: HashMap<(String, String), String>,
}

impl<'a> Upgrade<'a> {
    fn new(prog: &'a Program, c: &'a Compiled, keys: Keys) -> Upgrade<'a> {
        Upgrade { prog, c, keys, jobs: Vec::new(), names: HashMap::new(), hashes: HashMap::new() }
    }

    fn mark(&self) -> impl Fn(&str, &str) -> Mark + '_ {
        |record, field| self.c.mark(record, field)
    }

    /// The event as this build writes it.
    fn event(&mut self, event: &Event) -> Event {
        // A row a migration made held what was personal as no one's: it is marked as the program says it is, where the
        // row is of the record as the program has it.
        let now = |record: &str| {
            let written = event.schema.iter().find(|(name, _)| name == record).map(|(_, version)| *version);
            written.is_some_and(|written| self.prog.version.get(record) == Some(&written))
        };
        let mark = |record: &str, field: &str| if now(record) { self.c.mark(record, field) } else { Mark::NoRecord };
        let writes = seal_value(event.writes.clone(), &mark, Some(event.time));
        let event = &Event { writes, ..event.clone() };
        let mut out = event.clone();
        let its_own = ITS_OWN.contains(&event.name.as_str());
        let ops: Vec<Value> = event.schedule.items().iter().map(|op| self.op(op, event.seq)).collect();
        // Everyone whose value the event holds: any of them may be who a plain argument is of.
        let mut filed = Filed::default();
        let mut gone = false;
        let mut note = |value: &Value| {
            walk(value, &mut |held| match held {
                Value::Personal(personal) => filed.add(&personal.subject, personal.until),
                Value::Forgotten => gone = true,
                _ => {}
            });
        };
        note(&event.writes);
        note(&event.args);
        note(&event.result);
        note(&event.answers);
        ops.iter().for_each(&mut note);
        // What a person who is gone may have left in what the call was given is gone with them.
        let keep = |value: &Value| match value {
            Value::None => Value::None,
            _ if gone => Value::Forgotten,
            value => filed.keep(value),
        };
        let theirs = gone || !filed.is_empty();
        let ops: Vec<Value> = if theirs { ops.iter().map(|op| self.key_of(op, event, gone)).collect() } else { ops };
        if theirs && !its_own {
            out.args = Value::List(event.args.items().iter().map(&keep).collect());
            // A refused job says why, which is the program's text.
            if event.result.field("refused").is_none() {
                out.result = keep(&event.result);
            }
            if let Value::List(answers) = &event.answers {
                let kept = answers
                    .iter()
                    .map(|answer| set_field(answer, "answer", keep(answer.field("answer").unwrap_or(&Value::None))));
                out.answers = Value::List(kept.collect());
            }
        }
        out.gate_key = self.gate(&event.gate_key);
        out.schedule = Value::List(self.ran(event, ops).into());
        out
    }

    // What an event sends, with what its effect takes as a person's sealed as theirs. The program as it is says which,
    // as it compiles only when a message says each.
    fn op(&mut self, op: &Value, seq: i64) -> Value {
        let mut out = op.clone();
        let at = int_of(op, "at");
        let mut changed = false;
        for (name, args) in [("name", "args"), ("undo", "undoArgs"), ("then", "thenArgs")] {
            let was = list_of(op.field(args));
            if was.is_empty() || !text_of(op, "db").is_empty() && name == "name" {
                continue;
            }
            let now = self.filed(text_of(op, name), &was, at);
            if now != was {
                changed |= name == "name";
                out = set_field(&out, args, Value::List(now.into()));
            }
        }
        let (key, hash) = (text_of(op, "key"), text_of(op, "hash"));
        if changed && !key.is_empty() {
            // The hash of a text as it was could be found again by trying texts: it is made with the person's key now.
            let sealed = hash_args(&mut self.keys, &list_of(out.field("args")), seq);
            self.hashes.insert((key.to_string(), hash.to_string()), sealed.clone());
            out = set_field(&out, "hash", Value::text(sealed));
        }
        out
    }

    fn filed(&self, effect: &str, args: &[Value], due: i64) -> Vec<Value> {
        let named = self.prog.renames.get(effect).map_or(effect, String::as_str);
        let code = self.c.effect_at.get(named).map(|at| &self.c.effects[*at]);
        let params: Vec<_> =
            code.map(|code| code.params.iter().filter(|param| !param.secret).collect()).unwrap_or_default();
        args.iter()
            .enumerate()
            .map(|(place, arg)| {
                let arg = seal_value(arg.clone(), &self.mark(), Some(due));
                let subject = params
                    .get(place)
                    .filter(|_| params.len() == args.len() && !matches!(arg, Value::Personal(_) | Value::Forgotten))
                    .and_then(|param| param.personal.as_deref())
                    .and_then(|whose| params.iter().position(|other| *other.name == *whose))
                    .and_then(|at| args.get(at));
                let Some(subject) = subject else { return arg };
                let until = code.and_then(|code| code.keep).map(|keep| day_after(due, keep));
                let subject = subject.reveal().clone();
                Value::Personal(Arc::new(Personal { subject, value: arg, until, readers: Vec::new() }))
            })
            .collect()
    }

    // The key of a message that is a text of a person's, or, of an event whose people are gone, a text it was given: in
    // its place is one that says nothing, the same wherever the log says it.
    fn key_of(&mut self, op: &Value, event: &Event, gone: bool) -> Value {
        let key = text_of(op, "key");
        let Some((name, text)) = key.split_once("|t:") else { return op.clone() };
        let mut theirs = false;
        let mut compare = |held: &Value| {
            if let Value::Text(held) = held {
                theirs |= !held.is_empty() && (held.contains(text) || text.contains(&**held));
            }
        };
        if gone {
            walk(&event.args, &mut compare);
        } else {
            for value in [&event.writes, &event.args] {
                walk(value, &mut |held| {
                    if let Value::Personal(personal) = held {
                        walk(&personal.value, &mut compare);
                    }
                });
            }
        }
        if !theirs || text.is_empty() {
            return op.clone();
        }
        let now = self.names.entry(key.to_string()).or_insert_with(|| {
            let mut bytes = [0u8; 16];
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
                .expect("the system's randomness");
            format!("{name}|x:{}", hex(&bytes))
        });
        set_field(op, "key", Value::text(now.as_str()))
    }

    // The key a message was taken by, with what is in the place of a person's text, and of the hash it had.
    fn gate(&self, gate: &str) -> String {
        let Some(body) = gate.strip_prefix(CROSS) else { return gate.to_string() };
        let (key, rest) = body.split_once('\0').map_or((body, None), |(key, rest)| (key, Some(rest)));
        let now = match key.strip_prefix('~').and_then(|mark| mark.split_once(':')) {
            Some((hash, of)) => {
                let hash = self.hashes.get(&(of.to_string(), hash.to_string())).map_or(hash, String::as_str);
                format!("~{hash}:{}", self.names.get(of).map_or(of, String::as_str))
            }
            // The `then` and the `else` of a message, and what a node sends on, end with its key.
            None => match self.names.iter().find(|(was, _)| key.ends_with(was.as_str())) {
                Some((was, now)) => format!("{}{now}", &key[..key.len() - was.len()]),
                None => key.to_string(),
            },
        };
        rest.map_or_else(|| format!("{CROSS}{now}"), |rest| format!("{CROSS}{now}\0{rest}"))
    }

    // What the event sends, and the jobs it ran, said by what they are: their arguments no longer say it, since those of
    // the event are sealed. A build before said nothing, and a job was known by its effect and its arguments.
    fn ran(&mut self, event: &Event, ops: Vec<Value>) -> Vec<Value> {
        let mut out = ops;
        let fired = event.args.items().to_vec();
        let clock = event.caller == Value::Id([0; 16]);
        let mut ran = Vec::new();
        let was = event.schedule.items();
        if !was.is_empty() || (clock && !self.jobs.is_empty()) {
            let open: Vec<PendingJob> = self.jobs.iter().map(|(job, _)| job.clone()).collect();
            let kept =
                |jobs: &[(PendingJob, PendingJob)], job: &PendingJob| jobs.iter().find(|(one, _)| one == job).cloned();
            let before = std::mem::take(&mut self.jobs);
            let mut now: Vec<(PendingJob, PendingJob)> = Vec::new();
            for job in apply_schedule(was, open, None, event.seq) {
                if let Some(held) = kept(&before, &job) {
                    now.push(held);
                } else if let Some(at) = was.iter().position(|op| {
                    text_of(op, "op") == "after"
                        && text_of(op, "name") == job.name
                        && int_of(op, "at") == job.at
                        && list_of(op.field("args")) == job.args
                }) {
                    let args = list_of(out[at].field("args"));
                    now.push((job.clone(), PendingJob { args, ..job }));
                }
            }
            now.retain(|(job, sealed)| {
                let runs = clock
                    && job.sent.is_none()
                    && job.name == event.name
                    && job.at <= event.time
                    && same_args(&job.args, &fired);
                if runs {
                    ran.push(super::clock::ran(sealed));
                }
                !runs
            });
            self.jobs = now;
        }
        out.extend(ran);
        out
    }
}

// Each value inside one, and the value itself, a person's among them.
fn walk(value: &Value, visit: &mut impl FnMut(&Value)) {
    visit(value);
    match value {
        Value::List(items) => items.iter().for_each(|item| walk(item, visit)),
        Value::Rec(rec) => rec.iter().for_each(|(_, item)| walk(item, visit)),
        Value::Tuple(items) => items.iter().for_each(|item| walk(item, visit)),
        Value::Map(map) => map.iter().for_each(|(_, item)| walk(item, visit)),
        Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => walk(inner, visit),
        Value::Personal(personal) => walk(&personal.value, visit),
        _ => {}
    }
}

impl World {
    /// How many of the events of the log this world was read from hold what a call was given as it was, though it wrote,
    /// sent, or gave back something of a person's: those of a log of an earlier build, which the next server that opens
    /// it writes again.
    #[must_use]
    pub fn held_plain(&self) -> usize {
        if self.read_format >= LOG_FORMAT {
            return 0;
        }
        let mut upgrade = Upgrade::new(&self.prog, &self.c, self.keys.clone());
        let events = self.st.log.iter().map(|event| (event, upgrade.event(event)));
        events.filter(|(was, now)| was != &now).count()
    }

    /// The log at a path written as this build writes it, when an earlier one wrote it, and said in the server's log.
    ///
    /// # Errors
    /// When the log does not read, or the disk refuses: the log is then as it was.
    pub(crate) fn upgraded(&mut self, path: &Path) -> Result<(), String> {
        let changed = upgrade(&self.prog, self, path)?;
        if changed > 0 {
            self.server_log(format!(
                "log: {changed} event{} an earlier version wrote with what a call was given as it was, sealed now: a copy made before holds {} still, so make a new one and delete it",
                if changed == 1 { "" } else { "s" },
                if changed == 1 { "it" } else { "them" }
            ));
        }
        Ok(())
    }
}

// The log at a path, which this process holds, written as this build writes it when an earlier one wrote it and it may
// hold something of a person's: how many of its events changed.
fn upgrade(prog: &Program, world: &World, path: &Path) -> Result<usize, String> {
    let Some(root) = read_root(path) else { return Ok(0) };
    let io = io_trouble(path);
    let mut keys = KeyFile::open(&path.join("keys")).map_err(&io)?;
    if int_of(&root, "format") >= LOG_FORMAT || !world.c.personal && keys.keys().subjects().is_empty() {
        return Ok(0);
    }
    let (store, opened) = Store::open(path, Reading::FromCheckpoint).map_err(trouble(path))?;
    super::journal::readable(prog, &opened.root).map_err(|why| why.join("\n"))?;
    // The keys a stop left of a forget the log holds go before anything is opened with them.
    forgets_finished(path, &mut keys, opened.last_seq()).map_err(&io)?;
    if store.archive().is_some_and(crate::log::archive::Archive::removed_any) {
        return Err(format!(
            "{}: an earlier build of this version removed events of the log's archive, and it is not written again: start from a copy made before, with skelpy restore",
            path.display()
        ));
    }
    let made = restore::beside(path);
    let shown = trouble(&made);
    disk::remove_all(&made).map_err(io_trouble(&made))?;
    let mut upgrade = Upgrade::new(prog, &world.c, keys.keys().clone());
    let mut salt = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut salt).expect("the system's randomness");
    let Value::Rec(root) = root else { return Ok(0) };
    let root = [
        ("format", Value::Int(LOG_FORMAT)),
        ("salt", Value::text(hex(&salt))),
        ("archive", Value::None),
        ("events", Value::List(Vec::new().into())),
    ]
    .into_iter()
    .fold(root.fields(), |mut fields, (name, value)| {
        fields.retain(|(held, _)| **held != *name);
        fields.push((name.into(), value));
        fields
    });
    let mut new = Store::create(&made, &Value::Rec(Rec::sorted(root))).map_err(&shown)?;
    let (mut changed, mut frames) = (0, Vec::new());
    let mut failed = None;
    store
        .each_frame(&mut |frame| {
            let frame = if frame_kind(&frame).is_empty() {
                let seq = int_of(&frame, "seq");
                let was = open_value(&frame, &upgrade.keys, seq).map_err(|Sealed(why)| why);
                let was = match was {
                    Ok(was) => was,
                    Err(why) => {
                        failed.get_or_insert(why);
                        return Ok(());
                    }
                };
                let event = event_from(&was);
                let written = upgrade.event(&event);
                changed += usize::from(written != event);
                let now = event_value(&written);
                lock_value(&now, &mut upgrade.keys, seq)
            } else {
                frame
            };
            frames.push(frame);
            if frames.len() >= AT_ONCE {
                new.append(&std::mem::take(&mut frames))?;
            }
            Ok(())
        })
        .map_err(&shown)?;
    if let Some(why) = failed {
        disk::remove_all(&made).map_err(io_trouble(&made))?;
        return Err(format!("{}: {why}", path.display()));
    }
    if !frames.is_empty() {
        new.append(&frames).map_err(&shown)?;
    }
    new.sync().map_err(&shown)?;
    drop((new, store));
    // The keys made since are on the disk with the events they seal, before those are the log's.
    let fresh = upgrade.keys.take_fresh();
    let mut file = KeyFile::open(&made.join("keys")).map_err(io_trouble(&made))?;
    for subject in &fresh {
        if let Some(key) = upgrade.keys.get(subject).and_then(crate::log::takeover::key_bytes) {
            file.insert(subject, &key, upgrade.keys.from(subject)).map_err(io_trouble(&made))?;
        }
    }
    file.sync().map_err(io_trouble(&made))?;
    drop((file, keys));
    restore::take_place(path, &made).map_err(&io)?;
    Ok(changed)
}
