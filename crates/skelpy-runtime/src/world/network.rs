//! A network between the nodes of a cluster in one process, for tests (docs/design/domains.md): each node is a world
//! with its own log, and a message whose effect runs on another node crosses this network, which, by a seed, delays
//! it, delivers another first, loses it on the way there or its answer on the way back, delivers it twice, or stops a
//! node and starts it again from its log. A sender keeps a message until the other node has said it took it, so
//! nothing is lost: what the network loses is sent again. What a node asks of a model, a service, or a database is
//! answered at a moment the seed chooses too, `Awaited`.

use super::awaited::{Awaited, Ended};
use super::compile::Compiled;
use super::node::{Node, Reach, Routed, said};
use super::simulate::Random;
use super::{Ids, Outcome, Thrown, World};
use crate::cluster::Placed;
use skelpy_core::check::program::Program;
use skelpy_core::log::event::Crossing;
use skelpy_core::value::{Value, codec};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

/// What can happen to a message, a copy, or a node at a step of the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A message delivered.
    Deliver,
    /// A message delivered twice.
    Twice,
    /// A message lost on the way.
    Lose,
    /// A message taken, and its answer lost on the way back.
    LoseAnswer,
    /// A node stopped and started again from its log.
    Restart,
    /// A copy of a node's state sent to another.
    Copy,
    /// A copy lost on the way.
    LoseCopy,
    /// A message a node sent to itself delivered.
    Local,
    /// A node that stops answering, or answers again.
    Silent,
}

const ALL: [Fault; 9] = [
    Fault::Deliver,
    Fault::Twice,
    Fault::Lose,
    Fault::LoseAnswer,
    Fault::Restart,
    Fault::Copy,
    Fault::LoseCopy,
    Fault::Local,
    Fault::Silent,
];

// The nodes, which a node reaches when a test's call is routed, with what the network says.
struct Nodes {
    names: Vec<String>,
    worlds: Vec<Mutex<World>>,
    trace: Mutex<Vec<String>>,
    ran_on: Mutex<Option<RanOn>>,
}

/// Where a call routed over this network ran, and what the log of that node said of it.
pub struct RanOn {
    /// The node's name.
    pub node: String,
    /// The lines of its log, which it keeps no more.
    pub logged: Vec<String>,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Nodes {
    fn at(&self, name: &str) -> usize {
        self.names.iter().position(|one| one == name).unwrap_or(0)
    }

    // A step of a node with the call of another node's window as that node opened it, `buy as anna`: a node knows such a
    // window by its person alone, `buy as @<id>`.
    fn as_opened(&self, step: String) -> String {
        let Some((before, after)) = step.split_once(" as @") else { return step };
        let end = after.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(after.len());
        let (person, rest) = after.split_at(end);
        match self.worlds.iter().find_map(|world| lock(world).opened_as(person)) {
            Some(name) => format!("{before} as {name}{rest}"),
            None => step,
        }
    }
}

// How a node reaches the others: over this network.
struct Over(Weak<Nodes>);

impl Reach for Over {
    fn call(&self, node: &str, from: &str, call: Routed) -> Outcome {
        let Some(nodes) = self.0.upgrade() else { return Outcome::Failed("unavailable".into()) };
        let effect = call.effect.clone();
        let (outcome, logged) = {
            let mut world = lock(&nodes.worlds[nodes.at(node)]);
            let before = world.logs.lines.len();
            let outcome = world.take_routed(&call);
            let from = before.min(world.logs.lines.len());
            (outcome, world.logs.lines.split_off(from))
        };
        *lock(&nodes.ran_on) = Some(RanOn { node: node.to_string(), logged });
        lock(&nodes.trace).push(format!("call {effect} from {from} on {node}: {}", said(&outcome)));
        outcome
    }

    fn start(&self, node: &str, name: &str, value: Value) {
        if let Some(nodes) = self.0.upgrade() {
            lock(&nodes.worlds[nodes.at(node)]).start_named(name, value);
        }
    }
}

/// The nodes of a cluster in one process, and the network between them.
pub struct SimNetwork {
    nodes: Arc<Nodes>,
    /// The seed's generator, which chooses what the network does.
    pub roll: Random,
    // What each node asked of other systems and was not answered yet.
    awaited: Vec<Awaited>,
    // The nodes that do not answer now, in the order they stopped: what is sent to them, or from them, is lost until
    // they answer again.
    silent: Vec<String>,
    // What each node last said of its windows to each other node, by `from>to`.
    presence_sent: HashMap<String, Vec<u8>>,
}

impl SimNetwork {
    /// A cluster of the nodes of `placed`, each a world of the program with the identities `ids` gives it.
    pub fn new(
        prog: &Arc<Program>,
        c: &Arc<Compiled>,
        placed: &[Arc<Placed>],
        roll: Random,
        ids: impl Fn(&str) -> Ids,
    ) -> SimNetwork {
        let people = Arc::new(Mutex::new(HashMap::new()));
        // The nodes reach the same systems, as servers of one program do: those of a test.
        let outside = crate::outside::Outside::default();
        outside.of_a_test();
        let nodes = Arc::new_cyclic(|weak: &Weak<Nodes>| {
            let worlds = placed
                .iter()
                .map(|placed| {
                    let reach: Arc<dyn Reach> = Arc::new(Over(weak.clone()));
                    let ids = ids(&placed.own);
                    let node = Node::new(placed.clone(), Some(people.clone()), Some(reach));
                    let mut world = World::of_a_node(prog.clone(), c.clone(), ids, node);
                    world.delivery.auto = false;
                    world.logs.echo = false;
                    world.outside = outside.sharing();
                    world.ask_off_world();
                    Mutex::new(world)
                })
                .collect();
            Nodes {
                names: placed.iter().map(|placed| placed.own.clone()).collect(),
                worlds,
                trace: Mutex::new(Vec::new()),
                ran_on: Mutex::new(None),
            }
        });
        let awaited = placed.iter().map(|_| Awaited::default()).collect();
        SimNetwork { nodes, roll, awaited, silent: Vec::new(), presence_sent: HashMap::new() }
    }

    /// The names of the nodes.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.nodes.names
    }

    /// A node's world.
    pub fn node(&self, name: &str) -> MutexGuard<'_, World> {
        lock(&self.nodes.worlds[self.nodes.at(name)])
    }

    /// What the network did, in order.
    #[must_use]
    pub fn trace(&self) -> Vec<String> {
        lock(&self.nodes.trace).clone()
    }

    /// A step said.
    pub fn say(&self, step: String) {
        lock(&self.nodes.trace).push(step);
    }

    /// Where the last call routed over this network ran, which is then forgotten.
    pub fn take_ran_on(&self) -> Option<RanOn> {
        lock(&self.nodes.ran_on).take()
    }

    /// A node stopped and started again from its log, as after a crash between two commits, or while a call of its waits
    /// for another system.
    ///
    /// # Errors
    /// When what falls due as it starts stops with a mistake the program cannot answer.
    pub fn restart(&mut self, name: &str) -> Result<(), Thrown> {
        self.say(format!("restart {name}"));
        let at = self.nodes.at(name);
        self.awaited[at].restart(&mut lock(&self.nodes.worlds[at]), &mut self.roll)?;
        // A node started again knows nothing of the other nodes' windows, and is told again.
        let suffix = format!(">{name}");
        self.presence_sent.retain(|key, _| !key.ends_with(&suffix));
        Ok(())
    }

    /// The clock of each node moves on, and what falls due runs, each at its time.
    ///
    /// # Errors
    /// When what falls due stops with a mistake the program cannot answer.
    pub fn move_on(&mut self, ms: i64) -> Result<(), Thrown> {
        for at in 0..self.awaited.len() {
            self.awaited[at].move_on(&mut lock(&self.nodes.worlds[at]), &mut self.roll, ms)?;
        }
        self.take_asks();
        Ok(())
    }

    /// The calls of lines that waited and have ended since this was last asked, each with what the log of the node it ran
    /// on said.
    pub(crate) fn ended(&mut self) -> Vec<Ended> {
        self.awaited.iter_mut().zip(&self.nodes.worlds).flat_map(|(at, world)| at.ended(&mut lock(world))).collect()
    }

    /// The answers of the calls that ended are sent, and what each held of its queue is free.
    pub(crate) fn free(&mut self) {
        self.awaited.iter_mut().zip(&self.nodes.worlds).for_each(|(at, world)| at.free(&mut lock(world)));
        self.take_asks();
    }

    /// Whether a node waits for another system.
    #[must_use]
    pub fn awaits(&self) -> bool {
        self.awaited.iter().any(|awaited| !awaited.is_empty())
    }

    // What each node asked since the last step is on its way, and what came of what it asked is said.
    fn take_asks(&mut self) {
        for (at, awaited) in self.awaited.iter_mut().enumerate() {
            awaited.take(&mut lock(&self.nodes.worlds[at]), &mut self.roll);
            for said in awaited.said() {
                let said = self.nodes.as_opened(said);
                lock(&self.nodes.trace).push(format!("{said}, at {}", self.nodes.names[at]));
            }
        }
    }

    // A node that waits for another system hears its answer, or stops before, when one waits.
    fn answer(&mut self, stops: bool) -> Result<bool, Thrown> {
        if !self.awaits() {
            return Ok(false);
        }
        let waiting: Vec<usize> = (0..self.awaited.len()).filter(|at| !self.awaited[*at].is_empty()).collect();
        let at = self.pick(&waiting);
        let name = self.nodes.names[at].clone();
        if stops && self.roll.roll() < 0.2 {
            self.restart(&name)?;
            return Ok(true);
        }
        self.awaited[at].answer(&mut lock(&self.nodes.worlds[at]), &mut self.roll)?;
        Ok(true)
    }

    // The messages first of their intention that the node that sent them delivers itself, as a server delivers them.
    fn local(&self) -> Vec<(String, Crossing)> {
        let mut out = Vec::new();
        for name in self.names() {
            for job in self.node(name).ready(&skelpy_core::map::Set::default()) {
                out.push((name.clone(), job));
            }
        }
        out
    }

    fn windows_of(&self, node: &str) -> Vec<u8> {
        codec::encode(&self.node(node).presence_summary()).unwrap_or_default()
    }

    /// The copies, of state or of windows, a node has not had of another node, each pair once.
    #[must_use]
    pub fn stale(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for from in self.names() {
            let windows = self.windows_of(from);
            let up_to = self.node(from).up_to();
            for to in self.names() {
                if to == from {
                    continue;
                }
                let behind = !self.node(to).copy_up_to(from).holds(up_to);
                if behind || self.presence_sent.get(&format!("{from}>{to}")) != Some(&windows) {
                    out.push((from.clone(), to.clone()));
                }
            }
        }
        out
    }

    fn copy(&mut self, from: &str, to: &str) -> String {
        let windows = self.windows_of(from);
        let key = format!("{from}>{to}");
        if self.presence_sent.get(&key) != Some(&windows) {
            let summary = self.node(from).presence_summary();
            self.node(to).apply_presence(from, &summary);
            self.presence_sent.insert(key, windows);
        }
        let held = self.node(to).copy_up_to(from);
        let copy = self.node(from).copy_for(held);
        match copy {
            Some(copy) => self.node(to).apply_copy(from, &copy).seq.to_string(),
            None => "up to date".into(),
        }
    }

    /// The messages waiting to cross, each with the node it is from and the node it is for.
    #[must_use]
    pub fn pending(&self) -> Vec<(String, String, Crossing)> {
        let mut out = Vec::new();
        for from in self.names() {
            for (job, to) in self.node(from).remote_heads(|_, _| true) {
                out.push((from.clone(), to.to_string(), job));
            }
        }
        out
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        let at = self.roll.below(items.len());
        items[at].clone()
    }

    // What a node sent itself, delivered: by the pass a server makes at the end of a turn, every message that is due in
    // the server's order, or one alone, in an order the seed chooses, which no server takes and a program may not count
    // on.
    fn deliver_local(&mut self, local: &[(String, Crossing)]) -> Result<bool, Thrown> {
        let (node, job) = self.pick(local);
        if self.roll.below(2) == 0 {
            let count = self.node(&node).deliver_crossings()?;
            self.say(format!("deliver what {node} sent itself: {count}"));
            return Ok(true);
        }
        let done = self.node(&node).step(&job)?;
        self.say(format!("deliver {} ({}) at {node}: {done}", job.name, job.key));
        Ok(true)
    }

    // A message handed from one node to another, which the sender settles by what the other answered.
    fn hand(&self, from: &str, to: &str, job: &Crossing) -> &'static str {
        let group = self.node(from).hand_group(job);
        let result = self.node(to).accept(job, &group);
        self.node(from).settle_handed(job, result)
    }

    /// One step of the network: a message waiting, chosen by the seed, meets one fault, or none; or what a node waits for
    /// is answered. False when nothing waits.
    ///
    /// # Errors
    /// When a message delivered at its own node stops.
    pub fn step(&mut self, faults: &[Fault]) -> Result<bool, Thrown> {
        self.take_asks();
        let stepped = if self.awaits() && self.roll.roll() < 0.5 {
            self.answer(faults.contains(&Fault::Restart))?
        } else {
            self.carry(faults)? || self.answer(false)?
        };
        self.take_asks();
        Ok(stepped)
    }

    // One step of what goes between the nodes, and of what a node sent itself.
    fn carry(&mut self, faults: &[Fault]) -> Result<bool, Thrown> {
        // A node that stops answering, or one that answers again.
        if faults.contains(&Fault::Silent) && self.roll.roll() < 0.05 {
            let node = self.pick(&self.nodes.names.clone());
            if let Some(at) = self.silent.iter().position(|one| *one == node) {
                self.silent.remove(at);
                self.say(format!("{node} answers again"));
            } else {
                self.silent.push(node.clone());
                self.say(format!("{node} stops answering"));
            }
            return Ok(true);
        }
        let local = if faults.contains(&Fault::Local) { self.local() } else { Vec::new() };
        if !local.is_empty() && self.roll.roll() < 0.4 {
            return self.deliver_local(&local);
        }
        let silent = self.silent.clone();
        let reachable = |from: &str, to: &str| !silent.iter().any(|one| one == from || one == to);
        let waiting: Vec<(String, String, Crossing)> =
            self.pending().into_iter().filter(|(from, to, _)| reachable(from, to)).collect();
        let stale: Vec<(String, String)> = self.stale().into_iter().filter(|(from, to)| reachable(from, to)).collect();
        if waiting.is_empty() && stale.is_empty() {
            if !local.is_empty() {
                return self.deliver_local(&local);
            }
            if !self.silent.is_empty() && (!self.pending().is_empty() || !self.stale().is_empty()) {
                // What waits is for a node that does not answer: it answers again, as a node that came back.
                let node = self.silent.remove(0);
                self.say(format!("{node} answers again"));
                return Ok(true);
            }
            return Ok(false);
        }
        let copying: Vec<Fault> =
            faults.iter().copied().filter(|fault| matches!(fault, Fault::Copy | Fault::LoseCopy)).collect();
        if !stale.is_empty() && !copying.is_empty() && (waiting.is_empty() || self.roll.roll() < 0.5) {
            let (from, to) = self.pick(&stale);
            let fault = self.pick(&copying);
            let said = if fault == Fault::Copy {
                format!("copy {from} to {to}: {}", self.copy(&from, &to))
            } else {
                format!("lose the copy of {from} to {to}")
            };
            self.say(said);
            return Ok(true);
        }
        if waiting.is_empty() {
            return if local.is_empty() { Ok(false) } else { self.deliver_local(&local) };
        }
        let faults: Vec<Fault> = faults
            .iter()
            .copied()
            .filter(|fault| {
                matches!(fault, Fault::Deliver | Fault::Twice | Fault::Lose | Fault::LoseAnswer | Fault::Restart)
            })
            .collect();
        if faults.is_empty() {
            return if local.is_empty() { Ok(false) } else { self.deliver_local(&local) };
        }
        let (from, to, job) = self.pick(&waiting);
        let fault = self.pick(&faults);
        let what = format!("{} ({}) from {from} to {to}", job.name, job.key);
        match fault {
            Fault::Lose => self.say(format!("lose {what}")),
            Fault::LoseAnswer => {
                let group = self.node(&from).hand_group(&job);
                let result = self.node(&to).accept(&job, &group);
                self.say(format!("lose the answer to {what}: {result}"));
            }
            Fault::Twice => {
                let group = self.node(&from).hand_group(&job);
                let first = self.node(&to).accept(&job, &group);
                let second = self.hand(&from, &to, &job);
                self.say(format!("deliver {what} twice: {first}, {second}"));
            }
            Fault::Restart => {
                let node = if self.roll.below(2) == 0 { from } else { to };
                self.restart(&node)?;
            }
            _ => {
                let result = self.hand(&from, &to, &job);
                self.say(format!("deliver {what}: {result}"));
            }
        }
        Ok(true)
    }

    /// Every message delivered, with no fault, until none waits; at most so many steps, for a program whose messages
    /// never end.
    ///
    /// # Errors
    /// When the messages did not end, or a message delivered at its own node stopped.
    pub fn settle(&mut self, limit: usize) -> Result<usize, Thrown> {
        self.silent.clear();
        let mut steps = 0;
        while steps < limit && self.step(&[Fault::Deliver, Fault::Copy, Fault::Local])? {
            steps += 1;
        }
        if steps >= limit {
            return Err(Thrown::Error(format!("the messages did not end after {limit} steps")));
        }
        Ok(steps)
    }

    /// Every fault, as a step between two lines of a test meets them.
    #[must_use]
    pub fn all() -> &'static [Fault] {
        &ALL
    }
}
