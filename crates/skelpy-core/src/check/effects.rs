//! What an effect touches: the rows it names, by a parameter, by `caller`, or by an identity it makes; the collections
//! and scalars it holds whole; and what it must lock and does not. From them, what it holds while it runs.

use super::expr::makes_id;
use super::program::{Mode, Program, QueueNeed, RowOf, Within};
use super::pure::{Rows, pure_reads, pure_rows};
use super::walk::{children, inner_blocks, stmt_exprs, walk_expr, walk_ui};
use crate::errors::Span;
use crate::syntax::ast::{self, Expr, ExprKind, Pattern, Step, Stmt, StmtKind};
use crate::syntax::show::show_written;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

// What a name of an effect stands for, when a row it names is known before the effect runs, or is new.
#[derive(Clone, PartialEq, Eq)]
enum Origin {
    // What a call gives, or a part of it.
    Given(RowOf),
    // An identity it makes.
    Fresh,
}

/// The pures a window may run for a screen: each it reads, and each those call.
#[must_use]
pub fn reachable_pures(prog: &Program, screen: &ast::Screen) -> Vec<String> {
    fn consider(prog: &Program, name: &str, names: &mut Vec<String>) {
        if names.iter().any(|one| one == name) {
            return;
        }
        let Some(pure) = prog.pure(name) else { return };
        names.push(name.to_string());
        walk_expr(&pure.body, &mut |e| match &e.kind {
            ExprKind::Preview { name, .. } | ExprKind::Call { name, .. } | ExprKind::Name(name)
                if prog.pures.contains(name) =>
            {
                consider(prog, name, names);
            }
            _ => {}
        });
    }
    let mut names = Vec::new();
    walk_ui(&screen.ui, &mut |e| match &e.kind {
        ExprKind::Preview { name, .. } | ExprKind::Call { name, .. } | ExprKind::Name(name)
            if prog.pures.contains(name) =>
        {
            consider(prog, name, &mut names);
        }
        _ => {}
    });
    names
}

/// A row an effect touches, as a mistake names it: `orders[id]`.
#[must_use]
pub fn show_identity(key: &str) -> String {
    let (collection, who) = key.split_once('\0').unwrap_or((key, ""));
    // What a call is given is shown as it is written, and may have a colon in it.
    let name = who.rsplit_once('\0').or_else(|| who.rsplit_once(':')).map_or(who, |(_, name)| name);
    format!("{collection}[{name}]")
}

/// What an effect touches, and what it must lock and does not.
#[derive(Debug, Default)]
pub struct Analysis {
    /// What it holds while it runs.
    pub needs: Vec<QueueNeed>,
    /// Each collection it reads whole without locking it, where it first does.
    pub missing: Vec<(String, Span)>,
    /// Each row it touches, `collection\0who`: who is `caller`, `param:name` or a part of it, `param:name?`, `fresh:name`
    /// of an identity it makes, or `arg:` and where it is written of what it gives an effect it calls and is none of
    /// these.
    pub identities: BTreeSet<String>,
    /// What names each row that a call says, `caller` and `param:` of the identities.
    pub given: BTreeMap<String, RowOf>,
    /// What it and the effects it calls touch whole, the scalars and the collections they lock, in order.
    pub whole: Vec<String>,
}

fn add(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|one| one == name) {
        list.push(name.to_string());
    }
}

// The part of what a call gives that the steps lead to, `id` of `some(id)`, and the steps that are left where the call
// does not write it apart; none where it gives nothing there.
fn part_of<'e, 's>(arg: &'e Expr, within: &'s [Within]) -> Option<(&'e Expr, &'s [Within])> {
    let Some((step, rest)) = within.split_first() else { return Some((arg, within)) };
    match (&arg.kind, step) {
        (ExprKind::Some(held) | ExprKind::Ok(held), Within::Held) => part_of(held, rest),
        (ExprKind::None, Within::Held) => None,
        (ExprKind::Tuple(held), Within::Field(place)) => part_of(held.get(place.parse::<usize>().ok()?)?, rest),
        (ExprKind::Record { fields, .. }, Within::Field(name)) => {
            fields.iter().find(|one| one.name == *name).map_or(Some((arg, within)), |one| part_of(&one.value, rest))
        }
        _ => Some((arg, within)),
    }
}

// What names a row, `RowOf`, as its identity says it.
fn who_is(row: &RowOf) -> String {
    if row.param == "caller" { row.param.clone() } else { format!("param:{row}") }
}

// The names of the lines being read: what each local is, and how often each effect was called on the way to them.
#[derive(Clone, Default)]
struct Names {
    origin: HashMap<String, Origin>,
    // What each name that was given an origin had before, so that a name ends with the lines that see it.
    before: Vec<(String, Option<Origin>)>,
    calls: HashMap<String, usize>,
}

impl Names {
    fn set(&mut self, name: &str, origin: Option<Origin>) {
        let was = match origin {
            Some(origin) => self.origin.insert(name.to_string(), origin),
            None => self.origin.remove(name),
        };
        self.before.push((name.to_string(), was));
    }

    // Ends the names made since a place of `before`.
    fn end(&mut self, from: usize) {
        while self.before.len() > from {
            let (name, was) = self.before.pop().expect("a name");
            match was {
                Some(was) => _ = self.origin.insert(name, was),
                None => _ = self.origin.remove(&name),
            }
        }
    }

    // What a call says, or the part of it that an expression reads.
    fn given(&self, e: &Expr) -> Option<RowOf> {
        match &e.kind {
            ExprKind::Name(name) if name == "caller" => Some(RowOf::whole(name)),
            ExprKind::Name(name) => match self.origin.get(name)? {
                Origin::Given(row) => Some(row.clone()),
                Origin::Fresh => None,
            },
            ExprKind::Field { a, name, .. } => Some(self.given(a)?.part([Within::Field(name.clone())])),
            ExprKind::Try(a) => Some(self.given(a)?.part([Within::Held])),
            _ => None,
        }
    }

    fn origin_of(&self, e: &Expr) -> Option<Origin> {
        match &e.kind {
            _ if makes_id(e) => Some(Origin::Fresh),
            ExprKind::Name(name) if self.origin.get(name) == Some(&Origin::Fresh) => Some(Origin::Fresh),
            _ => self.given(e).map(Origin::Given),
        }
    }

    // The name that a row's identity is of: what a call says, or an identity made here.
    fn row_identity(&self, e: &Expr) -> Option<String> {
        if let Some(row) = self.given(e) {
            return Some(who_is(&row));
        }
        match &e.kind {
            ExprKind::Name(name) if self.origin.get(name) == Some(&Origin::Fresh) => Some(format!("fresh:{name}")),
            _ => None,
        }
    }

    // The names that an `is` gives what it finds: a part of what it asks of.
    fn found(&mut self, a: &Expr, pattern: &Pattern) {
        match pattern {
            Pattern::Some(name) | Pattern::Ok(name) => {
                let held = self.given(a).map(|row| Origin::Given(row.part([Within::Held])));
                self.set(name, held);
            }
            Pattern::Held(name) => self.set(name, self.origin_of(a)),
            Pattern::Err(name) => self.set(name, None),
            Pattern::Tag(_, names) => names.iter().for_each(|name| self.set(name, None)),
            Pattern::Shape(asks) => {
                if let Some(name) = &asks.held {
                    self.set(name, self.origin_of(a));
                }
            }
            Pattern::None => {}
        }
    }
}

/// What the effects of a program touch, each worked out once: an effect that calls another touches the rows of that one
/// as it names them, and however many ways lead to it.
pub struct Touched<'p> {
    prog: &'p Program,
    // What each touches in its own names, its rows and what it holds whole.
    known: HashMap<&'p str, Rc<Analysis>>,
    reading: HashSet<&'p str>,
}

struct Walk<'a, 'p> {
    touched: &'a mut Touched<'p>,
    prog: &'p Program,
    effect: &'p ast::Effect,
    locked: HashSet<String>,
    scalars: Vec<String>,
    // The rows it touches by what a call says, each once: the collection, and what names the row.
    rows: Vec<(String, RowOf)>,
    identities: BTreeSet<String>,
    given: BTreeMap<String, RowOf>,
    whole: Vec<String>,
    missing: Vec<(String, Span)>,
    seen_missing: HashSet<String>,
}

impl Walk<'_, '_> {
    // Whether a collection holds rows of the domain the effect works in, which it reads as that domain's: no row of it
    // is a second row, and none is held but the root.
    fn in_domain(&self, collection: &str) -> bool {
        self.effect
            .domain
            .as_ref()
            .is_some_and(|domain| self.prog.domains.of(collection).is_some_and(|(roots, _)| roots == domain.collection))
    }

    // A row, by what a call says.
    fn note_given(&mut self, collection: &str, row: RowOf) {
        let key = format!("{collection}\0{}", who_is(&row));
        self.identities.insert(key.clone());
        self.given.insert(key, row);
    }

    // The rows an effect it calls touches, as this one names them: by what it gives, and the rows made there, or found by
    // what is worked out there, are others at each call.
    fn absorb(&mut self, name: &str, args: &[Expr], names: &mut Names) {
        let Some(callee) = self.prog.effect(name) else { return };
        let found = self.touched.of(callee);
        let call = names.calls.entry(name.to_string()).or_default();
        *call += 1;
        let call = *call;
        for key in &found.identities {
            let (collection, who) = key.split_once('\0').unwrap_or((key, ""));
            let who = if who.starts_with("param:") {
                let row = &found.given[key];
                let at = callee.params.iter().filter(|one| !one.secret).position(|one| one.name == row.param);
                let Some((arg, within)) = at.and_then(|at| part_of(args.get(at)?, &row.within)) else { continue };
                if let Some(given) = names.given(arg) {
                    self.note_given(collection, given.part(within.iter().cloned()));
                    continue;
                }
                let part = &RowOf { param: String::new(), within: within.to_vec() }.to_string();
                match names.row_identity(arg) {
                    Some(who) if part.is_empty() => who,
                    _ => format!("arg:{}:{}\0{}{part}", arg.span.line, arg.span.col, show_written(arg)),
                }
            } else if who == "caller" {
                self.note_given(collection, RowOf::whole(who));
                continue;
            } else if let Some(made) = who.strip_prefix("fresh:") {
                format!("fresh:{name}.{call}:{made}")
            } else if let Some(given) = who.strip_prefix("arg:") {
                format!("arg:{name}.{call}:{given}")
            } else {
                who.to_string()
            };
            self.identities.insert(format!("{collection}\0{who}"));
        }
        for name in &found.whole {
            add(&mut self.whole, name);
        }
    }

    fn demand(&mut self, name: &str, span: &Span) {
        if self.in_domain(name) || self.locked.contains(name) || !self.seen_missing.insert(name.to_string()) {
            return;
        }
        self.missing.push((name.to_string(), span.clone()));
    }

    // A replica is a copy that may be old. Reading it is not a second row and takes no lock: that it may be old is what
    // it says. What is refused is mixing it with the value it copies.
    fn replica(&self, name: &str) -> bool {
        self.prog.shared_of(name).is_some_and(|shared| shared.replica_of.is_some())
    }

    // A row of a collection that the effect holds whole is held with it, however many of them it touches.
    fn row(&mut self, collection: &str, index: &Expr, names: &Names, span: &Span) {
        if self.in_domain(collection) || self.locked.contains(collection) {
            return;
        }
        if let Some(row) = names.given(index) {
            self.note_given(collection, row.clone());
            if !self.rows.iter().any(|(list, one)| list == collection && *one == row) {
                self.rows.push((collection.to_string(), row));
            }
            return;
        }
        match names.row_identity(index) {
            Some(who) => _ = self.identities.insert(format!("{collection}\0{who}")),
            None if makes_id(index) => {}
            None => self.demand(collection, span),
        }
    }

    fn expr(&mut self, e: &Expr, names: &mut Names, as_index_base: bool) {
        let from = names.before.len();
        self.read(e, names, as_index_base);
        // What an `is` names is seen by what follows it in its condition, and in the lines the condition is of.
        let goes_on = match &e.kind {
            ExprKind::Is { .. } => true,
            ExprKind::Binop { op, .. } => op == "and",
            _ => false,
        };
        if !goes_on {
            names.end(from);
        }
    }

    fn read(&mut self, e: &Expr, names: &mut Names, as_index_base: bool) {
        let prog = self.prog;
        if let ExprKind::Call { name, args, .. } = &e.kind {
            self.absorb(name, args, names);
        }
        if let ExprKind::Name(n) = &e.kind
            && self.replica(n)
        {
            return;
        }
        if let ExprKind::Index { a, i } = &e.kind
            && let ExprKind::Name(n) = &a.kind
            && self.replica(n)
        {
            self.expr(i, names, false);
            return;
        }
        if let ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args, .. } = &e.kind
            && prog.pures.contains(name)
            && !prog.effects.contains(name)
        {
            for read in pure_reads(prog, name).iter().filter(|read| !prog.is_collection(read)) {
                add(&mut self.scalars, read);
            }
            // A row that a pure finds by what it is given is a row of the effect's, as if it read it here.
            for (list, rows) in pure_rows(prog, name) {
                if self.replica(list) {
                    continue;
                }
                let Rows::Given(rows) = rows else {
                    self.demand(list, &e.span);
                    continue;
                };
                for at in rows {
                    match args.get(*at) {
                        Some(key) => self.row(list, key, names, &e.span),
                        None => self.demand(list, &e.span),
                    }
                }
            }
        }
        if let ExprKind::Name(n) = &e.kind
            && !as_index_base
        {
            if prog.is_collection(n) {
                self.demand(n, &e.span);
            } else if prog.shared.contains(n) {
                add(&mut self.scalars, n);
            }
        }
        if let ExprKind::Index { a, i } = &e.kind
            && let ExprKind::Name(n) = &a.kind
            && prog.is_collection(n)
        {
            self.row(n, i, names, &e.span);
            self.expr(a, names, true);
            self.expr(i, names, false);
            return;
        }
        if let ExprKind::Block(lines) = &e.kind {
            for line in lines {
                self.stmt(line, names);
            }
            return;
        }
        for child in children(e) {
            self.expr(child, names, false);
        }
        if let ExprKind::Is { a, pattern } = &e.kind {
            names.found(a, pattern);
        }
    }

    // A statement's own rows first, a write's or a drop's; then each expression it holds, what a `let` binds, and the
    // blocks it holds, each with its own names.
    fn stmt(&mut self, stmt: &Stmt, names: &mut Names) {
        let prog = self.prog;
        if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
            let index = path.steps.iter().find_map(|step| match step {
                Step::Index(i) => Some(i),
                Step::Field { .. } => None,
            });
            let root = &path.root;
            let write = matches!(stmt.kind, StmtKind::Write { .. });
            match index {
                None if write && prog.is_collection(root) => self.demand(root, &stmt.span),
                None if write && prog.shared.contains(root) => add(&mut self.scalars, root),
                Some(i) if prog.shared.contains(root) => self.row(root, i, names, &stmt.span),
                _ => {}
            }
        }
        let from = names.before.len();
        for e in stmt_exprs(stmt) {
            self.expr(e, names, false);
        }
        // What a condition names is seen by the lines it is of, and what any other line asks by that line alone.
        if !matches!(stmt.kind, StmtKind::If { .. } | StmtKind::While { .. }) {
            names.end(from);
        }
        // A `let` is what its value is, whatever a local of its name was before; what a line may change, and each item of
        // a list, are no name of a row.
        match &stmt.kind {
            StmtKind::Let { name, expr, .. } => names.set(name, names.origin_of(expr)),
            StmtKind::Var { name, .. } | StmtKind::For { item: name, .. } | StmtKind::Each { item: name, .. } => {
                names.set(name, None);
            }
            _ => {}
        }
        if let StmtKind::Call { name, args, .. } = &stmt.kind {
            self.absorb(name, args, names);
        }
        let blocks = inner_blocks(stmt);
        if blocks.is_empty() {
            return;
        }
        // What a block makes ends with it, a branch of an `if` or the body of a `for`. Of two branches one runs, so an effect
        // both call is called as often as in the one that calls it most.
        let calls = std::mem::take(&mut names.calls);
        let mut most = calls.clone();
        for block in blocks {
            names.calls.clone_from(&calls);
            let from = names.before.len();
            for s in block {
                self.stmt(s, names);
            }
            names.end(from);
            for (effect, calls) in names.calls.drain() {
                let one = most.entry(effect).or_default();
                *one = calls.max(*one);
            }
        }
        names.calls = most;
        names.end(from);
    }
}

impl<'p> Touched<'p> {
    /// What the effects of a program touch, none of them read yet.
    #[must_use]
    pub fn new(prog: &'p Program) -> Touched<'p> {
        Touched { prog, known: HashMap::new(), reading: HashSet::new() }
    }

    /// What an effect touches, and what it must lock and does not.
    pub fn of(&mut self, effect: &'p ast::Effect) -> Rc<Analysis> {
        if let Some(known) = self.known.get(effect.name.as_str()) {
            return known.clone();
        }
        // One that calls itself is refused where it does.
        if !self.reading.insert(&effect.name) {
            return Rc::default();
        }
        let found = Rc::new(self.read(effect));
        self.reading.remove(effect.name.as_str());
        self.known.insert(&effect.name, found.clone());
        found
    }

    fn read(&mut self, effect: &'p ast::Effect) -> Analysis {
        let prog = self.prog;
        let whole: Vec<String> = effect.locks.iter().map(|lock| lock.name.clone()).collect();
        let mut walk = Walk {
            touched: self,
            prog,
            effect,
            locked: whole.iter().cloned().collect(),
            scalars: Vec::new(),
            rows: Vec::new(),
            identities: BTreeSet::new(),
            given: BTreeMap::new(),
            whole,
            missing: Vec::new(),
            seen_missing: HashSet::new(),
        };
        let origin =
            effect.params.iter().map(|param| (param.name.clone(), Origin::Given(RowOf::whole(&param.name)))).collect();
        let mut names = Names { origin, ..Names::default() };
        // An effect of a domain touches its root, whether its body reads it or not.
        if let Some(domain) = &effect.domain {
            let key = Expr::new(domain.span.clone(), ExprKind::Name(domain.param.clone()));
            walk.row(&domain.collection, &key, &names, &domain.span);
        }
        for stmt in &effect.body {
            walk.stmt(stmt, &mut names);
        }
        let mut needs = Vec::new();
        for name in &walk.scalars {
            needs.push(QueueNeed {
                level: 0,
                key: format!("0:{name}"),
                name: name.clone(),
                mode: Mode::Exclusive,
                row: None,
            });
        }
        for ast::Named { name, .. } in &effect.locks {
            needs.push(QueueNeed {
                level: 2,
                key: format!("2:{name}"),
                name: name.clone(),
                mode: Mode::Exclusive,
                row: None,
            });
        }
        // A row is held alone, and its collection with an intent: two calls on one row take turns, calls on other rows of it
        // run together, and `locks` of the collection, which is exclusive there, waits for all of them.
        let mut intents: HashSet<String> = HashSet::new();
        for (collection, row) in &walk.rows {
            if !effect.locks.iter().any(|one| one.name == *collection) && intents.insert(collection.clone()) {
                needs.push(QueueNeed {
                    level: 2,
                    key: format!("2:{collection}"),
                    name: collection.clone(),
                    mode: Mode::Intent,
                    row: None,
                });
            }
            needs.push(QueueNeed {
                level: 3,
                key: format!("3:{collection}:{row}"),
                name: collection.clone(),
                mode: Mode::Exclusive,
                row: Some(row.clone()),
            });
        }
        // The collections of the domain's rows are held with an intent, so a call in another domain runs beside it.
        if let Some(domain) = &effect.domain {
            for (collection, (roots, _)) in prog.domains.kept.iter() {
                if *roots == domain.collection && intents.insert(collection.to_string()) {
                    needs.push(QueueNeed {
                        level: 2,
                        key: format!("2:{collection}"),
                        name: collection.to_string(),
                        mode: Mode::Intent,
                        row: None,
                    });
                }
            }
        }
        let scalars = std::mem::take(&mut walk.scalars);
        for name in &scalars {
            add(&mut walk.whole, name);
        }
        // What an effect it calls holds whole is held so by this one too, and no row of it is one apart.
        let Walk { missing, mut identities, given, whole, .. } = walk;
        identities.retain(|key| !whole.iter().any(|held| key.split('\0').next() == Some(held.as_str())));
        Analysis { needs, missing, identities, given, whole }
    }
}
