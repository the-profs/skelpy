//! The window: its session with the server (skelpy-client), the code of its screen's expressions, and the page it drew.
//! What the session says happened becomes what the page is to do (`crate::ops`), as the first build's client did
//! (its `src/client/socket.ts`).

use crate::ops::{self, Ops};
use crate::page::Page;
use crate::paint::Spare;
use skelpy_client::holes::{Binding, Holes, Known, Read, Reads, Scope};
use skelpy_client::session::{Happened, Session};
use skelpy_client::watch::Watch;
use skelpy_core::bounds::READ_STEPS;
use skelpy_core::map::{Map, Set};
use skelpy_core::value::Value;
use std::rc::Rc;
use std::sync::Arc;

/// The window.
pub struct Window {
    pub(crate) session: Session,
    pub(crate) holes: Holes,
    /// A paint took more than a frame, which the note says from then on.
    pub(crate) frame: bool,
    pub(crate) page: Page,
    /// The own values of the instances drawn, by their places.
    pub(crate) owns: Map<Arc<str>, Value>,
    /// The names the nodes being drawn are drawn inside, and the same shared, once a node took them.
    pub(crate) bound: Vec<Binding>,
    pub(crate) shared: Option<Rc<[Binding]>>,
    pub(crate) ops: Ops,
    pub(crate) said: Vec<String>,
    /// The steps left to the paint, or to the gesture, whose expressions are being evaluated.
    pub(crate) left: u64,
    /// Where a text is written before it is compared with what the page holds.
    pub(crate) scratch: String,
    pub(crate) spare: Spare,
    /// What the part being drawn reads of the window, and the part: an element, a row of a `for`, or the screen, 0,
    /// which is what is drawn outside every element.
    pub(crate) reads: Reads,
    pub(crate) part: u32,
    /// How many of the mistakes said while that part is drawn were said by the parts in it, which are theirs.
    pub(crate) inner: usize,
    /// What each part read when it was last drawn, by which a paint knows the parts to draw again.
    pub(crate) watch: Watch,
    /// The screen the window last drew: another is drawn whole.
    pub(crate) screen: Value,
    /// The parts this paint is still to draw again: those that read what changed, the controls a person changed since
    /// the template last said what they hold, and those that said a mistake; with, of a row, the part its `for` is
    /// drawn in, which goes through its rows.
    pub(crate) stirred: Set<u32>,
    /// The parts a row among them is drawn in: a `for` drawn in one of these looks for each of its rows among the
    /// others, and draws again those that are to be.
    pub(crate) rowed: Set<u32>,
    /// The parts that said a mistake when they were last drawn, which say it at every paint.
    pub(crate) mistaken: Set<u32>,
    /// Each `<select>` an option of which was drawn since it was last told what it holds.
    pub(crate) choices: Vec<u32>,
    /// Where what a part read, the parts that read what changed, and the elements to draw again, each with how deep
    /// it is, are gathered: kept from one paint to the next.
    pub(crate) read: Vec<Read>,
    pub(crate) turned: Vec<u32>,
    pub(crate) again: Vec<(u32, u32)>,
    /// How many parts the paints drew, all told, and how many rows they went through to find those to draw.
    pub(crate) drew: u64,
    pub(crate) walked: u64,
    /// The paint takes no part as it was drawn before.
    pub(crate) whole: bool,
    /// The nodes that went, which the page lets go of at the end of the paint.
    pub(crate) gone: Vec<u32>,
    /// What the page was last told of the window beside what it draws: whether it looks at what it shows, and the
    /// note, which is of a link that is slow. It is told again when one is no more so.
    pub(crate) beside: (bool, String),
}

impl Window {
    /// A window, with what a page loaded again by a new version kept of what it had set, and a seed of its own for the
    /// ids of its calls.
    #[must_use]
    pub fn new(kept: &[u8], seed: &str) -> Window {
        Window {
            session: Session::new(kept, seed),
            holes: Holes::default(),
            frame: false,
            page: Page::default(),
            owns: Map::default(),
            bound: Vec::new(),
            shared: None,
            ops: Ops::default(),
            said: Vec::new(),
            left: READ_STEPS,
            scratch: String::new(),
            spare: Spare::default(),
            reads: Reads::default(),
            part: 0,
            inner: 0,
            watch: Watch::default(),
            screen: Value::None,
            stirred: Set::default(),
            rowed: Set::default(),
            mistaken: Set::default(),
            choices: Vec::new(),
            read: Vec::new(),
            turned: Vec::new(),
            again: Vec::new(),
            drew: 0,
            walked: 0,
            whole: false,
            gone: Vec::new(),
            beside: (false, String::new()),
        }
    }

    /// What the page is to do, taken.
    pub fn take_ops(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.take_ops_into(&mut out);
        out
    }

    /// What the page is to do, put in `out` in place of what it held, whose memory the window writes in next.
    pub fn take_ops_into(&mut self, out: &mut Vec<u8>) {
        self.flush_sent();
        if let Some(says) = self.session.says.take() {
            self.ops.texts(ops::SAYS, &[&says]);
        }
        for line in std::mem::take(&mut self.said) {
            self.ops.texts(ops::LOG, &["error", &format!("skelpy: {line}")]);
        }
        out.clear();
        std::mem::swap(out, &mut self.ops.0);
    }

    // The messages of the session, for the page to send, in order among what the page does.
    pub(crate) fn flush_sent(&mut self) {
        for message in self.session.take_sent() {
            self.ops.bytes(ops::SEND, &message);
        }
    }

    /// The socket opened: where the window is, its trail, and the languages of the browser.
    pub fn opened(&mut self, path: &str, trail: &[String], languages: &[String]) {
        self.session.opened(path, trail, languages);
    }

    /// The socket closed: the window shows what it was last sent, and says so to a view that reads `offline`.
    pub fn closed(&mut self) {
        if self.session.closed() {
            self.ops.bare(ops::PAINT);
        }
    }

    /// The page is hidden, or shown again.
    pub fn visible(&mut self, shown: bool) {
        self.session.visible(shown);
    }

    /// A moment passed since the window heard an answer: it says so now, if nothing it said since did.
    pub fn say_heard(&mut self) {
        self.session.say_heard();
    }

    /// The browser moved through its history.
    pub fn visit(&mut self, path: &str, trail: &[String], back: bool) {
        self.session.visit(path, trail, back);
    }

    /// What the page found under `skelpy dev`.
    pub fn audit(&mut self, lines: &[String]) {
        self.session.audit(lines);
    }

    /// Where the window of a flow is.
    #[must_use]
    pub fn offset(&self, flow: &str) -> i64 {
        self.session.offset(flow)
    }

    /// Whether the window of a flow is known to show the last of its rows.
    #[must_use]
    pub fn ended(&self, flow: &str) -> bool {
        self.session.ended(flow)
    }

    /// The window of a flow moved by the person.
    pub fn move_window(&mut self, flow: &str, next: i64) {
        self.session.move_window(flow, next);
    }

    /// A message of the server.
    pub fn receive(&mut self, bytes: &[u8]) {
        for happened in self.session.receive(bytes) {
            match happened {
                Happened::Changed => self.ops.bare(ops::PAINT),
                Happened::Snapshot => self.holes = Holes::new(&self.session.pures, &self.session.versions),
                Happened::Reload(kept) => self.ops.bytes(ops::RELOAD, &kept),
                Happened::Arrived { path, how } => self.ops.texts(ops::ARRIVED, &[&path, &how]),
                Happened::Again => self.ops.bare(ops::AGAIN),
                Happened::Language(language) => self.ops.texts(ops::LANGUAGE, &[&language]),
                Happened::Mistake(said) => self.ops.texts(ops::MISTAKE, &[&said]),
                Happened::Focus(name) => {
                    if let Some(id) = self.page.modelled(&name) {
                        self.ops.node(ops::FOCUS, id, &[]);
                    }
                }
                Happened::Scroll { bottom } => {
                    if let Some(id) = self.page.scrolled() {
                        self.ops.flag(ops::SCROLL, id, bottom);
                    }
                }
                Happened::Download { name, body } => self.ops.texts(ops::DOWNLOAD, &[&name, &body]),
                Happened::Answered { ok, from } => {
                    if let Some(form) = from {
                        if ok {
                            self.reset_form(form);
                        }
                        self.page.form_out(form, false);
                    }
                }
                Happened::Heard => self.ops.bare(ops::HEARD),
                Happened::Log { level, line } => self.ops.texts(ops::LOG, &[level, &line]),
            }
        }
    }

    /// An expression's value, with the names bound where it is drawn and what only the window knows.
    pub(crate) fn value(&mut self, expr: &Value) -> Value {
        let session = &self.session;
        let mut known = Known {
            calls: &session.calls,
            caller_forgotten: session.told.forgotten,
            caller: session.env.get("caller"),
            offline: session.offline,
            versions: &session.versions,
            left: &mut self.left,
            reads: &self.reads,
        };
        let scope = Scope { env: &session.env, bound: &self.bound, owns: &self.owns, reads: &self.reads };
        self.holes.value(expr, &scope, &mut known, &mut self.said)
    }

    /// A condition's value, and what it binds when it holds.
    pub(crate) fn bound_value(&mut self, expr: &Value) -> (Value, Vec<(String, Value)>) {
        let session = &self.session;
        let mut known = Known {
            calls: &session.calls,
            caller_forgotten: session.told.forgotten,
            caller: session.env.get("caller"),
            offline: session.offline,
            versions: &session.versions,
            left: &mut self.left,
            reads: &self.reads,
        };
        let scope = Scope { env: &session.env, bound: &self.bound, owns: &self.owns, reads: &self.reads };
        self.holes.bound(expr, &scope, &mut known, &mut self.said)
    }

    /// An expression evaluated inside the names an element was drawn inside, as its actions read it.
    pub(crate) fn value_in(&mut self, expr: Option<&Value>, captured: &[Binding]) -> Value {
        let Some(expr) = expr else { return Value::text("") };
        let outer = std::mem::replace(&mut self.bound, captured.to_vec());
        let shared = self.shared.take();
        self.left = READ_STEPS;
        let value = self.value(expr);
        self.bound = outer;
        self.shared = shared;
        value
    }

    /// The arguments of an action, each evaluated where its element was drawn.
    pub(crate) fn args_in(&mut self, action: &Value, captured: &[Binding]) -> Value {
        let given: Vec<Value> =
            action.field("args").map(|args| args.items().iter().cloned().collect()).unwrap_or_default();
        Value::List(given.iter().map(|arg| self.value_in(Some(arg), captured)).collect::<Vec<_>>().into())
    }

    /// A local the window sets: shown at once, and told to the server, unless it is more than a window keeps.
    pub(crate) fn assign(&mut self, name: &str, value: Value) {
        if self.set(name, value) {
            self.paint();
        }
    }

    /// A local the window sets, which the paint after shows, told to the server: whether it is set, which it is not
    /// when it would hold more than a window keeps.
    pub(crate) fn set(&mut self, name: &str, value: Value) -> bool {
        if !Session::keepable(&value) {
            self.warn(&format!("{name} is not set: it would hold more than a window keeps"));
            return false;
        }
        self.session.assign(name, value);
        true
    }
}
