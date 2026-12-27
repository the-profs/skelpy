//! What a declaration asks of the kinds it takes, `pure largest[T: Shape](all: List[T])`: inside it a value of `T` has
//! the pures of `Shape`, and each use of it gives a kind that has them. A use is held to what is asked once the whole
//! program is read, as the kinds it gives may be said by a place that is read after it.

use super::rows::Refused;
use super::{Checker, holds_any, ordered};
use crate::check::interfaces::{head, implemented_name, taking, without};
use crate::check::types::{Ask, Ty, TyKind, show};
use crate::errors::Span;
use crate::syntax::ast::{Expr, KindParam, SELF};
use crate::syntax::show::{show_asked, show_signature, show_written};
use crate::text::own_name;
use std::collections::HashSet;

/// What a use of a declaration gives to the kinds it takes, when it asks something of one.
pub(super) struct Use<'a> {
    /// The declaration.
    pub of: String,
    kinds: &'a [KindParam],
    /// What it gives, in order.
    pub with: Vec<Ty>,
    span: &'a Span,
    // The declaration it is in, as a mistake says it.
    within: String,
}

/// A method of a value whose kind is not known, that an interface of the program asks for.
pub(super) struct Unknown<'a> {
    // The value, as the program writes it.
    of: String,
    name: &'a str,
    span: &'a Span,
    within: String,
}

// Why a kind has not what is asked of it: it is not known, or it, or one that it holds, has it not.
pub(super) enum Lack {
    Unknown,
    Has { kind: Ty, ask: String },
    // A row of a view, whose record has it by a pure that reads what the row has not, or is not read with one.
    Row { pure: String, refused: Refused },
}

// What the kinds of the language that have one of its interfaces are.
fn having(ask: Ask) -> &'static str {
    match ask {
        Ask::Ordered => {
            "what is put in order is a number, an amount, a time of any kind, a Text, a Bool, or a tuple of these"
        }
        Ask::Key => {
            "a key is a number, a Text, a Bool, an Id, a Time, a Duration, a Date, a TimeOfDay, a Zone, an amount, \
             Bytes, or a tuple or a tag of these"
        }
        Ask::Shown => {
            "a text shows a number, a Text, a Bool, an Id, a time of any kind, an amount, Bytes, and a tag that holds nothing"
        }
        Ask::Number => "a Number is an Int, a Decimal, a Float, or one of so many bits, u8",
    }
}

impl<'a> Checker<'a> {
    /// Keeps what a use of a declaration gives to the kinds it takes, when the declaration asks something of one. What a
    /// place around the use says of it takes the place of what was known before.
    pub(super) fn used(&mut self, e: &'a Expr, of: &str, kinds: &'a [KindParam], with: &[Ty]) {
        if kinds.iter().any(|kind| !kind.asks.is_empty()) {
            let within = self.at.clone();
            self.uses.insert(e.id, Use { of: of.to_string(), kinds, with: with.to_vec(), span: &e.span, within });
        }
    }

    /// Holds each use to what its declaration asks.
    pub(super) fn check_uses(&mut self) {
        let uses = std::mem::take(&mut self.uses);
        let mut all: Vec<&Use> = uses.values().collect();
        all.sort_by_key(|one| (one.span.file(), one.span.line, one.span.col));
        // Where something else is wrong, a kind may be unknown for that, and is no second mistake.
        let wrong: HashSet<String> = self.errors.iter().map(|error| error.in_.clone()).collect();
        for one in all {
            self.at.clone_from(&one.within);
            self.held_to(&one.of, one.kinds, &one.with, one.span, None);
            // The pure of an interface is that of the kind it is given, so that kind is known there. What a record or a tag
            // holds is asked for where it is read.
            if !self.prog.pures.contains(&one.of) {
                continue;
            }
            for (kind, with) in one.kinds.iter().zip(&one.with) {
                if !wrong.contains(&one.within)
                    && kind.asks.iter().any(|ask| matches!(self.lack(with, &ask.name), Some(Lack::Unknown)))
                {
                    self.not_known(&one.of, kind, one.span);
                }
            }
        }
        self.uses = uses;
        let mut unknown: Vec<Unknown> = std::mem::take(&mut self.unknown).into_values().collect();
        unknown.retain(|one| !wrong.contains(&one.within));
        unknown.sort_by_key(|one| (one.span.file(), one.span.line, one.span.col));
        for one in unknown {
            self.at = one.within;
            let reason = format!("nothing says which kind {} is, and {} is a pure of an interface", one.of, one.name);
            let help = format!(
                "give it to a pure that says the kind it takes, pure name(x: Kind) -> ... {{ x.{}() }}, or start it from a \
                 value of that kind",
                one.name
            );
            self.err(one.span, reason, Some(help));
        }
    }

    /// Notes a method that an interface of the program asks for, when nothing says yet of which kind its value is: which
    /// pure it calls is known by the kind.
    pub(super) fn is_known(&mut self, e: &'a Expr, of: &Expr, name: &'a str, t: &Ty) {
        if self.silent() || self.prog.interfaces.asking(name).is_empty() {
            return;
        }
        if t.is_any() {
            let within = self.at.clone();
            self.unknown.insert(e.id, Unknown { of: show_written(of), name, span: &e.span, within });
        } else {
            self.unknown.remove(&e.id);
        }
    }

    fn not_known(&mut self, of: &str, kind: &KindParam, span: &Span) {
        let asks = kind.asks.iter().map(|one| one.name.as_str()).collect::<Vec<_>>().join(" + ");
        let help = "a value says it, or the kind of what it is put in: var all: List[Int] = []";
        self.err(
            span,
            format!("nothing says which kind {} of {of} is here, which is to have {asks}", kind.name),
            Some(help.into()),
        );
    }

    /// Holds the kinds that a use of a declaration gives to what the declaration asks of each. One that is not known is
    /// held to nothing. What does the same of a kind that has nothing is said first, when there is one.
    pub(super) fn held_to(&mut self, of: &str, kinds: &[KindParam], with: &[Ty], span: &Span, other: Option<&str>) {
        for (kind, with) in kinds.iter().zip(with) {
            for ask in &kind.asks {
                let (lacks, what) = match self.lack(with, &ask.name) {
                    Some(Lack::Has { kind, ask }) => (kind, ask),
                    Some(Lack::Row { pure, refused }) => {
                        self.refuse(&pure, refused, with, span);
                        continue;
                    }
                    Some(Lack::Unknown) | None => continue,
                };
                let (given, wrong) = (show(with), show(&lacks));
                let inside = if lacks == *with { String::new() } else { format!(", for {wrong} in it") };
                let help = match other {
                    // What the place says to write goes by a field of a record, and no more is said of one.
                    Some(other) if matches!(lacks.kind, TyKind::Rec(_)) => {
                        format!("{other}; {}", self.how(&lacks, &what, span))
                    }
                    Some(other) => format!("{other}; {}", self.how_or_instead(&lacks, &what, span)),
                    None => self.how_or_instead(&lacks, &what, span),
                };
                let asked = if kind.name == SELF {
                    format!("{of} is of a value that has {}", ask.name)
                } else {
                    format!("{} of {of} is a kind that has {}", kind.name, ask.name)
                };
                self.err(span, format!("{asked}, and {given} has none{inside}"), Some(help));
            }
        }
    }

    /// How a kind comes to have an interface, and what a program writes of a record or an enum where the interface is
    /// one of the language's, which neither has: said where nothing else says what to write.
    pub(super) fn how_or_instead(&self, kind: &Ty, ask: &str, at: &Span) -> String {
        let how = self.how(kind, ask, at);
        let instead = match (Ask::of(ask), &kind.kind) {
            (Some(Ask::Key), TyKind::Rec(_)) => {
                "a record is found by a tuple of the fields that tell it from another, (spot.x, spot.y)"
            }
            (Some(Ask::Ordered), TyKind::Rec(_)) => {
                "a record is put in order by one of its fields, a.size < b.size, and a list of them by sort_by(|x| x.size)"
            }
            (Some(Ask::Ordered), TyKind::Tag(_)) => {
                "an enum is put in order by a number that a match gives each tag, match shade { Light -> 0, Dark -> 1 }"
            }
            _ => return how,
        };
        format!("{how}; {instead}")
    }

    /// How a kind comes to have an interface where the file of this place says it, or which kinds do.
    pub(super) fn how(&self, kind: &Ty, ask: &str, at: &Span) -> String {
        let all = &self.prog.interfaces;
        let seen = all.seen(ask, at);
        let name = seen.unwrap_or_else(|| own_name(ask));
        if let TyKind::Taken(kind) = &kind.kind {
            return format!("ask it of {0} where it is taken: {0}: {name}", kind.name);
        }
        if let Some(own) = Ask::of(ask) {
            return having(own).into();
        }
        if let Some(kinds) = all.closed(ask).filter(|_| seen.is_none()) {
            let kinds = if kinds.is_empty() { "none".into() } else { kinds.join(", ") };
            return format!("{name} is private to its file, so these have it and no other kind: {kinds}");
        }
        let kind = match &kind.kind {
            TyKind::Opt(_) => return without("Option", name).map(|(_, help)| help).unwrap_or_default(),
            TyKind::Result(..) => return without("Result", name).map(|(_, help)| help).unwrap_or_default(),
            TyKind::Tuple(_) => {
                return format!(
                    "a tuple has no interface of its own: name what it holds in a record, and implement {name} for it"
                );
            }
            TyKind::Rec(of) | TyKind::Tag(Some(of)) => {
                format!("{}{}", own_name(&of.name), show_asked(self.prog.kinds_of(&of.name)))
            }
            TyKind::List(_) => format!("List{}", taking("List", 1, None)),
            TyKind::Set(_) => format!("Set{}", taking("Set", 1, None)),
            TyKind::Map(..) => format!("Map{}", taking("Map", 2, None)),
            _ => show(kind),
        };
        let pures = all.get(ask).map(|one| one.pures.as_slice()).unwrap_or_default();
        let pures =
            pures.iter().map(|pure| format!("{} {{ ... }}", show_signature(pure))).collect::<Vec<_>>().join(" ");
        let import = if seen.is_none() { format!("{}, and ", all.to_see(ask)) } else { String::new() };
        format!("{import}implement {name} for {kind} {{ {pures} }}")
    }

    // Why a kind has not an interface, of the program or of the language; none when it has.
    pub(super) fn lack(&mut self, t: &Ty, ask: &str) -> Option<Lack> {
        if t.is_any() {
            return Some(Lack::Unknown);
        }
        let prog = self.prog;
        let missing = || Some(Lack::Has { kind: t.clone(), ask: ask.to_string() });
        if let Some(own) = Ask::of(ask) {
            let has = match own {
                Ask::Ordered => ordered(t),
                Ask::Key => self.is_key(t, &mut HashSet::new()),
                Ask::Shown => self.not_shown(t).is_none(),
                Ask::Number => matches!(t.kind, TyKind::Number(_)) || t.is_asked(own),
            };
            return match has {
                true if holds_any(t) => Some(Lack::Unknown),
                true => None,
                false => missing(),
            };
        }
        if let TyKind::Taken(kind) = &t.kind {
            return if kind.asks.iter().any(|one| one.name == ask) { None } else { missing() };
        }
        // A row of a view has it as one of its record, when the pures of it read what the row has.
        let record = self.behind(t);
        let of = record.as_ref().unwrap_or(t);
        let Some(own) = prog.interfaces.of(ask, of) else { return missing() };
        if record.is_some() {
            for pure in &prog.interfaces.get(ask)?.pures {
                let pure = prog.pure(&implemented_name(ask, &pure.name, &head(of)?))?;
                if let Err(refused) = self.asked_of_rows(pure, t) {
                    return Some(Lack::Row { pure: pure.name.clone(), refused });
                }
            }
        }
        let mut held = own.kinds.iter().zip(of.holds());
        held.find_map(|(kind, of)| kind.asks.iter().find_map(|one| self.lack(of, &one.name)))
    }

    /// The interface of the program that a method is of, `x.area()`, when the kind it is asked of has one.
    pub(super) fn of_interface(&mut self, e: &Expr, name: &str, t: &Ty) -> Option<&'a str> {
        let mut found = self.prog.interfaces.asking(name).iter().filter(|one| self.has(t, one, &e.span));
        let one = found.next()?;
        let others: Vec<&String> = found.collect();
        if !others.is_empty() {
            let here = |of: &'a String| self.prog.interfaces.seen(of, &e.span).unwrap_or(of);
            let names: Vec<&str> = std::iter::once(one).chain(others).map(here).collect();
            let calls: Vec<String> = names.iter().map(|of| format!("{of}.{name}(...)")).collect();
            self.err(
                &e.span,
                format!("{} has {name} by {}, and this says neither", show(t), names.join(" and by ")),
                Some(format!("write which: {}", calls.join(", or "))),
            );
        }
        Some(one)
    }

    // Whether a kind has an interface of the program that this place sees, whatever the kinds it holds have.
    fn has(&self, t: &Ty, interface: &str, at: &Span) -> bool {
        let all = &self.prog.interfaces;
        if let TyKind::Taken(kind) = &t.kind {
            return kind.asks.iter().any(|one| one.name == interface);
        }
        let record = self.behind(t);
        all.of(interface, record.as_ref().unwrap_or(t)).is_some() && all.seen(interface, at).is_some()
    }

    /// The methods that a kind has by the interfaces of the program, each once.
    pub(super) fn by_interfaces(&self, t: &Ty, at: &Span) -> Vec<&'a str> {
        let mut names: Vec<&str> = Vec::new();
        for (interface, pure) in self.prog.interfaces.pures() {
            if !names.contains(&pure) && self.has(t, interface, at) {
                names.push(pure);
            }
        }
        names
    }

    /// What to do about a method that a kind has not, where an interface of the program asks for one of its name.
    pub(super) fn not_had(&self, t: &Ty, name: &str, at: &Span) -> Option<String> {
        let all = &self.prog.interfaces;
        let mut found = all.asking(name).iter();
        // One that the kind has is a line away, and another is to be implemented for it.
        if let Some(one) = found.clone().find(|one| all.of(one, t).is_some()) {
            let to_see = all.to_see(one);
            return Some(format!("{name} is of the interface {one}, which this file does not import: {to_see}"));
        }
        let one = found.find(|one| all.seen(one, at).is_some())?;
        let can = !matches!(t.kind, TyKind::Func(..) | TyKind::Secret);
        can.then(|| format!("{name} is of the interface {one}: {}", self.how(t, one, at)))
    }
}
