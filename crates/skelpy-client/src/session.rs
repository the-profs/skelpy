//! A window's session with the server (docs/spec/protocols.md): what the server sent of its screen, what the window set
//! and the server has not answered yet, the calls on their way with their ids, and where the window of each flow is.
//! It reads each message of the server and says what happened, and writes the messages of the window, which the client
//! sends on its connection; what a client draws is its own.

use crate::calls::{Calls, Pending};
use skelpy_core::bounds::{HEARD_AT_ONCE, MESSAGE_BYTES, WINDOW_VALUE_MOST};
use skelpy_core::log::event::record;
use skelpy_core::map::Map;
use skelpy_core::sentences::{NO_PAGE, sentence};
use skelpy_core::value::delta::{apply_delta, is_delta};
use skelpy_core::value::{Rec, Value, codec};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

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

/// What a window draws its screens with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Draws {
    /// The view and the pures a server sends it with each screen.
    #[default]
    Nodes,
    /// The modules of its screens, which it has: it says so each time it arrives, and is sent neither.
    Modules,
}

/// How the window stands with the server.
#[derive(Default)]
struct Link {
    /// The connection is open, and the window said where it is.
    connected: bool,
    /// The window is hidden, which it says when it connects.
    hidden: bool,
    /// What the window held was not what a patch says changed: it asked for its screen whole, and takes no patch until
    /// that comes.
    asked: bool,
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
    /// The window heard the answer of a call: it says so with the next thing it says, or by `say_heard` once a moment
    /// passed with nothing said.
    Heard,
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
    /// The version of each record the screen makes that is not at its first, as the last snapshot said: a record the
    /// window makes is made at it, as the server makes one.
    pub versions: HashMap<String, i64>,
    /// What the window draws its screens with: the view above, until it is told the window has their modules.
    pub draws: Draws,
    /// What the server says of the window.
    pub told: Told,
    /// The window lost the server.
    pub offline: bool,
    /// What the last patch cost.
    pub cost: Cost,
    /// What the window says itself, over its page.
    pub says: Says,
    /// The language of the page, by its tag: that of its texts, or the program's.
    pub language: String,
    /// The window came to another place: the next paint puts the focus at its start.
    pub arrived: bool,
    seq: i64,
    has_view: bool,
    link: Link,
    /// The calls of effects it made.
    pub calls: Calls,
    /// The names the window set, each with the turn it last did, until the server says that what it says is newer: what
    /// it says of one before then is older. How many times the window set any, how many of those it said, and the names it
    /// set since whose value the server is not told.
    unanswered: HashMap<String, i64>,
    sets: i64,
    said_sets: i64,
    untold: BTreeSet<String>,
    /// What a page loaded before this one had set, until the first screen is here.
    before: Vec<(String, Value)>,
    /// The names the screen keeps for the window, each `local` and `presence`; of those, the ones the server reads, which
    /// it is told as they change; and those whose value is no longer the one the screen starts them at, which a new
    /// connection gives them again.
    keeps: HashSet<String>,
    tells: HashSet<String>,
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
    went: Option<Vec<(&'static str, Value)>>,
    typed: i64,
    made: u64,
    seed: String,
    /// The ids of the calls whose answers it heard and has not said so: it sends none of them again, so the server lets
    /// go of each once it is told. And the last of those it said, which it says again when it connects: a server that
    /// stopped reads the calls since its last checkpoint from their events, their ids with them.
    heard: Vec<String>,
    said_heard: VecDeque<String>,
    sent: Vec<Vec<u8>>,
}

fn text_of(value: Option<&Value>) -> &str {
    match value {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

// The version of each record a snapshot says is not at its first.
fn versions_of(snap: &Value) -> HashMap<String, i64> {
    let Some(Value::Rec(said)) = snap.field("versions") else { return HashMap::new() };
    let version = |value: &Value| if let Value::Int(version) = value { Some(*version) } else { None };
    said.iter().filter_map(|(name, value)| Some((name.to_string(), version(value)?))).collect()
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

// Whether a view says why a call of an effect was refused, `refusal book`, somewhere in what it draws; and
// whether what it reads there is the `err` the effect gives, and no text.
fn reads_refusal(ui: &Value, effect: &str) -> Option<bool> {
    match ui {
        Value::Rec(node) if text_of(node.get("k")) == "refusal" && text_of(node.get("name")) == effect => {
            Some(matches!(node.get("err"), Some(Value::Bool(true))))
        }
        Value::Rec(node) => node.iter().find_map(|(_, held)| reads_refusal(held, effect)),
        Value::List(nodes) => nodes.iter().find_map(|held| reads_refusal(held, effect)),
        _ => None,
    }
}

/// What the window says itself, over its page: why the last call was refused, when the page does not say it, or that a
/// page the person asked for cannot be opened; and nothing more once they do something else.
#[derive(Debug, Default)]
pub struct Says {
    text: String,
    changed: bool,
}

impl Says {
    fn say(&mut self, text: &str) {
        self.changed |= !(self.text.is_empty() && text.is_empty());
        self.text = text.to_string();
    }

    /// What it says from now on, once each time it changes: nothing is said by an empty text.
    pub fn take(&mut self) -> Option<String> {
        std::mem::take(&mut self.changed).then(|| self.text.clone())
    }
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
            versions: HashMap::new(),
            draws: Draws::Nodes,
            told: Told::default(),
            offline: false,
            cost: Cost::default(),
            says: Says::default(),
            language: String::new(),
            arrived: false,
            seq: 0,
            has_view: false,
            link: Link::default(),
            calls: Calls::default(),
            unanswered: HashMap::new(),
            sets: 0,
            said_sets: 0,
            untold: BTreeSet::new(),
            before,
            keeps: HashSet::new(),
            tells: HashSet::new(),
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
            made: 0,
            seed: seed.to_string(),
            heard: Vec::new(),
            said_heard: VecDeque::new(),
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
        codec::size_within(value, WINDOW_VALUE_MOST).is_some()
    }

    /// Whether any call is on its way.
    #[must_use]
    pub fn calling(&self) -> bool {
        !self.calls.pending.is_empty()
    }

    // What the window itself holds of a name its screen keeps.
    fn held(&self, name: &str) -> Option<&Value> {
        self.own.get(name).or_else(|| self.env.get(name))
    }

    // What the window holds that its screen does not start with, for a new connection or the page loaded next: what
    // the page before this one had set, but of a name the window set since, what it holds.
    fn kept_value(&self) -> Value {
        let mut size = 0;
        let held: Vec<(&str, &Value)> =
            self.changed.iter().filter_map(|name| Some((name.as_str(), self.held(name)?))).collect();
        let before = self.before.iter().map(|(name, value)| (name.as_str(), value));
        let before = before.filter(|(name, _)| !held.iter().any(|(set, _)| set == name));
        let kept = before.chain(held.iter().copied()).filter(|(_, value)| {
            size += codec::size_within(value, KEPT_MOST).unwrap_or(KEPT_MOST);
            size <= KEPT_MOST
        });
        Value::Rec(Rec::sorted(kept.map(|(name, value)| (Arc::from(name), value.clone())).collect()))
    }

    // What the window holds, said for the server to start from: what it says of those values next is newer than them.
    fn give_kept(&mut self) -> Value {
        let kept = self.kept_value();
        self.unanswered.retain(|name, _| kept.field(name).is_none());
        self.untold.retain(|name| kept.field(name).is_none());
        if self.unanswered.is_empty() {
            self.said_sets = self.sets;
        }
        kept
    }

    // A name whose value the screen no longer starts with.
    fn note_changed(&mut self, name: &str) {
        if !self.changed.iter().any(|held| held == name) {
            self.changed.push(name.to_string());
        }
    }

    // The window asks for its screen whole, where the server has it: what it holds is not what a patch says changed.
    fn ask_whole(&mut self) {
        self.link.asked = true;
        let kept = self.give_kept();
        let hello = self.hello(vec![
            ("seq", Value::Int(0)),
            ("base", Value::Bool(false)),
            ("hidden", Value::Bool(self.link.hidden)),
            ("languages", texts(&self.languages)),
            ("kept", kept),
        ]);
        self.send(&hello);
    }

    // A hello that says these things, and that the window has the modules of its screens, when it has. It leaves out
    // what a server reads the same of a hello that says nothing of it: a number that is zero, a flag that is not
    // set, and a text, a list, or a record that holds nothing. Where the window is it says whatever it is, since a
    // hello that names no place asks for none.
    fn hello(&self, mut said: Vec<(&'static str, Value)>) -> Value {
        said.retain(|(name, value)| {
            *name == "path"
                || !match value {
                    Value::Int(number) => *number == 0,
                    Value::Bool(set) => !set,
                    Value::Text(text) => text.is_empty(),
                    Value::List(items) => items.is_empty(),
                    Value::Rec(fields) => fields.is_empty(),
                    _ => false,
                }
        });
        said.push(("k", Value::text("hello")));
        if self.draws == Draws::Modules {
            said.push(("modules", Value::Bool(true)));
        }
        record(said)
    }

    /// The connection opened: the window says where it is, whether it is hidden, which languages its person prefers,
    /// what it set, where it moved each flow, and the version of what it drew, and sends again the moves and the calls
    /// that were not answered, and then where the person went meanwhile.
    pub fn opened(&mut self, path: &str, trail: &[String], languages: &[String]) {
        self.offline = false;
        self.link.connected = true;
        self.languages = languages.to_vec();
        // What it said it heard is said again, to a server that may be another since.
        self.heard.splice(0..0, self.said_heard.drain(..));
        let kept = self.give_kept();
        let scrolls = self.flows.iter().map(|(flow, at)| (Arc::from(flow.as_str()), Value::Int(*at))).collect();
        let hello = self.hello(vec![
            ("seq", Value::Int(self.seq)),
            ("base", Value::Bool(self.has_view && !self.link.asked)),
            ("hidden", Value::Bool(self.link.hidden)),
            ("path", Value::text(path)),
            ("trail", texts(trail)),
            ("languages", texts(languages)),
            ("kept", kept),
            ("scrolls", Value::Rec(Rec::sorted(scrolls))),
            ("drawn", Value::text(self.drawn.as_str())),
            ("page", Value::text(self.page_version.as_str())),
        ]);
        self.send(&hello);
        // The rows of a move the server did not answer are not here, whether or not it was told of it.
        let mut moving: Vec<(i64, String)> = self.moving.iter().map(|(flow, turn)| (*turn, flow.clone())).collect();
        moving.sort_unstable();
        for (turn, flow) in moving {
            self.say_move(&flow, turn);
        }
        for call in self.calls.pending.clone() {
            self.dispatch(&call);
        }
        if let Some(went) = self.went.take() {
            self.say(went);
        }
        // What it heard as the connection was lost, when nothing above said it.
        self.say_heard();
    }

    /// The connection closed: whether the window is to say so, the first time.
    pub fn closed(&mut self) -> bool {
        self.link.connected = false;
        !std::mem::replace(&mut self.offline, true)
    }

    /// The window is hidden, or shown again: said now, or, while there is no connection, once there is one.
    pub fn visible(&mut self, shown: bool) {
        self.link.hidden = !shown;
        if !self.link.connected {
            return;
        }
        // A page that is hidden may never say another thing: it says what it heard now.
        self.say_heard();
        let message = if shown {
            record(vec![("k", Value::text("resume")), ("seq", Value::Int(self.seq))])
        } else {
            record(vec![("k", Value::text("suspend"))])
        };
        self.send(&message);
    }

    /// The person moved through the history to an address the server is asked for.
    pub fn visit(&mut self, path: &str, trail: &[String], back: bool) {
        self.say(vec![
            ("k", Value::text("visit")),
            ("path", Value::text(path)),
            ("trail", texts(trail)),
            ("back", Value::Bool(back)),
        ]);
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
                // Answered, a call is never sent again, also one a newer call of its input overtook here meanwhile.
                if !id.is_empty() {
                    self.heard.push(id.to_string());
                    happened.push(Happened::Heard);
                }
                if let Some(at) = self.calls.pending.iter().position(|item| item.id == id) {
                    let done = self.calls.pending.remove(at);
                    happened.push(Happened::Answered { ok, from: done.from });
                    if !ok {
                        // What the effect gives as its `err`, what the program says as it refuses, or what is read of
                        // the word a call fails with.
                        match msg.field("err").or_else(|| msg.field("reject")) {
                            Some(why) => self.refused(&done, why.clone()),
                            None => self.failed(&done, text_of(msg.field("failure"))),
                        }
                    }
                }
                happened.push(Happened::Changed);
            }
            "stays" => {
                self.says.say(sentence(NO_PAGE, &self.language));
                happened.push(Happened::Changed);
            }
            _ => {}
        }
        happened
    }

    // Why a call was refused is kept for `refusal name` to show, when the page on the screen reads it there: the `err` the
    // effect gives, or a text. What the page does not say the window does, and an `err` that is no text only a page has
    // words for.
    fn refused(&mut self, call: &Pending, why: Value) {
        match (reads_refusal(&self.ui, &call.name), &why) {
            (Some(err), _) if err != matches!(why, Value::Text(_)) => self.calls.refused(&call.name, &call.args, why),
            (_, Value::Text(why)) => self.says.say(why),
            _ => self.says.say(sentence("unavailable", &self.language)),
        }
    }

    // A call that failed, by the word it failed with, for which the window has a sentence in the language of the page.
    fn failed(&mut self, call: &Pending, failure: &str) {
        self.refused(call, Value::text(sentence(failure, &self.language)));
    }

    fn view(&mut self, kind: &str, msg: &Value, happened: &mut Vec<Happened>) {
        if kind == "patch" && self.link.asked {
            return;
        }
        if kind == "snap" {
            self.link.asked = false;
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
                self.says.say("");
                // At another place the window's values start again, and a form sent from the place before is gone.
                self.changed.clear();
                self.unanswered.clear();
                self.untold.clear();
                self.moving.clear();
                self.env = Map::default();
                for call in &mut self.calls.pending {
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
            // The server is the truth about which screen a window is on: a patch for another one asks for that one whole.
            self.ask_whole();
            return;
        }
        if let Some(Value::Int(seq)) = msg.field("seq") {
            self.seq = *seq;
        }
        if let Some(Value::Int(set)) = msg.field("set") {
            self.unanswered.retain(|_, turn| *turn > *set);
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
            self.versions = versions_of(msg);
            self.has_view = true;
            happened.push(Happened::Snapshot);
        } else if !self.take_changes(msg) {
            let line = "skelpy: a patch was not of what the window holds, and it asks for its screen whole".to_string();
            happened.push(Happened::Log { level: "warn", line });
            self.ask_whole();
            return;
        }
        // The texts of the window's language, sent when it opens and when its language changes.
        if let Some(Value::Rec(said)) = msg.field("texts") {
            for (key, value) in said.iter() {
                self.env.insert(key.to_string(), value.clone());
            }
        }
        if let Some(Value::Text(language)) = msg.field("language")
            && **language != self.language
        {
            self.language = language.to_string();
            happened.push(Happened::Language(self.language.clone()));
        }
        // A frame that says nothing of what is open has none open, and one that says nothing of the person being
        // forgotten is of a person who is not.
        let open = msg.field("open").map(Value::items).into_iter().flatten();
        self.calls.open =
            open.filter_map(|item| if let Value::Text(text) = item { Some(text.to_string()) } else { None }).collect();
        self.told.forgotten = matches!(msg.field("forgotten"), Some(Value::Bool(true)));
        self.take_scrolls(msg);
        happened.push(Happened::Changed);
    }

    // The values of a snapshot, in place of those the window had.
    fn take_values(&mut self, msg: &Value) {
        let mut env: Map<String, Value> = match msg.field("env") {
            Some(Value::Rec(rec)) => rec.iter().map(|(name, value)| (name.to_string(), value.clone())).collect(),
            _ => Map::default(),
        };
        let read = |field: &str| -> HashSet<String> {
            msg.field(field).map(|names| names.items().iter().map(Value::show).collect()).unwrap_or_default()
        };
        self.keeps = read("keeps");
        self.tells = read("tells");
        // But for those the window set since it was made, and those it says nothing of, which are as the window holds them.
        let unsaid = self.keeps.iter().filter(|name| !env.contains_key(*name));
        let own: Vec<(String, Value)> = self
            .unanswered
            .keys()
            .chain(unsaid)
            .filter_map(|name| Some((name.clone(), self.held(name)?.clone())))
            .collect();
        env.extend(own);
        let before = std::mem::replace(&mut self.env, env);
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

    // The values of a patch, but those the window set since it was made: false when what it says changed is not of what
    // the window holds.
    fn take_changes(&mut self, msg: &Value) -> bool {
        // A patch that says nothing of what changed changed nothing, and may still say what is drawn no more.
        let none = Rec::empty();
        let changed = match msg.field("changed") {
            Some(Value::Rec(changed)) => changed,
            _ => &none,
        };
        // Of these draws the patch says every row there is, so any other the window holds is drawn no more.
        for draw in msg.field("whole").map(Value::items).into_iter().flatten().map(|draw| text_of(Some(draw))) {
            let kept = |name: &str| {
                name.strip_prefix(draw).is_none_or(|rest| !rest.starts_with('=')) || changed.get(name).is_some()
            };
            self.env.retain(|name, _| kept(name));
            self.flows.retain(|name, _| kept(name));
            self.starts.retain(|name, _| kept(name));
        }
        for (key, value) in changed.iter() {
            if self.unanswered.contains_key(&**key) {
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
                self.starts.remove(&**key);
            } else if is_delta(value) {
                let Some(next) = self.env.get(&**key).and_then(|held| apply_delta(held, value)) else { return false };
                self.env.insert(key.to_string(), next);
            } else {
                self.env.insert(key.to_string(), value.clone());
            }
            if !self.moving.contains_key(&**key) {
                self.ends.remove(&**key);
            }
        }
        self.take_own(msg);
        true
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
        // A patch says where the last rows start of the flows the server sent rows of since the window connected: any
        // other starts where it did.
        if text_of(msg.field("k")) == "snap" {
            self.starts.clear();
        }
        self.starts.extend(read("starts"));
        self.starts.retain(|flow, _| !scrolls.contains_key(flow));
        self.flows = scrolls;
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
        if self.link.connected {
            self.say_move(flow, self.moves);
        }
    }

    fn say_move(&mut self, flow: &str, turn: i64) {
        let message = record(vec![
            ("k", Value::text("scroll")),
            ("at", Value::text(self.shown_path.as_str())),
            ("flow", Value::text(flow)),
            ("offset", Value::Int(self.offset(flow))),
            ("turn", Value::Int(turn)),
        ]);
        self.send(&message);
    }

    /// A value the window sets, shown at once, and the window's until the server answers what it said since: what the
    /// server says of the value before then is older, and is not taken. The server is told one that it reads, and not
    /// again of one the window holds already.
    pub fn assign(&mut self, name: &str, value: Value) {
        if self.held(name) == Some(&value) {
            return;
        }
        self.own.remove(name);
        self.env.insert(name.to_string(), value.clone());
        self.sets += 1;
        self.unanswered.insert(name.to_string(), self.sets);
        self.note_changed(name);
        // One of a screen that is not here yet is said too, as the window does not know if the server reads it.
        if self.tells.contains(name) || !self.keeps.contains(name) {
            let at = self.shown_path.clone();
            self.say(vec![
                ("k", Value::text("assign")),
                ("at", Value::text(at.as_str())),
                ("name", Value::text(name)),
                ("value", value),
            ]);
        } else {
            self.untold.insert(name.to_string());
        }
    }

    // A message the program answers, with how many values the window set before it, when it did since it last said, and
    // which of them the server is not told: what the program set of them before is older, and what it sets then newer.
    // And with the answers the window heard since it last said so, while there is a connection to say it over: the
    // server lets go of the ids of those calls.
    fn say(&mut self, mut fields: Vec<(&str, Value)>) -> bool {
        if self.sets > self.said_sets {
            fields.push(("set", Value::Int(self.sets)));
        }
        if !self.untold.is_empty() {
            let names = self.untold.iter().map(|name| Value::text(name.as_str())).collect();
            fields.push(("untold", Value::List(names)));
        }
        let heard = if self.link.connected { self.heard.len().min(HEARD_AT_ONCE) } else { 0 };
        if heard > 0 {
            let ids = self.heard[..heard].iter().map(|id| Value::text(id.as_str())).collect();
            fields.push(("heard", Value::List(ids)));
        }
        let sent = self.send(&record(fields));
        if sent {
            self.said_sets = self.sets;
            self.untold.clear();
            self.said_heard.extend(self.heard.drain(..heard));
            let over = self.said_heard.len().saturating_sub(HEARD_AT_ONCE);
            self.said_heard.drain(..over);
        }
        sent
    }

    /// The answers the window heard, said by themselves: when a moment passed since it heard one and it said nothing
    /// that carried them, and before it may say nothing more.
    pub fn say_heard(&mut self) {
        while self.link.connected && !self.heard.is_empty() {
            if !self.say(vec![("k", Value::text("heard"))]) {
                break;
            }
        }
    }

    /// A call of an effect with its arguments: `live` names the input it is typed into, whose newer call overtakes it,
    /// and `from` what the client sent it from. False for one whose arguments are more than the server reads, which is
    /// refused here as the server would refuse it.
    pub fn call(&mut self, name: &str, args: Value, live: Option<&str>, from: Option<u32>) -> bool {
        if name.is_empty() {
            return false;
        }
        self.calls.made(name, &args);
        self.says.say("");
        let field = live.unwrap_or("").to_string();
        if !field.is_empty()
            && let Some(older) = self.calls.pending.iter().position(|item| item.field == field)
        {
            self.calls.pending.remove(older);
        }
        let generation = if field.is_empty() {
            0
        } else {
            self.typed += 1;
            self.typed
        };
        // An id used once: the window's seed, which no other window's share, and how many calls it made.
        self.made += 1;
        let id = format!("{}-{}", self.seed, self.made);
        let item = Pending { id, name: name.to_string(), args, field, generation, from };
        let sent = self.dispatch(&item);
        if sent {
            self.calls.pending.push(item);
        } else {
            self.failed(&item, "unavailable");
        }
        sent
    }

    /// `go` to a screen, with its arguments and where it opens.
    pub fn go(&mut self, name: &str, args: Value, place: Option<Value>) {
        let mut fields = vec![("k", Value::text("go")), ("name", Value::text(name)), ("args", args)];
        if let Some(place) = place {
            fields.push(("in", place));
        }
        self.move_to(fields);
    }

    /// `back`.
    pub fn back(&mut self) {
        self.move_to(vec![("k", Value::text("back"))]);
    }

    // A move asked of the server, or once it is back when it is lost: the last one the person asked for.
    fn move_to(&mut self, message: Vec<(&'static str, Value)>) {
        self.says.say("");
        if self.offline {
            self.went = Some(message);
        } else {
            self.say(message);
        }
    }

    fn dispatch(&mut self, item: &Pending) -> bool {
        self.say(vec![
            ("k", Value::text("call")),
            ("id", Value::text(item.id.as_str())),
            ("name", Value::text(item.name.as_str())),
            ("args", item.args.clone()),
            ("field", Value::text(item.field.as_str())),
            ("gen", Value::Int(item.generation)),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Each key pressed in a form sent the server the text so far, which it did nothing with.
    #[test]
    fn a_value_the_server_does_not_read_is_not_told_and_stays_the_windows_until_the_program_sets_it() {
        let mut session = Session::new(&[], "s");
        let list = |names: &[&str]| Value::List(names.iter().map(|name| Value::text(*name)).collect());
        let env = |note: &str| record(vec![("note", Value::text(note)), ("q", Value::text(""))]);
        let screen = |env: Value| {
            let names = [("keeps", list(&["note", "q"])), ("tells", list(&["q"])), ("env", env)];
            [("k", Value::text("snap"))].into_iter().chain(names).collect::<Vec<_>>()
        };
        let sent = |session: &mut Session| -> Vec<Value> {
            session.take_sent().iter().map(|bytes| codec::decode(bytes).unwrap()).collect()
        };
        let note = |session: &Session| session.env.get("note").cloned();
        receive(&mut session, screen(env("")));
        for text in ["h", "hi"] {
            session.assign("note", Value::text(text));
        }
        assert!(sent(&mut session).is_empty());
        // The screen whole again, where the window is: of what it is not told, the server says nothing.
        receive(&mut session, screen(record(vec![("q", Value::text(""))])));
        assert_eq!(note(&session), Some(Value::text("hi")));
        // What the program sets in answer to a call is newer than what was set before the call, and not than what was
        // set after it, which the next message says.
        session.call("post", Value::List(vec![Value::text("hi")].into()), None, None);
        let said = &sent(&mut session)[0];
        assert_eq!([said.field("set"), said.field("untold")], [Some(&Value::Int(2)), Some(&list(&["note"]))]);
        let answer = |set: i64| {
            let changed = record(vec![("note", Value::text(""))]);
            vec![("k", Value::text("patch")), ("set", Value::Int(set)), ("changed", changed)]
        };
        session.assign("note", Value::text("hi!"));
        receive(&mut session, answer(2));
        assert_eq!(note(&session), Some(Value::text("hi!")));
        session.assign("q", Value::text("a"));
        session.assign("q", Value::text("a"));
        let said = sent(&mut session);
        assert_eq!((said.len(), said[0].field("set")), (1, Some(&Value::Int(4))));
        receive(&mut session, answer(4));
        assert_eq!(note(&session), Some(Value::text("")));
        // A window that connects again gives the server what it holds, to start from.
        session.assign("note", Value::text("ciao"));
        session.closed();
        session.opened("/", &[], &[]);
        let kept = sent(&mut session)[0].field("kept").cloned();
        assert_eq!(kept.and_then(|kept| kept.field("note").cloned()), Some(Value::text("ciao")));
    }

    // A window that set a value the page before it had set said both to a new connection, under the one name.
    #[test]
    fn what_a_window_set_takes_the_place_of_what_the_page_before_it_had_set() {
        let before = record(vec![("note", Value::text("before")), ("q", Value::text("old"))]);
        let mut session = Session::new(&codec::encode(&before).unwrap(), "s");
        session.assign("note", Value::text("since"));
        session.opened("/", &[], &[]);
        let said: Vec<Value> = session.take_sent().iter().map(|bytes| codec::decode(bytes).unwrap()).collect();
        let hello = said.iter().find(|said| said.field("k") == Some(&Value::text("hello"))).unwrap();
        let Some(Value::Rec(kept)) = hello.field("kept") else { panic!("a hello says what the window holds") };
        let kept: Vec<(String, Value)> = kept.iter().map(|(name, value)| (name.to_string(), value.clone())).collect();
        assert_eq!(kept, [("note".to_string(), Value::text("since")), ("q".to_string(), Value::text("old"))]);
    }

    // The values the window set twice were told apart by what they were, and one answer to all of them was taken for the
    // answer to the first.
    #[test]
    fn what_a_window_set_is_its_own_until_the_server_says_it_took_it() {
        let mut session = Session::new(&[], "s");
        let patch = |set: Option<i64>, on: bool| {
            let mut fields = vec![("k", Value::text("patch")), ("changed", record(vec![("on", Value::Bool(on))]))];
            fields.extend(set.map(|set| ("set", Value::Int(set))));
            fields
        };
        for on in [true, false, true, false] {
            session.assign("on", Value::Bool(on));
        }
        // Made before the server took any of them, or the last of them.
        for (set, on) in [(None, true), (Some(3), true)] {
            receive(&mut session, patch(set, on));
            assert_eq!(session.env.get("on"), Some(&Value::Bool(false)));
        }
        // One answer to them all, and then what another window changed.
        receive(&mut session, patch(Some(4), false));
        receive(&mut session, patch(None, true));
        assert_eq!(session.env.get("on"), Some(&Value::Bool(true)));
        // A screen sent whole, made before the server took the last.
        session.assign("on", Value::Bool(false));
        let env = |on: bool| record(vec![("on", Value::Bool(on))]);
        receive(&mut session, vec![("k", Value::text("snap")), ("env", env(true))]);
        assert_eq!(session.env.get("on"), Some(&Value::Bool(false)));
        receive(&mut session, vec![("k", Value::text("snap")), ("set", Value::Int(5)), ("env", env(true))]);
        assert_eq!(session.env.get("on"), Some(&Value::Bool(true)));
    }

    #[test]
    fn a_call_typed_overtakes_the_one_before_it_and_each_has_an_id_of_its_own() {
        let mut session = Session::new(&[], "s");
        session.call("save", Value::List(Vec::new().into()), Some("input-1"), None);
        session.call("save", Value::List(Vec::new().into()), Some("input-1"), None);
        session.call("add", Value::List(Vec::new().into()), None, Some(7));
        assert_eq!(session.calls.pending.len(), 2);
        assert_eq!(session.calls.pending[0].generation, 2);
        let ids: HashSet<&str> = session.calls.pending.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(session.take_sent().len(), 3);
        assert!(
            session.calls.pending("save", &[])
                && session.calls.pending("add", &[])
                && !session.calls.pending("other", &[])
        );
        let ok = codec::encode(&record(vec![("k", Value::text("ok")), ("id", Value::text("s-3"))])).unwrap();
        assert_eq!(
            session.receive(&ok),
            vec![Happened::Heard, Happened::Answered { ok: true, from: Some(7) }, Happened::Changed]
        );
        assert!(!session.calls.pending("add", &[]));
        assert_eq!(session.calls.refusal("add", &[]), Value::None);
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

    // No window said which answers it had heard, so a server kept the id of every call for thirty days.
    #[test]
    fn a_window_says_which_answers_it_heard_with_the_next_thing_it_says_or_by_themselves() {
        let none = || Value::List(Vec::new().into());
        let sent = |session: &mut Session| -> Vec<Value> {
            session.take_sent().iter().map(|bytes| codec::decode(bytes).unwrap()).collect()
        };
        let heard = |frame: &Value| -> Vec<String> {
            frame
                .field("heard")
                .map(|ids| ids.items().iter().map(|id| text_of(Some(id)).to_string()).collect())
                .unwrap_or_default()
        };
        let answer = |session: &mut Session, kind: &str, id: &str| {
            receive(session, vec![("k", Value::text(kind)), ("id", Value::text(id))]);
        };
        let mut session = Session::new(&[], "s");
        session.opened("/", &[], &[]);
        session.call("add", none(), None, None);
        session.call("add", none(), None, None);
        assert!(sent(&mut session).iter().all(|frame| heard(frame).is_empty()));
        answer(&mut session, "ok", "s-1");
        answer(&mut session, "fail", "s-2");
        // The next thing it says carries them, once.
        session.call("add", none(), None, None);
        session.call("add", none(), None, None);
        let frames = sent(&mut session);
        assert_eq!((heard(&frames[0]), heard(&frames[1])), (vec!["s-1".to_string(), "s-2".to_string()], Vec::new()));
        // With nothing to say, they are said by themselves, once.
        answer(&mut session, "ok", "s-3");
        answer(&mut session, "ok", "s-4");
        session.say_heard();
        let frames = sent(&mut session);
        assert_eq!(frames.len(), 1);
        assert_eq!((text_of(frames[0].field("k")), heard(&frames[0])), ("heard", vec!["s-3".into(), "s-4".into()]));
        session.say_heard();
        assert!(sent(&mut session).is_empty());
        // As many in a message as a server reads of one, and the others in the next; also the answer of a call the
        // window holds no more, as one a newer call of its input overtook.
        for n in 0..HEARD_AT_ONCE + 5 {
            answer(&mut session, "ok", &format!("x-{n}"));
        }
        session.say_heard();
        let frames = sent(&mut session);
        assert_eq!(frames.iter().map(|frame| heard(frame).len()).collect::<Vec<_>>(), [HEARD_AT_ONCE, 5]);
        // A page that is hidden says what it heard before it says that it is, as it may say nothing more.
        session.call("add", none(), None, None);
        sent(&mut session);
        answer(&mut session, "ok", "s-5");
        session.visible(false);
        let frames = sent(&mut session);
        assert_eq!(frames.iter().map(|frame| text_of(frame.field("k"))).collect::<Vec<_>>(), ["heard", "suspend"]);
        assert_eq!(heard(&frames[0]), ["s-5"]);
    }

    // A server that stopped reads the calls since its last checkpoint from their events, with their ids, whatever their
    // windows had said: it kept those thirty days.
    #[test]
    fn a_window_that_connects_says_again_the_last_answers_it_heard_and_those_it_heard_meanwhile() {
        let none = || Value::List(Vec::new().into());
        let sent = |session: &mut Session| -> Vec<(String, Vec<String>)> {
            let frame = |bytes: &Vec<u8>| {
                let frame = codec::decode(bytes).unwrap();
                let heard = frame.field("heard").map(|ids| ids.items().iter().map(|id| text_of(Some(id)).to_string()));
                (text_of(frame.field("k")).to_string(), heard.map(Iterator::collect).unwrap_or_default())
            };
            session.take_sent().iter().map(frame).collect()
        };
        let answer = |session: &mut Session, id: &str| {
            receive(session, vec![("k", Value::text("ok")), ("id", Value::text(id))]);
        };
        let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        let mut session = Session::new(&[], "s");
        session.opened("/", &[], &[]);
        answer(&mut session, "a");
        session.say_heard();
        assert_eq!(sent(&mut session), [("hello".into(), ids(&[])), ("heard".into(), ids(&["a"]))]);
        // While the server is lost nothing says what it heard, as nothing said then is sent.
        answer(&mut session, "b");
        session.closed();
        session.call("add", none(), None, None);
        session.say_heard();
        assert_eq!(sent(&mut session), [("call".into(), ids(&[]))]);
        // Once it is back, the call it sends again says it, with what it said before.
        session.opened("/", &[], &[]);
        assert_eq!(sent(&mut session), [("hello".into(), ids(&[])), ("call".into(), ids(&["a", "b"]))]);
        // With no call to send again, it is said by itself.
        answer(&mut session, "s-1");
        session.closed();
        session.opened("/", &[], &[]);
        assert_eq!(sent(&mut session), [("hello".into(), ids(&[])), ("heard".into(), ids(&["a", "b", "s-1"]))]);
        // It says again as many as go in one message, the last it heard.
        for n in 0..HEARD_AT_ONCE {
            answer(&mut session, &format!("x-{n}"));
        }
        session.say_heard();
        sent(&mut session);
        session.closed();
        session.opened("/", &[], &[]);
        let frames = sent(&mut session);
        assert_eq!(frames.len(), 2);
        assert_eq!((frames[1].1.len(), frames[1].1[0].as_str()), (HEARD_AT_ONCE, "x-0"));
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

    // A window that draws its screens from their modules says so each time it arrives, when it connects and when it asks
    // for its screen whole, and is sent no nodes then; one that draws the nodes it is sent says nothing of it.
    #[test]
    fn a_window_that_has_the_modules_of_its_screens_says_so_in_each_hello_and_no_other_does() {
        for modules in [true, false] {
            let mut session = Session::new(&[], "s");
            session.draws = if modules { Draws::Modules } else { Draws::Nodes };
            session.opened("/", &[], &[]);
            receive(&mut session, vec![("k", Value::text("snap")), ("screen", Value::text("Shelf"))]);
            // A patch of another screen than the one it shows: it asks for that one whole.
            receive(&mut session, vec![("k", Value::text("patch")), ("screen", Value::text("Jar"))]);
            let said: Vec<Value> = session.take_sent().iter().map(|bytes| codec::decode(bytes).unwrap()).collect();
            let hellos: Vec<&Value> = said.iter().filter(|one| text_of(one.field("k")) == "hello").collect();
            assert_eq!(hellos.len(), 2, "{said:?}");
            for hello in hellos {
                assert_eq!(hello.field("modules"), modules.then_some(&Value::Bool(true)), "{hello:?}");
            }
        }
    }

    #[test]
    fn a_page_reads_the_err_of_an_effect_and_the_window_says_what_the_page_has_no_words_for() {
        let mut session = Session::new(&[], "s");
        // A page that reads the err of `store`, a value, the refusal of `clear`, a text, and none of `build`.
        let reads = |name: &str, err: bool| {
            record(vec![("k", Value::text("refusal")), ("name", Value::text(name)), ("err", Value::Bool(err))])
        };
        let ui = Value::List(vec![reads("store", true), reads("clear", false)].into());
        receive(&mut session, vec![("k", Value::text("snap")), ("ui", ui)]);
        let mut told = |name: &str, why: (&str, Value)| {
            session.call(name, Value::List(Vec::new().into()), None, None);
            let id = session.calls.pending.last().expect("a call").id.clone();
            receive(&mut session, vec![("k", Value::text("fail")), ("id", Value::text(id)), why]);
            let kept = session.calls.refusal(name, &[]);
            (kept, session.says.take().unwrap_or_default())
        };
        let some = |why: Value| Value::Some(Arc::new(why));
        let no_room = sentence("unavailable", "en").to_string();
        let full = Value::Tag("Full".into());
        assert_eq!(told("store", ("err", full.clone())), (some(full.clone()), String::new()));
        // Its page reads no text there.
        assert_eq!(told("store", ("reject", Value::text("no"))), (Value::None, "no".into()));
        assert_eq!(told("store", ("failure", Value::text("unavailable"))), (Value::None, no_room.clone()));
        for why in ["err", "reject"] {
            assert_eq!(told("clear", (why, Value::text("empty"))), (some(Value::text("empty")), String::new()));
            assert_eq!(told("build", (why, Value::text("empty"))), (Value::None, "empty".into()));
        }
        // A page the call left, which has no words for it.
        assert_eq!(told("build", ("err", full)), (Value::None, no_room));
    }

    #[test]
    fn a_call_larger_than_the_server_reads_is_refused_in_the_window_and_never_sent() {
        let mut session = Session::new(&[], "s");
        let args = Value::List(vec![Value::text("x".repeat(MESSAGE_BYTES))].into());
        assert!(!session.call("save", args, None, None));
        assert!(session.take_sent().is_empty() && !session.calling());
        let why = sentence("unavailable", "en");
        assert_eq!(session.calls.refusal("save", &[]), Value::None);
        assert_eq!(session.says.take().as_deref(), Some(why));
    }

    // A hello said each thing a window holds also when it held none of it, 183 bytes from a window just opened.
    #[test]
    fn a_hello_leaves_out_what_the_window_holds_nothing_of_and_says_the_rest() {
        let hello = |session: &mut Session| -> Value {
            let said: Vec<Value> = session.take_sent().iter().map(|bytes| codec::decode(bytes).unwrap()).collect();
            said.into_iter().find(|one| text_of(one.field("k")) == "hello").expect("a hello")
        };
        let mut session = Session::new(&[], "s");
        // Where it is is said whatever it is: a hello that names no place asks for none.
        session.opened("", &[], &[]);
        assert_eq!(hello(&mut session), record(vec![("k", Value::text("hello")), ("path", Value::text(""))]));
        let rows = |at: i64| Value::Rec(Rec::named(vec![("rows", Value::Int(at))]));
        let note = |text: &str| Value::Rec(Rec::named(vec![("note", Value::text(text))]));
        let names = |name: &str| Value::List(vec![Value::text(name)].into());
        receive(
            &mut session,
            vec![
                ("k", Value::text("snap")),
                ("screen", Value::text("Shelf")),
                ("seq", Value::Int(7)),
                ("drawn", Value::text("d1")),
                ("page", Value::text("p1")),
                ("keeps", names("note")),
                ("env", note("")),
                ("scrolls", rows(3)),
            ],
        );
        session.assign("note", Value::text("milk"));
        session.visible(false);
        session.closed();
        session.take_sent();
        session.opened("/jar", &["/".to_string()], &["it".to_string()]);
        let said = vec![
            ("k", Value::text("hello")),
            ("seq", Value::Int(7)),
            ("base", Value::Bool(true)),
            ("hidden", Value::Bool(true)),
            ("path", Value::text("/jar")),
            ("trail", names("/")),
            ("languages", names("it")),
            ("kept", note("milk")),
            ("scrolls", rows(3)),
            ("drawn", Value::text("d1")),
            ("page", Value::text("p1")),
        ];
        assert_eq!(hello(&mut session), record(said));
        // A window that asks for its screen whole says what it set, and nothing of where it is.
        receive(&mut session, vec![("k", Value::text("patch")), ("screen", Value::text("Jar"))]);
        let asked = vec![
            ("k", Value::text("hello")),
            ("hidden", Value::Bool(true)),
            ("languages", names("it")),
            ("kept", note("milk")),
        ];
        assert_eq!(hello(&mut session), record(asked));
    }

    // Every frame of a screen said what was open and whether the person was forgotten, 28 bytes of each that said
    // neither was so.
    #[test]
    fn a_frame_that_says_nothing_of_what_is_open_of_a_person_forgotten_or_of_what_changed_is_of_none() {
        let mut session = Session::new(&[], "s");
        session.opened("/", &[], &[]);
        let shelf = || vec![("k", Value::text("patch")), ("screen", Value::text("Shelf"))];
        let rows = Value::Rec(Rec::named(vec![("rows=a", Value::Int(1)), ("count", Value::Int(1))]));
        receive(&mut session, vec![("k", Value::text("snap")), ("screen", Value::text("Shelf")), ("env", rows)]);
        let open = Value::List(vec![Value::text("restock")].into());
        receive(&mut session, [shelf(), vec![("open", open), ("forgotten", Value::Bool(true))]].concat());
        assert!(session.calls.open.contains("restock") && session.told.forgotten);
        receive(&mut session, shelf());
        assert!(session.calls.open.is_empty() && !session.told.forgotten);
        // A patch that says nothing changed may say which rows are drawn no more.
        assert!(session.env.contains_key("rows=a"));
        receive(&mut session, [shelf(), vec![("whole", Value::List(vec![Value::text("rows")].into()))]].concat());
        assert!(!session.env.contains_key("rows=a") && session.env.contains_key("count"));
    }

    // What a screen is drawn with is its own: the one after it is sent whole, and says each version it makes a record at.
    #[test]
    fn a_window_makes_records_at_the_versions_its_own_screen_says() {
        let mut session = Session::new(&[], "s");
        session.opened("/", &[], &[]);
        let snap = |screen: &str, more: Vec<(&'static str, Value)>| {
            [vec![("k", Value::text("snap")), ("screen", Value::text(screen))], more].concat()
        };
        let said = Value::Rec(Rec::named(vec![("Crate", Value::Int(3))]));
        receive(&mut session, snap("Shelf", vec![("versions", said)]));
        assert_eq!(session.versions, HashMap::from([("Crate".to_string(), 3)]));
        receive(&mut session, snap("Home", vec![]));
        assert_eq!(session.versions, HashMap::new());
    }
}
