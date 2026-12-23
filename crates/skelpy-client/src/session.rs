//! A window's session with the server (docs/spec/protocols.md): what the server sent of its screen, what the window set
//! and the server has not answered yet, the calls on their way with their ids, and where the window of each flow is.
//! It reads each message of the server and says what happened, and writes the messages of the window, which the client
//! sends on its connection; what a client draws is its own.

use skelpy_core::bounds::{MESSAGE_BYTES, WINDOW_VALUE_MOST};
use skelpy_core::log::event::record;
use skelpy_core::map::Map;
use skelpy_core::value::delta::{apply_delta, is_delta};
use skelpy_core::value::{Rec, Value, codec};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A call of an effect on its way: its id, the effect, its arguments, the input it was typed into with how many calls of
/// it came before, and what the client sent it from, which it is given back when the call is answered.
#[derive(Clone, Debug)]
pub struct Pending {
    /// The id of the call, which the server answers by, and runs it once by.
    pub id: String,
    /// The effect.
    pub name: String,
    /// Its arguments.
    pub args: Value,
    /// The input it was typed into, whose newer call overtakes it, or nothing.
    pub field: String,
    /// How many calls of inputs as they are typed came before it, so of two the later is known.
    pub generation: i64,
    /// What the client sent it from, as a form.
    pub from: Option<u32>,
}

/// What the server says of the window: that it is served slowly, that it checks its page, and that its caller was
/// forgotten.
#[derive(Default)]
pub struct Told {
    /// Under `--slow`.
    pub slow: bool,
    /// Under `skelpy dev`, the window checks its page.
    pub audits: bool,
    /// The person the window is for was forgotten.
    pub forgotten: bool,
}

/// The most bytes of what a window had set that it says when it connects again, so the message is one a server takes.
const KEPT_MOST: usize = 1 << 20;

/// What the last patch cost, which a page says under `--slow`.
#[derive(Default)]
pub struct Cost {
    /// Its bytes.
    pub bytes: i64,
    /// The fields it changed, the flows, and the effects that changed them.
    pub fields: String,
    /// The flows it changed.
    pub flows: String,
    /// The effects whose calls changed them.
    pub effects: String,
    /// Under `skelpy dev`, why it came.
    pub cause: String,
}

/// What a message of the server did, for the client to show.
#[derive(Debug, PartialEq)]
pub enum Happened {
    /// The screen is to be drawn again.
    Changed,
    /// A snapshot: a screen whole, whose view and pures are new.
    Snapshot,
    /// The window is to load its page again, keeping what it had set: the bytes to keep.
    Reload(Vec<u8>),
    /// The window is at an address the server said, moved as it says: `push`, `back`, `restore`, or nothing.
    Arrived {
        /// The address.
        path: String,
        /// How the window moved there.
        how: String,
    },
    /// The program was swapped under the window's connection: it says hello again, as when a connection opens.
    Again,
    /// The language the texts of the window are in now.
    Language(String),
    /// Under `skelpy dev`, what is wrong with the program as it is written now, or nothing once it is mended.
    Mistake(String),
    /// The program said where the focus goes: the value whose input takes it.
    Focus(String),
    /// The program scrolled the window of a flow: to its bottom or its top.
    Scroll {
        /// To its bottom, or its top.
        bottom: bool,
    },
    /// The program gave the person a file: its name, and its text.
    Download {
        /// The name of the file.
        name: String,
        /// Its text.
        body: String,
    },
    /// A call was answered: whether it committed, and what the client sent it from.
    Answered {
        /// The call committed.
        ok: bool,
        /// What the client sent it from.
        from: Option<u32>,
    },
    /// A line for the console: its level, and the line.
    Log {
        /// `info`, `warn`, or `error`.
        level: &'static str,
        /// The line.
        line: String,
    },
}

/// A window's session with the server.
pub struct Session {
    /// The window's values: its locals, its fields, its flows, and its texts.
    pub env: Map<String, Value>,
    /// The view of the screen, as the last snapshot sent it.
    pub ui: Value,
    /// The pures the window previews, as the last snapshot sent them.
    pub pures: Value,
    /// What the server says of the window.
    pub told: Told,
    /// The window lost the server.
    pub offline: bool,
    /// What the last patch cost.
    pub cost: Cost,
    /// Why the last call was refused, or nothing.
    pub status: String,
    /// The window came to another place: the next paint puts the focus at its start.
    pub arrived: bool,
    seq: i64,
    has_view: bool,
    open_effects: HashSet<String>,
    pending: Vec<Pending>,
    unanswered: HashMap<String, Vec<Value>>,
    /// What a page loaded before this one had set, until the first screen is here.
    before: Vec<(String, Value)>,
    /// The names the screen keeps for the window, each `local` and `presence`, and those whose value is no longer the
    /// one the screen starts them at, which a new connection gives them again.
    keeps: HashSet<String>,
    changed: Vec<String>,
    /// Of a `presence`, what this window holds, where the name reads true because another window's is.
    own: HashMap<String, Value>,
    drawn: String,
    page_version: String,
    shown_screen: String,
    shown_path: String,
    languages: Vec<String>,
    /// Where the person moved the window of each flow, and where the window of a flow `from end` they did not move is.
    flows: HashMap<String, i64>,
    starts: HashMap<String, i64>,
    /// The moves not answered yet, each its flow's last, by its turn; how many there were; and the flows whose window is
    /// known to be the last of their rows.
    moving: HashMap<String, i64>,
    moves: i64,
    ends: HashSet<String>,
    /// Where the person went while the server was lost, which is asked for once it is back.
    went: Option<Value>,
    typed: i64,
    calls: u64,
    seed: String,
    sent: Vec<Vec<u8>>,
}

fn text_of(value: Option<&Value>) -> &str {
    match value {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

fn texts(items: &[String]) -> Value {
    Value::List(items.iter().map(|item| Value::text(item.as_str())).collect::<Vec<_>>().into())
}

fn names(value: Option<&Value>) -> String {
    let Some(value) = value else { return String::new() };
    value
        .items()
        .iter()
        .filter_map(|item| match item {
            Value::Text(text) if !text.is_empty() => Some(text.to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether the window set a value since the one a patch says, which the server has not answered yet: the patch's is
/// then older, and the window keeps its own. A patch answers the window's settings in the order it sent them, each with
/// what it set, so one with a value the window sent answers it and every one before it.
fn own_newer(unanswered: &mut HashMap<String, Vec<Value>>, key: &str, value: &Value) -> bool {
    let Some(sent) = unanswered.get_mut(key) else { return false };
    if let Some(at) = sent.iter().position(|one| one == value) {
        sent.drain(..=at);
    }
    if !sent.is_empty() {
        return true;
    }
    unanswered.remove(key);
    false
}

impl Session {
    /// A session, with what a page loaded again by a new version kept of what the window had set, and a seed of its
    /// own for the ids of its calls, which no other window's share.
    #[must_use]
    pub fn new(kept: &[u8], seed: &str) -> Session {
        let before = match codec::decode(kept) {
            Ok(Value::Rec(rec)) => rec.iter().map(|(name, value)| (name.to_string(), value.clone())).collect(),
            _ => Vec::new(),
        };
        Session {
            env: Map::default(),
            ui: Value::List(Vec::new().into()),
            pures: Value::None,
            told: Told::default(),
            offline: false,
            cost: Cost::default(),
            status: String::new(),
            arrived: false,
            seq: 0,
            has_view: false,
            open_effects: HashSet::new(),
            pending: Vec::new(),
            unanswered: HashMap::new(),
            before,
            keeps: HashSet::new(),
            changed: Vec::new(),
            own: HashMap::new(),
            drawn: String::new(),
            page_version: String::new(),
            shown_screen: String::new(),
            shown_path: String::new(),
            languages: Vec::new(),
            flows: HashMap::new(),
            starts: HashMap::new(),
            moving: HashMap::new(),
            moves: 0,
            ends: HashSet::new(),
            went: None,
            typed: 0,
            calls: 0,
            seed: seed.to_string(),
            sent: Vec::new(),
        }
    }

    /// The messages for the server since they were last taken, each its bytes.
    pub fn take_sent(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.sent)
    }

    // Whether a message goes: one larger than the server reads would close the connection, and close it again each time
    // it is sent anew.
    fn send(&mut self, message: &Value) -> bool {
        match codec::encode(message) {
            Ok(bytes) if bytes.len() <= MESSAGE_BYTES => {
                self.sent.push(bytes);
                true
            }
            _ => false,
        }
    }

    /// Whether a value is one a window may keep, by its size: the server closes a window that sets a larger one.
    #[must_use]
    pub fn keepable(value: &Value) -> bool {
        codec::size(value).is_ok_and(|size| size <= WINDOW_VALUE_MOST)
    }

    /// Whether any call is on its way.
    #[must_use]
    pub fn calling(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether a call of an effect is on its way, or the server says one is.
    #[must_use]
    pub fn pending(&self, name: &str) -> bool {
        self.pending.iter().any(|item| item.name == name) || self.open_effects.contains(name)
    }

    // What the window itself holds of a name its screen keeps.
    fn held(&self, name: &str) -> Option<&Value> {
        self.own.get(name).or_else(|| self.env.get(name))
    }

    // What the window holds that its screen does not start with, for a new connection or the page loaded next.
    fn kept_value(&self) -> Value {
        let mut size = 0;
        let held = self.changed.iter().filter_map(|name| Some((name.as_str(), self.held(name)?)));
        let kept = self.before.iter().map(|(name, value)| (name.as_str(), value)).chain(held).filter(|(_, value)| {
            size += codec::size(value).unwrap_or(KEPT_MOST);
            size <= KEPT_MOST
        });
        Value::Rec(Rec::sorted(kept.map(|(name, value)| (Arc::from(name), value.clone())).collect()))
    }

    // A name whose value the screen no longer starts with.
    fn note_changed(&mut self, name: &str) {
        if !self.changed.iter().any(|held| held == name) {
            self.changed.push(name.to_string());
        }
    }

    /// The connection opened: the window says where it is, which languages its person prefers, what it set, where it
    /// moved each flow, and the version of what it drew, and sends again the calls still on their way, and then where
    /// the person went meanwhile.
    pub fn opened(&mut self, path: &str, trail: &[String], languages: &[String]) {
        self.offline = false;
        self.languages = languages.to_vec();
        // What the window set on the connection that closed was taken or lost there; the snapshot says which.
        self.unanswered.clear();
        self.moving.clear();
        let scrolls = self.flows.iter().map(|(flow, at)| (Arc::from(flow.as_str()), Value::Int(*at))).collect();
        let hello = record(vec![
            ("k", Value::text("hello")),
            ("seq", Value::Int(self.seq)),
            ("base", Value::Bool(self.has_view)),
            ("path", Value::text(path)),
            ("trail", texts(trail)),
            ("languages", texts(languages)),
            ("kept", self.kept_value()),
            ("scrolls", Value::Rec(Rec::sorted(scrolls))),
            ("drawn", Value::text(self.drawn.as_str())),
            ("page", Value::text(self.page_version.as_str())),
        ]);
        self.send(&hello);
        for call in self.pending.clone() {
            self.dispatch(&call);
        }
        if let Some(went) = self.went.take() {
            self.send(&went);
        }
    }

    /// The connection closed: whether the window is to say so, the first time.
    pub fn closed(&mut self) -> bool {
        !std::mem::replace(&mut self.offline, true)
    }

    /// The window is hidden, or shown again.
    pub fn visible(&mut self, shown: bool) {
        let message = if shown {
            record(vec![("k", Value::text("resume")), ("seq", Value::Int(self.seq))])
        } else {
            record(vec![("k", Value::text("suspend"))])
        };
        self.send(&message);
    }

    /// The person moved through the history to an address the server is asked for.
    pub fn visit(&mut self, path: &str, trail: &[String], back: bool) {
        let message = record(vec![
            ("k", Value::text("visit")),
            ("path", Value::text(path)),
            ("trail", texts(trail)),
            ("back", Value::Bool(back)),
        ]);
        self.send(&message);
    }

    /// What the window found on its page under `skelpy dev`, for the server's log.
    pub fn audit(&mut self, lines: &[String]) {
        self.send(&record(vec![("k", Value::text("audit")), ("lines", texts(lines))]));
    }

    /// A message of the server, and what it did.
    pub fn receive(&mut self, bytes: &[u8]) -> Vec<Happened> {
        let mut happened = Vec::new();
        let Ok(msg) = codec::decode(bytes) else {
            happened
                .push(Happened::Log { level: "error", line: "skelpy: a message of the server did not read".into() });
            return happened;
        };
        let kind = text_of(msg.field("k")).to_string();
        match kind.as_str() {
            "reload" => {
                if let Ok(bytes) = codec::encode(&self.kept_value()) {
                    happened.push(Happened::Reload(bytes));
                }
            }
            "again" => happened.push(Happened::Again),
            "mistake" => happened.push(Happened::Mistake(text_of(msg.field("said")).to_string())),
            "snap" | "patch" => self.view(&kind, &msg, &mut happened),
            "tell" => self.tell(&msg, &mut happened),
            "ok" | "fail" => {
                let ok = kind == "ok";
                let id = text_of(msg.field("id"));
                if let Some(at) = self.pending.iter().position(|item| item.id == id) {
                    let done = self.pending.remove(at);
                    happened.push(Happened::Answered { ok, from: done.from });
                    // Why it was refused is kept for the window, under the effect's name, for `refusal name` to show.
                    let refusal = if ok {
                        Value::None
                    } else {
                        Value::Some(Arc::new(Value::text(text_of(msg.field("failure")))))
                    };
                    self.env.insert(format!("refusal:{}", done.name), refusal);
                } else if id.is_empty() {
                    self.pending.clear();
                }
                self.status = if ok { String::new() } else { text_of(msg.field("failure")).to_string() };
                happened.push(Happened::Changed);
            }
            _ => {}
        }
        happened
    }

    fn view(&mut self, kind: &str, msg: &Value, happened: &mut Vec<Happened>) {
        if kind == "snap" {
            let drawn = text_of(msg.field("drawn"));
            if !drawn.is_empty() {
                self.drawn = drawn.to_string();
            }
            let page = text_of(msg.field("page"));
            if !page.is_empty() {
                self.page_version = page.to_string();
            }
            let screen = text_of(msg.field("screen")).to_string();
            let path = text_of(msg.field("path")).to_string();
            let place = if path.is_empty() { screen.clone() } else { path.clone() };
            // The first screen is where the page loaded, and the browser puts the focus there itself.
            if !self.shown_path.is_empty() && place != self.shown_path {
                self.arrived = true;
                // At another place the window's values start again, and a form sent from the place before is gone.
                self.changed.clear();
                self.env = Map::default();
                for call in &mut self.pending {
                    call.from = None;
                }
            }
            self.shown_screen = screen;
            self.shown_path = place;
            if !path.is_empty() {
                happened.push(Happened::Arrived { path, how: text_of(msg.field("nav")).to_string() });
            }
        }
        let screen = text_of(msg.field("screen"));
        if kind == "patch" && !self.shown_screen.is_empty() && !screen.is_empty() && screen != self.shown_screen {
            // The server is the truth about which screen a window is on: a patch for another one, as after the server
            // started again, asks for a snapshot of that one.
            self.shown_screen.clear();
            let hello = record(vec![
                ("k", Value::text("hello")),
                ("seq", Value::Int(0)),
                ("base", Value::Bool(false)),
                ("languages", texts(&self.languages)),
            ]);
            self.send(&hello);
            return;
        }
        if let Some(Value::Int(seq)) = msg.field("seq") {
            self.seq = *seq;
        }
        self.told.slow = matches!(msg.field("slow"), Some(Value::Bool(true)));
        self.remember_cost(msg, happened);
        if kind == "snap" {
            if matches!(msg.field("audit"), Some(Value::Bool(_))) {
                self.told.audits = true;
            }
            self.take_values(msg);
            self.ui = msg.field("ui").cloned().unwrap_or_else(|| Value::List(Vec::new().into()));
            self.pures = msg.field("pures").cloned().unwrap_or(Value::None);
            self.has_view = true;
            happened.push(Happened::Snapshot);
        } else if let Some(Value::Rec(changed)) = msg.field("changed") {
            self.take_changes(changed, msg);
        }
        // The texts of the window's language, sent when it opens and when its language changes.
        if let Some(Value::Rec(said)) = msg.field("texts") {
            for (key, value) in said.iter() {
                self.put(key, value);
            }
        }
        if let Some(Value::Text(language)) = msg.field("language") {
            happened.push(Happened::Language(language.to_string()));
        }
        if let Some(Value::List(open)) = msg.field("open") {
            self.open_effects = open
                .iter()
                .filter_map(|item| if let Value::Text(text) = item { Some(text.to_string()) } else { None })
                .collect();
        }
        if let Some(Value::Bool(flag)) = msg.field("forgotten") {
            self.told.forgotten = *flag;
        }
        self.take_scrolls(msg);
        happened.push(Happened::Changed);
    }

    // The values of a snapshot, in place of those the window had.
    fn take_values(&mut self, msg: &Value) {
        // A snapshot is the window's values whole, as at a new place, where it set nothing yet.
        self.unanswered.clear();
        let env = match msg.field("env") {
            Some(Value::Rec(rec)) => rec.iter().map(|(name, value)| (name.to_string(), value.clone())).collect(),
            _ => Map::default(),
        };
        let before = std::mem::replace(&mut self.env, env);
        self.keeps =
            msg.field("keeps").map(|names| names.items().iter().map(Value::show).collect()).unwrap_or_default();
        for (name, _) in std::mem::take(&mut self.before) {
            self.note_changed(&name);
        }
        // The program set some while the window was not told, as when it was hidden.
        for name in self.keeps.clone() {
            if before.get(&name).is_some_and(|was| self.env.get(&name) != Some(was)) {
                self.note_changed(&name);
            }
        }
        self.own.clear();
        self.take_own(msg);
    }

    // The values of a patch, but those the window set since it was made.
    fn take_changes(&mut self, changed: &Rec, msg: &Value) {
        for (key, value) in changed.iter() {
            // Of a presence, what the window set is answered by what the window holds, and not by what it reads.
            let own = msg.field("own").and_then(|own| own.field(key));
            if own_newer(&mut self.unanswered, key, own.unwrap_or(value)) {
                continue;
            }
            self.own.remove(&**key);
            if self.keeps.contains(&**key) {
                self.note_changed(key);
            }
            // The rows of a flow the window draws no more.
            if value == &Value::None && key.contains('=') {
                self.env.remove(&**key);
                self.flows.remove(&**key);
            } else {
                self.put(key, value);
            }
            if !self.moving.contains_key(&**key) {
                self.ends.remove(&**key);
            }
        }
        self.take_own(msg);
    }

    // Of the presences whose name reads true because another window's is, what this window holds.
    fn take_own(&mut self, msg: &Value) {
        if let Some(Value::Rec(own)) = msg.field("own") {
            for (name, value) in own.iter() {
                if !self.unanswered.contains_key(&**name) {
                    self.own.insert(name.to_string(), value.clone());
                }
            }
        }
    }

    // Where the window of each flow is, as the server says it; but where the person moved one since, it is where they
    // moved it until the server answers that move.
    fn take_scrolls(&mut self, msg: &Value) {
        let read = |name: &str| -> HashMap<String, i64> {
            let Some(Value::Rec(rows)) = msg.field(name) else { return HashMap::new() };
            let at = |value: &Value| if let Value::Int(at) = value { Some(*at) } else { None };
            rows.iter().filter_map(|(flow, held)| Some((flow.to_string(), at(held)?))).collect()
        };
        if let Some(Value::Int(turn)) = msg.field("turn")
            && let Some((flow, _)) = self.moving.iter().find(|(_, held)| **held == *turn)
        {
            let flow = flow.clone();
            self.moving.remove(&flow);
            // Put before where it was asked to be, it is at the end of its rows.
            let (asked, scrolls, starts) = (self.offset(&flow), read("scrolls"), read("starts"));
            if scrolls.get(&flow).or(starts.get(&flow)).is_some_and(|at| *at < asked) {
                self.ends.insert(flow);
            } else {
                self.ends.remove(&flow);
            }
        }
        let mut scrolls = read("scrolls");
        for flow in self.moving.keys() {
            if let Some(at) = self.flows.get(flow) {
                scrolls.insert(flow.clone(), *at);
            }
        }
        self.flows = scrolls;
        self.starts = read("starts");
    }

    fn put(&mut self, key: &str, value: &Value) {
        let next = if is_delta(value) { apply_delta(self.env.get(key), value) } else { value.clone() };
        self.env.insert(key.to_string(), next);
    }

    fn remember_cost(&mut self, msg: &Value, happened: &mut Vec<Happened>) {
        self.cost.bytes = match msg.field("bytes") {
            Some(Value::Int(n)) => *n,
            _ => 0,
        };
        self.cost.fields = names(msg.field("fields"));
        self.cost.flows = names(msg.field("flows"));
        self.cost.effects = names(msg.field("effects"));
        self.cost.cause = self.cause_text(msg.field("cause"));
        // Under `skelpy dev` a patch says why it came, which the console keeps, one line each.
        if !self.cost.cause.is_empty() {
            happened.push(Happened::Log { level: "info", line: format!("skelpy: {}", self.cost.cause) });
        }
    }

    // `buy, called by another person: stock 6 -> 5; flows mine`.
    fn cause_text(&self, cause: Option<&Value>) -> String {
        let Some(cause @ Value::Rec(_)) = cause else { return String::new() };
        let changes: Vec<String> = cause
            .field("changes")
            .map(|changes| {
                changes
                    .items()
                    .iter()
                    .map(|change| {
                        let shown = |name: &str| change.field(name).unwrap_or(&Value::None).show();
                        format!("{} {} -> {}", text_of(change.field("name")), shown("before"), shown("after"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let changes = if changes.is_empty() { String::new() } else { format!(": {}", changes.join(", ")) };
        let flows = if self.cost.flows.is_empty() { String::new() } else { format!("; flows {}", self.cost.flows) };
        format!("{}, called by {}{changes}{flows}", text_of(cause.field("effect")), text_of(cause.field("by")))
    }

    fn tell(&mut self, msg: &Value, happened: &mut Vec<Happened>) {
        let arg = text_of(msg.field("arg")).to_string();
        match text_of(msg.field("op")) {
            "focus" => {
                // The program said where the focus goes, so a place the window came to does not move it.
                self.arrived = false;
                happened.push(Happened::Focus(arg));
            }
            "scroll" => happened.push(Happened::Scroll { bottom: arg == "bottom" }),
            "download" => {
                // The name is `arg` and the text of the file is the one argument.
                let body = match msg.field("args").and_then(|args| args.items().iter().next()) {
                    Some(Value::Text(text)) => text.to_string(),
                    _ => String::new(),
                };
                let name = if arg.is_empty() { "download".to_string() } else { arg };
                happened.push(Happened::Download { name, body });
            }
            _ => {}
        }
    }

    /// Where the window of a flow is.
    #[must_use]
    pub fn offset(&self, flow: &str) -> i64 {
        self.flows.get(flow).or_else(|| self.starts.get(flow)).copied().unwrap_or(0)
    }

    /// Whether the window of a flow is known to show the last of its rows, so it moves no further down.
    #[must_use]
    pub fn ended(&self, flow: &str) -> bool {
        self.ends.contains(flow)
    }

    /// The window of a flow moved by the person: the server is told, and sends the rows there.
    pub fn move_window(&mut self, flow: &str, next: i64) {
        let offset = next.max(0);
        if offset == self.offset(flow) {
            return;
        }
        self.flows.insert(flow.to_string(), offset);
        self.moves += 1;
        self.moving.insert(flow.to_string(), self.moves);
        let message = record(vec![
            ("k", Value::text("scroll")),
            ("at", Value::text(self.shown_path.as_str())),
            ("flow", Value::text(flow)),
            ("offset", Value::Int(offset)),
            ("turn", Value::Int(self.moves)),
        ]);
        self.send(&message);
    }

    /// A value the window sets, shown at once, and the window's until the server answers it: what the server says of
    /// the value before then is older, and is not taken. A value it holds already is not said again.
    pub fn assign(&mut self, name: &str, value: Value) {
        if self.held(name) == Some(&value) {
            return;
        }
        self.own.remove(name);
        self.env.insert(name.to_string(), value.clone());
        self.unanswered.entry(name.to_string()).or_default().push(value.clone());
        self.note_changed(name);
        let message = record(vec![
            ("k", Value::text("assign")),
            ("at", Value::text(self.shown_path.as_str())),
            ("name", Value::text(name)),
            ("value", value),
        ]);
        self.send(&message);
    }

    /// A call of an effect with its arguments: `live` names the input it is typed into, whose newer call overtakes it,
    /// and `from` what the client sent it from. False for one whose arguments are more than the server reads, which is
    /// refused here as the server would refuse it.
    pub fn call(&mut self, name: &str, args: Value, live: Option<&str>, from: Option<u32>) -> bool {
        if name.is_empty() {
            return false;
        }
        // A new call of the effect clears why the last one was refused.
        self.env.insert(format!("refusal:{name}"), Value::None);
        let field = live.unwrap_or("").to_string();
        if !field.is_empty()
            && let Some(older) = self.pending.iter().position(|item| item.field == field)
        {
            self.pending.remove(older);
        }
        let generation = if field.is_empty() {
            0
        } else {
            self.typed += 1;
            self.typed
        };
        // An id used once: the window's seed, which no other window's share, and how many calls it made.
        self.calls += 1;
        let id = format!("{}-{}", self.seed, self.calls);
        let item = Pending { id, name: name.to_string(), args, field, generation, from };
        let sent = self.dispatch(&item);
        if sent {
            self.pending.push(item);
        } else {
            self.env.insert(format!("refusal:{name}"), Value::Some(Arc::new(Value::text("unavailable"))));
            self.status = "unavailable".into();
        }
        sent
    }

    /// `go` to a screen, with its arguments and where it opens.
    pub fn go(&mut self, name: &str, args: Value, place: Option<Value>) {
        let mut fields = vec![("k", Value::text("go")), ("name", Value::text(name)), ("args", args)];
        if let Some(place) = place {
            fields.push(("in", place));
        }
        self.move_to(record(fields));
    }

    /// `back`.
    pub fn back(&mut self) {
        self.move_to(record(vec![("k", Value::text("back"))]));
    }

    // A move asked of the server, or once it is back when it is lost: the last one the person asked for.
    fn move_to(&mut self, message: Value) {
        if self.offline {
            self.went = Some(message);
        } else {
            self.send(&message);
        }
    }

    fn dispatch(&mut self, item: &Pending) -> bool {
        let message = record(vec![
            ("k", Value::text("call")),
            ("id", Value::text(item.id.as_str())),
            ("name", Value::text(item.name.as_str())),
            ("args", item.args.clone()),
            ("field", Value::text(item.field.as_str())),
            ("gen", Value::Int(item.generation)),
        ]);
        self.send(&message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_answers_the_values_the_window_set_in_order() {
        let mut unanswered: HashMap<String, Vec<Value>> = HashMap::new();
        unanswered.insert("q".into(), vec![Value::text("a"), Value::text("ab"), Value::text("abc")]);
        // A value the window set since is newer than the patch's.
        assert!(own_newer(&mut unanswered, "q", &Value::text("a")));
        assert_eq!(unanswered["q"], vec![Value::text("ab"), Value::text("abc")]);
        assert!(own_newer(&mut unanswered, "q", &Value::text("other")));
        // The last one answered, the patch's value is taken.
        assert!(!own_newer(&mut unanswered, "q", &Value::text("abc")));
        assert!(!unanswered.contains_key("q"));
        assert!(!own_newer(&mut unanswered, "r", &Value::Int(1)));
    }

    #[test]
    fn a_call_typed_overtakes_the_one_before_it_and_each_has_an_id_of_its_own() {
        let mut session = Session::new(&[], "s");
        session.call("save", Value::List(Vec::new().into()), Some("input-1"), None);
        session.call("save", Value::List(Vec::new().into()), Some("input-1"), None);
        session.call("add", Value::List(Vec::new().into()), None, Some(7));
        assert_eq!(session.pending.len(), 2);
        assert_eq!(session.pending[0].generation, 2);
        let ids: HashSet<&str> = session.pending.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(session.take_sent().len(), 3);
        assert!(session.pending("save") && session.pending("add") && !session.pending("other"));
        let ok = codec::encode(&record(vec![("k", Value::text("ok")), ("id", Value::text("s-3"))])).unwrap();
        assert_eq!(session.receive(&ok), vec![Happened::Answered { ok: true, from: Some(7) }, Happened::Changed]);
        assert!(!session.pending("add"));
        assert_eq!(session.env.get("refusal:add"), Some(&Value::None));
    }

    // A flow kept from a snapshot takes each patch's delta: a row put first and the last gone, by the row's place, as a
    // flow sorted down is sent it.
    #[test]
    fn a_flow_takes_the_deltas_of_its_patches() {
        use skelpy_core::value::delta::row_delta;
        let row = |n: i64| Value::Rec(Rec::sorted(vec![("id".into(), Value::Int(n)), ("n".into(), Value::Int(n))]));
        let before = Value::List((1..=50).rev().map(row).collect());
        let after = Value::List((2..=51).rev().map(row).collect());
        let mut session = Session::new(&[], "s");
        let snap = record(vec![
            ("k", Value::text("snap")),
            ("screen", Value::text("home")),
            ("env", record(vec![("down", before.clone())])),
            ("ui", Value::List(Vec::new().into())),
        ]);
        session.receive(&codec::encode(&snap).unwrap());
        assert_eq!(session.env.get("down"), Some(&before));
        let delta = row_delta(Some(&before), &after);
        assert_eq!(delta.field("at").map(|at| at.items().to_vec()), Some(vec![Value::Int(0)]));
        let patch = record(vec![("k", Value::text("patch")), ("changed", record(vec![("down", delta)]))]);
        session.receive(&codec::encode(&patch).unwrap());
        assert_eq!(session.env.get("down"), Some(&after));
    }

    fn receive(session: &mut Session, fields: Vec<(&str, Value)>) {
        session.receive(&codec::encode(&record(fields)).unwrap());
    }

    #[test]
    fn a_flow_the_person_moves_stays_where_they_moved_it_until_that_move_is_answered() {
        let mut session = Session::new(&[], "s");
        let at = |n: i64| record(vec![("all", Value::Int(n))]);
        session.move_window("all", 10);
        session.move_window("all", 20);
        // The answer to the move before is older than the last.
        receive(&mut session, vec![("k", Value::text("patch")), ("turn", Value::Int(1)), ("scrolls", at(10))]);
        assert_eq!((session.offset("all"), session.ended("all")), (20, false));
        // Put before where it was asked to be, it shows the last of its rows.
        receive(&mut session, vec![("k", Value::text("patch")), ("turn", Value::Int(2)), ("scrolls", at(15))]);
        assert_eq!((session.offset("all"), session.ended("all")), (15, true));
    }

    #[test]
    fn a_call_larger_than_the_server_reads_is_refused_in_the_window_and_never_sent() {
        let mut session = Session::new(&[], "s");
        let args = Value::List(vec![Value::text("x".repeat(MESSAGE_BYTES))].into());
        assert!(!session.call("save", args, None, None));
        assert!(session.take_sent().is_empty() && !session.calling());
        assert_eq!(session.env.get("refusal:save"), Some(&Value::Some(Arc::new(Value::text("unavailable")))));
    }
}
