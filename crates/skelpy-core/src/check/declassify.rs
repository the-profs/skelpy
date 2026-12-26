//! What `declassify` publishes (docs/design/personal.md, "What declassify lets out").

use super::each::{Each, Part, Totalled, total_of};
use super::library::is_asked;
use super::personal::personal_access;
use super::program::Program;
use super::through::picks;
use super::types::{Ty, TyKind};
use super::walk::{children, each_stmt, free_names, mentions_field, walk_expr, walk_expr_mut, walk_stmts};
use crate::errors::{CompileError, Result, Span, fail, fail_help};
use crate::syntax::ast::{self, Bound, Expr, ExprKind, Stmt, StmtKind};
use crate::syntax::show::show_expr;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// Checks what each `declassify` of an effect publishes: a `sum`, a `count`, or a `mean` over a collection the effect
/// locks. The language adds it up, so each row adds to it alone, and what each adds is worked out from the row and the
/// state, so no caller picks one row's value out of the rest.
///
/// # Errors
///
/// The first that publishes anything else, or singles a person out.
pub(super) fn check_declassify(prog: &Program, effect: &ast::Effect, published: &mut HashMap<u32, Expr>) -> Result<()> {
    let mut parts = Vec::new();
    walk_stmts(&effect.body, &mut |e| parts.push(e));
    let locks = |list: &Expr| {
        if matches!(&list.kind, ExprKind::Name(n) if effect.locks.iter().any(|lock| lock.name == *n)) {
            return None;
        }
        let rows = if let ExprKind::Name(n) = &list.kind { n.as_str() } else { "rows" };
        Some(format!("effect {}() locks {rows}", effect.name))
    };
    check_rows(&effect.declassify_rows)?;
    check_totals(prog, &totals(&effect.body, &parts), &parts, &locks, published)
}

/// Checks what each `declassify` of a pure publishes, as an effect's: a collection of the state, which each effect that
/// calls it locks, and nothing of what it is given, which is what the call brings.
///
/// # Errors
///
/// The first that publishes anything else, or singles a person out.
pub(super) fn check_declassify_in(prog: &Program, pure: &ast::Pure, published: &mut HashMap<u32, Expr>) -> Result<()> {
    let mut parts = Vec::new();
    walk_expr(&pure.body, &mut |e| parts.push(e));
    let of_the_state = |list: &Expr| {
        (!matches!(&list.kind, ExprKind::Name(n) if prog.shared.contains(n)))
            .then(|| format!("name a collection of the state, which each effect that calls {} locks", pure.name))
    };
    check_rows(&pure.declassify_rows)?;
    check_totals(prog, &totals(&[], &parts), &parts, &of_the_state, published)
}

// The totals that a `let` names, of the statements and of the lines of every value in them.
fn totals<'a>(stmts: &'a [Stmt], parts: &[&'a Expr]) -> HashMap<&'a str, &'a Expr> {
    let mut out = HashMap::new();
    let mut named = |lines: &'a [Stmt]| {
        each_stmt(lines, &mut |line| {
            if let StmtKind::Let { name, expr, .. } = &line.kind
                && total_of(expr).is_some()
            {
                out.insert(name.as_str(), expr);
            }
        });
    };
    named(stmts);
    for part in parts {
        if let ExprKind::Block(lines) = &part.kind {
            named(lines);
        }
    }
    out
}

// Fewer rows than three can be read back to one of them, whatever the program says; and a number past the most is never
// reached, so the total would never be let out. Each such number is said, at the number.
fn check_rows(rows: &[(Span, Bound)]) -> Result<()> {
    let (least, most) = (crate::bounds::DECLASSIFY_ROWS_LEAST, crate::bounds::DECLASSIFY_ROWS_MOST);
    let mut wrong: Vec<CompileError> = rows
        .iter()
        .filter(|(_, rows)| !(least..=most).contains(&rows.value))
        .map(|(_, rows)| {
            let nearest = rows.value.clamp(least, most);
            super::compile::bound_error(
                rows,
                if rows.value < least {
                    format!("a declassify counts {least} rows at least, as fewer can be read back to one of them")
                } else {
                    format!(
                        "a declassify counts {least} rows at least and {most} at most, as a total of more is never let out"
                    )
                },
                format!("declassify(..., {nearest})"),
                &nearest.to_string(),
            )
        })
        .collect();
    match wrong.len() {
        0 => Ok(()),
        1 => Err(wrong.remove(0)),
        _ => Err(CompileError::many(wrong)),
    }
}

// Each `declassify` among the parts of a body: `unlocked` says what to write when what it adds up is no collection that is
// locked there.
fn check_totals(
    prog: &Program,
    sums: &HashMap<&str, &Expr>,
    parts: &[&Expr],
    unlocked: &dyn Fn(&Expr) -> Option<String>,
    published: &mut HashMap<u32, Expr>,
) -> Result<()> {
    for expr in parts {
        let ExprKind::Declassify { expr: inner, .. } = &expr.kind else { continue };
        let named = if let ExprKind::Name(n) = &inner.kind { sums.get(n.as_str()).copied() } else { None };
        let made = named.unwrap_or(inner);
        // The one row that a `find` gives is one person's, and not something of many.
        let Some(Totalled { rows, parts, .. }) = total_of(made) else {
            return fail_help(
                &expr.span,
                "declassify publishes a sum, a count, or a mean",
                "declassify(customers.sum(|c| c.spent))",
            );
        };
        if let Some(help) = unlocked(rows) {
            return fail_help(&expr.span, "declassify adds up a collection that the effect locks", help);
        }
        if let Some(held) = parts.iter().find(|part| part.written().is_none()) {
            return fail_help(
                &held.by.span,
                "what declassify reads of each row is written in it",
                "declassify(customers.sum(|c| c.spent))",
            );
        }
        if !parts.iter().filter_map(Part::written).any(|(_, part)| mentions_personal_field(part, prog)) {
            return fail(&expr.span, "declassify needs a personal aggregate");
        }
        of_many(prog, &parts)?;
        // The runtime is given the total itself, so what it counts is what this line publishes.
        published.insert(expr.id, made.clone());
    }
    Ok(())
}

fn mentions_personal_field(expr: &Expr, prog: &Program) -> bool {
    mentions_field(
        expr,
        &|field| matches!(&field.kind, ExprKind::Field { name, rec, .. } if personal_access(prog, rec.as_deref(), name)),
    )
}

// What each row adds to a total that is published reads the row and the state, and nothing the call brings: a parameter
// says which row to add and which to leave out, and so does a test of an `Id`, which is one row's.
fn of_many(prog: &Program, parts: &[Part]) -> Result<()> {
    for (item, part) in parts.iter().filter_map(Part::written) {
        let brought = free_names(part, &BTreeSet::from([item.to_string()]))
            .into_iter()
            .find(|name| !prog.shared.contains(name) && !prog.tags.contains(name) && !is_asked(name) && name != "now");
        if let Some(name) = brought {
            return fail_help(
                &part.span,
                format!("declassify reads {name}, which the call brings, and could single one person out of the total"),
                "read the fields of the row and the state, and publish one total for everyone",
            );
        }
    }
    let (bodies, given) = Given::of(parts);
    tests_no_one(prog, &bodies, &given, &mut BTreeSet::new())
}

// What names one person of all: an `Id`, a part of one, `p.id.short()`, or a text it is written in, a row that holds one,
// which is itself and no other, and whether a row is found by one, `bosses[p.id] is some`, or `bosses[p.id]?`. What is in
// the row found is the state's to say, as what is in the row itself is.
fn tests_no_one<'a>(
    prog: &'a Program,
    parts: &[&'a Expr],
    given: &Given<'a>,
    read: &mut BTreeSet<String>,
) -> Result<()> {
    let kind = |e: &Expr| prog.types.get(&e.id);
    let is_id = |e: &Expr| kind(e).is_some_and(holds_id);
    // A row, or a tag, that has one in it.
    let names_one = |e: &Expr| kind(e).is_some_and(|ty| holds_id(ty) || prog.reached_by(ty).contains(&"Id"));
    let mut found: Option<(&Expr, &Expr)> = None;
    let mut called = Vec::new();
    let looked_up = LookedUp::new(prog, parts, given, &Rc::default());
    let mut look = |e: &'a Expr| {
        let tested = match &e.kind {
            ExprKind::Binop { op, .. } if !matches!(op.as_str(), "and" | "or") => {
                let compares = matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=" | "in");
                children(e).into_iter().find(|side| if compares { names_one(side) } else { is_id(side) })
            }
            ExprKind::Method { recv, args, .. } => {
                let of_an_id = Some(&**recv).filter(|recv| kind(recv).is_some_and(|ty| ty.kind == TyKind::Id));
                // What a function does with what it is given is read as the rest is.
                let given =
                    |arg: &&Expr| names_one(arg) && !kind(arg).is_some_and(|ty| matches!(ty.kind, TyKind::Func(..)));
                of_an_id.or_else(|| args.iter().find(given))
            }
            ExprKind::Interp(_) => children(e).into_iter().find(|hole| names_one(hole)),
            ExprKind::Related { who, .. } => Some(&**who),
            ExprKind::Index { a, i } if is_id(i) && !looked_up.in_the_state(a) => Some(&**i),
            ExprKind::Is { a, .. } | ExprKind::Try(a) => looked_up.only_whether(a),
            ExprKind::Call { name, .. } if prog.pures.contains(name) => {
                called.push(name.clone());
                None
            }
            _ => None,
        };
        found = found.or(tested.map(|tested| (e, tested)));
    };
    for part in parts {
        walk_expr(part, &mut look);
    }
    if let Some((e, tested)) = found {
        let what = if is_id(tested) { "an Id" } else { "a row, which holds its Id" };
        return fail_help(
            &e.span,
            format!("declassify tests {}, {what}, which singles one person out of the total", show_expr(tested)),
            "tell the rows apart by what many of them share, such as where c.city == home",
        );
    }
    for name in called {
        if read.insert(name.clone())
            && let Some(pure) = prog.pure(&name)
        {
            tests_no_one(prog, &[&pure.body], &Given::default(), read)?;
        }
    }
    Ok(())
}

fn holds_id(ty: &Ty) -> bool {
    ty.kind == TyKind::Id || ty.holds().into_iter().any(holds_id)
}

// What each function of a total is given: which value of all that go through it, by its name there. The row is the first,
// and a `map` makes another of it, which its function gives.
#[derive(Clone, Default)]
struct Given<'a> {
    which: HashMap<&'a str, usize>,
    made: Vec<&'a Expr>,
}

impl<'a> Given<'a> {
    // What the functions of a total read, and what each is given.
    fn of(parts: &[Part<'a>]) -> (Vec<&'a Expr>, Given<'a>) {
        let mut out = Given::default();
        let mut bodies = Vec::new();
        for part in parts {
            let Some((item, body)) = part.written() else { continue };
            out.which.insert(item, out.made.len());
            bodies.push(body);
            if part.what == Each::Map {
                out.made.push(body);
            }
        }
        (bodies, out)
    }

    // What the value of a name was made by, unless it is the row.
    fn made(&self, name: &str) -> Option<&'a Expr> {
        self.which.get(name)?.checked_sub(1).map(|at| self.made[at])
    }

    // An expression as it is written, but that one value has one name wherever it is read.
    fn shown(&self, e: &Expr) -> String {
        let mut e = e.clone();
        walk_expr_mut(&mut e, &mut |e| {
            if let ExprKind::Name(name) = &mut e.kind
                && let Some(which) = self.which.get(name.as_str())
            {
                *name = format!("|{which}|");
            }
        });
        show_expr(&e)
    }
}

// The rows that a body finds by an `Id`, `bosses[p.id]`.
struct LookedUp<'a> {
    prog: &'a Program,
    given: Given<'a>,
    // The names that hold one, each with its `Id`.
    names: HashMap<&'a str, &'a Expr>,
    // What each name of a `let` holds.
    held: HashMap<&'a str, &'a Expr>,
    // Those of which something is read, as they are written: the rest are asked only whether they are there.
    read: HashSet<String>,
    pures: Rc<Found<'a>>,
}

// Of each pure a body calls, the `Id` it finds the row it gives by.
type Found<'a> = RefCell<HashMap<&'a str, Option<&'a Expr>>>;

impl<'a> LookedUp<'a> {
    fn new(prog: &'a Program, parts: &[&'a Expr], given: &Given<'a>, pures: &Rc<Found<'a>>) -> LookedUp<'a> {
        let (given, pures) = (given.clone(), Rc::clone(pures));
        let mut out =
            LookedUp { prog, given, names: HashMap::new(), held: HashMap::new(), read: HashSet::new(), pures };
        let mut names = HashSet::new();
        // A name is bound before it is read, so what one holds that another does is known in one pass.
        let mut bind = |e: &'a Expr| match &e.kind {
            ExprKind::Name(n) => {
                names.insert(n.as_str());
            }
            ExprKind::Match(one) => {
                // What a `match` finds is asked by the name its cases read it by.
                if let (Some(held), Some(by)) = (&one.held, out.by(&one.of)) {
                    out.names.insert(held, by);
                }
            }
            ExprKind::Block(lines) => each_stmt(lines, &mut |line| {
                if let StmtKind::Let { name, expr, .. } = &line.kind {
                    out.held.insert(name, expr);
                    if let Some(by) = out.by(expr) {
                        out.names.insert(name, by);
                    }
                }
            }),
            _ => {}
        };
        for part in parts {
            walk_expr(part, &mut bind);
        }
        let mut ask = |e: &'a Expr| {
            let row = match &e.kind {
                // What a `?` finds is read by the name a `let` gives it.
                ExprKind::Block(lines) => {
                    each_stmt(lines, &mut |line| {
                        if let StmtKind::Let { name, expr, .. } = &line.kind
                            && let ExprKind::Try(of) = &expr.kind
                            && names.contains(name.as_str())
                        {
                            out.read.insert(out.given.shown(of));
                        }
                    });
                    return;
                }
                ExprKind::Field { a, .. } | ExprKind::Index { a, .. } => a,
                ExprKind::Method { recv, .. } => recv,
                ExprKind::Is { a, pattern } if pattern.named().any(|name| names.contains(name.as_str())) => a,
                _ => return,
            };
            if out.by(row).is_some() {
                out.read.insert(out.given.shown(if let ExprKind::Try(of) = &row.kind { of } else { row }));
            }
        };
        for part in parts {
            walk_expr(part, &mut ask);
        }
        out
    }

    // The `Id` that the row an expression is was found by.
    fn by(&self, e: &'a Expr) -> Option<&'a Expr> {
        match &e.kind {
            ExprKind::Index { i, .. } => Some(&**i).filter(|i| self.prog.types.get(&i.id).is_some_and(holds_id)),
            ExprKind::Name(n) => self.names.get(n.as_str()).copied().or_else(|| self.by(self.given.made(n)?)),
            ExprKind::Try(of) => self.by(of),
            // What a tuple written elsewhere holds at a place, or a record in a field.
            ExprKind::Field { a, name, .. } => match &self.written(a).kind {
                ExprKind::Tuple(items) => self.by(items.get(name.parse::<usize>().ok()?)?),
                ExprKind::Record { fields, .. } => self.by(&fields.iter().find(|field| field.name == *name)?.value),
                _ => None,
            },
            ExprKind::If { then, els, .. } => self.by(then).or_else(|| self.by(els)),
            ExprKind::Match(one) => self.by(&one.body),
            ExprKind::Block(lines) => picks(lines).into_iter().find_map(|value| self.by(value)),
            ExprKind::Call { name, .. } => {
                let pure = self.prog.pure(name)?;
                if let Some(known) = self.pures.borrow().get(name.as_str()) {
                    return *known;
                }
                self.pures.borrow_mut().insert(name, None);
                let by = LookedUp::new(self.prog, &[&pure.body], &Given::default(), &self.pures).by(&pure.body);
                self.pures.borrow_mut().insert(name, by);
                by
            }
            _ => None,
        }
    }

    // What a name holds, where it is written.
    fn written(&self, e: &'a Expr) -> &'a Expr {
        let ExprKind::Name(name) = &e.kind else { return e };
        self.held.get(name.as_str()).copied().or_else(|| self.given.made(name)).map_or(e, |made| self.written(made))
    }

    // The `Id` by which a condition asks whether there is a row, of which nothing is read.
    fn only_whether(&self, of: &'a Expr) -> Option<&'a Expr> {
        self.by(of).filter(|_| !self.read.contains(&self.given.shown(of)))
    }

    // Whether what is looked in is of the state, and not made to hold one `Id` and no other.
    fn in_the_state(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Name(n) => self.prog.shared.contains(n),
            ExprKind::Field { a, .. } | ExprKind::Index { a, .. } => self.in_the_state(a),
            _ => false,
        }
    }
}
