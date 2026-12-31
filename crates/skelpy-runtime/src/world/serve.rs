//! What a server asks of a world besides its calls (docs/spec/protocols.md): its wall clock, which moves the world's
//! time and fires what falls due; the person of each device, by the hash of its token, kept with the log; the sockets
//! an address and a person may hold open; a code that makes another device the same person; and a message of another
//! system through a gate, signed with the gate's secret and run once for its key.

use super::queue::{self, Quota};
use super::{Outcome, Thrown, World};
use crate::outside::words::words_args;
use skelpy_core::hash::{Hash, same, sha256_hex};
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, hex};
use std::sync::Arc;

/// The sockets an address may hold open at once.
pub const SOCKETS_PER_ADDRESS: usize = 200;
/// The sockets a person may hold open at once.
pub const SOCKETS_PER_PERSON: usize = 16;
/// The people new to this server an address may bring in an hour.
pub const ADDRESS_QUOTA: f64 = 100.0;
/// The most a gate's message holds, and its key.
const GATE_KEY_MAX: usize = 256;
/// How long a code that makes another device the same person lives, and how many a person holds at once.
pub const CODE_LIFE_MS: i64 = 5 * 60_000;
const CODES_PER_PERSON: usize = 5;
/// How many codes that are not there an address may give, and for how long it is told to wait after.
const JOIN_FAILURES: u32 = 10;
const JOIN_WINDOW_MS: i64 = 10 * 60_000;
/// The letters of a code a person types: none that looks like another.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).expect("the system's randomness");
    bytes
}

/// The milliseconds since 1970 on this machine's clock, the clock a server's world runs on.
#[must_use]
pub fn wall_clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// What the log keeps of a token, which is what a window holds in its cookie and proves who it is: its hash, so a
/// copy of the log is not a way in.
#[must_use]
pub fn token_key(token: &str) -> String {
    sha256_hex(format!("skelpy-account\0{token}"))
}

/// A token: 128 random bits, as 32 small hex digits.
#[must_use]
pub fn new_token() -> String {
    hex(&random::<16>())
}

/// Whether a text is a token as `new_token` makes one: anything else a cookie or a request says is none.
#[must_use]
pub fn is_token(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// A code of ten of the 32 letters, `ABCDE-FGHJK`: 50 bits.
fn new_code() -> String {
    let letters: String = random::<10>().iter().map(|byte| char::from(CODE_ALPHABET[usize::from(byte & 31)])).collect();
    format!("{}-{}", &letters[..5], &letters[5..])
}

/// What a person typed, as the code it means: upper case, no dash or space, and the letters a code never has read as
/// the digits they look like.
fn typed_code(text: &str) -> String {
    text.to_uppercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| match c {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

/// The hash a code of `/account` is kept by, which also places it on a node of a cluster.
#[must_use]
pub fn code_key(code: &str) -> String {
    sha256_hex(format!("skelpy-link\0{}", typed_code(code)))
}

/// A device of a person, as `/account/devices` lists it: the hash of its token, whether it is the one asking, and when
/// this server last saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// The hash of its token, which names it and lets no one in.
    pub device: String,
    /// Whether it is the device that asks.
    pub current: bool,
    /// When this server last saw it, on the wall clock: none when not since it started.
    pub seen: Option<i64>,
}

/// What a second device gives to be the same person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Joined {
    /// The token of the new device.
    Token(String),
    /// No such code, or one that ran out.
    Unknown,
    /// The address gave too many codes that were not there.
    Busy,
}

/// How a gate's message ended: its outcome, whether it ran before by its key, and what to tell the sender of a message
/// that says nothing a gate can run.
#[derive(Clone, Debug)]
pub struct Delivered {
    /// What the call came to.
    pub outcome: Outcome,
    /// Whether it ran before by its key, and not again.
    pub duplicate: bool,
    /// What the sender is told of a message that says nothing a gate runs.
    pub why: Option<String>,
    /// On a node of a cluster, a message whose effect's domain another node holds, which is not run here: where it is
    /// sent on, and what that node takes once for its key.
    pub away: Option<GateAway>,
}

/// A gate's message that reached a node that does not hold its effect's domain: the node that does, and what it takes
/// there once for the key.
#[derive(Clone, Debug)]
pub struct GateAway {
    /// The node of the effect's domain.
    pub node: String,
    /// The gate it came through.
    pub gate: String,
    /// The effect it calls, with its arguments.
    pub effect: String,
    /// The arguments.
    pub args: Vec<Value>,
    /// Its key, with the gate's name, as the node keeps it.
    pub key: String,
}

/// What a server counts at its door of who comes in: the sockets each address and each person holds open, and the people
/// new to it that each address brought in the hour. The nodes a server hosts, as the cores of one, count them together
/// (`World::at_door`), so a share is of the server and not of each node: it is the one thing they hold in common, taken
/// as a window opens and as it closes, and by no call.
#[derive(Default)]
pub struct Door {
    sockets: std::collections::HashMap<String, usize>,
    addresses: queue::Buckets,
}

/// What the server keeps of devices and sockets, not in the log but the people: the wall clock, codes, the sockets open,
/// and when each device was last seen.
#[derive(Default)]
pub(crate) struct Devices {
    pub(crate) clock: Option<fn() -> i64>,
    pub(crate) accounts: std::collections::HashMap<String, Value>,
    /// The devices that came and went and are not on the disk yet, each as the frame of the log it is.
    pub(crate) unsaved: Vec<Value>,
    links: std::collections::HashMap<String, (Value, i64)>,
    failures: std::collections::HashMap<String, (u32, i64)>,
    door: Arc<std::sync::Mutex<Door>>,
    seen: std::collections::HashMap<String, i64>,
    /// On a node of a cluster, the people of devices whose accounts are on other nodes, as those nodes said when the
    /// windows came; and when each other node last said its windows.
    remote: std::collections::HashMap<String, Value>,
    pub(crate) presence_said: std::collections::HashMap<String, i64>,
}

/// How far ahead of this machine's clock the last event of a log may be before the server says so: a minute, more than a
/// clock is set back by as it is kept in time.
const CLOCK_AHEAD_MS: i64 = 60_000;

/// How long a node may say nothing of its windows before they are no longer counted on the others: it says them at
/// least every ten seconds.
const PRESENCE_SAID_MS: i64 = 30_000;

impl World {
    /// The world's time from now on is the wall clock's, which `clock` reads, as a server's is: a call is stamped with
    /// it, and what falls due runs when `tick` reaches it.
    pub fn start_clock(&mut self, clock: fn() -> i64) {
        self.operator.started = clock();
        self.devices.clock = Some(clock);
        let now = clock();
        if self.st.time < now && self.st.seq == 0 {
            self.st.time = now;
        }
        // The jobs of `every` the log says nothing of are had from now on.
        if self.place_jobs(now.max(self.st.time)) {
            self.say_jobs();
        }
        // The time of the log goes on from its last event, so one a clock that was wrong left ahead of this one's keeps
        // what is due waiting until this one is past it.
        let ahead = self.st.time - now;
        if ahead > CLOCK_AHEAD_MS {
            self.server_log(format!(
                "the last event of the log is of {}, {} after this machine's clock: nothing the clock runs is due before then, so set the clock right, or, if the one that wrote the event was wrong, put back a copy from before it with the command restore",
                Value::Time(self.st.time).show(),
                Value::Duration(ahead - ahead % 1000).show()
            ));
        }
    }

    /// What the server keeps beside the log taken from the world that ran the program before, in the same process: the
    /// devices and their sockets, which stay open, the calls that wait, and the server's log.
    pub fn carry_over(&mut self, before: &mut World) {
        self.devices = std::mem::take(&mut before.devices);
        let unset = self.unset();
        self.logs.go_on(&mut before.logs);
        if unset != before.unset() {
            self.say_unset();
        }
        self.audited = std::mem::take(&mut before.audited);
        self.carry_calls(before);
        self.goes_on_refused(before);
    }

    // The variables of the environment that hold a key or an address of the program and are not set, each with what
    // asks for it.
    pub(crate) fn unset(&self) -> Vec<(String, String)> {
        let secrets = self.prog.secrets().zip(&self.st.material);
        let empty = secrets.filter(|(secret, held)| held.is_empty() && !secret.env.is_empty());
        empty.map(|(secret, _)| (secret.env.clone(), secret.name.clone())).collect()
    }

    /// The keys and the addresses that the program takes from the environment and that are not there, said in the
    /// server's log as it starts, and not at the first call that needs one.
    pub fn say_unset(&mut self) {
        for (env, name) in self.unset() {
            self.server_log(format!(
                "{env} is not set, so what needs {name} is refused until the server starts with it"
            ));
        }
    }

    pub(crate) fn wall(&self) -> Option<i64> {
        self.devices.clock.map(|clock| clock())
    }

    /// The clock has reached now: what fell due runs, each as one event of the clock.
    ///
    /// # Errors
    /// When a call that falls due stops with a mistake the program cannot answer.
    pub fn tick(&mut self) -> Result<(), Thrown> {
        let Some(now) = self.wall() else { return Ok(()) };
        // A clock that jumped over two times of a job is a server that did not run meanwhile, was down or its machine
        // slept: the job runs once, and not once for each time that came. A test that moves its clock runs each one, by
        // `advance`.
        self.catch_up(now);
        let ran = self.advance((now - self.st.time).max(0));
        self.expire_waits();
        ran
    }

    /// The earliest time something falls due, on the wall clock: a job of `after` or of `every`, a message to send, the
    /// end of a day a value is kept until, the rows of an organisation taken away, which are cleared at once, or the
    /// second a call that waits may wait.
    #[must_use]
    pub fn next_due(&self) -> Option<i64> {
        // A message due already is delivered at the end of each turn, and one that is held, by a write off the world or
        // by an effect another call holds, is tried again then: the clock wakes for those due later.
        let now = self.st.time;
        let messages = self.st.outbox.earliest_after(now);
        // The end of a day a value is kept until, when the clock clears it and deletes its key.
        let kept = self.keys.next_day();
        // The rows of an organisation taken away, cleared at once, a bounded number at each wake; in a program with
        // organisations, those found from the state when it starts too.
        let closing = (self.prog.tenant.is_some() && self.closing.as_ref().is_none_or(|closing| !closing.is_empty()))
            .then_some(now);
        // The rows of a root of a domain taken away, which a commit clears after it, and the clock when they are left:
        // in a program with domains, those found from the state when it starts too.
        let dropping = (!self.prog.domains.roots.is_empty()
            && self.dropping.as_ref().is_none_or(|dropping| !dropping.is_empty()))
        .then_some(now);
        // A call that waits is refused as busy once it has waited a second, whether or not what it waits for comes.
        let waits = self.first_wait_ends();
        // The places of people's values the archive took, which the end of each turn lets go of some of: turns
        // follow one another until they all are, so a server that nothing calls does not hold them.
        let letting_go = self.st.marks.going_through().then_some(now);
        let due = self.job_due().into_iter().chain(messages).chain(kept).chain(closing).chain(dropping);
        due.chain(waits).chain(letting_go).min()
    }

    /// A token for a new device: on a node of a cluster, one whose account is on this node.
    #[must_use]
    pub fn fresh_token(&self) -> String {
        loop {
            let token = new_token();
            if self.account_home(&token_key(&token)).is_none() {
                return token;
            }
        }
    }

    /// The node a device's account, or a code of `/account`, is on, by the hash of its token or code: none for this one,
    /// and on a server alone.
    #[must_use]
    pub fn account_home(&self, key: &str) -> Option<String> {
        self.home_of(crate::cluster::account_domain(key))
    }

    /// The node that counts the codes of `/account` an address gives, wherever it gives them and wherever they are:
    /// none for this one, and on a server alone.
    #[must_use]
    pub fn address_home(&self, address: &str) -> Option<String> {
        self.home_of(crate::cluster::address_domain(address))
    }

    fn home_of(&self, domain: crate::cluster::Domain) -> Option<String> {
        let placed = &self.node.as_ref()?.placed;
        let node = placed.node_of(domain);
        (node != placed.own).then(|| node.to_string())
    }

    /// The person of a device, made when the device is new, and kept with the log; on a node of a cluster, the person
    /// the node of its account said, which the server asked when the window came.
    pub fn account(&mut self, token: &str) -> Value {
        let key = token_key(token);
        if self.account_home(&key).is_some() {
            if let Some(id) = self.devices.remote.get(&key) {
                return id.clone();
            }
            // The server asks the node of the account before a window is bound, so this is a stranger here.
            self.server_log("the account of a device is on another node, which was not asked");
            return self.new_id();
        }
        self.account_of_key(&key)
    }

    /// On the node a device's account is on: its person, none when the device is new.
    #[must_use]
    pub fn known_account(&self, key: &str) -> Option<&Value> {
        self.devices.accounts.get(key)
    }

    /// On the node a device's account is on: its person, made when the device is new.
    pub fn account_of_key(&mut self, key: &str) -> Value {
        if let Some(id) = self.devices.accounts.get(key) {
            return id.clone();
        }
        let id = self.new_id();
        self.keep_account(key.to_string(), id.clone());
        id
    }

    /// The person of a device whose account is on another node, as that node said it.
    pub fn know_account(&mut self, token: &str, id: Value) {
        self.devices.remote.insert(token_key(token), id);
    }

    // The person of a device by the hash of its token: this node's account, or one another node said.
    fn id_of_key(&self, key: &str) -> Option<&Value> {
        self.devices.accounts.get(key).or_else(|| self.devices.remote.get(key))
    }

    fn keep_account(&mut self, key: String, id: Value) {
        self.save_account(&key, Some(&id));
        self.devices.accounts.insert(key, id);
        self.persist();
    }

    /// A window bound to the device that holds `token`: its person is the device's. It is sent nothing, and is not there
    /// for the others, until it arrives and says where it is.
    pub fn bind(&mut self, name: &str, token: &str) -> Value {
        let id = self.account(token);
        let id = self.session(name, Some(id));
        self.not_arrived(name);
        id
    }

    /// The person of a device: none when it is not one.
    #[must_use]
    pub fn person_of(&self, token: &str) -> Option<Value> {
        self.id_of_key(&token_key(token)).cloned()
    }

    /// A device seen now, which its person's list of devices says.
    pub fn seen(&mut self, token: &str) {
        let key = token_key(token);
        if self.id_of_key(&key).is_some() {
            let now = self.wall().unwrap_or(self.st.time);
            self.devices.seen.insert(key, now);
        }
    }

    /// The door of the server this world is of, to be the door of the worlds hosted with it.
    #[must_use]
    pub fn door(&self) -> Arc<std::sync::Mutex<Door>> {
        self.devices.door.clone()
    }

    /// This world at the door of a server that hosts it with others: what it counts of an address and of a person is
    /// counted with what they do.
    pub fn at_door(&mut self, door: Arc<std::sync::Mutex<Door>>) {
        self.devices.door = door;
    }

    /// A socket let in, while its address and its person hold fewer than their share open, and a person new to this
    /// server is one of the new people its address may bring in this hour.
    pub fn admit(&mut self, address: &str, token: &str) -> bool {
        let (from, person) = (format!("a:{address}"), format!("t:{}", token_key(token)));
        let now = self.wall().unwrap_or(self.st.time);
        let new = self.person_of(token).is_none();
        let refused = {
            let mut door = self.devices.door.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let held = |door: &Door, key: &String| door.sockets.get(key).copied().unwrap_or(0);
            if held(&door, &from) >= SOCKETS_PER_ADDRESS {
                Some(format!("refused a window: its address holds {SOCKETS_PER_ADDRESS} open"))
            } else if held(&door, &person) >= SOCKETS_PER_PERSON {
                Some(format!("refused a window: its person holds {SOCKETS_PER_PERSON} open"))
            } else if new && !queue::take(&mut door.addresses, &Quota::address(address), 1.0, ADDRESS_QUOTA, now) {
                Some("refused a window: its address brought in as many new people as it may in an hour".to_string())
            } else {
                *door.sockets.entry(from).or_default() += 1;
                *door.sockets.entry(person).or_default() += 1;
                None
            }
        };
        match refused {
            Some(why) => {
                self.server_log(why);
                false
            }
            None => true,
        }
    }

    /// A socket that closed.
    pub fn leave(&mut self, address: &str, token: &str) {
        let mut door = self.devices.door.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for key in [format!("a:{address}"), format!("t:{}", token_key(token))] {
            match door.sockets.get(&key).copied().unwrap_or(1) {
                0 | 1 => {
                    door.sockets.remove(&key);
                }
                left => {
                    door.sockets.insert(key, left - 1);
                }
            }
        }
    }

    // A code for a person, the oldest of theirs let go past the most they hold.
    fn code_for(&mut self, id: Value) -> String {
        let now = self.wall().unwrap_or(self.st.time);
        self.devices.links.retain(|_, (_, expires)| *expires > now);
        let mut mine: Vec<(String, i64)> = self
            .devices
            .links
            .iter()
            .filter(|(_, (held, _))| *held == id)
            .map(|(key, (_, expires))| (key.clone(), *expires))
            .collect();
        mine.sort_by_key(|(_, expires)| *expires);
        while mine.len() >= CODES_PER_PERSON {
            let (key, _) = mine.remove(0);
            self.devices.links.remove(&key);
        }
        // On a node of a cluster, a code is on the node its hash falls on, as an account is: this one.
        let code = loop {
            let code = new_code();
            if self.account_home(&code_key(&code)).is_none() {
                break code;
            }
        };
        self.devices.links.insert(code_key(&code), (id, now + CODE_LIFE_MS));
        code
    }

    /// A code that makes another device the person of the device that holds `token`; none for a device with no person.
    pub fn link_code(&mut self, token: &str) -> Option<String> {
        let id = self.person_of(token)?;
        Some(self.code_for(id))
    }

    /// A code that makes a window the operator.
    pub fn operator_code(&mut self) -> String {
        let id = self.st.operator_id.clone();
        self.code_for(id)
    }

    /// The token of a new device that is the person the code was made for, once; an address that keeps giving codes
    /// that are not there is told to wait.
    pub fn join(&mut self, code: &str, address: &str) -> Joined {
        if !self.try_code(address) {
            return Joined::Busy;
        }
        let Some(id) = self.take_code(code) else { return Joined::Unknown };
        self.found_code(address);
        Joined::Token(self.new_device(id))
    }

    /// A code an address gives, counted as one that is not there until it is found: false when it gave as many as it
    /// may in a while, and is told to wait. On a node of a cluster, asked of the node that counts for the address.
    pub fn try_code(&mut self, address: &str) -> bool {
        let now = self.wall().unwrap_or(self.st.time);
        let failed = self.devices.failures.entry(address.to_string()).or_insert((0, now));
        if now - failed.1 >= JOIN_WINDOW_MS {
            *failed = (0, now);
        }
        if failed.0 >= JOIN_FAILURES {
            self.server_log(
                "refused a code for a device: its address gave as many that are not there as it may in a while",
            );
            return false;
        }
        failed.0 += 1;
        true
    }

    /// A code an address gave was there, and is not counted against it.
    pub fn found_code(&mut self, address: &str) {
        let Some((count, _)) = self.devices.failures.get_mut(address) else { return };
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.devices.failures.remove(address);
        }
    }

    /// On the node a code is on: the person it was made for, once; none when there is no such code.
    pub fn take_code(&mut self, code: &str) -> Option<Value> {
        let now = self.wall().unwrap_or(self.st.time);
        self.devices.links.remove(&code_key(code)).filter(|(_, expires)| *expires > now).map(|(id, _)| id)
    }

    /// A new device of a person, whose account is on this node: its token.
    pub fn new_device(&mut self, id: Value) -> String {
        let token = self.fresh_token();
        self.keep_account(token_key(&token), id);
        token
    }

    /// Whether the device that holds `token` was a person and is not now.
    #[must_use]
    pub fn signed_out(&self, token: &str) -> bool {
        self.person_of(token).is_none()
    }

    /// The devices of the person who holds `token`, this one first and then the last seen; on a node of a cluster,
    /// with what the other nodes said of the person's devices, `others`.
    #[must_use]
    pub fn devices(&self, token: &str, others: &[(String, Option<i64>)]) -> Vec<Device> {
        let mine = token_key(token);
        let Some(id) = self.id_of_key(&mine) else { return Vec::new() };
        let mut seen: Vec<(String, Option<i64>)> = Vec::new();
        for (device, at) in self.devices_of(id).into_iter().chain(others.iter().cloned()) {
            match seen.iter_mut().find(|(held, _)| *held == device) {
                Some((_, before)) => *before = at.max(*before).or(*before),
                None => seen.push((device, at)),
            }
        }
        let mut out: Vec<Device> =
            seen.into_iter().map(|(device, seen)| Device { current: device == mine, device, seen }).collect();
        out.sort_by(|a, b| b.current.cmp(&a.current).then(b.seen.unwrap_or(0).cmp(&a.seen.unwrap_or(0))));
        out
    }

    /// The devices of a person this node holds, or has seen of another node's, each with when this node last saw it.
    #[must_use]
    pub fn devices_of(&self, id: &Value) -> Vec<(String, Option<i64>)> {
        let own = self.devices.accounts.iter().filter(|(_, other)| *other == id).map(|(key, _)| key);
        let known = self
            .devices
            .remote
            .iter()
            .filter(|(key, other)| *other == id && self.devices.seen.contains_key(*key))
            .map(|(key, _)| key);
        let mut keys: Vec<&String> = own.chain(known).collect();
        keys.sort();
        keys.dedup();
        keys.into_iter().map(|key| (key.clone(), self.devices.seen.get(key).copied())).collect()
    }

    /// Every device of a person stops being them, but the one `keep` names, or only the one `only` names; the codes
    /// not yet given go too when every other device does. The hashes of the tokens of the devices that went.
    pub fn sign_out(&mut self, id: &Value, keep: Option<&str>, only: Option<&str>) -> Vec<String> {
        let going = |map: &std::collections::HashMap<String, Value>| -> Vec<String> {
            map.iter()
                .filter(|(key, other)| {
                    *other == id && keep != Some(key.as_str()) && only.is_none_or(|only| only == key.as_str())
                })
                .map(|(key, _)| key.clone())
                .collect()
        };
        let own = going(&self.devices.accounts);
        let known = going(&self.devices.remote);
        for key in &own {
            self.devices.accounts.remove(key);
            self.devices.seen.remove(key);
            self.save_account(key, None);
        }
        for key in &known {
            self.devices.remote.remove(key);
            self.devices.seen.remove(key);
        }
        if only.is_none() {
            self.devices.links.retain(|_, (held, _)| held != id);
        }
        self.persist();
        own.into_iter().chain(known).collect()
    }

    /// Every other device of the person who holds `token` signed out, or the one `device` names: how many were.
    pub fn sign_out_others(&mut self, token: &str, device: Option<&str>) -> usize {
        let mine = token_key(token);
        let Some(id) = self.id_of_key(&mine).cloned() else { return 0 };
        self.sign_out(&id, Some(&mine), device).len()
    }

    /// Every window that is the operator made a stranger: how many devices were.
    pub fn unlink_operator(&mut self) -> usize {
        let id = self.st.operator_id.clone();
        self.sign_out(&id, None, None).len()
    }

    /// The windows of the nodes that said nothing of them for thirty seconds, down or cut off from this one, no longer
    /// counted here: the screens whose presence changed, for their windows to be told.
    pub fn expire_presence(&mut self) -> Vec<Arc<str>> {
        let now = self.wall().unwrap_or(self.st.time);
        let quiet: Vec<String> = self
            .devices
            .presence_said
            .iter()
            .filter(|(_, at)| now - **at >= PRESENCE_SAID_MS)
            .map(|(node, _)| node.clone())
            .collect();
        let mut screens: Vec<Arc<str>> = Vec::new();
        for node in quiet {
            self.devices.presence_said.remove(&node);
            for screen in self.drop_presence(&node) {
                if !screens.contains(&screen) {
                    screens.push(screen);
                }
            }
        }
        screens
    }

    /// A message of another system through a gate: its body, JSON, `{"key", "call", "args"}`, signed whole with an
    /// HMAC-SHA-256 under the gate's secret, compared in a time that does not depend on how much of it matches; run as
    /// the gate, once for its key. A message not signed so is refused with nothing said of why.
    pub fn deliver(&mut self, gate: &str, body: &str, signature: &str) -> Delivered {
        self.deliver_as(gate, body, signature, None)
    }

    /// A message through a gate, as a server takes it: with the number of who waits for it, by which a call that waits
    /// off the world for another system is answered once it ends, as a window's is.
    pub fn deliver_as(&mut self, gate: &str, body: &str, signature: &str, reply: Option<u64>) -> Delivered {
        let refused = |failure: &str, why: Option<String>| Delivered {
            outcome: Outcome::Failed(failure.into()),
            duplicate: false,
            why,
            away: None,
        };
        let prog = self.prog.clone();
        let Some((_, found)) = prog.gates().find(|(_, held)| held.name == gate) else {
            return refused("unavailable", Some("no such gate".into()));
        };
        let at = self.st.secrets.iter().position(|(held, _)| **held == *found.secret);
        let material = at.and_then(|at| self.st.material.get(at)).cloned().unwrap_or_default();
        if material.is_empty() {
            self.server_log(format!("gate {gate} is closed: its secret {} is not set", found.secret));
            return refused("closed", Some("the gate is closed".into()));
        }
        let code = Hash::Sha256.keyed(material.as_bytes(), body.as_bytes());
        if !skelpy_core::value::unhex(signature).is_some_and(|given| same(&given, &code)) {
            self.server_log(format!("gate {gate} refused a message that {} does not sign", found.secret));
            return refused("forbidden", None);
        }
        let mut wrong = |what: &str, why: String| {
            self.server_log(format!("gate {gate} refused a message: {what}"));
            refused("unavailable", Some(why))
        };
        let Ok(Json::Object(message)) = parse_json(body) else {
            return wrong("its body is not JSON", "the body is not JSON".into());
        };
        let field = |name: &str| message.iter().find(|(held, _)| held == name).map(|(_, value)| value);
        let Some(Json::Text(token)) = field("key")
            .filter(|key| matches!(key, Json::Text(key) if !key.is_empty() && key.chars().count() <= GATE_KEY_MAX))
        else {
            let why = format!("key is a text of 1 to {GATE_KEY_MAX} characters");
            return wrong(&why, why.clone());
        };
        let call = match field("call") {
            Some(Json::Text(call)) => found.calls.iter().find(|one| one.name == *call),
            _ => None,
        };
        let Some(listed) = call else {
            let names: Vec<&str> = found.calls.iter().map(|one| one.name.as_str()).collect();
            let why = format!("call is one of {}", names.join(", "));
            return wrong(&why, why.clone());
        };
        let words: Option<Vec<String>> = match field("args") {
            Some(Json::List(args)) => {
                args.iter().map(|arg| if let Json::Text(text) = arg { Some(text.clone()) } else { None }).collect()
            }
            _ => None,
        };
        let Some(words) = words else {
            let why = "args is a list of texts, one for each argument";
            return wrong(why, why.into());
        };
        let args = match words_args(&prog, &listed.name, &listed.params, &words) {
            Ok(args) => args,
            // What is wrong with an argument quotes it, and it may be a person's.
            Err(why) => return wrong(&format!("its args are not what {} takes", listed.name), why),
        };
        let token = format!("{gate}\0{token}");
        // On a node of a cluster, a message whose effect's domain another node holds is not run here: it says the node,
        // for the server to send it on with its key, and that node takes it once for that key.
        let caller = self.gate_caller(gate);
        if let Some(node) = self.elsewhere(&listed.name, &args, &caller, None) {
            let away = GateAway { node, gate: gate.to_string(), effect: listed.name.clone(), args, key: token };
            return Delivered {
                outcome: Outcome::Failed("elsewhere".into()),
                duplicate: false,
                why: None,
                away: Some(away),
            };
        }
        self.take_gate(gate, &listed.name, args, &token, reply)
    }
}
