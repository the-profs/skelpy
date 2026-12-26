//! What a pure reads: every shared name it reads, itself or through the pures it calls, which an effect that calls it
//! reads too.

use super::expr::reject_id_new;
use super::personal::personal_of;
use super::program::Program;
use super::walk::{children, idents, walk_expr, walk_item};
use crate::errors::{Found, Result, fail, fail_help};
use crate::syntax::ast::{Expr, ExprKind, ItemKind, Pure, StmtKind};
use crate::syntax::show::written_name;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Checks that no pure makes an `Id` or reads a presence, which only an effect and a screen do.
pub fn check_pures(prog: &Program, found: &mut Found) {
    let presences: HashSet<&str> = (prog.items.iter())
        .filter_map(|item| if let ItemKind::Screen(screen) = &item.kind { Some(&screen.presence) } else { None })
        .flatten()
        .filter_map(|stmt| if let StmtKind::Presence { name, .. } = &stmt.kind { Some(name.as_str()) } else { None })
        .collect();
    for (name, at) in prog.pures.iter() {
        let pure = prog.pure(name).expect("a pure");
        let mut whole = Ok(());
        walk_expr(&pure.body, &mut |e| {
            if whole.is_ok() {
                whole = reject_id_new(e);
            }
        });
        if whole.is_ok() && idents(&pure.body).iter().any(|ident| presences.contains(ident.as_str())) {
            whole = fail(&prog.items[*at].span, "a pure cannot read presence");
        }
        found.attempt(whole);
    }
}

/// Every shared name a pure reads, itself or through the pures it calls: an effect that calls the pure reads them too, so
/// it has to lock them like any other read. What each reads is worked out once, for all of them.
///
/// # Panics
///
/// When the program has no pure of this name.
#[must_use]
pub fn pure_reads<'p>(prog: &'p Program, name: &str) -> &'p BTreeSet<String> {
    let own = |pure: &Pure| idents(&pure.body).into_iter().filter(|ident| prog.shared.contains(ident)).collect();
    prog.pure_reads.get_or_init(|| with_called(prog, own)).get(name).expect("a pure")
}

/// The rows of a collection that a pure reads, itself or through the pures it calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rows {
    /// Those it finds by an `Id` it is given, each by the place of the parameter.
    Given(BTreeSet<usize>),
    /// Any of them.
    Any,
}

/// How a pure reads each shared list it reads: an effect that calls it touches the rows it names, or the whole of the
/// list. What each reads is worked out once, for all of them.
///
/// # Panics
///
/// When the program has no pure of this name.
#[must_use]
pub fn pure_rows<'p>(prog: &'p Program, name: &str) -> &'p BTreeMap<String, Rows> {
    prog.pure_rows.get_or_init(|| rows_of_all(prog)).get(name).expect("a pure")
}

fn rows_of_all(prog: &Program) -> HashMap<String, BTreeMap<String, Rows>> {
    let mut all: HashMap<String, BTreeMap<String, Rows>> = HashMap::with_capacity(prog.pures.len());
    for round in rounds(prog) {
        // One that comes back to itself may be given another `Id` each time.
        if comes_back(prog, round) {
            for name in round {
                let lists = pure_reads(prog, name).iter().filter(|read| prog.is_collection(read));
                all.insert(name.clone(), lists.map(|read| (read.clone(), Rows::Any)).collect());
            }
            continue;
        }
        for name in round {
            let pure = prog.pure(name).expect("a pure");
            let mut found = BTreeMap::new();
            read_rows(prog, pure, &pure.body, &all, &mut found);
            all.insert(name.clone(), found);
        }
    }
    all
}

fn read_rows(
    prog: &Program,
    pure: &Pure,
    e: &Expr,
    all: &HashMap<String, BTreeMap<String, Rows>>,
    found: &mut BTreeMap<String, Rows>,
) {
    // A parameter is one name in the whole pure: a local of its spelling has a name of its own (`fresh.rs`).
    let named = |key: &Expr| match &key.kind {
        ExprKind::Name(n) => pure.params.iter().position(|param| param.name == *n),
        _ => None,
    };
    let mut add = |list: &str, row: Option<usize>| match (found.get_mut(list), row) {
        (_, None) => _ = found.insert(list.to_string(), Rows::Any),
        (None, Some(row)) => _ = found.insert(list.to_string(), Rows::Given(BTreeSet::from([row]))),
        (Some(Rows::Given(rows)), Some(row)) => _ = rows.insert(row),
        (Some(Rows::Any), Some(_)) => {}
    };
    match &e.kind {
        ExprKind::Index { a, i } if matches!(&a.kind, ExprKind::Name(n) if prog.is_collection(n)) => {
            let ExprKind::Name(list) = &a.kind else { unreachable!() };
            add(list, named(i));
            read_rows(prog, pure, i, all, found);
            return;
        }
        ExprKind::Name(n) if prog.is_collection(n) => add(n, None),
        ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args, .. } if prog.pures.contains(name) => {
            for (list, rows) in all.get(name).into_iter().flatten() {
                match rows {
                    Rows::Any => add(list, None),
                    Rows::Given(rows) => rows.iter().for_each(|at| add(list, args.get(*at).and_then(named))),
                }
            }
        }
        _ => {}
    }
    for child in children(e) {
        read_rows(prog, pure, child, all, found);
    }
}

/// The shared names that the pures an expression calls read: what it is worked out from besides what it says itself.
#[must_use]
pub fn read_by_pures<'p>(prog: &'p Program, e: &Expr) -> BTreeSet<&'p str> {
    let mut out = BTreeSet::new();
    walk_expr(e, &mut |e| {
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            out.extend(pure_reads(prog, name).iter().map(String::as_str));
        }
    });
    out
}

/// The personal fields a pure reads of the records it is given or reads, each as `Record.field`, itself or through the
/// pures it calls. What each reads is worked out once, for all of them, when the kinds are known.
///
/// # Panics
///
/// When the program has no pure of this name.
#[must_use]
pub fn pure_fields<'p>(prog: &'p Program, name: &str) -> &'p BTreeSet<String> {
    let own = |pure: &Pure| {
        let mut out = BTreeSet::new();
        walk_expr(&pure.body, &mut |e| out.extend(read_of_a_person(prog, e)));
        out
    };
    prog.pure_fields.get_or_init(|| with_called(prog, own)).get(name).expect("a pure")
}

/// The pures that publish a total with `declassify` when a pure is called: itself, or those it calls.
///
/// # Panics
///
/// When the program has no pure of this name.
#[must_use]
pub fn pure_publishes<'p>(prog: &'p Program, name: &str) -> &'p BTreeSet<String> {
    let own = having(|e| matches!(e.kind, ExprKind::Declassify { .. }));
    prog.pure_publishes.get_or_init(|| with_called(prog, own)).get(name).expect("a pure")
}

// The name of a pure, when there is such an expression in it.
fn having(is: impl Fn(&Expr) -> bool) -> impl Fn(&Pure) -> BTreeSet<String> {
    move |pure| {
        let mut has = false;
        walk_expr(&pure.body, &mut |e| has |= is(e));
        has.then(|| pure.name.clone()).into_iter().collect()
    }
}

/// Checks that a signature is checked by an effect, or by a pure that one calls: a check that a window makes is in the
/// hands of who is checked, and what is worked out at each start of the server is no check of a call. It is asked once each
/// method of an interface is a call of its pure, since one of a program may be named `verify` too.
///
/// # Errors
///
/// The first check of each item that is checked elsewhere.
pub fn check_signed(prog: &Program) -> Result<()> {
    let mut found = Found::default();
    let verifies = |e: &Expr| matches!(&e.kind, ExprKind::Method { name, .. } if name == "verify");
    let all = with_called(prog, having(verifies));
    for item in &prog.items {
        if matches!(item.kind, ItemKind::Effect(_) | ItemKind::Pure(_) | ItemKind::Versioned(_) | ItemKind::Test(_)) {
            continue;
        }
        let mut first = Ok(());
        walk_item(item, &mut |e| {
            let by = match &e.kind {
                _ if first.is_err() => return,
                ExprKind::Call { name, .. } if all.get(name).is_some_and(|by| !by.is_empty()) => {
                    format!("{} checks a signature with verify, which", written_name(name))
                }
                _ if verifies(e) => "verify".to_string(),
                _ => return,
            };
            first = fail_help(
                &e.span,
                format!("{by} is only available inside an effect"),
                "let an effect check it, write in the state what it found, and read it there",
            );
        });
        found.attempt(first);
    }
    found.settle()
}

/// The personal field an expression reads, as `Record.field`; none when it reads no such field.
#[must_use]
pub fn read_of_a_person(prog: &Program, e: &Expr) -> Option<String> {
    let ExprKind::Field { name, rec: Some(rec), .. } = &e.kind else { return None };
    (personal_of(prog, Some(rec), name) == Some(true)).then(|| format!("{rec}.{name}"))
}

// What is so of each pure, itself or through those it calls: `own` says what is of a pure itself.
fn with_called(prog: &Program, own: impl Fn(&Pure) -> BTreeSet<String>) -> HashMap<String, BTreeSet<String>> {
    let mut all: HashMap<String, BTreeSet<String>> = HashMap::with_capacity(prog.pures.len());
    for round in rounds(prog) {
        let mut found = BTreeSet::new();
        for name in round {
            let pure = prog.pure(name).expect("a pure");
            found.extend(own(pure));
            for called in calls(prog, pure) {
                found.extend(all.get(called).into_iter().flatten().cloned());
            }
        }
        all.extend(round.iter().map(|name| (name.clone(), found.clone())));
    }
    all
}

// The pures a pure calls, each once.
fn calls<'p>(prog: &'p Program, pure: &'p Pure) -> impl Iterator<Item = &'p str> {
    let mut made: BTreeSet<&str> = BTreeSet::new();
    walk_expr(&pure.body, &mut |e| {
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            made.insert(name);
        }
    });
    made.into_iter()
}

/// The pures of the program, each after the ones it calls. Those that call one another, however far round, are together:
/// what is so of one of them is so of each.
#[must_use]
pub fn rounds(prog: &Program) -> &[Vec<String>] {
    prog.pure_rounds.get_or_init(|| called_first(prog))
}

/// Whether a pure calls itself, or one that comes back to it; `round` is the one of `rounds` it is of.
#[must_use]
pub fn comes_back(prog: &Program, round: &[String]) -> bool {
    match round {
        [one] => calls(prog, prog.pure(one).expect("a pure")).any(|called| called == one),
        _ => true,
    }
}

// The pures that call one another together, each round after the ones it calls: as Tarjan finds them, with the walk kept
// apart from the stack, as a chain of pures is as long as a program makes it.
fn called_first(prog: &Program) -> Vec<Vec<String>> {
    struct Walk<'p> {
        name: &'p str,
        left: Vec<&'p str>,
        // The first met of the pures that this one comes back to.
        back: usize,
    }
    let mut order = Vec::new();
    // When each was met, and none once its round is known.
    let mut met: HashMap<&str, Option<usize>> = HashMap::with_capacity(prog.pures.len());
    let mut open: Vec<&str> = Vec::new();
    let mut path: Vec<Walk<'_>> = Vec::new();
    for start in prog.pures.keys() {
        let mut next = (!met.contains_key(start)).then_some(start);
        loop {
            if let Some(name) = next.take() {
                let at = met.len();
                met.insert(name, Some(at));
                open.push(name);
                let mut left: Vec<&str> = calls(prog, prog.pure(name).expect("a pure")).collect();
                left.reverse();
                path.push(Walk { name, left, back: at });
            }
            let Some(walk) = path.last_mut() else { break };
            if let Some(called) = walk.left.pop() {
                match met.get(called) {
                    None => next = Some(called),
                    Some(Some(at)) => walk.back = walk.back.min(*at),
                    Some(None) => {}
                }
                continue;
            }
            let Walk { name, back, .. } = path.pop().expect("the one walked");
            if let Some(caller) = path.last_mut() {
                caller.back = caller.back.min(back);
            }
            if met[name] == Some(back) {
                let from = open.iter().rposition(|one| *one == name).expect("met and open");
                let round = open.split_off(from);
                for one in &round {
                    met.insert(one, None);
                }
                order.push(round.into_iter().map(str::to_string).collect());
            }
        }
    }
    order
}
