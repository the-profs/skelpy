//! The lines of a block that gives a value, the body of a pure or of a function, a branch, a case: every way through
//! them ends with a value, or leaves them with `return`, `break`, or `continue`; no line is out of reach, and none works
//! out a value that goes nowhere. A `var` is changed by the lines it is one of and by those of an `if`, a `match`, or a
//! loop among them, and never inside a value, so that the parts of an expression are worked out in any order and give the
//! same.

use super::program::Program;
use super::walk::{
    any_stmt, children, each_stmt, free_places, inner_blocks, item_exprs, stmt_exprs, walk_expr, walk_own,
};
use crate::errors::suggest::{Slip, slip};
use crate::errors::{CompileError, Found, Result, Span, fail_help, foreign};
use crate::syntax::ast::{Expr, ExprKind, ItemKind, Param, Stmt, StmtKind};
use crate::syntax::parser::stmt_kind;
use crate::syntax::show::{is_shape, names_a_place, show_written, written_name};

// What the lines around an expression let it do: whether it is in a pure or a function, which `return` ends, and in a
// loop, which `break` ends; the `var`s that can be seen, with where those begin that a line here may change; and the
// expression of the declaration they are all in, with the names it is given.
#[derive(Clone)]
struct Around<'p> {
    returns: bool,
    loops: bool,
    vars: Vec<String>,
    own: usize,
    whole: (&'p Expr, &'p [Param]),
}

/// Checks the lines of each block of the program that gives a value.
///
/// # Errors
///
/// The first mistake of each declaration.
pub fn check_lines(prog: &Program) -> Result<()> {
    let mut found = Found::default();
    for item in &prog.items {
        let (returns, given): (bool, &[Param]) = match &item.kind {
            ItemKind::Pure(pure) => (true, &pure.params),
            ItemKind::Effect(effect) => (false, &effect.params),
            _ => (false, &[]),
        };
        let mut first = Ok(());
        item_exprs(item, &mut |e| {
            if first.is_ok() {
                first = value(e, &Around { returns, loops: false, vars: Vec::new(), own: 0, whole: (e, given) });
            }
        });
        found.attempt(first);
    }
    found.settle()
}

// An expression: the lines inside it are its own, and change no `var` of the lines around it.
fn value(e: &Expr, around: &Around) -> Result<()> {
    let inside = |e: &Expr, returns: bool, loops: bool| {
        value(e, &Around { returns, loops, own: around.vars.len(), ..around.clone() })
    };
    match &e.kind {
        ExprKind::Block(lines) => {
            let mut around = Around { own: around.vars.len(), ..around.clone() };
            block(lines, true, &e.span, &mut around)
        }
        ExprKind::Lambda(it) => inside(&it.body, true, false),
        // What a `map` or a `fold` does with each is not the body of a loop, and has nothing to break.
        ExprKind::Map { list, body, init, where_, .. } => {
            value(list, around)?;
            init.iter().try_for_each(|e| value(e, around))?;
            inside(body, around.returns, false)?;
            where_.iter().try_for_each(|e| inside(e, around.returns, false))
        }
        ExprKind::Fold { list, init, body, .. } => {
            value(list, around)?;
            value(init, around)?;
            inside(body, around.returns, false)
        }
        _ => children(e).into_iter().try_for_each(|child| value(child, around)),
    }
}

// Lines, which give a value at their end when they are to; `at` is where they are, for lines that are none.
fn block(lines: &[Stmt], gives: bool, at: &Span, around: &mut Around) -> Result<()> {
    let seen = around.vars.len();
    // The names of a tuple, `let (a, b) = pair`, are lines after the one the program wrote.
    let last = lines.iter().rposition(|line| !names_a_place(line));
    for (n, line) in lines.iter().enumerate() {
        if let Some(before) = n.checked_sub(1).map(|n| &lines[n])
            && never_ends(before)
        {
            let help = format!(
                "each way through line {} leaves these lines: take this one out, or put it before",
                before.span.line
            );
            return fail_help(&line.span, "this line is never reached", help);
        }
        one(line, gives && Some(n) == last, around)?;
    }
    if let Some(last) = last.filter(|_| !gives) {
        read_by_none(&lines[last], around)?;
    }
    around.vars.truncate(seen);
    if gives && lines.is_empty() {
        return fail_help(at, "these lines give no value", "the last line of each branch is its value");
    }
    Ok(())
}

// The last line of a loop, or of a branch that gives no value, is no `let` and no `var`: nothing would read it,
// and one of the name of a `var` around them was to change that one. One whose value may leave the lines does that.
fn read_by_none(line: &Stmt, around: &Around) -> Result<()> {
    let (StmtKind::Let { name, expr, .. } | StmtKind::Var { name, expr, .. }) = &line.kind else { return Ok(()) };
    if ends_by(expr, &|line| matches!(line.kind, StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue)) {
        return Ok(());
    }
    let (own, name, word) = (name, written_name(name), stmt_kind(&line.kind));
    let help = if around.vars.iter().any(|var| var != own && written_name(var) == name) {
        format!("{name} = {} changes the var of the lines around these", show_written(expr))
    } else if is_shape(name) {
        "take it out, or put each in a var of the lines around these: left = pair.0".to_string()
    } else {
        format!(
            "{name} ends with these lines: for one after them to read it, name it with var before them, and here {name} = {}",
            show_written(expr)
        )
    };
    fail_help(&line.span, format!("nothing reads this {word}, as these lines end with it"), help)
}

fn one(line: &Stmt, last: bool, around: &mut Around) -> Result<()> {
    stmt_exprs(line).into_iter().try_for_each(|e| value(e, around))?;
    match &line.kind {
        StmtKind::Result(value) if !last => {
            foreign_word(line)?;
            let help = changes_nothing(value).unwrap_or_else(|| {
                "name it with let, or make it the last line, which is what these lines give".to_string()
            });
            return fail_help(&line.span, "a value on a line of its own does nothing here", help);
        }
        StmtKind::Return(_) if !around.returns => {
            return fail_help(
                &line.span,
                "a return ends the pure or the function it is in, and there is none here",
                "the last line of each branch is its value",
            );
        }
        StmtKind::Break | StmtKind::Continue if !around.loops => {
            let word = stmt_kind(&line.kind);
            return fail_help(
                &line.span,
                format!("{word} is of a loop, and there is none here"),
                "a for or a while of the same lines is one; a map, a fold, or a function is not",
            );
        }
        StmtKind::Var { name, .. } => around.vars.push(name.clone()),
        StmtKind::Assign { name, .. } => changed(name, &line.span, around)?,
        StmtKind::If { then, els, .. } => {
            block(then, last, &line.span, around)?;
            if last && els.is_empty() {
                return fail_help(
                    &line.span,
                    "the last line gives the value, and a way through this one gives none",
                    "if a { 1 } else { 2 }, or a line after it",
                );
            }
            return block(els, last, &line.span, around);
        }
        StmtKind::Each { body, .. } | StmtKind::While { body, .. } => {
            let was = std::mem::replace(&mut around.loops, true);
            block(body, false, &line.span, around)?;
            around.loops = was;
            if let StmtKind::While { cond, body } = &line.kind
                && matches!(cond.kind, ExprKind::Bool(true))
                && !leaves(body)
            {
                return fail_help(
                    &line.span,
                    "this while never ends",
                    "say when it does: while left > 0 { ... }, or a break or a return in it",
                );
            }
        }
        _ => {}
    }
    let gives = matches!(line.kind, StmtKind::Result(_) | StmtKind::Unmatched) || never_ends(line);
    if last && !gives {
        read_as_amount(line, around)?;
        let kind = match stmt_kind(&line.kind) {
            "assign" => "change of a var",
            kind => kind,
        };
        return fail_help(
            &line.span,
            format!("the last line gives the value, and a {kind} gives none"),
            "add a line with the value after it",
        );
    }
    Ok(())
}

// What puts back in a name what a method makes of it: other languages change what the name holds, and here nothing does
// but a line that says it, `pairs = pairs.with(key, value)`.
fn changes_nothing(value: &Expr) -> Option<String> {
    let ExprKind::Method { recv, name, args, .. } = &value.kind else { return None };
    let ExprKind::Name(of) = &recv.kind else { return None };
    let of = written_name(of);
    match (name.as_str(), args.as_slice()) {
        ("with" | "without", _) => Some(format!("{of} = {}", show_written(value))),
        ("push" | "append" | "add", [one]) => Some(format!("{of} = {of} + [{}]", show_written(one))),
        _ => None,
    }
}

// Whether lines that end with no value have it in their last line, where a name after a number was read as a currency:
// `let cut = n / 2 cut * cut`.
fn read_as_amount(line: &Stmt, around: &Around) -> Result<()> {
    let (whole, given) = around.whole;
    let mut names: Vec<&str> = given.iter().map(|param| param.name.as_str()).collect();
    walk_expr(whole, &mut |e| {
        if let ExprKind::Block(lines) = &e.kind {
            each_stmt(lines, &mut |line| {
                if let StmtKind::Let { name, .. } | StmtKind::Var { name, .. } | StmtKind::Each { item: name, .. } =
                    &line.kind
                {
                    names.push(written_name(name));
                }
            });
        }
    });
    let mut amount = None;
    for e in stmt_exprs(line) {
        walk_expr(e, &mut |e| {
            if let ExprKind::Money { cur, .. } | ExprKind::Currency { cur, .. } = &e.kind
                && names.contains(&cur.to_lowercase().as_str())
            {
                amount.get_or_insert_with(|| (e, cur.to_lowercase()));
            }
        });
    }
    let Some((e, name)) = amount else { return Ok(()) };
    fail_help(
        &e.span,
        format!("{name} after a value on its line is a currency, and {} an amount of it", show_written(e)),
        format!("start a line of its own with {name}"),
    )
}

/// Whether a line that is a name alone, which gives nothing where it is, is a word of another language, as `mut` of
/// `mut n = 1` is, and what is written for it.
///
/// # Errors
///
/// When it is one.
pub(super) fn foreign_word(line: &Stmt) -> Result<()> {
    if let StmtKind::Result(Expr { kind: ExprKind::Name(word), span, .. }) = &line.kind
        && let Some(help) = foreign::sign("", word, "")
    {
        return fail_help(span, format!("{word} is no word of the language"), help);
    }
    Ok(())
}

// Whether a line may change a name.
fn changed(name: &str, span: &Span, around: &Around) -> Result<()> {
    match around.vars.iter().position(|var| var == name) {
        Some(at) if at >= around.own => return Ok(()),
        Some(_) => {
            return fail_help(
                span,
                format!("{name} is changed inside a value, and a value changes nothing"),
                format!("let these lines give the value, and change it after them: {name} = ..."),
            );
        }
        None => {}
    }
    // A name nothing binds is most often a slip of the keys in that of a var.
    let (whole, given) = around.whole;
    let given = given.iter().map(|param| param.name.clone()).collect();
    let unknown = free_places(whole, &given).into_iter().any(|(free, at)| free == name && at == span);
    let near = if unknown { slip(span, name, around.vars.iter().map(String::as_str)) } else { Slip::default() };
    let mut err = CompileError::new(span.clone(), format!("{name} is not a var, and only a var is changed"));
    err.help = near.help.or_else(|| Some(format!("var {name} = ... on a line before it")));
    err.replace = near.replace;
    Err(err)
}

/// Whether nothing after a line runs: it leaves its lines, on each way through it.
#[must_use]
pub fn never_ends(line: &Stmt) -> bool {
    let last = |lines: &[Stmt]| lines.last().is_some_and(never_ends);
    match &line.kind {
        // No case of a `match` is left to take a value that is there.
        StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue | StmtKind::Unmatched => true,
        StmtKind::If { then, els, .. } => last(then) && last(els),
        StmtKind::While { cond, body } => matches!(cond.kind, ExprKind::Bool(true)) && !breaks(body),
        StmtKind::Let { expr, .. } | StmtKind::Var { expr, .. } | StmtKind::Assign { expr, .. } => never_gives(expr),
        _ => false,
    }
}

// Whether each way through a value leaves the lines it is in, so that it gives nothing: `if a { return 1 } else { break }`.
fn never_gives(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Block(lines) => lines.last().is_some_and(never_ends),
        ExprKind::If { cond, then, els } => never_gives(cond) || never_gives(then) && never_gives(els),
        // The cases take each value there is.
        ExprKind::Match(one) => never_gives(&one.of) || never_gives(&one.body),
        ExprKind::Unmatched => true,
        // What is worked out only when the rest asks for it, or once for each row, may not be.
        ExprKind::Lambda(_) => false,
        ExprKind::Binop { op, a, .. } if op == "and" || op == "or" => never_gives(a),
        ExprKind::Method { recv, .. } => never_gives(recv),
        ExprKind::Map { list, .. } | ExprKind::Fold { list, .. } => never_gives(list),
        _ => children(e).into_iter().any(never_gives),
    }
}

// Whether lines of a loop break it, on some way through them.
fn breaks(lines: &[Stmt]) -> bool {
    lines.iter().any(|line| {
        let inner = !matches!(line.kind, StmtKind::Each { .. } | StmtKind::While { .. });
        matches!(line.kind, StmtKind::Break)
            || stmt_exprs(line).into_iter().any(breaks_in)
            || inner && inner_blocks(line).into_iter().any(|lines| breaks(lines))
    })
}

fn breaks_in(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Block(lines) => breaks(lines),
        ExprKind::Lambda(_) => false,
        ExprKind::Map { list, init, .. } => breaks_in(list) || init.as_deref().is_some_and(breaks_in),
        ExprKind::Fold { list, init, .. } => breaks_in(list) || breaks_in(init),
        _ => children(e).into_iter().any(breaks_in),
    }
}

// Whether lines of a loop leave it, by breaking it or by ending the pure or the function it is in.
fn leaves(lines: &[Stmt]) -> bool {
    let returns = |line: &Stmt| matches!(line.kind, StmtKind::Return(_));
    let mut ends = breaks(lines) || any_stmt(lines, &returns);
    each_stmt(lines, &mut |line| ends |= stmt_exprs(line).into_iter().any(|e| ends_by(e, &returns)));
    ends
}

// Whether a value may end the lines it is in before it is there: a `?` in it does, and lines in it such as these.
fn ends_by(e: &Expr, such: &impl Fn(&Stmt) -> bool) -> bool {
    let mut ends = false;
    walk_own(e, &mut |e| {
        ends |= match &e.kind {
            ExprKind::Try(_) => true,
            ExprKind::Block(lines) => any_stmt(lines, such),
            _ => false,
        };
    });
    ends
}
