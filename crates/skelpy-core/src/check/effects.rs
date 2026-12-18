//! What an effect touches: the rows it names, by a parameter, by `caller`, or by an identity it makes; the collections
//! and scalars it holds whole; and what it must lock and does not. From them, what it holds while it runs.

use super::program::{Mode, Program, PureKind, QueueNeed};
use super::pure::pure_reads;
use super::walk::{children, inner_blocks, stmt_exprs, walk_expr, walk_ui};
use crate::errors::Span;
use crate::syntax::ast::{self, Expr, ExprKind, Step, Stmt, StmtKind};
use std::collections::{BTreeSet, HashMap, HashSet};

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
        if names.iter().any(|one| one == name) || prog.pure_kind.get(name) == Some(&PureKind::Server) {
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
    let name = if ["param:", "fresh:", "arg:"].iter().any(|prefix| who.starts_with(prefix)) {
        who.rsplit(':').next().unwrap_or(who)
    } else {
        who
    };
    format!("{collection}[{name}]")
}

/// What an effect touches, and what it must lock and does not.
#[derive(Debug, Default)]
pub struct Analysis {
    /// What it holds while it runs.
    pub needs: Vec<QueueNeed>,
    /// Each collection it reads whole without locking it, where it first does.
    pub missing: Vec<(String, Span)>,
    /// Each row it touches, `collection\0who`.
    pub identities: BTreeSet<String>,
    /// What it and the effects it calls touch whole, the scalars and the collections they lock, in order.
    pub whole: Vec<String>,
}

fn add(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|one| one == name) {
        list.push(name.to_string());
    }
}

fn is_collection(prog: &Program, name: &str) -> bool {
    prog.shared_of(name).is_some_and(|shared| matches!(shared.init.kind, ExprKind::List(_)))
}

fn origin_of(e: &Expr, origin: &HashMap<String, Origin>) -> Origin {
    match &e.kind {
        ExprKind::Method { recv, name, .. }
            if name == "new" && matches!(&recv.kind, ExprKind::Name(n) if n == "Id") =>
        {
            Origin::Fresh
        }
        ExprKind::Name(n) => match origin.get(n) {
            Some(Origin::Param) => Origin::Param,
            Some(Origin::Fresh) => Origin::Fresh,
            _ => Origin::Other,
        },
        _ => Origin::Other,
    }
}

fn identity_token(
    expr: Option<&Expr>,
    origin: &HashMap<String, Origin>,
    subst: &HashMap<String, String>,
) -> Option<String> {
    let ExprKind::Name(n) = &expr?.kind else { return None };
    if n == "caller" {
        return Some("caller".into());
    }
    match origin.get(n) {
        Some(Origin::Param) => Some(subst.get(n).cloned().unwrap_or_else(|| format!("param:{n}"))),
        Some(Origin::Fresh) => Some(format!("fresh:{n}")),
        _ => None,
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

struct Walk<'a> {
    prog: &'a Program,
    effect: &'a ast::Effect,
    subst: &'a HashMap<String, String>,
    here: HashSet<String>,
    top: &'a str,
    locked: HashSet<String>,
    scalars: Vec<String>,
    rows: Vec<(String, String)>,
    identities: BTreeSet<String>,
    whole: Vec<String>,
    missing: Vec<(String, Span)>,
    seen_missing: HashSet<String>,
}

impl Walk<'_> {
    // Whether a collection holds rows of the domain the effect works in, which it reads as that domain's: no row of it
    // is a second row, and none is held but the root.
    fn in_domain(&self, collection: &str) -> bool {
        self.effect
            .domain
            .as_ref()
            .is_some_and(|domain| self.prog.domains.of(collection).is_some_and(|(roots, _)| roots == domain.collection))
    }

    fn qualify(&self, who: &str) -> String {
        if who == "caller" {
            return who.into();
        }
        if let Some(param) = who.strip_prefix("param:") {
            return self.subst.get(param).cloned().unwrap_or_else(|| who.into());
        }
        if let Some(rest) = who.strip_prefix("fresh:")
            && self.effect.name != self.top
        {
            return if rest.starts_with(&format!("{}:", self.effect.name)) {
                who.into()
            } else {
                format!("fresh:{}:{rest}", self.effect.name)
            };
        }
        who.into()
    }

    fn note_row(&mut self, collection: &str, index: &Expr, origin: &HashMap<String, Origin>) {
        if let Some(who) = row_identity(index, origin) {
            let who = self.qualify(&who);
            self.identities.insert(format!("{collection}\0{who}"));
        }
    }

    fn absorb(&mut self, name: &str, args: &[Expr], origin: &HashMap<String, Origin>) {
        let Some(callee) = self.prog.effect(name) else { return };
        if self.here.contains(name) {
            return;
        }
        let mut bound = HashMap::new();
        for (i, param) in callee.params.iter().enumerate() {
            let arg = args.get(i);
            let token = identity_token(arg, origin, self.subst).map_or_else(
                || {
                    let (line, col) = arg.map_or((0, i), |arg| (arg.span.line, arg.span.col as usize));
                    format!("arg:{}:{}:{line}:{col}", self.effect.name, param.name)
                },
                |token| self.qualify(&token),
            );
            bound.insert(param.name.clone(), token);
        }
        let found = analyze(self.prog, callee, &bound, &self.here, self.top);
        self.identities.extend(found.identities);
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

    fn row(&mut self, collection: &str, index: &Expr, origin: &HashMap<String, Origin>, span: &Span) {
        if self.in_domain(collection) {
            return;
        }
        let indexed = index_param(index, origin);
        self.note_row(collection, index, origin);
        match indexed {
            Some(param) if !self.locked.contains(collection) => {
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

    fn expr(&mut self, e: &Expr, origin: &HashMap<String, Origin>, as_index_base: bool) {
        let prog = self.prog;
        if let ExprKind::Call { name, args, .. } = &e.kind {
            self.absorb(name, args, origin);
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
            self.expr(i, origin, false);
            return;
        }
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
            && !prog.effects.contains(name)
        {
            for read in pure_reads(prog, name, &mut BTreeSet::new()) {
                if self.replica(&read) {
                    continue;
                }
                if is_collection(prog, &read) {
                    self.demand(&read, &e.span);
                } else {
                    add(&mut self.scalars, &read);
                }
            }
        }
        if let ExprKind::Name(n) = &e.kind
            && !as_index_base
        {
            if is_collection(prog, n) {
                self.demand(n, &e.span);
            } else if prog.shared.contains(n) {
                add(&mut self.scalars, n);
            }
        }
        if let ExprKind::Index { a, i } = &e.kind
            && let ExprKind::Name(n) = &a.kind
            && prog.shared.contains(n)
        {
            self.row(n, i, origin, &e.span);
            self.expr(a, origin, true);
            self.expr(i, origin, false);
            return;
        }
        for child in children(e) {
            self.expr(child, origin, false);
        }
    }

    // A statement's own rows first, a write's or a drop's; then each expression it holds, what a `let` binds, and the
    // blocks it holds, each with its own names.
    fn stmt(&mut self, stmt: &Stmt, origin: &mut HashMap<String, Origin>) {
        let prog = self.prog;
        if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &stmt.kind {
            let index = path.steps.iter().find_map(|step| match step {
                Step::Index(i) => Some(i),
                Step::Field { .. } => None,
            });
            let root = &path.root;
            let write = matches!(stmt.kind, StmtKind::Write { .. });
            match index {
                None if write && is_collection(prog, root) => self.demand(root, &stmt.span),
                None if write && prog.shared.contains(root) => add(&mut self.scalars, root),
                Some(i) if prog.shared.contains(root) => self.row(root, i, origin, &stmt.span),
                _ => {}
            }
        }
        for e in stmt_exprs(stmt) {
            self.expr(e, origin, false);
        }
        // A `let` is fresh when its value is `Id.new()` or a fresh local, and is not otherwise, whatever a local of its
        // name was before.
        if let StmtKind::Let { name, expr } = &stmt.kind {
            if origin_of(expr, origin) == Origin::Fresh {
                origin.insert(name.clone(), Origin::Fresh);
            } else {
                origin.remove(name);
            }
        }
        if let StmtKind::Call { name, args, .. } = &stmt.kind {
            self.absorb(name, args, origin);
        }
        // What a block makes ends with it: each block, a branch of an `if` or the body of a `for`, works on its own copy.
        for block in inner_blocks(stmt) {
            let mut own = origin.clone();
            for s in block {
                self.stmt(s, &mut own);
            }
        }
    }
}

/// What an effect touches, and what it must lock and does not.
#[must_use]
pub fn analyze_effect(prog: &Program, effect: &ast::Effect) -> Analysis {
    analyze(prog, effect, &HashMap::new(), &HashSet::new(), &effect.name)
}

fn analyze(
    prog: &Program,
    effect: &ast::Effect,
    subst: &HashMap<String, String>,
    stack: &HashSet<String>,
    top: &str,
) -> Analysis {
    if stack.contains(&effect.name) {
        return Analysis::default();
    }
    let mut here = stack.clone();
    here.insert(effect.name.clone());
    let mut walk = Walk {
        prog,
        effect,
        subst,
        here,
        top,
        locked: effect.locks.iter().cloned().collect(),
        scalars: Vec::new(),
        rows: Vec::new(),
        identities: BTreeSet::new(),
        whole: effect.locks.clone(),
        missing: Vec::new(),
        seen_missing: HashSet::new(),
    };
    let mut origin: HashMap<String, Origin> =
        effect.params.iter().map(|param| (param.name.clone(), Origin::Param)).collect();
    // An effect of a domain touches its root, whether its body reads it or not.
    if let Some(domain) = &effect.domain {
        let key = Expr::new(domain.span.clone(), ExprKind::Name(domain.param.clone()));
        walk.row(&domain.collection, &key, &origin, &domain.span);
    }
    for stmt in &effect.body {
        walk.stmt(stmt, &mut origin);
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
    for name in &effect.locks {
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
        if !effect.locks.iter().any(|one| one == collection) && intents.insert(collection.to_string()) {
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
    Analysis { needs, missing: walk.missing, identities: walk.identities, whole: walk.whole }
}
