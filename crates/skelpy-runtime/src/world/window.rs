//! What a window's socket asks of a world besides its calls (docs/spec/protocols.md, "What a window sends"): that it
//! arrived from the last commit it drew, the languages of its browser, an address it opens as a link or the browser's
//! back does, a value its screen keeps, and what it found wrong with its page.

use super::session::{Place, Presence};
use super::{Thrown, World};
use skelpy_core::bounds::{ADDRESS_MOST, WINDOW_VALUE_MOST};
use skelpy_core::check::program::Program;
use skelpy_core::check::value_kind::{arguments, window_value};
use skelpy_core::syntax::ast::SType;
use skelpy_core::url::decode_segment;
use skelpy_core::value::number::Number;
use skelpy_core::value::{Currency, Value, codec};
use std::sync::Arc;

/// So many addresses behind the one a window opens, as its browser keeps them.
pub const TRAIL_MAX: usize = 64;

/// What became of the address a window opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    /// The window is there.
    Opened,
    /// A layer that was open closed, and the window stays where it was.
    Closed,
    /// It names no screen this window may open, and the window stays where it was.
    Refused,
}

/// The screen, its arguments, and its organisation, an address names.
struct Named {
    screen: Arc<str>,
    args: Vec<Value>,
    tenant: Option<Value>,
}

// A part of an address as a value of a parameter's kind: none when it is not one.
fn read_part(prog: &Program, ty: &SType, part: &str) -> Option<Value> {
    let number = |part: &str| -> Option<i64> {
        let digits = part.strip_prefix('-').unwrap_or(part);
        (!digits.is_empty() && digits.len() <= 19 && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())?
    };
    match ty.name.as_str() {
        "Text" => Some(Value::text(part)),
        "Money" => {
            let code = ty.args.first().map_or_else(|| "eur".to_string(), |arg| arg.name.clone()).to_uppercase();
            Some(Value::Money { amount: number(part)?, currency: Currency::of(&code)? })
        }
        "Bool" => match part {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        "Id" => Value::id_of_hex(part),
        "Time" => number(part).map(Value::Time),
        "Duration" => number(part).map(Value::Duration),
        "Date" | "TimeOfDay" | "Zone" => Value::typed(&ty.name, part),
        name if let Some(kind) = Number::of(name) => kind.parse(part),
        name => {
            // A tag of the enum, by the name it is shown with.
            let tag = prog.enum_of(name)?.own_tag(part)?;
            tag.holds.is_empty().then(|| Value::Tag(tag.name.as_str().into()))
        }
    }
}

// The screen and arguments an address names, or none for one that names none of this program.
fn place_of_path(prog: &Program, path: &str) -> Option<Named> {
    if path.len() > ADDRESS_MOST || !path.starts_with('/') {
        return None;
    }
    let home = prog.screens.keys().next();
    if path == "/" {
        let home = home?;
        return prog.screen(home).filter(|screen| screen.params.is_empty()).map(|_| Named {
            screen: home.into(),
            args: Vec::new(),
            tenant: None,
        });
    }
    let mut parts: Vec<String> = Vec::new();
    for raw in path[1..].split('/') {
        parts.push(decode_segment(raw)?);
    }
    // The organisation first, for a screen of one; a screen outside any has none.
    let tenant = if prog.tenant.is_some() && parts.len() > 1 { Value::id_of_hex(&parts[0]) } else { None };
    if tenant.is_some() {
        parts.remove(0);
    }
    // A module's name has dots where its path has slashes; the screen is the one whose name the first parts make and
    // whose arguments are the rest.
    for cut in 1..=parts.len() {
        let name = parts[..cut].join(".");
        let Some(screen) = prog.screen(&name) else { continue };
        if screen.params.len() != parts.len() - cut {
            continue;
        }
        if prog.tenant.is_some() && screen.outside == tenant.is_some() {
            return None;
        }
        let args: Option<Vec<Value>> =
            screen.params.iter().zip(&parts[cut..]).map(|(param, part)| read_part(prog, &param.ty, part)).collect();
        return Some(Named { screen: name.into(), args: args?, tenant });
    }
    None
}

impl World {
    /// A window arrived: when its tab is hidden, `hidden`, not there for the others, and sent nothing after the screen it
    /// opens until it wakes. What it holds is not known from before.
    pub fn arrive(&mut self, name: &str, hidden: bool) {
        self.session(name, None);
        self.let_go_of(name);
        if let Some(state) = self.st.sessions.get_mut(name) {
            state.is = if hidden { Presence::Hidden } else { Presence::Here };
        }
        if hidden {
            self.st.present.remove(name);
        } else {
            self.st.present.insert(name.into());
        }
    }

    // A window of a device that has not said where it is yet.
    pub(crate) fn not_arrived(&mut self, name: &str) {
        if let Some(state) = self.st.sessions.get_mut(name) {
            state.is = Presence::Bound;
        }
        self.st.present.remove(name);
    }

    /// The languages a window's browser prefers, of which the texts of its views are given in the first they have:
    /// at most eight, each a short tag.
    pub fn speaks(&mut self, name: &str, languages: &[String]) {
        self.session(name, None);
        let tag = |one: &str| {
            let mut parts = one.split('-');
            let first = parts.next().unwrap_or("");
            (2..=3).contains(&first.len())
                && first.bytes().all(|b| b.is_ascii_alphabetic())
                && parts.clone().count() <= 3
                && parts.all(|part| (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric()))
        };
        if let Some(state) = self.st.sessions.get_mut(name) {
            state.languages = languages.iter().filter(|one| tag(one)).take(8).cloned().collect();
        }
        self.says_language(name);
    }

    /// A window opens an address, as a link, a reload, or the browser's back and forward do: the screen it names, if
    /// its allow holds, with the screens the browser keeps behind it, which `back` goes to and checks again then. A
    /// back from the browser closes a layer that is open first, as `back` does.
    ///
    /// # Errors
    /// When the screen's `allow` stops.
    pub fn visit(&mut self, session: &str, path: &str, trail: &[String], back: bool) -> Result<Visit, Thrown> {
        self.session(session, None);
        if back && self.layer_open(session).is_some() {
            self.back(session)?;
            return Ok(Visit::Closed);
        }
        let prog = self.prog.clone();
        let Some(place) = place_of_path(&prog, path) else { return Ok(Visit::Refused) };
        if !self.screen_allowed(session, &place.screen, &place.args, place.tenant.clone())? {
            return Ok(Visit::Refused);
        }
        let behind: Vec<Place> = trail
            .iter()
            .skip(trail.len().saturating_sub(TRAIL_MAX))
            .filter_map(|step| place_of_path(&prog, step))
            .map(|found| Place { screen: found.screen, args: found.args, tenant: found.tenant })
            .collect();
        if !self.go(session, &place.screen, place.args, false, place.tenant)? {
            return Ok(Visit::Refused);
        }
        if let Some(state) = self.st.sessions.get_mut(session) {
            state.stack = behind;
        }
        Ok(Visit::Opened)
    }

    /// The screen an address names, whoever asks: what a page opened there draws when its person may open it.
    #[must_use]
    pub fn screen_at(&self, path: &str) -> Option<Arc<str>> {
        place_of_path(&self.prog, path).map(|named| named.screen)
    }

    /// Where a window is: its screen, its arguments, and its organisation, as a key that changes when it moves.
    #[must_use]
    pub fn place_of(&self, session: &str) -> String {
        self.st
            .sessions
            .get(session)
            .map_or_else(String::new, |state| self.path_at(&state.screen, &state.args, state.tenant.as_ref()))
    }

    /// How many screens are behind the one a window is on, which `back` goes to.
    #[must_use]
    pub fn behind(&self, session: &str) -> usize {
        self.st.sessions.get(session).map_or(0, |state| state.stack.len())
    }

    /// A value a window sets, as the program's own: it is a `local` or a `presence` of the screen the window is on, of
    /// the kind the checker found for it, and of bounded size. Anything else is not from a window of this program.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn window_value(&self, session: &str, name: &str, value: Value) -> Result<Value, String> {
        let Some(state) = self.st.sessions.get(session) else { return Err("no session".into()) };
        let Some(kept) = self.prog.windows.get(&state.screen).and_then(|names| names.get(name)) else {
            return Err(format!("{name} is not a local or a presence of screen {}", state.screen));
        };
        let value = window_value(&self.prog, value, &kept.ty).map_err(|wrong| format!("{name} is {wrong}"))?;
        if codec::size_within(&value, WINDOW_VALUE_MOST).is_none() {
            return Err(format!("{name} is above {WINDOW_VALUE_MOST} bytes, the most a window keeps"));
        }
        Ok(value)
    }

    /// A window asks for a screen, and says what it likes of its arguments: what is not what the screen takes opens
    /// nothing, as an address that says it opens nothing. False when the window stays where it is.
    ///
    /// # Errors
    ///
    /// As `go`.
    pub fn opens(
        &mut self,
        session: &str,
        screen: &str,
        args: Vec<Value>,
        tenant: Option<Value>,
    ) -> Result<bool, Thrown> {
        let prog = self.prog.clone();
        let Some(asked) = prog.screen(screen) else { return Ok(false) };
        let Ok(args) = arguments(&prog, screen, &asked.params, args, true) else { return Ok(false) };
        self.go(session, screen, args, true, tenant)
    }

    /// What a window found on its page, under `skelpy dev`: each line once, and nothing the page showed.
    pub fn audit(&mut self, screen: &str, lines: &[String]) {
        for line in lines.iter().take(50) {
            let said = format!("{screen}: {}", line.chars().take(300).collect::<String>());
            if self.audited.insert(said.clone()) {
                self.server_log(format!("access: {said}"));
            }
        }
    }
}

impl World {
    /// Whether the windows on a screen show anything of who else is there: a `presence`, `presence.count`, or the rows of
    /// a flow that reads it.
    #[must_use]
    pub fn shows_presence(&self, screen: &str) -> bool {
        self.c.screen_at.get(screen).is_some_and(|at| self.c.screens[*at].shows_presence)
            || self.c.window.screens.get(screen).is_some_and(|kept| {
                let reads = |flow: usize| self.c.window.flows[flow].names.iter().any(|name| name == "presence");
                kept.draws.iter().any(|draw| reads(draw.flow))
            })
    }
}
