//! What a window is sent (docs/spec/protocols.md, "Frames"): a snapshot of its screen, its nodes and the values they
//! read, when it opens or moves, and after each change a patch of what changed for it, each value as it may see it.
//! Of the program's state a window receives what its screen reads, a collection only through its flows, and a person's
//! value sealed unless it is theirs; of its flows the rows it may see, and then what changed of them.

use super::compile::Compiled;
use super::flow::{self, Env, Scope, Start};
use super::forget::is_forgotten;
use super::reach::{Inside, Names, Reached};
use super::rows;
use super::session::{Place as At, Presence, Session};
use super::tenant::{Place, by_field, kept, view_of};
use super::total::Totals;
use super::{Thrown, World};
use skelpy_core::check::draws::flow_of;
use skelpy_core::check::effects::reachable_pures;
use skelpy_core::check::relation::reads_guests;
use skelpy_core::check::walk::{each_ui, walk_ui};
use skelpy_core::eval::code::Kinds;
use skelpy_core::log::entries::{entries, entry_patch};
use skelpy_core::log::event::record;
use skelpy_core::map::{Map, Set};
use skelpy_core::syntax::ast::{self, TextPart, UiKind};
use skelpy_core::url::{encode_component, encode_segment};
use skelpy_core::value::delta::{changes_nothing, entry_delta, row_delta};
use skelpy_core::value::personal::{for_viewer, holds_personal};
use skelpy_core::value::{Rec, Value, codec};
use skelpy_core::wire::{body_value, ui_value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The entries of a map or a set a window is told changed, under `skelpy dev`, which says why each patch came.
const CAUSES: usize = 8;

/// Names and their values in the order they were first set, as what changed is kept.
pub(crate) type Changes = Vec<(Arc<str>, Value)>;

/// What a window holds of the rows of one draw of its screen, by the names it holds them by, or of one map or set of the
/// state, by its own name: what it was last sent of them. The windows that were sent the same share it.
type Rows = Arc<Map<Arc<str>, Value>>;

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

/// A patch worked out once for the windows of a screen that moved the same rows to the same place, are told of the same
/// names, and hold the same of all it says: what each held of it before and holds after, and where the rows are.
struct Shared {
    /// Which patch it is, of those worked out for a change, from 1.
    number: usize,
    names: Names,
    before: Vec<(Arc<str>, Option<Rows>)>,
    after: Vec<(Arc<str>, Rows)>,
    drawn: Vec<Drawn>,
    changed: Value,
    whole: Vec<Arc<str>>,
}

impl Default for Shared {
    fn default() -> Shared {
        Shared {
            number: 0,
            names: Names::default(),
            before: Vec::new(),
            after: Vec::new(),
            drawn: Vec::new(),
            changed: rec(Vec::new()),
            whole: Vec::new(),
        }
    }
}

impl Shared {
    fn is_empty(&self) -> bool {
        self.whole.is_empty() && matches!(&self.changed, Value::Rec(changed) if changed.iter().next().is_none())
    }
}

/// So many patches of a change are kept for the windows of one screen at one place: they differ only by what the
/// windows hold, which is the same but for the few that were sent something apart.
const SHARED: usize = 16;

/// What was worked out of a screen's draws: which, by their places, and the rows of each.
type Worked = Vec<(usize, Vec<Drawn>)>;

/// Rows worked out for a window: the name the window holds them by, where they start, and whether they are the last of
/// a flow `from end`, of which a window that did not move them, or moved them past the last, goes on showing the last.
#[derive(Clone)]
struct Drawn {
    name: Arc<str>,
    start: i64,
    last: bool,
}

/// What a window holds and is to be sent, which goes when the window does.
///
/// A patch says only what changed of what the window holds, so a window is right only while what is kept here is what
/// its frames made it hold:
///
/// - It changes only as a frame is made for the window, to what that frame makes it hold. The server sends each frame
///   it makes, in order, or ends the connection, or sends the screen whole.
/// - The window holds the state as it was at its `cursor`, a commit of the log, and what changes without a commit as it
///   was at `heard`. A patch says all that changed after them, and only a frame that does moves them. A patch of what
///   the window did of its own says nothing of the others' and moves neither.
/// - What is not here the window is not known to hold, and is sent whole. A window that connects again says the commit
///   it was last sent and nothing of what it holds, so nothing is here.
/// - A patch worked out for a window is another's only when both held the same of all it says.
/// - A patch is of the place, and for the standing, the window was last sent its screen whole for.
#[derive(Default)]
struct Held {
    /// Where the window was when it was last sent its screen whole, or connected again: none before.
    at: Option<At>,
    /// Whose it was then, and whether it was a guest's, which is sent less than a member's.
    who: Value,
    guest: bool,
    /// The last change without a commit it was told of.
    heard: u64,
    /// What it holds of the rows of each draw, by the draw's name, of each map and set its screen reads, and of each
    /// total.
    seen: Map<Arc<str>, Rows>,
    /// Where the rows it was last sent start, of each it moved and each of a flow `from end`.
    starts: BTreeMap<Arc<str>, i64>,
    /// The last of the values it set that came before what it said last, which its next frame says: what a frame before
    /// says of a value it set until then is older than that.
    set: Option<Taken>,
    /// What it is told of its own, as a layer `back` closed, in the order it came.
    extra: Changes,
    /// The flows and totals its own change reached, a value it keeps or where it scrolled: worked out for its next patch,
    /// and sent as a delta from what it holds; a flow it scrolled with its window worked out.
    again: Vec<Again>,
    /// What its last frame said besides values: none before it was sent one.
    beside: Option<Beside>,
    /// Whether it has the modules of its screens, as it said when it arrived: it draws from them, and a screen sent
    /// whole says nothing of what one is drawn with (`drawn_with`).
    modules: bool,
}

impl Held {
    // Whether a window is still where it was when it was last sent its screen whole.
    fn is_at(&self, state: &Session) -> bool {
        self.at
            .as_ref()
            .is_some_and(|at| at.screen == state.screen && at.args == state.args && at.tenant == state.tenant)
    }
}

/// The turn of a value a window set, and whether the window waits to be told that it was taken, as when it said the value
/// for the server to read.
#[derive(Clone, Copy, Debug)]
struct Taken {
    turn: i64,
    awaited: bool,
}

/// What a frame says of a window besides its values: its person's messages not delivered yet, whether the person is
/// forgotten, and where its rows start.
struct Beside {
    open: Value,
    forgotten: bool,
    scroll: BTreeMap<Arc<str>, i64>,
    starts: BTreeMap<Arc<str>, i64>,
}

/// What a patch says: what changed, by name; the draws of which every row is said, since the window may hold others;
/// and what the window held before of each set of rows and each table it may say something of.
#[derive(Default)]
struct Said {
    changed: Changes,
    whole: Vec<Arc<str>>,
    before: Vec<(Arc<str>, Option<Rows>)>,
}

/// What changes without a commit, counted: the values a copy of another node changed, and the presences of each screen,
/// each name with the count of its last change.
#[derive(Default)]
struct Moved {
    count: u64,
    copies: BTreeMap<Arc<str>, u64>,
    presences: Map<Arc<str>, Vec<(Arc<str>, u64)>>,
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

/// What a window is told of the last change besides the values, under `skelpy dev`: the names and flows it changed, the
/// effect, whether the server is slow, and its size. A window of a built server is told none of it, since what changed
/// may be nothing it may see.
#[derive(Clone)]
struct Shell {
    fields: Value,
    flows: Value,
    effects: Value,
    slow: Value,
    bytes: Value,
}

/// What the world keeps of what its windows were sent and what changed since.
#[derive(Default)]
pub(crate) struct Surface {
    /// The names the last change changed, in the order they were first changed (`Surface::changed`). What they hold is
    /// in the state, and is not kept here too: a collection nothing else holds is one a forget clears where it is.
    pub(crate) last_changed: Vec<Arc<str>>,
    pub(crate) last_fields: Vec<Arc<str>>,
    pub(crate) last_flows: Vec<Arc<str>>,
    pub(crate) last_effect: Arc<str>,
    pub(crate) last_patch_bytes: usize,
    /// Who made the last change, and what each value it wrote was before it, which `skelpy dev` says.
    pub(crate) cause_caller: Option<Value>,
    pub(crate) cause_before: Changes,
    /// Whether the patches of a change are being sent to every window now.
    on: bool,
    /// What each window holds and is to be sent, by the window.
    held: Map<Arc<str>, Held>,
    /// What changed without a commit.
    moved: Moved,
    /// The screens whose presences changed, whose windows have not been told yet.
    presences: Vec<Arc<str>>,
    /// The names each forget cleared, by its event, which does not say them.
    cleared: Map<i64, Vec<Arc<str>>>,
    /// The organisation each of the last commits ran inside.
    pub(crate) inside: Inside,
    /// The names the commits after a place in the log wrote, by the place, up to the commit they were found at.
    since: (i64, Map<i64, Arc<Reached>>),
    /// Who is on each screen, worked out for the change being sent.
    places: Map<Arc<str>, Arc<Places>>,
    /// The patches worked out for the change being sent, by the screen and where its rows were moved; how many; and
    /// each as the windows told the rest the same are sent it.
    shared: Map<String, Vec<Arc<Shared>>>,
    /// The patch of a change of nothing, which every window shares.
    nothing: Arc<Shared>,
    patches: usize,
    envelopes: Map<(usize, String), Value>,
    /// The deltas of the windows of flows worked out for the change being sent, by the flow, what a window held and
    /// what it is to hold: the windows that held the same and are to hold the same are sent one delta.
    deltas: Vec<(Arc<str>, Value, Value, Value)>,
    /// The rows each flow's view showed, by the flow's place.
    shown: Map<usize, flow::Shown>,
    shell: Option<Shell>,
    /// What each screen is drawn with by a window that has no module of it, made once for the windows it is sent
    /// whole (`drawn_with`).
    drawn_with: Map<Arc<str>, Vec<(Arc<str>, Value)>>,
    working: flow::Working,
    /// The windows of flows worked out for the change being sent, by what each is worked out from: the windows that
    /// hold the same share one.
    windows: Map<flow::WindowKey, (Value, i64, bool)>,
    /// Windows kept past a change, with the rows their plan found: a change to the rows of one organisation, or one
    /// person, leaves the windows of the others as they were.
    lasting: Map<flow::WindowKey, Lasting>,
    /// The totals of flows, kept past a change and brought to what it wrote.
    totals: Totals,
}

impl Surface {
    /// The names a change changed are the ones said of the last change, each once, in the order it was first changed:
    /// after those of the commits a call sent on before it, when they are one change to the people watching
    /// (`carrying`), and in their place when not.
    pub(crate) fn changed(&mut self, names: impl IntoIterator<Item = Arc<str>>, carrying: bool) {
        if !carrying {
            self.last_changed.clear();
        }
        for name in names {
            if !self.last_changed.contains(&name) {
                self.last_changed.push(name);
            }
        }
    }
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

// Whether one of these names is what an expression reads.
fn reads(read: &[String], names: &[Arc<str>]) -> bool {
    read.iter().any(|name| names.iter().any(|one| **one == **name))
}

// Whether a change of these names reaches a draw: its rows, or what its arguments read.
fn draw_changed(c: &Compiled, draw: &flow::DrawCode, names: &[Arc<str>]) -> bool {
    let flow = &c.window.flows[draw.flow];
    flow::flow_changed(flow, names) || reads(&flow.names, names) || reads(&draw.reads, names)
}

// Whether a change of these names reaches a total: the rows of its flow, or what it reads besides.
fn total_changed(c: &Compiled, total: &flow::TotalCode, names: &[Arc<str>]) -> bool {
    let flow = &c.window.flows[total.flow];
    flow::flow_changed(flow, names) || reads(&flow.names, names) || reads(&total.reads, names)
}

// The same value, or the same rows or entries, known without reading them.
fn same_value(held: &Value, other: &Value) -> bool {
    match (held, other) {
        (Value::List(held), Value::List(other)) => held.same(other),
        (Value::Map(held), Value::Map(other)) => held.same(other),
        (Value::Set(held), Value::Set(other)) => held.same(other),
        // Of what is no table a window holds the totals, each a number.
        _ => held == other,
    }
}

// Whether two windows hold the same of some rows or of a table.
fn same_rows(held: Option<&Rows>, other: Option<&Rows>) -> bool {
    match (held, other) {
        (None, None) => true,
        (Some(held), Some(other)) => {
            Arc::ptr_eq(held, other)
                || (held.len() == other.len()
                    && held.iter().all(|(name, rows)| other.get(name).is_some_and(|there| same_value(rows, there))))
        }
        _ => false,
    }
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

/// A window kept past a change, while what it was worked out from stays.
struct Lasting {
    value: Value,
    start: i64,
    personal: bool,
    from: rows::Source,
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

// What a window that has no module of a screen draws it with: `ui`, its nodes; `pures`, those it runs, each with its
// parameters and its body; and, when it makes a record that is not at its first version, `versions`, the version of
// each such record, by its name: of those its expressions make, and of those a widget of it gives, which are made as
// what it gives is read. A window that was not told would make one at the first, which is a row of before the
// record changed to whoever reads it.
fn drawn_with(on: &On) -> Vec<(Arc<str>, Value)> {
    let Some(screen) = on.screen() else {
        let none = || Value::List(Vec::new().into());
        return vec![("ui".into(), none()), ("pures".into(), none())];
    };
    let reached = reachable_pures(&on.prog, screen);
    let pures = on.prog.pures.keys().filter(|name| reached.iter().any(|held| held == name));
    let pures: Vec<(&str, &ast::Pure)> = pures.filter_map(|name| Some((name, on.prog.pure(name)?))).collect();
    let sent = |(name, pure): &(&str, &ast::Pure)| {
        let params = pure.params.iter().map(|param| Value::text(param.name.as_str()));
        record(vec![
            ("name", Value::text(*name)),
            ("params", Value::List(params.collect())),
            ("body", body_value(&pure.body)),
        ])
    };
    let mut with =
        vec![("ui".into(), ui_value(&screen.ui)), ("pures".into(), Value::List(pures.iter().map(sent).collect()))];
    let mut exprs: Vec<&ast::Expr> = pures.iter().map(|(_, pure)| &pure.body).collect();
    walk_ui(&screen.ui, &mut |expr| exprs.push(expr));
    let mut versions = Kinds::of(&on.prog, exprs).versions;
    each_ui(&screen.ui, &mut |node| {
        let UiKind::Widget(widget) = &node.kind else { return };
        for named in widget.on.iter().filter_map(|on| on.reads.as_ref()).flat_map(|reads| &reads.named) {
            let version = on.prog.version_of(&named.name);
            if version > 1 {
                versions.insert(named.name.to_string(), version);
            }
        }
    });
    if !versions.is_empty() {
        let versions = versions.into_iter().map(|(name, version)| (name.into(), Value::Int(version)));
        with.push(("versions".into(), rec(versions.collect())));
    }
    with
}

/// Where a window stands: the screen it is on, with its arguments, its person, and the organisation it is in.
pub(crate) struct Standing<'a> {
    pub(crate) screen: &'a str,
    pub(crate) args: &'a [Value],
    pub(crate) person: &'a Value,
    pub(crate) tenant: Option<&'a Value>,
}

impl World {
    /// The patches of one change sent to the windows: what the windows share of them is worked out once.
    pub fn fanout<R>(&mut self, body: impl FnOnce(&mut World) -> R) -> R {
        let outer = self.surf.on;
        self.surf.on = true;
        if !outer {
            self.surf.shared.clear();
            self.surf.patches = 0;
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
        state.is = Presence::Hidden;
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
        if let Some(state) = self.st.sessions.get_mut(name) {
            state.is = Presence::Here;
        }
        self.st.present.insert(name.into());
        if self.has_untold(name) { self.news(name) } else { Ok(None) }
    }

    /// Whether a window is to be told of its own, what its last patch did not say yet.
    #[must_use]
    pub fn has_own(&self, name: &str) -> bool {
        self.surf.held.get(name).is_some_and(|held| !held.extra.is_empty() || !held.again.is_empty())
    }

    /// Whether a window is to be told anything: a commit after the last it was sent, a change without one, what it did of
    /// its own, or its screen, when it was sent none yet or another.
    #[must_use]
    pub fn has_untold(&self, name: &str) -> bool {
        let behind = self.st.sessions.get(name).is_none_or(|state| state.cursor < self.st.seq);
        let set = self.surf.held.get(name).is_some_and(|held| held.set.is_some_and(|set| set.awaited));
        behind || set || self.has_own(name) || !self.follows(name) || {
            let on = self.on_screen(name);
            self.heard_after(name, &on).next().is_some()
        }
    }

    // What the world keeps of a window it sends to.
    fn held(&mut self, session: &str) -> &mut Held {
        if !self.surf.held.contains_key(session) {
            self.surf.held.insert(session.into(), Held::default());
        }
        self.surf.held.get_mut(session).expect("the window")
    }

    /// Nothing a window holds is known, as when it is gone, or connects again.
    pub(crate) fn let_go_of(&mut self, session: &str) {
        self.surf.held.remove(session);
    }

    /// A window that arrived said it has the modules of its screens (docs/spec/protocols.md, "What a window sends"):
    /// until it arrives again, a screen it is sent whole says its values, and not what it is drawn with.
    pub fn has_modules(&mut self, session: &str) {
        self.held(session).modules = true;
    }

    // Where a window is.
    fn place(&self, session: &str) -> Option<At> {
        let state = self.st.sessions.get(session)?;
        Some(At { screen: state.screen.clone(), args: state.args.clone(), tenant: state.tenant.clone() })
    }

    // Whether a window is where it was when it was last sent its screen whole, so it holds what that screen keeps for it.
    fn is_where_it_was(&self, session: &str) -> bool {
        let (Some(held), Some(state)) = (self.surf.held.get(session), self.st.sessions.get(session)) else {
            return false;
        };
        held.is_at(state)
    }

    // Whether a window is where it was, and what it was, when it was last sent its screen whole, so that a patch is of
    // what it holds.
    fn follows(&self, session: &str) -> bool {
        self.is_where_it_was(session)
            && self.surf.held.get(session).is_some_and(|held| held.guest == self.is_guest(session))
    }

    /// What a screen keeps for a window started again, as when it came there: it is sent its screen whole.
    pub(crate) fn starts_again(&mut self, session: &str) {
        self.held(session).at = None;
    }

    // What a window holds is of where it is and what it is now.
    fn placed(&mut self, session: &str) {
        let (at, guest) = (self.place(session), self.is_guest(session));
        let who = self.st.sessions.get(session).map_or(Value::None, |state| state.id.clone());
        let held = self.held(session);
        held.at = at;
        held.who = who;
        held.guest = guest;
    }

    /// A window that connects again from a place in the log it was sent: what changed since, or its screen whole when
    /// the place is none, past the log, or before the events held in memory.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn reconnect(&mut self, session: &str, cursor: i64) -> Result<Value, Thrown> {
        self.session(session, None);
        if cursor <= 0 || cursor > self.st.seq {
            return self.snapshot(session, true);
        }
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.cursor = cursor;
        }
        let held = self.held(session);
        held.seen.clear();
        held.starts.clear();
        held.heard = 0;
        self.placed(session);
        self.say_starts(session);
        self.snapshot(session, false)
    }

    // The names a screen keeps whose start reads something start again as it is now, so a window that connects again,
    // which says only the others, is told them.
    fn say_starts(&mut self, session: &str) {
        let Some(state) = self.st.sessions.get(session) else { return };
        let Some(screen) = self.c.window.screens.get(&self.on_screen(session).name) else { return };
        let starts =
            |name: &str| screen.locals.iter().chain(&screen.presence).any(|one| one.reads && *one.name == *name);
        let kept = state.locals.iter().chain(&state.presence);
        let own: Changes = kept.filter(|(name, _)| starts(name)).cloned().collect();
        if !own.is_empty() {
            self.publish_session(session, own);
        }
    }

    /// What the commits after a place in the log changed is one change, which the shell of the patches says: a server
    /// sends the commits of a turn as one patch.
    pub fn changed_since(&mut self, seq: i64) {
        let from = self.st.log.partition_point(|event| event.seq <= seq);
        let events = &self.st.log[from..];
        let effect = events.last().map(|event| event.name.clone()).unwrap_or_default();
        if self.dev.causes {
            self.surf.last_patch_bytes = events.iter().map(|event| codec::size(&event.writes).unwrap_or(0)).sum();
        }
        self.surf.cause_caller = None;
        self.surf.cause_before = Vec::new();
        let names = self.reached_since(seq).map(|reached| reached.every().clone()).unwrap_or_default();
        self.note_changed(&effect, &names);
    }

    /// Who is on these screens changed, so what the windows on them show of `presence` is sent again, each window its
    /// own, seen from where it is. A screen that shows nothing of who is there has nothing to send.
    pub fn presence_moved(&mut self, screens: &[Arc<str>]) {
        let names: Vec<Arc<str>> = screens.iter().flat_map(|screen| self.told_who_is_on(screen)).collect();
        if !names.is_empty() {
            self.note_changed("", &names);
        }
    }

    // Who is on a screen changed, which its windows are to be told: the names it shows of them, none when it shows
    // nothing of who is there.
    pub(crate) fn told_who_is_on(&mut self, screen: &Arc<str>) -> Vec<Arc<str>> {
        let Some(kept) = self.c.window.screens.get(screen).filter(|_| self.shows_presence(screen)) else {
            return Vec::new();
        };
        let of: Vec<Arc<str>> = kept.presence.iter().map(|one| one.name.clone()).chain(["presence".into()]).collect();
        self.told_presence(screen, &of);
        of
    }

    // Presences of a screen changed, which its windows are to be told.
    pub(crate) fn told_presence(&mut self, screen: &Arc<str>, names: &[Arc<str>]) {
        self.surf.moved.count += 1;
        let count = self.surf.moved.count;
        let held = self.surf.moved.presences.entry(screen.clone()).or_default();
        for name in names {
            match held.iter_mut().find(|(one, _)| one == name) {
                Some((_, at)) => *at = count,
                None => held.push((name.clone(), count)),
            }
        }
        if !self.surf.presences.contains(screen) {
            self.surf.presences.push(screen.clone());
        }
    }

    /// The presences of a screen are the change the patches sent next are of: no effect made it.
    pub fn presence_told(&mut self, screen: &str) {
        let held = self.surf.moved.presences.get(screen).map_or(&[][..], Vec::as_slice);
        let names: Vec<Arc<str>> = held.iter().map(|(name, _)| name.clone()).collect();
        self.note_changed("", &names);
    }

    // What a copy of another node changed, which no commit of this log says.
    pub(crate) fn copied(&mut self, names: impl Iterator<Item = Arc<str>>) {
        self.surf.moved.count += 1;
        let count = self.surf.moved.count;
        self.surf.moved.copies.extend(names.map(|name| (name, count)));
    }

    /// What is kept of the rows the windows were shown goes, as a person in them is forgotten: it is worked out again.
    pub(crate) fn let_go_of_rows(&mut self) {
        self.surf.lasting.clear();
        self.surf.shown.clear();
        self.surf.totals.clear();
        self.surf.working.let_go_of_rows();
        self.surf.windows.clear();
        self.surf.deltas.clear();
        self.surf.shared.clear();
        self.surf.envelopes.clear();
    }

    // What an event that forgot cleared, by name, which it does not say.
    pub(crate) fn note_cleared(&mut self, seq: i64, names: &[String]) {
        self.surf.cleared.insert(seq, names.iter().map(|name| name.as_str().into()).collect());
    }

    // The names cleared by an event that forgot: none when it is not of this process, which did not see them cleared.
    pub(crate) fn cleared_by(&self, seq: i64) -> Option<&[Arc<str>]> {
        self.surf.cleared.get(&seq).map(Vec::as_slice)
    }

    /// Whether a window is awake, and so is sent what changes.
    #[must_use]
    pub fn is_awake(&self, name: &str) -> bool {
        self.st.sessions.get(name).is_none_or(|state| state.is == Presence::Here)
    }

    /// Whether a window is on a screen.
    #[must_use]
    pub fn is_on(&self, name: &str, screen: &str) -> bool {
        self.st.sessions.get(name).is_some_and(|state| *state.screen == *screen)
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
        self.note_changed("", &[]);
        let on = self.on_screen(session);
        let c = self.c.clone();
        let Some(screen) = c.window.screens.get(&on.name) else { return Ok(()) };
        let Some(at) = screen.draws.iter().position(|draw| *draw.name == *draw_name(name)) else { return Ok(()) };
        let name: Arc<str> = name.into();
        let was = match self.st.sessions.get_mut(session) {
            Some(state) => state.scroll.insert(name.clone(), offset.max(0)),
            None => None,
        };
        // Of the window's rows only these move, and none of its totals, which are of every row.
        let read: Vec<usize> =
            (0..screen.draws.len()).filter(|one| *one == at || needs(&screen.draws, at, *one)).collect();
        let presence = read.iter().any(|at| self.reads_presence(&on, &screen.draws[*at]));
        let mut env = self.visible_env(session, &on, presence)?;
        let wanted = Wanted { draws: Some(read), totals: Some(Vec::new()), worked: Vec::new() };
        let drawn = self.apply_flows(&mut env, &on, session, &wanted)?;
        // Rows of an argument it does not draw are none of its rows.
        if !drawn.iter().any(|(_, rows)| rows.iter().any(|one| one.name == name)) {
            if let Some(state) = self.st.sessions.get_mut(session) {
                match was {
                    Some(at) => state.scroll.insert(name, at),
                    None => state.scroll.remove(&name),
                };
            }
            return Ok(());
        }
        self.put_at(session, drawn.iter().flat_map(|(_, rows)| rows), true);
        let worked = env.get(&c, &name).cloned();
        self.publish_again(session, vec![Again { name: name.clone(), worked }]);
        self.note_changed("", &[name]);
        Ok(())
    }

    // Where the rows worked out for a window start, kept, which it is told. Rows it asks for now, `moving`, stay where
    // they were put, which is the last when it asked for some past them.
    fn put_at<'d>(&mut self, session: &str, drawn: impl Iterator<Item = &'d Drawn>, moving: bool) {
        let still = self.st.sessions.get(session).is_none_or(|state| state.scroll.is_empty())
            && self.surf.held.get(session).is_none_or(|held| held.starts.is_empty());
        // Of a window that moved nothing, only the last rows of a flow `from end` are said to start anywhere.
        for one in drawn.filter(|one| !still || one.last) {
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

    // Whether a draw reads what a window works out of its presence, in its rows or its arguments.
    fn reads_presence(&self, on: &On, draw: &flow::DrawCode) -> bool {
        let Some(screen) = self.c.window.screens.get(&on.name) else { return false };
        self.c.window.flows[draw.flow]
            .names
            .iter()
            .chain(&draw.reads)
            .any(|name| name == "presence" || screen.presence.iter().any(|one| *one.name == **name))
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
            names.extend(held.seen.values().flat_map(|rows| rows.keys()).filter(|name| name.contains('=')).cloned());
        }
        names
    }

    // Rows worked out again for a window's next patch.
    pub(crate) fn work_again(&mut self, session: &str, names: Vec<Arc<str>>) {
        self.publish_again(session, names.into_iter().map(|name| Again { name, worked: None }).collect());
    }

    /// The screens whose presences changed since this was last asked, taken: the windows there are to be told.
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

    /// What a window is sent now: its screen whole, `full`, or what changed for it since it was last sent; and its screen
    /// whole too when no patch would be of what it holds, as when it was sent none yet, or is at another place, or the
    /// events in memory do not reach back to what it was sent.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn snapshot(&mut self, session: &str, full: bool) -> Result<Value, Thrown> {
        self.session(session, None);
        let on = self.on_screen(session);
        if !full
            && self.follows(session)
            && let Some(names) = self.untold(session, &on)
            && let Some(patch) = self.patch_for(session, &on, Some(names), false)?
        {
            return Ok(patch);
        }
        self.whole_for(session, &on)
    }

    /// What a change tells a window, as `snapshot` says it; none when it changed nothing the window is shown, so a commit
    /// costs the windows it reaches, and the others learn nothing of it. Under `skelpy dev` each is told of each commit,
    /// with what it cost.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn news(&mut self, session: &str) -> Result<Option<Value>, Thrown> {
        if self.passes_by(session) {
            return Ok(None);
        }
        self.session(session, None);
        let on = self.on_screen(session);
        if self.follows(session)
            && let Some(names) = self.untold(session, &on)
        {
            return self.patch_for(session, &on, Some(names), !self.dev.causes);
        }
        self.whole_for(session, &on).map(Some)
    }

    // Whether what changed is nothing to a window, which is then as far as it is: the commits after the last it was sent
    // wrote rows of other organisations alone, nothing changed without a commit, and it did nothing of its own. It is
    // asked before anything is worked out for the window, as most windows of a server are in another organisation than
    // the one a call ran in. One that is who it was, where it was, is a guest there still, or a member, since no row of
    // its organisation changed.
    fn passes_by(&mut self, session: &str) -> bool {
        let Some(cursor) = self.st.sessions.get(session).map(|state| state.cursor) else { return false };
        let Some(reached) = self.reached_since(cursor).filter(|_| !self.dev.causes) else { return false };
        let (Some(state), Some(held)) = (self.st.sessions.get(session), self.surf.held.get(session)) else {
            return false;
        };
        let nothing = reached.inside(state.tenant.as_ref()).is_empty()
            && held.heard == self.surf.moved.count
            && held.extra.is_empty()
            && held.again.is_empty()
            && held.is_at(state)
            && held.who == state.id
            && self.is_said_beside(session)
            && (self.prog.texts.is_empty() || !self.is_spoken_to_anew(session, &self.languages_of(session)));
        if nothing {
            self.told_all(session);
        }
        nothing
    }

    /// What a window is sent of what it did of its own, a value it set or where it scrolled: nothing of what others
    /// changed, which it is sent with the others.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn own_patch(&mut self, session: &str) -> Result<Value, Thrown> {
        self.session(session, None);
        let on = self.on_screen(session);
        if self.follows(session)
            && let Some(patch) = self.patch_for(session, &on, None, false)?
        {
            return Ok(patch);
        }
        self.whole_for(session, &on)
    }

    // The names a window has not been told of: those the commits after its cursor wrote, and those that changed without
    // one. None when the events in memory do not reach back to its cursor.
    fn untold(&mut self, session: &str, on: &On) -> Option<Names> {
        let cursor = self.st.sessions.get(session).map_or(0, |state| state.cursor);
        let reached = self.reached_since(cursor)?;
        let names = reached.inside(self.st.sessions.get(session).and_then(|state| state.tenant.as_ref())).clone();
        let mut more: Vec<Arc<str>> = Vec::new();
        for name in self.heard_after(session, on) {
            if !names.contains(name) && !more.contains(name) {
                more.push(name.clone());
            }
        }
        if more.is_empty() { Some(names) } else { Some(names.iter().cloned().chain(more).collect()) }
    }

    // The names that changed without a commit since a window was last told: those of the copies of other nodes, and the
    // presences of its screen.
    fn heard_after<'w>(&'w self, session: &str, on: &On) -> impl Iterator<Item = &'w Arc<str>> {
        let heard = self.surf.held.get(session).map_or(0, |held| held.heard);
        let moved = &self.surf.moved;
        let presences = moved.presences.get(&on.name).into_iter().flatten().map(|(name, at)| (name, at));
        moved.copies.iter().chain(presences).filter(move |(_, at)| **at > heard).map(|(name, _)| name)
    }

    // The names the commits after a place in the log wrote, by the windows they reach, found once for the windows that were
    // all sent up to there.
    fn reached_since(&mut self, cursor: i64) -> Option<Arc<Reached>> {
        if self.surf.since.0 != self.st.seq {
            self.surf.since = (self.st.seq, Map::default());
        }
        if let Some(reached) = self.surf.since.1.get(&cursor) {
            return Some(reached.clone());
        }
        let reached = Arc::new(self.written_since(cursor)?);
        self.surf.since.1.insert(cursor, reached.clone());
        Some(reached)
    }

    // A window's screen whole.
    fn whole_for(&mut self, session: &str, on: &On) -> Result<Value, Thrown> {
        let chosen = self.languages_of(session);
        let mut env = self.visible_env(session, on, self.shows_presence(&on.name))?;
        let drawn = self.apply_flows(&mut env, on, session, &Wanted::default())?;
        self.put_at(session, drawn.iter().flat_map(|(_, rows)| rows), false);
        let mut shown = self.shown_values(session, on, &env);
        // Of what the window keeps and does not tell, the window knows, and the server only what the program set since.
        if self.is_where_it_was(session)
            && let Some(screen) = self.c.window.screens.get(&on.name)
            && let Some(held) = self.surf.held.get(session)
        {
            let its_own = |name: &Arc<str>| {
                screen.locals.iter().any(|one| one.name == *name)
                    && !screen.told.contains(name)
                    && !held.extra.iter().any(|(set, _)| set == name)
            };
            shown.retain(|(name, _)| !its_own(name));
        }
        self.hold_all(session, on, &env, &drawn, &shown);
        self.says_beside(session);
        let mut body = self.shell_of(session, on, "snap");
        if let Some(own) = self.own_presence(session, &env) {
            body.push(("own".into(), own));
        }
        self.push_texts(session, &chosen, true, &mut body);
        self.push_whole(session, on, shown, &mut body);
        Ok(rec(body))
    }

    // What changed for a window: of these names, and of its own; of its own alone when no names are given, and then the
    // window is as far as it was. None when it says nothing the window was not told, if it is to be `quiet` then.
    fn patch_for(
        &mut self,
        session: &str,
        on: &On,
        names: Option<Names>,
        quiet: bool,
    ) -> Result<Option<Value>, Thrown> {
        let others = names.is_some();
        let names = names.unwrap_or_default();
        let chosen = self.languages_of(session);
        let speaking = self.is_spoken_to_anew(session, &chosen);
        // What a window did of its own, and what a guest's is sent, is not what another is sent; a patch of nothing is.
        let its_own = !self.surf.on || !others || speaking || self.has_own(session);
        let apart = its_own || self.is_guest(session);
        let key = if apart { String::new() } else { format!("{}\0{}", on.name, self.scroll_key(session)) };
        let found = if !its_own && names.is_empty() {
            Some(self.surf.nothing.clone())
        } else if !apart {
            self.shared_with(session, &key, &names)
        } else {
            None
        };
        if let Some(patch) = found {
            self.told_all(session);
            let quiet = self.says_beside(session) && quiet && patch.is_empty();
            return Ok((!quiet).then(|| self.envelope(session, on, &patch)));
        }
        let wanted = self.wanted(session, on, &names);
        let with_presence = self.needs_presence(on, &names, &wanted);
        let mut env = self.visible_env(session, on, with_presence)?;
        let drawn = self.apply_flows(&mut env, on, session, &wanted)?;
        self.put_at(session, drawn.iter().flat_map(|(_, rows)| rows), false);
        let said = self.changes_for(session, on, &env, &names, &drawn);
        if others {
            self.told_all(session);
        }
        let quiet = self.says_beside(session) && quiet && said.changed.is_empty() && said.whole.is_empty();
        let changed = rec(said.changed);
        if !apart && !with_presence && self.same_for_all(on, &names) {
            let after: Vec<(Arc<str>, Rows)> = said
                .before
                .iter()
                .filter_map(|(name, _)| Some((name.clone(), self.surf.held.get(session)?.seen.get(name)?.clone())))
                .collect();
            // A patch of rows that hold a person's value is one window's alone.
            let personal = |value: &Value| !value.is_table() && holds_personal(value);
            if !holds_personal(&changed) && !after.iter().any(|(_, rows)| rows.values().any(personal)) {
                self.surf.patches += 1;
                let patch = Arc::new(Shared {
                    number: self.surf.patches,
                    names,
                    before: said.before,
                    after,
                    drawn: drawn.into_iter().flat_map(|(_, rows)| rows).collect(),
                    changed,
                    whole: said.whole,
                });
                let sent = (!quiet).then(|| self.envelope(session, on, &patch));
                let kept = self.surf.shared.entry(key).or_default();
                if kept.len() < SHARED {
                    kept.push(patch);
                }
                return Ok(sent);
            }
        }
        let own = if with_presence { self.own_presence(session, &env) } else { None };
        if quiet && own.is_none() && !speaking {
            return Ok(None);
        }
        let mut body = self.shell_of(session, on, "patch");
        if let Some(own) = own {
            body.push(("own".into(), own));
        }
        self.push_texts(session, &chosen, speaking, &mut body);
        self.push_changed(session, on, changed, &said.whole, &mut body);
        Ok(Some(rec(body)))
    }

    // Whether a frame says of a window, besides its values, what the last one did, a value it set and was not told was
    // taken being news; the next is held to what this one says.
    fn says_beside(&mut self, session: &str) -> bool {
        if self.is_said_beside(session) {
            return true;
        }
        let (open, forgotten) = (self.open_list(session), self.caller_forgotten(session));
        let scroll = self.st.sessions.get(session).map(|state| state.scroll.clone()).unwrap_or_default();
        if let Some(held) = self.surf.held.get_mut(session) {
            held.beside = Some(Beside { open, forgotten, scroll, starts: held.starts.clone() });
        }
        false
    }

    // Whether a frame would say of a window, besides its values, what the last one did.
    fn is_said_beside(&self, session: &str) -> bool {
        let (Some(held), Some(state)) = (self.surf.held.get(session), self.st.sessions.get(session)) else {
            return false;
        };
        held.set.is_none_or(|set| !set.awaited)
            && held.beside.as_ref().is_some_and(|said| {
                said.scroll == state.scroll
                    && said.starts == held.starts
                    && said.forgotten == self.caller_forgotten(session)
                    && said.open == self.open_list(session)
            })
    }

    // The window was sent every change up to now, by a commit and without one.
    fn told_all(&mut self, session: &str) {
        let count = self.surf.moved.count;
        self.held(session).heard = count;
        let seq = self.st.seq;
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.cursor = seq;
        }
    }

    // The patch worked out for a window that holds what this one does of all it says, when there is one: the window holds
    // after it what that one did.
    fn shared_with(&mut self, session: &str, key: &str, names: &Names) -> Option<Arc<Shared>> {
        let held = self.surf.held.get_mut(session)?;
        let found = self.surf.shared.get(key)?.iter().find(|patch| {
            (Arc::ptr_eq(&patch.names, names) || patch.names == *names)
                && patch.before.iter().all(|(name, rows)| same_rows(held.seen.get(name), rows.as_ref()))
        })?;
        for (name, rows) in &found.after {
            held.seen.insert(name.clone(), rows.clone());
        }
        let patch = found.clone();
        self.put_at(session, patch.drawn.iter(), false);
        Some(patch)
    }

    // Whether the texts of a window's languages are new to it.
    fn is_spoken_to_anew(&self, session: &str, chosen: &[(String, String)]) -> bool {
        !self.prog.texts.is_empty()
            && self.st.sessions.get(session).and_then(|state| state.said.as_deref()) != Some(said_of(chosen).as_str())
    }

    // The texts of the languages chosen, and the language, when they are new to the window.
    fn push_texts(
        &mut self,
        session: &str,
        chosen: &[(String, String)],
        anew: bool,
        body: &mut Vec<(Arc<str>, Value)>,
    ) {
        if !anew || self.prog.texts.is_empty() {
            return;
        }
        body.push(("texts".into(), self.texts_value(chosen)));
        if let Some((_, language)) = chosen.first() {
            body.push(("language".into(), Value::text(language.as_str())));
        }
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.said = Some(said_of(chosen));
        }
    }

    // Every value of a screen, as a window may see it.
    fn shown_values(&self, session: &str, on: &On, env: &Env) -> Changes {
        let c = self.c.clone();
        let viewer = self.st.sessions.get(session).map(|state| state.id.clone());
        env.each(&c)
            .filter_map(|(name, value)| Some((name.into(), self.shown_value(on, name, value, viewer.as_ref())?)))
            .collect()
    }

    // The window is sent its screen whole, and holds that alone: what its own change did is in it.
    fn hold_all(&mut self, session: &str, on: &On, env: &Env, drawn: &Worked, shown: &Changes) {
        let c = self.c.clone();
        let mut seen: Map<Arc<str>, Rows> =
            drawn_rows(&c, on, env, drawn).map(|(draw, rows)| (draw.name.clone(), rows)).collect();
        let tables = shown.iter().filter(|(name, value)| self.is_table(name, value));
        let totals = c.window.screens.get(&on.name).into_iter().flat_map(|screen| &screen.totals);
        let totals = totals.filter_map(|total| Some((&total.name, env.get(&c, &total.name)?)));
        let whole = tables.map(|(name, value)| (name, value)).chain(totals);
        seen.extend(whole.map(|(name, value)| (name.clone(), one_table(name.clone(), value.clone()))));
        // Where it moved rows of an argument it does not draw is said of nothing. Where it moved the rows of a flow on
        // another screen stays, for when it comes back to it.
        let drawn = |name: &str| seen.get(draw_name(name)).is_some_and(|rows| rows.contains_key(name));
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.scroll.retain(|name, _| !name.contains('=') || drawn(name));
        }
        let held = self.held(session);
        held.starts.retain(|name, _| drawn(name));
        held.seen = seen;
        held.again.clear();
        held.extra.clear();
        self.told_all(session);
        self.placed(session);
    }

    // What a screen sent whole says besides: where the window is, its values, and what it is drawn with.
    fn push_whole(&mut self, session: &str, on: &On, shown: Changes, body: &mut Vec<(Arc<str>, Value)>) {
        // Under `skelpy dev` the window checks its page and says what fails.
        if self.dev.audits {
            body.push(("audit".into(), Value::Bool(true)));
        }
        // Where the window is, for the browser to show and keep in its history.
        body.push(("path".into(), Value::text(self.place_of(session).as_str())));
        body.push(("env".into(), rec(shown)));
        // What the window says of its own is in the language of the program, when no texts give it another.
        if self.prog.texts.is_empty()
            && let Some(language) = &self.prog.language
        {
            body.push(("language".into(), Value::text(language.as_str())));
        }
        // The names the window sets and gives again when it connects again.
        if let Some(names) = self.prog.windows.get(&on.name).filter(|names| !names.is_empty()) {
            body.push(("keeps".into(), Value::List(names.keys().map(Value::text).collect())));
            let told = self.c.window.screens.get(&on.name).map_or(&[][..], |screen| screen.told.as_slice());
            if !told.is_empty() {
                body.push(("tells".into(), Value::List(told.iter().map(|name| Value::text(&**name)).collect())));
            }
        }
        // A window that has the module of the screen draws from it.
        if !self.surf.held.get(session).is_some_and(|held| held.modules) {
            let with = self.surf.drawn_with.entry(on.name.clone()).or_insert_with(|| drawn_with(on));
            body.extend(with.iter().cloned());
        }
    }

    // The draws and totals a window's patch works out: those the change it is sent reached, and those its own did.
    fn wanted(&self, session: &str, on: &On, names: &[Arc<str>]) -> Wanted {
        let again: &[Again] = self.surf.held.get(session).map_or(&[], |held| held.again.as_slice());
        let c = &self.c;
        let Some(screen) = c.window.screens.get(&on.name) else {
            return Wanted { draws: Some(Vec::new()), totals: Some(Vec::new()), worked: Vec::new() };
        };
        let draws = reached(&screen.draws, &|draw| {
            draw_changed(c, draw, names) || again.iter().any(|one| *draw.name == *draw_name(&one.name))
        });
        // What it scrolled to, worked out then, unless the change it is sent reached its rows since.
        let still = |name: &str| {
            !flow::reaches(
                &screen.draws,
                screen.draws.iter().position(|draw| *draw.name == *draw_name(name)).unwrap_or(0),
                &|draw| draw_changed(c, draw, names),
            )
        };
        let worked = again
            .iter()
            .filter_map(|one| Some((one.name.clone(), one.worked.clone()?)))
            .filter(|(name, _)| still(name))
            .collect();
        let mut totals = Vec::new();
        for total in &screen.totals {
            if total_changed(&self.c, total, names) || again.iter().any(|one| one.name == total.name) {
                totals.push(total.name.clone());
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
            put(&mut self.held(session).extra, &name, value);
        }
        let c = self.c.clone();
        let mut reached: Vec<Again> = Vec::new();
        if let Some(screen) = c.window.screens.get(&on.name) {
            for (at, draw) in screen.draws.iter().enumerate() {
                if flow::reaches(&screen.draws, at, &|draw| draw_changed(&c, draw, &names)) {
                    reached.push(Again { name: draw.name.clone(), worked: None });
                }
            }
            for total in &screen.totals {
                if total_changed(&c, total, &names) {
                    reached.push(Again { name: total.name.clone(), worked: None });
                }
            }
        }
        let mut changed: Vec<Arc<str>> = self.held(session).extra.iter().map(|(name, _)| name.clone()).collect();
        changed.extend(reached.iter().map(|one| one.name.clone()));
        self.publish_again(session, reached);
        self.note_changed("", &changed);
    }

    /// What the last change changed, said in the shell of the patches.
    pub(crate) fn note_session(&mut self, effect: &str) {
        let names = self.surf.last_changed.clone();
        self.note_changed(effect, &names);
    }

    /// The last event, which the clock made, as the change the windows are told of next: the names it changed, and
    /// under `skelpy dev` its name and what it costs. No person called it, and no value from before it is said.
    pub(crate) fn note_clock_event(&mut self, changed: Vec<Arc<str>>) {
        self.surf.changed(changed, self.carrying);
        self.surf.cause_caller = None;
        self.surf.cause_before = Vec::new();
        let Some(event) = self.st.log.last() else { return };
        if self.dev.causes {
            self.surf.last_patch_bytes = codec::size(&event.writes).unwrap_or(0);
        }
        let name = event.name.clone();
        self.note_session(&name);
    }

    // What a change changed, said in the shell of the patches: the names that are no flow and no collection, the flows,
    // and the flows whose rows it reached.
    fn note_changed(&mut self, effect: &str, names: &[Arc<str>]) {
        if !self.dev.causes {
            return;
        }
        let c = self.c.clone();
        let is_flow = |name: &str| self.prog.flows.contains(flow_of(name));
        let collection = |name: &str| c.shared_at.get(name).is_some_and(|at| c.collection[*at]);
        let (mut fields, mut flows): (Vec<Arc<str>>, Vec<Arc<str>>) = (Vec::new(), Vec::new());
        for name in names {
            if is_flow(name) {
                flows.push(flow_of(name).into());
            } else if !collection(name) && !fields.contains(name) {
                fields.push(name.clone());
            }
        }
        flows.dedup();
        for flow in &c.window.flows {
            if flow::flow_changed(flow, names) && !flows.contains(&flow.name) {
                flows.push(flow.name.clone());
            }
        }
        self.surf.last_fields = fields;
        self.surf.last_flows = flows;
        self.surf.last_effect = effect.into();
        self.surf.shell = None;
    }

    /// The values a window set up to a turn, as the window counts them, came before what it said now: its next frame says
    /// so, and there is one for that alone when the window awaits it. Of those it does not tell, `untold`, what the
    /// program set before and the window was not told yet is older than what the window holds.
    pub fn taken(&mut self, session: &str, turn: i64, untold: &[Value], awaited: bool) {
        let held = self.held(session);
        held.extra.retain(|(name, _)| !untold.iter().any(|one| matches!(one, Value::Text(one) if **one == **name)));
        let awaited = awaited || held.set.is_some_and(|set| set.awaited);
        held.set = Some(Taken { turn, awaited });
    }

    // Whether a window is a guest's: in an organisation its person is not a member of.
    fn is_guest(&self, session: &str) -> bool {
        self.st.sessions.get(session).is_some_and(|state| self.is_outsider(state.tenant.as_ref(), &state.id))
    }

    fn is_outsider(&self, tenant: Option<&Value>, person: &Value) -> bool {
        self.prog.tenant.is_some() && tenant.is_some_and(|org| !self.is_member_seen(org, person))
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
        let scrolls: Changes =
            moved.iter().map(|(name, asked)| at(name, starts.get(name).copied().unwrap_or(*asked))).collect();
        if !scrolls.is_empty() {
            body.push(("scrolls".into(), rec(scrolls)));
        }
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
        let Some(state) = self.st.sessions.get(session) else { return String::new() };
        state.scroll.iter().map(|(name, at)| format!("{name}={at}")).collect::<Vec<_>>().join(",")
    }

    fn shell(&mut self) -> Shell {
        if self.surf.on
            && let Some(shell) = &self.surf.shell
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
        };
        self.surf.shell = Some(shell.clone());
        shell
    }

    // What every frame of a screen says besides its values. A frame leaves out what there is nothing of: the effects
    // of the window's person that are open, that the person was forgotten, where the window moved its flows, which
    // of its values the server reads, and what changed. A window reads a frame that says nothing of one as none of it,
    // so a patch of nothing is its kind, its screen, and how far the log is.
    fn shell_of(&mut self, session: &str, on: &On, kind: &str) -> Vec<(Arc<str>, Value)> {
        let state = self.st.sessions.get(session);
        let mut body: Vec<(Arc<str>, Value)> = vec![
            ("k".into(), Value::text(kind)),
            ("screen".into(), Value::text(&*on.name)),
            ("seq".into(), Value::Int(state.map_or(0, |state| state.cursor))),
        ];
        let open = self.open_list(session);
        if !open.items().is_empty() {
            body.push(("open".into(), open));
        }
        if self.caller_forgotten(session) {
            body.push(("forgotten".into(), Value::Bool(true)));
        }
        if self.dev.causes {
            let shell = self.shell();
            body.extend([
                ("bytes".into(), shell.bytes),
                ("slow".into(), shell.slow),
                ("fields".into(), shell.fields),
                ("flows".into(), shell.flows),
                ("effects".into(), shell.effects),
            ]);
        }
        if let Some(set) = self.surf.held.get_mut(session).and_then(|held| held.set.take()) {
            body.push(("set".into(), Value::Int(set.turn)));
        }
        self.push_places(session, &mut body);
        body
    }

    // What a patch changed, with why it came under `skelpy dev`.
    fn push_changed(
        &self,
        session: &str,
        on: &On,
        changed: Value,
        whole: &[Arc<str>],
        body: &mut Vec<(Arc<str>, Value)>,
    ) {
        if let Some(by) = self.caused_by(session) {
            body.push(("cause".into(), self.cause_of(session, on, &by, &changed)));
        }
        if !whole.is_empty() {
            body.push(("whole".into(), texts(whole)));
        }
        if !matches!(&changed, Value::Rec(changed) if changed.is_empty()) {
            body.push(("changed".into(), changed));
        }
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
                for (key, was, now) in entries(&patch).take(CAUSES) {
                    let side = |held: Option<&Value>| held.cloned().unwrap_or_default();
                    let entry = Value::text(format!("{name}[{}]", key.show()));
                    said.push(record(vec![("name", entry), ("before", side(was)), ("after", side(now))]));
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

    // A patch windows share, as one of them is sent it: the same for those that are told the rest the same, which is
    // all a frame says beside what changed. The patch of nothing is one for every screen, so the screen is of the rest.
    fn envelope(&mut self, session: &str, on: &On, patch: &Shared) -> Value {
        let by = self.caused_by(session).unwrap_or_default();
        let open: Vec<String> = self.open_list(session).items().iter().map(Value::show).collect();
        let held = self.surf.held.get(session);
        let set = held.and_then(|held| held.set).map(|set| set.turn);
        let starts = held.map(|held| &held.starts).filter(|starts| !starts.is_empty());
        let rest = format!(
            "{}\0{}\0{set:?}\0{}\0{}\0{}\0{by}",
            on.name,
            self.scroll_key(session),
            starts.map(|starts| format!("{starts:?}")).unwrap_or_default(),
            open.join(","),
            u8::from(self.caller_forgotten(session)),
        );
        let key = (patch.number, rest);
        if let Some(hit) = self.surf.envelopes.get(&key) {
            let hit = hit.clone();
            self.held(session).set = None;
            return hit;
        }
        let mut body = self.shell_of(session, on, "patch");
        self.push_changed(session, on, patch.changed.clone(), &patch.whole, &mut body);
        let value = rec(body);
        self.surf.envelopes.insert(key, value.clone());
        value
    }

    // Whether a patch says or reads what a window works out of its presence.
    fn needs_presence(&self, on: &On, names: &[Arc<str>], wanted: &Wanted) -> bool {
        let Some(screen) = self.c.window.screens.get(&on.name) else { return false };
        let presence = |name: &str| name == "presence" || screen.presence.iter().any(|one| *one.name == *name);
        names.iter().any(|name| presence(name))
            || screen.draws.iter().enumerate().any(|(at, draw)| wanted.draw(at) && self.reads_presence(on, draw))
            || screen.totals.iter().any(|total| {
                let read = &self.c.window.flows[total.flow].names;
                wanted.total(&total.name) && read.iter().chain(&total.reads).any(|name| presence(name))
            })
    }

    // Whether what a change of these names is worked out from is the same for every window of the screen that moved the
    // same rows to the same place: its rows read nothing of who is looking.
    fn same_for_all(&self, on: &On, names: &[Arc<str>]) -> bool {
        let Some(screen) = self.c.window.screens.get(&on.name) else { return true };
        let changed = |draw: &flow::DrawCode| draw_changed(&self.c, draw, names);
        if (0..screen.draws.len()).any(|at| !screen.draws[at].same && flow::reaches(&screen.draws, at, &changed)) {
            return false;
        }
        // A total is the same for every window when its rows are, and it reads nothing of the window.
        !screen.totals.iter().any(|total| {
            let same = flow::same_for_all(&self.c.window.flows[total.flow]) && total.reads.is_empty();
            !same && total_changed(&self.c, total, names)
        })
    }

    // What a patch says to a window: what it set of its own; of the names that changed, the program's state it reads and
    // its presence; its flows whose rows changed or its own change reached, each as a delta from what it holds, none for
    // the rows of an argument it draws no more; and its totals.
    fn changes_for(&mut self, session: &str, on: &On, env: &Env, names: &[Arc<str>], drawn: &Worked) -> Said {
        let held = self.held(session);
        let (own, again) = (std::mem::take(&mut held.extra), std::mem::take(&mut held.again));
        let mut said = Said { changed: own, ..Said::default() };
        let c = self.c.clone();
        let viewer = self.st.sessions.get(session).map(|state| state.id.clone());
        for name in names {
            // What changed for every window is the program's state, and presence, which each window works out as its own.
            // A value a window keeps, and a flow, are its own, and never taken from what another window changed.
            if &**name != "presence" && !self.prog.shared.contains(name) && !self.has_presence(session, name) {
                continue;
            }
            let Some(value) = env.get(&c, name) else { continue };
            let Some(shown) = self.shown_value(on, name, value, viewer.as_ref()) else { continue };
            if self.is_table(name, &shown) {
                self.hold(session, name, &one_table(name.clone(), shown), false, &mut said);
            } else {
                put(&mut said.changed, name, shown);
            }
        }
        for (draw, rows) in drawn_rows(&c, on, env, drawn) {
            self.hold(session, &draw.name, &rows, !draw.by.is_empty(), &mut said);
        }
        for total in c.window.screens.get(&on.name).into_iter().flat_map(|screen| &screen.totals) {
            if total_changed(&c, total, names) || again.iter().any(|one| one.name == total.name) {
                self.hold_total(session, &total.name, env.get(&c, &total.name).cloned().unwrap_or_default(), &mut said);
            }
        }
        said
    }

    // The rows of a draw, or a table, a window holds from now on, and what it is sent of them: each whole when it holds
    // none of it yet, else what changed of it, and none for the rows of an argument it draws no more, with where they
    // started. Of a draw with rows for each value of an argument, `each`, that it is not known to hold any of, it is
    // told that these are all.
    fn hold(&mut self, session: &str, name: &Arc<str>, rows: &Rows, each: bool, said: &mut Said) {
        let before = self.held(session).seen.insert(name.clone(), rows.clone());
        for (one, value) in rows.iter() {
            let sent = match before.as_ref().and_then(|before| before.get(one)) {
                Some(held) => self.delta(one, held, value),
                None => Some(value.clone()),
            };
            said.changed.extend(sent.map(|sent| (one.clone(), sent)));
        }
        let gone = before.iter().flat_map(|before| before.keys()).filter(|one| !rows.contains_key(*one));
        said.changed.extend(gone.map(|one| (one.clone(), Value::None)));
        if each {
            if before.is_none() {
                said.whole.push(name.clone());
            }
            let kept = |one: &Arc<str>| draw_name(one) != &**name || rows.contains_key(one);
            self.held(session).starts.retain(|one, _| kept(one));
            if let Some(state) = self.st.sessions.get_mut(session) {
                state.scroll.retain(|one, _| kept(one));
            }
        }
        said.before.push((name.clone(), before));
    }

    // The total a window holds from now on, which it is sent when it is another than the one it holds: most commits that
    // reach the rows it counts, as those of other people, leave it as it was.
    fn hold_total(&mut self, session: &str, name: &Arc<str>, value: Value, said: &mut Said) {
        let before = self.held(session).seen.insert(name.clone(), one_table(name.clone(), value.clone()));
        if before.as_ref().and_then(|before| before.get(name)) != Some(&value) {
            put(&mut said.changed, name, value);
        }
        said.before.push((name.clone(), before));
    }

    // Whether a value is a map or a set of the program's state, which a window that holds it is sent by what changed.
    fn is_table(&self, name: &str, value: &Value) -> bool {
        value.is_table() && self.c.shared_at.contains_key(name)
    }

    // What changed from the rows, the map, or the set a window holds to those it is to hold, worked out once for the
    // windows of this change that held the same and are to hold the same; nothing when they are the same.
    fn delta(&mut self, name: &Arc<str>, held: &Value, value: &Value) -> Option<Value> {
        if same_value(held, value) {
            return None;
        }
        let cached =
            self.surf.deltas.iter().find(|(known, before, asked, _)| {
                known == name && same_value(held, before) && same_value(asked, value)
            });
        let delta = if let Some((_, _, _, delta)) = cached {
            delta.clone()
        } else {
            let entries = entry_delta(held, value);
            // The page of a program carries what reads this only when the program says a window may be sent it.
            debug_assert!(
                if entries.is_some() { self.prog.shows_a_table() } else { self.prog.shows_rows() },
                "a window is sent what changed of {name}, which the program is not known to show"
            );
            let delta = entries.unwrap_or_else(|| row_delta(Some(held), value));
            if self.surf.on {
                if self.surf.deltas.len() >= DELTAS {
                    self.surf.deltas.remove(0);
                }
                self.surf.deltas.push((name.clone(), held.clone(), value.clone(), delta.clone()));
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
        let is_flow = self.prog.flows.contains(name);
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
        // During a call, what it wrote so far; and on a node of a cluster, what the node holds with the copy of what the
        // others hold, which may be a moment old.
        let shared = (0..self.st.shared.len()).map(|at| self.st.drafted_value(at)).collect();
        let mut env = Env { shared, vars: Map::default() };
        let state = self.st.sessions.get(session).cloned();
        let standing = match &state {
            Some(state) => {
                Standing { screen: &on.name, args: &state.args, person: &state.id, tenant: state.tenant.as_ref() }
            }
            None => Standing { screen: &on.name, args: &[], person: &Value::None, tenant: None },
        };
        self.stand(&mut env, &standing);
        let screen = c.window.screens.get(&on.name);
        if let (Some(kept_by), Some(org), Some(screen)) = (prog.tenant.as_ref(), standing.tenant, screen) {
            for name in &screen.condition_reads {
                if let Some(value) = env.get(&c, name).cloned()
                    && kept(kept_by, name)
                {
                    env.set(name, view_of(by_field(kept_by, name), &value, &Place::Inside(org.clone())));
                }
            }
        }
        let keeps = |name: &str| {
            let mut kept = state.iter().flat_map(|state| state.locals.iter().chain(&state.presence));
            kept.any(|(held, _)| **held == *name)
        };
        // A name that the window does not keep yet, as one a new version of the program added, starts now.
        let new =
            screen.is_some_and(|screen| screen.locals.iter().chain(&screen.presence).any(|one| !keeps(&one.name)));
        let starts = if new { self.starts_at(&standing)? } else { Default::default() };
        for (name, value) in starts.0.iter().chain(&starts.1) {
            env.set(name, value.clone());
        }
        for (name, value) in state.iter().flat_map(|state| state.locals.iter().chain(&state.presence)) {
            env.set(name, value.clone());
        }
        let own: Changes = screen
            .iter()
            .flat_map(|screen| &screen.presence)
            .filter_map(|one| Some((one.name.clone(), env.get(&c, &one.name)?.clone())))
            .collect();
        if with_presence {
            for (name, value) in self.presence_of(session, on, own)? {
                env.set(&name, value);
            }
        }
        Ok(env)
    }

    // What a window reads beside the shared state and what it keeps: its person, its organisation, which its flows read
    // the rows of, and the arguments of its screen.
    fn stand(&self, env: &mut Env, at: &Standing) {
        env.set("caller", at.person.clone());
        if self.prog.tenant.is_some() {
            env.set("tenant", at.tenant.cloned().unwrap_or(Value::None));
        }
        // Inside an organisation, anyone is anyone who belongs to it: a guest's window reads it false.
        if self.is_outsider(at.tenant, at.person) {
            env.set("anyone", Value::Bool(false));
        }
        for (place, param) in self.prog.screen(at.screen).iter().flat_map(|screen| &screen.params).enumerate() {
            env.set(&param.name, at.args.get(place).cloned().unwrap_or(Value::None));
        }
    }

    /// What a screen keeps for a window that comes to it, each `local` and each `presence` as the screen starts it: worked
    /// out one after the other from what the window is sent, so of a person's value only what that person's window reads.
    ///
    /// # Errors
    /// When a start stops.
    pub(crate) fn starts_at(&mut self, at: &Standing) -> Result<(Changes, Changes), Thrown> {
        let c = self.c.clone();
        let Some(screen) = c.window.screens.get(at.screen) else { return Ok(Default::default()) };
        if screen.locals.is_empty() && screen.presence.is_empty() {
            return Ok(Default::default());
        }
        let mut env = Env { shared: vec![Value::None; self.st.shared.len()], vars: Map::default() };
        for one in &screen.starts_read {
            env.shared[*one] = for_viewer(self.st.drafted_value(*one), Some(at.person));
        }
        self.stand(&mut env, at);
        let mut start = |kept: &[Start]| -> Result<Changes, Thrown> {
            let mut out = Vec::with_capacity(kept.len());
            for one in kept {
                let value = self.window_run(one.func, &env)?;
                env.set(&one.name, value.clone());
                out.push((one.name.clone(), value));
            }
            Ok(out)
        };
        Ok((start(&screen.locals)?, start(&screen.presence)?))
    }

    fn window_run(&mut self, func: usize, env: &Env) -> Result<Value, Thrown> {
        let c = self.c.clone();
        let prog = self.prog.clone();
        let mut working = std::mem::take(&mut self.surf.working);
        let value = flow::Reader::new(&mut working, &prog, &c).run(func, Vec::new(), &Scope { c: &c, env, over: &[] });
        self.surf.working = working;
        value.map_err(Thrown::from)
    }

    // Each flow the screen reads, as this window may see it, and each total.
    fn apply_flows(&mut self, env: &mut Env, on: &On, session: &str, wanted: &Wanted) -> Result<Worked, Thrown> {
        let c = self.c.clone();
        let prog = self.prog.clone();
        let mut out = Worked::new();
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
        let mut working = std::mem::take(&mut self.surf.working);
        let mut r = flow::Reader::new(&mut working, &prog, &c);
        let result = (|| -> Result<(), Thrown> {
            for (at, draw) in screen.draws.iter().enumerate().filter(|(at, _)| wanted.draw(*at)) {
                let flow = &c.window.flows[draw.flow];
                let mut rows: Vec<Drawn> = Vec::new();
                r.next();
                for (name, args) in flow::given(&mut r, &screen.draws, at, env).map_err(Thrown::from)? {
                    let asked = state.as_ref().and_then(|state| state.scroll.get(&name).copied());
                    if let Some((_, worked)) = wanted.worked.iter().find(|(held, _)| *held == name) {
                        env.set(&name, worked.clone());
                        let start = self.surf.held.get(session).and_then(|held| held.starts.get(&name).copied());
                        rows.push(Drawn { name, start: start.unwrap_or(0), last: start.is_some() && asked.is_none() });
                        continue;
                    }
                    if shut(flow) {
                        env.set(&name, Value::List(Vec::new().into()));
                        rows.push(Drawn { name, start: 0, last: false });
                        continue;
                    }
                    let params = flow.decl.params.iter().map(|param| Arc::from(param.name.as_str()));
                    let over: Vec<(Arc<str>, Value)> = params.zip(args).chain(identities.iter().cloned()).collect();
                    let (value, start, personal) = self.window_of(&mut r, draw.flow, flow, env, &over, asked)?;
                    env.set(&name, if personal { for_viewer(value, viewer.as_ref()) } else { value });
                    let last = flow.decl.from_end && asked.is_none_or(|asked| asked > start);
                    rows.push(Drawn { name, start, last });
                }
                out.push((at, rows));
            }
            for total in &screen.totals {
                if !wanted.total(&total.name) {
                    continue;
                }
                let none = shut(&c.window.flows[total.flow]);
                r.next();
                let value = self.surf.totals.of(&mut r, total, env, &identities, none).map_err(Thrown::from)?;
                env.set(&total.name, value);
            }
            Ok(())
        })();
        self.surf.working = working;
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
        let mut shown = if apart { None } else { Some(self.surf.shown.entry(at).or_default()) };
        let key = flow::window_key(r.prog, r.c, at, flow, env, over, offset);
        if self.surf.on
            && let Some(shared) = key.as_ref().and_then(|key| self.surf.windows.get(key))
        {
            return Ok(shared.clone());
        }
        let planned = rows::planned(r, flow, env, over);
        let mut work = |r: &mut flow::Reader| -> Result<_, Thrown> {
            let mut among = rows::among(r, flow, env, over, planned.as_ref())?;
            among.key = key.as_ref();
            Ok(flow::window(r, flow, env, over, offset, &among, shown.as_deref_mut())?)
        };
        let Some(key) = &key else { return work(r) };
        let source = |c: &Compiled| if apart { None } else { rows::source(c, flow, env, planned.as_ref()) };
        let from = source(r.c);
        let kept = self.surf.lasting.get(key).filter(|kept| from.as_ref() == Some(&kept.from));
        let worked = if let Some(kept) = kept {
            (kept.value.clone(), kept.start, kept.personal)
        } else {
            let worked = work(r)?;
            // The rows were asked for by the window, so a collection that is long enough has its index now.
            if let Some(from) = source(r.c) {
                if self.surf.lasting.len() >= LASTING {
                    self.surf.lasting.clear();
                }
                let (value, start, personal) = worked.clone();
                self.surf.lasting.insert(key.clone(), Lasting { value, start, personal, from });
            }
            worked
        };
        if self.surf.on {
            self.surf.windows.insert(key.clone(), worked.clone());
        }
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
        let across =
            self.c.window.screens.get(&on.name).is_some_and(|screen| screen.presence.iter().any(|one| one.across));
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
            return Ok(self.prog.tenant.is_none()
                || state.tenant.as_ref().is_some_and(|org| self.is_member_seen(org, &state.id)));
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
        for Start { name, across: wide, .. } in screen.map_or(&[][..], |screen| &screen.presence) {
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

    /// What a screen is, as a window draws it, `GET /screens/<screen>.bin`.
    #[must_use]
    pub fn screen_payload(&self, name: &str) -> Value {
        let on = On { name: name.into(), prog: self.prog.clone() };
        let mut body = vec![("k".into(), Value::text("screen")), ("screen".into(), Value::text(name))];
        body.extend(drawn_with(&on));
        rec(body)
    }

    // A screen's local `language` that starts as an empty text says the language that the window's texts are in, so that
    // what chooses another shows the one in use.
    pub(crate) fn says_language(&mut self, session: &str) {
        let Some((_, used)) = self.languages_of(session).into_iter().next() else { return };
        let Some(state) = self.st.sessions.get_mut(session) else { return };
        let Some(name) = self.c.window.screens.get(&state.screen).and_then(|screen| screen.language.as_ref()) else {
            return;
        };
        if let Some((_, value)) = state.locals.iter_mut().find(|(held, _)| held == name)
            && matches!(value, Value::Text(text) if text.is_empty())
        {
            *value = Value::text(used.as_str());
        }
    }

    // The language of each set of texts a window reads: the local `language` of its screen when it has one, then each
    // language its browser prefers, then the first file's.
    fn languages_of(&self, session: &str) -> Vec<(String, String)> {
        let state = self.st.sessions.get(session);
        let mut wanted: Vec<String> = Vec::new();
        let own = state.and_then(|state| {
            let name = self.c.window.screens.get(&state.screen)?.language.as_ref()?;
            state.locals.iter().find(|(held, _)| held == name).map(|(_, value)| value)
        });
        if let Some(Value::Text(own)) = own {
            wanted.push(own.to_lowercase());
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

// The rows worked out for each draw of a screen, as a window is to hold them.
fn drawn_rows<'c>(
    c: &'c Compiled,
    on: &On,
    env: &'c Env,
    worked: &'c Worked,
) -> impl Iterator<Item = (&'c flow::DrawCode, Rows)> {
    let draws = c.window.screens.get(&on.name).map_or(&[][..], |screen| screen.draws.as_slice());
    worked.iter().map(move |(at, rows)| {
        let held = rows.iter().filter_map(|one| Some((one.name.clone(), env.get(c, &one.name)?.clone())));
        (&draws[*at], Arc::new(held.collect()))
    })
}

// A map, a set, or a total, as a window is to hold it.
fn one_table(name: Arc<str>, value: Value) -> Rows {
    Arc::new([(name, value)].into_iter().collect())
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

    // The names the last change changed are kept each once, in the order they came. A change that goes on from the
    // one before is one change with it, and any other starts from none.
    #[test]
    fn the_names_a_change_changed_are_kept_each_once_and_with_those_of_the_change_it_goes_on_from() {
        let names = |names: &[&str]| -> Vec<Arc<str>> { names.iter().map(|name| Arc::from(*name)).collect() };
        let mut surf = Surface::default();
        surf.changed(names(&["b", "a", "b"]), false);
        assert_eq!(surf.last_changed, names(&["b", "a"]));
        surf.changed(names(&["c", "a", "c"]), true);
        assert_eq!(surf.last_changed, names(&["b", "a", "c"]));
        surf.changed(names(&["d"]), false);
        assert_eq!(surf.last_changed, names(&["d"]));
        surf.changed([], true);
        assert_eq!(surf.last_changed, names(&["d"]));
        surf.changed([], false);
        assert_eq!(surf.last_changed, names(&[]));
    }
}
