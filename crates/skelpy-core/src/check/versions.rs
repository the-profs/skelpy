//! A pure that asks something of a kind it takes, `pure largest[T: Shape](all: List[T])`, is one pure of the program for
//! each kind it is used with, its versions: `largest` of `Circle` calls the `area` of `Circle`. So a call of a pure of an
//! interface is a call of one pure, known before the program runs, and what the checks find of a version, what it reads
//! and whose data it holds, is of the one it calls and not of every kind that has the interface.
//!
//! The program is read twice. The first reading, of the pures as they are written, holds each use to what is asked and
//! finds the kinds that it gives (`typecheck/asks.rs`); here each use becomes a call of the version for those kinds; and
//! the second reading is of the program so made, which is the one that runs.

use super::given::Given;
use super::interfaces::{asked_name, head, implemented_name, is_asking, made_name};
use super::program::{Program, Use};
use super::types::{Named, Ty, TyKind, show};
use super::value_kind::type_of;
use super::walk::{each_stmt_mut, renew, walk_expr_mut, walk_item_mut, walk_ui_mut};
use crate::bounds::written_count;
use crate::errors::kinds::in_version;
use crate::errors::{CompileError, Found, Result, Span, fail_help};
use crate::ordered::Ordered;
use crate::syntax::ast::{Expr, ExprKind, Item, ItemKind, KindParam, SType};
use crate::syntax::show::{AGAIN, written_name};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::OnceLock;

// How many kinds a kind that a version is for may be made of, itself among them, and how many versions a program may
// have: a pure that comes back to itself with a longer kind each time would have them without end.
const PARTS_MOST: usize = 256;
const VERSIONS_MOST: usize = 10_000;

// A version to be written: of which pure, under which name, for which kinds, and those of them that it takes itself, and
// its number, from 1.
struct Version {
    of: String,
    name: String,
    with: Vec<Ty>,
    kinds: Vec<KindParam>,
    number: u32,
}

// A version as a mistake in it is told: the pure with the kinds it is for, `total of Circle`, and where the program first
// calls it, or calls what calls it.
struct Told {
    pure: String,
    used: Span,
}

/// The versions that a program is made of, by their numbers.
#[derive(Default)]
pub(super) struct Made(Vec<Told>);

impl Made {
    /// A mistake in a version said where the program uses it. The pure is held to what it asks where it is written, so
    /// what is wrong in it is wrong for these kinds, which whoever calls it gave.
    pub(super) fn told(&self, err: CompileError) -> CompileError {
        let mut found = Found::default();
        let all = err.into_each();
        for mut err in all {
            if let Some(Told { pure, used }) = (err.span.version() as usize).checked_sub(1).map(|at| &self.0[at]) {
                err.reason = in_version(pure, &err.span, used, &err.reason);
                err.span = used.clone();
                // What would mend the line for these kinds is not sure to be right for others.
                err.replace = Vec::new();
            }
            found.push(err);
        }
        found.settle().expect_err("a mistake")
    }
}

struct Versions<'p> {
    uses: &'p HashMap<u32, Use>,
    // The record that a row of each view and of each message is of.
    behind: &'p HashMap<String, Named>,
    // The interface and its pure, by the name of the pure that is given any kind that has it.
    asked: HashMap<String, (&'p str, &'p str)>,
    // The pures that ask something of the kinds they take, as they are written.
    asking: HashMap<String, Item>,
    named: HashSet<String>,
    left: VecDeque<Version>,
    made: Made,
}

/// Each pure that asks something of the kinds it takes written once for each kind it is used with, and each use of it
/// made a call of that one. `read` is the program as the first reading found it, with the kinds that each use gives.
///
/// # Errors
///
/// A version for a kind longer than any is, as one of those that have no end comes to be, or one more than a program has.
pub(super) fn write_versions(prog: &mut Program, read: &Program) -> Result<Made> {
    let mut asking = HashMap::new();
    for item in &mut prog.items {
        if !matches!(&item.kind, ItemKind::Pure(pure) if is_asking(pure)) {
            continue;
        }
        let ItemKind::Pure(pure) = item.kind.clone() else { continue };
        asking.insert(pure.name.clone(), item.clone());
        item.kind = ItemKind::Versioned(pure);
    }
    let asked = prog.interfaces.pures().map(|(of, pure)| (asked_name(of, pure), (of, pure))).collect();
    let (named, left) = (HashSet::new(), VecDeque::new());
    let (uses, behind) = (&read.uses, &read.behind);
    let mut versions = Versions { uses, behind, asked, asking, named, left, made: Made::default() };
    let own = Given::open(&[]);
    for item in &mut prog.items {
        let mut first = Ok(());
        let mut one = |e: &mut Expr| {
            if first.is_ok() {
                first = versions.call(e, &own, None);
            }
        };
        walk_all(item, &mut one);
        first?;
    }
    while let Some(one) = versions.left.pop_front() {
        let item = versions.write(&one)?;
        prog.items.push(item);
    }
    let mut pures = Ordered::default();
    for (at, item) in prog.items.iter().enumerate() {
        if let ItemKind::Pure(pure) = &item.kind {
            pures.insert(pure.name.clone(), at);
        }
    }
    prog.pures = pures;
    // What was found of the pures as they are written is not of these.
    prog.pure_rounds = OnceLock::new();
    prog.constants = OnceLock::new();
    prog.pure_reads = OnceLock::new();
    prog.pure_rows = OnceLock::new();
    prog.pure_publishes = OnceLock::new();
    prog.pure_fields = OnceLock::new();
    prog.pure_people = OnceLock::new();
    Ok(versions.made)
}

/// Each method that is a pure of an interface made a call of that pure, `Shape.area(circle)` of `circle.area()`, once the
/// kinds are known: what checks a call of a pure checks one. In the program that runs there is none left.
pub(super) fn call_pures(prog: &mut Program) {
    let uses = std::mem::take(&mut prog.uses);
    if !uses.is_empty() {
        for item in &mut prog.items {
            walk_all(item, &mut |e| {
                if let Some(Use { of, .. }) = uses.get(&e.id)
                    && matches!(e.kind, ExprKind::Method { .. })
                {
                    call_of(e, of.clone());
                }
            });
        }
    }
    prog.uses = uses;
}

// Each expression of an item, those of the nodes of a component among them.
fn walk_all(item: &mut Item, visit: &mut impl FnMut(&mut Expr)) {
    walk_item_mut(item, visit);
    if let ItemKind::Component(component) = &mut item.kind {
        walk_ui_mut(&mut component.ui, visit);
    }
}

// A use of a pure made a call of the one that it is a use of, which a method is given first.
fn call_of(e: &mut Expr, of: String) {
    match &mut e.kind {
        ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } => *name = of,
        ExprKind::Method { recv, args, as_, in_, .. } => {
            let recv = std::mem::replace(&mut **recv, Expr::new(e.span.clone(), ExprKind::None));
            let args = std::iter::once(recv).chain(std::mem::take(args)).collect();
            e.kind = ExprKind::Call { name: of, args, as_: as_.take(), in_: in_.take() };
        }
        _ => {}
    }
}

impl Versions<'_> {
    // A use made a call of the version for the kinds it gives, read with those that the version it is in is for. A record
    // and a tag are what they are, whatever kinds they are given.
    fn call(&mut self, e: &mut Expr, around: &Given, inside: Option<u32>) -> Result<()> {
        let Some(Use { of, with }) = self.uses.get(&e.id) else { return Ok(()) };
        if matches!(e.kind, ExprKind::Call { .. } | ExprKind::Preview { .. } | ExprKind::Method { .. }) {
            call_of(e, self.version(of, with, around, (&e.span, inside))?);
        }
        Ok(())
    }

    // The name of the pure that is `of` for these kinds, to be written when it is not yet.
    // `inside` is the version that the use is in, when it is in one.
    fn version(&mut self, of: &str, with: &[Ty], around: &Given, (at, inside): (&Span, Option<u32>)) -> Result<String> {
        let mut with: Vec<Ty> = with.iter().map(|one| around.put(one, &Ty::any())).collect();
        let mut of = of.to_string();
        let whole = with.iter().map(show).collect::<Vec<_>>().join(", ");
        // The pure of an interface is that of the kind it is given, which is for the kinds that this one holds.
        if let Some((interface, pure)) = self.asked.get(&of) {
            // A row of a view has it as one of its record.
            let kind = match &with[0].kind {
                TyKind::Rec(row) if self.behind.contains_key(&row.name) => {
                    Ty::of(TyKind::Rec(self.behind[&row.name].clone()))
                }
                _ => with.swap_remove(0),
            };
            of = implemented_name(interface, pure, &head(&kind).expect("a kind that has the interface"));
            with = kind.holds().into_iter().cloned().collect();
        }
        let Some(Item { kind: ItemKind::Pure(pure), .. }) = self.asking.get(&of) else { return Ok(of) };
        let mut kinds = Vec::new();
        for (kind, with) in pure.kinds.iter().zip(&mut with) {
            *with = if kind.asks.is_empty() {
                kinds.push(kind.clone());
                Ty::taken(kind)
            } else {
                closed(with, kind, &mut kinds)
            };
        }
        let pure = written_name(&of);
        if with.iter().any(|one| parts(one, PARTS_MOST) > PARTS_MOST) {
            return fail_help(
                at,
                format!("{pure} would be for a kind made of more than {PARTS_MOST} kinds"),
                "one that comes back to itself with a longer kind each time has no end: what grows is a value, such as a \
                 List, and not its kind",
            );
        }
        let said = with.iter().map(show).collect::<Vec<_>>().join(", ");
        // The name says which pure it is a version of too: two of one interface are written alike.
        let name = made_name(pure, &format!("{of}[{said}]"));
        if self.named.insert(name.clone()) {
            if self.named.len() > VERSIONS_MOST {
                return fail_help(
                    at,
                    format!(
                        "{pure} is one too many: a pure that asks something of a kind is one for each it is used with"
                    ),
                    format!(
                        "a program has {} of them at most",
                        written_count(i64::try_from(VERSIONS_MOST).unwrap_or(i64::MAX))
                    ),
                );
            }
            // A version that another calls is first used where that one is.
            let used = inside.map_or_else(|| at.clone(), |number| self.made.0[number as usize - 1].used.clone());
            self.made.0.push(Told { pure: format!("{pure} of {whole}"), used });
            let number = u32::try_from(self.made.0.len()).expect("no more versions than a program has");
            self.left.push_back(Version { of, name: name.clone(), with, kinds, number });
        }
        Ok(name)
    }

    fn write(&mut self, one: &Version) -> Result<Item> {
        let mut item = self.asking[&one.of].clone();
        item.span = item.span.in_version(one.number);
        let ItemKind::Pure(pure) = &mut item.kind else { unreachable!("a pure") };
        let kinds = std::mem::replace(&mut pure.kinds, one.kinds.clone());
        let around = Given::said(&kinds, &one.with);
        pure.name.clone_from(&one.name);
        pure.params.iter_mut().for_each(|param| put(&mut param.ty, &around));
        put(&mut pure.ret, &around);
        let mut first = Ok(());
        walk_expr_mut(&mut pure.body, &mut |e| {
            if first.is_ok() {
                first = self.call(e, &around, Some(one.number));
            }
            kinds_of(e, &mut |ty| put(ty, &around));
        });
        first?;
        walk_expr_mut(&mut pure.body, &mut |e| {
            e.span = item.span.to(e.span.line, e.span.col);
            if let ExprKind::Block(lines) = &mut e.kind {
                each_stmt_mut(lines, &mut |line| line.span = item.span.to(line.span.line, line.span.col));
            }
        });
        renew(&mut pure.body);
        item.exported = false;
        Ok(item)
    }
}

// How many kinds a kind is made of, itself among them, counted until there are more than `most`.
fn parts(t: &Ty, most: usize) -> usize {
    t.holds().into_iter().fold(1, |all, one| if all > most { all } else { all + parts(one, most - all.min(most)) })
}

// A kind that a version is for, with a kind the version takes itself, `kinds`, in each place that nothing is known of:
// one of the pure that the use is in, which asks nothing of it, or one that nothing says.
fn closed(t: &Ty, of: &KindParam, kinds: &mut Vec<KindParam>) -> Ty {
    fn read(t: &Ty, of: &KindParam, met: &mut Vec<(Option<String>, Ty)>, kinds: &mut Vec<KindParam>) -> Ty {
        let name = match &t.kind {
            TyKind::Any => None,
            TyKind::Taken(kind) => Some(kind.name.clone()),
            _ => {
                let held: Vec<Ty> = t.holds().into_iter().map(|one| read(one, of, met, kinds)).collect();
                return t.holding(held.into_iter()).expect("as many kinds as it holds");
            }
        };
        if let Some((_, known)) = met.iter().find(|(one, _)| one.is_some() && *one == name) {
            return known.clone();
        }
        let kind = KindParam::named(&format!("{}{AGAIN}{}", of.name, met.len() + 1));
        let own = Ty::taken(&kind);
        kinds.push(kind);
        met.push((name, own.clone()));
        own
    }
    read(t, of, &mut Vec::new(), kinds)
}

// A written kind with what each kind that the pure takes stands for in this version.
fn put(ty: &mut SType, around: &Given) {
    if let Some(name) = ty.taken() {
        let known = around.each().find(|(kind, _)| *kind == name).and_then(|(_, with)| type_of(with?, &ty.span));
        if let Some(known) = known {
            *ty = known;
        }
        return;
    }
    ty.args.iter_mut().for_each(|arg| put(arg, around));
}

// Each kind that is written in an expression, apart from what the expressions in it say.
fn kinds_of(e: &mut Expr, visit: &mut impl FnMut(&mut SType)) {
    match &mut e.kind {
        ExprKind::Method { kind: Some(kind), .. } => visit(kind),
        ExprKind::Lambda(it) => it.params.iter_mut().filter_map(|param| param.ty.as_mut()).for_each(visit),
        ExprKind::Block(lines) => each_stmt_mut(lines, &mut |line| {
            if let Some(ty) = line.said_kind_mut() {
                visit(ty);
            }
        }),
        _ => {}
    }
}
