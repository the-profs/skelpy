//! The world: a program's state and what changes it (docs/design/foundation.md, "The runtime"). Each call of an
//! effect runs its statements on the state as it is, and what it wrote is committed as one event, or nothing is; the
//! clock runs what falls due; a test runs its lines one after another, with every invariant held after each.
//!
//! The world is split by concern: `compile` makes the code each statement runs once, `scope` gives the evaluator the
//! names and hooks of a call, `call` runs and commits a call, `stmt` runs the statements, `clock` runs what falls due,
//! `forget` takes a person away, `session` keeps the windows, and `test` runs the tests.

mod awaited;
mod bench;
mod call;
mod checkpoint;
mod clock;
mod compile;
mod crossing;
mod disk;
mod flow;
pub mod forget;
mod gatekeys;
mod journal;
mod marks;
mod network;
mod node;
pub mod operator;
mod queue;
mod reach;
mod rows;
mod said;
mod scope;
pub mod serve;
mod session;
mod simulate;
mod stmt;
mod surface;
mod tenant;
mod test;
mod total;
mod tried;
mod upgrade;
pub mod window;

pub use bench::{Cost, Measured};
pub use call::{Kept, Outcome, Woken};
pub use disk::Copied;
pub use journal::{Root, SealedAway};
pub use node::{Elsewhere, Shown, Together, UpTo, Whole};
pub use said::ServerLog;
pub use simulate::{Broken, ClusterRun, Random, Simulated};
pub use test::{Failed, Ran, Stopped, Tests};
pub use tried::Narrow;

use compile::Compiled;
use queue::Slots;
use scope::Releases;
use session::Sessions;
use skelpy_core::check::program::Program;
use skelpy_core::eval::Stop;
use skelpy_core::eval::machine::Machine;
use skelpy_core::hash::{Hash, Sha256};
use skelpy_core::log::earlier::as_before;
use skelpy_core::log::event::{Event, args_hash};
use skelpy_core::log::jobs::Jobs;
use skelpy_core::log::outbox::Outbox;
use skelpy_core::log::sent::Sent;
use skelpy_core::value::personal::{Forgotten, people_of};
use skelpy_core::value::{Value, codec};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::log::keys::Keys;
use crate::outside::Fault;

// What a secret holds: what its variable of the environment holds, its file, or the address it connects to.
fn material(secret: &skelpy_core::syntax::ast::Secret) -> String {
    match (&secret.source, &secret.file) {
        (skelpy_core::syntax::ast::Source::Connect, _) => secret.env.clone(),
        (_, Some(file)) => file.clone(),
        _ => std::env::var(&secret.env).unwrap_or_default(),
    }
}

/// When a world without a clock starts, as the first build's does: 14 November 2023.
const START: i64 = 1_700_000_000_000;

/// The quotas of a caller: the jobs of `after` waiting, the calls an hour, and the bytes of arguments an hour.
use skelpy_core::bounds::{AFTER_QUOTA, BYTE_QUOTA, CALL_QUOTA};

/// Where a world's new identities come from: the system's randomness, or a seed's, the same on every machine.
#[derive(Clone, Copy, Debug)]
pub enum Ids {
    /// The system's randomness.
    Random,
    /// The identities of a seed (docs/spec/seed.md).
    Seeded(u32),
}

impl Ids {
    // The name a world of its own sends its messages from.
    fn origin(self) -> String {
        match self {
            Ids::Seeded(seed) => format!("w{seed}"),
            Ids::Random => random_word(),
        }
    }
}

/// Why the statements of a call or a test stopped, or what a window reads.
#[derive(Clone, Debug, PartialEq)]
pub enum Thrown {
    /// The call ends with an outcome, and what the server's log says of it.
    Halt {
        /// The outcome, `forbidden` or `busy`.
        failure: String,
        /// What the server's log says.
        detail: Option<String>,
    },
    /// `reject "text"`.
    Reject(String),
    /// A mistake met as the program runs, or a line of a test that does not hold.
    Error(String),
    /// The call asked another system, and waits for its answer off the world: it is run again once it is there.
    Wait,
    /// A `?` or a `return` ended the effect with what it gives back, and what the effect did stands.
    Gave(Value),
    /// A line of a test that does not hold.
    Stopped(Box<Stopped>),
}

impl Thrown {
    fn halt(failure: &str) -> Thrown {
        Thrown::Halt { failure: failure.to_string(), detail: None }
    }

    /// What it says, to who runs the program: of a failure, why.
    #[must_use]
    pub fn said(&self) -> &str {
        match self {
            Thrown::Halt { failure, detail } => detail.as_ref().unwrap_or(failure),
            Thrown::Reject(text) | Thrown::Error(text) => text,
            Thrown::Wait => "waiting",
            Thrown::Gave(_) => "ended before its last line",
            Thrown::Stopped(stopped) => &stopped.why,
        }
    }
}

impl From<Stop> for Thrown {
    fn from(stop: Stop) -> Thrown {
        match stop {
            Stop::Said(text) => Thrown::Error(text),
            Stop::Halt { failure, detail } => Thrown::Halt { failure, detail },
            Stop::Wait => Thrown::Wait,
            Stop::Gave(value) => Thrown::Gave(value),
            Stop::Spent(at) => Thrown::Error(Stop::spent(&at)),
        }
    }
}

/// What a call keeps while it runs, put aside for a call it makes and put back after: the shared names it read, what
/// it sends, what `declassify` let out, the people it forgets, the people whose values it writes, sends, or gives back,
/// what it gives back, the key of the gate it came through, and the steps it has left.
#[derive(Default)]
pub(crate) struct Turn {
    reads_on: bool,
    // The statement that stopped it, the innermost, which the server's log says.
    stopped_at: Option<skelpy_core::errors::Span>,
    reads: Vec<(Arc<str>, i64)>,
    schedule: Vec<Value>,
    declassify: Value,
    forgets: Vec<Value>,
    filed: skelpy_core::value::personal::Filed,
    // What came back from each system the call asked, in the order it asked, which its event keeps.
    answers: Vec<Value>,
    result: Value,
    gate_key: String,
    forced_gate_key: String,
    // The message its call takes, when an effect follows what comes of it.
    forced_next: Option<Box<skelpy_core::log::event::Crossing>>,
    // What it tells the window that made it, which hears it once the call commits.
    tells: Vec<Tell>,
    // While its effect computes. What is read outside a call, and to tell the windows of one, has steps of its own.
    steps: Option<Steps>,
}

/// The steps of a call, which its `allow`, its lines, and the effects it calls take from (`bounds::STEPS`).
struct Steps {
    // The effect called, and how many it says a call of it takes.
    of: Arc<str>,
    given: u64,
    left: u64,
}

impl Steps {
    fn new(code: &compile::EffectCode) -> Steps {
        Steps { of: code.name.clone(), given: code.steps, left: code.steps }
    }
}

/// A thing a window is told when the call that tells it commits.
#[derive(Clone, Debug)]
pub struct Tell {
    /// What it says: `go`, `back`, `scroll`, `focus`, or `download`; `set`, a value the window keeps changed by `=`; or
    /// `stays`, of a `go` to a screen its person may not open.
    pub op: String,
    /// The screen, the word, or the name it is about.
    pub arg: String,
    /// What it gives with it, a value set its one.
    pub args: Vec<Value>,
    /// The window it is said to.
    pub who: Arc<str>,
    /// The organisation a screen it goes to is in.
    pub tenant: Option<Value>,
}

/// What of a write a commit knows: the slots of the rows it touched, or that it wrote the whole of the name.
#[derive(Clone, Debug)]
pub(crate) enum Touched {
    Rows(Vec<skelpy_core::value::list::Slot>),
    Whole,
}

/// The state of a program and its history.
#[derive(Clone)]
pub(crate) struct State {
    /// Each shared value, by its place among the program's shared names.
    pub(crate) shared: Vec<Value>,
    /// What the call now running wrote, by the same places; none outside a call.
    pub(crate) draft: Option<Vec<Option<Value>>>,
    /// Whether an event wrote each shared value, so it is the log's and not only how the program starts.
    pub(crate) written: Vec<bool>,
    /// Whether each collection's rows are all known by an `id`, when it is known.
    pub(crate) keyed: Vec<Option<bool>>,
    /// What a test said its state starts from.
    pub(crate) starts: Vec<Option<Value>>,
    pub(crate) sessions: Sessions,
    pub(crate) present: HashSet<Arc<str>>,
    pub(crate) log: Vec<Event>,
    pub(crate) seq: i64,
    pub(crate) time: i64,
    /// The time of the event being made, fixed when its call starts, so `now`, an `after`, and the event agree.
    pub(crate) turn_time: Option<i64>,
    pub(crate) pending: Jobs,
    pub(crate) outbox: Outbox,
    /// Where each person's values are, and the people whose forget is done.
    pub(crate) marks: marks::Marks,
    pub(crate) forget_done: Forgotten,
    pub(crate) clock_id: Value,
    pub(crate) operator_id: Value,
    /// Each gate's identity, by its place among the gates, and each secret, as a program reads them.
    pub(crate) gates: Vec<(Arc<str>, Value)>,
    pub(crate) secrets: Vec<(Arc<str>, Value)>,
    /// What each secret holds, by the same places: what its variable of the environment holds, its file, or its
    /// address; empty when there is none.
    pub(crate) material: Vec<String>,
    /// Of each shared name a place reads only part of, the field its rows belong to an organisation by.
    pub(crate) by: Vec<Option<Arc<str>>>,
    /// Where the call now running is among the organisations, whether its caller is a guest there, and each kept
    /// collection as it reads it there, found when first read.
    pub(crate) place: Option<tenant::Place>,
    pub(crate) guest: bool,
    pub(crate) views: Vec<std::cell::OnceCell<Value>>,
    /// Of each collection of the rows of a domain, the place of its roots and the field its rows belong to one by; the
    /// domain the call now running works in, its roots' place and its root's Id; and each collection of it as the call
    /// reads it, found when first read.
    pub(crate) domain_of: Vec<Option<(usize, Arc<str>)>>,
    pub(crate) domain: Option<(usize, Value)>,
    pub(crate) in_domain: Vec<std::cell::OnceCell<Value>>,
    /// On a node of a cluster, what it last received of the other nodes' state; and, found when first read, each name
    /// with the copy: a replica as an effect reads it, and every name as a window of the node reads it, when `seeing`.
    pub(crate) copies: Option<node::Copies>,
    pub(crate) seen: Vec<std::cell::OnceCell<Value>>,
    pub(crate) seeing: bool,
    /// Whether each shared name is a replica.
    pub(crate) replicas: Vec<bool>,
}

impl State {
    // The state a program starts from, before its starts are worked out: each shared value none, no window, no event.
    fn new(prog: &Program, c: &Compiled) -> State {
        let count = c.shared.len();
        let mut operator = [0u8; 16];
        operator[0] = 1;
        let secrets = prog
            .secrets()
            .map(|secret| (Arc::from(secret.name.as_str()), Value::Tag(format!("secret:{}", secret.name).into())))
            .collect();
        let by = c
            .shared
            .iter()
            .map(|name| {
                let tenant = prog.tenant.as_ref()?;
                tenant::kept(tenant, name).then(|| Arc::from(tenant::by_field(tenant, name)))
            })
            .collect();
        State {
            shared: vec![Value::None; count],
            draft: None,
            written: vec![false; count],
            keyed: vec![None; count],
            starts: vec![None; count],
            sessions: Sessions::default(),
            present: HashSet::new(),
            log: Vec::new(),
            seq: 0,
            time: START,
            turn_time: None,
            pending: Jobs::default(),
            outbox: Outbox::default(),
            marks: marks::Marks::default(),
            forget_done: Forgotten::default(),
            clock_id: numbered_id(0),
            operator_id: Value::Id(operator),
            gates: Vec::new(),
            secrets,
            material: prog.secrets().map(material).collect(),
            by,
            domain_of: c
                .shared
                .iter()
                .map(|name| {
                    let (roots, field) = prog.domains.of(name)?;
                    Some((*c.shared_at.get(roots)?, Arc::from(field)))
                })
                .collect(),
            domain: None,
            in_domain: (0..count).map(|_| std::cell::OnceCell::new()).collect(),
            place: None,
            guest: false,
            views: (0..count).map(|_| std::cell::OnceCell::new()).collect(),
            copies: None,
            seen: (0..count).map(|_| std::cell::OnceCell::new()).collect(),
            seeing: false,
            replicas: c
                .shared
                .iter()
                .map(|name| prog.shared_of(name).is_some_and(|one| one.replica_of.is_some()))
                .collect(),
        }
    }

    /// Where the event of a number is among those held in memory, when it is one of them. They follow one another, so
    /// it is that many after the first; were one ever missing between them, it is looked for.
    pub(crate) fn event_at(&self, seq: i64) -> Option<usize> {
        let after = usize::try_from(seq.checked_sub(self.log.first()?.seq)?).ok()?;
        match self.log.get(after) {
            Some(event) if event.seq == seq => Some(after),
            _ => self.log.binary_search_by_key(&seq, |event| event.seq).ok(),
        }
    }

    /// What was found of the names as they are read is found again: the state or the copy changed.
    pub(crate) fn unsee(&mut self) {
        self.views.iter_mut().for_each(|view| *view = std::cell::OnceCell::new());
        self.in_domain.iter_mut().for_each(|view| *view = std::cell::OnceCell::new());
        self.seen.iter_mut().for_each(|seen| *seen = std::cell::OnceCell::new());
    }

    /// What was found of one name when first read is found again.
    pub(crate) fn unsee_at(&mut self, at: usize) {
        self.views[at] = std::cell::OnceCell::new();
        self.in_domain[at] = std::cell::OnceCell::new();
        self.seen[at] = std::cell::OnceCell::new();
    }

    /// A shared value as a window reads it: on a node of a cluster, with the copy of the other nodes.
    pub(crate) fn seen_value(&self, at: usize) -> Value {
        match &self.copies {
            Some(copies) => copies.merged(at, &self.shared[at]),
            None => self.shared[at].clone(),
        }
    }

    /// A shared value as a window reads it while a call runs: what the call wrote so far, or what is there.
    pub(crate) fn drafted_value(&self, at: usize) -> Value {
        match (self.draft.as_ref().and_then(|draft| draft[at].as_ref()), &self.copies) {
            (Some(written), Some(copies)) => copies.merged(at, written),
            (Some(written), None) => written.clone(),
            (None, _) => self.seen_value(at),
        }
    }

    // A shared value with the copy of the other nodes, for a node that holds one: a replica always, and every name as
    // a window of the node reads it.
    fn own(&self, at: usize) -> &Value {
        match &self.copies {
            Some(copies) if self.seeing || self.replicas[at] => {
                self.seen[at].get_or_init(|| copies.merged(at, &self.shared[at]))
            }
            _ => &self.shared[at],
        }
    }

    /// A shared value as the call now running reads it: what it wrote, or what is there, of a kept collection only
    /// the rows of the organisation it runs in.
    pub(crate) fn read(&self, at: usize) -> &Value {
        // Inside a domain, a collection of its rows is the rows of its root, found when first read after a write.
        if let Some((field, key)) = self.domain_rows(at) {
            return self.in_domain[at]
                .get_or_init(|| tenant::view_of(field, self.whole(at), &tenant::Place::Inside(key.clone())));
        }
        self.whole(at)
    }

    /// A shared value as the call now running writes it: what it wrote, or what is there, of a kept collection only the
    /// rows of the organisation it runs in; of a collection of a domain's rows, every domain's.
    pub(crate) fn whole(&self, at: usize) -> &Value {
        if let Some(written) = self.draft.as_ref().and_then(|draft| draft[at].as_ref()) {
            return written;
        }
        self.placed(at)
    }

    /// Of a collection of the rows of the domain the call now running works in, the field its rows name their root by,
    /// and the root.
    pub(crate) fn domain_rows(&self, at: usize) -> Option<(&Arc<str>, &Value)> {
        match (&self.domain, &self.domain_of[at]) {
            (Some((roots, key)), Some((of, field))) if roots == of => Some((field, key)),
            _ => None,
        }
    }

    // A shared value as the place of the call now running reads it: of a kept collection, the organisation's rows.
    pub(crate) fn placed(&self, at: usize) -> &Value {
        match (&self.place, &self.by[at]) {
            (Some(place), Some(by)) if *place != tenant::Place::Across => {
                self.views[at].get_or_init(|| tenant::view_of(by, self.own(at), place))
            }
            _ => self.own(at),
        }
    }

    /// The domain the calls work in from now, and the one before; what a call read there is read again.
    pub(crate) fn set_domain(&mut self, domain: Option<(usize, Value)>) -> Option<(usize, Value)> {
        self.in_domain.iter_mut().for_each(|view| *view = std::cell::OnceCell::new());
        std::mem::replace(&mut self.domain, domain)
    }

    /// The place the calls run in from now, and the one before; what a call read there is read again.
    pub(crate) fn set_place(&mut self, place: Option<tenant::Place>, guest: bool) -> (Option<tenant::Place>, bool) {
        self.unsee();
        let before = (self.place.take(), self.guest);
        self.place = place;
        self.guest = guest;
        before
    }

    /// The time `now` reads.
    pub(crate) fn now(&self) -> i64 {
        self.turn_time.unwrap_or(self.time)
    }
}

/// How the messages a commit sends are delivered: at once, as a server delivers them, or one by one, in an order of
/// its own, as a simulation does; and whether they are being delivered now, which a commit inside a delivery does not
/// start again.
#[derive(Clone, Copy, Debug)]
pub struct Delivery {
    /// Whether at once.
    pub auto: bool,
    running: bool,
}

/// Who does the slow work of a world's log (docs/design/disk.md): the world's thread, each when the commit that makes
/// it due returns, as a command and a test expect it; or threads of their own, as a server has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogWork {
    OnWorld,
    OffWorld,
}

/// A program running.
pub struct World {
    prog: Arc<Program>,
    c: Arc<Compiled>,
    st: State,
    turn: Turn,
    rel: Releases,
    keys: Keys,
    ids: Ids,
    next_id: u32,
    ids_from: u32,
    machine: Machine,
    // A machine for what a hook works out while the first runs: a message's `allow`.
    spare: Machine,
    // What the call now running wrote, in order, and what it touched of each name; none outside a call.
    writes: Option<Vec<(usize, Value)>>,
    touched: Vec<Option<Touched>>,
    // Of each collection of the rows of a domain, how many of the rows the call now running touched are known to be its
    // own to write: those a call it made in a domain put back, and those it wrote outside any domain that were checked.
    domain_checked: Vec<usize>,
    depth: usize,
    slots: Slots,
    tells: Vec<Tell>,
    // What the lines of a test keep of it between them.
    test: test::Testing,
    gate_keys: gatekeys::GateKeys,
    usage: queue::Buckets,
    // The messages this log sent and took, by their keys.
    sent: Sent,
    every: Vec<clock::EveryJob>,
    // When a server first had each job of `every` that had not run yet, by its key, as the root of the log says it.
    placed: std::collections::BTreeMap<String, i64>,
    // The organisation a message, a job, or a test gives the calls it makes, over a window's: none when it gives none,
    // and some of none when it says the call runs in none.
    given_tenant: tenant::Given,
    // The organisations taken away whose rows are still there: found once from the state, and then from each write
    // that takes one away.
    closing: Option<Vec<Value>>,
    // The roots of domains taken away whose rows are still there, each by the place of its collection: found once from
    // the state, and then from each write that takes one away.
    dropping: Option<Vec<(usize, Value)>>,
    // How many times each message that was not delivered was tried, by its key and its intention.
    retries: HashMap<(String, i64), u32>,
    // The job the clock is running now, so its event says which job it is.
    running: clock::Running,
    // The commits of one pass of the clock are one change to the people watching.
    carrying: bool,
    // The time the clock's pass is at, which the events it makes are stamped with.
    due_now: Option<i64>,
    // The answers of the calls a window gave an id.
    answers: call::Answers,
    // The calls that wait behind another.
    waiters: Vec<call::Waiter>,
    // The calls of windows that waited and have run since, for the server to answer.
    woken: Vec<call::Woken>,
    // The calls that wait off the world for what they asked of another system, by their tickets; what they asked, for
    // the server to do; the last ticket; and the answers a call is run again with.
    suspended: HashMap<u64, call::Suspended>,
    asked_by: HashMap<u64, u64>,
    asks: Vec<(u64, crate::outside::Ask)>,
    tickets: u64,
    // The calls a forget ended while they waited, and what was on its way to other systems when it did.
    ended: call::Ended,
    // The reads that wait for the writes sent before them; and what each write came to that a server sent off the world,
    // once answered.
    after_writes: Vec<call::AfterWrites>,
    written: HashMap<String, Result<crate::outside::Written, Fault>>,
    // While a round of messages is delivered, the writes of files of SQLite it would make inside the turn, which are
    // made together once the round has gone through its messages.
    together: Option<Vec<skelpy_core::log::outbox::JobId>>,
    rerun: Option<call::Rerun>,
    // While the log is let go of for a new version, what other systems answered meanwhile, given to the world once it
    // takes the log back: a call that committed then would be answered and never be on the disk.
    answered_meanwhile: Option<Vec<(u64, Result<crate::outside::Answer, Fault>)>>,
    // Of a log read whose archive no longer holds every event, what the state at an instant is worked out from.
    rewinding: Option<journal::Rewinding>,
    // Whether the call now running is one run again with an answer.
    again: bool,
    // What makes the call about to run, should it wait off the world; whether the call just run is parked, waiting off
    // the world for what it asked of another system or waiting behind another call, so it ends later and not now; the
    // messages whose call waits, by their keys, which are not taken again meanwhile; and what a message is taken again
    // with, by its key, once its call does not wait any more.
    made_by: call::Origin,
    parked: Option<call::Parked>,
    calling: HashSet<String>,
    heard: HashMap<String, call::Heard>,
    /// How the messages a commit sends are delivered.
    pub delivery: Delivery,

    // The message taken last, whose key the call it runs is done under.
    last_crossing: Option<skelpy_core::log::event::Crossing>,
    // What the world calls itself in the messages it sends; and a number of this opening of its log, which no other has.
    origin: String,
    opened: i64,
    // Which log its commits are numbered in, of a world on no disk: `opened` as it was when the log began.
    begun: i64,
    // The messages of other logs this one took, by their keys, with the people in them.
    deliveries: Vec<skelpy_core::log::event::Delivery>,
    /// The server's log.
    pub logs: ServerLog,
    screen: Arc<str>,
    // The arguments of the screen a window went to last.
    effect_texts: HashMap<Arc<str>, Value>,
    // What the windows were sent, and what changed since.
    surf: surface::Surface,
    /// What the windows are sent under `skelpy dev`.
    pub dev: Dev,
    // Where the log is kept on disk, for a world opened on one; and the write the disk refused, after which nothing more
    // is committed until it takes one again.
    disk: Option<disk::Disk>,
    disk_failed: Option<disk::Refused>,
    // What the server keeps of devices and sockets, and its wall clock.
    // What windows found wrong with their pages, each said once.
    audited: HashSet<String>,
    devices: serve::Devices,
    operator: operator::Operator,
    // Why a row of the log could not be brought to the version of its record now, which refuses the log.
    unmigrated: Option<String>,
    // The version of each record whose fields the header of the log being read says, while it is read: a row of another
    // record, or at a version after, is held to its record. None when every row is of what the header says.
    rows_said: Option<HashMap<String, i64>>,
    // What is said of the log the world was read from; of a log of today's, for one it began.
    read_from: journal::ReadFrom,
    // Whether commits are held for the server's turn, to share one wait for the disk.
    holding: bool,
    log_work: LogWork,
    // The people the commit being saved forgets, whose keys go once it is on disk, and the events that held their
    // values, which a log that removes its old events looks at again where its archive holds them.
    forgetting: Vec<String>,
    redacted: Vec<i64>,
    // What a world opened from a checkpoint keeps of the events before it, and where its messages stood.
    base: Option<checkpoint::Base>,
    // Of a world that only looks a few events of its log up, as `why` and `person` do, the store it reads the events
    // before its checkpoint from, which it writes nothing to.
    looked: Option<crate::log::store::Store>,
    // The node of a cluster this world is, with what it reaches of the others: none for a server alone.
    node: Option<Box<node::Node>>,
    /// The databases, models, and services the program reaches, with the folder a file of SQLite is read from; a test
    /// gives a database or a service its own here.
    pub outside: crate::outside::Outside,
}

/// What the windows are sent under `skelpy dev`, which a built server sends none of.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dev {
    /// Whether a patch says what caused it: who called the effect, and what each value it changed was.
    pub causes: bool,
    /// Whether a window checks what a person reads and reaches on its page.
    pub audits: bool,
    /// Whether the server is slow, `--slow`, as each frame says.
    pub slow: bool,
}

impl World {
    /// A world of a program, its state as the program starts it.
    #[must_use]
    pub fn new(prog: Arc<Program>, ids: Ids) -> World {
        let c = Arc::new(Compiled::new(&prog));
        World::made(prog, c, ids, ids.origin(), None)
    }

    // Another world of the program of this one, as it starts.
    fn fresh(&self) -> World {
        World::made(self.prog.clone(), self.c.clone(), Ids::Random, random_word(), None)
    }

    // A world of a program, whose code is made once for all of its worlds, with the name its messages are sent from,
    // as a node of a cluster when it is one.
    fn made(prog: Arc<Program>, c: Arc<Compiled>, ids: Ids, origin: String, node: Option<Box<node::Node>>) -> World {
        let count = c.shared.len();
        let st = State::new(&prog, &c);
        let mut world = World::around(st, prog, c, ids, origin, node);
        world.st.copies = world.node.as_ref().map(|node| node.copies(&world.c.shared));
        let gates: Vec<Arc<str>> = world.prog.gates().map(|(_, gate)| Arc::from(gate.name.as_str())).collect();
        for name in gates {
            let id = gate_id(&name);
            world.st.gates.push((name, id));
        }
        world.every = clock::jobs(&world.c, world.st.time);
        // A start is worked out as any value of the program is, with its pures and the versions of its records; the
        // checker has seen to it that the pures it calls read no state.
        for at in 0..count {
            let value = world.start_of(at);
            world.st.shared[at] = world.start_here(at, value);
        }
        world
    }

    /// Another world that stands where this one does and goes on apart from it, reaching the same systems: a bench
    /// takes each of its turns on one. Of a world whose calls have all ended, and that has no log on disk.
    pub(crate) fn standing(&self) -> World {
        let (prog, c, origin) = (self.prog.clone(), self.c.clone(), self.origin.clone());
        let mut world = World {
            rel: self.rel.clone(),
            keys: self.keys.clone(),
            next_id: self.next_id,
            gate_keys: self.gate_keys.clone(),
            usage: self.usage.clone(),
            sent: self.sent.clone(),
            every: self.every.clone(),
            placed: self.placed.clone(),
            closing: self.closing.clone(),
            dropping: self.dropping.clone(),
            retries: self.retries.clone(),
            deliveries: self.deliveries.clone(),
            last_crossing: self.last_crossing.clone(),
            opened: self.opened,
            begun: self.begun,
            delivery: self.delivery,
            test: self.test.again(),
            outside: self.outside.sharing(),
            ..World::around(self.st.clone(), prog, c, self.ids, origin, None)
        };
        world.logs.echo = self.logs.echo;
        world
    }

    // A world of a program around a state, which has not gone on from it.
    fn around(
        st: State,
        prog: Arc<Program>,
        c: Arc<Compiled>,
        ids: Ids,
        origin: String,
        node: Option<Box<node::Node>>,
    ) -> World {
        let gate_keys = gatekeys::GateKeys::new(&prog);
        let opened = opening(ids);
        let count = c.shared.len();
        let effect_texts = c.effect_at.keys().map(|name| (name.clone(), Value::text(&**name))).collect();
        let screen = c.screens.first().map_or_else(|| Arc::from("Page"), |screen| screen.name.clone());
        World {
            st,
            prog,
            c,
            turn: Turn::default(),
            rel: Releases::default(),
            // A world of a seed is the same on every machine, its people's keys too.
            keys: match ids {
                Ids::Seeded(_) => Keys::seeded(&origin),
                Ids::Random => Keys::new(),
            },
            ids,
            next_id: 1,
            ids_from: 1,
            machine: Machine::new(),
            spare: Machine::new(),
            writes: None,
            touched: vec![None; count],
            domain_checked: vec![0; count],
            depth: 0,
            slots: Slots::default(),
            tells: Vec::new(),
            test: test::Testing::default(),
            gate_keys,
            usage: queue::Buckets::default(),
            sent: Sent::default(),
            every: Vec::new(),
            placed: std::collections::BTreeMap::new(),
            given_tenant: tenant::Given::Not,
            closing: None,
            dropping: None,
            retries: HashMap::new(),
            running: clock::Running::default(),
            carrying: false,
            due_now: None,
            answers: call::Answers::default(),
            waiters: Vec::new(),
            woken: Vec::new(),
            suspended: HashMap::new(),
            asked_by: HashMap::new(),
            asks: Vec::new(),
            tickets: 0,
            ended: call::Ended::default(),
            after_writes: Vec::new(),
            written: HashMap::new(),
            together: None,
            rerun: None,
            answered_meanwhile: None,
            rewinding: None,
            again: false,
            made_by: call::Origin::Reply,
            parked: None,
            calling: HashSet::new(),
            heard: HashMap::new(),
            delivery: Delivery { auto: true, running: false },
            last_crossing: None,
            origin,
            opened,
            begun: opened,
            deliveries: Vec::new(),
            logs: ServerLog::default(),
            screen,
            effect_texts,
            surf: surface::Surface::default(),
            dev: Dev::default(),
            disk: None,
            devices: serve::Devices::default(),
            operator: operator::Operator::default(),
            audited: HashSet::new(),
            disk_failed: None,
            unmigrated: None,
            rows_said: None,
            read_from: journal::ReadFrom::default(),
            holding: false,
            log_work: LogWork::OnWorld,
            forgetting: Vec::new(),
            redacted: Vec::new(),
            base: None,
            looked: None,
            node,
            outside: crate::outside::Outside::default(),
        }
    }

    /// The program.
    #[must_use]
    pub fn program(&self) -> &Program {
        &self.prog
    }

    /// The program, to hold: the same one until a new version takes its place.
    #[must_use]
    pub fn shared_program(&self) -> &Arc<Program> {
        &self.prog
    }

    /// A shared value, by its name.
    #[must_use]
    pub fn read(&self, name: &str) -> Option<&Value> {
        self.c.shared_at.get(name).map(|at| &self.st.shared[*at])
    }

    /// What a secret holds, given in place of what its variable of the environment says: the address of a database a
    /// test or a bench answers itself, as the first build's tests give a world its driver. False for a secret the program
    /// does not have.
    pub fn hold_secret(&mut self, name: &str, material: &str) -> bool {
        let Some(at) = self.prog.secrets().position(|secret| secret.name == name) else { return false };
        self.st.material[at] = material.to_string();
        true
    }

    /// How many jobs of `after` wait for their time.
    #[must_use]
    pub fn jobs_waiting(&self) -> usize {
        self.st.pending.len()
    }

    /// Where the log is: the number of its last event.
    #[must_use]
    pub fn seq(&self) -> i64 {
        self.st.seq
    }

    /// The events held in memory: those since the checkpoint the world opened from, when it opened from one.
    #[must_use]
    pub fn log(&self) -> &[Event] {
        &self.st.log
    }

    // The value a shared name starts with: what a test said, or the program's start. One whose start stops is none.
    fn start_of(&mut self, at: usize) -> Value {
        if let Some(value) = &self.st.starts[at] {
            return value.clone();
        }
        let c = self.c.clone();
        self.eval(&c.starts[at], &[], scope::Mode::Plain, &Value::None).unwrap_or(Value::None)
    }

    /// What the windows were told by the calls that committed, since this was last asked, in order.
    pub fn take_tells(&mut self) -> Vec<Tell> {
        std::mem::take(&mut self.tells)
    }

    /// A new identity: the next of the seed, or a random one.
    pub fn new_id(&mut self) -> Value {
        drawn_id(self.ids, &mut self.next_id, self.node.as_ref().map(|node| &*node.placed))
    }

    // The time the next event gets, never before the last event's. A server's is its clock's, and the events of one
    // millisecond share it: so the time of the log is the clock's however many events a second it commits, and what is
    // due after a time is due that long after on the clock. Without a clock it is the time the clock's pass is at, when
    // it runs a job, and a second after the last event when a call moves the time, or right after it when both are of
    // the calls a test makes at once: later than the last event.
    fn next_stamp(&self) -> i64 {
        if let Some(now) = self.wall() {
            return now.max(self.st.time);
        }
        match self.due_now {
            Some(due) if due > self.st.time => due,
            Some(_) => self.st.time + 1,
            None if self.test.at_once.is_some_and(|began| began < self.st.time) => self.st.time + 1,
            None => self.st.time + 1000,
        }
    }

    /// The hash of a message's arguments, with each person's value sealed by that person's key.
    pub fn hash_args(&mut self, args: &[Value]) -> String {
        hash_args(&mut self.keys, args, self.st.seq + 1)
    }

    // Whether a caller is the clock.
    fn is_clock(&self, caller: &Value) -> bool {
        *caller == self.st.clock_id
    }

    // Whether a caller is a gate.
    fn is_gate(&self, caller: &Value) -> bool {
        self.st.gates.iter().any(|(_, id)| id == caller)
    }
}

/// The hash of arguments of a message the event `at` sends, each person's value sealed by the person's key: the
/// HMAC-SHA256 of its bytes.
pub(crate) fn hash_args(keys: &mut Keys, args: &[Value], at: i64) -> String {
    let mut sealed: HashMap<String, String> = HashMap::new();
    // The keys are made first, so the hash reads them without changing them.
    collect_subjects(args, &mut |subject| {
        let key = keys.make(&subject, at).unwrap_or_default().to_string();
        sealed.insert(subject, key);
    });
    let seal = |value: &Value| -> Value {
        let Value::Personal(personal) = value else { return value.clone() };
        // A value of several people is hashed with the keys of each, in their order.
        let key: String =
            people_of(&personal.subject).iter().filter_map(|one| sealed.get(&one.key()).map(String::as_str)).collect();
        let value = as_before(&personal.value);
        let bytes = codec::encode(value.as_ref().unwrap_or(&personal.value)).unwrap_or_default();
        Value::text(skelpy_core::value::hex(&Hash::Sha256.keyed(key.as_bytes(), &bytes)))
    };
    args_hash(args, Some(&seal))
}

fn collect_subjects(values: &[Value], visit: &mut impl FnMut(String)) {
    for value in values {
        value.each(&mut |item| {
            if let Value::Personal(personal) = item {
                for one in people_of(&personal.subject) {
                    visit(one.key());
                }
            }
            true
        });
    }
}

/// A new identity of a world, the next it hands out: on a node of a cluster, drawn until it falls on the node, so a
/// row made with it is made where it stays; about as many draws as there are nodes.
pub(crate) fn drawn_id(ids: Ids, next: &mut u32, placed: Option<&crate::cluster::Placed>) -> Value {
    loop {
        let n = *next;
        *next += 1;
        let id = make_id(ids, n);
        if placed.is_none_or(|placed| placed.holds(&id)) {
            return id;
        }
    }
}

/// The `n`th identity a world hands out.
fn make_id(ids: Ids, n: u32) -> Value {
    match ids {
        Ids::Seeded(seed) => Value::seeded_id(seed, n),
        Ids::Random => Value::Id(TAKEN.with_borrow_mut(Taken::id)),
    }
}

// How many identities' worth of the system's randomness a thread takes at once.
const IDS_AT_ONCE: usize = 64;

// The system's randomness, taken for many identities at once and handed out sixteen bytes at a time: a node of a
// cluster draws about as many identities as there are nodes for each one it keeps, and asking the system for each one
// costs more than all the rest of making it.
struct Taken {
    bytes: [u8; 16 * IDS_AT_ONCE],
    left: usize,
}

thread_local! {
    static TAKEN: std::cell::RefCell<Taken> =
        const { std::cell::RefCell::new(Taken { bytes: [0; 16 * IDS_AT_ONCE], left: 0 }) };
}

impl Taken {
    fn id(&mut self) -> [u8; 16] {
        if self.left == 0 {
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut self.bytes)
                .expect("the system's randomness");
            self.left = IDS_AT_ONCE;
        }
        self.left -= 1;
        let held = &mut self.bytes[16 * self.left..16 * (self.left + 1)];
        let mut id = [0u8; 16];
        id.copy_from_slice(held);
        // What was handed out is held here no longer.
        held.fill(0);
        id
    }
}

/// The identity with a number in its last four bytes, as the clock's is 0.
fn numbered_id(n: u32) -> Value {
    let mut bytes = [0u8; 16];
    bytes[12..].copy_from_slice(&n.to_le_bytes());
    Value::Id(bytes)
}

// The number of a world's opening of its log, never 0: of a seed, 1, and one more each time the world starts again.
fn opening(ids: Ids) -> i64 {
    match ids {
        Ids::Seeded(_) => 1,
        Ids::Random => {
            let mut bytes = [0u8; 8];
            ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
                .expect("the system's randomness");
            (i64::from_le_bytes(bytes) & i64::MAX).max(1)
        }
    }
}

/// A word of the system's randomness, for what a world calls itself.
pub(crate) fn random_word() -> String {
    let mut bytes = [0u8; 8];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).expect("the system's randomness");
    skelpy_core::value::hex(&bytes)
}

/// The identity of a gate: the same on every node of a cluster and in every log, as the clock's and the operator's are,
/// so a message one node took and another ran is the gate's wherever it is read.
#[must_use]
pub fn gate_id(name: &str) -> Value {
    let mut hash = Sha256::new();
    hash.update("skelpy-gate\0");
    hash.update(name);
    let digest = hash.finish();
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest[..16]);
    Value::Id(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use skelpy_core::check::compile::compile;
    use skelpy_core::syntax::parser::parse;

    // An event held in memory is found by its number, where it is among them: the events follow one another, and were
    // one missing between them it would be found all the same. One that is not held is found nowhere.
    #[test]
    fn an_event_in_memory_is_found_by_its_number() {
        let source = "shared n = 0\n\neffect inc() {\n  allow anyone\n  n <- n + 1\n}\n";
        let prog = compile(parse(source, None).expect("it parses")).expect("it compiles");
        let mut world = World::new(Arc::new(prog), Ids::Seeded(1));
        world.session("w", None);
        for _ in 0..6 {
            assert!(world.call("inc", "w", Vec::new(), None).ok());
        }
        let found = |world: &World| [0, 1, 2, 3, 4, 5, 6, 7].map(|seq| world.st.event_at(seq));
        assert_eq!(found(&world), [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), None]);
        // The first two are let go of: those left are found where they are now.
        world.st.log.drain(..2);
        assert_eq!(found(&world), [None, None, None, Some(0), Some(1), Some(2), Some(3), None]);
        // One is missing between them.
        world.st.log.remove(1);
        assert_eq!(found(&world), [None, None, None, Some(0), None, Some(1), Some(2), None]);
        world.st.log.clear();
        assert_eq!(found(&world), [None; 8]);
    }
}
