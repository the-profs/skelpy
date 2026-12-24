//! A local declared again, as in Rust: `let total = total + line.price` makes a new `total`, from its line to the end of
//! its block, and the one before it is read in its own value. Every name a declaration binds is one local of its own: a
//! `let`, a row of a `for`, a name a test `is some(x)` holds, and a variable of a block such as `sum` or `fold`. The
//! first of a spelling in a declaration keeps it; each later one, whether the one before can be seen from it or ended
//! with its block, takes a name of its own, `total` and the marker and a number, which no program can write. So every
//! rule read from names, a key made with `Id.new()`, a person's value, the rows an effect writes, reads the one each line
//! means, also a rule that reads the locals of a whole effect by name. A mistake says the name as the program wrote it
//! (`show::as_written`). A declaration of the program, a parameter, a session, and `caller`, `operator`, and `clock` keep
//! their names; only a `let` may take the place of a local that can be seen (`names.rs`).

use super::walk::{children_mut, inner_blocks_mut, stmt_exprs_mut};
use crate::syntax::ast::{Expr, ExprKind, Item, ItemKind, Param, Stmt, StmtKind};
use crate::syntax::show::AGAIN;
use std::collections::HashMap;

// The locals that can be seen, innermost last, each by the name the program wrote and the one it reads as now; and how
// many times each spelling was bound in the declaration so far.
struct Locals {
    scopes: Vec<HashMap<String, String>>,
    bound: HashMap<String, usize>,
}

impl Locals {
    fn seen(&self, name: &str) -> Option<&String> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    // A name bound in the scope on top: the first of its spelling keeps it, a later one takes a name of its own.
    fn bind(&mut self, name: &mut String) {
        let times = self.bound.entry(name.clone()).or_insert(0);
        let made = if *times == 0 { name.clone() } else { format!("{name}{AGAIN}{times}") };
        *times += 1;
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
            StmtKind::For { item, list, body, .. } => {
                self.expr(list);
                self.inner(|locals| {
                    locals.bind(item);
                    locals.block(body);
                });
                return;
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
        if let StmtKind::Let { name, .. } = &mut stmt.kind {
            self.bind(name);
        }
        for block in inner_blocks_mut(stmt) {
            self.block(block);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if matches!(&e.kind, ExprKind::Binop { op, .. } if op == "and") {
            self.inner(|locals| locals.cond(e));
            return;
        }
        match &mut e.kind {
            ExprKind::Name(name) => {
                if let Some(now) = self.seen(name) {
                    name.clone_from(now);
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
                if let Some(name) = pattern.named_mut() {
                    self.inner(|locals| locals.bind(name));
                }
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
            ExprKind::Fold { list, init, acc, item, body } => {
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
            ExprKind::Is { a, pattern } if pattern.named().is_some() => {
                self.expr(a);
                self.bind(pattern.named_mut().expect("a name"));
            }
            _ => self.expr(e),
        }
    }
}

// The body of a declaration, with the names it is given, which keep theirs.
fn body(params: &[Param], body: &mut [Stmt]) {
    let mut locals = Locals { scopes: vec![HashMap::new()], bound: HashMap::new() };
    for param in params {
        locals.bound.insert(param.name.clone(), 1);
        locals.scopes[0].insert(param.name.clone(), param.name.clone());
    }
    locals.block(body);
}

/// Each local the program's effects and tests bind given a name of its own, where its spelling was bound before in
/// the same declaration.
pub fn declare_again(items: &mut [Item]) {
    for item in items {
        match &mut item.kind {
            ItemKind::Effect(effect) => body(&effect.params, &mut effect.body),
            ItemKind::Test(test) => body(&[], &mut test.body),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::declare_again;
    use crate::syntax::ast::{ItemKind, StmtKind};
    use crate::syntax::parser::parse;
    use crate::syntax::show::{AGAIN, show_expr};

    fn lets(source: &str) -> Vec<String> {
        let mut items = parse(source, None).expect("it parses");
        declare_again(&mut items);
        let ItemKind::Effect(effect) = &items[0].kind else { panic!("an effect") };
        let mut out = Vec::new();
        crate::check::walk::each_stmt(&effect.body, &mut |stmt| match &stmt.kind {
            StmtKind::Let { name, expr } => out.push(format!("{name} = {}", show_expr(expr))),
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
