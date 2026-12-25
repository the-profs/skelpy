//! A local declared again, as in Rust: `let total = total + line.price` makes a new `total`, from its line to the end
//! of its block, and the one before it is read in its own value. Every name a declaration binds is one local of its
//! own: a `let`, a `var`, a row of a `for`, a name a test `is some(x)` holds, a variable of a block such as `sum` or
//! `fold`, and what a function is given. The first of a spelling in a declaration keeps it; each later one, whether
//! the one before can be seen from it or ended with its block, takes a name of its own, `total` and the marker and a
//! number, which no program can write. So every rule read from names, a key made with `Id.new()`, a person's value,
//! the rows an effect writes, reads the one each line means, also a rule that reads the locals of a whole effect by
//! name. A mistake says the name as the program wrote it (`show::as_written`). A declaration of the program, a
//! parameter, a session, and `caller`, `operator`, and `clock` keep their names; only a `let` may take the place of a
//! local that can be seen (`names.rs`). A name of a module that the program's file declares too, which the module does not
//! see, is no name of the module's: a local of that spelling takes a name of its own from the first, and so does a
//! parameter, so no rule takes one for the other. An expression outside an effect and a test is read by its names alone unless
//! it holds lines or a function, and is left as it is written.
//!
//! A call of a local, `keep(item)`, is told here from one of a declaration, whose name no local takes: it is what the
//! function the local holds gives.

use super::expand::Made;
use super::walk::{
    children_mut, holds_lines, inner_blocks_mut, inner_uis_mut, item_exprs_mut, names_of, renew, stmt_exprs_mut,
    ui_exprs_mut,
};
use crate::syntax::ast::{Component, Expr, ExprKind, Item, ItemKind, Param, Stmt, StmtKind, Ui, UiKind};
use crate::syntax::show::AGAIN;
use std::collections::{HashMap, HashSet};

// The locals that can be seen, innermost last, each by the name the program wrote and the one it reads as now; and how
// many times each spelling was bound in the declaration so far.
struct Locals<'g> {
    scopes: Vec<HashMap<String, String>>,
    naming: Naming<'g>,
}

// How what binds a name names it.
enum Naming<'g> {
    // As the program does, and one bound again apart from the ones before it, each spelling with how many times it was
    // bound; or always as the program does, but for a name that is taken where the file does not see it.
    Again { bound: HashMap<String, usize>, apart: bool, taken: &'g HashSet<String> },
    // Each by a name made for the copy of a component or of a derived value, whose own names are read as what is given
    // for them, so none of what is given reads a name of the copy.
    Copy { given: &'g HashMap<String, Expr>, made: &'g Made },
}

// The names that can be seen from a place outside a body, each with the one it reads as, and how many times each
// spelling was bound around it.
#[derive(Clone)]
struct Around<'g> {
    names: HashMap<String, String>,
    bound: HashMap<String, usize>,
    taken: &'g HashSet<String>,
}

impl<'g> Around<'g> {
    // Names that keep theirs, as those a declaration is given do.
    fn new<'n>(given: impl IntoIterator<Item = &'n String>, taken: &'g HashSet<String>) -> Around<'g> {
        let names: HashMap<String, String> = given.into_iter().map(|name| (name.clone(), name.clone())).collect();
        let bound = names.keys().map(|name| (name.clone(), 1)).collect();
        Around { names, bound, taken }
    }

    // What a declaration is given, each under its own name, or one of its own when that is taken. A secret is given by
    // the name it is declared with.
    fn given(params: &mut [Param], taken: &'g HashSet<String>) -> Around<'g> {
        let mut around = Around::new([], taken);
        for param in params.iter_mut() {
            let written = param.name.clone();
            if taken.contains(&written) && !param.secret {
                param.name = format!("{written}{AGAIN}1");
            }
            around.bound.insert(written.clone(), 1);
            around.names.insert(written, param.name.clone());
        }
        for of in params.iter_mut().filter_map(|param| param.personal.as_mut()) {
            around.rename(of);
        }
        around
    }

    fn rename(&self, name: &mut String) {
        if let Some(now) = self.names.get(name) {
            name.clone_from(now);
        }
    }

    fn with(&self, name: &str) -> Around<'g> {
        let mut inside = self.clone();
        inside.names.insert(name.to_string(), name.to_string());
        inside.bound.insert(name.to_string(), 1);
        inside
    }
}

impl<'g> Locals<'g> {
    // The locals of a declaration, which start as the names that can be seen from it.
    fn new(around: Around<'g>, apart: bool) -> Locals<'g> {
        let Around { names, bound, taken } = around;
        Locals { scopes: vec![names], naming: Naming::Again { bound, apart, taken } }
    }

    fn seen(&self, name: &str) -> Option<&String> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    // A name bound in the scope on top: the first of its spelling keeps it when it is free, a later one takes a name of
    // its own.
    fn bind(&mut self, name: &mut String) {
        let made = match &mut self.naming {
            Naming::Again { bound, apart, taken } => {
                let taken = taken.contains(name.as_str());
                let times = bound.entry(name.clone()).or_insert(usize::from(taken));
                *times += 1;
                if *times == 1 || !*apart && !taken { name.clone() } else { format!("{name}{AGAIN}{}", *times - 1) }
            }
            Naming::Copy { made, .. } => made.fresh(name),
        };
        let written = std::mem::replace(name, made.clone());
        self.scopes.last_mut().expect("a scope").insert(written, made);
    }

    fn inner(&mut self, within: impl FnOnce(&mut Self)) {
        self.scopes.push(HashMap::new());
        within(self);
        self.scopes.pop();
    }

    fn block(&mut self, body: &mut [Stmt]) {
        self.inner(|locals| {
            for stmt in body.iter_mut() {
                locals.stmt(stmt);
            }
        });
    }

    fn stmt(&mut self, stmt: &mut Stmt) {
        match &mut stmt.kind {
            // What a test of `if` holds is seen by its first branch alone.
            StmtKind::If { cond, then, els } => {
                self.inner(|locals| {
                    locals.cond(cond);
                    locals.block(then);
                });
                self.block(els);
                return;
            }
            // The row of a `for` is seen by its body.
            StmtKind::For { item, list, body, .. } | StmtKind::Each { item, list, body, .. } => {
                self.expr(list);
                self.inner(|locals| {
                    locals.bind(item);
                    locals.block(body);
                });
                return;
            }
            // What the condition of a `while` holds is seen by its body.
            StmtKind::While { cond, body } => {
                self.inner(|locals| {
                    locals.cond(cond);
                    locals.block(body);
                });
                return;
            }
            // `keep(item)` of a local on a line of its own is a value, and no call of an effect.
            StmtKind::Call { name, args, as_: None, in_: None } if self.seen(name).is_some() => {
                let of = Box::new(Expr::new(stmt.span.clone(), ExprKind::Name(std::mem::take(name))));
                let kind = ExprKind::Apply { of, args: std::mem::take(args) };
                stmt.kind = StmtKind::Result(Expr::new(stmt.span.clone(), kind));
            }
            // `x = ...` sets the local that can be seen.
            StmtKind::Assign { name, .. } => {
                if let Some(now) = self.seen(name) {
                    name.clone_from(now);
                }
            }
            _ => {}
        }
        for e in stmt_exprs_mut(stmt) {
            self.expr(e);
        }
        // A `let` is bound after its value is read: `let total = total + 1` reads the one before.
        if let StmtKind::Let { name, .. } | StmtKind::Var { name, .. } = &mut stmt.kind {
            self.bind(name);
        }
        for block in inner_blocks_mut(stmt) {
            self.block(block);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let ExprKind::Call { name, args, as_: None, in_: None } = &mut e.kind
            && self.seen(name).is_some()
        {
            let of = Box::new(Expr::new(e.span.clone(), ExprKind::Name(std::mem::take(name))));
            e.kind = ExprKind::Apply { of, args: std::mem::take(args) };
        }
        if matches!(&e.kind, ExprKind::Binop { op, .. } if op == "and") {
            self.inner(|locals| locals.cond(e));
            return;
        }
        match &mut e.kind {
            ExprKind::Name(name) => {
                if let Some(now) = self.seen(name) {
                    name.clone_from(now);
                } else if let Naming::Copy { given, .. } = &self.naming
                    && let Some(value) = given.get(name)
                {
                    *e = value.clone();
                    renew(e);
                }
            }
            ExprKind::If { cond, then, els } => {
                self.inner(|locals| {
                    locals.cond(cond);
                    locals.expr(then);
                });
                self.expr(els);
            }
            // A test that guards nothing holds its name for nothing, and binds it all the same.
            ExprKind::Is { a, pattern } => {
                self.expr(a);
                self.inner(|locals| pattern.named_mut().for_each(|name| locals.bind(name)));
            }
            ExprKind::Match(one) => {
                let one = &mut **one;
                self.expr(&mut one.of);
                self.inner(|locals| {
                    if let Some(held) = &mut one.held {
                        locals.bind(held);
                    }
                    locals.expr(&mut one.body);
                });
            }
            ExprKind::Block(lines) => self.block(lines),
            ExprKind::Lambda(it) => {
                let it = &mut **it;
                self.inner(|locals| {
                    it.params.iter_mut().for_each(|param| locals.bind(&mut param.name));
                    locals.expr(&mut it.body);
                });
            }
            ExprKind::Fold { list, init, acc, item, body, .. } => {
                self.expr(list);
                self.expr(init);
                self.inner(|locals| {
                    locals.bind(acc);
                    locals.bind(item);
                    locals.expr(body);
                });
            }
            ExprKind::Map { list, init, item, body, where_, .. } => {
                self.expr(list);
                if let Some(init) = init {
                    self.expr(init);
                }
                self.inner(|locals| {
                    locals.bind(item);
                    locals.expr(body);
                    if let Some(where_) = where_ {
                        locals.expr(where_);
                    }
                });
            }
            _ => {
                for child in children_mut(e) {
                    self.expr(child);
                }
            }
        }
    }

    // A condition, in the scope on top: what each `is some(x)` of its `and` holds is seen by the rest of the `and` and
    // by what the condition guards, as the checker and the runtime read it.
    fn cond(&mut self, e: &mut Expr) {
        match &mut e.kind {
            ExprKind::Binop { op, a, b } if op.as_str() == "and" => {
                self.cond(a);
                self.cond(b);
            }
            ExprKind::Is { a, pattern } => {
                self.expr(a);
                pattern.named_mut().for_each(|name| self.bind(name));
            }
            _ => self.expr(e),
        }
    }
}

/// An expression of a component's copy or of a derived value's, with what is given in place of the names it is given for.
pub(super) fn copy(e: &mut Expr, given: &HashMap<String, Expr>, made: &Made) {
    Locals { scopes: vec![HashMap::new()], naming: Naming::Copy { given, made } }.expr(e);
}

/// The same of a condition: what each of the names it binds is in the copy, which what it guards reads.
pub(super) fn copy_condition(e: &mut Expr, given: &HashMap<String, Expr>, made: &Made) -> HashMap<String, String> {
    let mut locals = Locals { scopes: vec![HashMap::new()], naming: Naming::Copy { given, made } };
    locals.cond(e);
    locals.scopes.swap_remove(0)
}

// An expression of any other declaration, with the names that can be seen from it.
fn alone(around: &Around<'_>, e: &mut Expr) {
    Locals::new(around.clone(), holds_lines(e)).expr(e);
}

// The nodes of a template: what each reads, with the names that can be seen from it, those the nodes around it bind
// among them.
fn nodes(ui: &mut [Ui], around: &Around<'_>) {
    for node in ui {
        // What the condition of an `s-if` names is read by its first branch, as the condition names it.
        if let UiKind::If { cond, then, els } = &mut node.kind {
            let mut locals = Locals::new(around.clone(), holds_lines(cond));
            locals.cond(cond);
            let Locals { mut scopes, naming: Naming::Again { bound, taken, .. } } = locals else { unreachable!() };
            nodes(then, &Around { names: scopes.swap_remove(0), bound, taken });
            nodes(els, around);
            continue;
        }
        for e in ui_exprs_mut(node) {
            alone(around, e);
        }
        let mut inside = None;
        if let UiKind::For { head, .. } = &mut node.kind {
            let row = around.with(&head.item);
            head.key.iter_mut().for_each(|key| alone(&row, key));
            inside = Some(row);
        }
        for inner in inner_uis_mut(node) {
            nodes(inner, inside.as_ref().unwrap_or(around));
        }
    }
}

/// Each local the program binds given a name of its own, where its spelling was bound before in the same declaration,
/// and each call of a local read as one of the function it holds. `taken` holds the names that the program's file
/// declares, for the items of a module, which does not see them.
pub(crate) fn declare_again(items: &mut [Item], taken: &HashSet<String>) {
    for item in items {
        match &mut item.kind {
            ItemKind::Effect(effect) => {
                let given = Around::given(&mut effect.params, taken);
                effect.domain.iter_mut().for_each(|domain| given.rename(&mut domain.param));
                effect.reads.iter_mut().filter_map(|read| read.key.as_mut()).for_each(|key| alone(&given, key));
                Locals::new(given, true).block(&mut effect.body);
            }
            ItemKind::Test(test) => Locals::new(Around::new([], taken), true).block(&mut test.body),
            ItemKind::Pure(pure) => {
                let given = Around::given(&mut pure.params, taken);
                alone(&given, &mut pure.body);
            }
            ItemKind::Flow(flow) => {
                let given = Around::given(&mut flow.params, taken);
                flow.where_.iter_mut().for_each(|where_| alone(&given, where_));
            }
            ItemKind::Implement(one) => declare_again(&mut one.pures, taken),
            ItemKind::Component(Component { params, own, ui, .. }) => {
                let given = Around::new(&names_of(params, own.iter()), taken);
                own.iter_mut().flat_map(stmt_exprs_mut).for_each(|e| alone(&given, e));
                nodes(ui, &given);
            }
            ItemKind::Screen(screen) => {
                let kept = || screen.locals.iter().chain(&screen.presence).chain(&screen.own);
                let given = Around::new(&names_of(&screen.params, kept()), taken);
                screen.allow.iter_mut().for_each(|e| alone(&given, e));
                for kept in [&mut screen.locals, &mut screen.presence, &mut screen.own] {
                    kept.iter_mut().flat_map(stmt_exprs_mut).for_each(|e| alone(&given, e));
                }
                nodes(&mut screen.ui, &given);
            }
            _ => item_exprs_mut(item, &mut |e| alone(&Around::new([], taken), e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::declare_again;
    use crate::syntax::ast::{ItemKind, StmtKind};
    use crate::syntax::parser::parse;
    use crate::syntax::show::{AGAIN, show_expr};
    use std::collections::HashSet;

    fn lets(source: &str) -> Vec<String> {
        let mut items = parse(source, None).expect("it parses");
        declare_again(&mut items, &HashSet::new());
        let ItemKind::Effect(effect) = &items[0].kind else { panic!("an effect") };
        let mut out = Vec::new();
        crate::check::walk::each_stmt(&effect.body, &mut |stmt| match &stmt.kind {
            StmtKind::Let { name, expr, .. } => out.push(format!("{name} = {}", show_expr(expr))),
            StmtKind::For { item, .. } => out.push(format!("for {item}")),
            _ => {}
        });
        out
    }

    #[test]
    fn a_name_bound_again_in_a_declaration_is_a_local_of_its_own_whether_or_not_the_one_before_is_seen() {
        let source = "effect e(n: Int) {
  if n > 0 {
    let s = 1
  }
  let s = 2
  let n = n + s
  for i in [1] limit 1 {
    let k = i
  }
  for i in [2] limit 1 {
    let k = i
  }
}";
        let a = AGAIN;
        assert_eq!(
            lets(source),
            vec![
                "s = 1".to_string(),
                format!("s{a}1 = 2"),
                format!("n{a}1 = n + s{a}1"),
                "for i".to_string(),
                "k = i".to_string(),
                format!("for i{a}1"),
                format!("k{a}1 = i{a}1"),
            ]
        );
    }

    // The body of the pure a program declares, with each name the checker made told by its number, `x#1`.
    fn pure(source: &str) -> String {
        let mut items = parse(source, None).expect("it parses");
        declare_again(&mut items, &HashSet::new());
        let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
        show_expr(&pure.body).replace(AGAIN, "#")
    }

    #[test]
    fn each_local_of_the_lines_of_a_pure_is_one_of_its_own_and_a_call_of_one_is_what_its_function_gives() {
        let body = pure(
            "pure f(n: Int, keep: pure(Int) -> Bool) -> Int {
  var n = n
  let add = |n| n + 1
  for x in 0..n {
    let n = add(x)
    if keep(n) { return other(n) }
  }
  while add(n) < 10 { n = n + 1 }
  sum([1]) { x in x }
}",
        );
        assert_eq!(
            body,
            "{
  var n#1 = n
  let add = |n#2| n#2 + 1
  for x in 0..n#1 {
    let n#3 = add(x)
    if keep(n#3) {
      return other(n#3)
    }
  }
  while add(n#1) < 10 {
    n#1 = n#1 + 1
  }
  sum([1]) { x#1 in x#1 }
}"
        );
        // One with no lines is read as it is written.
        assert_eq!(
            pure("pure f(a: List[Int]) -> Int { sum(a) { x in x } + sum(a) { x in x } }"),
            "sum(a) { x in x } + sum(a) { x in x }"
        );
    }

    #[test]
    fn what_a_test_holds_is_read_by_the_rest_of_its_and_and_by_what_it_guards() {
        let source = "effect e(a: Option[Int], b: Option[Int]) {
  if a is some(x) and x > 1 {
    let y = x
  }
  if b is some(x) and x > 2 {
    let y = x
  }
  let z = sum([1]) { x in x }
}";
        let a = AGAIN;
        assert_eq!(
            lets(source),
            vec!["y = x".to_string(), format!("y{a}1 = x{a}1"), format!("z = sum([1]) {{ x{a}2 in x{a}2 }}")]
        );
    }
}
