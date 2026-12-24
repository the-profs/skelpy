//! A record or an enum of which no value could ever be made, as each would have another one in it.
//!
//! A value of a record has one of each of its fields in it, and a value of an enum all that one of its tags holds. So a
//! record that holds itself, by itself or through others, can never be made, and neither can an enum whose every tag
//! holds one of it. A tuple has one of each of its kinds too, and a `Result` one of its two; a `List`, a `Map`, or an
//! `Option` may be empty, and ends the chain. One that takes kinds can be made or not by what it is given: `Pair[Order]`
//! has an `Order` in it, and `Page[Order]` a list of them.

use super::program::Program;
use crate::errors::{Result, Span, fail_help};
use crate::syntax::ast::{KindParam, SType, TUPLE};
use std::collections::{HashMap, HashSet};

/// Checks that a value of each record and of each enum can be made, whatever kinds it is given.
///
/// # Errors
///
/// The first that holds itself, said with the way it does.
pub(super) fn check_made(prog: &Program) -> Result<()> {
    let mut making = Making { prog, met: HashMap::new() };
    let all: Vec<(&str, usize)> = prog.records.iter().chain(prog.enums.iter()).map(|(name, at)| (name, *at)).collect();
    for (name, _) in &all {
        making.met.insert((name, vec![true; prog.kinds_of(name).len()]), false);
    }
    making.settle();
    for (name, at) in all {
        if !making.made(name) {
            making.explain(name, name, prog.span(at), &mut vec![name], &mut HashSet::new())?;
        }
    }
    Ok(())
}

struct Making<'p> {
    prog: &'p Program,
    // Each use of a declared kind that was met, by whether a value of each kind it is given can be made, and whether one
    // of it can, as far as is known.
    met: HashMap<(&'p str, Vec<bool>), bool>,
}

impl<'p> Making<'p> {
    // Finds which can be made: those that need none that is not known to be, until no more are found.
    fn settle(&mut self) {
        loop {
            let open: Vec<_> = self.met.iter().filter(|(_, made)| !**made).map(|(of, _)| of.clone()).collect();
            let known = self.met.len();
            let mut found = false;
            for (name, given) in open {
                if self.declared(name, &given) {
                    self.met.insert((name, given), true);
                    found = true;
                }
            }
            if !found && self.met.len() == known {
                return;
            }
        }
    }

    // Whether a value of a declared kind can be made, by whether one of each kind it is given can.
    fn declared(&mut self, name: &'p str, given: &[bool]) -> bool {
        let prog = self.prog;
        let kinds = prog.kinds_of(name);
        match prog.enum_of(name) {
            Some(one) => one.tags.iter().any(|tag| tag.holds.iter().all(|ty| self.can(ty, kinds, given))),
            None => prog.parts_of(name).all(|ty| self.can(ty, kinds, given)),
        }
    }

    // Whether a value of a kind can be made, in a declaration that takes `kinds`.
    fn can(&mut self, ty: &'p SType, kinds: &[KindParam], given: &[bool]) -> bool {
        if let Some(name) = ty.taken() {
            let at = kinds.iter().position(|kind| kind.name == name);
            return at.and_then(|at| given.get(at)).is_none_or(|made| *made);
        }
        match ty.name.as_str() {
            TUPLE => ty.args.iter().all(|ty| self.can(ty, kinds, given)),
            "Result" => ty.args.iter().any(|ty| self.can(ty, kinds, given)),
            name if self.is_declared(name) => {
                let given = ty.args.iter().map(|ty| self.can(ty, kinds, given)).collect();
                *self.met.entry((name, given)).or_insert(false)
            }
            _ => true,
        }
    }

    fn is_declared(&self, name: &str) -> bool {
        self.prog.records.contains(name) || self.prog.enums.contains(name)
    }

    // Whether a value of a declared kind can be made when one of each kind it is given can.
    fn made(&self, name: &'p str) -> bool {
        self.met[&(name, vec![true; self.prog.kinds_of(name).len()])]
    }

    // The declared kinds that a value of a kind has one of in it, and none of which can be made.
    fn needs(&mut self, ty: &'p SType, out: &mut Vec<&'p SType>) {
        match ty.name.as_str() {
            TUPLE => ty.args.iter().for_each(|ty| self.needs(ty, out)),
            "Result" => {
                if !self.can(ty, &[], &[]) {
                    ty.args.iter().for_each(|ty| self.needs(ty, out));
                }
            }
            name if self.is_declared(name) && !self.can(ty, &[], &[]) => {
                if !self.made(name) {
                    out.push(ty);
                    return;
                }
                // It can be made of others: what cannot be is among the kinds it is given, one that is enough alone, or
                // each of them, as for an enum with a tag for each.
                let not: Vec<usize> = (0..ty.args.len()).filter(|at| !self.can(&ty.args[*at], &[], &[])).collect();
                let without = |at: usize| (name, (0..ty.args.len()).map(|n| n != at).collect::<Vec<bool>>());
                for at in &not {
                    self.met.entry(without(*at)).or_insert(false);
                }
                self.settle();
                let alone: Vec<usize> = not.iter().copied().filter(|at| !self.met[&without(*at)]).collect();
                for at in if alone.is_empty() { not } else { alone } {
                    self.needs(&ty.args[at], out);
                }
            }
            _ => {}
        }
    }

    // Says the way from a kind that cannot be made back to itself, when it is on it: one that only leads there is said
    // with its own mistake.
    fn explain(
        &mut self,
        top: &str,
        name: &str,
        at: &Span,
        path: &mut Vec<&'p str>,
        seen: &mut HashSet<&'p str>,
    ) -> Result<()> {
        let prog = self.prog;
        let mut needed = Vec::new();
        prog.parts_of(name).for_each(|ty| self.needs(ty, &mut needed));
        for ty in needed {
            let next = ty.name.as_str();
            if next == top {
                let (span, reason) = if path.len() == 1 {
                    (&ty.span, format!("{top} cannot contain itself"))
                } else {
                    (at, format!("{top} contains itself: {} -> {next}", path.join(" -> ")))
                };
                let help = if prog.enums.contains(top) {
                    "give it a tag that holds none of it, or hold an Option or a List of it"
                } else {
                    "make one of the fields an Option or a List, or keep the Id of the other row"
                };
                return fail_help(span, reason, help);
            }
            if !seen.insert(next) {
                continue;
            }
            path.push(next);
            let inner = if path.len() == 2 { &ty.span } else { at };
            self.explain(top, next, inner, path, seen)?;
            path.pop();
        }
        Ok(())
    }
}
