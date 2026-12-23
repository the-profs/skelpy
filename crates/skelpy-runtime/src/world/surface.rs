//! What a window is sent (docs/spec/protocols.md, "Frames"): a snapshot of its screen, its nodes and the values they
//! read, when it opens or moves, and after each change a patch of what changed for it, each value as it may see it.
//! Of the program's state a window receives what its screen reads, a collection only through its flows, and a person's
//! value sealed unless it is theirs; of its flows the rows it may see, and then what changed of them.

use super::compile::Compiled;
use super::flow::{self, Env, Scope};
use super::forget::is_forgotten;
use super::session::Presence as WindowMode;
use super::tenant::{Place, by_field, kept, view_of};
use super::{Thrown, World};
use skelpy_core::check::draws::flow_of;
use skelpy_core::check::effects::reachable_pures;
use skelpy_core::check::relation::reads_guests;
use skelpy_core::check::walk::free_names;
use skelpy_core::eval::machine::Machine;
use skelpy_core::log::entries::entry_patch;
use skelpy_core::log::event::record;
use skelpy_core::map::{Map, Set};
use skelpy_core::syntax::ast::{self, TextPart};
use skelpy_core::url::{encode_component, encode_segment};
use skelpy_core::value::delta::{changes_nothing, entry_delta, row_delta};
use skelpy_core::value::list::List;
use skelpy_core::value::personal::{for_viewer, holds_personal};
use skelpy_core::value::{Rec, Value, codec};
use skelpy_core::wire::{expr_value, ui_value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The entries of a map or a set a window is told changed, under `skelpy dev`, which says why each patch came.
const CAUSES: usize = 8;

/// Names and their values in the order they were first set, as what changed is kept.
pub(crate) type Changes = Vec<(Arc<str>, Value)>;

/// A name set, or set anew in the place it has.
pub(crate) fn put(into: &mut Changes, name: &str, value: Value) {
    match into.iter_mut().find(|(held, _)| **held == *name) {
        Some(slot) => slot.1 = value,
        None => into.push((name.into(), value)),
    }
}

/// Of a list of changes, those of another put over it: each new name after the names it has.
pub(crate) fn merged(mut base: Changes, over: Changes) -> Changes {
    for (name, value) in over {
        put(&mut base, &name, value);
    }
    base
}

pub(crate) fn rec(fields: Vec<(Arc<str>, Value)>) -> Value {
    Value::Rec(Rec::sorted(fields))
}

fn texts(names: &[Arc<str>]) -> Value {
    Value::List(names.iter().map(|name| Value::text(&**name)).collect())
}

/// A patch worked out once for every window of a screen at the same place: what changed, the rows of its flows as the
/// windows hold them after it, none for those they draw no more, where each is, and whether it holds a person's value,
/// which one window alone receives.
struct SharedPatch {
    changed: Value,
    rows: Vec<(Arc<str>, Option<Value>)>,
    drawn: Vec<Drawn>,
    personal: bool,
}

/// What was worked out of a screen's draws: which, by their places, and the rows of each.
#[derive(Default)]
struct Worked {
    draws: Vec<usize>,
    rows: Vec<Drawn>,
}

/// Rows worked out for a window: the name the window holds them by, where they start, and whether they are the last of
/// a flow `from end`, of which a window that did not move them, or moved them past the last, goes on showing the last.
#[derive(Clone)]
struct Drawn {
    name: Arc<str>,
    start: i64,
    last: bool,
}

/// What a window was sent and is to be sent, which goes when the window does.
#[derive(Default)]
struct Held {
    /// What it was last sent of the rows of each flow, by the name it holds them by, and of each map and set of the
    /// program's state its screen reads.
    seen: Map<Arc<str>, Value>,
    /// Where the rows it was last sent start, of each it moved and each of a flow `from end`.
    starts: BTreeMap<Arc<str>, i64>,
    /// The turn of the last change it was sent: its own patch does not send it again.
    sent: Option<u64>,
    /// What it is told of its own, as a layer `back` closed, in the order it came.
    extra: Changes,
    /// The flows and totals its own change reached, a value it keeps or where it scrolled: worked out for its next patch,
    /// and sent as a delta from what it holds; a flow it scrolled with its window worked out.
    again: Vec<Again>,
}

/// The windows at one place that see each other, by their names, in the order they opened, with what each keeps of each
/// presence; and how many keep each one that is a `Bool` true. Worked out once for all of them.
#[derive(Default)]
struct Here {
    names: Set<Arc<str>>,
    kept: Vec<(Arc<str>, Changes)>,
    truths: Map<Arc<str>, usize>,
}

/// The places of a screen, each by its arguments and its organisation, and, for a presence `across` them, by its
/// organisation alone.
#[derive(Default)]
struct Places {
    at: Map<Vec<u8>, Here>,
    across: Map<Vec<u8>, Here>,
}

fn place_key(args: Option<&[Value]>, tenant: Option<&Value>) -> Vec<u8> {
    let args = args.map_or(Value::None, |args| Value::List(args.iter().cloned().collect()));
    codec::encode(&Value::List([args, tenant.cloned().unwrap_or(Value::None)].into_iter().collect()))
        .unwrap_or_default()
}

/// What a window is told of the change it is sent besides the values: the names and flows it changed, the effect,
/// whether the server is slow, its size, and the log's place.
#[derive(Clone)]
struct Shell {
    fields: Value,
    flows: Value,
    effects: Value,
    slow: Value,
    bytes: Value,
    seq: Value,
}

/// What the world keeps of what its windows were sent and what changed since.
#[derive(Default)]
pub(crate) struct Surface {
    /// What the last change changed, by name, in the order the names were first set.
    pub(crate) last_changed: Changes,
    pub(crate) last_fields: Vec<Arc<str>>,
    pub(crate) last_flows: Vec<Arc<str>>,
    pub(crate) last_effect: Arc<str>,
    pub(crate) last_patch_bytes: usize,
    /// Who made the last change, and what each value it wrote was before it, which `skelpy dev` says.
    pub(crate) cause_caller: Option<Value>,
    pub(crate) cause_before: Changes,
    /// Whether the patches of a change are being sent to every window now.
    on: bool,
    /// What each window was sent and is to be sent, by the window.
    held: Map<Arc<str>, Held>,
    /// The screens a window set a presence on, whose windows have not been told yet.
    presences: Vec<Arc<str>>,
    /// Who is on each screen, worked out for the change being sent.
    places: Map<Arc<str>, Arc<Places>>,
    shared: Map<String, SharedPatch>,
    envelopes: Map<String, Value>,
    /// The last change as it was last seen, at its place in the log, and its turn: a turn for each change, which the
    /// windows are sent.
    observed: (i64, Changes, u64),
    /// The deltas of the windows of flows worked out for the change being sent, by the flow, what a window held and
    /// what it is to hold: the windows that held the same and are to hold the same are sent one delta.
    deltas: Vec<(Arc<str>, Value, Value, Value)>,
    /// The rows each flow's view showed, by the flow's place, for the program, by its address, that showed them.
    shown: (usize, Map<usize, flow::Shown>),
    shell: Option<(i64, Shell)>,
    machine: Machine,
    /// The windows of flows worked out for the change being sent, by what each is worked out from: the windows that
    /// hold the same share one.
    windows: Map<flow::WindowKey, (Value, i64, bool)>,
    /// Windows kept past a change, with the rows their plan found: a change to the rows of one organisation, or one
    /// person, leaves the windows of the others as they were.
    lasting: Map<flow::WindowKey, Lasting>,
}

/// The rows of a flow or a total a window's own change reached: the name, and of rows it scrolled, those worked out.
struct Again {
    name: Arc<str>,
    worked: Option<Value>,
}

/// Where `tell scroll bottom` puts the rows of a window: past the last, wherever it is once they are worked out.
pub(crate) const BOTTOM: i64 = i64::MAX;

/// The deltas worked out during a change, at most; past it the oldest go.
const DELTAS: usize = 64;

/// What of a screen's draws and totals a window works out: none named is every one, and rows already worked out are
/// taken as they are.
#[derive(Default)]
struct Wanted {
    draws: Option<Vec<usize>>,
    totals: Option<Vec<Arc<str>>>,
    worked: Vec<(Arc<str>, Value)>,
}

impl Wanted {
    fn draw(&self, at: usize) -> bool {
        self.draws.as_ref().is_none_or(|draws| draws.contains(&at))
    }

    fn total(&self, name: &str) -> bool {
        self.totals.as_ref().is_none_or(|totals| totals.iter().any(|held| **held == *name))
    }
}

// The draw whose rows a name holds: the name as a screen's draws have it, without the arguments that read a row.
fn draw_name(name: &str) -> &str {
    name.split('=').next().unwrap_or(name)
}

// What a list of changes changed of a draw: its rows, or what its arguments read.
fn draw_changed(c: &Compiled, draw: &flow::DrawCode, changed: &Changes) -> bool {
    flow::flow_changed(&c.window.flows[draw.flow], changed)
        || draw.reads.iter().any(|name| changed.iter().any(|(held, _)| **held == **name))
}

// The draws of a screen a change reached, or reached one whose rows their arguments read, and with each those rows.
fn reached(draws: &[flow::DrawCode], holds: &dyn Fn(&flow::DrawCode) -> bool) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for at in 0..draws.len() {
        if flow::reaches(draws, at, holds) {
            out.push(at);
        }
    }
    let inside: Vec<usize> =
        (0..draws.len()).filter(|at| !out.contains(at) && out.iter().any(|one| needs(draws, *one, *at))).collect();
    out.extend(inside);
    out
}

// Whether the arguments of a draw read the rows of another, or of one that does.
fn needs(draws: &[flow::DrawCode], at: usize, other: usize) -> bool {
    draws[at].needs.iter().any(|one| *one == other || needs(draws, *one, other))
}

/// A window kept past a change.
struct Lasting {
    value: Value,
    start: i64,
    personal: bool,
    stamp: skelpy_core::value::list::Stamp,
}

/// The windows kept past a change, at most; past it they are worked out again.
const LASTING: usize = 10_000;

/// A screen, as a window is drawn on it: its name, and the program, which has it unless it has no screen.
#[derive(Clone)]
struct On {
    name: Arc<str>,
    prog: Arc<skelpy_core::check::program::Program>,
}

impl On {
    fn screen(&self) -> Option<&ast::Screen> {
        self.prog.screen(&self.name)
    }
}

impl World {
    /// The patches of one change sent to the windows: what the windows share of them is worked out once.
    pub fn fanout<R>(&mut self, body: impl FnOnce(&mut World) -> R) -> R {
        let outer = self.surf.on;
        self.surf.on = true;
        if !outer {
            self.surf.shared.clear();
            self.surf.envelopes.clear();
            self.surf.windows.clear();
            self.surf.deltas.clear();
            self.surf.places.clear();
            // The shell says what the last change was, which a window's own change may have changed since the commit.
            self.surf.shell = None;
        }
        let out = body(self);
        self.surf.on = outer;
        out
    }

    /// A window hides: it is sent nothing until it wakes, and is no longer there for the others on its screen.
    pub fn suspend(&mut self, name: &str) {
        let Some(state) = self.st.sessions.get_mut(name) else { return };
        state.mode = WindowMode::Suspended;
        let screen = state.screen.clone();
        self.st.present.remove(name);
        self.presence_moved(&[screen]);
    }

    /// A window wakes: it is sent what changed while it slept, nothing when nothing did, or its screen whole when it was
    /// sent nothing yet.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn resume(&mut self, name: &str) -> Result<Option<Value>, Thrown> {
        self.session(name, None);
        let seq = self.st.seq;
        let Some(state) = self.st.sessions.get_mut(name) else { return self.snapshot(name, true).map(Some) };
        let cursor = state.cursor;
        let behind = cursor > 0 && cursor < seq;
        state.mode = if behind { WindowMode::Late } else { WindowMode::CaughtUp };
        self.st.present.insert(name.into());
        let sent = if behind {
            Some(self.reconnect(name, cursor)?)
        } else if (cursor == 0 && seq > 0) || self.surf.held.get(name).is_none_or(|held| held.sent.is_none()) {
            Some(self.snapshot(name, true)?)
        } else if self.has_own(name) {
            Some(self.snapshot(name, false)?)
        } else {
            None
        };
        if let Some(state) = self.st.sessions.get_mut(name) {
            state.mode = WindowMode::CaughtUp;
        }
        Ok(sent)
    }

    /// Whether a window is to be told of its own, what its last patch did not say yet.
    #[must_use]
    pub fn has_own(&self, name: &str) -> bool {
        self.surf.held.get(name).is_some_and(|held| !held.extra.is_empty() || !held.again.is_empty())
    }

    // What the world keeps of a window it sends to.
    fn held(&mut self, session: &str) -> &mut Held {
        if !self.surf.held.contains_key(session) {
            self.surf.held.insert(session.into(), Held::default());
        }
        self.surf.held.get_mut(session).expect("the window")
    }

    /// A window is gone, and what was kept to send it.
    pub(crate) fn let_go_of(&mut self, session: &str) {
        self.surf.held.remove(session);
    }

    /// A window that connects again from a place in the log it was sent: what changed since, or its screen whole when
    /// the place is none, past the log, or before the events held in memory.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn reconnect(&mut self, session: &str, cursor: i64) -> Result<Value, Thrown> {
        self.session(session, None);
        let changed = if cursor <= 0 || cursor > self.st.seq { None } else { self.patches_since(cursor) };
        let Some(changed) = changed else { return self.snapshot(session, true) };
        self.surf.last_patch_bytes = codec::size(&rec(changed.clone())).unwrap_or(usize::MAX);
        self.surf.last_changed = changed;
        self.snapshot(session, false)
    }

    /// What the commits after a place in the log changed, as the one change the windows are sent next: a server sends
    /// the commits of a turn as one patch. False when the events in memory do not reach back to the place.
    pub fn changed_since(&mut self, seq: i64) -> bool {
        let Some(changed) = self.patches_since(seq) else { return false };
        let effect = self.st.log.last().map(|event| event.name.clone()).unwrap_or_default();
        self.surf.last_patch_bytes = codec::size(&rec(changed.clone())).unwrap_or(usize::MAX);
        self.surf.last_changed = changed;
        self.surf.cause_caller = None;
        self.surf.cause_before = Vec::new();
        self.note_session(&effect, None);
        true
    }

    /// A window brought up to date is no longer behind.
    pub fn mark_caught_up(&mut self, name: &str) {
        if let Some(state) = self.st.sessions.get_mut(name)
            && state.mode != WindowMode::Suspended
        {
            state.mode = WindowMode::CaughtUp;
        }
    }

    /// Who is on these screens changed, so what the windows on them show of `presence` is sent again. The values here
    /// only name what changed: each window is sent its own, seen from where it is.
    pub fn presence_moved(&mut self, screens: &[Arc<str>]) {
        let mut changed: Changes = Vec::new();
        for name in screens {
            let Some(screen) = self.c.window.screens.get(name) else { continue };
            for (item, _, _) in &screen.presence {
                put(&mut changed, item, Value::Bool(false));
            }
            put(&mut changed, "presence", record(vec![("count", Value::Int(0))]));
        }
        self.surf.last_changed = changed;
        self.note_session("", None);
    }

    /// Whether a window is awake, and so is sent what changes.
    #[must_use]
    pub fn is_awake(&self, name: &str) -> bool {
        self.st.sessions.get(name).is_none_or(|state| state.mode != WindowMode::Suspended)
    }

    /// The screen a window is on.
    #[must_use]
    pub fn screen_name(&self, name: &str) -> String {
        self.st.sessions.get(name).map_or_else(|| self.screen.to_string(), |state| state.screen.to_string())
    }

    /// Whether the screen a window is on keeps a presence of this name.
    #[must_use]
    pub fn has_presence(&self, session: &str, name: &str) -> bool {
        let Some(state) = self.st.sessions.get(session) else { return false };
        self.prog.screen(&state.screen).is_some_and(|screen| {
            screen
                .presence
                .iter()
                .any(|item| matches!(&item.kind, ast::StmtKind::Presence { name: held, .. } if held == name))
        })
    }

    /// A window scrolls the rows of a flow to a row, by the name it holds them by: its next patch sends them from there,
    /// as a delta from what it holds, and no other rows; it keeps the row they were put at. A name of no rows it draws
    /// does nothing.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn set_scroll(&mut self, session: &str, name: &str, offset: i64) -> Result<(), Thrown> {
        self.session(session, None);
        // The patch that answers it is of no effect, also when it moves nothing, and never of the last one that ran.
        self.note_session("", Some(&Vec::new()));
        let on = self.on_screen(session);
        let c = self.c.clone();
        let Some(screen) = c.window.screens.get(&on.name) else { return Ok(()) };
        let Some(at) = screen.draws.iter().position(|draw| *draw.name == *draw_name(name)) else { return Ok(()) };
        // Rows of an argument it does not draw are none of its rows.
        if name.contains('=') && self.surf.held.get(session).is_none_or(|held| !held.seen.contains_key(name)) {
            return Ok(());
        }
        let name: Arc<str> = name.into();
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.scroll.insert(name.clone(), offset.max(0));
        }
        // Of the window's rows only these move, and none of its totals, which are of every row.
        let presence = self.reads_presence(&on, &c.window.flows[screen.draws[at].flow]);
        let mut env = self.visible_env(session, &on, presence)?;
        let read = (0..screen.draws.len()).filter(|one| *one == at || needs(&screen.draws, at, *one)).collect();
        let wanted = Wanted { draws: Some(read), totals: Some(Vec::new()), worked: Vec::new() };
        let drawn = self.apply_flows(&mut env, &on, session, &wanted)?;
        self.put_at(session, &drawn.rows, true);
        let worked = env.get(&c, &name).cloned();
        self.publish_again(session, vec![Again { name: name.clone(), worked }]);
        self.note_session("", Some(&vec![(name, Value::None)]));
        Ok(())
    }

    // Where the rows worked out for a window start, kept, which it is told. Rows it asks for now, `moving`, stay where
    // they were put, which is the last when it asked for some past them.
    fn put_at(&mut self, session: &str, drawn: &[Drawn], moving: bool) {
        for one in drawn {
            let Some(state) = self.st.sessions.get_mut(session) else { return };
            let asked = state.scroll.get(&one.name).copied();
            if asked.is_some() && (moving || asked == Some(BOTTOM)) {
                if one.last {
                    state.scroll.remove(&one.name);
                } else {
                    state.scroll.insert(one.name.clone(), one.start);
                }
            }
            let start = (asked.is_some() || one.last).then_some(one.start);
            if self.surf.held.get(session).and_then(|held| held.starts.get(&one.name)).copied() != start {
                let starts = &mut self.held(session).starts;
                match start {
                    Some(at) => starts.insert(one.name.clone(), at),
                    None => starts.remove(&one.name),
                };
            }
        }
    }

    // Whether a flow's rows read what a window works out of its presence.
    fn reads_presence(&self, on: &On, flow: &flow::FlowCode) -> bool {
        let Some(screen) = self.c.window.screens.get(&on.name) else { return false };
        flow.names.iter().any(|name| name == "presence" || screen.presence.iter().any(|(held, _, _)| **held == **name))
    }

    // The flows and totals of a window's own change, for its next patch, each once.
    fn publish_again(&mut self, session: &str, reached: Vec<Again>) {
        let held = &mut self.held(session).again;
        for one in reached {
            match held.iter_mut().find(|held| held.name == one.name) {
                Some(slot) => *slot = one,
                None => held.push(one),
            }
        }
    }

    /// Where a window that connects again had moved its rows, by the names it held them by.
    pub fn scrolled_to(&mut self, session: &str, places: &[(Arc<str>, i64)]) {
        let on = self.on_screen(session);
        let c = self.c.clone();
        let Some(screen) = c.window.screens.get(&on.name) else { return };
        let Some(state) = self.st.sessions.get_mut(session) else { return };
        for (name, at) in places {
            if screen.draws.iter().any(|draw| *draw.name == *draw_name(name)) {
                state.scroll.insert(name.clone(), (*at).max(0));
            }
        }
    }

    // The names of the rows a window draws: of each draw of its screen, and, of one made for each value of the arguments
    // that read a row, those it holds.
    pub(crate) fn rows_drawn(&self, session: &str) -> Vec<Arc<str>> {
        let on = self.on_screen(session);
        let Some(screen) = self.c.window.screens.get(&on.name) else { return Vec::new() };
        let mut names: Vec<Arc<str>> =
            screen.draws.iter().filter(|draw| draw.by.is_empty()).map(|draw| draw.name.clone()).collect();
        if let Some(held) = self.surf.held.get(session) {
            names.extend(held.seen.keys().filter(|name| name.contains('=')).cloned());
        }
        names
    }

    // Rows worked out again for a window's next patch.
    pub(crate) fn work_again(&mut self, session: &str, names: Vec<Arc<str>>) {
        self.publish_again(session, names.into_iter().map(|name| Again { name, worked: None }).collect());
    }

    // A window set a presence, which the others on its screen are to see.
    pub(crate) fn told_presence(&mut self, session: &str) {
        let on = self.on_screen(session).name;
        if !self.surf.presences.contains(&on) {
            self.surf.presences.push(on);
        }
    }

    /// The screens a window set a presence on since this was last asked, taken: the windows there are to be told.
    pub fn take_presences(&mut self) -> Vec<Arc<str>> {
        std::mem::take(&mut self.surf.presences)
    }

    // The screen a window is on: its own, or the world's, or the first, or none for a program without screens.
    fn on_screen(&self, session: &str) -> On {
        let name = self.st.sessions.get(session).map_or_else(|| self.screen.clone(), |state| state.screen.clone());
        let prog = self.prog.clone();
        if prog.screen(&name).is_some() {
            return On { name, prog };
        }
        match self.c.screens.first() {
            Some(first) => On { name: first.name.clone(), prog },
            None => On { name: "".into(), prog },
        }
    }

    // The callers the program names, by their identities: the clock, the operator, and each gate.
    fn identities(&self) -> Vec<(Arc<str>, Value)> {
        let mut out: Vec<(Arc<str>, Value)> =
            vec![("clock".into(), self.st.clock_id.clone()), ("operator".into(), self.st.operator_id.clone())];
        out.extend(self.st.gates.iter().cloned());
        out
    }

    /// Who made a change, as a window is told: itself, the clock, the operator, a gate by name, or another person.
    pub(crate) fn caller_name(&self, caller: &Value, session: &str) -> String {
        if self.st.sessions.get(session).is_some_and(|state| state.id == *caller) {
            return "you".into();
        }
        for (name, id) in self.identities() {
            if id == *caller {
                return format!("the {name}");
            }
        }
        "another person".into()
    }

    /// What a window is sent now: its screen whole, `full`, or what changed for it since it was last sent.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn snapshot(&mut self, session: &str, full: bool) -> Result<Value, Thrown> {
        self.session(session, None);
        let on = self.on_screen(session);
        let chosen = self.languages_of(session);
        let said = said_of(&chosen);
        let speaking = !self.prog.texts.is_empty()
            && (full || self.st.sessions.get(session).and_then(|state| state.said.as_deref()) != Some(said.as_str()));
        // A guest's window is sent less than the members', so it never takes their patch.
        let guest = self.prog.tenant.is_some() && self.is_guest(session);
        // What of the last change the window was sent already, its own patch does not send again: only its presence,
        // which the others change without a commit.
        let (last, fresh) = self.unsent(session, &on);
        if !full
            && !speaking
            && self.surf.on
            && !guest
            && fresh
            && !self.has_own(session)
            && self.can_share_patch(&on)
            && let Some(changed) = self.shared_patch(session, &on)?
        {
            self.brought_to_now(session, false);
            self.mark_sent(session);
            return Ok(self.patch_envelope(session, &on, changed));
        }
        let with_presence = full || self.patch_needs_presence(&on);
        let mut env = self.visible_env(session, &on, with_presence)?;
        let wanted = if full { Wanted::default() } else { self.wanted(session, &on, &last) };
        let drawn = self.apply_flows(&mut env, &on, session, &wanted)?;
        self.put_at(session, &drawn.rows, false);
        let shell = self.patch_shell();
        let state = self.st.sessions.get(session).cloned();
        let mut body: Vec<(Arc<str>, Value)> = vec![
            ("k".into(), Value::text(if full { "snap" } else { "patch" })),
            ("screen".into(), Value::text(&*on.name)),
            ("seq".into(), shell.seq),
            ("bytes".into(), shell.bytes),
            ("slow".into(), shell.slow),
            ("mode".into(), Value::text(state.as_ref().map_or("connected", |state| state.mode.name()))),
            ("fields".into(), shell.fields),
            ("flows".into(), shell.flows),
            ("effects".into(), shell.effects),
            ("open".into(), self.open_list(session)),
            ("forgotten".into(), Value::Bool(self.caller_forgotten(session))),
        ];
        self.push_places(session, &mut body);
        if with_presence && let Some(own) = self.own_presence(session, &env) {
            body.push(("own".into(), own));
        }
        if speaking {
            body.push(("texts".into(), self.texts_value(&chosen)));
            if let Some((_, language)) = chosen.first() {
                body.push(("language".into(), Value::text(language.as_str())));
            }
            if let Some(state) = self.st.sessions.get_mut(session) {
                state.said = Some(said);
            }
        }
        if full {
            self.push_whole(session, &on, &env, &drawn, &mut body);
        } else {
            let changed = rec(self.client_changes(session, &on, &env, &last, &drawn));
            if let Some(by) = self.caused_by(session) {
                body.push(("cause".into(), self.cause_of(session, &on, &by, &changed)));
            }
            body.push(("changed".into(), changed));
        }
        self.brought_to_now(session, full);
        self.mark_sent(session);
        Ok(rec(body))
    }

    // Where in the log a window was brought to by what it is sent. A patch says the last change alone, and a window that
    // is hidden was not sent those before it: it stays where it was, and is sent them when it wakes.
    fn brought_to_now(&mut self, session: &str, whole: bool) {
        if (whole || self.is_awake(session))
            && let Some(state) = self.st.sessions.get_mut(session)
        {
            state.cursor = self.st.seq;
        }
    }

    // What a screen sent whole says besides: where the window is, every value it reads, the screen's nodes, and the pures
    // it runs.
    fn push_whole(&mut self, session: &str, on: &On, env: &Env, drawn: &Worked, body: &mut Vec<(Arc<str>, Value)>) {
        let state = self.st.sessions.get(session).cloned();
        let viewer = state.as_ref().map(|state| state.id.clone());
        // Under `skelpy dev` the window checks its page and says what fails.
        if self.dev.audits {
            body.push(("audit".into(), Value::Bool(true)));
        }
        // Where the window is, for the browser to show and keep in its history.
        let (args, tenant) =
            state.as_ref().map_or((Vec::new(), None), |state| (state.args.clone(), state.tenant.clone()));
        body.push(("path".into(), Value::text(self.path_at(&on.name, &args, tenant.as_ref()).as_str())));
        let c = self.c.clone();
        let mut shown: Vec<(Arc<str>, Value)> = Vec::new();
        let mut tables: Vec<(Arc<str>, Value)> = Vec::new();
        for (name, value) in env.each(&c) {
            if let Some(value) = self.shown_value(on, name, value, viewer.as_ref()) {
                if self.is_table(name, &value) {
                    tables.push((name.into(), value.clone()));
                }
                shown.push((name.into(), value));
            }
        }
        body.push(("env".into(), rec(shown)));
        // The names the window sets and gives again when it connects again.
        if let Some(names) = self.prog.windows.get(&on.name).filter(|names| !names.is_empty()) {
            body.push(("keeps".into(), Value::List(names.keys().map(Value::text).collect())));
        }
        body.push((
            "ui".into(),
            on.screen().map_or_else(|| Value::List(Vec::new().into()), |screen| ui_value(&screen.ui)),
        ));
        body.push(("pures".into(), self.pure_payload(on)));
        // It is sent whole: what its own change did is in it.
        let seen: Map<Arc<str>, Value> = drawn
            .rows
            .iter()
            .filter_map(|one| Some((one.name.clone(), env.get(&c, &one.name)?.clone())))
            .chain(tables)
            .collect();
        let gone = self.held(session).seen.keys().filter(|name| !seen.contains_key(*name)).cloned().collect();
        self.let_go_of_rows(session, gone);
        // Where it moved rows of an argument it does not draw is said of nothing.
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.scroll.retain(|name, _| !name.contains('=') || seen.contains_key(name));
        }
        let held = self.held(session);
        held.seen = seen;
        held.again.clear();
        held.extra.clear();
    }

    // The turn of the last change: a new one when it is another change than the one last seen.
    fn turn(&mut self) -> u64 {
        let (seq, seen, turn) = &self.surf.observed;
        if *seq != self.st.seq || *seen != self.surf.last_changed {
            let turn = turn + 1;
            self.surf.observed = (self.st.seq, self.surf.last_changed.clone(), turn);
        }
        self.surf.observed.2
    }

    // The window was sent the last change.
    fn mark_sent(&mut self, session: &str) {
        let turn = self.turn();
        self.held(session).sent = Some(turn);
    }

    // What of the last change a window was not sent yet, and whether that is all of it: all of it, or, when it was sent
    // this change, what its presence is, which the others change without a commit.
    fn unsent(&mut self, session: &str, on: &On) -> (Changes, bool) {
        let turn = self.turn();
        let last = &self.surf.last_changed;
        if self.surf.held.get(session).and_then(|held| held.sent) != Some(turn) {
            return (last.clone(), true);
        }
        let screen = self.c.window.screens.get(&on.name);
        let presence = last
            .iter()
            .filter(|(name, _)| {
                &**name == "presence"
                    || screen.is_some_and(|screen| screen.presence.iter().any(|(held, _, _)| held == name))
            })
            .cloned()
            .collect();
        (presence, false)
    }

    // The draws and totals a window's patch works out: those the change it is sent reached, and those its own did.
    fn wanted(&self, session: &str, on: &On, last: &Changes) -> Wanted {
        let again: &[Again] = self.surf.held.get(session).map_or(&[], |held| held.again.as_slice());
        let c = &self.c;
        let Some(screen) = c.window.screens.get(&on.name) else {
            return Wanted { draws: Some(Vec::new()), totals: Some(Vec::new()), worked: Vec::new() };
        };
        let draws = reached(&screen.draws, &|draw| {
            draw_changed(c, draw, last) || again.iter().any(|one| *draw.name == *draw_name(&one.name))
        });
        // What it scrolled to, worked out then, unless the change it is sent reached its rows since.
        let still = |name: &str| {
            !flow::reaches(
                &screen.draws,
                screen.draws.iter().position(|draw| *draw.name == *draw_name(name)).unwrap_or(0),
                &|draw| draw_changed(c, draw, last),
            )
        };
        let worked = again
            .iter()
            .filter_map(|one| Some((one.name.clone(), one.worked.clone()?)))
            .filter(|(name, _)| still(name))
            .collect();
        let mut totals = Vec::new();
        for (at, _) in &screen.totals {
            let Some(total) = self.prog.totals.values().nth(*at) else { continue };
            let changed = c.window.flow(&total.flow).is_some_and(|flow| flow::flow_changed(flow, last))
                || free_names(&total.expr, &BTreeSet::new())
                    .iter()
                    .any(|name| last.iter().any(|(held, _)| **held == **name));
            if changed || again.iter().any(|one| *one.name == *total.name) {
                totals.push(total.name.as_str().into());
            }
        }
        Wanted { draws: Some(draws), totals: Some(totals), worked }
    }

    /// What a window changed of its own, values it keeps: its next patch says them, with the flows whose arguments or
    /// rows read them and the totals that read them, each worked out then and sent as a delta from what the window
    /// holds. They are the window's, and never what changed for the others, which is the program's state.
    pub(crate) fn publish_session(&mut self, session: &str, own: Changes) {
        let on = self.on_screen(session);
        let mut names: Vec<Arc<str>> = Vec::new();
        for (name, value) in own {
            if self.has_presence(session, &name) && !names.iter().any(|held| &**held == "presence") {
                names.push("presence".into());
            }
            names.push(name.clone());
            self.tell_own(session, &name, value);
        }
        let reads = |read: &[String]| read.iter().any(|name| names.iter().any(|held| **held == **name));
        let c = self.c.clone();
        let prog = self.prog.clone();
        let mut reached: Vec<Again> = Vec::new();
        if let Some(screen) = c.window.screens.get(&on.name) {
            for (at, draw) in screen.draws.iter().enumerate() {
                if flow::reaches(&screen.draws, at, &|draw| {
                    reads(&c.window.flows[draw.flow].names) || reads(&draw.reads)
                }) {
                    reached.push(Again { name: draw.name.clone(), worked: None });
                }
            }
            for (at, _) in &screen.totals {
                let Some(total) = prog.totals.values().nth(*at) else { continue };
                let rows = c.window.flow(&total.flow).is_some_and(|flow| reads(&flow.names));
                if rows || reads(&free_names(&total.expr, &BTreeSet::new())) {
                    reached.push(Again { name: total.name.as_str().into(), worked: None });
                }
            }
        }
        let mut changed = self.held(session).extra.clone();
        for one in &reached {
            put(&mut changed, &one.name, Value::None);
        }
        self.publish_again(session, reached);
        self.note_session("", Some(&changed));
    }

    /// What a change changed, said in the shell of the patches: the names that are no flow and no collection, the
    /// flows, and the flows whose rows it reached.
    pub(crate) fn note_session(&mut self, effect: &str, changes: Option<&Changes>) {
        let changes = changes.cloned().unwrap_or_else(|| self.surf.last_changed.clone());
        let c = self.c.clone();
        let is_flow = |name: &str| c.window.flow_at.contains_key(flow_of(name));
        let collection = |name: &str| c.shared_at.get(name).is_some_and(|at| c.collection[*at]);
        let fields: Vec<Arc<str>> = changes
            .iter()
            .filter(|(name, _)| !is_flow(name) && !collection(name))
            .map(|(name, _)| name.clone())
            .collect();
        let mut flows: Vec<Arc<str>> =
            changes.iter().filter(|(name, _)| is_flow(name)).map(|(name, _)| flow_of(name).into()).collect();
        flows.dedup();
        for flow in &c.window.flows {
            if flow::flow_changed(flow, &changes) && !flows.contains(&flow.name) {
                flows.push(flow.name.clone());
            }
        }
        self.surf.last_fields = fields;
        self.surf.last_flows = flows;
        self.surf.last_effect = effect.into();
    }

    /// What a window alone is told of its own with its next patch, as a layer `back` closed.
    pub(crate) fn tell_own(&mut self, session: &str, name: &str, value: Value) {
        put(&mut self.held(session).extra, name, value);
    }

    // Whether a window is a guest's: in an organisation its person is not a member of.
    fn is_guest(&self, session: &str) -> bool {
        let Some(state) = self.st.sessions.get(session) else { return false };
        self.prog.tenant.is_some() && state.tenant.as_ref().is_some_and(|org| !self.is_member(org, &state.id))
    }

    fn caller_forgotten(&self, session: &str) -> bool {
        self.st.sessions.get(session).is_some_and(|state| is_forgotten(&self.st, &state.id))
    }

    // The effects a window's person has sent messages of that are not yet delivered.
    fn open_list(&self, session: &str) -> Value {
        let Some(state) = self.st.sessions.get(session).filter(|_| !self.st.outbox.is_empty()) else {
            return Value::List(Vec::new().into());
        };
        let mut sources: Vec<String> = Vec::new();
        for id in self.st.outbox.of_caller(&state.id.key()) {
            if let Some(job) = self.st.outbox.get(id)
                && !sources.contains(&job.source)
            {
                sources.push(job.source.clone());
            }
        }
        Value::List(sources.iter().map(|source| Value::text(source.as_str())).collect())
    }

    // Where the rows of each flow start: where the window moved them, `scrolls`, and of a flow `from end` it did not
    // move, where the last are, `starts`.
    fn push_places(&self, session: &str, body: &mut Vec<(Arc<str>, Value)>) {
        let none = BTreeMap::new();
        let starts = self.surf.held.get(session).map_or(&none, |held| &held.starts);
        let moved = self.st.sessions.get(session).map_or(&none, |state| &state.scroll);
        let at = |name: &Arc<str>, at: i64| (name.clone(), Value::Int(at));
        let scrolls = moved.iter().map(|(name, asked)| at(name, starts.get(name).copied().unwrap_or(*asked)));
        body.push(("scrolls".into(), rec(scrolls.collect())));
        let last: Changes = starts
            .iter()
            .filter(|(name, _)| !moved.contains_key(*name))
            .map(|(name, start)| at(name, *start))
            .collect();
        if !last.is_empty() {
            body.push(("starts".into(), rec(last)));
        }
    }

    // Of the presences a window keeps, those it reads otherwise than it holds them, since another window's is true:
    // what it holds, which is its answer to what it set and what it gives again when it connects again.
    fn own_presence(&self, session: &str, env: &Env) -> Option<Value> {
        let state = self.st.sessions.get(session)?;
        let own: Changes =
            state.presence.iter().filter(|(name, value)| env.vars.get(name) != Some(value)).cloned().collect();
        (!own.is_empty()).then(|| rec(own))
    }

    fn scroll_key(&self, session: &str) -> String {
        let at = self.st.sessions.get(session).map(|state| state.scroll.clone()).unwrap_or_default();
        at.iter().map(|(name, at)| format!("{name}={at}")).collect::<Vec<_>>().join(",")
    }

    // The totals a screen shows, by their place among the program's, each with its code.
    fn screen_totals(&self, on: &On) -> Vec<(usize, usize)> {
        self.c.window.screens.get(&on.name).map(|screen| screen.totals.clone()).unwrap_or_default()
    }

    fn patch_shell(&mut self) -> Shell {
        if self.surf.on
            && let Some((seq, shell)) = &self.surf.shell
            && *seq == self.st.seq
        {
            return shell.clone();
        }
        let shell = Shell {
            fields: texts(&self.surf.last_fields),
            flows: texts(&self.surf.last_flows),
            effects: if self.surf.last_effect.is_empty() {
                Value::List(Vec::new().into())
            } else {
                texts(std::slice::from_ref(&self.surf.last_effect))
            },
            slow: Value::Bool(self.dev.slow),
            bytes: Value::Int(i64::try_from(self.surf.last_patch_bytes).unwrap_or(i64::MAX)),
            seq: Value::Int(self.st.seq),
        };
        self.surf.shell = Some((self.st.seq, shell.clone()));
        shell
    }

    // Who called the effect a patch comes from, as this window is told it, or none when no cause is said.
    fn caused_by(&self, session: &str) -> Option<String> {
        if !self.dev.causes || self.surf.last_effect.is_empty() {
            return None;
        }
        self.surf.cause_caller.as_ref().map(|caller| self.caller_name(caller, session))
    }

    // Why a patch changed what it changed, under `skelpy dev`: the effect, who called it, and each value of the server
    // the window receives from what it was to what it is, each as the window may see it.
    fn cause_of(&self, session: &str, on: &On, by: &str, changed: &Value) -> Value {
        let viewer = self.st.sessions.get(session).map(|state| state.id.clone());
        let mut said = Vec::new();
        for (name, before) in &self.surf.cause_before {
            let Some(after) = changed.field(name) else { continue };
            // Of a map or a set, the first of the entries that changed, each by its key.
            let now = self.c.shared_at.get(&**name).map(|&at| &self.st.shared[at]);
            if let Some(patch) = now.and_then(|now| entry_patch(before, now)) {
                for entry in patch.field("entries").map(Value::items).into_iter().flat_map(List::iter).take(CAUSES) {
                    let part = |part: &str| entry.field(part).cloned().unwrap_or_default();
                    let entry = Value::text(format!("{name}[{}]", part("key").show()));
                    said.push(record(vec![("name", entry), ("before", part("before")), ("after", part("after"))]));
                }
                continue;
            }
            if let Some(was) = self.shown_value(on, name, before, viewer.as_ref()) {
                said.push(record(vec![("name", Value::text(&**name)), ("before", was), ("after", after.clone())]));
            }
        }
        record(vec![
            ("effect", Value::text(&*self.surf.last_effect)),
            ("by", Value::text(by)),
            ("changes", Value::List(said.into())),
        ])
    }

    fn patch_envelope(&mut self, session: &str, on: &On, changed: Value) -> Value {
        let by = self.caused_by(session);
        let state = self.st.sessions.get(session);
        let mode = state.map_or("connected", |state| state.mode.name());
        let open = self.open_list(session);
        let open_names: Vec<String> = open.items().iter().map(Value::show).collect();
        let forgotten = self.caller_forgotten(session);
        let key = format!(
            "{}\0{mode}\0{}\0{}\0{}\0{}\0{}",
            on.name,
            self.scroll_key(session),
            self.surf.held.get(session).map(|held| format!("{:?}", held.starts)).unwrap_or_default(),
            open_names.join(","),
            u8::from(forgotten),
            by.as_deref().unwrap_or("")
        );
        if self.surf.on
            && let Some(hit) = self.surf.envelopes.get(&key)
        {
            return hit.clone();
        }
        let shell = self.patch_shell();
        let mut body: Vec<(Arc<str>, Value)> = vec![
            ("k".into(), Value::text("patch")),
            ("screen".into(), Value::text(&*on.name)),
            ("seq".into(), shell.seq),
            ("bytes".into(), shell.bytes),
            ("slow".into(), shell.slow),
            ("mode".into(), Value::text(mode)),
            ("fields".into(), shell.fields),
            ("flows".into(), shell.flows),
            ("effects".into(), shell.effects),
            ("open".into(), open),
            ("forgotten".into(), Value::Bool(forgotten)),
        ];
        self.push_places(session, &mut body);
        if let Some(by) = &by {
            body.push(("cause".into(), self.cause_of(session, on, by, &changed)));
        }
        body.push(("changed".into(), changed));
        let value = rec(body);
        if self.surf.on {
            self.surf.envelopes.insert(key, value.clone());
        }
        value
    }

    // Whether what changed reaches what a window works out of its presence.
    fn patch_needs_presence(&self, on: &On) -> bool {
        let presence: Vec<Arc<str>> = self
            .c
            .window
            .screens
            .get(&on.name)
            .map(|screen| screen.presence.iter().map(|(name, _, _)| name.clone()).collect())
            .unwrap_or_default();
        if self.surf.last_changed.iter().any(|(name, _)| &**name == "presence" || presence.contains(name)) {
            return true;
        }
        let Some(screen) = self.c.window.screens.get(&on.name) else { return false };
        let reads = |names: &[String]| names.iter().any(|name| presence.iter().any(|item| **item == **name));
        (0..screen.draws.len()).any(|at| {
            flow::reaches(&screen.draws, at, &|draw| draw_changed(&self.c, draw, &self.surf.last_changed))
                && flow::reaches(&screen.draws, at, &|draw| {
                    reads(&self.c.window.flows[draw.flow].names) || reads(&draw.reads)
                })
        })
    }

    // Whether the patch of this change is the same for every window of the screen at the same place.
    fn can_share_patch(&self, on: &On) -> bool {
        if self.patch_needs_presence(on) {
            return false;
        }
        let Some(screen) = self.c.window.screens.get(&on.name) else { return true };
        let changed = |draw: &flow::DrawCode| draw_changed(&self.c, draw, &self.surf.last_changed);
        if (0..screen.draws.len()).any(|at| !screen.draws[at].same && flow::reaches(&screen.draws, at, &changed)) {
            return false;
        }
        // A total is the same for every window when its rows are, and it reads nothing of the window.
        for (at, _) in &screen.totals {
            let Some(total) = self.prog.totals.values().nth(*at) else { continue };
            let Some(flow) = self.c.window.flow(&total.flow) else { continue };
            if !flow::flow_changed(flow, &self.surf.last_changed) {
                continue;
            }
            if !flow::same_for_all(flow)
                || free_names(&total.expr, &BTreeSet::new()).iter().any(|name| **name != *flow.name)
            {
                return false;
            }
        }
        true
    }

    fn shared_patch(&mut self, session: &str, on: &On) -> Result<Option<Value>, Thrown> {
        let key = format!("{}\0{}", on.name, self.scroll_key(session));
        if let Some(hit) = self.surf.shared.get(&key) {
            // A patch that holds a person's value is what one window receives, so it is built for each window.
            if hit.personal {
                return Ok(None);
            }
            let (changed, rows, drawn) = (hit.changed.clone(), hit.rows.clone(), hit.drawn.clone());
            let mut gone = Vec::new();
            let seen = &mut self.held(session).seen;
            for (name, value) in rows {
                match value {
                    Some(value) => {
                        seen.insert(name, value);
                    }
                    None => gone.push(name),
                }
            }
            self.let_go_of_rows(session, gone);
            self.put_at(session, &drawn, false);
            return Ok(Some(changed));
        }
        let mut env = self.visible_env(session, on, false)?;
        let last = self.surf.last_changed.clone();
        let wanted = self.wanted(session, on, &last);
        let drawn = self.apply_flows(&mut env, on, session, &wanted)?;
        self.put_at(session, &drawn.rows, false);
        let told = self.client_changes(session, on, &env, &last, &drawn);
        let c = self.c.clone();
        let gone = told.iter().filter(|(name, value)| name.contains('=') && *value == Value::None);
        let rows: Vec<(Arc<str>, Option<Value>)> = drawn
            .rows
            .iter()
            .map(|one| (one.name.clone(), env.get(&c, &one.name).cloned()))
            .chain(gone.map(|(name, _)| (name.clone(), None)))
            .chain(
                last.iter()
                    .filter(|(name, value)| self.is_table(name, value) && told.iter().any(|(held, _)| held == name))
                    .map(|(name, value)| (name.clone(), Some(value.clone()))),
            )
            .collect();
        let changed = rec(told);
        let personal = holds_personal(&changed)
            || rows
                .iter()
                .any(|(_, value)| value.as_ref().is_some_and(|value| !value.is_table() && holds_personal(value)));
        self.surf.shared.insert(key, SharedPatch { changed: changed.clone(), rows, drawn: drawn.rows, personal });
        Ok(Some(changed))
    }

    // What changed for a window: what it set of its own, the program's state it reads, its presence, its flows by what
    // changed of their rows or what its own change reached, each as a delta from what it holds, none for the rows of an
    // argument it draws no more, and its totals.
    fn client_changes(&mut self, session: &str, on: &On, env: &Env, last: &Changes, drawn: &Worked) -> Changes {
        let held = self.held(session);
        let (own, again) = (std::mem::take(&mut held.extra), std::mem::take(&mut held.again));
        let reached = |name: &str| again.iter().any(|one| *one.name == *name);
        let mut changed = own;
        let c = self.c.clone();
        let viewer = self.st.sessions.get(session).map(|state| state.id.clone());
        for (name, value) in last {
            // What changed for every window is the program's state, and presence, which each window works out as its own.
            // A value a window keeps, and a flow, are its own, and never taken from what another window changed.
            let presence = self.has_presence(session, name);
            if &**name != "presence" && !self.prog.shared.contains(name) && !presence {
                continue;
            }
            let next = if &**name == "presence" && env.has(&c, "presence") {
                env.get(&c, "presence").cloned().unwrap_or(Value::None)
            } else if presence && env.has(&c, name) {
                env.get(&c, name).cloned().unwrap_or(Value::None)
            } else {
                value.clone()
            };
            let Some(shown) = self.shown_value(on, name, &next, viewer.as_ref()) else { continue };
            if !self.is_table(name, &shown) {
                put(&mut changed, name, shown);
            } else if let Some(sent) = self.delta_sent(session, name, &shown) {
                put(&mut changed, name, sent);
            }
        }
        for one in &drawn.rows {
            let Some(value) = env.get(&c, &one.name) else { continue };
            if let Some(sent) = self.delta_sent(session, &one.name, value) {
                put(&mut changed, &one.name, sent);
            }
        }
        for name in self.drawn_no_more(session, on, drawn) {
            put(&mut changed, &name, Value::None);
        }
        for (at, _) in self.screen_totals(on) {
            let Some(total) = self.prog.totals.values().nth(at) else { continue };
            let Some(flow) = c.window.flow(&total.flow) else { continue };
            let read = free_names(&total.expr, &BTreeSet::new());
            if flow::flow_changed(flow, last)
                || read.iter().any(|name| last.iter().any(|(held, _)| **held == **name))
                || reached(&total.name)
            {
                put(&mut changed, &total.name, env.get(&c, &total.name).cloned().unwrap_or(Value::None));
            }
        }
        changed
    }

    // The rows a window holds of arguments it draws no more, let go of: of a draw made for each value of the arguments
    // that read a row, those of no row there is now.
    fn drawn_no_more(&mut self, session: &str, on: &On, drawn: &Worked) -> Vec<Arc<str>> {
        let c = self.c.clone();
        let Some(screen) = c.window.screens.get(&on.name) else { return Vec::new() };
        let now: Set<&str> = drawn.rows.iter().map(|one| &*one.name).collect();
        let worked = |name: &str| {
            drawn.draws.iter().any(|at| !screen.draws[*at].by.is_empty() && *screen.draws[*at].name == *draw_name(name))
        };
        let seen = &self.held(session).seen;
        let gone: Vec<Arc<str>> =
            seen.keys().filter(|name| !now.contains(&***name) && name.contains('=') && worked(name)).cloned().collect();
        self.let_go_of_rows(session, gone.clone());
        gone
    }

    // Rows a window holds no more, with where they started. Where it moved the rows of a flow on another screen stays,
    // for when it comes back to it.
    fn let_go_of_rows(&mut self, session: &str, names: Vec<Arc<str>>) {
        for name in names {
            let held = self.held(session);
            held.seen.remove(&name);
            held.starts.remove(&name);
            if name.contains('=')
                && let Some(state) = self.st.sessions.get_mut(session)
            {
                state.scroll.remove(&name);
            }
        }
    }

    // Whether a value is a map or a set of the program's state, which a window that holds it is sent by what changed.
    fn is_table(&self, name: &str, value: &Value) -> bool {
        value.is_table() && self.c.shared_at.contains_key(name)
    }

    // What a window is sent of a flow's window, or of a map or a set: the whole of it when it holds none yet, else the
    // delta from what it was last sent, worked out once for the windows of this change that held the same and are to hold
    // the same; nothing when they are the same.
    fn delta_sent(&mut self, session: &str, name: &Arc<str>, value: &Value) -> Option<Value> {
        // A window that holds none of it yet, as one that connected again on a new socket, takes it whole.
        let Some(before) = self.held(session).seen.insert(name.clone(), value.clone()) else {
            return Some(value.clone());
        };
        let same = |held: &Value, other: &Value| match (held, other) {
            (Value::List(held), Value::List(other)) => held.same(other),
            (Value::Map(held), Value::Map(other)) => held.same(other),
            (Value::Set(held), Value::Set(other)) => held.same(other),
            _ => false,
        };
        let cached = self
            .surf
            .deltas
            .iter()
            .find(|(known, held, asked, _)| known == name && same(held, &before) && same(asked, value));
        let delta = if let Some((_, _, _, delta)) = cached {
            delta.clone()
        } else {
            let delta = entry_delta(&before, value).unwrap_or_else(|| row_delta(Some(&before), value));
            if self.surf.on {
                if self.surf.deltas.len() >= DELTAS {
                    self.surf.deltas.remove(0);
                }
                self.surf.deltas.push((name.clone(), before, value.clone(), delta.clone()));
            }
            delta
        };
        (!changes_nothing(&delta)).then_some(delta)
    }

    // What a window receives of one name. What the window keeps and the names the screen binds go as they are. Of the
    // server's state, a flow or a shared name goes only when the screen reads it, a collection never goes (its flows
    // do), and of a shared record only the fields the screen reads. Wherever it is, a person's value reaches only that
    // person's window, and anyone else's receives it sealed.
    fn shown_value(&self, on: &On, name: &str, value: &Value, viewer: Option<&Value>) -> Option<Value> {
        let name = flow_of(name);
        let is_flow = self.c.window.flow_at.contains_key(name);
        let shared = self.c.shared_at.get(name).copied();
        if shared.is_none() && !is_flow {
            return Some(for_viewer(value.clone(), viewer));
        }
        if shared.is_some_and(|at| self.c.collection[at]) {
            return None;
        }
        let reads = self.prog.reads.get(&on.name)?;
        let fields = reads.get(name)?;
        if value.is_table() && !is_flow {
            return Some(value.clone());
        }
        match (fields, value) {
            (Some(fields), Value::Rec(record)) => {
                let kept: Vec<(Arc<str>, Value)> = record
                    .iter()
                    .filter(|(key, _)| fields.iter().any(|field| **field == ***key))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                Some(for_viewer(Value::Rec(Rec::new(kept, record.ty().clone())), viewer))
            }
            _ => Some(for_viewer(value.clone(), viewer)),
        }
    }

    // The names a window reads: the program's state, what the window keeps, its person, its organisation, its screen's
    // arguments, and its presence.
    fn visible_env(&mut self, session: &str, on: &On, with_presence: bool) -> Result<Env, Thrown> {
        let c = self.c.clone();
        let prog = self.prog.clone();
        // During a call, what it wrote so far.
        let mut shared = self.st.shared.clone();
        if let Some(draft) = &self.st.draft {
            for (at, written) in draft.iter().enumerate() {
                if let Some(written) = written {
                    shared[at] = written.clone();
                }
            }
        }
        // On a node of a cluster, a window reads what its node holds with the copy of what the others hold, which may
        // be a moment old.
        if let Some(copies) = &self.st.copies {
            for (at, value) in shared.iter_mut().enumerate() {
                *value = copies.merged(at, value);
            }
        }
        let mut env = Env { shared, vars: Map::default() };
        let state = self.st.sessions.get(session).cloned();
        if let Some(state) = &state {
            for (name, value) in state.locals.iter().chain(&state.presence) {
                env.set(name, value.clone());
            }
            // Bound after what the window keeps, so a window name never covers it.
            env.set("caller", state.id.clone());
        }
        // The window's organisation, which its flows read the rows of: none on a screen outside any.
        let tenant = state.as_ref().and_then(|state| state.tenant.clone());
        if prog.tenant.is_some() {
            env.set("tenant", tenant.clone().unwrap_or(Value::None));
        }
        if let (Some(kept_by), Some(org)) = (prog.tenant.as_ref(), tenant.as_ref())
            && let Some(screen) = c.window.screens.get(&on.name)
        {
            for name in &screen.condition_reads {
                if let Some(value) = env.get(&c, name).cloned()
                    && kept(kept_by, name)
                {
                    env.set(name, view_of(by_field(kept_by, name), &value, &Place::Inside(org.clone())));
                }
            }
        }
        // Inside an organisation, anyone is anyone who belongs to it: a guest's window reads it false.
        if prog.tenant.is_some() && self.is_guest(session) {
            env.set("anyone", Value::Bool(false));
        }
        let empty = Vec::new();
        let screen = c.window.screens.get(&on.name);
        for (name, func) in screen.map_or(&empty, |screen| &screen.locals) {
            if !env.has(&c, name) {
                let value = self.window_run(*func, &env)?;
                env.set(name, value);
            }
        }
        let mut own: Changes = Vec::new();
        for (name, func, _) in screen.map_or(&[][..], |screen| &screen.presence) {
            let kept = state.as_ref().and_then(|state| state.presence.iter().find(|(held, _)| held == name));
            let value = match kept {
                Some((_, value)) => value.clone(),
                None => self.window_run(*func, &env)?,
            };
            env.set(name, value.clone());
            own.push((name.clone(), value));
        }
        let args = state.as_ref().map_or_else(|| self.screen_args.clone(), |state| state.args.clone());
        if let Some(screen) = on.screen() {
            for (at, param) in screen.params.iter().enumerate() {
                if !env.has(&c, &param.name) {
                    env.set(&param.name, args.get(at).cloned().unwrap_or(Value::None));
                }
            }
        }
        if with_presence {
            for (name, value) in self.presence_of(session, on, own)? {
                env.set(&name, value);
            }
        }
        Ok(env)
    }

    fn window_run(&mut self, func: usize, env: &Env) -> Result<Value, Thrown> {
        let c = self.c.clone();
        let prog = self.prog.clone();
        let mut machine = std::mem::take(&mut self.surf.machine);
        let value = flow::Reader { machine: &mut machine, prog: &prog, c: &c }.run(
            func,
            Vec::new(),
            &Scope { c: &c, env, over: &[] },
        );
        self.surf.machine = machine;
        value.map_err(Thrown::from)
    }

    // Each flow the screen reads, as this window may see it, and each total.
    fn apply_flows(&mut self, env: &mut Env, on: &On, session: &str, wanted: &Wanted) -> Result<Worked, Thrown> {
        let c = self.c.clone();
        let prog = self.prog.clone();
        let mut out = Worked::default();
        let Some(screen) = c.window.screens.get(&on.name) else { return Ok(out) };
        // A guest's window is sent the rows of a view whose allow reads a relation across organisations, and of every
        // other flow none, and a total of none.
        let guest = prog.tenant.is_some() && self.is_guest(session);
        let shut = |flow: &flow::FlowCode| {
            guest && !reads_guests(&prog, prog.view(&flow.decl.view).and_then(|view| view.allow.as_ref()))
        };
        let identities = self.identities();
        let state = self.st.sessions.get(session).cloned();
        let viewer = state.as_ref().map(|state| state.id.clone());
        let mut machine = std::mem::take(&mut self.surf.machine);
        let mut r = flow::Reader { machine: &mut machine, prog: &prog, c: &c };
        let result = (|| -> Result<(), Thrown> {
            for (at, draw) in screen.draws.iter().enumerate().filter(|(at, _)| wanted.draw(*at)) {
                let flow = &c.window.flows[draw.flow];
                out.draws.push(at);
                for (name, args) in flow::given(&mut r, &screen.draws, at, env).map_err(Thrown::from)? {
                    let asked = state.as_ref().and_then(|state| state.scroll.get(&name).copied());
                    if let Some((_, worked)) = wanted.worked.iter().find(|(held, _)| *held == name) {
                        env.set(&name, worked.clone());
                        let start = self.surf.held.get(session).and_then(|held| held.starts.get(&name).copied());
                        out.rows.push(Drawn {
                            name,
                            start: start.unwrap_or(0),
                            last: start.is_some() && asked.is_none(),
                        });
                        continue;
                    }
                    if shut(flow) {
                        env.set(&name, Value::List(Vec::new().into()));
                        out.rows.push(Drawn { name, start: 0, last: false });
                        continue;
                    }
                    let params = flow.decl.params.iter().map(|param| Arc::from(param.name.as_str()));
                    let over: Vec<(Arc<str>, Value)> = params.zip(args).chain(identities.iter().cloned()).collect();
                    let (value, start, personal) = self.window_of(&mut r, draw.flow, flow, env, &over, asked)?;
                    env.set(&name, if personal { for_viewer(value, viewer.as_ref()) } else { value });
                    let last = flow.decl.from_end && start > 0 && asked.is_none_or(|asked| asked > start);
                    out.rows.push(Drawn { name, start, last });
                }
            }
            for (at, func) in &screen.totals {
                let Some(total) = prog.totals.values().nth(*at) else { continue };
                if !wanted.total(&total.name) {
                    continue;
                }
                let none = c.window.flow(&total.flow).is_some_and(&shut);
                let value = flow::total(&mut r, total, *func, env, &identities, none).map_err(Thrown::from)?;
                env.set(&total.name, value);
            }
            Ok(())
        })();
        self.surf.machine = machine;
        result.map(|()| out)
    }

    // A window of a flow, its start, and whether it holds a person's value, which each window is sent as it may see it:
    // shared with the windows of this change that are worked out from the same, or kept past a change whose plan finds
    // the rows it found, unless its view reads a copy or shows a field to a relation, which change apart; else worked
    // out.
    fn window_of(
        &mut self,
        r: &mut flow::Reader,
        at: usize,
        flow: &flow::FlowCode,
        env: &Env,
        over: &[(Arc<str>, Value)],
        offset: Option<i64>,
    ) -> Result<(Value, i64, bool), Thrown> {
        let view = r.prog.view(&flow.decl.view);
        let apart =
            view.is_none_or(|view| !view.lookups.is_empty() || view.owned.iter().any(|owned| owned.relation.is_some()));
        // The rows the flow's view showed, kept for the program they were shown by.
        let program = Arc::as_ptr(&self.prog).addr();
        if self.surf.shown.0 != program {
            self.surf.shown = (program, Map::default());
        }
        let shown = if apart { None } else { Some(self.surf.shown.1.entry(at).or_default()) };
        let key = if self.surf.on { flow::window_key(r.prog, r.c, at, flow, env, over, offset) } else { None };
        let Some(key) = key else {
            return flow::window(r, flow, env, over, offset, shown).map_err(Thrown::from);
        };
        if let Some(shared) = self.surf.windows.get(&key) {
            return Ok(shared.clone());
        }
        let stamp = if apart { None } else { flow::plan_stamp(r, flow, env, over) };
        let kept = self.surf.lasting.get(&key).filter(|kept| stamp == Some(kept.stamp));
        let worked = if let Some(kept) = kept {
            (kept.value.clone(), kept.start, kept.personal)
        } else {
            let worked = flow::window(r, flow, env, over, offset, shown).map_err(Thrown::from)?;
            let personal = worked.2;
            // The rows were asked for by the window, so a collection that is long enough has its index now.
            if let Some(stamp) = if apart { None } else { flow::plan_stamp(r, flow, env, over) } {
                if self.surf.lasting.len() >= LASTING {
                    self.surf.lasting.clear();
                }
                self.surf
                    .lasting
                    .insert(key.clone(), Lasting { value: worked.0.clone(), start: worked.1, personal, stamp });
            }
            worked
        };
        self.surf.windows.insert(key, worked.clone());
        Ok(worked)
    }

    // Who is on a screen, by place: each window that is awake and allowed on it. Windows of other arguments are at
    // another place, but for a presence `across` them, and windows of another organisation always are. It is worked out
    // once for a change that is sent to them all.
    fn places(&mut self, on: &On) -> Result<Arc<Places>, Thrown> {
        if self.surf.on
            && let Some(known) = self.surf.places.get(&on.name)
        {
            return Ok(known.clone());
        }
        let there: Vec<(Arc<str>, super::session::Session)> = self
            .st
            .sessions
            .on_screen(&on.name)
            .filter(|(name, _)| self.st.present.contains(&***name))
            .map(|(name, state)| (name.clone(), state.clone()))
            .collect();
        let across = self
            .c
            .window
            .screens
            .get(&on.name)
            .is_some_and(|screen| screen.presence.iter().any(|(_, _, across)| *across));
        let mut places = Places::default();
        for (name, state) in there {
            if !self.allowed_on(&name, on, &state)? {
                continue;
            }
            let tenant = state.tenant.as_ref();
            let mut seen_in = vec![places.at.entry(place_key(Some(&state.args), tenant)).or_default()];
            if across {
                seen_in.push(places.across.entry(place_key(None, tenant)).or_default());
            }
            for here in seen_in {
                here.names.insert(name.clone());
                for (truth, _) in state.presence.iter().filter(|(_, value)| *value == Value::Bool(true)) {
                    *here.truths.entry(truth.clone()).or_default() += 1;
                }
                if !state.presence.is_empty() {
                    here.kept.push((name.clone(), state.presence.clone()));
                }
            }
        }
        let places = Arc::new(places);
        if self.surf.on {
            self.surf.places.insert(on.name.clone(), places.clone());
        }
        Ok(places)
    }

    // Whether a window may be on the screen it is on. On none, for a program without screens, which allows anyone, it
    // may, but in a program with a tenant, where it is a screen of an organisation, only in one it is a member of.
    fn allowed_on(&mut self, session: &str, on: &On, state: &super::session::Session) -> Result<bool, Thrown> {
        if on.screen().is_none() {
            return Ok(
                self.prog.tenant.is_none() || state.tenant.as_ref().is_some_and(|org| self.is_member(org, &state.id))
            );
        }
        self.screen_allowed(session, &on.name, &state.args, state.tenant.clone())
    }

    // `presence` as a window reads it: how many windows are at its place, this one with them, and what each other one
    // keeps of each presence of the screen it reads so; and each presence the window keeps as it reads it, its own, and
    // of a truth, true when any other window here holds it true.
    fn presence_of(&mut self, session: &str, on: &On, own: Changes) -> Result<Changes, Thrown> {
        let c = self.c.clone();
        let screen = c.window.screens.get(&on.name);
        let place = self.st.sessions.get(session).map(|state| (state.args.clone(), state.tenant.clone()));
        let (args, tenant) = place.unwrap_or_default();
        let places = self.places(on)?;
        let nobody = Here::default();
        let near = places.at.get(&place_key(Some(&args), tenant.as_ref())).unwrap_or(&nobody);
        let across = places.across.get(&place_key(None, tenant.as_ref())).unwrap_or(&nobody);
        let me = usize::from(self.st.present.contains(session));
        // A window that is not among those here, as one its screen no longer allows, sees itself alone.
        let sees = near.names.contains(session) || (me == 0 && self.viewer_allowed(session, on)?);
        let others = near.names.len() - usize::from(near.names.contains(session));
        let count = if sees { me + others } else { me };
        let mut fields: Changes = vec![("count".into(), Value::Int(i64::try_from(count).unwrap_or(i64::MAX)))];
        let mut out = own;
        let read = screen.and_then(|screen| screen.presence_read.as_ref());
        for (name, _, wide) in screen.map_or(&[][..], |screen| &screen.presence) {
            let here = if *wide { across } else { near };
            if read.is_none_or(|read| read.contains(&**name)) {
                let kept = here.kept.iter().filter(|(who, _)| sees && **who != *session);
                let held = kept.filter_map(|(_, kept)| kept.iter().find(|(held, _)| held == name));
                fields.push((name.clone(), Value::List(held.map(|(_, value)| value.clone()).collect())));
            }
            // Its own is not true here, so any that is, is another's.
            if let Some((_, mine)) = out.iter_mut().find(|(held, _)| held == name)
                && *mine == Value::Bool(false)
            {
                *mine = Value::Bool(sees && here.truths.get(name).is_some_and(|held| *held > 0));
            }
        }
        out.push(("presence".into(), rec(fields)));
        Ok(out)
    }

    fn viewer_allowed(&mut self, session: &str, on: &On) -> Result<bool, Thrown> {
        let Some(state) = self.st.sessions.get(session).cloned() else { return Ok(true) };
        self.allowed_on(session, on, &state)
    }

    // The pures a window previews, each with its parameters and body.
    /// What a screen is, as a window draws it, `GET /screens/<screen>.bin`: its nodes, and the pures it runs.
    #[must_use]
    pub fn screen_payload(&self, name: &str) -> Value {
        let on = On { name: name.into(), prog: self.prog.clone() };
        let Some(screen) = on.screen() else {
            return record(vec![("k", Value::text("screen")), ("screen", Value::text(name))]);
        };
        record(vec![
            ("k", Value::text("screen")),
            ("screen", Value::text(name)),
            ("ui", ui_value(&screen.ui)),
            ("pures", self.pure_payload(&on)),
        ])
    }

    fn pure_payload(&self, on: &On) -> Value {
        let Some(screen) = on.screen() else { return Value::List(Vec::new().into()) };
        let names = reachable_pures(&self.prog, screen);
        let mut out = Vec::new();
        for name in self.prog.pures.keys() {
            if !names.iter().any(|held| held == name) {
                continue;
            }
            let Some(pure) = self.prog.pure(name) else { continue };
            out.push(record(vec![
                ("name", Value::text(name)),
                ("params", Value::List(pure.params.iter().map(|param| Value::text(param.name.as_str())).collect())),
                ("body", expr_value(&pure.body)),
            ]));
        }
        Value::List(out.into())
    }

    // The language of each set of texts a window reads: the local `language` of its screen when it has one, then each
    // language its browser prefers, then the first file's.
    fn languages_of(&self, session: &str) -> Vec<(String, String)> {
        let state = self.st.sessions.get(session);
        let mut wanted: Vec<String> = Vec::new();
        if let Some(Value::Text(local)) =
            state.and_then(|state| state.locals.iter().find(|(name, _)| &**name == "language").map(|(_, value)| value))
        {
            wanted.push(local.to_lowercase());
        }
        wanted.extend(
            state.map(|state| state.languages.clone()).unwrap_or_default().iter().map(|one| one.to_lowercase()),
        );
        self.prog.texts.iter().map(|(set, texts)| (set.to_string(), pick(&texts.languages, &wanted))).collect()
    }

    fn texts_value(&self, chosen: &[(String, String)]) -> Value {
        let mut out: Vec<(Arc<str>, Value)> = Vec::new();
        for (set, language) in chosen {
            let Some(texts) = self.prog.texts.get(set) else { continue };
            let Some((_, table)) = texts.table.iter().find(|(held, _)| held == language) else { continue };
            let place = |at: usize| Value::Int(i64::try_from(at).unwrap_or(0));
            let parts = |parts: &[TextPart]| {
                Value::List(
                    parts
                        .iter()
                        .map(|part| match part {
                            TextPart::Lit(text) => Value::text(text.as_str()),
                            TextPart::Arg(at) => place(*at),
                        })
                        .collect(),
                )
            };
            for (key, text) in table {
                let forms = || text.forms.iter().map(|(form, text)| (Arc::from(form.as_str()), parts(text)));
                let value = match text.by {
                    Some(by) => record(vec![
                        ("by", place(by)),
                        ("language", Value::text(language.as_str())),
                        ("forms", rec(forms().collect())),
                    ]),
                    None => forms().next().map_or(Value::None, |(_, text)| text),
                };
                put(&mut out, &format!("t:{set}:{key}"), value);
            }
        }
        rec(out)
    }

    /// The address of a window at a screen: `/` for the home screen when it takes nothing, and for one the program does
    /// not have; else the screen's name, and each argument by its kind, after the organisation's Id for a screen of one.
    pub(crate) fn path_at(&self, name: &str, args: &[Value], tenant: Option<&Value>) -> String {
        let Some(screen) = self.prog.screen(name) else { return "/".into() };
        let home = self.prog.screens.keys().next() == Some(name);
        if screen.params.is_empty() && home {
            return "/".into();
        }
        let mut parts: Vec<String> = name.split('.').map(encode_component).collect();
        for at in 0..screen.params.len() {
            parts.push(encode_segment(&arg_part(args.get(at).map(Value::reveal))));
        }
        if self.prog.tenant.is_some()
            && !screen.outside
            && let Some(Value::Id(_)) = tenant
        {
            parts.insert(0, tenant.map(Value::key).unwrap_or_default());
        }
        format!("/{}", parts.join("/"))
    }
}

fn said_of(chosen: &[(String, String)]) -> String {
    chosen.iter().map(|(set, language)| format!("{set}={language}")).collect::<Vec<_>>().join("\n")
}

// The first language wanted that the files give, exactly or by its first part, `it` for `it-CH`, and the first file's
// when none is.
fn pick(languages: &[String], wanted: &[String]) -> String {
    for one in wanted {
        if languages.contains(one) {
            return one.clone();
        }
        let base = one.split('-').next().unwrap_or(one);
        if let Some(near) =
            languages.iter().find(|language| *language == base || language.split('-').next() == Some(base))
        {
            return near.clone();
        }
    }
    languages.first().cloned().unwrap_or_default()
}

// An argument as a part of an address: an Id as its 32 hex digits, a number in digits, an amount in its minor units, a
// time and a length of time in milliseconds, and
// anything else as it is shown.
fn arg_part(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Id(_)) => value.map(Value::key).unwrap_or_default(),
        Some(Value::Int(n) | Value::Time(n) | Value::Duration(n)) => n.to_string(),
        Some(Value::Money { amount, .. }) => amount.to_string(),
        Some(other) => other.show(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Ids;
    use skelpy_core::check::compile::compile;
    use skelpy_core::syntax::parser::parse;

    #[test]
    fn what_was_kept_to_send_a_window_goes_with_it() {
        let source = "shared n = 0\n\neffect inc() {\n  allow anyone\n  n <- n + 1\n}\n";
        let prog = compile(parse(source, None).expect("it parses")).expect("it compiles");
        let mut world = World::new(Arc::new(prog), Ids::Seeded(1));
        for turn in 0..3 {
            let name = format!("window-{turn}");
            world.session(&name, None);
            world.snapshot(&name, true).expect("a snapshot");
            assert_eq!(world.surf.held.len(), 1);
            world.close(&name);
            assert!(world.surf.held.is_empty());
        }
    }
}
