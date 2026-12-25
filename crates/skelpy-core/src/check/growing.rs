//! A declaration that takes kinds and comes back to itself with a longer one each time: a pure of `T` that calls itself
//! with a `List[T]`, or a record of `T` that holds itself of a `List[T]`. Its kinds would have no end, and what it makes
//! would be as deep as it is called, so it is a mistake; one that comes back with the kinds it takes as they are, a tree
//! that holds trees of the same kind, is of as many kinds as it is used with.

use super::program::Program;
use super::types::{Ty, TyKind, show};
use crate::errors::{Result, Span, fail_help};
use crate::syntax::ast::SType;
use crate::syntax::show::show_type;
use std::collections::HashSet;

// A kind that a declaration takes, by the name of the declaration and its own.
type Takes = (String, String);

// Where a declaration gives another one, or itself, a kind made of one that it takes.
#[derive(Clone, Debug)]
struct Turn {
    from: Takes,
    to: Takes,
    // Whether it is longer than the one it takes, `List[T]` and not `T`, and how it is written.
    longer: bool,
    said: String,
    at: Span,
}

/// What each declaration gives the kinds of the others, and of itself.
#[derive(Clone, Debug, Default)]
pub(super) struct Turns {
    all: Vec<Turn>,
}

impl Turns {
    /// The kind `with`, which the pure `from` gives to the kind that `to` takes by a name.
    pub(super) fn given(&mut self, from: &str, to: &str, name: &str, with: &Ty, at: &Span) {
        fn taken<'t>(of: &'t Ty, longer: bool, out: &mut Vec<(&'t str, bool)>) {
            if let TyKind::Taken(kind) = &of.kind {
                out.push((&kind.name, longer));
            }
            of.holds().into_iter().for_each(|of| taken(of, true, out));
        }
        let mut found = Vec::new();
        taken(with, false, &mut found);
        self.add(from, (to, name), &found, || show(with), at);
    }

    // The same of the kinds that a kind written in the declaration `from` gives to the records and the enums in it.
    fn written(&mut self, prog: &Program, from: &str, ty: &SType) {
        fn taken<'t>(of: &'t SType, longer: bool, out: &mut Vec<(&'t str, bool)>) {
            if let Some(name) = of.taken() {
                out.push((name, longer));
            }
            of.args.iter().for_each(|of| taken(of, true, out));
        }
        for (kind, with) in prog.kinds_of(&ty.name).iter().zip(&ty.args) {
            let mut found = Vec::new();
            taken(with, false, &mut found);
            self.add(from, (&ty.name, &kind.name), &found, || show_type(with), &ty.span);
        }
        ty.args.iter().for_each(|of| self.written(prog, from, of));
    }

    fn add(&mut self, from: &str, to: (&str, &str), taken: &[(&str, bool)], said: impl Fn() -> String, at: &Span) {
        let one = |decl: &str, name: &str| (decl.to_string(), name.to_string());
        for (name, longer) in taken {
            let (from, to) = (one(from, name), one(to.0, to.1));
            self.all.push(Turn { from, to, longer: *longer, said: said(), at: at.clone() });
        }
    }

    /// Checks that none comes back to where it began, however far round, after a turn that made the kind longer.
    ///
    /// # Errors
    ///
    /// The first turn that does.
    pub(super) fn check(&self) -> Result<()> {
        for turn in self.all.iter().filter(|turn| turn.longer) {
            let mut met = HashSet::from([&turn.to]);
            let mut left = vec![&turn.to];
            while let Some(one) = left.pop() {
                if *one == turn.from {
                    let ((from, kind), (to, name)) = (&turn.from, &turn.to);
                    let through = if from == to { String::new() } else { format!(" through {to}") };
                    return fail_help(
                        &turn.at,
                        format!("{from} comes back to itself{through} with {} as {name}, longer each time", turn.said),
                        format!("give it {kind} as it is: what grows is a value, such as a List, and not its kind"),
                    );
                }
                left.extend(
                    self.all.iter().filter(|next| next.from == *one && met.insert(&next.to)).map(|next| &next.to),
                );
            }
        }
        Ok(())
    }
}

/// Checks that no record and no enum holds itself with a longer kind each time.
///
/// # Errors
///
/// The first that does.
pub(super) fn check_turns(prog: &Program) -> Result<()> {
    let mut turns = Turns::default();
    for name in prog.records.keys().chain(prog.enums.keys()).filter(|name| !prog.kinds_of(name).is_empty()) {
        prog.parts_of(name).for_each(|ty| turns.written(prog, name, ty));
    }
    turns.check()
}
