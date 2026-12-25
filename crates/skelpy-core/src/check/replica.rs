//! A replica is a copy of a shared value that may be old: `replica listed of price`. That it is never mixed with the
//! value it copies is a rule of its kind, `Replica[T]`, which the type checker keeps where both are read. What is here is
//! the same rule where a pure or a function is given one of them, what an effect says it reads of one, and what a view
//! reads of one.

use super::interfaces::asks;
use super::program::Program;
use super::pure::{pure_reads, rounds};
use super::types::{ANY_SOURCE, TyKind};
use super::walk::{each_stmt, expr_names, line_names, walk_expr, walk_item, walk_stmts};
use crate::errors::{Result, Span, fail, fail_help};
use crate::syntax::ast::{self, Expr, ExprKind, ItemKind, Lambda, SType, Stmt, StmtKind};
use crate::syntax::show::{show_expr, show_type};
use std::collections::{BTreeSet, HashMap, HashSet};

/// `reads catalog[product]`: an effect says what it reads of a replica, which may be old, and which row, so the map and
/// the log say it, and a reader of the effect knows that what it read was a copy. A replica the effect writes itself is
/// current to it, and is not said. What a pure it calls reads of one is read whole.
///
/// # Errors
///
/// A read of a replica the effect does not say, or one it says and does not make.
pub fn check_reads(prog: &Program, effect: &ast::Effect) -> Result<()> {
    let replica = |name: &str| prog.shared_of(name).is_some_and(|shared| shared.replica_of.is_some());
    for read in &effect.reads {
        let Some(shared) = prog.shared_of(&read.name) else {
            return Err(prog.unknown("shared", &read.name, &read.span, prog.shared.keys()));
        };
        if shared.replica_of.is_none() {
            return fail_help(
                &read.span,
                format!("{} is not a replica: an effect reads it as it is now", read.name),
                format!(
                    "read a copy that may be old, replica copy of {0}, or read {0} itself without reads",
                    read.name
                ),
            );
        }
        if let Some(key) = &read.key
            && !matches!(&key.kind, ExprKind::Name(n) if n == "caller" || effect.params.iter().any(|param| param.name == *n))
        {
            return fail(
                &key.span,
                format!(
                    "reads {}[...] names its row by caller or a parameter, known before the effect runs",
                    read.name
                ),
            );
        }
    }
    let mut written = HashSet::new();
    each_stmt(&effect.body, &mut |stmt| {
        if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
            written.insert(path.root.clone());
        }
    });
    // What the body reads of each replica: a row, by the text of its key, or all of it.
    let mut rows: Vec<(String, String, Span)> = Vec::new();
    let mut whole: Vec<(String, Span)> = Vec::new();
    let mut keyed: HashSet<u32> = HashSet::new();
    walk_stmts(&effect.body, &mut |e| {
        match &e.kind {
            ExprKind::Index { a, i } if matches!(&a.kind, ExprKind::Name(n) if replica(n) && !written.contains(n)) => {
                let ExprKind::Name(n) = &a.kind else { unreachable!() };
                rows.push((n.clone(), show_expr(i), e.span.clone()));
                keyed.insert(a.id);
            }
            ExprKind::Name(n) if replica(n) && !written.contains(n) && !keyed.contains(&e.id) => {
                whole.push((n.clone(), e.span.clone()));
            }
            _ => {}
        }
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            for read in pure_reads(prog, name) {
                if replica(read) && !written.contains(read) {
                    whole.push((read.clone(), e.span.clone()));
                }
            }
        }
    });
    let mut used: HashSet<usize> = HashSet::new();
    let said = |name: &str, key: Option<&str>| -> Option<usize> {
        effect.reads.iter().position(|read| read.name == name && read.key.is_none()).or_else(|| {
            let key = key?;
            effect
                .reads
                .iter()
                .position(|read| read.name == name && read.key.as_ref().is_some_and(|said| show_expr(said) == key))
        })
    };
    let name = &effect.name;
    for (replica, key, span) in &rows {
        let Some(read) = said(replica, Some(key)) else {
            return fail_help(
                span,
                format!("effect {name} reads {replica}[{key}], a copy that may be old, and does not say it"),
                format!("effect {name}(...) reads {replica}[{key}]"),
            );
        };
        used.insert(read);
    }
    for (replica, span) in &whole {
        let Some(read) = said(replica, None) else {
            return fail_help(
                span,
                format!("effect {name} reads {replica}, a copy that may be old, and does not say it"),
                format!("effect {name}(...) reads {replica}"),
            );
        };
        used.insert(read);
    }
    for (index, read) in effect.reads.iter().enumerate() {
        if !used.contains(&index) && !asks(prog) {
            let key = read.key.as_ref().map(|key| format!("[{}]", show_expr(key))).unwrap_or_default();
            return fail_help(
                &read.span,
                format!("effect {name} says it reads {}{key}, and does not read it", read.name),
                "take the reads away",
            );
        }
    }
    Ok(())
}

// What a side of an operator was made from: what a call gives a name of the pure it is in, a copy that may be old of a
// value, or a value with a replica as it is now.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Given(String),
    Copy(String),
    Now(String),
}

// What each operator of a pure has on its two sides, and what it does with them: the call says whether they mix.
type Pairs = BTreeSet<(Side, Side, &'static str)>;

/// Checks that no copy is mixed with the value it copies by a pure or a function that is given one of them, or both:
/// `same(listed)` with `pure same(n: Int) -> Bool { n == price }`, as `listed == price` is not written.
///
/// # Errors
///
/// The first call that would, or the operator of a function.
pub fn check_mixed(prog: &Program) -> Result<()> {
    if prog.shared.keys().all(|name| prog.shared_of(name).is_none_or(|shared| shared.replica_of.is_none())) {
        return Ok(());
    }
    let mut pures: HashMap<&str, Pairs> = HashMap::new();
    for round in rounds(prog) {
        loop {
            let mut more = false;
            for name in round {
                let pure = prog.pure(name).expect("a pure");
                let mut parts = Vec::new();
                walk_expr(&pure.body, &mut |e| parts.push(e));
                let given = pure.params.iter().map(|param| (&*param.name, [Side::Given(param.name.clone())].into()));
                let body = Body::new(prog, &pures, &[], parts, given.collect());
                let mut pairs = Pairs::new();
                body.mixes(&mut |_, one, other, does| {
                    if matches!((&one, &other), (Side::Given(_), _) | (_, Side::Given(_))) {
                        pairs.insert((one, other, does));
                    }
                    Ok(())
                })?;
                more |= pures.insert(name, pairs.clone()).is_none_or(|before| before != pairs);
            }
            if !more {
                break;
            }
        }
    }
    for item in &prog.items {
        // A test may compare the two, since it says what the program should have done.
        if matches!(item.kind, ItemKind::Test(_)) {
            continue;
        }
        let mut parts = Vec::new();
        walk_item(item, &mut |e| parts.push(e));
        let lines = if let ItemKind::Effect(effect) = &item.kind { effect.body.as_slice() } else { &[] };
        Body::new(prog, &pures, lines, parts, HashMap::new()).mixes(&mut |e, one, other, does| {
            let ((Side::Copy(copy), Side::Now(source)) | (Side::Now(source), Side::Copy(copy))) = (one, other) else {
                return Ok(());
            };
            let help = "a replica may be old; read the current value, or keep to the copy";
            if copy == ANY_SOURCE {
                return fail_help(&e.span, format!("a copy that may be old is not {does} with {source}"), help);
            }
            if copy != source {
                return Ok(());
            }
            let of =
                |name: &&str| prog.shared_of(name).is_some_and(|shared| shared.replica_of.as_ref() == Some(&source));
            let replica = prog.shared.keys().find(of).unwrap_or("a replica");
            let mixed = format!("{replica} is a replica of {source}, and it is not {does} with it");
            match &e.kind {
                ExprKind::Call { name, .. } => fail_help(&e.span, format!("{name} would mix them: {mixed}"), help),
                _ => fail_help(&e.span, mixed, help),
            }
        })?;
    }
    Ok(())
}

// A body read for what is on the two sides of each operator. The kind of a value says which copies it was made from, but
// for what a name was given by a call: that, `names` says.
struct Body<'a, 'p> {
    prog: &'a Program,
    pures: &'p HashMap<&'a str, Pairs>,
    parts: Vec<&'a Expr>,
    names: HashMap<&'a str, BTreeSet<Side>>,
    functions: HashMap<&'a str, Vec<&'a Lambda>>,
}

impl<'a, 'p> Body<'a, 'p> {
    fn new(
        prog: &'a Program,
        pures: &'p HashMap<&'a str, Pairs>,
        stmts: &'a [Stmt],
        parts: Vec<&'a Expr>,
        names: HashMap<&'a str, BTreeSet<Side>>,
    ) -> Body<'a, 'p> {
        let mut body = Body { prog, pures, parts, names, functions: HashMap::new() };
        let mut bound: Vec<(&str, &Expr)> = Vec::new();
        each_stmt(stmts, &mut |line| bound.extend(line_names(line)));
        for part in &body.parts {
            bound.extend(expr_names(part));
            if let ExprKind::Block(lines) = &part.kind {
                each_stmt(lines, &mut |line| bound.extend(line_names(line)));
            }
        }
        for (name, value) in &bound {
            let functions = body.functions_of(value);
            if !functions.is_empty() {
                body.functions.entry(name).or_default().extend(functions);
            }
        }
        let calls = body.calls();
        loop {
            let mut more = false;
            for (name, value) in &bound {
                more |= body.gets(name, body.given(value));
            }
            for (name, values, reads) in &calls {
                let sides = values.iter().flat_map(|value| body.sides(value)).chain(reads.iter().cloned()).collect();
                more |= body.gets(name, sides);
            }
            if !more {
                return body;
            }
        }
    }

    // What a name was given beside what was known of it, and whether that is more.
    fn gets(&mut self, name: &'a str, sides: BTreeSet<Side>) -> bool {
        let known = self.names.entry(name).or_default();
        let before = known.len();
        known.extend(sides);
        known.len() > before
    }

    // The functions a value may be, by its name or where it is written.
    fn functions_of(&self, e: &'a Expr) -> Vec<&'a Lambda> {
        if !self.prog.types.get(&e.id).is_some_and(|ty| matches!(ty.kind, TyKind::Func(..))) {
            return Vec::new();
        }
        let mut out = Vec::new();
        walk_expr(e, &mut |part| match &part.kind {
            ExprKind::Lambda(function) => out.push(&**function),
            ExprKind::Name(n) => out.extend(self.functions.get(n.as_str()).into_iter().flatten()),
            _ => {}
        });
        out
    }

    // What each function of the body is given: the name that holds it there, the values that may be it, and what a pure
    // that takes the function reads, which it may give it too.
    fn calls(&self) -> Vec<(&'a str, Vec<&'a Expr>, BTreeSet<Side>)> {
        let mut out = Vec::new();
        for part in &self.parts {
            let (first, args, reads) = match &part.kind {
                ExprKind::Apply { of, args } => {
                    for function in self.functions_of(of) {
                        let given = function.params.iter().zip(args);
                        out.extend(given.map(|(param, arg)| (&*param.name, vec![arg], BTreeSet::new())));
                    }
                    continue;
                }
                ExprKind::Method { recv, args, .. } => (Some(&**recv), args, BTreeSet::new()),
                ExprKind::Call { name, args, .. } if self.prog.pures.contains(name) => (None, args, self.read_by(name)),
                _ => continue,
            };
            for function in args.iter().flat_map(|arg| self.functions_of(arg)) {
                let given: Vec<&Expr> = first.into_iter().chain(args).collect();
                out.extend(function.params.iter().map(|param| (&*param.name, given.clone(), reads.clone())));
            }
        }
        out
    }

    fn read_by(&self, pure: &str) -> BTreeSet<Side> {
        let shared = |name: &&String| self.prog.shared_of(name).is_some();
        pure_reads(self.prog, pure).iter().filter(shared).map(|name| side_of(self.prog, name)).collect()
    }

    // What the names a value reads were given.
    fn given(&self, e: &'a Expr) -> BTreeSet<Side> {
        let mut out = BTreeSet::new();
        walk_expr(e, &mut |part| {
            if let ExprKind::Name(n) = &part.kind {
                out.extend(self.names.get(n.as_str()).into_iter().flatten().cloned());
            }
        });
        out
    }

    fn sides(&self, e: &'a Expr) -> BTreeSet<Side> {
        let mut out = self.given(e);
        if let Some(ty) = self.prog.types.get(&e.id) {
            out.extend(ty.marks.copies.iter().cloned().map(Side::Copy));
            out.extend(ty.marks.sources.iter().cloned().map(Side::Now));
        }
        out
    }

    // Each pair of what the two sides of an operator were made from, of the body's own and of those of the pures it calls,
    // with what they are given; and what the operator does with them.
    fn mixes(&self, see: &mut impl FnMut(&'a Expr, Side, Side, &'static str) -> Result<()>) -> Result<()> {
        for part in &self.parts {
            match &part.kind {
                ExprKind::Binop { op, a, b } if op != "and" && op != "or" => {
                    let compares = matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=");
                    let others = self.sides(b);
                    for one in self.sides(a) {
                        for other in &others {
                            let does = if compares { "compared" } else { "combined" };
                            see(part, one.clone(), other.clone(), does)?;
                        }
                    }
                }
                ExprKind::Call { name, args, .. } => {
                    let (Some(pure), Some(pairs)) = (self.prog.pure(name), self.pures.get(name.as_str())) else {
                        continue;
                    };
                    let given: Vec<BTreeSet<Side>> = args.iter().map(|arg| self.sides(arg)).collect();
                    let is = |side: &Side| match side {
                        Side::Given(name) => {
                            let at = pure.params.iter().position(|param| param.name == *name);
                            at.and_then(|at| given.get(at)).cloned().unwrap_or_default()
                        }
                        side => BTreeSet::from([side.clone()]),
                    };
                    for (one, other, does) in pairs {
                        let others = is(other);
                        for one in is(one) {
                            for other in &others {
                                see(part, one.clone(), other.clone(), does)?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

// What is read of a shared value: of a replica a copy of another, and of any other what it is now.
fn side_of(prog: &Program, name: &str) -> Side {
    match prog.shared_of(name).and_then(|shared| shared.replica_of.clone()) {
        Some(source) => Side::Copy(source),
        None => Side::Now(name.to_string()),
    }
}

/// The kind of a replica's rows, a record, as the replica or what it copies says it: `shared products: List[Product]`.
#[must_use]
pub fn replica_record<'p>(prog: &'p Program, name: &str) -> Option<&'p SType> {
    let replica = prog.shared_of(name)?;
    let said = replica.ty.as_ref().or_else(|| prog.shared_of(replica.replica_of.as_ref()?)?.ty.as_ref())?;
    let arg = said.args.first().filter(|_| said.name == "List")?;
    prog.records.contains(&arg.name).then_some(arg)
}

/// `title = catalog[course].title` in a view: a window is sent the field of a row of a replica, a copy that may be old,
/// beside the row it sees. The row is found by a field the view shows, so the window learns nothing of what it hides,
/// and what is sent is what every window may see of the replica's row: a field that a view of its record shows to
/// anyone.
///
/// # Errors
///
/// The first lookup that does not hold.
pub fn check_lookups(prog: &Program, view: &ast::View) -> Result<()> {
    let Some(record) = prog.record(&view.of.name) else { return Ok(()) };
    for lookup in &view.lookups {
        let span = &lookup.span;
        let Some(shared) = prog.shared_of(&lookup.replica) else {
            return Err(prog.unknown("shared", &lookup.replica, span, prog.shared.keys()));
        };
        let Some(source) = &shared.replica_of else {
            return fail_help(
                span,
                format!("{} is not a replica: a view reads a row of a copy that may be old", lookup.replica),
                format!("replica copy of {}, written by the effects that keep it", lookup.replica),
            );
        };
        if record.fields.iter().any(|field| field.name == lookup.name) {
            return fail(
                span,
                format!(
                    "{} is a field of {}, and a field read from a replica takes another name",
                    lookup.name, record.name
                ),
            );
        }
        let Some(key) = record.fields.iter().find(|field| field.name == lookup.key) else {
            return Err(prog.not_a_field(&lookup.key, record, span));
        };
        if !ast::is_named(&view.fields, &lookup.key) {
            return fail_help(
                span,
                format!(
                    "{} is not in view {}, and a row of {} is found by a field the view shows",
                    lookup.key, view.name, lookup.replica
                ),
                format!("show {} in {}", lookup.key, view.name),
            );
        }
        if key.personal.is_some() {
            return fail(
                span,
                format!("{} is personal, and the row read by it would tell every window something of it", lookup.key),
            );
        }
        if key.ty.name != "Id" {
            return fail(
                span,
                format!(
                    "{} is read by the id of a row, an Id, and {} is {}",
                    lookup.replica,
                    lookup.key,
                    show_type(&key.ty)
                ),
            );
        }
        let Some(SType { name: rows, .. }) = replica_record(prog, &lookup.replica) else {
            return fail_help(
                span,
                format!("{} does not say what its rows are", lookup.replica),
                format!("shared {source}: List[Row] = []"),
            );
        };
        let copied = prog.record(rows).expect("a record");
        let Some(found) = copied.fields.iter().find(|field| field.name == lookup.field) else {
            return Err(prog.not_a_field(&lookup.field, copied, span));
        };
        let open = prog.views.keys().map(|name| prog.view(name).expect("a view")).any(|other| {
            other.of.name == *rows
                && ast::is_named(&other.fields, &lookup.field)
                && matches!(other.allow.as_ref().map(|allow| &allow.kind), Some(ExprKind::Name(n)) if n == "anyone")
        });
        if found.personal.is_some() || !open {
            return fail_help(
                span,
                format!(
                    "{} of {rows} is not shown to anyone, and {} would show it to whoever sees a row",
                    lookup.field, view.name
                ),
                format!("show {} in a view of {rows} that allows anyone", lookup.field),
            );
        }
    }
    Ok(())
}
