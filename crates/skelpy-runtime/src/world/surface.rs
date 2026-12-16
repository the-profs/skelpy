//! What a window is sent (docs/spec/protocols.md, "Frames"): a snapshot of its screen, its nodes and the values they
//! read, when it opens or moves, and after each change a patch of what changed for it, each value as it may see it.
//! Of the program's state a window receives what its screen reads, a collection only through its flows, and a person's
//! value sealed unless it is theirs; of its flows the rows it may see, and then what changed of them.

use super::flow::{self, Env, FLOW_CAP, Scope};
use super::forget::is_forgotten;
use super::session::Presence as WindowMode;
use super::tenant::{Place, by_field, kept, view_of};
use super::{Thrown, World};
use skelpy_core::check::effects::reachable_pures;
use skelpy_core::check::relation::reads_guests;
use skelpy_core::check::walk::free_names;
use skelpy_core::eval::machine::Machine;
use skelpy_core::log::event::record;
use skelpy_core::map::Map;
use skelpy_core::syntax::ast::{self, TextPart};
use skelpy_core::url::encode_component;
use skelpy_core::value::delta::row_delta;
use skelpy_core::value::personal::{for_viewer, holds_personal};
use skelpy_core::value::{Rec, Value, codec};
use skelpy_core::wire::{expr_value, ui_value};
use std::collections::BTreeSet;
use std::sync::Arc;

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
    Value::Rec(Arc::new(Rec::sorted(fields)))
}

fn texts(names: &[Arc<str>]) -> Value {
    Value::List(names.iter().map(|name| Value::text(&**name)).collect())
}

/// A patch worked out once for every window of a screen at the same place: what changed, the flows it sent whole, and
/// whether it holds a person's value, which one window alone receives.
struct SharedPatch {
    changed: Value,
    windows: Vec<(Arc<str>, Value)>,
    personal: bool,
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
    /// What each window was last sent of each flow, by the window and the flow.
    seen: Map<(Arc<str>, Arc<str>), Value>,
    /// The row the last window of each flow worked out starts at.
    applied: Map<Arc<str>, i64>,
    shared: Map<String, SharedPatch>,
    envelopes: Map<String, Value>,
    /// What a window is told of its own, as a layer `back` closed, by the window, in the order they came.
    extra: Vec<(Arc<str>, Changes)>,
    shell: Option<(i64, Shell)>,
    machine: Machine,
    /// The windows of flows worked out for the change being sent, by what each is worked out from: the windows that
    /// hold the same share one.
    windows: Map<flow::WindowKey, (Value, i64)>,
    /// Windows kept past a change, with the rows their plan found: a change to the rows of one organisation, or one
    /// person, leaves the windows of the others as they were.
    lasting: Map<flow::WindowKey, Lasting>,
}

/// A window kept past a change.
struct Lasting {
    value: Value,
    start: i64,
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

    /// A window wakes: it is sent what changed while it slept, or its screen whole when it was sent nothing yet.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn resume(&mut self, name: &str) -> Result<Value, Thrown> {
        self.session(name, None);
        let seq = self.st.seq;
        let Some(state) = self.st.sessions.get_mut(name) else { return self.snapshot(name, true) };
        let cursor = state.cursor;
        let behind = cursor > 0 && cursor < seq;
        state.mode = if behind { WindowMode::Late } else { WindowMode::CaughtUp };
        self.st.present.insert(name.into());
        let sent = if behind { self.reconnect(name, cursor) } else { self.snapshot(name, true) };
        if let Some(state) = self.st.sessions.get_mut(name) {
            state.mode = WindowMode::CaughtUp;
        }
        sent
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

    /// A window scrolls a flow to a row: it is sent the flow from there, whole, and keeps the row it was put at.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn set_scroll(&mut self, session: &str, flow: &str, offset: i64) -> Result<(), Thrown> {
        self.session(session, None);
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.scroll.insert(flow.into(), offset.max(0));
        }
        self.publish_session(session, Vec::new())?;
        if let Some(applied) = self.surf.applied.get(flow).copied()
            && let Some(state) = self.st.sessions.get_mut(session)
        {
            state.scroll.insert(flow.into(), applied);
        }
        Ok(())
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
        if !full
            && !speaking
            && self.surf.on
            && !guest
            && self.can_share_patch(&on)
            && let Some(changed) = self.shared_patch(session, &on)?
        {
            if let Some(state) = self.st.sessions.get_mut(session) {
                state.cursor = self.st.seq;
            }
            return Ok(self.patch_envelope(session, &on, changed));
        }
        let mut env = self.visible_env(session, &on, full || self.patch_needs_presence(&on))?;
        self.apply_flows(&mut env, &on, session)?;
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
            ("scrolls".into(), self.scrolls(session)),
            ("open".into(), self.open_list(session)),
            ("forgotten".into(), Value::Bool(self.caller_forgotten(session))),
        ];
        if speaking {
            body.push(("texts".into(), self.texts_value(&chosen)));
            if let Some(state) = self.st.sessions.get_mut(session) {
                state.said = Some(said);
            }
        }
        let viewer = state.as_ref().map(|state| state.id.clone());
        if full {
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
            for (name, value) in env.each(&c) {
                if let Some(value) = self.shown_value(&on, name, value, viewer.as_ref()) {
                    shown.push((name.into(), value));
                }
            }
            body.push(("env".into(), rec(shown)));
            body.push((
                "ui".into(),
                on.screen().map_or_else(|| Value::List(Vec::new().into()), |screen| ui_value(&screen.ui)),
            ));
            body.push(("pures".into(), self.pure_payload(&on)));
            for flow in &c.window.flows {
                if let Some(value) = env.get(&c, &flow.name) {
                    self.surf.seen.insert((session.into(), flow.name.clone()), value.clone());
                }
            }
        } else {
            let changed = rec(self.client_changes(session, &on, &env));
            if let Some(by) = self.caused_by(session) {
                body.push(("cause".into(), self.cause_of(session, &on, &by, &changed)));
            }
            body.push(("changed".into(), changed));
        }
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.cursor = self.st.seq;
        }
        Ok(rec(body))
    }

    /// What a window changed of its own, a value it keeps or where it scrolled: its flows and totals worked out again,
    /// whole, for its next patch alone. They are the window's, and never what changed for the others, which is the
    /// program's state.
    pub(crate) fn publish_session(&mut self, session: &str, own: Changes) -> Result<(), Thrown> {
        let on = self.on_screen(session);
        let mut env = self.visible_env(session, &on, true)?;
        self.apply_flows(&mut env, &on, session)?;
        let at = if let Some(at) = self.surf.extra.iter().position(|(held, _)| **held == *session) {
            at
        } else {
            self.surf.extra.push((session.into(), Vec::new()));
            self.surf.extra.len() - 1
        };
        for (name, value) in own {
            put(&mut self.surf.extra[at].1, &name, value);
        }
        let c = self.c.clone();
        for flow in &c.window.flows {
            if let Some(value) = env.get(&c, &flow.name) {
                // A flow sent whole, which the window takes in place of what it holds; the next patch is a change from it.
                self.surf.seen.insert((session.into(), flow.name.clone()), value.clone());
                put(&mut self.surf.extra[at].1, &flow.name, value.clone());
            }
        }
        for (total, _) in self.screen_totals(&on) {
            let name = self.prog.totals.values().nth(total).map(|total| total.name.clone()).unwrap_or_default();
            let value = env.get(&c, &name).cloned().unwrap_or(Value::None);
            put(&mut self.surf.extra[at].1, &name, value);
        }
        let changed = self.surf.extra[at].1.clone();
        self.note_session("", Some(&changed));
        Ok(())
    }

    /// What a change changed, said in the shell of the patches: the names that are no flow and no collection, the
    /// flows, and the flows whose rows it reached.
    pub(crate) fn note_session(&mut self, effect: &str, changes: Option<&Changes>) {
        let changes = changes.cloned().unwrap_or_else(|| self.surf.last_changed.clone());
        let c = self.c.clone();
        let is_flow = |name: &str| c.window.flow_at.contains_key(name);
        let collection = |name: &str| c.shared_at.get(name).is_some_and(|at| c.collection[*at]);
        let fields: Vec<Arc<str>> = changes
            .iter()
            .filter(|(name, _)| !is_flow(name) && !collection(name))
            .map(|(name, _)| name.clone())
            .collect();
        let mut flows: Vec<Arc<str>> =
            changes.iter().filter(|(name, _)| is_flow(name)).map(|(name, _)| name.clone()).collect();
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
        match self.surf.extra.iter_mut().find(|(held, _)| **held == *session) {
            Some((_, own)) => put(own, name, value),
            None => self.surf.extra.push((session.into(), vec![(name.into(), value)])),
        }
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

    fn scrolls(&self, session: &str) -> Value {
        let at = self.st.sessions.get(session).map(|state| state.scroll.clone()).unwrap_or_default();
        rec(at.into_iter().map(|(name, at)| (name, Value::Int(at))).collect())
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
            "{}\0{mode}\0{}\0{}\0{}\0{}",
            on.name,
            self.scroll_key(session),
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
            ("scrolls".into(), self.scrolls(session)),
            ("open".into(), open),
            ("forgotten".into(), Value::Bool(forgotten)),
        ];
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
        for flow in &self.c.window.flows {
            if !screen.calls.iter().any(|(name, _)| *name == flow.name)
                || !flow::flow_changed(flow, &self.surf.last_changed)
            {
                continue;
            }
            if flow.names.iter().any(|name| presence.iter().any(|item| **item == **name)) {
                return true;
            }
        }
        false
    }

    // Whether the patch of this change is the same for every window of the screen at the same place.
    fn can_share_patch(&self, on: &On) -> bool {
        if !self.surf.extra.is_empty() || self.patch_needs_presence(on) {
            return false;
        }
        let Some(screen) = self.c.window.screens.get(&on.name) else { return true };
        for flow in &self.c.window.flows {
            if !screen.calls.iter().any(|(name, _)| *name == flow.name)
                || !flow::flow_changed(flow, &self.surf.last_changed)
            {
                continue;
            }
            if !flow::same_for_all(flow) {
                return false;
            }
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
            let (changed, windows) = (hit.changed.clone(), hit.windows.clone());
            for (name, value) in windows {
                self.surf.seen.insert((session.into(), name), value);
            }
            return Ok(Some(changed));
        }
        let mut env = self.visible_env(session, on, false)?;
        self.apply_flows(&mut env, on, session)?;
        let changed = rec(self.client_changes(session, on, &env));
        let c = self.c.clone();
        let windows: Vec<(Arc<str>, Value)> = c
            .window
            .flows
            .iter()
            .filter_map(|flow| env.get(&c, &flow.name).map(|value| (flow.name.clone(), value.clone())))
            .collect();
        let personal = holds_personal(&changed) || windows.iter().any(|(_, value)| holds_personal(value));
        self.surf.shared.insert(key, SharedPatch { changed: changed.clone(), windows, personal });
        Ok(Some(changed))
    }

    // What changed for a window: what it set of its own, the program's state it reads, its presence, its flows by what
    // changed of their rows, and its totals.
    fn client_changes(&mut self, session: &str, on: &On, env: &Env) -> Changes {
        let own = match self.surf.extra.iter().position(|(held, _)| **held == *session) {
            Some(at) => self.surf.extra.remove(at).1,
            None => Vec::new(),
        };
        let mut changed = own.clone();
        let c = self.c.clone();
        let viewer = self.st.sessions.get(session).map(|state| state.id.clone());
        let last = self.surf.last_changed.clone();
        for (name, value) in &last {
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
            if let Some(shown) = self.shown_value(on, name, &next, viewer.as_ref()) {
                put(&mut changed, name, shown);
            }
        }
        for flow in &c.window.flows {
            if !flow::flow_changed(flow, &last) {
                continue;
            }
            let Some(value) = env.get(&c, &flow.name).cloned() else { continue };
            let key = (Arc::<str>::from(session), flow.name.clone());
            // A flow the window is sent whole already is sent whole again, as it is now.
            let sent = if own.iter().any(|(name, _)| *name == flow.name) {
                self.surf.seen.insert(key, value.clone());
                value
            } else {
                match self.surf.seen.insert(key, value.clone()) {
                    Some(before) => row_delta(Some(&before), &value),
                    None => value,
                }
            };
            put(&mut changed, &flow.name, sent);
        }
        for (at, _) in self.screen_totals(on) {
            let Some(total) = self.prog.totals.values().nth(at) else { continue };
            let Some(flow) = c.window.flow(&total.flow) else { continue };
            let read = free_names(&total.expr, &BTreeSet::new());
            if flow::flow_changed(flow, &last) || read.iter().any(|name| last.iter().any(|(held, _)| **held == **name))
            {
                put(&mut changed, &total.name, env.get(&c, &total.name).cloned().unwrap_or(Value::None));
            }
        }
        changed
    }

    // What a window receives of one name. What the window keeps and the names the screen binds go as they are. Of the
    // server's state, a flow or a shared name goes only when the screen reads it, a collection never goes (its flows
    // do), and of a shared record only the fields the screen reads. Wherever it is, a person's value reaches only that
    // person's window, and anyone else's receives it sealed.
    fn shown_value(&self, on: &On, name: &str, value: &Value, viewer: Option<&Value>) -> Option<Value> {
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
        match (fields, value) {
            (Some(fields), Value::Rec(record)) => {
                let kept: Vec<(Arc<str>, Value)> = record
                    .fields
                    .iter()
                    .filter(|(key, _)| fields.iter().any(|field| **field == **key))
                    .cloned()
                    .collect();
                Some(for_viewer(Value::Rec(Arc::new(Rec { fields: kept, ty: record.ty.clone() })), viewer))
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
        let presence = screen.map(|screen| screen.presence.clone()).unwrap_or_default();
        for (name, func, across) in &presence {
            let own = state
                .as_ref()
                .and_then(|state| state.presence.iter().find(|(held, _)| held == name).map(|(_, value)| value.clone()));
            if !with_presence {
                if !env.has(&c, name) {
                    let value = match own {
                        Some(own) => own,
                        None => self.window_run(*func, &env)?,
                    };
                    env.set(name, value);
                }
                continue;
            }
            let fallback = self.window_run(*func, &env)?;
            let shown = self.shown_presence(session, on, name, *across, own, fallback)?;
            env.set(name, shown);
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
            let list = self.presence_list(session, on)?;
            env.set("presence", list);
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
    fn apply_flows(&mut self, env: &mut Env, on: &On, session: &str) -> Result<(), Thrown> {
        let c = self.c.clone();
        let prog = self.prog.clone();
        let Some(screen) = c.window.screens.get(&on.name) else { return Ok(()) };
        let reads = prog.reads.get(&on.name);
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
            for (at, flow) in c.window.flows.iter().enumerate() {
                let args = screen.calls.iter().find(|(name, _)| *name == flow.name).map(|(_, args)| args);
                if !reads.is_some_and(|reads| reads.contains(&flow.name)) {
                    continue;
                }
                if !flow.decl.params.is_empty() && args.is_none() {
                    continue;
                }
                if shut(flow) {
                    env.set(&flow.name, Value::List(Vec::new().into()));
                    continue;
                }
                let mut over: Vec<(Arc<str>, Value)> = Vec::new();
                for (param, func) in flow.decl.params.iter().zip(args.into_iter().flatten()) {
                    let value = r.run(*func, Vec::new(), &Scope { c: &c, env, over: &[] }).map_err(Thrown::from)?;
                    over.push((param.name.as_str().into(), value));
                }
                over.extend(identities.iter().cloned());
                let offset = state.as_ref().and_then(|state| state.scroll.get(&*flow.name).copied());
                let (value, start) = self.window_of(&mut r, at, flow, env, &over, offset)?;
                self.surf.applied.insert(flow.name.clone(), start);
                env.set(&flow.name, for_viewer(value, viewer.as_ref()));
            }
            for (at, func) in &screen.totals {
                let Some(total) = prog.totals.values().nth(*at) else { continue };
                let none = c.window.flow(&total.flow).is_some_and(&shut);
                let value = flow::total(&mut r, total, *func, env, &identities, none).map_err(Thrown::from)?;
                env.set(&total.name, value);
            }
            Ok(())
        })();
        self.surf.machine = machine;
        result
    }

    // A window of a flow: shared with the windows of this change that are worked out from the same, or kept past a
    // change whose plan finds the rows it found, unless its view reads a copy or shows a field to a relation, which
    // change apart; else worked out.
    fn window_of(
        &mut self,
        r: &mut flow::Reader,
        at: usize,
        flow: &flow::FlowCode,
        env: &Env,
        over: &[(Arc<str>, Value)],
        offset: Option<i64>,
    ) -> Result<(Value, i64), Thrown> {
        let key = if self.surf.on { flow::window_key(r.prog, r.c, at, flow, env, over, offset) } else { None };
        let Some(key) = key else { return flow::window(r, flow, env, over, offset, FLOW_CAP).map_err(Thrown::from) };
        if let Some(shared) = self.surf.windows.get(&key) {
            return Ok(shared.clone());
        }
        let view = r.prog.view(&flow.decl.view);
        let apart =
            view.is_none_or(|view| !view.lookups.is_empty() || view.owned.iter().any(|owned| owned.relation.is_some()));
        let stamp = if apart { None } else { flow::plan_stamp(r, flow, env, over) };
        let kept = self.surf.lasting.get(&key).filter(|kept| stamp == Some(kept.stamp));
        let worked = if let Some(kept) = kept {
            (kept.value.clone(), kept.start)
        } else {
            let worked = flow::window(r, flow, env, over, offset, FLOW_CAP).map_err(Thrown::from)?;
            // The rows were asked for by the window, so a collection that is long enough has its index now.
            if let Some(stamp) = if apart { None } else { flow::plan_stamp(r, flow, env, over) } {
                if self.surf.lasting.len() >= LASTING {
                    self.surf.lasting.clear();
                }
                self.surf.lasting.insert(key.clone(), Lasting { value: worked.0.clone(), start: worked.1, stamp });
            }
            worked
        };
        self.surf.windows.insert(key, worked.clone());
        Ok(worked)
    }

    // The other windows that a window sees in a presence: awake, at its place, and allowed on the screen they are on.
    fn others_here(&mut self, session: &str, on: &On, across: bool) -> Result<Vec<super::session::Session>, Thrown> {
        let args = self.st.sessions.get(session).map(|state| state.args.clone()).unwrap_or_default();
        let others: Vec<(Arc<str>, super::session::Session)> = self
            .st
            .sessions
            .named()
            .filter(|(other, state)| {
                ***other != *session
                    && self.st.present.contains(&***other)
                    && *state.screen == *on.name
                    && (across || state.args == args)
            })
            .map(|(name, state)| (name.clone(), state.clone()))
            .collect();
        let mut out = Vec::new();
        for (name, state) in others {
            if self.allowed_on(&name, on, &state)? {
                out.push(state);
            }
        }
        Ok(out)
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

    fn viewer_allowed(&mut self, session: &str, on: &On) -> Result<bool, Thrown> {
        let Some(state) = self.st.sessions.get(session).cloned() else { return Ok(true) };
        self.allowed_on(session, on, &state)
    }

    // `presence` as a window reads it: how many windows are at its place, this one with them, and what each other one
    // keeps of each presence of the screen.
    fn presence_list(&mut self, session: &str, on: &On) -> Result<Value, Thrown> {
        let allowed = self.viewer_allowed(session, on)?;
        let me = i64::from(self.st.present.contains(session));
        let count =
            if allowed { me + i64::try_from(self.others_here(session, on, false)?.len()).unwrap_or(0) } else { me };
        let mut fields: Vec<(Arc<str>, Value)> = vec![("count".into(), Value::Int(count))];
        let items = self.c.window.screens.get(&on.name).map(|screen| screen.presence.clone()).unwrap_or_default();
        for (name, _, across) in items {
            let mut xs = Vec::new();
            if allowed {
                for state in self.others_here(session, on, across)? {
                    if let Some((_, value)) = state.presence.iter().find(|(held, _)| *held == name) {
                        xs.push(value.clone());
                    }
                }
            }
            fields.push((name, Value::List(xs.into())));
        }
        Ok(rec(fields))
    }

    // A presence as a window reads it: its own, and of a truth, true when any other window here holds it true.
    fn shown_presence(
        &mut self,
        session: &str,
        on: &On,
        name: &str,
        across: bool,
        own: Option<Value>,
        fallback: Value,
    ) -> Result<Value, Thrown> {
        let mine = own.unwrap_or(fallback);
        if self.st.sessions.get(session).is_some() && !self.viewer_allowed(session, on)? {
            return Ok(mine);
        }
        let Value::Bool(set) = mine else { return Ok(mine) };
        if set {
            return Ok(Value::Bool(true));
        }
        let on_any = self
            .others_here(session, on, across)?
            .iter()
            .any(|state| state.presence.iter().any(|(held, value)| **held == *name && *value == Value::Bool(true)));
        Ok(Value::Bool(on_any))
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
            for (key, parts) in table {
                let parts = parts.iter().map(|part| match part {
                    TextPart::Lit(text) => Value::text(text.as_str()),
                    TextPart::Arg(at) => Value::Int(i64::try_from(*at).unwrap_or(0)),
                });
                put(&mut out, &format!("t:{set}:{key}"), Value::List(parts.collect()));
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
            parts.push(encode_component(&arg_part(args.get(at).map(Value::reveal))));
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

// An argument as a part of an address: an Id as its 32 hex digits, a number in digits, an amount in its minor units, and
// anything else as it is shown.
fn arg_part(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Id(_)) => value.map(Value::key).unwrap_or_default(),
        Some(Value::Int(n)) => n.to_string(),
        Some(Value::Money { amount, .. }) => amount.to_string(),
        Some(other) => other.show(),
    }
}
