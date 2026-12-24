//! The windows of a world (docs/design/foundation.md, "Sessions"): each a person on a screen, with the names its
//! screen keeps for it, the screens it came from, and whether it is present. A test's windows are its people.

use super::scope::Mode;
use super::{Tell, Thrown, World};
use skelpy_core::bounds::ADDRESS_MOST;
use skelpy_core::check::walk::inner_uis;
use skelpy_core::map::Map;
use skelpy_core::syntax::ast::{ExprKind, Ui, UiKind};
use skelpy_core::value::Value;
use std::sync::Arc;

/// Whether a window is there, behind, hidden, or brought up to date after it was behind or hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presence {
    Connected,
    Late,
    Suspended,
    CaughtUp,
}

impl Presence {
    /// As a window is told it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Presence::Connected => "connected",
            Presence::Late => "late",
            Presence::Suspended => "suspended",
            Presence::CaughtUp => "caught_up",
        }
    }
}

/// A screen a window came from, which `back` returns to.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub(crate) screen: Arc<str>,
    pub(crate) args: Vec<Value>,
    pub(crate) tenant: Option<Value>,
}

/// A window.
#[derive(Clone, Debug)]
pub(crate) struct Session {
    pub(crate) id: Value,
    pub(crate) locals: Vec<(Arc<str>, Value)>,
    pub(crate) presence: Vec<(Arc<str>, Value)>,
    pub(crate) cursor: i64,
    pub(crate) screen: Arc<str>,
    pub(crate) args: Vec<Value>,
    /// The organisation the window works in, on a screen of one, in a program with a tenant.
    pub(crate) tenant: Option<Value>,
    pub(crate) stack: Vec<Place>,
    pub(crate) mode: Presence,
    /// The row of each flow the window scrolled to.
    pub(crate) scroll: std::collections::BTreeMap<Arc<str>, i64>,
    /// The languages the window's browser prefers, and the languages of the texts it was last sent, one for each set
    /// of files of texts, joined.
    pub(crate) languages: Vec<String>,
    pub(crate) said: Option<String>,
    /// The node of a cluster a window of another node is on, as that node said it, for `presence`; none for a window of
    /// this one.
    pub(crate) remote: Option<Arc<str>>,
}

/// The windows, in the order they opened, each found by its name.
#[derive(Default)]
pub(crate) struct Sessions {
    order: Vec<Option<(Arc<str>, Session)>>,
    at: Map<Arc<str>, usize>,
    // The places of the windows on each screen, in their order, so the windows a window sees beside it are found
    // without looking through those on the others.
    on: Map<Arc<str>, std::collections::BTreeSet<usize>>,
}

impl Sessions {
    pub(crate) fn get(&self, name: &str) -> Option<&Session> {
        let at = *self.at.get(name)?;
        self.order[at].as_ref().map(|(_, session)| session)
    }

    pub(crate) fn get_mut(&mut self, name: &str) -> Option<&mut Session> {
        let at = *self.at.get(name)?;
        self.order[at].as_mut().map(|(_, session)| session)
    }

    fn insert(&mut self, name: Arc<str>, session: Session) {
        self.at.insert(name.clone(), self.order.len());
        self.on.entry(session.screen.clone()).or_default().insert(self.order.len());
        self.order.push(Some((name, session)));
    }

    /// A window on another screen, which is where the screen of one is changed.
    fn moved(&mut self, name: &str, screen: &str) {
        let Some(at) = self.at.get(name).copied() else { return };
        let Some((_, session)) = self.order[at].as_mut() else { return };
        if *session.screen == *screen {
            return;
        }
        let was = std::mem::replace(&mut session.screen, screen.into());
        self.left(&was, at);
        self.on.entry(screen.into()).or_default().insert(at);
    }

    fn left(&mut self, screen: &str, at: usize) {
        if let Some(places) = self.on.get_mut(screen) {
            places.remove(&at);
            if places.is_empty() {
                self.on.remove(screen);
            }
        }
    }

    /// A window put in, in place of one of its name, after the others.
    pub(crate) fn put(&mut self, name: Arc<str>, session: Session) {
        self.remove(&name);
        self.insert(name, session);
    }

    /// A window taken away.
    pub(crate) fn take(&mut self, name: &str) {
        self.remove(name);
    }

    fn remove(&mut self, name: &str) {
        let Some(at) = self.at.remove(name) else { return };
        if let Some((_, session)) = self.order[at].take() {
            self.left(&session.screen, at);
        }
        // The places of the windows that closed are given back once they are half of them.
        if self.order.len() > 16 && self.at.len() * 2 < self.order.len() {
            self.order.retain(Option::is_some);
            self.on.clear();
            for (at, (name, session)) in self.order.iter().flatten().enumerate() {
                self.at.insert(name.clone(), at);
                self.on.entry(session.screen.clone()).or_default().insert(at);
            }
        }
    }

    /// The windows, in the order they opened.
    pub(crate) fn named(&self) -> impl Iterator<Item = (&Arc<str>, &Session)> {
        self.order.iter().flatten().map(|(name, session)| (name, session))
    }

    /// The windows on a screen, in the order they opened.
    pub(crate) fn on_screen(&self, screen: &str) -> impl Iterator<Item = (&Arc<str>, &Session)> {
        let places = self.on.get(screen).into_iter().flatten();
        places.filter_map(|at| self.order[*at].as_ref()).map(|(name, session)| (name, session))
    }

    /// The window opened last on this node, which a test's line without `as` is: a window of another node is not one.
    pub(crate) fn last(&self) -> Option<&Arc<str>> {
        self.order.iter().rev().flatten().filter(|(_, session)| session.remote.is_none()).map(|(name, _)| name).next()
    }
}

impl World {
    /// The window of a name, opened on the first screen when it is new; `id` is the person it is, when known.
    pub fn session(&mut self, name: &str, id: Option<Value>) -> Value {
        // On a node of a test on many nodes, a person is the same on every node.
        let id = id.or_else(|| self.person(name));
        let made = self.window(name, id);
        self.note_person(name, &made);
        made
    }

    fn window(&mut self, name: &str, id: Option<Value>) -> Value {
        let window = !self.caller_only(name);
        if let Some(session) = self.st.sessions.get_mut(name) {
            if let Some(id) = id {
                session.id = id;
            }
            let suspended = session.mode == Presence::Suspended;
            let id = session.id.clone();
            if window && !suspended {
                self.st.present.insert(name.into());
            }
            return id;
        }
        let home = self.c.screens.first().map_or_else(|| Arc::from(""), |screen| screen.name.clone());
        let (locals, presence) = self.surface_of(&home);
        let id = id.unwrap_or_else(|| self.new_id());
        let session = Session {
            id: id.clone(),
            locals,
            presence,
            cursor: 0,
            screen: home,
            args: Vec::new(),
            tenant: None,
            stack: Vec::new(),
            mode: Presence::Connected,
            scroll: std::collections::BTreeMap::new(),
            languages: Vec::new(),
            said: None,
            remote: None,
        };
        let name: Arc<str> = name.into();
        self.st.sessions.insert(name.clone(), session);
        if window {
            self.st.present.insert(name);
        }
        id
    }

    // A name a call is made as that is no window: the clock, the operator, a gate, or a call another node sent.
    fn caller_only(&self, name: &str) -> bool {
        name == "clock"
            || name == "operator"
            || name.starts_with('@')
            || self.st.gates.iter().any(|(gate, _)| **gate == *name)
    }

    // What a screen keeps for a window when it comes to it: each `local` and `presence` as the screen starts it.
    #[allow(clippy::type_complexity)]
    fn surface_of(&mut self, screen: &str) -> (Vec<(Arc<str>, Value)>, Vec<(Arc<str>, Value)>) {
        let c = self.c.clone();
        let Some(code) = c.screen_at.get(screen).map(|at| &c.screens[*at]) else { return (Vec::new(), Vec::new()) };
        let mut start = |items: &[(Arc<str>, super::compile::Ex)]| -> Vec<(Arc<str>, Value)> {
            items
                .iter()
                .map(|(name, ex)| (name.clone(), self.eval(ex, &[], Mode::Window, &Value::None).unwrap_or(Value::None)))
                .collect()
        };
        let locals = start(&code.locals);
        let presence = start(&code.presence);
        (locals, presence)
    }

    /// A window that closes is gone, with what the server kept for it.
    pub fn close(&mut self, name: &str) {
        self.st.present.remove(name);
        self.st.sessions.remove(name);
        self.let_go_of(name);
    }

    /// `=` in an effect, or a window's input, changes the name on the window, when the screen it is on keeps that name:
    /// the window is sent what it set, and what its screen works out from it, and the others on its screen work out a
    /// presence for themselves.
    ///
    /// # Errors
    /// When an expression the screen reads stops.
    pub fn set_local(&mut self, session: &str, name: &str, value: Value) -> Result<(), Thrown> {
        let is_presence = self.keep_local(session, name, value.clone());
        let Some(is_presence) = is_presence else { return Ok(()) };
        // What a commit changed and the windows have not been sent yet stays, so a window that sets a value between a
        // commit and its patches loses none of them.
        if is_presence {
            super::surface::put(&mut self.surf.last_changed, name, value.clone());
            super::surface::put(
                &mut self.surf.last_changed,
                "presence",
                skelpy_core::log::event::record(vec![("count", Value::Int(0))]),
            );
            self.told_presence(session);
        }
        self.publish_session(session, vec![(name.into(), value)]);
        Ok(())
    }

    // A name a window keeps set, and whether it is a presence; none when its screen keeps no such name.
    fn keep_local(&mut self, session: &str, name: &str, value: Value) -> Option<bool> {
        if self.st.sessions.get(session).is_none() {
            self.session(session, None);
        }
        let state = self.st.sessions.get(session)?;
        let keeps = self.prog.windows.get(&state.screen).is_some_and(|names| names.contains(name));
        if !keeps {
            return None;
        }
        let state = self.st.sessions.get_mut(session)?;
        if let Some(slot) = state.presence.iter_mut().find(|(held, _)| **held == *name) {
            slot.1 = value;
            return Some(true);
        }
        if let Some(slot) = state.locals.iter_mut().find(|(held, _)| **held == *name) {
            slot.1 = value;
        } else {
            state.locals.push((name.into(), value));
        }
        Some(false)
    }

    /// The organisation a window is in: none outside any.
    pub(crate) fn tenant_of_window(&self, session: &str) -> Option<Value> {
        self.st.sessions.get(session).and_then(|state| state.tenant.clone())
    }

    // The organisation a window at a screen is in: none for a screen outside any, or of a program without a tenant;
    // an error when the screen is of one and the window names none.
    fn tenant_of(&self, screen: &str, tenant: Option<Value>) -> Result<Option<Value>, ()> {
        let outside = self.prog.screen(screen).is_some_and(|screen| screen.outside);
        if self.prog.tenant.is_none() || outside {
            return Ok(None);
        }
        tenant.map(Some).ok_or(())
    }

    /// Whether a window may be on a screen with these arguments, in an organisation: the screen's `allow`, for the
    /// window's person, reading the rows of that organisation, on a node of a cluster with the copy of the other nodes,
    /// as the window reads them. A person who is not a member of it is let in only by an `allow` that reads a relation
    /// across organisations.
    pub(crate) fn screen_allowed(
        &mut self,
        session: &str,
        screen: &str,
        args: &[Value],
        tenant: Option<Value>,
    ) -> Result<bool, Thrown> {
        let c = self.c.clone();
        let Some(code) = c.screen_at.get(screen).map(|at| &c.screens[*at]) else { return Ok(false) };
        let Ok(into) = self.tenant_of(screen, tenant) else { return Ok(false) };
        let caller = self.st.sessions.get(session).map_or(Value::None, |state| state.id.clone());
        let guest = into.as_ref().is_some_and(|org| !self.is_member_seen(org, &caller));
        let allow_expr = self.prog.screen(screen).and_then(|screen| screen.allow.as_ref());
        if guest && !skelpy_core::check::relation::reads_guests(&self.prog, allow_expr) {
            return Ok(false);
        }
        let Some(allow) = &code.allow else { return Ok(true) };
        // What was found of the names before is found again at each change of the place.
        let seeing = std::mem::replace(&mut self.st.seeing, true);
        let before = self.st.set_place(into.map(super::tenant::Place::Inside), guest);
        let held = self.eval(allow, args, Mode::Effect, &caller);
        self.st.set_place(before.0, before.1);
        self.st.seeing = seeing;
        Ok(held?.is_truthy())
    }

    /// A window goes to a screen, in an organisation or the one it is in, when its `allow` holds: the screen it was on is
    /// kept for `back` unless `push` is off.
    ///
    /// # Errors
    /// When the screen's `allow` stops.
    pub fn go(
        &mut self,
        session: &str,
        screen: &str,
        args: Vec<Value>,
        push: bool,
        tenant: Option<Value>,
    ) -> Result<bool, Thrown> {
        if !self.c.screen_at.contains_key(screen) {
            return Ok(false);
        }
        self.session(session, None);
        let tenant = tenant.or_else(|| self.st.sessions.get(session).and_then(|state| state.tenant.clone()));
        let Ok(into) = self.tenant_of(screen, tenant) else { return Ok(false) };
        if !self.screen_allowed(session, screen, &args, into.clone())? {
            return Ok(false);
        }
        // A place with an address no browser and no server on the way would carry could not be come back to.
        let address = self.path_at(screen, &args, into.as_ref()).len();
        if address > ADDRESS_MOST {
            self.server_log(format!(
                "{screen} is not opened: its address would be {address} bytes, and one is at most {ADDRESS_MOST}"
            ));
            return Ok(false);
        }
        let (locals, presence) = self.surface_of(screen);
        let Some(state) = self.st.sessions.get_mut(session) else { return Ok(false) };
        // The same screen with other arguments is another place, which `back` comes back to.
        let same = *state.screen == *screen && state.args == args && state.tenant == into;
        if push && !same {
            state.stack.push(Place {
                screen: state.screen.clone(),
                args: state.args.clone(),
                tenant: state.tenant.clone(),
            });
        }
        state.args = args;
        state.tenant = into;
        state.locals = locals;
        state.presence = presence;
        self.screen_args = state.args.clone();
        self.st.sessions.moved(session, screen);
        self.screen = screen.into();
        Ok(true)
    }

    /// Whether the screen a window is on has a dialog open, which `back` closes first.
    pub(crate) fn layer_open(&self, session: &str) -> bool {
        let Some(state) = self.st.sessions.get(session) else { return false };
        let Some(flag) = self.prog.screen(&state.screen).and_then(|screen| layer_local(&screen.ui)) else {
            return false;
        };
        state.locals.iter().any(|(name, value)| **name == *flag && value.is_truthy())
    }

    /// A window goes back: a layer that is open closes first, and then it returns to the screen it came from.
    ///
    /// # Errors
    /// When the screen's `allow` stops.
    pub fn back(&mut self, session: &str) -> Result<bool, Thrown> {
        self.session(session, None);
        let Some(state) = self.st.sessions.get(session) else { return Ok(false) };
        let flag = self.prog.screen(&state.screen).and_then(|screen| layer_local(&screen.ui));
        if let Some(flag) = flag {
            let Some(state) = self.st.sessions.get_mut(session) else { return Ok(false) };
            if let Some(slot) = state.locals.iter_mut().find(|(name, value)| **name == *flag && value.is_truthy()) {
                slot.1 = Value::Bool(false);
                // Only this window is told its layer closed.
                self.tell_own(session, &flag, Value::Bool(false));
                return Ok(true);
            }
        }
        let Some(state) = self.st.sessions.get(session) else { return Ok(false) };
        let Some(prev) = state.stack.last().cloned() else { return Ok(false) };
        if !self.screen_allowed(session, &prev.screen, &prev.args, prev.tenant.clone())? {
            return Ok(false);
        }
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.stack.pop();
        }
        self.go(session, &prev.screen, prev.args, false, prev.tenant)
    }

    // What the windows were told by a call that committed, from the first it told: each goes, or goes back.
    pub(crate) fn told(&mut self, from: usize) -> Result<(), Thrown> {
        let tells: Vec<Tell> = self.tells[from..].to_vec();
        for told in tells {
            match told.op.as_str() {
                "go" => {
                    self.go(&told.who, &told.arg, told.args, true, told.tenant)?;
                }
                "back" => {
                    self.back(&told.who)?;
                }
                "scroll" => self.scroll_word(&told.who, &told.arg),
                _ => {}
            }
        }
        Ok(())
    }
}

impl World {
    // `tell scroll top` or `bottom`: every flow of the window from its first row, or its last, which its next patch
    // sends.
    fn scroll_word(&mut self, session: &str, word: &str) {
        self.session(session, None);
        let offset = if word == "bottom" { super::surface::BOTTOM } else { 0 };
        let names = self.rows_drawn(session);
        if let Some(state) = self.st.sessions.get_mut(session) {
            for name in &names {
                state.scroll.insert(name.clone(), offset);
            }
        }
        self.work_again(session, names);
    }
}

/// The local whose `if` shows a dialog of the screen, which `back` sets to false before it goes back.
fn layer_local(ui: &[Ui]) -> Option<String> {
    fn walk(nodes: &[Ui], flag: Option<&str>) -> Option<String> {
        for node in nodes {
            if let UiKind::If { cond, then, els } = &node.kind {
                let next = match &cond.kind {
                    ExprKind::Name(name) => Some(name.as_str()),
                    _ => flag,
                };
                if let Some(found) = walk(then, next) {
                    return Some(found);
                }
                if let Some(found) = walk(els, flag) {
                    return Some(found);
                }
                continue;
            }
            // A dialog shown by a local is closed by `back`, which sets that local to false.
            if let UiKind::El(el) = &node.kind
                && el.tag == "dialog"
            {
                return flag.map(str::to_string);
            }
            for inner in inner_uis(node) {
                if let Some(found) = walk(inner, flag) {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(ui, None)
}
