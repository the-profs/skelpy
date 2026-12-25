//! What an effect touches: the rows it names, by a parameter, by `caller`, or by an identity it makes; the collections
//! and scalars it holds whole; and what it must lock and does not. From them, what it holds while it runs.

use super::expr::makes_id;
use super::program::{Mode, Program, QueueNeed};
use super::pure::{Rows, pure_reads, pure_rows};
use super::walk::{children, inner_blocks, stmt_exprs, walk_expr, walk_ui};
use crate::errors::Span;
use crate::syntax::ast::{self, Expr, ExprKind, Step, Stmt, StmtKind};
use crate::syntax::show::show_written;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Param,
    Fresh,
    Other,
}

/// The pures a window may run for a screen: each it reads, and each those call, that reads nothing only the server
/// holds.
#[must_use]
pub fn reachable_pures(prog: &Program, screen: &ast::Screen) -> Vec<String> {
    fn consider(prog: &Program, name: &str, names: &mut Vec<String>) {
        if names.iter().any(|one| one == name) || prog.server_pures.contains(name) {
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
    /// Each row it touches, `collection\0who`: who is `caller`, `param:name`, `fresh:name` of an identity it makes, or
    /// `arg:` and where it is written of what it gives an effect it calls and is no name of these.
    pub identities: BTreeSet<String>,
    /// What it and the effects it calls touch whole, the scalars and the collections they lock, in order.
    pub whole: Vec<String>,
}

fn add(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|one| one == name) {
        list.push(name.to_string());
    }
}

fn origin_of(e: &Expr, origin: &HashMap<String, Origin>) -> Origin {
    match &e.kind {
        _ if makes_id(e) => Origin::Fresh,
        ExprKind::Name(n) => match origin.get(n) {
            Some(Origin::Param) => Origin::Param,
            Some(Origin::Fresh) => Origin::Fresh,
            _ => Origin::Other,
        },
        _ => Origin::Other,
    }
}

fn index_param(e: &Expr, origin: &HashMap<String, Origin>) -> Option<String> {
    match &e.kind {
        ExprKind::Name(n) if origin.get(n) == Some(&Origin::Param) || n == "caller" => Some(n.clone()),
        _ => None,
    }
}

fn row_identity(expr: &Expr, origin: &HashMap<String, Origin>) -> Option<String> {
    let ExprKind::Name(n) = &expr.kind else { return None };
    if n == "caller" {
        return Some("caller".into());
    }
    match origin.get(n) {
        Some(Origin::Param) => Some(format!("param:{n}")),
        Some(Origin::Fresh) => Some(format!("fresh:{n}")),
        _ => None,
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

// The names of the lines being read: what each local is, and how often each effect was called on the way to them.
#[derive(Clone, Default)]
struct Names {
    origin: HashMap<String, Origin>,
    calls: HashMap<String, usize>,
}

struct Walk<'a, 'p> {
    touched: &'a mut Touched<'p>,
    prog: &'p Program,
    effect: &'p ast::Effect,
    locked: HashSet<String>,
    scalars: Vec<String>,
    rows: Vec<(String, String)>,
    identities: BTreeSet<String>,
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

    fn note_row(&mut self, collection: &str, index: &Expr, origin: &HashMap<String, Origin>) {
        if let Some(who) = row_identity(index, origin) {
            self.identities.insert(format!("{collection}\0{who}"));
        }
    }

    // The rows an effect it calls touches, as this one names them: by what it gives, and the rows made there, or found by
    // what is worked out there, are others at each call.
    fn absorb(&mut self, name: &str, args: &[Expr], names: &mut Names) {
        let Some(callee) = self.prog.effect(name) else { return };
        let found = self.touched.of(callee);
        let call = names.calls.entry(name.to_string()).or_default();
        *call += 1;
        for key in &found.identities {
            let (collection, who) = key.split_once('\0').unwrap_or((key, ""));
            let who = if let Some(param) = who.strip_prefix("param:") {
                let arg = callee
                    .params
                    .iter()
                    .filter(|one| !one.secret)
                    .position(|one| one.name == param)
                    .and_then(|at| args.get(at));
                arg.map_or_else(
                    || who.to_string(),
                    |arg| {
                        let at = (arg.span.line, arg.span.col);
                        let written = || format!("arg:{}:{}\0{}", at.0, at.1, show_written(arg));
                        row_identity(arg, &names.origin).unwrap_or_else(written)
                    },
                )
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
    fn row(&mut self, collection: &str, index: &Expr, origin: &HashMap<String, Origin>, span: &Span) {
        if self.in_domain(collection) || self.locked.contains(collection) {
            return;
        }
        let indexed = index_param(index, origin);
        self.note_row(collection, index, origin);
        match indexed {
            Some(param) => {
                let key = format!("{collection}:{param}");
                match self.rows.iter_mut().find(|(one, _)| *one == key) {
                    Some(slot) => slot.1 = param,
                    None => self.rows.push((key, param)),
                }
            }
            _ if origin_of(index, origin) != Origin::Fresh => self.demand(collection, span),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr, names: &mut Names, as_index_base: bool) {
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
                        Some(key) => self.row(list, key, &names.origin, &e.span),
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
            self.row(n, i, &names.origin, &e.span);
            self.expr(a, names, true);
            self.expr(i, names, false);
            return;
        }
        for child in children(e) {
            self.expr(child, names, false);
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
                Some(i) if prog.shared.contains(root) => self.row(root, i, &names.origin, &stmt.span),
                _ => {}
            }
        }
        for e in stmt_exprs(stmt) {
            self.expr(e, names, false);
        }
        // A `let` is fresh when its value is `Id.new()` or a fresh local, and is not otherwise, whatever a local of its
        // name was before.
        if let StmtKind::Let { name, expr, .. } = &stmt.kind {
            if origin_of(expr, &names.origin) == Origin::Fresh {
                names.origin.insert(name.clone(), Origin::Fresh);
            } else {
                names.origin.remove(name);
            }
        }
        if let StmtKind::Call { name, args, .. } = &stmt.kind {
            self.absorb(name, args, names);
        }
        // What a block makes ends with it: each block, a branch of an `if` or the body of a `for`, works on its own copy.
        // Of two branches one runs, so an effect both call is called as often as in the one that calls it most.
        let before = names.clone();
        for block in inner_blocks(stmt) {
            let mut own = before.clone();
            for s in block {
                self.stmt(s, &mut own);
            }
            for (effect, calls) in own.calls {
                let most = names.calls.entry(effect).or_default();
                *most = calls.max(*most);
            }
        }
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
            whole,
            missing: Vec::new(),
            seen_missing: HashSet::new(),
        };
        let origin = effect.params.iter().map(|param| (param.name.clone(), Origin::Param)).collect();
        let mut names = Names { origin, calls: HashMap::new() };
        // An effect of a domain touches its root, whether its body reads it or not.
        if let Some(domain) = &effect.domain {
            let key = Expr::new(domain.span.clone(), ExprKind::Name(domain.param.clone()));
            walk.row(&domain.collection, &key, &names.origin, &domain.span);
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
                param: None,
            });
        }
        for ast::Named { name, .. } in &effect.locks {
            needs.push(QueueNeed {
                level: 2,
                key: format!("2:{name}"),
                name: name.clone(),
                mode: Mode::Exclusive,
                param: None,
            });
        }
        // A row is held alone, and its collection with an intent: two calls on one row take turns, calls on other rows of it
        // run together, and `locks` of the collection, which is exclusive there, waits for all of them.
        let mut intents: HashSet<String> = HashSet::new();
        for (key, param) in &walk.rows {
            let collection = &key[..key.rfind(':').expect("a colon")];
            if !effect.locks.iter().any(|one| one.name == collection) && intents.insert(collection.to_string()) {
                needs.push(QueueNeed {
                    level: 2,
                    key: format!("2:{collection}"),
                    name: collection.to_string(),
                    mode: Mode::Intent,
                    param: None,
                });
            }
            needs.push(QueueNeed {
                level: 3,
                key: format!("3:{collection}:{param}"),
                name: collection.to_string(),
                mode: Mode::Exclusive,
                param: Some(param.clone()),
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
                        param: None,
                    });
                }
            }
        }
        let scalars = std::mem::take(&mut walk.scalars);
        for name in &scalars {
            add(&mut walk.whole, name);
        }
        // What an effect it calls holds whole is held so by this one too, and no row of it is one apart.
        let Walk { missing, mut identities, whole, .. } = walk;
        identities.retain(|key| !whole.iter().any(|held| key.split('\0').next() == Some(held.as_str())));
        Analysis { needs, missing, identities, whole }
    }
}
