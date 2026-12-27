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
//! see, is no name of the module's: a local of that spelling takes a name of its own from the first, and so do a
//! parameter, what a view keeps, and the row of an `s-for`, so nothing takes one for the other: a view that takes `limit`
//! reads it, and `app.limit` is the program's. An expression outside an effect and a test is read by its names alone
//! unless it holds lines or a function, and is left as it is written.
//!
//! A call of a local, `keep(item)`, is told here from one of a declaration, whose name no local takes: it is what the
//! function the local holds gives.

use super::expand::Made;
use super::walk::{
    children_mut, holds_lines, inner_blocks_mut, inner_uis_mut, item_exprs_mut, renew, stmt_exprs_mut, ui_actions_mut,
    ui_exprs_mut,
};
use crate::errors::Span;
use crate::syntax::ast::{
    Action, Among, As, Component, Expr, ExprKind, Item, ItemKind, Param, Stmt, StmtKind, TriedWith, Ui, UiKind,
};
use crate::syntax::show::AGAIN;
use std::collections::{HashMap, HashSet};

// The locals that can be seen, innermost last, each by the name the program wrote and the one it reads as now; and how
// many times each spelling was bound in the declaration so far.
struct Locals<'g> {
    scopes: Vec<HashMap<String, String>>,
    naming: Naming<'g>,
}

/// The names that the program's file declares, for the items of a file: its own, or a module's, which does not see them.
#[derive(Clone, Copy)]
pub(crate) struct Declared<'g> {
    /// The names.
    pub names: &'g HashSet<String>,
    /// Whether the file is a module.
    pub in_module: bool,
}

impl Declared<'_> {
    // Whether a local of this name takes one of its own from the first, `apart`.
    fn takes(&self, name: &str) -> bool {
        self.in_module && self.names.contains(name)
    }
}

// The first name a local has where the one it is written with is a name of the program's file.
fn apart(name: &str) -> String {
    format!("{name}{AGAIN}1")
}

// How what binds a name names it.
enum Naming<'g> {
    // As the program does, and one bound again apart from the ones before it, each spelling with how many times it was
    // bound; or always as the program does, but for a name that is taken where the file does not see it.
    Again { bound: HashMap<String, usize>, apart: bool, declared: Declared<'g> },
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
    declared: Declared<'g>,
}

impl<'g> Around<'g> {
    fn new(declared: Declared<'g>) -> Around<'g> {
        Around { names: HashMap::new(), bound: HashMap::new(), declared }
    }

    // What a declaration is given, each under its own name, or one of its own when that is taken. A secret is given by
    // the name it is declared with.
    fn given(params: &mut [Param], declared: Declared<'g>) -> Around<'g> {
        let mut around = Around::new(declared);
        for param in params.iter_mut() {
            if param.secret {
                around.names.insert(param.name.clone(), param.name.clone());
                around.bound.insert(param.name.clone(), 1);
            } else {
                around.bind(&mut param.name);
            }
        }
        for of in params.iter_mut().filter_map(|param| param.personal.as_mut()) {
            around.rename(of);
        }
        around
    }

    // What a test is tried with, each value read by those after it.
    fn tried(with: Option<&mut TriedWith>, declared: Declared<'g>) -> Around<'g> {
        let mut around = Around::new(declared);
        let Some(with) = with else { return around };
        for one in &mut with.values {
            if let Among::List(list) = &mut one.of {
                alone(&around, list);
            }
            around.bind(&mut one.name);
        }
        with.where_.iter_mut().for_each(|where_| alone(&around, where_));
        around
    }

    // What a view is given and what it keeps, in the same way, which the values it keeps read.
    fn of_view(params: &mut [Param], kept: &mut [&mut Vec<Stmt>], declared: Declared<'g>) -> Around<'g> {
        let mut around = Around::given(params, declared);
        for stmt in kept.iter_mut().flat_map(|kept| kept.iter_mut()) {
            if let StmtKind::Local { name, .. }
            | StmtKind::Presence { name, .. }
            | StmtKind::Own { name, .. }
            | StmtKind::Derived { name, .. } = &mut stmt.kind
            {
                around.bind(name);
            }
        }
        for e in kept.iter_mut().flat_map(|kept| kept.iter_mut()).flat_map(stmt_exprs_mut) {
            alone(&around, e);
        }
        around
    }

    // A name bound here, the only one of its spelling.
    fn bind(&mut self, name: &mut String) {
        let taken = self.declared.takes(name);
        let now = if taken { apart(name) } else { name.clone() };
        let written = std::mem::replace(name, now.clone());
        self.bound.insert(written.clone(), 1 + usize::from(taken));
        self.names.insert(written, now);
    }

    fn rename(&self, name: &mut String) {
        if let Some(now) = self.names.get(name) {
            name.clone_from(now);
        }
    }

    // What the nodes under an `s-for` see: its row too.
    fn with(&self, row: &mut String) -> Around<'g> {
        let mut inside = self.clone();
        inside.bind(row);
        inside
    }
}

impl<'g> Locals<'g> {
    // The locals of a declaration, which start as the names that can be seen from it.
    fn new(around: Around<'g>, apart: bool) -> Locals<'g> {
        let Around { names, bound, declared } = around;
        Locals { scopes: vec![names], naming: Naming::Again { bound, apart, declared } }
    }

    fn seen(&self, name: &str) -> Option<&String> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    // A name bound in the scope on top: the first of its spelling keeps it when it is free, a later one takes a name of
    // its own.
    fn bind(&mut self, name: &mut String) {
        let made = match &mut self.naming {
            Naming::Again { bound, apart, declared } => {
                let taken = declared.takes(name);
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
            // `x = ...` sets the local that can be seen, or else what the caller's window keeps.
            StmtKind::Assign { name, .. } => {
                if let Some(now) = self.seen(name) {
                    name.clone_from(now);
                } else if let Naming::Again { declared, .. } = &self.naming
                    && declared.takes(name)
                {
                    *name = apart(name);
                }
            }
            _ => {}
        }
        if let StmtKind::Call { as_, .. } = &mut stmt.kind {
            self.caller(as_.as_mut(), &stmt.span);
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

    // Who makes a call of a test: `visit() as who`, with a name that the test holds, is made by the person whose `Id` it
    // is, and with another by the window of that name.
    fn caller(&self, as_: Option<&mut As>, span: &Span) {
        if let Some(as_) = as_
            && let As::Window(name) = as_
            && self.seen(name).is_some()
        {
            let name = ExprKind::Name(std::mem::take(name));
            *as_ = As::Person(Box::new(Expr::new(span.clone(), name)));
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let ExprKind::Call { as_, .. } | ExprKind::Method { as_, .. } = &mut e.kind {
            self.caller(as_.as_mut(), &e.span);
        }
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
            // `presence.typing`, by the name that the screen keeps it by.
            ExprKind::Field { a, name, .. } if matches!(&a.kind, ExprKind::Name(of) if of == "presence") => {
                if let Naming::Again { declared, .. } = &self.naming
                    && name != "count"
                    && declared.names.contains(name)
                {
                    *name = apart(name);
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
            let Locals { mut scopes, naming: Naming::Again { bound, declared, .. } } = locals else { unreachable!() };
            nodes(then, &Around { names: scopes.swap_remove(0), bound, declared });
            nodes(els, around);
            continue;
        }
        for e in ui_exprs_mut(node) {
            alone(around, e);
        }
        // An action sets what the view keeps, or is one that a component is given.
        for action in ui_actions_mut(node) {
            if let Action::Assign { name, .. } | Action::Call { name, .. } = action {
                around.rename(name);
            }
        }
        let mut inside = None;
        match &mut node.kind {
            UiKind::For { head, .. } => {
                if let Some(now) = head.flow.split('.').next().and_then(|root| around.names.get(root)) {
                    head.flow = head.flow.split_once('.').map_or(now.clone(), |(_, rest)| format!("{now}.{rest}"));
                }
                let row = around.with(&mut head.item);
                head.key.iter_mut().for_each(|key| alone(&row, key));
                inside = Some(row);
            }
            UiKind::El(el) => {
                if let Some(model) = &mut el.model {
                    around.rename(&mut model.name);
                }
            }
            _ => {}
        }
        for inner in inner_uis_mut(node) {
            nodes(inner, inside.as_ref().unwrap_or(around));
        }
    }
}

/// Each local the program binds given a name of its own, where its spelling was bound before in the same declaration,
/// and each call of a local read as one of the function it holds.
pub(crate) fn declare_again(items: &mut [Item], declared: Declared<'_>) {
    for item in items {
        match &mut item.kind {
            ItemKind::Effect(effect) => {
                let given = Around::given(&mut effect.params, declared);
                effect.domain.iter_mut().for_each(|domain| given.rename(&mut domain.param));
                effect.reads.iter_mut().filter_map(|read| read.key.as_mut()).for_each(|key| alone(&given, key));
                Locals::new(given, true).block(&mut effect.body);
            }
            ItemKind::Test(test) => {
                let given = Around::tried(test.with.as_mut(), declared);
                Locals::new(given, true).block(&mut test.body);
            }
            ItemKind::Pure(pure) => {
                let given = Around::given(&mut pure.params, declared);
                alone(&given, &mut pure.body);
            }
            ItemKind::Flow(flow) => {
                let given = Around::given(&mut flow.params, declared);
                flow.where_.iter_mut().for_each(|where_| alone(&given, where_));
            }
            ItemKind::Implement(one) => declare_again(&mut one.pures, declared),
            ItemKind::Component(Component { params, own, ui, .. }) => {
                nodes(ui, &Around::of_view(params, &mut [own], declared));
            }
            ItemKind::Screen(screen) => {
                let kept = &mut [&mut screen.locals, &mut screen.presence, &mut screen.own];
                let given = Around::of_view(&mut screen.params, kept, declared);
                screen.allow.iter_mut().for_each(|e| alone(&given, e));
                nodes(&mut screen.ui, &given);
            }
            _ => item_exprs_mut(item, &mut |e| alone(&Around::new(declared), e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Declared, declare_again};
    use crate::syntax::ast::{ItemKind, StmtKind};
    use crate::syntax::parser::parse;
    use crate::syntax::show::{AGAIN, show_expr};
    use std::collections::HashSet;
    use std::sync::LazyLock;

    static NONE: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);

    fn lets(source: &str) -> Vec<String> {
        let mut items = parse(source, None).expect("it parses");
        declare_again(&mut items, Declared { names: &NONE, in_module: false });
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
        declare_again(&mut items, Declared { names: &NONE, in_module: false });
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
  [1].sum(|x| x * n)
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
  [1].sum(|x#1| x#1 * n#1)
}"
        );
        // One with no lines is read as it is written.
        assert_eq!(pure("pure f(a: List[Int]) -> Int { a.sum() + a.sum() }"), "a.sum() + a.sum()");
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
  let z = [1].sum(|x| x + 1)
}";
        let a = AGAIN;
        assert_eq!(
            lets(source),
            vec!["y = x".to_string(), format!("y{a}1 = x{a}1"), format!("z = [1].sum(|x{a}2| x{a}2 + 1)")]
        );
    }
}
