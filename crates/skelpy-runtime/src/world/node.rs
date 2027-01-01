//! A world that is one node of a cluster (docs/design/domains.md): a call runs on the node of its domain, a message is
//! handed to the node of its effect's, each node keeps a copy of what the others hold, which its windows read with its
//! own, and is told which windows the others have, for `presence`. A person is the same on every node, and a `forget`
//! at one is sent to every other.

use super::call::Heard;
use super::compile::Compiled;
use super::crossing::Ran;
use super::session::Session;
use super::{Ids, Outcome, Tell, World};
use crate::cluster::{Placed, row_domain};
use skelpy_core::check::place::Placement;
use skelpy_core::log::event::{CROSS, Crossing, Event, conflict_mark, record, text_of};
use skelpy_core::log::outbox::JobId;
use skelpy_core::value::list::{Joined, List};
use skelpy_core::value::{Rec, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

// The rows the patches of a copy named, each with whether one took it away.
type Named = Vec<(Value, bool)>;

/// What a node reaches of the others: a test's call of a domain another node holds, and the part of a test's start
/// another node holds.
pub trait Reach: Send + Sync {
    /// A call routed to another node, from this one: what it answered.
    fn call(&self, node: &str, from: &str, call: Routed) -> Outcome;
    /// What a test starts from, of a name, put on another node: the part of it that node holds.
    fn start(&self, node: &str, name: &str, value: Value);
}

/// A call a test's line makes at one node of a cluster, run at the node of its domain.
#[derive(Clone, Debug)]
pub struct Routed {
    /// The effect.
    pub effect: String,
    /// Who calls it.
    pub caller: Value,
    /// Its arguments.
    pub args: Vec<Value>,
    /// The organisation it is made in.
    pub tenant: Option<Value>,
    /// A gate's message, by the gate's name and the key it came with, which the node that runs it takes once.
    pub gate: Option<(String, String)>,
    /// The number of the line, in a simulation, where a call that asks another system waits for it: it is answered by
    /// this number once it ends.
    pub line: Option<u64>,
}

/// A call whose domain another node holds: that node, the person who made it, and the organisation it was made in.
#[derive(Clone, Debug)]
pub struct Elsewhere {
    /// The node of its domain.
    pub node: String,
    /// The Id of the person who made it.
    pub caller: Value,
    /// The organisation it was made in, if any.
    pub tenant: Option<Value>,
}

/// The node of a cluster a world is.
pub(crate) struct Node {
    pub(crate) placed: Arc<Placed>,
    // The people of a test on many nodes, each the same person on every node.
    people: Option<Arc<Mutex<HashMap<String, Value>>>>,
    reach: Option<Arc<dyn Reach>>,
    // The node each message that waits is handed to, once found, by its number in the outbox: a hash of its domain with
    // each node's name, which a message that waits for a node that is down would cost again at each commit.
    found: RefCell<HashMap<JobId, Option<Arc<str>>>>,
}

impl Node {
    pub(super) fn new(
        placed: Arc<Placed>,
        people: Option<Arc<Mutex<HashMap<String, Value>>>>,
        reach: Option<Arc<dyn Reach>>,
    ) -> Node {
        Node { placed, people, reach, found: RefCell::default() }
    }

    /// The copies of the others' state, none yet, for a program of these shared names.
    pub(crate) fn copies(&self, shared: &[Arc<str>]) -> Copies {
        Copies {
            own: self.placed.own.clone(),
            here: shared.iter().map(|name| self.placed.holds_name(name)).collect(),
            held: BTreeMap::new(),
            joined: RefCell::default(),
            shown: None,
            read: RefCell::new(vec![None; shared.len()]),
        }
    }
}

/// What a node last received of the others' state: for each other node, by its name, the number of its last commit the
/// copy holds, and the values and rows of what it holds, by their places among the shared names.
#[derive(Clone, Debug)]
pub(crate) struct Copies {
    own: String,
    // Whether this node holds each name: of one another node holds, what is here is what the program starts from.
    here: Vec<bool>,
    held: BTreeMap<String, Held>,
    // Each collection as a window reads it, the rows of every node, kept so the next reading costs what changed since:
    // of a node hosted with every other, from what was joined for them all, with what this node wrote since it gave.
    joined: RefCell<HashMap<usize, Joined>>,
    shown: Option<Arc<Shown>>,
    // Each name as it was last read, and what the node held of it then: a window reads every name each time it is told
    // anything, and a name nothing changed since reads as it did.
    read: RefCell<Vec<Option<(Value, Value)>>>,
}

#[derive(Clone, Debug, Default)]
struct Held {
    up_to: UpTo,
    values: HashMap<usize, Value>,
}

/// How far a copy of a node's state is: the opening of the node's log it is of, and the number of the node's last
/// commit it holds. A log put back from a copy, or a node started without one, counts its commits again from before,
/// so a number says nothing of another opening. None held is an opening of 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpTo {
    /// The opening of the log, as `World::up_to` gives it.
    pub opened: i64,
    /// The last commit.
    pub seq: i64,
}

impl UpTo {
    /// Whether a copy that is this far holds a commit of the same opening.
    #[must_use]
    pub fn holds(self, commit: UpTo) -> bool {
        self.opened == commit.opened && self.seq >= commit.seq
    }
}

impl std::fmt::Display for UpTo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.opened, self.seq)
    }
}

impl std::str::FromStr for UpTo {
    type Err = std::num::ParseIntError;

    fn from_str(text: &str) -> Result<UpTo, Self::Err> {
        let (opened, seq) = text.trim().split_once(' ').unwrap_or((text, ""));
        Ok(UpTo { opened: opened.parse()?, seq: seq.parse()? })
    }
}

/// All of what a node holds, as it is, for the nodes its server hosts beside it: how far it is, and each value it holds,
/// by its place among the shared names. A value shares what it does not differ in with the one given before, so giving
/// it costs the names and not the rows, and nothing of it is written or read as bytes.
#[derive(Clone, Debug, Default)]
pub struct Whole {
    /// How far the node is.
    pub up_to: UpTo,
    values: Vec<(usize, Value)>,
}

/// What the nodes one server hosts hold, each as it last gave it, for the others to take as it is; and, when the
/// server hosts every node of the cluster, each collection spread over them as a window of any of them reads it, the
/// rows of every node, joined once for them all. The node that asks first after one gave brings the collections up to
/// date, by the rows that changed, and the others take them as they are: a row written costs one joining, and not one
/// on each node, and the nodes hold one list of the rows of all, and not one each.
#[derive(Debug)]
pub struct Together {
    // The nodes, in the order of their names, as a window lists their rows.
    nodes: Arc<[String]>,
    given: Vec<Mutex<Option<Arc<Whole>>>>,
    joins: bool,
    shown: Mutex<Option<Arc<Shown>>>,
}

/// What every node a server hosts held at a moment, as each gave it, with the collections joined.
#[derive(Debug)]
pub struct Shown {
    nodes: Arc<[String]>,
    wholes: Vec<Arc<Whole>>,
    joined: HashMap<usize, Joined>,
}

impl Together {
    /// The nodes a server hosts, none of which gave anything yet: `joins` when they are every node of the cluster.
    #[must_use]
    pub fn new(nodes: &[String], joins: bool) -> Together {
        let mut nodes = nodes.to_vec();
        nodes.sort_unstable();
        Together {
            given: nodes.iter().map(|_| Mutex::new(None)).collect(),
            nodes: nodes.into(),
            joins,
            shown: Mutex::new(None),
        }
    }

    /// All of what a node holds, as it is now.
    pub fn give(&self, node: &str, whole: Whole) {
        if let Ok(at) = self.nodes.binary_search_by(|held| held.as_str().cmp(node)) {
            *lock(&self.given[at]) = Some(Arc::new(whole));
        }
    }

    /// What every node gave last; none until each gave once.
    #[must_use]
    pub fn shown(&self) -> Option<Arc<Shown>> {
        // One node at a time: the others wait for what it joins, which they would each join themselves.
        let mut shown = lock(&self.shown);
        let wholes: Vec<Arc<Whole>> = self.given.iter().map(|given| lock(given).clone()).collect::<Option<_>>()?;
        if let Some(last) = &*shown
            && last.wholes.iter().zip(&wholes).all(|(last, now)| Arc::ptr_eq(last, now))
        {
            return Some(last.clone());
        }
        let mut before = shown.as_ref().map(|last| last.joined.clone()).unwrap_or_default();
        let mut joined = HashMap::new();
        // A node gives the names it holds, in their order among the shared names: every node gives a collection
        // the program spreads over them, and one node what a group keeps whole, so a name is found by its place among
        // the shared names, and not by where it is among what a node gives.
        for (at, _) in wholes.first().map_or(&[][..], |whole| &whole.values[..]) {
            let rows = |whole: &'_ Arc<Whole>| {
                let held = whole.values.binary_search_by_key(at, |(held, _)| *held).ok()?;
                match &whole.values[held].1 {
                    Value::List(rows) => Some(rows.clone()),
                    _ => None,
                }
            };
            if let Some(parts) = wholes.iter().map(rows).collect::<Option<Vec<List>>>().filter(|_| self.joins) {
                let mut one = before.remove(at).unwrap_or_default();
                one.of(&parts.iter().collect::<Vec<&List>>());
                joined.insert(*at, one);
            }
        }
        let now = Arc::new(Shown { nodes: self.nodes.clone(), wholes, joined });
        *shown = Some(now.clone());
        Some(now)
    }
}

fn lock<T>(held: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Copies {
    /// A name as a window reads it on a node: a collection is the rows of every node, this node's and the others'
    /// copies, node by node in the order of their names, so a window at any node lists them in the same order; a value
    /// another node holds is its copy.
    pub(crate) fn merged(&self, at: usize, own: &Value) -> Value {
        if let Some((of, read)) = &self.read.borrow()[at]
            && of.same(own)
        {
            return read.clone();
        }
        let read = self.joined_with(at, own);
        self.read.borrow_mut()[at] = Some((own.clone(), read.clone()));
        read
    }

    fn joined_with(&self, at: usize, own: &Value) -> Value {
        if let Value::List(rows) = own
            && self.here[at]
        {
            // The copies are in the order of the nodes' names, and this node's rows go where its name falls.
            let mut parts: Vec<&List> = Vec::with_capacity(self.held.len() + 1);
            let mut own = Some(rows);
            for (node, held) in &self.held {
                if *node > self.own {
                    parts.extend(own.take());
                }
                if let Some(Value::List(rows)) = held.values.get(&at) {
                    parts.push(rows);
                }
            }
            parts.extend(own);
            let mut joined = self.joined.borrow_mut();
            let shown = || self.shown.as_ref().and_then(|shown| shown.joined.get(&at)).cloned().unwrap_or_default();
            return Value::List(joined.entry(at).or_insert_with(shown).of(&parts));
        }
        let mut value = own;
        for held in self.held.values() {
            if let Some(copy) = held.values.get(&at) {
                value = copy;
            }
        }
        value.clone()
    }

    // What was read of the names is read again: a copy changed.
    fn copied(&mut self) {
        self.read.get_mut().fill(None);
    }
}

/// How a test's call that another node answered reads: `ok`, or why not.
#[must_use]
pub fn said(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Done(_) => "ok".into(),
        Outcome::Rejected(text) | Outcome::Failed(text) => text.clone(),
        Outcome::Waiting => "waits".into(),
    }
}

impl World {
    /// A world that is a node of a cluster: its identities a seed's, named by the node so the seed replays the same in
    /// every build, the people of `people` its people, and `reach` how it reaches the other nodes.
    #[must_use]
    pub fn on_node(
        prog: Arc<skelpy_core::check::program::Program>,
        ids: Ids,
        placed: Arc<Placed>,
        people: Option<Arc<Mutex<HashMap<String, Value>>>>,
        reach: Option<Arc<dyn Reach>>,
    ) -> World {
        let c = Arc::new(Compiled::new(&prog));
        World::of_a_node(prog, c, ids, Node::new(placed, people, reach))
    }

    // The same, of a program whose code is made.
    pub(super) fn of_a_node(
        prog: Arc<skelpy_core::check::program::Program>,
        c: Arc<Compiled>,
        ids: Ids,
        node: Node,
    ) -> World {
        let origin = format!("node {}", node.placed.own);
        World::made(prog, c, ids, origin, Some(Box::new(node)))
    }

    // This node's name.
    fn node_name(&self) -> &str {
        self.node.as_ref().map_or("", |node| &node.placed.own)
    }

    /// The node this world is, with the copies of the others' state left behind, as a node that started again.
    pub(crate) fn node_again(&self) -> Option<Box<Node>> {
        self.node.as_ref().map(|node| Box::new(Node::new(node.placed.clone(), node.people.clone(), node.reach.clone())))
    }

    /// The person a name is on every node, when this world is a node of a test on many nodes.
    pub(crate) fn person(&self, name: &str) -> Option<Value> {
        let people = self.node.as_ref()?.people.as_ref()?;
        people.lock().ok()?.get(name).cloned()
    }

    /// The name of a person of a test on many nodes, whichever node they were named on.
    pub(crate) fn name_of(&self, person: &Value) -> Option<String> {
        let people = self.node.as_ref()?.people.as_ref()?;
        let people = people.lock().ok()?;
        people.iter().filter(|(_, id)| *id == person).map(|(name, _)| name).min().cloned()
    }

    /// A person's name is that person on every node.
    pub(crate) fn note_person(&self, name: &str, id: &Value) {
        if let Some(people) = self.node.as_ref().and_then(|node| node.people.as_ref())
            && let Ok(mut people) = people.lock()
        {
            people.insert(name.to_string(), id.clone());
        }
    }

    /// The node a call of an effect runs on, when it is another: its domain's.
    pub(crate) fn elsewhere(
        &self,
        effect: &str,
        args: &[Value],
        caller: &Value,
        tenant: Option<&Value>,
    ) -> Option<String> {
        let node = self.node.as_ref()?;
        let at = node.placed.node_of_call(effect, args, caller, tenant);
        (at != node.placed.own).then(|| at.to_string())
    }

    /// Where a call of a window or of the operator runs when another node holds its domain, and as whom, in which
    /// organisation: none when it runs here, and on a server alone.
    pub fn route_of(&mut self, effect: &str, as_: &str, args: &[Value], caller: Option<Value>) -> Option<Elsewhere> {
        if self.node.is_none() || !self.c.effect_at.contains_key(effect) {
            return None;
        }
        let caller = caller.unwrap_or_else(|| self.session(as_, None));
        let tenant = match &self.given_tenant {
            super::tenant::Given::In(id) => Some(id.clone()),
            super::tenant::Given::Not => self.tenant_of_window(as_),
            super::tenant::Given::Nowhere => None,
        };
        let node = self.elsewhere(effect, args, &caller, tenant.as_ref())?;
        Some(Elsewhere { node, caller, tenant })
    }

    /// A call routed to another node, through what this node reaches.
    pub(crate) fn route(&self, node: &str, call: Routed) -> Outcome {
        match self.node.as_ref().and_then(|own| own.reach.clone()) {
            Some(reach) => reach.call(node, self.node_name(), call),
            None => Outcome::Failed("unavailable".into()),
        }
    }

    /// A call a test's line routed here from another node: a gate's message is taken once for its key, as here.
    pub fn take_routed(&mut self, call: &Routed) -> Outcome {
        let Routed { effect, caller, args, tenant, gate, line } = call;
        let Some((gate, token)) = gate else {
            let id = line.map(|line| line.to_string());
            return self.call_from(effect, caller.clone(), args.clone(), id.as_deref(), tenant.as_ref(), *line).0;
        };
        let outer = std::mem::replace(&mut self.given_tenant, super::tenant::Given::of(tenant.as_ref()));
        let outcome = self.take_gate(gate, effect, args.clone(), token, *line).outcome;
        self.given_tenant = outer;
        outcome
    }

    /// A gate's message, opened: run as the gate once for its key, here or sent on from the node it reached; on a
    /// server, with the number its sender is answered by once a call that waits off the world ends.
    pub fn take_gate(
        &mut self,
        gate: &str,
        effect: &str,
        args: Vec<Value>,
        token: &str,
        reply: Option<u64>,
    ) -> super::serve::Delivered {
        let asked = super::call::Asked {
            waits: self.outside.off_world && reply.is_some(),
            replies: reply.into_iter().collect(),
            ..super::call::Asked::default()
        };
        let ran = self.once_for_key(token, |world| {
            let caller = world.gate_caller(gate);
            world.call_asked(effect, gate, args, Some(caller), asked).0
        });
        let duplicate = ran.is_none();
        super::serve::Delivered { outcome: ran.unwrap_or(Outcome::Done(Value::None)), duplicate, why: None, away: None }
    }

    /// What a gate's message does, done as the gate's, unless its key was taken before.
    pub(crate) fn once_for_key<R>(&mut self, key: &str, run: impl FnOnce(&mut World) -> R) -> Option<R> {
        let now = self.st.now();
        self.gate_keys.let_go(now);
        if self.gate_keys.contains(key) {
            return None;
        }
        let outer = std::mem::replace(&mut self.turn.gate_key, key.to_string());
        self.made_by = super::call::Origin::Gate;
        let ran = run(self);
        self.made_by = super::call::Origin::Reply;
        self.turn.gate_key = outer;
        Some(ran)
    }

    /// Who a gate's message calls as: the gate's Id, or the clock's.
    pub(crate) fn gate_caller(&self, gate: &str) -> Value {
        let id = self.st.gates.iter().find(|(name, _)| **name == *gate).map(|(_, id)| id.clone());
        id.unwrap_or_else(|| self.st.clock_id.clone())
    }

    /// A test's start, `stock = 5`: on a node of a cluster, a collection whose rows are placed by row or by
    /// organisation is put row by row on the node each row is on, and a value of a group on every node, which reads it
    /// from the node that holds it.
    pub(crate) fn place_start(&mut self, at: usize, value: Value) {
        let Some(node) = self.node.as_ref() else {
            self.start_at(at, value);
            return;
        };
        let (placed, reach) = (node.placed.clone(), node.reach.clone());
        let name = self.c.shared[at].clone();
        for other in &placed.names {
            let part = self.part_of(&placed, &name, other, &value);
            if *other == placed.own {
                self.start_at(at, part);
            } else if let Some(reach) = &reach {
                reach.start(other, &name, part);
            }
        }
    }

    // The part of a test's start a node holds.
    fn part_of(&self, placed: &Placed, name: &str, node: &str, value: &Value) -> Value {
        let place = placed.placement(name);
        let Value::List(rows) = value else { return value.clone() };
        if !matches!(place, Some(Placement::Row | Placement::Org | Placement::Domain(_))) {
            return value.clone();
        }
        let tenant = self.prog.tenant.as_ref();
        let field = match (place, tenant) {
            (Some(Placement::Org), Some(tenant)) if !tenant.organisations.contains(name) => tenant.field.as_str(),
            (Some(Placement::Domain(field)), _) => field.as_str(),
            _ => "id",
        };
        // A row is on the node its Id, its organisation's, or its root's falls on; one without is on the first.
        let xs: Vec<Value> = rows
            .iter()
            .filter(|row| match row.field(field) {
                Some(id) => placed.node_of(row_domain(id)) == node,
                None => placed.names.first().is_some_and(|first| first == node),
            })
            .cloned()
            .collect();
        Value::List(xs.into())
    }

    /// A test's start of a shared name, on this world.
    pub fn start_named(&mut self, name: &str, value: Value) {
        if let Some(&at) = self.c.shared_at.get(name) {
            self.start_at(at, value);
        }
    }

    /// What a node starts a name from: of a collection spread over the nodes, the rows of the program's start that are
    /// its own, since each node starts from the same program.
    pub(crate) fn start_here(&self, at: usize, value: Value) -> Value {
        match &self.node {
            Some(node) => self.part_of(&node.placed, &self.c.shared[at], &node.placed.own, &value),
            None => value,
        }
    }

    pub(crate) fn start_at(&mut self, at: usize, value: Value) {
        self.st.starts[at] = Some(value.clone());
        self.st.shared[at] = value;
        self.st.keyed[at] = None;
        self.st.unsee();
    }

    /// The node a message that waits is handed to, when it is another: its effect's domain's. One this node sent under
    /// a key it sent before with other arguments is refused here, where that is known, and is handed to none.
    pub(crate) fn handed_to(&self, id: JobId, job: &Crossing) -> Option<Arc<str>> {
        let node = self.node.as_ref()?;
        let mut found = node.found.borrow_mut();
        if let Some(to) = found.get(&id) {
            return to.clone();
        }
        // What was found of messages that wait no more is let go of, once they are more than those that do.
        if found.len() > 2 * self.st.outbox.len() + 64 {
            found.retain(|id, _| self.st.outbox.get(*id).is_some());
        }
        let sent_before = !job.for_node() && !job.hash.is_empty() && self.sent.same(&job.key, &job.hash) == Some(false);
        let to = node.placed.node_of_job(job, &self.st.clock_id);
        let to = (!sent_before && to != node.placed.own).then(|| Arc::from(to));
        found.insert(id, to.clone());
        to
    }

    /// The messages first of their intention, due, that another node takes, earliest intention first, each with that
    /// node's name: those `wanted` asks for, which is told of each its node before it is copied.
    #[must_use]
    pub fn remote_heads(&self, mut wanted: impl FnMut(&Crossing, &str) -> bool) -> Vec<(Crossing, Arc<str>)> {
        if self.node.is_none() {
            return Vec::new();
        }
        // The writes to databases, the other groups, are this node's own.
        self.st
            .outbox
            .heads_of("")
            .filter_map(|id| Some((id, self.st.outbox.get(id)?)))
            .filter(|(_, job)| job.at <= self.st.time)
            .filter_map(|(id, job)| Some((job, self.handed_to(id, job)?)))
            .filter(|(job, to)| wanted(job, to))
            .map(|(job, to)| (job.clone(), to))
            .collect()
    }

    /// The intention a message keeps on the other world: the sender's, so its messages are told apart from another's.
    #[must_use]
    pub fn hand_group(&self, job: &Crossing) -> String {
        let from = if job.from.is_empty() { self.origin.as_str() } else { job.from.as_str() };
        if job.for_node() { format!("{from}:{}:{}", job.kind, job.key) } else { format!("{from}:{}", job.intent) }
    }

    /// What the other world answered a message handed to it: one it took, or had taken, is done here, and one it could
    /// not run is handed to it again later, longer each time, as one that runs here is.
    pub fn settle_handed(&mut self, job: &Crossing, result: &'static str) -> &'static str {
        if result == "done" || result == "duplicate" {
            self.acknowledge(job);
        } else if result == "retry" && !job.for_node() {
            let mut listed = self.st.outbox.with_key(&job.key).into_iter();
            let listed = listed.find(|id| self.st.outbox.get(*id).is_some_and(|item| item.intent == job.intent));
            if let Some(listed) = listed.and_then(|id| self.st.outbox.delete(id)) {
                self.retry_later(listed);
            }
        }
        result
    }

    /// A message another world handed here. Its sender hands the messages of an intention one at a time, each once the
    /// one before it was taken, wherever that one ran, so this world takes each as it comes, once by its key.
    pub fn accept(&mut self, job: &Crossing, group: &str) -> &'static str {
        let outer = self.delivery.running;
        self.delivery.running = true;
        let result = self.accept_now(job, group);
        self.delivery.running = outer;
        match result {
            Ok(result) => result,
            Err(thrown) => {
                let said = thrown.said().to_string();
                self.server_log(said);
                "retry"
            }
        }
    }

    fn accept_now(&mut self, job: &Crossing, group: &str) -> Result<&'static str, super::Thrown> {
        if self.disk_failed.is_some() {
            return Ok("retry");
        }
        if job.kind == "forget" {
            return Ok(self.accept_forget(job));
        }
        if job.kind == "signout" {
            return Ok(self.accept_sign_out(job));
        }
        // An effect this node does not have is one its program does not have yet, as while the nodes are updated one by
        // one: the message waits for it, where one the effect refuses goes to its `else`.
        if !self.c.effect_at.contains_key(job.name.as_str()) {
            self.server_log(format!("a message for {}, which this program does not have, waits at its node", job.name));
            return Ok("held");
        }
        // What was taken under a key before is known here by the hash of its arguments, made with this node's keys of
        // the people in them, whichever node sends it.
        self.sent.pass(self.st.time);
        let hash = self.hash_args(&job.args);
        if self.sent.same(&job.key, &hash) == Some(false) {
            let mark = conflict_mark(&job.key, &hash);
            if self.sent.done(&mark) {
                return Ok("duplicate");
            }
            self.last_crossing = Some(job.clone());
            return Ok(match self.run_undo(job, Some(format!("{CROSS}{mark}")))? {
                Ran::Done => "done",
                Ran::Later => "held",
                Ran::Refused | Ran::Over | Ran::Unanswered => "retry",
            });
        }
        if self.sent.done(&job.key) {
            return Ok("duplicate");
        }
        if self.calling.contains(&job.key) {
            return Ok("held");
        }
        self.last_crossing = Some(job.clone());
        let gate = format!("{CROSS}{}\0{group}\0{}\0{hash}", job.key, job.ord);
        let over = match self.take_message(job, Some(group), Some(gate.clone()))? {
            Ran::Done => return Ok("done"),
            Ran::Later => return Ok("held"),
            Ran::Unanswered => return Ok("retry"),
            _ if self.disk_failed.is_some() => return Ok("retry"),
            Ran::Refused => false,
            Ran::Over => true,
        };
        if job.kind == "then" {
            self.server_log(format!("{} refused what followed {}, and is not sent again", job.name, job.source));
            return Ok("done");
        }
        Ok(match self.run_undo(job, Some(gate.clone()))? {
            Ran::Done => "done",
            Ran::Later => {
                if over {
                    self.heard.insert(job.key.clone(), Heard::Ended);
                }
                "held"
            }
            // Its sender hears that it is done, and does not send it again.
            _ if over => {
                self.mark_event("ack", super::crossing::people_in(job), gate, Vec::new());
                "done"
            }
            Ran::Refused | Ran::Over | Ran::Unanswered => "retry",
        })
    }

    // A forget another node asked for: what this node holds of the person, and what its copy of the others holds, goes.
    fn accept_forget(&mut self, job: &Crossing) -> &'static str {
        if self.sent.done(&job.key) {
            return "duplicate";
        }
        let Some(subject) = job.args.iter().find(|arg| matches!(arg, Value::Id(_))).cloned() else { return "retry" };
        if !self.commit_deletion(&subject, format!("{CROSS}{}", job.key)) {
            return "retry";
        }
        self.forget_in_copies(&subject);
        "done"
    }

    // The devices of a person signed out at another node, signed out here too: once, though it is asked again.
    fn accept_sign_out(&mut self, job: &Crossing) -> &'static str {
        if self.sent.done(&job.key) {
            return "duplicate";
        }
        let word = |at: usize| match job.args.get(at) {
            Some(Value::Text(word)) => Some(word.to_string()),
            _ => None,
        };
        let Some(id) = job.args.first() else { return "retry" };
        self.sign_out(id, word(1).as_deref(), word(2).as_deref());
        self.mark_event("signout", vec![id.clone()], format!("{CROSS}{}", job.key), Vec::new());
        if self.disk_failed.is_some() { "retry" } else { "done" }
    }

    /// The devices of a person signed out on every node of the cluster, but the one `keep` names, or only the one
    /// `only` names: how many went here, and each other node with the key of the message that tells it, which waits in
    /// the outbox, as a forget's does, until that node says it did.
    pub fn sign_out_everywhere(
        &mut self,
        id: &Value,
        keep: Option<&str>,
        only: Option<&str>,
    ) -> (usize, Vec<(String, String)>) {
        let gone = self.sign_out(id, keep, only).len();
        let Some(node) = self.node.as_ref() else { return (gone, Vec::new()) };
        let word = |word: Option<&str>| word.map_or(Value::None, Value::text);
        let args = vec![id.clone(), word(keep), word(only)];
        let told: Vec<(String, String)> = node
            .placed
            .names
            .iter()
            .filter(|other| **other != node.placed.own)
            .map(|other| (other.clone(), format!("s:{}:node:{other}", self.this_forget())))
            .collect();
        let hash = skelpy_core::log::event::args_hash(&args, None);
        let ops = told
            .iter()
            .map(|(other, key)| {
                record(vec![
                    ("op", Value::text("signout")),
                    ("name", Value::text("signout")),
                    ("args", Value::List(args.clone().into())),
                    ("at", Value::Int(self.st.time)),
                    ("key", Value::text(key.as_str())),
                    ("hash", Value::text(hash.as_str())),
                    ("from", Value::text(self.origin.as_str())),
                    ("node", Value::text(other.as_str())),
                ])
            })
            .collect();
        self.mark_event("signout", vec![id.clone()], String::new(), ops);
        (gone, told)
    }

    // The deletion of a person another log asked for, as an event of the clock that clears them where they are.
    fn commit_deletion(&mut self, subject: &Value, gate: String) -> bool {
        if self.disk_failed.is_some() {
            return false;
        }
        let cleared = self.apply_forgets(std::slice::from_ref(subject), self.st.seq + 1);
        self.st.seq += 1;
        let event = Event {
            seq: self.st.seq,
            time: self.st.time,
            caller: self.st.clock_id.clone(),
            name: "forget".into(),
            args: Value::List(vec![subject.clone()].into()),
            result: Value::None,
            reads: Value::List(Vec::new().into()),
            writes: Value::Rec(Rec::empty()),
            schema: Arc::default(),
            schedule: Value::List(Vec::new().into()),
            gate_key: gate,
            declassify: Value::None,
            next: i64::from(self.next_id),
            call: String::new(),
            answers: Value::None,
        };
        self.st.log.push(event);
        self.note_event(None);
        self.note_cleared(self.st.seq, &cleared);
        let mut changed = if self.carrying { std::mem::take(&mut self.surf.last_changed) } else { Vec::new() };
        for name in cleared {
            if let Some(&at) = self.c.shared_at.get(name.as_str()) {
                let value = self.st.shared[at].clone();
                super::surface::put(&mut changed, &name, value);
            }
        }
        self.surf.last_changed = changed;
        self.disk_failed.is_none()
    }

    // What the copy of the other nodes holds of a person goes too.
    fn forget_in_copies(&mut self, id: &Value) {
        let Some(copies) = self.st.copies.as_mut() else { return };
        let mut held_in: Vec<Arc<str>> = Vec::new();
        for held in copies.held.values_mut() {
            for (at, value) in &mut held.values {
                *value = skelpy_core::value::personal::redact(value.clone(), id);
                held_in.push(self.c.shared[*at].clone());
            }
        }
        copies.copied();
        self.copied(held_in.into_iter());
        self.st.unsee();
    }

    /// The forgets a commit sends to the other nodes of a cluster, each of which may hold something of the person.
    pub(crate) fn forget_nodes(&self, id: &Value) -> Option<Vec<Value>> {
        let node = self.node.as_ref()?;
        let key = id.key();
        let ops = node
            .placed
            .names
            .iter()
            .filter(|other| **other != node.placed.own)
            .map(|other| {
                record(vec![
                    ("op", Value::text("forget")),
                    ("name", Value::text("forget")),
                    ("args", Value::List(vec![id.clone()].into())),
                    ("at", Value::Int(self.st.time)),
                    ("key", Value::text(format!("f:{key}:{}:node:{other}", self.this_forget()))),
                    ("hash", Value::text(skelpy_core::log::event::args_hash(std::slice::from_ref(id), None))),
                    ("from", Value::text(self.origin.as_str())),
                    ("undo", Value::text("")),
                    ("undoArgs", Value::List(Vec::new().into())),
                    ("node", Value::text(other.as_str())),
                ])
            })
            .collect();
        Some(ops)
    }

    /// Whether a job of `every` runs on this node: its domain's, or for one that touches none, the node its name falls
    /// on.
    pub(crate) fn every_here(&self, name: &str, key: &str, args: &[Value]) -> bool {
        let Some(node) = self.node.as_ref() else { return true };
        let domain = node
            .placed
            .domain_of(name, args, &self.st.clock_id, None)
            .unwrap_or_else(|| crate::cluster::group_domain(&format!("every:{key}")));
        node.placed.node_of(domain) == node.placed.own
    }

    /// A job of `after` without a key, due here, whose domain is another node's: this node stops it, and no other job of
    /// the same effect and arguments, and sends it there as a message with a key of its own, by one event, so it is sent
    /// once and runs once there.
    pub(crate) fn send_job(&mut self, job: &skelpy_core::log::event::PendingJob) {
        // The job is this one, and not another of the same effect and arguments.
        let stop = super::clock::ran(job);
        let mut fields = vec![
            ("op", Value::text("after")),
            ("name", Value::text(job.name.as_str())),
            ("args", Value::List(job.args.clone().into())),
            ("at", Value::Int(self.st.time)),
            // The number of the log's opening too: a log put back from a copy gives its numbers again to other events.
            ("key", Value::text(format!("job|{:x}:{}|{}", self.opened, self.st.seq + 1, job.name))),
            ("hash", Value::text(self.hash_args(&job.args))),
            ("from", Value::text(self.origin.as_str())),
            ("undo", Value::text("")),
            ("undoArgs", Value::List(Vec::new().into())),
        ];
        if let Some(tenant) = &job.tenant {
            fields.push(("tenant", tenant.clone()));
        }
        let sent = record(fields);
        let mut people: Vec<Value> = Vec::new();
        for arg in &job.args {
            for person in skelpy_core::value::personal::subjects(arg) {
                if !people.contains(&person) {
                    people.push(person);
                }
            }
        }
        let before = self.st.seq;
        self.mark_event("sent", people, String::new(), vec![stop.clone(), sent]);
        if self.st.seq > before {
            let stops = skelpy_core::value::list::List::from(vec![stop]);
            self.st.pending.apply(&stops, None, self.st.seq);
        }
    }

    /// How far this world is: the opening of its log, a number no other opening has, and its last commit.
    #[must_use]
    pub fn up_to(&self) -> UpTo {
        UpTo { opened: self.opened, seq: self.st.seq }
    }

    /// How far this node's copy of another is.
    #[must_use]
    pub fn copy_up_to(&self, node: &str) -> UpTo {
        self.st.copies.as_ref().and_then(|copies| copies.held.get(node)).map(|held| held.up_to).unwrap_or_default()
    }

    /// What this node holds, for the copy of another node that is as far as `held`: the rows and the values the commits
    /// after it wrote, each as it is now, or, when the copy holds nothing, is of another opening of the log, or the
    /// commits are not all in memory, all of it. None when the other node is up to date.
    #[must_use]
    pub fn copy_for(&self, held: UpTo) -> Option<Value> {
        let placed = self.node.as_ref()?.placed.clone();
        if held.holds(self.up_to()) {
            return None;
        }
        let since = if held.opened == self.opened { held.seq } else { 0 };
        // The events since, which the log holds in the order of their numbers.
        let events = &self.st.log[self.st.log.partition_point(|event| event.seq <= since)..];
        let first = self.st.log.first().map_or(self.st.seq + 1, |event| event.seq);
        // A forget clears what it clears without saying each row, so a copy after one is all of it.
        let forgot = |event: &Event| {
            event.name == "forget" || event.schedule.items().iter().any(|op| text_of(op, "op") == "forget")
        };
        let whole = since == 0 || first > since + 1 || events.iter().any(forgot);
        let mut values: Vec<(Arc<str>, Value)> = Vec::new();
        let mut rows: Vec<Value> = Vec::new();
        if whole {
            for (at, name) in self.c.shared.iter().enumerate() {
                if placed.holds_name(name) {
                    values.push((name.clone(), self.st.shared[at].clone()));
                }
            }
        } else {
            let mut names: Vec<Arc<str>> = Vec::new();
            // Each row a patch named, and whether one took it away.
            let mut ids: Vec<(Arc<str>, Named)> = Vec::new();
            for event in events {
                let Value::Rec(writes) = &event.writes else { continue };
                for (name, written) in writes.iter() {
                    if !placed.holds_name(name) {
                        continue;
                    }
                    match written.field("rows") {
                        Some(Value::List(patched)) => {
                            let at = if let Some(at) = ids.iter().position(|(held, _)| held == name) {
                                at
                            } else {
                                ids.push((name.clone(), Vec::new()));
                                ids.len() - 1
                            };
                            ids[at].1.extend(patched.iter().filter_map(|patch| {
                                let gone = matches!(patch.field("after"), None | Some(Value::None));
                                patch.field("id").map(|id| (id.clone(), gone))
                            }));
                        }
                        _ => {
                            if !names.contains(name) {
                                names.push(name.clone());
                            }
                        }
                    }
                }
            }
            for name in &names {
                let Some(&at) = self.c.shared_at.get(&**name) else { continue };
                values.push((name.clone(), self.st.shared[at].clone()));
            }
            for (name, list) in ids {
                if names.contains(&name) {
                    continue;
                }
                let Some(&at) = self.c.shared_at.get(&*name) else { continue };
                let current = match &self.st.shared[at] {
                    Value::List(list) => Some(list),
                    _ => None,
                };
                // A row taken away is taken away from the copy first, and the rows there now are then put in it in
                // their order, each in its place when the copy holds it and after its rows when not: a row taken away
                // and made again since, which a patch puts after the rows, comes after them in the copy too.
                let mut gone: HashSet<String> = HashSet::new();
                let mut seen: HashSet<String> = HashSet::new();
                let mut there: Vec<(usize, Value, Value)> = Vec::new();
                let row_of =
                    |id: Value, row: Value| record(vec![("name", Value::text(&*name)), ("id", id), ("row", row)]);
                for (id, taken) in &list {
                    if *taken && gone.insert(id.key()) {
                        rows.push(row_of(id.clone(), Value::None));
                    }
                }
                for (id, _) in list {
                    if !seen.insert(id.key()) {
                        continue;
                    }
                    match current.and_then(|list| list.find(&id).map(|slot| (list.place(slot), list.row(slot)))) {
                        Some((place, Some(row))) => there.push((place, id, row.clone())),
                        _ if !gone.contains(&id.key()) => rows.push(row_of(id, Value::None)),
                        _ => {}
                    }
                }
                there.sort_by_key(|(place, _, _)| *place);
                for (_, id, row) in there {
                    rows.push(row_of(id, Value::Some(Arc::new(row))));
                }
            }
        }
        Some(record(vec![
            ("opened", Value::Int(self.opened)),
            ("since", Value::Int(since)),
            ("seq", Value::Int(self.st.seq)),
            ("whole", Value::Bool(whole)),
            ("values", super::surface::rec(values)),
            ("rows", Value::List(rows.into())),
        ]))
    }

    /// A copy another node sent: kept when it follows the one this node holds, or when it is whole; one made for a
    /// copy this node does not hold, as after it started again, is not, and the answer tells the other node what it
    /// holds. A whole one of another opening of that node's log takes the place of what was held, whatever its number.
    /// The windows are told what changed. The answer is how far the copy now is.
    pub fn apply_copy(&mut self, node: &str, copy: &Value) -> UpTo {
        let Some(own) = self.node.as_ref() else { return UpTo::default() };
        if node == own.placed.own || !own.placed.names.iter().any(|name| name == node) {
            return UpTo::default();
        }
        let held_to = self.copy_up_to(node);
        let (
            Some(Value::Int(opened)),
            Some(Value::Int(seq)),
            Some(Value::Bool(whole)),
            Some(Value::Rec(values)),
            Some(Value::List(rows)),
        ) = (copy.field("opened"), copy.field("seq"), copy.field("whole"), copy.field("values"), copy.field("rows"))
        else {
            return held_to;
        };
        let up_to = UpTo { opened: *opened, seq: *seq };
        let follows = held_to.opened == up_to.opened && copy.field("since") == Some(&Value::Int(held_to.seq));
        if held_to.holds(up_to) || !(*whole || follows) {
            return held_to;
        }
        let mut held = self.st.copies.as_ref().and_then(|copies| copies.held.get(node).cloned()).unwrap_or_default();
        let mut changed: Vec<(Arc<str>, Value)> = Vec::new();
        if *whole {
            // What the copy held and a whole one does not say changed too.
            changed.extend(held.values.drain().map(|(at, _)| (self.c.shared[at].clone(), Value::None)));
        }
        for (name, value) in values.iter() {
            let Some(&at) = self.c.shared_at.get(&**name) else { continue };
            held.values.insert(at, value.clone());
            super::surface::put(&mut changed, name, value.clone());
        }
        for patch in rows.iter() {
            let (Some(Value::Text(name)), Some(id), Some(row)) =
                (patch.field("name"), patch.field("id"), patch.field("row"))
            else {
                continue;
            };
            let Some(&at) = self.c.shared_at.get(&**name) else { continue };
            let mut xs = match held.values.get(&at) {
                Some(Value::List(list)) => list.clone(),
                _ => skelpy_core::value::list::List::new(),
            };
            // A row is found through the copy's index, and the copy changed where it is, not read whole.
            match (row, xs.find_to_write(id)) {
                (Value::Some(row), None) => xs = xs.push((**row).clone()),
                (Value::Some(row), Some(slot)) => xs = xs.set(slot, (**row).clone()),
                (_, Some(slot)) => xs = xs.remove(slot),
                _ => {}
            }
            let value = Value::List(xs);
            held.values.insert(at, value.clone());
            super::surface::put(&mut changed, name, value);
        }
        held.up_to = up_to;
        if let Some(copies) = self.st.copies.as_mut() {
            copies.held.insert(node.to_string(), held);
            copies.copied();
        }
        self.st.unsee();
        self.copy_changed(changed);
        up_to
    }

    /// All of what this node holds, as it is now, for the nodes hosted beside it; none of a world that is no node.
    #[must_use]
    pub fn whole(&self) -> Option<Whole> {
        let copies = self.st.copies.as_ref()?;
        let held = copies.here.iter().enumerate().filter(|(_, here)| **here);
        Some(Whole { up_to: self.up_to(), values: held.map(|(at, _)| (at, self.st.shared[at].clone())).collect() })
    }

    /// All of what a node hosted beside this one holds, taken as this node's copy of it: each value that is not the one
    /// the copy holds takes its place, and the windows are told what changed, as a copy sent tells them. Whether
    /// anything did.
    pub fn take_whole(&mut self, node: &str, shown: &Whole) -> bool {
        let Some(copies) = self.st.copies.as_mut() else { return false };
        if node == copies.own {
            return false;
        }
        let held = copies.held.entry(node.to_string()).or_default();
        if held.up_to == shown.up_to {
            return false;
        }
        held.up_to = shown.up_to;
        let mut changed: Vec<(Arc<str>, Value)> = Vec::new();
        for (at, value) in &shown.values {
            if held.values.get(at).is_some_and(|had| had.same(value)) {
                continue;
            }
            held.values.insert(*at, value.clone());
            changed.push((self.c.shared[*at].clone(), value.clone()));
        }
        if changed.is_empty() {
            return false;
        }
        copies.copied();
        for (name, _) in &changed {
            if let Some(&at) = self.c.shared_at.get(&**name) {
                self.st.unsee_at(at);
            }
        }
        self.copy_changed(changed);
        true
    }

    /// What every node hosted with this one held at a moment, taken: of each other node, as this node's copy of it, and
    /// the collections joined for them all, as this node's windows read them from now. Whether anything of another
    /// node changed.
    pub fn take_shown(&mut self, shown: &Arc<Shown>) -> bool {
        let Some(copies) = self.st.copies.as_mut() else { return false };
        if copies.shown.as_ref().is_some_and(|held| Arc::ptr_eq(held, shown)) {
            return false;
        }
        copies.shown = Some(shown.clone());
        copies.joined.get_mut().clear();
        copies.copied();
        let mut took = false;
        for (node, whole) in shown.nodes.iter().zip(&shown.wholes) {
            took |= self.take_whole(node, whole);
        }
        took
    }

    // What a copy of another node changed, by name: the windows are told, and one in an organisation that node took
    // away goes home.
    fn copy_changed(&mut self, changed: Vec<(Arc<str>, Value)>) {
        self.copied(changed.iter().map(|(name, _)| name.clone()));
        if self.carrying {
            for (name, value) in changed {
                super::surface::put(&mut self.surf.last_changed, &name, value);
            }
        } else {
            self.surf.last_changed = changed;
        }
        self.leave_organisations_taken();
    }

    // A window here in an organisation the other node took away goes home, as one on that node does.
    fn leave_organisations_taken(&mut self) {
        let Some(tenant) = self.prog.tenant.clone() else { return };
        if !self.surf.last_changed.iter().any(|(name, _)| **name == *tenant.collection) {
            return;
        }
        let Some(&at) = self.c.shared_at.get(tenant.collection.as_str()) else { return };
        let seen = self.st.seen_value(at);
        let home = self.c.screens.first().map_or_else(|| Arc::from(""), |screen| screen.name.clone());
        let gone: Vec<Arc<str>> = self
            .st
            .sessions
            .named()
            .filter(|(_, state)| state.remote.is_none())
            .filter(|(_, state)| {
                state.tenant.as_ref().is_some_and(|org| match &seen {
                    Value::List(list) => list.find(org).is_none(),
                    _ => true,
                })
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in gone {
            if let Err(thrown) = self.go(&name, &home, Vec::new(), false, None) {
                let said = thrown.said().to_string();
                self.server_log(said);
            }
        }
    }

    /// What reads the state as this node's windows see it, with the copy of the other nodes, as the lines of a test do;
    /// the calls they make read what the node of their domain holds.
    pub(crate) fn seeing<R>(&mut self, read: impl FnOnce(&mut World) -> R) -> R {
        let outer = std::mem::replace(&mut self.st.seeing, true);
        self.st.unsee();
        let ran = read(self);
        self.st.seeing = outer;
        self.st.unsee();
        ran
    }

    /// The windows of this node that are present, as another node shows them in its `presence`: each with its person,
    /// its place, and what it says there.
    #[must_use]
    pub fn presence_summary(&self) -> Value {
        let mut names: Vec<&Arc<str>> = self.st.present.iter().collect();
        names.sort_unstable();
        let mut xs = Vec::new();
        for name in names {
            let Some(state) = self.st.sessions.get(name) else { continue };
            if state.remote.is_some() {
                continue;
            }
            xs.push(record(vec![
                ("name", Value::text(&**name)),
                ("id", state.id.clone()),
                ("screen", Value::text(&*state.screen)),
                ("args", Value::List(state.args.clone().into())),
                ("tenant", state.tenant.clone().unwrap_or(Value::None)),
                ("presence", super::surface::rec(state.presence.clone())),
            ]));
        }
        Value::List(xs.into())
    }

    /// What another node said of its windows: they are here, for `presence`, in place of what it said before.
    pub fn apply_presence(&mut self, node: &str, summary: &Value) {
        let Some(own) = self.node.as_ref() else { return };
        let Value::List(windows) = summary else { return };
        if node == own.placed.own || !own.placed.names.iter().any(|name| name == node) {
            return;
        }
        let now = self.wall().unwrap_or(self.st.time);
        self.devices.presence_said.insert(node.to_string(), now);
        let mut screens = self.drop_presence(node);
        let home = self.c.screens.first().map_or_else(|| Arc::from(""), |screen| screen.name.clone());
        for window in windows.iter() {
            let (
                Some(Value::Text(name)),
                Some(id),
                Some(Value::Text(screen)),
                Some(Value::List(args)),
                Some(Value::Rec(presence)),
            ) = (
                window.field("name"),
                window.field("id"),
                window.field("screen"),
                window.field("args"),
                window.field("presence"),
            )
            else {
                continue;
            };
            // A window is on a screen of the program, or, of a program with none, on the screen that shows nothing.
            if !self.c.screen_at.contains_key(&**screen) && **screen != *home {
                continue;
            }
            let tenant = window.field("tenant").filter(|tenant| !matches!(tenant, Value::None)).cloned();
            let phantom: Arc<str> = format!("@{node}/{name}").into();
            if !screens.iter().any(|held| **held == **screen) {
                screens.push((**screen).into());
            }
            let session = Session {
                id: id.clone(),
                locals: Vec::new(),
                presence: presence.fields(),
                cursor: 0,
                screen: (**screen).into(),
                args: args.iter().cloned().collect(),
                tenant,
                stack: Vec::new(),
                is: super::session::Presence::Here,
                scroll: BTreeMap::new(),
                languages: Vec::new(),
                said: None,
                remote: Some(node.into()),
            };
            self.st.sessions.put(phantom.clone(), session);
            self.st.present.insert(phantom);
        }
        self.presence_moved(&screens);
    }

    // The windows of another node, as it said them, gone from here: the screens they were on.
    pub(crate) fn drop_presence(&mut self, node: &str) -> Vec<Arc<str>> {
        let prefix = format!("@{node}/");
        let gone: Vec<(Arc<str>, Arc<str>)> = self
            .st
            .sessions
            .named()
            .filter(|(name, _)| name.starts_with(&prefix))
            .map(|(name, session)| (name.clone(), session.screen.clone()))
            .collect();
        let mut screens: Vec<Arc<str>> = Vec::new();
        for (name, screen) in gone {
            self.st.sessions.take(&name);
            self.st.present.remove(&name);
            if !screens.contains(&screen) {
                screens.push(screen);
            }
        }
        screens
    }

    /// A call another node sent here, its domain's: run as the person who made it, in the organisation it was made in.
    /// One sent again with the id its window gave it, `id`, runs once; one that waits is answered by its number, `reply`.
    /// What it tells the window that made it comes with its outcome, for that window's node to tell.
    pub fn call_from(
        &mut self,
        effect: &str,
        caller: Value,
        args: Vec<Value>,
        id: Option<&str>,
        tenant: Option<&Value>,
        reply: Option<u64>,
    ) -> (Outcome, Vec<Tell>) {
        let outer = std::mem::replace(&mut self.given_tenant, super::tenant::Given::of(tenant));
        let as_ = format!("@{}", caller.key());
        let asked = super::call::Asked {
            id: id.map(str::to_string),
            waits: self.outside.off_world,
            replies: reply.into_iter().collect(),
            ..super::call::Asked::default()
        };
        let (outcome, kept) = self.call_asked(effect, &as_, args, Some(caller), asked);
        self.given_tenant = outer;
        (outcome, kept.told)
    }

    /// What of the log this node does not hold, said once: a row of a collection spread by row whose Id falls on
    /// another node, or a value of a group another node holds that is not as the program starts it. A list of nodes
    /// changed under a log is a move, which a node does not do by itself.
    #[must_use]
    pub fn misplaced(&self) -> Option<String> {
        let node = self.node.as_ref()?;
        let placed = &node.placed;
        let fresh = self.fresh();
        for (at, name) in self.c.shared.iter().enumerate() {
            let Some(placement) = placed.placement(name) else { continue };
            let value = &self.st.shared[at];
            // A row is placed by its Id, a row of an organisation by the organisation's, and a row of a domain by its root's.
            let by =
                match placement {
                    skelpy_core::check::place::Placement::Row => Some("id"),
                    skelpy_core::check::place::Placement::Org => self.prog.tenant.as_ref().map(|tenant| {
                        if tenant.organisations.contains(&**name) { "id" } else { tenant.field.as_str() }
                    }),
                    skelpy_core::check::place::Placement::Domain(field) => Some(field.as_str()),
                    skelpy_core::check::place::Placement::Group(_) => None,
                };
            if let (Some(by), Value::List(rows)) = (by, value)
                && rows
                    .iter()
                    .any(|row| row.field(by).is_some_and(|id| !matches!(id, Value::None) && !placed.holds(id)))
            {
                return Some(format!("the log holds a row of {name} that the list of nodes places on another node"));
            }
            if let skelpy_core::check::place::Placement::Group(group) = placement {
                let here = placed.node_of(crate::cluster::group_domain(group)) == placed.own;
                if !here && *value != fresh.st.shared[at] {
                    return Some(format!("the log holds {name}, which the list of nodes places on another node"));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The rows a node holds of a collection.
    fn rows(of: &[&str]) -> List {
        of.iter().map(|text| Value::text(*text)).collect::<Vec<Value>>().into()
    }

    fn whole(values: Vec<(usize, Value)>) -> Whole {
        Whole { up_to: UpTo::default(), values }
    }

    #[test]
    fn a_collection_spread_over_the_nodes_is_joined_once_though_a_node_holds_other_names_too() {
        // Of the shared names, the first is a value one node holds, as a group keeps it, and the second a collection
        // each node holds its rows of: whichever node holds the value, the collection is joined for them all.
        let (trees, more) = (rows(&["ash", "birch"]), rows(&["cedar"]));
        for holder in ["a", "b"] {
            let together = Together::new(&["b".to_string(), "a".to_string()], true);
            assert!(together.shown().is_none(), "nothing is shown until each node gave");
            for (node, part) in [("a", &trees), ("b", &more)] {
                let mut values = vec![(1, Value::List(part.clone()))];
                if node == holder {
                    values.insert(0, (0, Value::Int(3)));
                }
                together.give(node, whole(values));
            }
            let shown = together.shown().expect("each node gave");
            assert!(!shown.joined.contains_key(&0), "a value one node holds is not joined");
            let mut joined = shown.joined.get(&1).cloned().expect("the collection is joined");
            // The rows of the nodes in the order of their names, and no reading of them again to say so.
            let all = joined.of(&[&trees, &more]);
            let said: Vec<String> = all.iter().map(Value::show).collect();
            assert_eq!(said, ["ash", "birch", "cedar"], "with the value held by {holder}");
            // What was shown is shown again as it is, until a node gives.
            assert!(Arc::ptr_eq(&shown, &together.shown().expect("shown")));
            together.give("b", whole(vec![(1, Value::List(rows(&["cedar", "dogwood"])))]));
            let after = together.shown().expect("shown");
            assert!(!Arc::ptr_eq(&shown, &after) && after.joined.contains_key(&1));
        }
    }

    #[test]
    fn nodes_that_are_not_every_node_of_their_cluster_join_nothing() {
        let together = Together::new(&["a".to_string(), "b".to_string()], false);
        together.give("a", whole(vec![(0, Value::List(rows(&["ash"])))]));
        together.give("b", whole(vec![(0, Value::List(rows(&["birch"])))]));
        assert!(together.shown().expect("each node gave").joined.is_empty());
    }
}
