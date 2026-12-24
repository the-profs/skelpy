//! What the kinds that a record, an enum, or a pure takes stand for, where one is used: `Item` for the `T` of
//! `record Page[T]` in `Page[Item]`. A declaration is read once, with each kind it takes as itself, and a use of it reads
//! the kinds of its places with what each stands for there: the checker as it learns them (`Given`), and what holds a
//! value to a kind while a program runs as the program writes them (`Said`), which makes no kind of its own.

use super::types::{Ty, TyKind, alike};
use crate::errors::Span;
use crate::syntax::ast::{KindParam, SType};
use crate::syntax::show::show_type;

/// What each kind that a declaration takes stands for in one use of it, as far as is known.
#[derive(Clone, Debug)]
pub struct Given<'k> {
    kinds: &'k [KindParam],
    /// What each stands for, in order, when it is known.
    pub with: Vec<Option<Ty>>,
}

impl<'k> Given<'k> {
    /// None of them known: what is put in the places of the declaration says them.
    #[must_use]
    pub fn open(kinds: &'k [KindParam]) -> Given<'k> {
        Given { kinds, with: vec![None; kinds.len()] }
    }

    /// Those that a kind says, the `Item` of `Page[Item]`.
    #[must_use]
    pub fn said(kinds: &'k [KindParam], args: &[Ty]) -> Given<'k> {
        Given { kinds, with: (0..kinds.len()).map(|at| args.get(at).cloned()).collect() }
    }

    /// Each kind the declaration takes, by its name, with what it stands for when that is known.
    pub fn each(&self) -> impl Iterator<Item = (&'k str, Option<&Ty>)> {
        self.kinds.iter().map(|kind| kind.name.as_str()).zip(self.with.iter().map(Option::as_ref))
    }

    /// What they stand for, in order, any kind for one nothing said.
    #[must_use]
    pub fn args(&self) -> Vec<Ty> {
        self.with.iter().map(|with| with.clone().unwrap_or_else(Ty::any)).collect()
    }

    fn at(&self, name: &str) -> Option<usize> {
        self.kinds.iter().position(|kind| kind.name == name)
    }

    /// The kind of a place of the declaration in this use of it, with `open` for a kind nothing said.
    #[must_use]
    pub fn put(&self, place: &Ty, open: &Ty) -> Ty {
        if self.kinds.is_empty() {
            return place.clone();
        }
        if let TyKind::Taken(name) = &place.kind {
            let known = self.at(name).and_then(|at| self.with[at].as_ref()).unwrap_or(open);
            return known.with_marks([&place.marks]);
        }
        place.each_held(|of| self.put(of, open))
    }

    /// Learns what they stand for from a value of kind `got` in a place of the declaration, `both` saying what one that
    /// was known and is said again is then. A value that does not fit there teaches nothing.
    pub fn learn(&mut self, place: &Ty, got: &Ty, both: fn(&Ty, &Ty) -> Option<Ty>) {
        match (&place.kind, &got.kind) {
            (TyKind::Taken(name), _) => {
                let Some(at) = self.at(name) else { return };
                let known = &mut self.with[at];
                if let Some(now) = known.as_ref().map_or_else(|| Some(got.clone()), |known| both(known, got)) {
                    *known = Some(now);
                }
            }
            // A value of any kind holds values of any kind.
            (_, TyKind::Any) => place.holds().into_iter().for_each(|of| self.learn(of, got, both)),
            // A value put where one that may be missing is asked for is the one it holds.
            (TyKind::Opt(of), kind) if !matches!(kind, TyKind::Opt(_)) => self.learn(of, got, both),
            _ if alike(place, got) => {
                for (place, got) in place.holds().into_iter().zip(got.holds()) {
                    self.learn(place, got, both);
                }
            }
            _ => {}
        }
    }
}

/// A kind as a declaration writes it, where the declaration is used: each kind it takes is what it stands for there.
#[derive(Clone, Copy, Debug)]
pub struct Said<'a> {
    /// The kind, which is none that a declaration takes.
    pub ty: &'a SType,
    of: Option<&'a Used<'a>>,
}

/// A use of a declaration that takes kinds, `Page[Item]`, in which the kinds of its places are read.
#[derive(Clone, Copy, Debug)]
pub struct Used<'a> {
    kinds: &'a [KindParam],
    args: &'a [SType],
    // The use around it, which says what the kinds in `args` stand for.
    of: Option<&'a Used<'a>>,
}

// A kind of which nothing is said, which every value is of: its name is no kind's.
static ANY: SType = SType { name: String::new(), args: Vec::new(), span: Span { line: 0, col: 0, file: None } };

impl<'a> Said<'a> {
    /// A kind written where no declaration takes one.
    #[must_use]
    pub fn new(ty: &'a SType) -> Said<'a> {
        Said { ty, of: None }
    }

    /// The use of a declaration that it is, one that takes these kinds, in which the kinds of its places are read.
    #[must_use]
    pub fn used(self, kinds: &'a [KindParam]) -> Used<'a> {
        Used { kinds, args: &self.ty.args, of: self.of }
    }

    /// The kinds it holds, in order.
    pub fn args(self) -> impl Iterator<Item = Said<'a>> {
        self.ty.args.iter().map(move |ty| Said::read(ty, self.of))
    }

    // A kind in a use, with what one that the declaration takes stands for in its place.
    fn read(mut ty: &'a SType, mut of: Option<&'a Used<'a>>) -> Said<'a> {
        while let Some(name) = ty.taken() {
            let found = of.and_then(|used| {
                let at = used.kinds.iter().position(|kind| kind.name == name)?;
                Some((used.args.get(at)?, used.of))
            });
            let Some((stands, around)) = found else { return Said::new(&ANY) };
            (ty, of) = (stands, around);
        }
        Said { ty, of }
    }

    /// It as a mistake says it, with what each kind stands for.
    #[must_use]
    pub fn shown(self) -> String {
        show_type(&self.whole())
    }

    /// It written out whole, with what each kind stands for.
    #[must_use]
    pub fn whole(self) -> SType {
        SType { args: self.args().map(Said::whole).collect(), ..self.ty.clone() }
    }
}

impl<'a> Used<'a> {
    /// The kind of a place of the declaration in this use of it.
    #[must_use]
    pub fn place(&'a self, ty: &'a SType) -> Said<'a> {
        Said::read(ty, Some(self))
    }
}
