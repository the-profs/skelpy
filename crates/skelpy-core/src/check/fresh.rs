//! A local declared again, as in Rust: `let total = total + line.price` makes a new `total`, from its line to the end of
//! its block, and the one before it is read in its own value. The new one takes a name of its own, `total'1`, which no
//! program can write, so every rule read from names, a key made with `Id.new()`, a person's value, the rows an effect
//! writes, reads the one each line means. A mistake says the name as the program wrote it. Only a `let` declares a
//! name again, and only a local's: a parameter, a `let`, a row of a `for`, or a name a test of `if` holds; a
//! declaration of the program, a session, and `caller`, `operator`, and `clock` mean one thing.

use super::walk::{conjuncts, inner_blocks_mut, stmt_exprs_mut, walk_expr_mut};
use crate::syntax::ast::{ExprKind, Item, ItemKind, Param, Pattern, Stmt, StmtKind};
use crate::syntax::show::AGAIN;
use std::collections::HashMap;

// The locals that can be seen, innermost last, each by the name the program wrote and the one it reads as now; and how
// many times each name was declared again in the declaration.
struct Locals {
    scopes: Vec<HashMap<String, String>>,
    again: HashMap<String, usize>,
}

impl Locals {
    fn seen(&self, name: &str) -> Option<&String> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn make(&mut self, name: &str) {
        self.scopes.last_mut().expect("a scope").insert(name.to_string(), name.to_string());
    }

    // A `let`: a local of the name seen already is declared again, under a name of its own.
    fn declare(&mut self, name: &mut String) {
        if self.seen(name).is_some() {
            let n = self.again.entry(name.clone()).or_insert(0);
            *n += 1;
            let made = format!("{name}{AGAIN}{n}");
            self.scopes.last_mut().expect("a scope").insert(name.clone(), made.clone());
            *name = made;
        } else {
            self.make(name);
        }
    }

    fn block(&mut self, body: &mut [Stmt], made: &[String]) {
        self.scopes.push(HashMap::new());
        for name in made {
            self.make(name);
        }
        for stmt in body.iter_mut() {
            self.stmt(stmt);
        }
        self.scopes.pop();
    }

    fn stmt(&mut self, stmt: &mut Stmt) {
        for e in stmt_exprs_mut(stmt) {
            walk_expr_mut(e, &mut |e| {
                if let ExprKind::Name(name) = &mut e.kind
                    && let Some(now) = self.seen(name)
                {
                    name.clone_from(now);
                }
            });
        }
        // What a block holds sees what its statement makes for it: the row of a `for`, the names a test of `if` holds.
        let inner: Vec<String> = match &stmt.kind {
            StmtKind::For { item, .. } => vec![item.clone()],
            StmtKind::If { cond, .. } => conjuncts(cond)
                .into_iter()
                .filter_map(|e| match &e.kind {
                    ExprKind::Is { pattern: Pattern::Some(name), .. } => Some(name.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let is_if = matches!(stmt.kind, StmtKind::If { .. });
        if let StmtKind::Let { name, .. } = &mut stmt.kind {
            self.declare(name);
        }
        for (at, block) in inner_blocks_mut(stmt).into_iter().enumerate() {
            // The `else` of an `if` does not see what its test holds.
            let made: &[String] = if is_if && at > 0 { &[] } else { &inner };
            self.block(block, made);
        }
    }
}

// The body of a declaration, with the names it is given.
fn body(params: &[Param], body: &mut [Stmt]) {
    let mut locals = Locals { scopes: Vec::new(), again: HashMap::new() };
    let names: Vec<String> = params.iter().map(|param| param.name.clone()).collect();
    locals.block(body, &names);
}

/// Each local declared again in the program's effects and tests given a name of its own.
pub fn declare_again(items: &mut [Item]) {
    for item in items {
        match &mut item.kind {
            ItemKind::Effect(effect) => body(&effect.params, &mut effect.body),
            ItemKind::Test(test) => body(&[], &mut test.body),
            _ => {}
        }
    }
}
