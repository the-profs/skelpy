//! The parser of a program: a `.sky` file, the setup of a view, and the pieces of a view's template, each read from
//! its place so a mistake names that place.

use super::ast;
use super::ast::{
    Action, Alias, Arg, Base, CallPurpose, CallRef, Daily, Else, Expr, ExprKind, Field, FieldValue, ForHead, Form,
    GateCall, Item, ItemKind, KindParam, Lines, Look, Lookup, Named, OldInput, OldScreen, OldUi, OldUiKind, Owned,
    Param, Part, PartName, Path, Pattern, Place, Read, SType, Screen, Secret, SheetRole, Source, Step, Stmt, StmtKind,
    Ui, UiKind, Unop, WasName, WidgetEvent,
};
use super::ast::{As, End, FUNCTION, NO_NAME, SELF, Signature, TUPLE};
use super::lexer::{StrPart, Tok, TokKind, UI_WORDS, check_order, lex, lex_view, prec, read_source};
use super::show::{
    asked_of, held_name, is_held, quoted, quoted_pattern, show_asked_shape, show_ends, show_expr, show_kind,
    show_shape, show_type, unseen,
};
use crate::check::each::Each;
use crate::check::lines::all_leave;
use crate::check::walk::{
    children, children_mut, inner_blocks, inner_blocks_mut, inner_uis_mut, stmt_exprs, stmt_exprs_mut, ui_exprs_mut,
};
use crate::errors::suggest::did_you_mean;
use crate::errors::{CompileError, Found, Replace, Result, Span, foreign};
use crate::sentences::FAILURES;
use crate::text::{own_name, starts_upper};
use crate::value::Value;
use crate::value::number::Number;
use crate::value::time::{UNITS, unit_ms};
use std::collections::HashSet;
use std::sync::Arc;

/// Three small letters after an amount are its currency, `5 eur`, but for the words that may follow a value in a
/// form: `shared n = 0 was old_n`, and `after 0.ms remind() in org key k`.
pub const NOT_CURRENCIES: &[&str] = &["was", "key", "use"];

/// What a package gives a program: kinds that are named and stand on their own.
pub const EXPORTABLE: &[&str] = &["record", "enum", "interface", "view", "message", "pure", "effect", "component"];

/// What a file of a program may give the other files: every declaration with a name.
pub const MODULE_EXPORTABLE: &[&str] = &[
    "record",
    "enum",
    "interface",
    "view",
    "message",
    "pure",
    "effect",
    "component",
    "shared",
    "flow",
    "secret",
    "gate",
    "purpose",
    "relation",
    "old-screen",
    "old-component",
];

// How tightly what compares two values binds, as `prec` says of `==`: an `is`, an `in`, and the end of what a `not` turns.
const COMPARED: u8 = 3;

// What a name is instead of a word of the language.
const OTHER_NAME: &str = "choose another name: the words of the language are listed in the reference, under Keywords";

// The words that start a line of a block that gives a value, and never a value.
const LINES: &[&str] = &["let", "var", "for", "while", "return", "break", "continue"];

// The words that start a line of an effect or of a test, which a block that gives a value does not have.
const EFFECT_LINES: &[&str] =
    &["allow", "reject", "forget", "after", "stop", "drop", "gate", "session", "close", "tell", "expect"];

/// How deep a program may nest: an expression in another, a block in another.
const MAX_DEPTH: u32 = 200;

// What to do with what stands after a part that ends its line.
const STARTS_A_LINE: &str = "what comes after it starts a line of its own";

// The words an item starts with, which are names everywhere else.
const ITEM_WORDS: &[&str] = &[
    "shared",
    "replica",
    "record",
    "view",
    "message",
    "pure",
    "effect",
    "screen",
    "flow",
    "enum",
    "migrate",
    "every",
    "secret",
    "gate",
    "component",
    "use",
    "test",
    "bench",
    "export",
    "import",
    "interface",
    "implement",
    "purpose",
    "relation",
    "tenant",
];

/// The items of a `.sky` file.
///
/// # Errors
///
/// The mistakes of its syntax, at least one of each item that has any.
pub fn parse(source: &str, file: Option<&Arc<str>>) -> Result<Vec<Item>> {
    let mut found = Found::default();
    let items = parse_on(source, file, &mut found);
    found.settle()?;
    Ok(items)
}

/// The items of a `.sky` file that read, and the mistakes of the others, added to `found`: a mistake hides what is
/// after it in its own item, and no other item.
pub fn parse_on(source: &str, file: Option<&Arc<str>>, found: &mut Found) -> Vec<Item> {
    let read = on_stack(|| {
        let source = read_source(source);
        check_order(&source, file)?;
        let mut parser = Parser::new(lex(&source, &Span::at(1, 1, file))?);
        let items = parser.program();
        Ok((items, parser.met(None)))
    });
    match read {
        Ok((items, met)) => {
            for err in met {
                found.push(err);
            }
            items
        }
        Err(err) => {
            found.push(err);
            Vec::new()
        }
    }
}

/// How much stack a reading of a program may take: a program may nest 200 deep, and each level is a few calls of the
/// parser, whose frames are larger in a build that is not optimized. It is reserved, and taken only as it is used.
#[cfg(not(target_family = "wasm"))]
const STACK: usize = 64 * 1024 * 1024;

/// `read` run where the stack holds the deepest program the language takes, whatever stack its caller has: on a
/// thread of its own, but on WebAssembly, which has none, where the build gives the stack.
///
/// # Panics
///
/// When `read` panics, or the system gives no thread.
pub fn on_stack<T: Send>(read: impl FnOnce() -> T + Send) -> T {
    #[cfg(not(target_family = "wasm"))]
    {
        std::thread::scope(|scope| {
            let reader =
                std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, read).expect("a thread to read on");
            reader.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }
    #[cfg(target_family = "wasm")]
    read()
}

/// The setup of a view, read from its place, `at`.
///
/// # Errors
///
/// The mistakes of its syntax.
pub fn parse_setup(source: &str, at: &Span, view: &ViewHead) -> Result<Vec<Item>> {
    whole(lex(source, at), |p| Ok(p.setup(view)))
}

/// A kind as the header of a log writes it, `Map[Text, shop.Order]`; none of a text that is not one.
#[must_use]
pub fn parse_kind(text: &str) -> Option<SType> {
    whole(lex(text, &Span::at(1, 1, None)), Parser::ty).ok()
}

/// The signature of a method of the library, with the kinds it takes, as that of a pure is written:
/// `map[U](each: pure(T) -> U) -> List[U]`.
///
/// # Errors
///
/// The mistakes of its syntax.
pub fn parse_signature(source: &str) -> Result<(Vec<KindParam>, Signature)> {
    whole(lex(source, &Span::at(1, 1, None)), |p| {
        let span = p.peek().span.clone();
        let name = p.eat_id()?;
        let (kinds, params) = (p.kind_params(&name)?, p.params()?);
        p.eat_sym("->")?;
        Ok((kinds, Signature { name, params, ret: p.ty()?, span }))
    })
}

/// An expression of a view, read from its place.
///
/// # Errors
///
/// The mistakes of its syntax, and anything after it.
pub fn parse_expr_at(source: &str, at: &Span) -> Result<Expr> {
    whole(lex_view(source, at), Parser::expr)
}

/// A condition of a view, read from its place.
///
/// # Errors
///
/// The mistakes of its syntax, and anything after it.
pub fn parse_condition_at(source: &str, at: &Span) -> Result<Expr> {
    whole(lex_view(source, at), Parser::condition)
}

/// An action of a view, read from its place.
///
/// # Errors
///
/// The mistakes of its syntax, and anything after it.
pub fn parse_action_at(source: &str, at: &Span) -> Result<Action> {
    whole(lex_view(source, at), |p| {
        let action = p.action()?;
        p.after_action()?;
        Ok(action)
    })
}

/// An action of an event of a view, with the condition after `when` that it waits on.
///
/// # Errors
///
/// The mistakes of its syntax, and anything after it.
pub fn parse_on_at(source: &str, at: &Span) -> Result<(Action, Option<Expr>)> {
    whole(lex_view(source, at), |p| {
        let action = p.action()?;
        if !p.is_word("when") {
            p.after_action()?;
            return Ok((action, None));
        }
        p.eat_word("when")?;
        Ok((action, Some(p.condition()?)))
    })
}

/// The head of an `s-for`, read from its place.
///
/// # Errors
///
/// The mistakes of its syntax, and anything after it.
pub fn parse_for_at(source: &str, at: &Span) -> Result<ForHead> {
    whole(lex_view(source, at), Parser::for_head)
}

/// What a view's setup is of: its name, whether it is a screen, and its place.
#[derive(Clone, Debug)]
pub struct ViewHead {
    /// The name.
    pub name: String,
    /// Whether it is a screen.
    pub screen: bool,
    /// Its place.
    pub span: Span,
}

// A piece read whole: what follows it in its text is a mistake.
fn whole<T>(toks: Result<Vec<Tok>>, read: impl FnOnce(&mut Parser) -> Result<T>) -> Result<T> {
    let mut parser = Parser::new(toks?);
    parser.finish(|p| {
        let out = read(p)?;
        p.done()?;
        Ok(out)
    })
}

fn fail<T>(span: &Span, reason: impl Into<String>) -> Result<T> {
    Err(CompileError::new(span.clone(), reason))
}

fn fail_help<T>(span: &Span, reason: impl Into<String>, help: impl Into<String>) -> Result<T> {
    Err(CompileError::new(span.clone(), reason).help(help))
}

fn three_letters(s: &str) -> bool {
    s.len() == 3 && s.bytes().all(|b| b.is_ascii_lowercase())
}

// An expression that holds others, its level counted from theirs: past `MAX_DEPTH` it is a mistake.
fn holding(span: Span, kind: ExprKind) -> Result<Expr> {
    let mut e = plain(span, kind);
    e.level = 1 + match &e.kind {
        ExprKind::Block(lines) => lines_level(lines),
        _ => children(&e).iter().map(|kid| kid.level.max(1)).max().unwrap_or(0),
    };
    if e.level > MAX_DEPTH {
        return fail_help(
            &e.span,
            format!("this expression is nested deeper than {MAX_DEPTH} levels"),
            "name a part of it with let, or split it into pures",
        );
    }
    Ok(e)
}

// How deep lines nest: the deepest of their expressions, and of the lines inside them, one deeper.
fn lines_level(lines: &[Stmt]) -> u32 {
    let of = |line: &Stmt| {
        let own = stmt_exprs(line).into_iter().map(|e| e.level.max(1));
        own.chain(inner_blocks(line).into_iter().map(|lines| 1 + lines_level(lines))).max().unwrap_or(1)
    };
    lines.iter().map(of).max().unwrap_or(1)
}

// What writes a var whole where a program wrote a part of it, `prices[0] = value` or `order.total = value`.
fn written_whole(part: &Expr) -> String {
    match &part.kind {
        ExprKind::Index { a, i } if matches!(a.kind, ExprKind::Name(_)) => {
            let of = show_expr(a);
            format!("{of} = {of}.with({}, value)", show_expr(i))
        }
        ExprKind::Field { a, name, .. }
            if matches!(a.kind, ExprKind::Name(_)) && !name.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            let of = show_expr(a);
            format!("{of} = Order {{ ..{of}, {name}: value }}, with the name of its record")
        }
        _ => "order = Order { ..order, total: 3 }, or pairs = pairs.with(key, value)".to_string(),
    }
}

// The value lines between braces give: a line that is a value is that value, and any others a block.
fn valued(span: &Span, mut lines: Vec<Stmt>) -> Result<Expr> {
    if is_one_value(&lines)
        && let Some(StmtKind::Result(value)) = lines.pop().map(|line| line.kind)
    {
        return Ok(value);
    }
    holding(span.clone(), ExprKind::Block(lines))
}

// Whether lines are one, and it is a value.
fn is_one_value(lines: &[Stmt]) -> bool {
    matches!(lines, [Stmt { kind: StmtKind::Result(_), .. }])
}

// What names an item: its name, or the shape that names what it holds, with the names it gives. The whole is then under
// the text of the shape, which no name of a program is.
struct Binder {
    name: String,
    shape: Option<Box<ast::Shape>>,
    parts: Vec<PartName>,
}

impl Binder {
    // The names of a shape that holds of every value of its kind, as `shape.asks()` says; `given` is what a `let` gives
    // it, which an `else` may follow.
    fn of(shape: ast::Shape, given: Option<&Expr>) -> Result<Binder> {
        if let Some(part) = shape.asks() {
            let help = if let Some(given) = given {
                format!("let {} = {} else {{ ... }}", show_shape(&shape), show_expr(given))
            } else {
                format!("ask for it with a match, or with is: if found is {} {{ ... }}", show_asked_shape(&shape))
            };
            return fail_help(&part.span, may_not_be(part), help);
        }
        let parts = shape.names();
        Ok(Binder { name: show_shape(&shape), shape: Some(Box::new(shape)), parts })
    }
}

// What is said of a part of a shape that a value may not have, where no case is left for it.
fn may_not_be(part: &ast::Shape) -> String {
    format!("{} may not be what is there, and a name is given to what always is", show_shape(part))
}

// How a line of a test names what a value holds, which stops the test when it holds nothing.
fn let_in_test(shape: &ast::Shape, of: &Expr) -> String {
    match &shape.kind {
        ast::ShapeKind::Some(held) | ast::ShapeKind::Ok(held) if held.asks().is_none() => {
            format!("let {} = {}?, which stops the test when there is none", show_shape(held), asked_of(of))
        }
        _ => format!("expect {} is {}", show_expr(of), show_asked_shape(shape)),
    }
}

// The names of a shape, of `(k, v) in body`, made in the body the places of the whole that they name. No name made inside
// hides one of them but that of a `let`, which `names.rs` sees to.
fn unpack(e: &mut Expr, whole: &str, names: &[PartName]) -> Result<()> {
    if names.is_empty() {
        return Ok(());
    }
    match &mut e.kind {
        ExprKind::Name(name) => {
            if let Some(part) = names.iter().find(|one| one.name == *name) {
                e.kind = place_of(whole, &part.steps, &e.span);
            }
            Ok(())
        }
        ExprKind::Block(lines) => unpack_lines(lines, whole, names.to_vec()),
        _ => children_mut(e).into_iter().try_for_each(|kid| unpack(kid, whole, names)),
    }
}

// The same of the lines of a block: from the line that binds a name again, the name is what it is bound to there.
fn unpack_lines(lines: &mut [Stmt], whole: &str, mut names: Vec<PartName>) -> Result<()> {
    for line in lines {
        stmt_exprs_mut(line).into_iter().try_for_each(|e| unpack(e, whole, &names))?;
        match &line.kind {
            StmtKind::Let { name, .. } | StmtKind::Var { name, .. } => names.retain(|one| one.name != *name),
            StmtKind::Assign { name, .. } if names.iter().any(|one| one.name == *name) => {
                return fail_help(
                    &line.span,
                    format!("{name} is a part of {whole} here, and only a var is changed"),
                    format!("var other = {name}, and other = ..."),
                );
            }
            _ => {}
        }
        for block in inner_blocks_mut(line) {
            unpack_lines(block, whole, names.clone())?;
        }
    }
    Ok(())
}

/// What a loop draws, where the names of the shape of its head are the places of the row that they name.
///
/// # Errors
///
/// What `unpack` says.
pub fn unpack_drawn(head: &ForHead, drawn: &mut [Ui]) -> Result<()> {
    head.shape.as_ref().map_or(Ok(()), |shape| unpack_nodes(drawn, &head.item, &shape.names()))
}

fn unpack_nodes(nodes: &mut [Ui], whole: &str, names: &[PartName]) -> Result<()> {
    for node in nodes {
        if let UiKind::For { head, .. } = &mut node.kind {
            // `line in lines`, with `lines` a part of the row, walks a value, and not a flow of that name.
            let root = head.flow.split('.').next();
            if names.iter().any(|one| Some(one.name.as_str()) == root) {
                head.flow.clear();
                head.args.clear();
            }
        }
        ui_exprs_mut(node).into_iter().try_for_each(|e| unpack(e, whole, names))?;
        inner_uis_mut(node).into_iter().try_for_each(|inner| unpack_nodes(inner, whole, names))?;
    }
    Ok(())
}

// What a case asks of the value at a place, each a condition the ones after it may read the names of; `made` counts the
// names made for what the case does not name.
fn asked(shape: &ast::Shape, at: &Expr, made: &mut usize, out: &mut Vec<Expr>) -> Result<()> {
    use ast::ShapeKind as S;
    let place = |kind: ExprKind| holding(shape.span.clone(), kind);
    let whole = || {
        let mut at = at.clone();
        crate::check::walk::renew(&mut at);
        Box::new(at)
    };
    // What holds values: the name of each, given by the case or made here, and then what is asked of those.
    let mut inside = |held: &[&ast::Shape], pattern: &dyn Fn(Vec<String>) -> Pattern| -> Result<()> {
        let mut asks = Vec::new();
        let names = held.iter().map(|of| match &of.kind {
            S::Name(name) => name.clone(),
            _ if of.asks_nothing() => String::new(),
            _ => {
                let name = held_name(&show_shape(of), *made);
                *made += 1;
                asks.push((*of, plain(of.span.clone(), ExprKind::Name(name.clone()))));
                name
            }
        });
        let pattern = pattern(names.collect());
        out.push(place(ExprKind::Is { a: whole(), pattern })?);
        asks.into_iter().try_for_each(|(of, at)| asked(of, &at, made, out))
    };
    let one = |pattern: fn(String) -> Pattern| move |mut names: Vec<String>| pattern(names.remove(0));
    match &shape.kind {
        S::Any => {}
        S::Name(name) => out.push(place(ExprKind::Is { a: whole(), pattern: Pattern::Held(name.clone()) })?),
        S::None => out.push(place(ExprKind::Is { a: whole(), pattern: Pattern::None })?),
        S::Tag(tag, held) => inside(&held.iter().collect::<Vec<_>>(), &|names| Pattern::Tag(tag.clone(), names))?,
        S::Some(of) => inside(&[of], &one(Pattern::Some))?,
        S::Ok(of) => inside(&[of], &one(Pattern::Ok))?,
        S::Err(of) => inside(&[of], &one(Pattern::Err))?,
        S::Value(value) => {
            let mut value = value.clone();
            crate::check::walk::renew(&mut value);
            out.push(place(if let ExprKind::Pattern(_) = value.kind {
                ExprKind::Method {
                    recv: whole(),
                    name: "matches".into(),
                    args: vec![value],
                    kind: None,
                    reads: None,
                    as_: None,
                    in_: None,
                    purpose: None,
                    of_text: true,
                }
            } else {
                ExprKind::Binop { op: "==".into(), a: whole(), b: Box::new(value) }
            })?);
        }
        S::Tuple(all) => {
            for (n, part) in all.iter().enumerate() {
                let at = place(field(*whole(), n.to_string(), part.span.clone()))?;
                asked(part, &at, made, out)?;
            }
        }
        S::Record(_, fields) => {
            for (name, part) in fields {
                let at = place(field(*whole(), name.clone(), part.span.clone()))?;
                asked(part, &at, made, out)?;
            }
        }
        S::Either(_) if shape.asks_nothing() => {}
        S::Either(all) => {
            let mut either: Option<Expr> = None;
            for one in all {
                let mut asks = Vec::new();
                asked(one, at, made, &mut asks)?;
                let one = joined(asks, "and")?.expect("a shape that asks something");
                either = Some(match either {
                    None => one,
                    Some(before) => place(ExprKind::Binop { op: "or".into(), a: Box::new(before), b: Box::new(one) })?,
                });
            }
            out.extend(either);
        }
    }
    Ok(())
}

// The pattern of a shape that one question asks, whose parts it names or leaves; none of one that takes more.
fn one_question(shape: &ast::Shape) -> Option<Pattern> {
    use ast::ShapeKind as S;
    let name = |part: &ast::Shape| match &part.kind {
        S::Any => Some(String::new()),
        S::Name(name) => Some(name.clone()),
        _ => None,
    };
    match &shape.kind {
        S::None => Some(Pattern::None),
        S::Some(of) => name(of).map(Pattern::Some),
        S::Ok(of) => name(of).map(Pattern::Ok),
        S::Err(of) => name(of).map(Pattern::Err),
        S::Tag(tag, held) => {
            held.iter().map(name).collect::<Option<Vec<_>>>().map(|names| Pattern::Tag(tag.clone(), names))
        }
        _ => None,
    }
}

// Conditions joined by an operator, in their order; none of none.
fn joined(all: Vec<Expr>, op: &str) -> Result<Option<Expr>> {
    let mut out: Option<Expr> = None;
    for one in all {
        out = Some(match out {
            None => one,
            Some(before) => {
                let span = one.span.clone();
                holding(span, ExprKind::Binop { op: op.into(), a: Box::new(before), b: Box::new(one) })?
            }
        });
    }
    Ok(out)
}

// The names a case gives, each once.
fn named_once(shape: &ast::Shape, seen: &mut HashSet<String>) -> Result<()> {
    match &shape.kind {
        ast::ShapeKind::Name(name) if !seen.insert(name.clone()) => {
            return fail(&shape.span, format!("{name} is named twice"));
        }
        // What one of them names the others do not.
        ast::ShapeKind::Either(all) => {
            fn first(shape: &ast::Shape) -> Option<(&Span, &String)> {
                match &shape.kind {
                    ast::ShapeKind::Name(name) => Some((&shape.span, name)),
                    _ => shape.parts().into_iter().find_map(first),
                }
            }
            if let Some((at, name)) = all.iter().find_map(first) {
                return fail_help(
                    at,
                    format!("{name} is named in a part of a shape that may not be the one that holds"),
                    "ask each on its own, or write _ for what it does not name",
                );
            }
        }
        _ => {}
    }
    shape.parts().into_iter().try_for_each(|part| named_once(part, seen))
}

// A case as it was read: what it takes, the condition it is, none when it takes anything, and what it does.
struct ReadCase<T> {
    span: Span,
    cond: Option<Expr>,
    then: T,
}

// The cases of a `match` as the program writes them, and as they were read, up to one that takes anything.
type ReadCases<T> = (Vec<ast::Case>, Vec<ReadCase<T>>);

// What a `match` matches: the value, the name it is held by, worked out once, and how its cases read it. A name is read
// where it is.
struct Matched {
    of: Expr,
    held: Option<String>,
    at: Expr,
}

fn matched(of: Expr) -> Matched {
    let held = (!matches!(of.kind, ExprKind::Name(_))).then(|| held_name(&show_expr(&of), 0));
    let at = held.clone().map_or_else(|| of.clone(), |name| plain(of.span.clone(), ExprKind::Name(name)));
    Matched { of, held, at }
}

// A `match` as a value, whose cases are the `if`s they are.
fn match_value(span: Span, of: Matched, (cases, read): ReadCases<Vec<Stmt>>) -> Result<Expr> {
    let mut body = plain(span.clone(), ExprKind::Unmatched);
    for case in read.into_iter().rev() {
        let then = valued(&case.span, case.then)?;
        body = match case.cond {
            None => then,
            Some(cond) => {
                let kind = ExprKind::If { cond: Box::new(cond), then: Box::new(then), els: Box::new(body) };
                holding(case.span, kind)?
            }
        };
    }
    let Matched { of, held, .. } = of;
    holding(span, ExprKind::Match(Box::new(ast::Match { of, held, cases, body })))
}

// A `match` as lines: what it matches held under a name, and its cases as the `if`s they are.
fn match_apart(span: Span, of: Matched, (cases, read): ReadCases<Vec<Stmt>>, body: &mut Vec<Stmt>) {
    let Matched { of, held, at } = of;
    if let Some(name) = held {
        body.push(stmt(span.clone(), StmtKind::Let { name, shape: None, ty: None, expr: of }));
    }
    let mut els = vec![stmt(span.clone(), StmtKind::Unmatched)];
    for case in read.into_iter().rev() {
        els = match case.cond {
            None => case.then,
            Some(cond) => vec![stmt(case.span, StmtKind::If { cond, then: case.then, els })],
        };
    }
    body.push(stmt(span, StmtKind::Cases { of: at, cases, goes_on: false }));
    body.extend(els);
}

// A `let` that says what is done when its shape is not what is there, `let some(order) = found else { ... }`. The lines
// after it, to the end of the block, are those of the case that holds.
struct Guard {
    span: Span,
    of: Expr,
    shape: ast::Shape,
    otherwise: Span,
    els: Vec<Stmt>,
}

impl Guard {
    fn over(self, then: Vec<Stmt>, body: &mut Vec<Stmt>) -> Result<()> {
        let Guard { span, of, shape, otherwise, els } = self;
        let Matched { of, held, at } = matched(of);
        if let Some(name) = held {
            body.push(stmt(span.clone(), StmtKind::Let { name, shape: None, ty: None, expr: of }));
        }
        let mut asks = Vec::new();
        asked(&shape, &at, &mut 0, &mut asks)?;
        let cond = joined(asks, "and")?.expect("a shape that asks something");
        let case = |shape: ast::Shape| ast::Case { shape, guarded: false };
        let cases = vec![case(shape), case(ast::Shape { span: otherwise, kind: ast::ShapeKind::Any })];
        body.push(stmt(span.clone(), StmtKind::Cases { of: at, cases, goes_on: true }));
        body.push(stmt(span, StmtKind::If { cond, then, els }));
        Ok(())
    }
}

// The one line of a case, which is no `let` with an `else`: nothing after it would read what it names.
fn followed(guard: Option<Guard>, line: Vec<Stmt>) -> Result<Vec<Stmt>> {
    guard.map_or(Ok(line), |guard| {
        fail_help(
            &guard.span,
            "a let with an else is for the lines after it, and this case is one line",
            "write its lines between braces: Paid -> { ... }",
        )
    })
}

// An `if` as a value.
fn if_value(span: Span, cond: Expr, then: Vec<Stmt>, els: Vec<Stmt>) -> Result<Expr> {
    let (then, els) = (Box::new(valued(&span, then)?), Box::new(valued(&span, els)?));
    holding(span, ExprKind::If { cond: Box::new(cond), then, els })
}

// Each name of a shape, `(count, name) = pair`, bound to its place of the whole.
fn lets(whole: &str, parts: Vec<PartName>) -> Vec<Stmt> {
    let line = |PartName { at, steps, name }| {
        let expr = plain(at.clone(), place_of(whole, &steps, &at));
        stmt(at, StmtKind::Let { name, shape: None, ty: None, expr })
    };
    parts.into_iter().map(line).collect()
}

// An expression that reads the names some lines give.
fn knowing(named: &[Stmt], expr: Expr) -> Result<Expr> {
    if named.is_empty() {
        return Ok(expr);
    }
    let span = expr.span.clone();
    let value = stmt(span.clone(), StmtKind::Result(expr));
    holding(span, ExprKind::Block(named.iter().cloned().chain([value]).collect()))
}

// A field of a value, as the parser reads it: the checker finds the record it is of.
fn field(of: Expr, name: String, at: Span) -> ExprKind {
    ExprKind::Field { a: Box::new(of), name, at: Some(at), rec: None, blank: None, base: Base::There }
}

// What the whole of this name holds at the end of the steps of a shape.
fn place_of(whole: &str, steps: &[String], at: &Span) -> ExprKind {
    steps
        .iter()
        .fold(ExprKind::Name(whole.to_string()), |of, step| field(plain(at.clone(), of), step.clone(), at.clone()))
}

fn plain(span: Span, kind: ExprKind) -> Expr {
    Expr::new(span, kind)
}

// The name a chain of fields of a name writes, `orders.all`; none of any other expression.
fn dotted(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Name(name) => Some(name.clone()),
        ExprKind::Field { a, name, .. } => Some(format!("{}.{name}", dotted(a)?)),
        _ => None,
    }
}

fn item(span: Span, kind: ItemKind) -> Item {
    Item { span, kind, exported: false, lines: Lines::default() }
}

fn stmt(span: Span, kind: StmtKind) -> Stmt {
    Stmt { span, kind }
}

// A pure up to its parameters: where it is named, its name, the kinds it takes, and what it is given.
struct PureHead {
    span: Span,
    name: String,
    kinds: Vec<KindParam>,
    params: Vec<Param>,
}

// What the lines of a view's setup say: what it brings, and what the screen or the component has.
#[derive(Default)]
struct SetupLines {
    items: Vec<Item>,
    params: Option<Vec<Param>>,
    allow: Option<Expr>,
    locals: Vec<Stmt>,
    presence: Vec<Stmt>,
    own: Vec<Stmt>,
    was: Option<Vec<ast::WasName>>,
    outside: bool,
}

// What the secret of a model or a service says after its address.
#[derive(Default)]
struct OutsideClauses {
    keeps_nothing: bool,
    forget_path: Option<String>,
    waits: Option<ast::Bound>,
    once_by: Option<String>,
}

// What an effect's header says: what it holds, what it reads that may be old, what it uses a person's data for, where
// it runs among the organisations, the domain it works in, and its bounds.
#[derive(Default)]
struct EffectHeader {
    locks: Vec<ast::Named>,
    reads: Vec<Read>,
    purposes: Option<Vec<String>>,
    place: Option<ast::Place>,
    domain: Option<ast::DomainLock>,
    commits: Option<ast::Bound>,
    waits: Option<ast::Bound>,
    steps: Option<ast::Bound>,
}

/// The kind of an item, as a mistake names it.
#[must_use]
pub fn item_kind(item: &ItemKind) -> &'static str {
    match item {
        ItemKind::Shared(ast::Shared { .. }) => "shared",
        ItemKind::Record(ast::Record { .. }) => "record",
        ItemKind::Purpose(ast::Purpose { .. }) => "purpose",
        ItemKind::Retired(_) => "retired",
        ItemKind::LogKeep(_) => "log keep",
        ItemKind::Migrate(ast::Migrate { .. }) => "migrate",
        ItemKind::View(ast::View { .. }) => "view",
        ItemKind::Message(ast::Message { .. }) => "message",
        ItemKind::Pure(ast::Pure { .. }) | ItemKind::Versioned(_) => "pure",
        ItemKind::Interface(_) => "interface",
        ItemKind::Implement(_) => "implement",
        ItemKind::Effect(ast::Effect { .. }) => "effect",
        ItemKind::Tenant { .. } => "tenant",
        ItemKind::Relation { .. } => "relation",
        ItemKind::Screen(_) => "screen",
        ItemKind::Flow(ast::Flow { .. }) => "flow",
        ItemKind::Enum(ast::Enum { .. }) => "enum",
        ItemKind::Test(test) => {
            if test.bench {
                "bench"
            } else {
                "test"
            }
        }
        ItemKind::Component(ast::Component { .. }) => "component",
        ItemKind::OldScreen(_) => "old-screen",
        ItemKind::OldComponent { .. } => "old-component",
        ItemKind::Asset { .. } => "asset",
        ItemKind::Widget(ast::Widget { .. }) => "widget",
        ItemKind::Sheet { .. } => "sheet",
        ItemKind::Texts { .. } => "texts",
        ItemKind::Use { .. } => "use",
        ItemKind::Import { .. } => "import",
        ItemKind::Every(ast::Every { .. }) => "every",
        ItemKind::Secret(_) => "secret",
        ItemKind::Gate(ast::Gate { .. }) => "gate",
        ItemKind::Invariant(ast::Invariant { .. }) => "invariant",
    }
}

/// The kind of a statement, as a mistake names it.
#[must_use]
pub fn stmt_kind(stmt: &StmtKind) -> &'static str {
    match stmt {
        StmtKind::Allow(_) => "allow",
        StmtKind::Let { .. } => "let",
        StmtKind::If { .. } => "if",
        StmtKind::Cases { .. } | StmtKind::Unmatched => "match",
        StmtKind::For { .. } | StmtKind::Each { .. } => "for",
        StmtKind::Var { .. } => "var",
        StmtKind::While { .. } => "while",
        StmtKind::Return(_) => "return",
        StmtKind::Break => "break",
        StmtKind::Continue => "continue",
        StmtKind::Assign { .. } => "assign",
        StmtKind::Write { .. } => "write",
        StmtKind::Call { .. } => "call",
        StmtKind::Session(_) => "session",
        StmtKind::Close(_) => "close",
        StmtKind::Database { .. } => "database",
        StmtKind::Answers(_) => "answers",
        StmtKind::Expect(_) => "expect",
        StmtKind::ExpectEnd(_) => "expectEnd",
        StmtKind::Local { .. } => "local",
        StmtKind::Presence { .. } => "presence",
        StmtKind::Own { .. } => "own",
        StmtKind::Derived { .. } => "derived",
        StmtKind::Tell { .. } => "tell",
        StmtKind::Reject(_) => "reject",
        StmtKind::Forget(_) => "forget",
        StmtKind::After(_) => "after",
        StmtKind::Stop { .. } => "stop",
        StmtKind::Drop(_) => "drop",
        StmtKind::At { .. } => "at",
        StmtKind::AtOnce { .. } => "atOnce",
        StmtKind::Measure { .. } => "measure",
        StmtKind::GateCall { .. } => "gateCall",
        StmtKind::Result(_) => "result",
        StmtKind::QueueFull { .. } => "queueFull",
    }
}

struct Parser {
    toks: Vec<Tok>,
    i: usize,
    // How far in the item being read starts.
    item_col: u32,
    // How many expressions and blocks are being parsed inside one another.
    nest: u32,
    // The secret parameters of the effect being read: `shop.exec` is sent to a connection only when `shop` is one.
    secret_params: HashSet<String>,
    // Whether a `Name {` here is the block that follows a condition, and not a record.
    no_record: bool,
    // Whether what is read is the value of a case of a `match`, which ends where a line starts with a minus: `-1 -> 0`
    // is the next case.
    case_value: bool,
    // Mistakes the parser reads past, as it knows what was meant: each is said with the others.
    slips: Vec<CompileError>,
    // Whose lines are being read, those of an effect or of a test, which do what the lines of a pure do not.
    lines_of: &'static str,
    // The numbers the `declassify`s read since the body of the effect or the pure being read began, by where each is.
    declassify_rows: Vec<(Span, ast::Bound)>,
}

// What a word of the language is said to be where a name goes.
fn not_a_name(word: &str) -> String {
    format!("{word} is a word of the language, and not a name")
}

impl Parser {
    fn new(toks: Vec<Tok>) -> Parser {
        Parser {
            toks,
            i: 0,
            item_col: 1,
            nest: 0,
            secret_params: HashSet::new(),
            no_record: false,
            case_value: false,
            slips: Vec::new(),
            lines_of: "an effect",
            declassify_rows: Vec::new(),
        }
    }

    // What `read` gives, or every mistake it met.
    fn finish<T>(&mut self, read: impl FnOnce(&mut Parser) -> Result<T>) -> Result<T> {
        let (out, stopped) = match read(self) {
            Ok(out) => (Some(out), None),
            Err(err) => (None, Some(err)),
        };
        let mut met = self.met(stopped);
        match out {
            Some(out) if met.is_empty() => Ok(out),
            _ if met.len() == 1 => Err(met.remove(0)),
            _ => Err(CompileError::many(met)),
        }
    }

    // The mistakes met since this was asked last: those read past, in their order, and the one that stopped a reading.
    fn met(&mut self, stopped: Option<CompileError>) -> Vec<CompileError> {
        let mut met = std::mem::take(&mut self.slips);
        met.sort_by_key(|slip| (slip.span.line, slip.span.col));
        if let Some(mut err) = stopped {
            if err.help.is_none() && err.all.is_empty() {
                err.help = self.foreign(&err.span).map(str::to_string);
            }
            met.extend(err.into_each());
        }
        met
    }

    // What a program writes for what another language writes at a mistake, `a && b`.
    fn foreign(&self, at: &Span) -> Option<&'static str> {
        let place = self.toks.iter().position(|tok| tok.span == *at)?;
        let text = |at: usize| match self.toks.get(at).map(|tok| &tok.kind) {
            Some(TokKind::Sym(s) | TokKind::Kw(s) | TokKind::Id(s)) => s.clone(),
            Some(TokKind::Num(n)) => n.to_string(),
            // A text, by the quote it starts with.
            Some(TokKind::Str { .. }) => "\"".to_string(),
            _ => String::new(),
        };
        let before = place.checked_sub(1).map_or_else(String::new, text);
        foreign::sign(&before, &text(place), &text(place + 1))
    }

    fn enter<T>(&mut self, parse: impl FnOnce(&mut Parser) -> Result<T>) -> Result<T> {
        self.nest += 1;
        if self.nest > MAX_DEPTH {
            return fail_help(
                &self.peek().span,
                format!("this is nested deeper than {MAX_DEPTH} levels"),
                "name a part of it with let, or split it into pures",
            );
        }
        let out = parse(self);
        self.nest -= 1;
        out
    }

    fn program(&mut self) -> Vec<Item> {
        let mut items = Vec::new();
        self.each(|p| {
            let first = p.peek().span.line;
            let item = p.item()?;
            items.push(Item { lines: Lines { first, last: p.line_before(0) }, ..item });
            Ok(())
        });
        items
    }

    // Each of what a file or a setup holds, to its end. After a mistake in one it reads on from the next line, after what
    // it read of that one and no further in, on which one starts: what is between, which starts none, is of the mistake.
    fn each(&mut self, mut read: impl FnMut(&mut Parser) -> Result<()>) {
        let mut lost = false;
        while !self.eof() {
            let at = self.i;
            self.item_col = self.toks[at].span.col;
            // Each starts a line of its own: the comment above a line is of one, and so is the place that a mistake, a
            // page, or an edit says.
            let after_another = at > 0 && self.on_line();
            let Err(err) = read(self) else {
                if after_another {
                    let reason = format!("expected the end of the line, found {}", Parser::desc(&self.toks[at]));
                    self.slips.push(CompileError::new(self.toks[at].span.clone(), reason).help(STARTS_A_LINE));
                }
                lost = false;
                continue;
            };
            if !lost || self.i != at {
                self.slips = self.met(Some(err));
            }
            lost = true;
            self.past(at);
        }
    }

    // To the next line, after a token and what was read since, that starts no further in than it, with nothing of the item
    // it was reading.
    fn past(&mut self, at: usize) {
        let col = self.toks[at].span.col;
        let starts = |i: usize| self.toks[i].span.line > self.toks[i - 1].span.line && self.toks[i].span.col <= col;
        let next = (self.i.max(at + 1)..self.toks.len()).find(|i| starts(*i)).unwrap_or(self.toks.len() - 1);
        let (toks, slips) = (std::mem::take(&mut self.toks), std::mem::take(&mut self.slips));
        *self = Parser { i: next, slips, ..Parser::new(toks) };
    }

    fn done(&self) -> Result<()> {
        if self.eof() { Ok(()) } else { Err(self.wrong_after(format!("unexpected {}", Parser::desc(self.peek())))) }
    }

    // What stands where a value has ended: a `=` there asks whether two values are the same, as it does nowhere else.
    fn wrong_after(&self, reason: String) -> CompileError {
        let wrong = CompileError::new(self.peek().span.clone(), reason);
        if self.is_sym("=") { wrong.help("whether two values are the same is written a == b") } else { wrong }
    }

    // ---- tokens ----

    fn peek_at(&self, n: isize) -> &Tok {
        let at = self.i.checked_add_signed(n);
        at.and_then(|at| self.toks.get(at)).unwrap_or_else(|| self.toks.last().expect("the end of the text"))
    }

    fn peek(&self) -> &Tok {
        self.peek_at(0)
    }

    fn eof(&self) -> bool {
        self.peek().kind == TokKind::Eof
    }

    fn word_at(&self, n: isize) -> Option<&str> {
        match &self.peek_at(n).kind {
            TokKind::Id(s) => Some(s),
            _ => None,
        }
    }

    // Whether a word stands `n` tokens on, of the language's or a name.
    fn is_word_tok(&self, n: isize) -> bool {
        matches!(self.peek_at(n).kind, TokKind::Id(_) | TokKind::Kw(_))
    }

    // Whether a word stands here, one of the language's everywhere or only where it is asked for.
    fn is_kw(&self, s: &str) -> bool {
        self.kw_at(0, s)
    }

    fn kw_at(&self, n: isize, s: &str) -> bool {
        matches!(&self.peek_at(n).kind, TokKind::Kw(k) | TokKind::Id(k) if k == s)
    }

    // The word that a line of an effect or of a test starts with here: `session anna`, `close session anna`, and
    // `gate stripe key "1" { }` are lines, and a name before anything else.
    fn line_word(&self) -> Option<&str> {
        match &self.peek().kind {
            TokKind::Kw(word) => Some(word),
            TokKind::Id(word) if ["session", "close", "gate"].contains(&word.as_str()) => {
                (self.is_id_tok(1) && self.on_line_at(1)).then_some(word)
            }
            _ => None,
        }
    }

    // Whether an item starts here, on a line no further in than the item being read: its word, and what the word is of
    // on its line.
    fn starts_item(&self) -> bool {
        let next = match &self.peek_at(1).kind {
            TokKind::Id(word) => !["where", "limit", "from", "sort", "key"].contains(&word.as_str()),
            TokKind::Str { .. } | TokKind::Num(_) => true,
            _ => false,
        };
        let of_item = self.word_at(0).is_some_and(|word| ITEM_WORDS.contains(&word));
        of_item && next && self.on_line_at(1) && !self.on_line() && self.peek().span.col <= self.item_col
    }

    fn is_id(&self, s: &str) -> bool {
        self.is_id_at(0, s)
    }

    fn is_id_at(&self, n: isize, s: &str) -> bool {
        self.word_at(n) == Some(s)
    }

    fn is_sym(&self, s: &str) -> bool {
        self.sym_at(0, s)
    }

    fn sym_at(&self, n: isize, s: &str) -> bool {
        matches!(&self.peek_at(n).kind, TokKind::Sym(t) if t == s)
    }

    fn is_id_tok(&self, n: isize) -> bool {
        matches!(self.peek_at(n).kind, TokKind::Id(_))
    }

    // Whether the token n ahead starts on the line where the token before it ends.
    fn on_line_at(&self, n: isize) -> bool {
        self.peek_at(n).span.line == self.line_before(n)
    }

    // The line that the word before the one `n` words on ends on.
    fn line_before(&self, n: isize) -> u32 {
        let before = self.peek_at(n - 1);
        match &before.kind {
            TokKind::Str { end, .. } => *end,
            _ => before.span.line,
        }
    }

    fn on_line(&self) -> bool {
        self.on_line_at(0)
    }

    fn desc(t: &Tok) -> String {
        match &t.kind {
            TokKind::Eof => t.written.as_deref().unwrap_or("the end").to_string(),
            // A character that is not seen is said by its number, `U+00A0`.
            TokKind::Sym(s) if s.chars().any(unseen) => {
                s.chars().map(|ch| format!("U+{:04X}", u32::from(ch))).collect::<Vec<_>>().concat()
            }
            TokKind::Id(s) | TokKind::Kw(s) | TokKind::Sym(s) => s.clone(),
            TokKind::Num(n) => n.to_string(),
            TokKind::Literal(n) => n.text.clone(),
            TokKind::Str { s, .. } => format!("\"{s}\""),
            TokKind::Pattern(s) => quoted_pattern(s),
        }
    }

    // What stands here is not what goes here.
    fn not_here<T>(&self, wanted: &str) -> Result<T> {
        let here = self.peek();
        fail(&here.span, format!("expected {wanted}, found {}", Parser::desc(here)))
    }

    fn eat_kw(&mut self, s: &str) -> Result<Span> {
        if !self.is_kw(s) {
            return self.not_here(s);
        }
        self.i += 1;
        Ok(self.peek_at(-1).span.clone())
    }

    fn eat_sym(&mut self, s: &str) -> Result<Span> {
        if !self.is_sym(s) {
            return self.not_here(s);
        }
        self.i += 1;
        Ok(self.peek_at(-1).span.clone())
    }

    fn eat_id(&mut self) -> Result<String> {
        let t = self.peek();
        match &t.kind {
            _ if self.starts_item() => fail(&t.span, format!("expected a name, found {}", Parser::desc(t))),
            TokKind::Kw(s) => fail_help(&t.span, not_a_name(s), OTHER_NAME),
            TokKind::Id(s) => {
                let s = s.clone();
                self.i += 1;
                Ok(s)
            }
            _ => fail(&t.span, format!("expected a name, found {}", Parser::desc(t))),
        }
    }

    // The name of a field, which is read after a dot, so it may be any word.
    fn eat_field(&mut self) -> Result<String> {
        if let TokKind::Kw(word) = &self.peek().kind {
            let word = word.clone();
            self.i += 1;
            return Ok(word);
        }
        self.eat_id()
    }

    fn eat_num(&mut self) -> Result<i64> {
        match self.peek().kind {
            TokKind::Num(n) => {
                self.i += 1;
                Ok(n)
            }
            TokKind::Literal(ref n) => match n.form {
                Form::Whole => fail(&self.peek().span, format!("{} is larger than an Int holds, {}", n.text, i64::MAX)),
                _ => fail(&self.peek().span, format!("expected a whole number, found {}", n.text)),
            },
            _ => fail(&self.peek().span, "expected a number"),
        }
    }

    fn eat_str(&mut self) -> Result<String> {
        let t = self.peek();
        let TokKind::Str { s, parts, .. } = &t.kind else { return fail(&t.span, "expected a string") };
        // A text that is a name, such as a test's, a hint, or a file, is not a value, so a hole in it would not be
        // filled.
        if let Some(StrPart::Hole { src, toks }) = parts.iter().find(|part| matches!(part, StrPart::Hole { .. })) {
            return fail_help(
                &toks[0].span,
                format!("{{{src}}} is a hole, and this text is a name and not a value, so nothing would fill it"),
                "write \\{ and \\} for braces",
            );
        }
        let s = s.clone();
        self.i += 1;
        Ok(s)
    }

    // A word of a form, where the form may take it: not when it starts a write, an assignment, a call, or a field read.
    fn is_word(&self, word: &str) -> bool {
        self.is_id(word) && !["<-", "=", "(", "."].iter().any(|s| self.sym_at(1, s))
    }

    fn eat_word(&mut self, word: &str) -> Result<()> {
        if !self.is_id(word) {
            return fail(&self.peek().span, format!("expected {word}, found {}", Parser::desc(self.peek())));
        }
        self.i += 1;
        Ok(())
    }

    // How many tokens a dotted name takes from here: 1 for `place`, 3 for `orders.place`.
    fn dotted_ahead(&self) -> isize {
        self.dotted_from(0)
    }

    // The same of a name that starts `skip` tokens on.
    fn dotted_from(&self, skip: isize) -> isize {
        let mut n = 1;
        while self.sym_at(skip + n, ".") && self.is_id_tok(skip + n + 1) {
            n += 2;
        }
        n
    }

    // A name that may be reached through a module or a package, `orders.place`.
    fn qname(&mut self) -> Result<String> {
        let mut name = self.eat_id()?;
        while self.is_sym(".") {
            self.eat_sym(".")?;
            name.push('.');
            name.push_str(&self.eat_id()?);
        }
        Ok(name)
    }

    // Whether a line goes on from `queue` as a queue that is full does, `queue orders.stock full`.
    fn a_queue_is_full(&self) -> bool {
        let mut end = 2;
        while self.sym_at(end, ".") {
            end += 2;
        }
        self.is_id_tok(1) && self.is_id_at(end, "full")
    }

    // The effect whose calls `pending` or `refusal` asks about, and what they were given first, when it says so.
    fn call_named(&mut self) -> Result<(String, Vec<Expr>)> {
        let name = self.qname()?;
        let span = self.peek().span.clone();
        let args = if self.is_sym("(") && self.on_line() { self.args()? } else { return Ok((name, Vec::new())) };
        if args.is_empty() {
            return fail_help(
                &span,
                format!("{name}() says nothing that its calls were given"),
                format!("{name} is any call of it, and {name}(row.id) those that were given this first"),
            );
        }
        Ok((name, args))
    }

    // `Name {` opens a record only when a field follows, `Name { field:`, or what it is written from, `Name { ..order`,
    // or when it is empty. A field that says no value, `Name { field, ...`, is one too, and a mistake there.
    fn starts_record(&self, skip: isize) -> bool {
        if self.sym_at(2 + skip, "}") || self.sym_at(2 + skip, "..") {
            return true;
        }
        self.is_word_tok(2 + skip) && [":", ",", "}"].iter().any(|after| self.sym_at(3 + skip, after))
    }

    // ---- items ----

    fn item(&mut self) -> Result<Item> {
        if self.is_kw("export") {
            let span = self.eat_kw("export")?;
            if self.is_id("import") {
                let mut item = self.import_item(false)?;
                item.exported = true;
                return Ok(item);
            }
            let mut item = self.one()?;
            let kind = item_kind(&item.kind);
            if !MODULE_EXPORTABLE.contains(&kind) {
                let kinds: Vec<&str> = MODULE_EXPORTABLE.iter().copied().filter(|k| !k.starts_with("old-")).collect();
                return fail_help(
                    &span,
                    format!("{kind} cannot be exported"),
                    format!("a file exports a declaration with a name: {}", kinds.join(", ")),
                );
            }
            item.exported = true;
            return Ok(item);
        }
        self.one()
    }

    #[allow(clippy::too_many_lines)]
    fn one(&mut self) -> Result<Item> {
        let t = self.peek().clone();
        if let TokKind::Id(word) = &t.kind {
            match word.as_str() {
                "shared" => return self.shared(),
                "replica" => return self.replica(),
                "record" => return self.record(),
                "view" => return self.view(),
                "message" => return self.message(),
                "pure" => return self.pure(),
                "effect" => return self.effect(),
                "screen" => return self.screen(),
                "flow" => return self.flow(),
                "enum" => return self.enum_item(),
                "migrate" => return self.migrate(),
                "every" => return self.every(),
                "secret" => return self.secret_item(),
                "gate" => return self.gate_item(),
                "component" => return self.component(),
                "use" => return self.use_item(),
                "test" | "bench" => return self.test(),
                _ => {}
            }
        }
        let word = self.word_at(0).map(str::to_string);
        // `log keep 2.years`: words only where an item starts.
        if word.as_deref() == Some("log") && self.is_id_at(1, "keep") && self.on_line_at(1) {
            self.i += 2;
            let keep = self.duration()?;
            return Ok(item(t.span, ItemKind::LogKeep(keep)));
        }
        // `tenant Company members Member`: a word only where an item starts.
        if word.as_deref() == Some("tenant")
            && self.is_id_tok(1)
            && self.on_line_at(1)
            && self.word_at(1).is_some_and(starts_upper)
        {
            self.i += 1;
            let record = self.qname()?;
            if !self.is_id("members") {
                return fail_help(
                    &self.peek().span,
                    "a tenant names the record of who belongs to one",
                    format!("tenant {record} members Member"),
                );
            }
            self.i += 1;
            let members = self.qname()?;
            return Ok(item(t.span, ItemKind::Tenant { record, members }));
        }
        // `relation members of Project in memberships by project`: a word only where an item starts.
        if word.as_deref() == Some("relation") && self.is_id_tok(1) && self.on_line_at(1) && self.is_id_at(2, "of") {
            self.i += 1;
            let name = self.eat_id()?;
            self.i += 1;
            let record = self.qname()?;
            if !self.is_kw("in") {
                return fail_help(
                    &self.peek().span,
                    "a relation says the collection of its rows",
                    format!("relation {name} of {record} in memberships by {}", record.to_lowercase()),
                );
            }
            self.eat_kw("in")?;
            let collection = self.qname()?;
            if !self.is_id("by") {
                return fail_help(
                    &self.peek().span,
                    "a relation says the field of its rows that names the row it ties to",
                    format!("relation {name} of {record} in {collection} by {}", record.to_lowercase()),
                );
            }
            self.i += 1;
            let by = self.eat_id()?;
            let across = self.is_id("across") && self.is_id_at(1, "tenants");
            if across {
                self.i += 2;
            }
            return Ok(item(t.span, ItemKind::Relation { name, record, collection, by, across }));
        }
        // `retired orders, Order`: what the log holds under these names is given up, its history kept.
        if word.as_deref() == Some("retired") && self.on_line_at(1) {
            self.i += 1;
            let mut names = Vec::new();
            loop {
                let at = self.peek().span.clone();
                names.push(Named { name: self.qname()?, span: at });
                if !self.is_sym(",") {
                    break;
                }
                self.eat_sym(",")?;
            }
            return Ok(item(t.span, ItemKind::Retired(names)));
        }
        if word.as_deref() == Some("purpose") && self.on_line_at(1) {
            self.i += 1;
            let name = self.eat_id()?;
            let text = self.peek().clone();
            let TokKind::Str { parts, .. } = &text.kind else {
                return fail_help(
                    &text.span,
                    format!("purpose {name} says what it is in a text, as the record of processing says it"),
                    format!("purpose {name} \"Answering a person's questions\""),
                );
            };
            if parts.iter().any(|part| matches!(part, StrPart::Hole { .. })) {
                return fail_help(
                    &text.span,
                    format!("purpose {name} says what it is in a text, as the record of processing says it"),
                    format!("purpose {name} \"Answering a person's questions\""),
                );
            }
            self.i += 1;
            let text = parts.iter().map(|part| if let StrPart::Lit(s) = part { s.as_str() } else { "" }).collect();
            return Ok(item(t.span, ItemKind::Purpose(ast::Purpose { name, text })));
        }
        // `interface Shape { ... }` and `implement Shape for Circle { ... }`: words only where an item starts.
        if matches!(word.as_deref(), Some("interface" | "implement")) && self.is_id_tok(1) && self.on_line_at(1) {
            self.i += 1;
            return if word.as_deref() == Some("interface") { self.interface() } else { self.implement(t.span) };
        }
        // `import` and `invariant` are words only where an item starts.
        if word.as_deref() == Some("import") {
            return self.import_item(false);
        }
        if word.as_deref() == Some("invariant") && self.on_line_at(1) {
            self.i += 1;
            let expr = self.expr()?;
            let text = show_expr(&expr);
            return Ok(item(t.span, ItemKind::Invariant(ast::Invariant { expr, text })));
        }
        if matches!(Parser::desc(&t).as_str(), "let" | "var" | "const" | "val" | "final" | "static")
            && self.is_id_tok(1)
        {
            return self.value_item(&t);
        }
        fail(&t.span, format!("unexpected {}", Parser::desc(&t)))
    }

    fn component(&mut self) -> Result<Item> {
        self.eat_kw("component")?;
        // An item is placed at its name, so a mistake in it marks the word and not the keyword.
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        let params = self.params()?;
        self.eat_sym("{")?;
        let mut ui = Vec::new();
        while !self.is_sym("}") {
            ui.push(self.ui()?);
        }
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::OldComponent { name, params, ui }))
    }

    fn aliases(&mut self) -> Result<Vec<Alias>> {
        self.eat_sym("{")?;
        let one = |p: &mut Parser| {
            let name = p.eat_id()?;
            let mut alias = name.clone();
            if p.is_kw("as") {
                p.eat_kw("as")?;
                alias = p.eat_id()?;
            }
            Ok(Alias { name, as_: alias })
        };
        let names = if self.is_sym("}") { Vec::new() } else { self.listed("}", one)? };
        self.eat_sym("}")?;
        Ok(names)
    }

    fn use_item(&mut self) -> Result<Item> {
        let span = self.eat_kw("use")?;
        let package = self.qname()?;
        if self.is_kw("as") {
            self.eat_kw("as")?;
            let as_ = Some(self.eat_id()?);
            return Ok(item(span, ItemKind::Use { package, names: None, as_ }));
        }
        if !self.is_sym("{") {
            return Ok(item(span, ItemKind::Use { package, names: None, as_: None }));
        }
        let names = Some(self.aliases()?);
        Ok(item(span, ItemKind::Use { package, names, as_: None }))
    }

    // A view imports views too, whose file is named as its tag is: `import ui.BookingCard`.
    fn import_item(&mut self, view: bool) -> Result<Item> {
        let span = self.peek().span.clone();
        self.i += 1;
        let at = self.peek().span.clone();
        let module = self.qname()?;
        let segments: Vec<&str> = module.split('.').collect();
        let lower = |s: &str| {
            s.starts_with(|c: char| c.is_ascii_lowercase())
                && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        let (last, before) = segments.split_last().expect("a name");
        let view_like =
            before.iter().all(|s| lower(s)) && starts_upper(last) && last.bytes().all(|b| b.is_ascii_alphanumeric());
        let view_name = view && view_like;
        if !view && view_like {
            return fail_help(
                &at,
                format!(
                    "{module} is a view, and a module does not import one: the data does not depend on how it is shown"
                ),
                "import the module from the view",
            );
        }
        if !view_name && !segments.iter().all(|s| lower(s)) {
            return fail_help(
                &at,
                format!("{module} is not a module name"),
                "a module is named by its path from the program's folder, in lower case: import orders, import admin.reports",
            );
        }
        if self.is_kw("as") {
            self.eat_kw("as")?;
            let as_ = Some(self.eat_id()?);
            return Ok(item(span, ItemKind::Import { module, as_, names: None, from_use: false }));
        }
        if !self.is_sym("{") {
            return Ok(item(span, ItemKind::Import { module, as_: None, names: None, from_use: false }));
        }
        let names = self.aliases()?;
        if names.is_empty() {
            return fail_help(
                &span,
                "an import with braces names what it brings",
                format!("import {module}, or import {module} {{ name }}"),
            );
        }
        Ok(item(span, ItemKind::Import { module, as_: None, names: Some(names), from_use: false }))
    }

    // `was shop.orders, orders_v1`: the names the log knows for a declaration that moved or was renamed.
    fn was(&mut self) -> Result<Option<Vec<WasName>>> {
        if !self.is_id("was") {
            return Ok(None);
        }
        self.i += 1;
        let mut names = Vec::new();
        loop {
            if !names.is_empty() {
                self.eat_sym(",")?;
            }
            let span = self.peek().span.clone();
            names.push(WasName { name: self.qname()?, span, implied: false });
            if !self.is_sym(",") {
                break;
            }
        }
        Ok(Some(names))
    }

    // The kind in `query[Product]`, when what follows the bracket is a kind and then the call: otherwise the bracket is
    // an index.
    fn query_kind(&mut self) -> Result<Option<SType>> {
        let start = self.i;
        let tuple = self.sym_at(1, "(");
        if !tuple && !self.is_id_tok(1) {
            return Ok(None);
        }
        self.eat_sym("[")?;
        let kind = match self.type_in() {
            Ok(kind) => kind,
            // A row looked for by a tuple of values, and not by one of kinds.
            Err(_) if tuple => {
                self.i = start;
                return Ok(None);
            }
            Err(wrong) => return Err(wrong),
        };
        let own = own_name(&kind.name);
        let named = tuple || starts_upper(own) || Number::of(own).is_some();
        if !named || !self.is_sym("]") || !self.sym_at(1, "(") {
            self.i = start;
            return Ok(None);
        }
        self.eat_sym("]")?;
        Ok(Some(kind))
    }

    fn shared(&mut self) -> Result<Item> {
        self.eat_kw("shared")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        let mut ty = None;
        if self.is_sym(":") {
            self.eat_sym(":")?;
            ty = Some(self.ty()?);
        }
        self.eat_sym("=")?;
        let init = self.expr()?;
        let was = self.was()?;
        Ok(item(span, ItemKind::Shared(ast::Shared { name, ty, init, replica_of: None, was })))
    }

    fn replica(&mut self) -> Result<Item> {
        self.eat_kw("replica")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        if !self.is_word("of") {
            return self.not_here("of");
        }
        self.i += 1;
        let replica_of = Some(self.qname()?);
        self.eat_sym("=")?;
        let init = self.expr()?;
        // A replica's rows are in the log, so a replica that moved or was renamed says the names it had.
        let was = self.was()?;
        Ok(item(span, ItemKind::Shared(ast::Shared { name, ty: None, init, replica_of, was })))
    }

    // The name of a parameter or of a field of a record, and whose it is when it is a person's.
    fn personal_mark(&mut self, is_field: bool) -> Result<(String, Option<String>)> {
        let read = if is_field { Parser::eat_field } else { Parser::eat_id };
        if !self.is_kw("personal") || self.sym_at(1, ":") {
            return Ok((read(self)?, None));
        }
        self.eat_kw("personal")?;
        let name = read(self)?;
        if !self.is_word("of") {
            return self.not_here("of");
        }
        self.i += 1;
        let whose = if is_field { self.eat_field()? } else { self.eat_id()? };
        Ok((name, Some(whose)))
    }

    // `for support, billing`: the purposes a declaration uses a person's data for. A comma that a field of a record
    // follows, `for support, note: Text`, or that ends the record, is the record's.
    fn purposes(&mut self) -> Result<Vec<String>> {
        self.eat_kw("for")?;
        let mut out = vec![self.qname()?];
        while self.is_sym(",")
            && self.is_id_tok(1)
            && !self.sym_at(2, ":")
            && !(self.is_id_at(1, "personal") && matches!(self.peek_at(2).kind, TokKind::Id(_) | TokKind::Kw(_)))
        {
            self.eat_sym(",")?;
            out.push(self.qname()?);
        }
        Ok(out)
    }

    fn migrate(&mut self) -> Result<Item> {
        let span = self.eat_kw("migrate")?;
        let record = self.qname()?;
        let from = self.eat_num()?;
        self.eat_sym("->")?;
        let to = self.eat_num()?;
        let reads = if self.is_sym("(") { Some(self.params()?) } else { None };
        let at = self.eat_sym("{")?;
        // `{ urgent: false }` says what changed, and `{ }` that fields are gone.
        let rest = self.is_sym("}") || self.is_sym("..") || self.is_word_tok(0) && self.sym_at(1, ":");
        let body = if rest {
            let mut fields = Vec::new();
            while !self.is_sym("}") {
                if self.is_sym("..") {
                    return fail_help(
                        &self.peek().span,
                        "a step says only what changed, and the other fields are as they were",
                        format!("migrate {record} {from} -> {to} {{ urgent: false }}"),
                    );
                }
                fields.push(self.field_value()?);
                self.i += usize::from(self.is_sym(","));
            }
            holding(at, ExprKind::Record { name: record.clone(), fields, from: None })?
        } else {
            self.expr()?
        };
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::Migrate(ast::Migrate { record, from, to, reads, body, rest })))
    }

    // `const MAX = 3` where an item starts, as another language names a value of the whole program.
    fn value_item(&self, t: &Tok) -> Result<Item> {
        // `max` is a pure of the language.
        let name = self.word_at(1).map(str::to_lowercase).filter(|name| name != "max" && name != "min");
        let name = name.unwrap_or_else(|| "limit".into());
        let alone = self.sym_at(2, "=") && (self.peek_at(4).kind == TokKind::Eof || !self.on_line_at(4));
        let value = match &self.peek_at(3).kind {
            TokKind::Num(n) if alone => format!("Int {{ {n} }}"),
            TokKind::Str { s, .. } if alone => format!("Text {{ \"{s}\" }}"),
            TokKind::Kw(k) if alone && (k == "true" || k == "false") => format!("Bool {{ {k} }}"),
            _ => "... { ... }".to_string(),
        };
        fail_help(
            &t.span,
            format!("{} names a value of the lines it is in, and no item starts with it", Parser::desc(t)),
            format!(
                "pure {name}() -> {value} is one that the whole program reads, and shared {name} = ... one that effects change"
            ),
        )
    }

    fn enum_item(&mut self) -> Result<Item> {
        self.eat_kw("enum")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        let kinds = self.kind_params(&name)?;
        let was = self.was()?;
        self.eat_sym("{")?;
        let mut tags = Vec::new();
        while !self.is_sym("}") {
            let span = self.peek().span.clone();
            let name = self.eat_id()?;
            // `Rect(Float, Float)`, a tag that holds a value of each kind.
            let holds = if self.is_sym("(") && self.on_line() {
                if self.sym_at(1, ")") {
                    return fail_help(&span, format!("{name} holds nothing, and is written without parentheses"), name);
                }
                if self.is_id_tok(1) && self.sym_at(2, ":") {
                    return self.named_kinds(&name);
                }
                self.kinds()?
            } else {
                Vec::new()
            };
            tags.push(ast::Tag { name, holds, span });
            self.i += usize::from(self.is_sym(","));
        }
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::Enum(ast::Enum { name, kinds, tags, was })))
    }

    // `Lent(to: Id)`, as another language writes what a tag holds: a value of a tag is known by its place.
    fn named_kinds<T>(&mut self, tag: &str) -> Result<T> {
        let at = self.peek_at(1).span.clone();
        let mut kinds = Vec::new();
        self.eat_sym("(")?;
        while !self.is_sym(")") {
            self.eat_id()?;
            self.eat_sym(":")?;
            kinds.push(show_type(&self.ty()?));
            self.i += usize::from(self.is_sym(","));
        }
        fail_help(&at, "what a tag holds is its kinds, and has no names", format!("{tag}({})", kinds.join(", ")))
    }

    fn record(&mut self) -> Result<Item> {
        self.eat_kw("record")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        let kinds = self.kind_params(&name)?;
        let of = if self.is_id("of") {
            self.i += 1;
            Some(self.qname()?)
        } else {
            None
        };
        let was = self.was()?;
        self.eat_sym("{")?;
        let mut fields = Vec::new();
        while !self.is_sym("}") {
            if self.is_sym(",") {
                self.i += 1;
                continue;
            }
            let at = self.peek().span.clone();
            let (field_name, personal) = self.personal_mark(true)?;
            self.eat_sym(":")?;
            let ty = self.ty()?;
            let mut field =
                Field { name: field_name, ty, personal, purposes: None, keep: None, implicit: false, span: Some(at) };
            // `keep 2.years` and `for support`, on the line of what comes before each, in either order.
            while (self.is_id("keep") || self.is_kw("for")) && self.on_line() {
                if self.is_kw("for") {
                    if field.purposes.is_some() {
                        return fail(
                            &self.peek().span,
                            format!("{} says for once, with every purpose it is kept for", field.name),
                        );
                    }
                    field.purposes = Some(self.purposes()?);
                    continue;
                }
                let keep = self.peek().span.clone();
                self.i += 1;
                if field.keep.is_some() {
                    return fail(&keep, format!("{} says keep once", field.name));
                }
                field.keep = Some(self.duration()?);
            }
            fields.push(field);
        }
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::Record(ast::Record { name, kinds, of, fields, was })))
    }

    fn message(&mut self) -> Result<Item> {
        self.eat_kw("message")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        self.open_params()?;
        let of = self.ty()?;
        self.eat_sym(")")?;
        let purposes = if self.is_kw("for") { Some(self.purposes()?) } else { None };
        self.eat_sym("{")?;
        let mut allow = None;
        if self.is_kw("allow") {
            self.eat_kw("allow")?;
            allow = Some(self.expr()?);
        }
        let mut fields = Vec::new();
        while !self.is_sym("}") {
            if self.is_sym(",") {
                self.i += 1;
                continue;
            }
            fields.push(Named { span: self.peek().span.clone(), name: self.eat_field()? });
        }
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::Message(ast::Message { name, of, fields, allow, purposes })))
    }

    fn view(&mut self) -> Result<Item> {
        self.eat_kw("view")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        self.open_params()?;
        let of = self.ty()?;
        self.eat_sym(")")?;
        let purposes = if self.is_kw("for") { Some(self.purposes()?) } else { None };
        self.eat_sym("{")?;
        let mut allow = None;
        if self.is_kw("allow") {
            self.eat_kw("allow")?;
            allow = Some(self.expr()?);
        }
        let (mut fields, mut lookups, mut owned) = (Vec::new(), Vec::new(), Vec::new());
        while !self.is_sym("}") {
            if self.is_sym(",") {
                self.i += 1;
                continue;
            }
            let at = self.peek().span.clone();
            let field = self.eat_field()?;
            if self.is_id("to") && self.on_line() {
                self.i += 1;
                fields.push(Named { name: field.clone(), span: at.clone() });
                let to = self.eat_id()?;
                let relation = if self.is_sym(".") {
                    self.eat_sym(".")?;
                    Some(self.eat_id()?)
                } else {
                    None
                };
                owned.push(Owned { name: field, to, relation, span: at });
                continue;
            }
            if !self.is_sym("=") {
                fields.push(Named { name: field, span: at });
                continue;
            }
            self.eat_sym("=")?;
            let replica = self.qname()?;
            self.eat_sym("[")?;
            let key = self.eat_id()?;
            self.eat_sym("]")?;
            self.eat_sym(".")?;
            lookups.push(Lookup { name: field, replica, key, field: self.eat_field()?, span: at });
        }
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::View(ast::View { name, of, fields, lookups, owned, allow, purposes })))
    }

    // `interface Shape { pure area(self) -> Float }`, after its word: what each pure is given and gives, without a body.
    fn interface(&mut self) -> Result<Item> {
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        if self.is_sym("[") || self.is_sym("<") {
            return fail_help(
                &self.peek().span,
                "an interface takes no kinds",
                format!(
                    "Self stands in it for the kind that has it: interface {name} {{ pure same(self, other: Self) -> Bool }}"
                ),
            );
        }
        self.eat_sym("{")?;
        let mut pures = Vec::new();
        while !self.is_sym("}") {
            let PureHead { span, name: pure, params, .. } = self.pure_of(&format!("interface {name}"))?;
            self.eat_sym("->")?;
            let ret = self.ty()?;
            if self.is_sym("{") {
                return fail_help(
                    &self.peek().span,
                    format!("{name} says what {pure} is given and gives, and not how it is worked out"),
                    format!(
                        "each kind that has it says how: implement {name} for Kind {{ pure {pure}(self) -> {} {{ ... }} }}",
                        show_type(&ret)
                    ),
                );
            }
            pures.push(Signature { name: pure, params, ret, span });
        }
        self.eat_sym("}")?;
        if pures.is_empty() {
            return fail_help(
                &span,
                format!("interface {name} asks for nothing"),
                format!("interface {name} {{ pure area(self) -> Float }}"),
            );
        }
        Ok(item(span, ItemKind::Interface(ast::Interface { name, pures })))
    }

    // `implement Shape for Circle { ... }`, after its word, and `implement Shape for Group[T: Shape] { ... }`, of every
    // `Group`.
    fn implement(&mut self, span: Span) -> Result<Item> {
        let interface = self.interface_name()?;
        self.eat_kw("for")?;
        let at = self.peek().span.clone();
        if !self.is_id_tok(0) {
            return fail_help(
                &at,
                format!("an interface is implemented for a kind with a name, found {}", Parser::desc(self.peek())),
                format!("implement {} for Kind {{ ... }}", interface.name),
            );
        }
        let name = self.qname()?;
        let mut kinds = self.kind_params(&name)?;
        let args = kinds.iter().map(|kind| SType { span: kind.span.clone(), ..SType::named(&kind.name) }).collect();
        // The currency of an amount is a name of its own, and no kind that is taken.
        if name == "Money" {
            kinds.clear();
        }
        let mut pures = Vec::new();
        self.eat_sym("{")?;
        while !self.is_sym("}") {
            let head = self.pure_of("an implementation")?;
            pures.push(self.pure_body(head)?);
        }
        self.eat_sym("}")?;
        let of = SType { name, args, span: at };
        Ok(item(span, ItemKind::Implement(ast::Implement { interface, of, kinds, pures })))
    }

    // A pure of an interface or of an implementation, to its parameters: the first is the value itself, `self`.
    fn pure_of(&mut self, whose: &str) -> Result<PureHead> {
        if !self.is_kw("pure") {
            let found = Parser::desc(self.peek());
            return fail_help(
                &self.peek().span,
                format!("{whose} holds pures, found {found}"),
                "pure area(self) -> Float",
            );
        }
        self.eat_kw("pure")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        if self.is_sym("[") || self.is_sym("<") {
            return fail_help(
                &self.peek().span,
                "a pure of an interface takes no kinds of its own",
                "write it with the kinds it is given, or as a pure of the program that takes them",
            );
        }
        self.open_params()?;
        let at = self.peek().span.clone();
        if !self.is_id("self") || self.sym_at(1, ":") {
            return fail_help(
                &at,
                format!("{name} is a pure of a value, which it is given first, by the name self"),
                format!("pure {name}(self)"),
            );
        }
        self.i += 1;
        let own = SType { span: at.clone(), ..SType::named(SELF) };
        let own = Param { name: "self".into(), ty: own, span: at, personal: None, secret: false };
        let params = self.listed_after(vec![own], ")", Parser::param)?;
        self.eat_sym(")")?;
        Ok(PureHead { span, name, kinds: Vec::new(), params })
    }

    fn pure(&mut self) -> Result<Item> {
        self.eat_kw("pure")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        let kinds = self.kind_params(&name)?;
        let params = self.params()?;
        self.pure_body(PureHead { span, name, kinds, params })
    }

    // What a pure gives, what for, and how, after its parameters.
    fn pure_body(&mut self, PureHead { span, name, kinds, params }: PureHead) -> Result<Item> {
        self.eat_sym("->")?;
        let ret = self.ty()?;
        let purposes = if self.is_kw("for") { Some(self.purposes()?) } else { None };
        let outer_rows = std::mem::take(&mut self.declassify_rows);
        let body = self.value_block();
        let declassify_rows = std::mem::replace(&mut self.declassify_rows, outer_rows);
        let body = body?;
        Ok(item(span, ItemKind::Pure(ast::Pure { name, kinds, params, ret, body, purposes, declassify_rows })))
    }

    fn effect(&mut self) -> Result<Item> {
        self.eat_kw("effect")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        let params = self.params()?;
        let mut ret = None;
        if self.is_sym("->") {
            self.eat_sym("->")?;
            ret = Some(self.ty()?);
        }
        let EffectHeader { locks, reads, purposes, place, domain, commits, waits, steps } = self.effect_header()?;
        let was = self.was()?;
        let secrets = params.iter().filter(|param| param.secret).map(|param| param.name.clone()).collect();
        let outer = std::mem::replace(&mut self.secret_params, secrets);
        let outer_rows = std::mem::take(&mut self.declassify_rows);
        self.lines_of = "an effect";
        let body = self.stmts();
        self.secret_params = outer;
        let declassify_rows = std::mem::replace(&mut self.declassify_rows, outer_rows);
        let body = body?;
        Ok(item(
            span,
            ItemKind::Effect(ast::Effect {
                name,
                params,
                ret,
                locks,
                domain,
                reads,
                body,
                was,
                purposes,
                place,
                commits,
                waits,
                steps,
                declassify_rows,
            }),
        ))
    }

    // What an effect's header says after its parameters, in any order.
    fn effect_header(&mut self) -> Result<EffectHeader> {
        let mut h = EffectHeader::default();
        // What the effect holds, what it reads that may be old, what it uses a person's data for, where it runs among
        // the organisations, and how much it commits, how long it waits, and how much it computes, in any order.
        while self.is_id("locks")
            || self.is_id("reads")
            || self.is_kw("for")
            || self.is_id("outside")
            || self.is_id("across")
            || self.is_id("commits")
            || self.is_id("waits")
            || self.is_id("steps")
        {
            if self.is_id("steps") {
                if h.steps.is_some() {
                    return fail(&self.peek().span, "an effect says once how many steps a call of it takes");
                }
                self.i += 1;
                h.steps = Some(self.bound(Self::eat_num)?);
                continue;
            }
            if self.is_id("commits") {
                if h.commits.is_some() {
                    return fail(&self.peek().span, "an effect says once how much it commits");
                }
                self.i += 1;
                h.commits = Some(self.bound(Self::size)?);
                continue;
            }
            if self.is_id("waits") {
                if h.waits.is_some() {
                    return fail(&self.peek().span, "an effect says once how long a call of it waits");
                }
                self.i += 1;
                h.waits = Some(self.bound(|p| p.duration().map(crate::bounds::whole_ms))?);
                continue;
            }
            if self.is_id("outside") || self.is_id("across") {
                if h.place.is_some() {
                    return fail(&self.peek().span, "an effect says once where it runs among the organisations");
                }
                h.place = Some(self.tenant_place()?);
                continue;
            }
            if self.is_kw("for") {
                if h.purposes.is_some() {
                    return fail(
                        &self.peek().span,
                        "an effect says for once, with every purpose it uses a person's data for",
                    );
                }
                h.purposes = Some(self.purposes()?);
                continue;
            }
            if self.eat_id()? == "locks" {
                let at = self.peek().span.clone();
                let name = self.qname()?;
                // `locks orders[order]`: the domain of the row a parameter names.
                if self.is_sym("[") {
                    self.eat_sym("[")?;
                    let param = self.eat_id()?;
                    self.eat_sym("]")?;
                    if h.domain.is_some() {
                        return fail(&at, "an effect works in one domain, and says it once");
                    }
                    h.domain = Some(ast::DomainLock { collection: name, param, span: at });
                    continue;
                }
                h.locks.push(ast::Named { name, span: at });
                continue;
            }
            let at = self.peek().span.clone();
            let read = self.qname()?;
            let mut key = None;
            if self.is_sym("[") {
                self.eat_sym("[")?;
                key = Some(self.expr()?);
                self.eat_sym("]")?;
            }
            h.reads.push(Read { name: read, key, span: at });
        }
        Ok(h)
    }

    // `outside tenant` or `across tenants`.
    fn tenant_place(&mut self) -> Result<Place> {
        let at = self.peek().span.clone();
        let word = self.eat_id()?;
        // On its line: `tenant` on the next starts an item.
        let next = self.on_line() && (self.is_id("tenant") || self.is_id("tenants"));
        let next = if next { self.eat_id()? } else { String::new() };
        match (word.as_str(), next.as_str()) {
            ("outside", "tenant") => Ok(Place::Outside),
            ("across", "tenants") => Ok(Place::Across),
            _ => fail_help(
                &at,
                format!("{} is not where an effect runs", format!("{word} {next}").trim()),
                "outside tenant, or across tenants",
            ),
        }
    }

    fn local_or_presence(&mut self, span: Span, presence: bool) -> Result<Stmt> {
        let name = self.eat_id()?;
        let ty = self.said_kind()?;
        self.eat_sym("=")?;
        let expr = self.expr()?;
        if !presence {
            return Ok(stmt(span, StmtKind::Local { name, ty, expr }));
        }
        // `across` is a word only here, after the start value of a presence.
        let across = self.is_id("across");
        if across {
            self.i += 1;
        }
        Ok(stmt(span, StmtKind::Presence { name, ty, expr, across }))
    }

    fn screen(&mut self) -> Result<Item> {
        self.eat_kw("screen")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        let params = if self.is_sym("(") { self.params()? } else { Vec::new() };
        let mut sees = Vec::new();
        if self.is_kw("sees") {
            self.eat_kw("sees")?;
            sees.push(self.qname()?);
            while self.is_sym(",") {
                self.eat_sym(",")?;
                sees.push(self.qname()?);
            }
        }
        let was = self.was()?;
        self.eat_sym("{")?;
        let (mut locals, mut presence) = (Vec::new(), Vec::new());
        let mut allow = None;
        // What a screen keeps and who may open it come first, in any order, before what it shows.
        while self.is_kw("local") && self.is_id_tok(1) || self.is_kw("presence") || self.is_kw("allow") {
            if self.is_kw("allow") {
                if allow.is_some() {
                    return fail(&self.peek().span, format!("screen {name} says allow once"));
                }
                self.eat_kw("allow")?;
                allow = Some(self.expr()?);
            } else if self.is_kw("local") {
                let s = self.eat_kw("local")?;
                locals.push(self.local_or_presence(s, false)?);
            } else {
                let s = self.eat_kw("presence")?;
                presence.push(self.local_or_presence(s, true)?);
            }
        }
        let mut ui = Vec::new();
        while !self.is_sym("}") {
            if let TokKind::Kw(word) | TokKind::Id(word) = &self.peek().kind
                && (matches!(word.as_str(), "presence" | "allow") || word == "local" && self.is_id_tok(1))
            {
                return fail_help(
                    &self.peek().span,
                    format!("{word} goes at the top of screen {name}, before what it shows"),
                    format!("move the {word} line above the first thing the screen shows"),
                );
            }
            ui.push(self.ui()?);
        }
        self.eat_sym("}")?;
        Ok(item(
            span,
            ItemKind::OldScreen(Box::new(OldScreen { name, params, sees, allow, locals, presence, ui, was })),
        ))
    }

    fn flow(&mut self) -> Result<Item> {
        self.eat_kw("flow")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        self.open_params()?;
        let collection = self.qname()?;
        let params = self.listed_after(Vec::new(), ")", |p| {
            let span = p.peek().span.clone();
            let name = p.eat_id()?;
            p.eat_sym(":")?;
            Ok(Param { name, ty: p.ty()?, span, personal: None, secret: false })
        })?;
        self.eat_sym(")")?;
        // A flow says the view it sends, so a row never reaches a window as it is kept.
        if !self.is_kw("as") {
            return fail_help(
                &self.peek().span,
                format!("flow {name} names the view it sends"),
                format!("flow {name}({collection}) as View limit 10"),
            );
        }
        self.eat_kw("as")?;
        let view = self.qname()?;
        // How many rows a window holds: the program's, or the default.
        let limit = if self.is_id("limit") {
            self.i += 1;
            Some(self.bound(Self::eat_num)?)
        } else {
            None
        };
        let mut from_end = false;
        if self.is_id("from") {
            self.i += 1;
            if !self.is_id("end") {
                let shown = limit.as_ref().map_or(String::new(), |limit| format!(" limit {}", limit.value));
                return fail_help(
                    &self.peek().span,
                    format!(
                        "{}from end shows the last rows",
                        limit.as_ref().map_or(String::new(), |limit| format!("limit {} ", limit.value))
                    ),
                    format!("flow {name}({collection}) as {view}{shown} from end"),
                );
            }
            self.i += 1;
            from_end = true;
        }
        // `where` and `sort` may come in either order, each once.
        let (mut where_, mut sort, mut desc) = (None, None, false);
        loop {
            if self.is_id("where") {
                if where_.is_some() {
                    return fail(&self.peek().span, format!("flow {name} says where once"));
                }
                self.i += 1;
                where_ = Some(self.expr().map_err(|err| self.of_row(err))?);
            } else if self.is_id("sort") {
                if sort.is_some() {
                    return fail(&self.peek().span, format!("flow {name} says sort once"));
                }
                self.i += 1;
                let by = self.peek().span.clone();
                let field = self.eat_field()?;
                if field == "by"
                    && self.peek().span.line == by.line
                    && let TokKind::Id(field) = &self.peek().kind
                    && !["desc", "asc", "where"].contains(&field.as_str())
                {
                    return fail_help(&by, "a sort names the field alone", format!("sort {field}"));
                }
                sort = Some(Named { span: by, name: field });
                if self.is_id("desc") {
                    self.i += 1;
                    desc = true;
                } else if self.is_id("asc") {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        Ok(item(
            span,
            ItemKind::Flow(ast::Flow { name, collection, params, view, limit, from_end, where_, sort, desc }),
        ))
    }

    // A mistake in the `where` of a flow, which reads the fields of a row by their names alone: at a word of the
    // language, what it says of a field of that name.
    fn of_row(&self, mut err: CompileError) -> CompileError {
        if let TokKind::Kw(word) = &self.peek().kind
            && self.peek().span == err.span
        {
            err.help = Some(format!(
                "a where reads a field of its rows by its name alone, so one it reads has another name than {word}"
            ));
        }
        err
    }

    // A test, or a bench, which is written as one.
    fn test(&mut self) -> Result<Item> {
        let bench = self.is_id("bench");
        let span = self.eat_kw(if bench { "bench" } else { "test" })?;
        let name = self.eat_str()?;
        let (with, mut body) = if self.is_kw("for") || self.is_sym("(") {
            let (with, named) = self.tried_with(bench)?;
            (Some(with), named)
        } else {
            (None, Vec::new())
        };
        self.lines_of = if bench { "a bench" } else { "a test" };
        body.extend(self.stmts()?);
        Ok(item(span, ItemKind::Test(ast::Test { bench, name, with, body })))
    }

    // Whether the lines read now are those of a test, or of a bench.
    fn in_test(&self) -> bool {
        matches!(self.lines_of, "a test" | "a bench")
    }

    // What a test is tried with: `for all (seats in 1..20, price: Money[eur]) where price > 0 eur`, or `for each (seats
    // in [1, 20])`; and the lines that name what its values hold, `(roman, value) in [("IV", 4)]`.
    fn tried_with(&mut self, bench: bool) -> Result<(ast::TriedWith, Vec<Stmt>)> {
        const ALL: &str = "for all (seats: Int, price: Money[eur]) { ... }";
        const EACH: &str = "for each (seats in [1, 20]) { ... }";
        let here = self.peek().span.clone();
        let word = if self.is_kw("for") { self.word_at(1) } else { None };
        let each = match word {
            Some("each") => true,
            Some("all") if !bench => false,
            Some("all") => return fail_help(&here, "a bench is measured with each of the values it names", EACH),
            _ if bench => {
                return fail_help(&here, "a bench of more values than one says for each, and names them", EACH);
            }
            _ => {
                let said = "a test of more values than one says for all, or for each, and names them";
                return fail_help(&here, said, ALL);
            }
        };
        let written = if each { EACH } else { ALL };
        self.i += 2;
        if !self.is_sym("(") || self.sym_at(1, ")") {
            let found = Parser::desc(self.peek_at(isize::from(self.is_sym("("))));
            let said = format!("expected the values it is for in parentheses, found {found}");
            return fail_help(&self.peek().span, said, written);
        }
        // The names of what a value holds, made again from it wherever they are read.
        let mut named: Vec<Stmt> = Vec::new();
        let values = self.bracketed(|p| {
            p.eat_sym("(")?;
            let values = p.listed(")", |p| p.tried(each, &mut named))?;
            p.eat_sym(")")?;
            Ok(values)
        })?;
        let where_ = if self.is_id("where") {
            self.i += 1;
            Some(knowing(&named, self.condition()?)?)
        } else {
            None
        };
        Ok((ast::TriedWith { each, values, where_ }, named))
    }

    fn tried(&mut self, each: bool, named: &mut Vec<Stmt>) -> Result<ast::Tried> {
        let span = self.peek().span.clone();
        let Binder { name, shape, parts } = self.binder()?;
        let of = if self.is_kw("in") {
            self.eat_kw("in")?;
            let mut list = self.expr()?;
            if let ExprKind::Range { from, to } = &mut list.kind {
                for end in [from, to] {
                    **end = knowing(named, std::mem::replace(end, plain(span.clone(), ExprKind::None)))?;
                }
                ast::Among::List(list)
            } else {
                ast::Among::List(knowing(named, list)?)
            }
        } else if self.is_sym(":") && each {
            let said = format!("for each goes through a list, and {name} names a kind");
            return fail_help(&span, said, format!("{name} in [...], or for all ({name}: ...), which chooses some"));
        } else if self.is_sym(":") {
            self.eat_sym(":")?;
            ast::Among::Kind(self.ty()?)
        } else {
            let said = format!("expected what {name} is one of, found {}", Parser::desc(self.peek()));
            let list = format!("a list, {name} in [1, 20]");
            let written = if each { list } else { format!("its kind, {name}: Int, or a list, {name} in 1..20") };
            return fail_help(&self.peek().span, said, written);
        };
        named.extend(lets(&name, parts));
        Ok(ast::Tried { name, shape, span, of })
    }

    fn every(&mut self) -> Result<Item> {
        let span = self.eat_kw("every")?;
        let ms = self.duration()?;
        let mut daily = None;
        if self.is_id("at") {
            self.i += 1;
            let at = self.peek().span.clone();
            let time = self.eat_str()?;
            let b = time.as_bytes();
            let valid = b.len() == 5
                && b[2] == b':'
                && ((b[0] == b'0' || b[0] == b'1') && b[1].is_ascii_digit()
                    || b[0] == b'2' && (b'0'..=b'3').contains(&b[1]))
                && (b'0'..=b'5').contains(&b[3])
                && b[4].is_ascii_digit();
            if !valid {
                return fail_help(
                    &at,
                    format!("{} is not a time of day", quoted(&time)),
                    "write it as HH:MM, from 00:00 to 23:59",
                );
            }
            let mut zone = "UTC".to_string();
            if self.is_kw("in") {
                self.eat_kw("in")?;
                zone = self.eat_str()?;
            }
            let minute = time[..2].parse::<u32>().unwrap_or(0) * 60 + time[3..].parse::<u32>().unwrap_or(0);
            daily = Some(Daily { minute, zone, span: at });
        }
        self.eat_sym("{")?;
        let name = self.qname()?;
        let args = if self.is_sym("(") { self.args()? } else { Vec::new() };
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::Every(ast::Every { ms, name, args, daily })))
    }

    fn env_call(&mut self) -> Result<String> {
        self.i += 1;
        self.eat_sym("(")?;
        let variable = self.eat_str()?;
        self.eat_sym(")")?;
        Ok(variable)
    }

    fn secret_item(&mut self) -> Result<Item> {
        self.eat_kw("secret")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        self.eat_sym("=")?;
        let word = self.eat_id()?;
        let source = match word.as_str() {
            "env" => Source::Env,
            "connect" => Source::Connect,
            "postgres" => Source::Postgres,
            "mysql" => Source::Mysql,
            "sqlite" => Source::Sqlite,
            "model" => Source::Model,
            "http" => Source::Http,
            _ => return fail(&span, "expected env, connect, postgres, mysql, sqlite, model, or http"),
        };
        self.eat_sym("(")?;
        if matches!(source, Source::Model | Source::Http) {
            return self.outside_secret(name, source, span);
        }
        let secret = |name: String, env: String, file: Option<String>, was| Secret {
            name,
            env,
            source,
            file,
            address: None,
            model: None,
            keeps_nothing: false,
            forget_path: None,
            waits: None,
            once_by: None,
            was,
        };
        // A file of SQLite has no password, so its path may be written in the program, or read from the environment.
        if source == Source::Sqlite && !self.is_id("env") {
            let file = self.eat_str()?;
            self.eat_sym(")")?;
            if file.is_empty() || file.contains('\0') {
                return fail_help(
                    &span,
                    "an SQLite database is a path",
                    format!("secret {name} = sqlite(\"data/{name}.db\")"),
                );
            }
            let was = self.was()?;
            return Ok(item(span, ItemKind::Secret(Box::new(secret(name, String::new(), Some(file), was)))));
        }
        if source == Source::Sqlite {
            let variable = self.env_call()?;
            self.eat_sym(")")?;
            let was = self.was()?;
            return Ok(item(span, ItemKind::Secret(Box::new(secret(name, variable, None, was)))));
        }
        // The address of a database holds its password, so it comes from the environment and never from the program.
        if matches!(source, Source::Postgres | Source::Mysql) {
            if !self.is_id("env") {
                return fail_help(
                    &self.peek().span,
                    "a database's address is read from the environment",
                    format!("secret {name} = {word}(env(\"DATABASE_URL\"))"),
                );
            }
            let variable = self.env_call()?;
            self.eat_sym(")")?;
            let was = self.was()?;
            return Ok(item(span, ItemKind::Secret(Box::new(secret(name, variable, None, was)))));
        }
        let env = self.eat_str()?;
        self.eat_sym(")")?;
        // The one connection there is keeps its rows in memory, as a stand-in for tests.
        if source == Source::Connect && !env.starts_with("memory://") {
            return fail_help(
                &span,
                format!(
                    "{env} is not reached: the only connection is memory://, which keeps its rows in memory until the server stops"
                ),
                format!("secret {name} = connect(\"memory://{name}\")"),
            );
        }
        let was = self.was()?;
        Ok(item(span, ItemKind::Secret(Box::new(secret(name, env, None, was)))))
    }

    // `model("https://...", "model", env("KEY"))` and `http("https://...", env("TOKEN"))`, or `memory://name`, the
    // stand-ins of tests.
    fn outside_secret(&mut self, name: String, source: Source, span: Span) -> Result<Item> {
        let at = self.peek().span.clone();
        let model_kind = source == Source::Model;
        let upper = name.to_uppercase();
        let example = if model_kind {
            format!(
                "secret {name} = model(\"https://api.anthropic.com/v1/messages\", \"<model>\", env(\"{upper}_KEY\"))"
            )
        } else {
            format!("secret {name} = http(\"https://...\", env(\"{upper}_TOKEN\"))")
        };
        if self.is_id("env") {
            let what = if model_kind { "a model" } else { "a service" };
            let reason =
                format!("the address of {what} is written in the program, and its key is read from the environment");
            return fail_help(&at, reason, example);
        }
        let address = self.eat_str()?;
        let memory = address == format!("memory://{name}");
        if !memory {
            let url = super::url::parse(&address);
            let local =
                url.as_ref().is_some_and(|url| matches!(url.hostname.as_str(), "localhost" | "127.0.0.1" | "[::1]"));
            let reached = url.as_ref().is_some_and(|url| url.scheme == "https" || (url.scheme == "http" && local));
            let Some(url) = url.filter(|_| reached) else {
                let what = if model_kind { "a model" } else { "a service" };
                return fail_help(
                    &at,
                    format!(
                        "{} is not an address of {what}: it is https, or http on this machine, or memory://{name} in tests",
                        quoted(&address)
                    ),
                    example,
                );
            };
            if url.credentials {
                return fail_help(&at, "an address holds no password: the key is read from the environment", example);
            }
            if url.query_or_fragment {
                return fail_help(&at, "the address of a service is where its paths start, without ? or #", example);
            }
        }
        let mut model = None;
        if model_kind && !memory {
            self.eat_sym(",")?;
            let named = self.eat_str()?;
            if named.is_empty() {
                return fail_help(&at, "a model is named, as its address knows it", example);
            }
            model = Some(named);
        }
        let mut env = String::new();
        if !memory || self.is_sym(",") && !self.sym_at(1, ")") {
            self.eat_sym(",")?;
            if !self.is_id("env") {
                return fail_help(&self.peek().span, "a key is read from the environment", example);
            }
            env = self.env_call()?;
        }
        self.last_comma()?;
        self.eat_sym(")")?;
        let said = self.outside_clauses(&name, model_kind)?;
        let was = self.was()?;
        let secret = Secret {
            name,
            env,
            source,
            file: None,
            address: Some(address),
            model,
            keeps_nothing: said.keeps_nothing,
            forget_path: said.forget_path,
            waits: said.waits,
            once_by: said.once_by,
            was,
        };
        Ok(item(span, ItemKind::Secret(Box::new(secret))))
    }

    // `import widget Chart from "widgets/chart.js" { points: List[Point]  on pick(day: Int) }`.
    fn widget(&mut self) -> Result<Item> {
        let span = self.peek().span.clone();
        self.i += 2;
        let name = self.eat_id()?;
        let lower = name.to_lowercase();
        if !starts_upper(&name) {
            let mut capital = name.chars();
            let first = capital.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            return fail(
                &span,
                format!(
                    "a widget is used as a tag, and its name starts with a capital letter: {first}{}",
                    capital.as_str()
                ),
            );
        }
        if !self.is_id("from") {
            return fail_help(
                &self.peek().span,
                "a widget names its file",
                format!("import widget {name} from \"widgets/{lower}.js\""),
            );
        }
        self.i += 1;
        let at = self.peek().span.clone();
        let path = self.eat_str()?;
        if path.rsplit_once('.').is_none_or(|(_, ending)| ending != "js") {
            return fail_help(
                &at,
                "a widget is a file of JavaScript, .js",
                format!("import widget {name} from \"widgets/{lower}.js\""),
            );
        }
        let (mut props, mut events) = (Vec::new(), Vec::new());
        if self.is_sym("{") {
            self.eat_sym("{")?;
            while !self.is_sym("}") {
                if self.is_kw("on") || self.is_id("on") {
                    let on = self.peek().span.clone();
                    self.i += 1;
                    let event = self.eat_id()?;
                    let params = if self.is_sym("(") { self.params()? } else { Vec::new() };
                    events.push(WidgetEvent { name: event, params, span: on });
                } else {
                    let prop = self.peek().span.clone();
                    let field = self.eat_id()?;
                    self.eat_sym(":")?;
                    props.push(Param { name: field, ty: self.ty()?, span: prop, personal: None, secret: false });
                }
                if self.is_sym(",") {
                    self.eat_sym(",")?;
                }
            }
            self.eat_sym("}")?;
        }
        Ok(item(span, ItemKind::Widget(ast::Widget { name, path, props, events, address: None })))
    }

    fn gate_item(&mut self) -> Result<Item> {
        self.eat_kw("gate")?;
        let span = self.peek().span.clone();
        let name = self.eat_id()?;
        self.eat_kw("secret")?;
        let secret = self.eat_id()?;
        self.eat_word("key")?;
        let key = self.eat_id()?;
        self.eat_sym(":")?;
        self.ty()?;
        let keep = if self.is_id("keep") {
            self.i += 1;
            Some(self.duration()?)
        } else {
            None
        };
        let was = self.was()?;
        self.eat_sym("{")?;
        let mut calls = Vec::new();
        while !self.is_sym("}") {
            let call = self.eat_id()?;
            calls.push(GateCall { name: call, params: self.params()? });
        }
        self.eat_sym("}")?;
        Ok(item(span, ItemKind::Gate(ast::Gate { name, secret, key, keep, calls, was })))
    }

    // ---- the setup of a view ----

    fn setup(&mut self, view: &ViewHead) -> Vec<Item> {
        let mut lines = SetupLines::default();
        self.each(|p| {
            let (first, had) = (p.peek().span.line, lines.items.len());
            p.setup_line(view, &mut lines)?;
            for item in &mut lines.items[had..] {
                item.lines = Lines { first, last: p.line_before(0) };
            }
            Ok(())
        });
        let SetupLines { mut items, params, allow, locals, presence, own, was, outside } = lines;
        let params = params.unwrap_or_default();
        let kind = if view.screen {
            ItemKind::Screen(Box::new(Screen {
                name: view.name.clone(),
                params,
                sees: Vec::new(),
                allow,
                locals,
                presence,
                own,
                ui: Vec::new(),
                home: false,
                was,
                outside,
            }))
        } else {
            ItemKind::Component(ast::Component { name: view.name.clone(), params, own, ui: Vec::new() })
        };
        items.push(item(view.span.clone(), kind));
        items
    }

    #[allow(clippy::too_many_lines)]
    fn setup_line(&mut self, view: &ViewHead, lines: &mut SetupLines) -> Result<()> {
        let where_ = if view.screen { "a screen's setup" } else { "a component's setup" };
        let name = &view.name;
        let t = self.peek().clone();
        let id = self.word_at(0).map(str::to_string);
        let kw = if let TokKind::Kw(k) | TokKind::Id(k) = &t.kind { Some(k.as_str()) } else { None };
        if id.as_deref() == Some("import") && self.is_id_at(1, "widget") {
            lines.items.push(self.widget()?);
        } else if id.as_deref() == Some("import") {
            lines.items.push(self.import_item(true)?);
        } else if kw == Some("use") {
            lines.items.push(self.use_item()?);
        } else if kw == Some("pure") {
            lines.items.push(self.pure()?);
        } else if matches!(id.as_deref(), Some("props" | "params")) && self.sym_at(1, "(") {
            let said = id.unwrap_or_default();
            let word = if view.screen { "params" } else { "props" };
            if said != word {
                return fail_help(
                    &t.span,
                    format!("{where_} says {word}(...), and not {said}"),
                    format!("{word}(...)"),
                );
            }
            if lines.params.is_some() {
                return fail(&t.span, format!("{where_} says {word} once"));
            }
            self.i += 1;
            lines.params = Some(self.params()?);
        } else if matches!(id.as_deref(), Some("own" | "derived")) {
            // `derived total = lines.sum(|l| l.price)`, kept with the own values.
            self.i += 1;
            let name = self.eat_id()?;
            let ty = self.said_kind()?;
            self.eat_sym("=")?;
            let expr = self.expr()?;
            let kind = if id.as_deref() == Some("own") {
                StmtKind::Own { name, ty, expr }
            } else {
                StmtKind::Derived { name, ty, expr }
            };
            lines.own.push(stmt(t.span, kind));
        } else if view.screen && kw == Some("sees") {
            return fail_help(
                &t.span,
                format!(
                    "screen {name} does not write sees: what it reads is worked out from its template, and a view's allow says who may read it"
                ),
                "remove the line",
            );
        } else if view.screen && id.as_deref() == Some("outside") && self.is_id_at(1, "tenant") && self.on_line_at(1) {
            // `outside tenant`: a screen of no organisation.
            if lines.outside {
                return fail(&t.span, format!("screen {name} says outside tenant once"));
            }
            self.i += 2;
            lines.outside = true;
        } else if view.screen && kw == Some("allow") {
            if lines.allow.is_some() {
                return fail(&t.span, format!("screen {name} says allow once"));
            }
            self.eat_kw("allow")?;
            lines.allow = Some(self.expr()?);
        } else if view.screen && id.as_deref() == Some("was") {
            // `was Home`: the names a screen had before its file was renamed.
            if lines.was.is_some() {
                return fail(&t.span, format!("screen {name} says was once, with every name it had"));
            }
            lines.was = self.was()?;
        } else if view.screen && kw == Some("local") {
            self.eat_kw("local")?;
            lines.locals.push(self.local_or_presence(t.span, false)?);
        } else if id.as_deref() == Some("asset") && self.is_id_tok(1) {
            self.i += 1;
            let asset = self.eat_id()?;
            self.eat_sym("=")?;
            let path = self.eat_str()?;
            lines.items.push(item(t.span, ItemKind::Asset { name: asset, path, address: None }));
        } else if matches!(id.as_deref(), Some("style" | "font")) && matches!(self.peek_at(1).kind, TokKind::Str { .. })
        {
            self.i += 1;
            let role = if id.as_deref() == Some("style") { SheetRole::Style } else { SheetRole::Font };
            let path = self.eat_str()?;
            lines.items.push(item(t.span, ItemKind::Sheet { role, path, address: None }));
        } else if id.as_deref() == Some("texts") && matches!(self.peek_at(1).kind, TokKind::Str { .. }) {
            self.i += 1;
            let mut paths = vec![self.eat_str()?];
            while self.is_sym(",") {
                self.eat_sym(",")?;
                paths.push(self.eat_str()?);
            }
            if lines.items.iter().any(|item| matches!(item.kind, ItemKind::Texts { .. })) {
                return fail(&t.span, format!("{where_} says texts once, with every language"));
            }
            lines.items.push(item(t.span, ItemKind::Texts { paths, read: None }));
        } else if view.screen && kw == Some("presence") {
            self.eat_kw("presence")?;
            lines.presence.push(self.local_or_presence(t.span, true)?);
        } else {
            let word = match &t.kind {
                TokKind::Kw(s) | TokKind::Id(s) => s.clone(),
                _ => Parser::desc(&t),
            };
            let model = [
                "effect",
                "shared",
                "record",
                "view",
                "flow",
                "enum",
                "message",
                "secret",
                "gate",
                "replica",
                "every",
                "test",
                "bench",
                "migrate",
                "screen",
                "component",
            ]
            .contains(&word.as_str());
            if model {
                let article = if word.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
                return fail_help(
                    &t.span,
                    format!("{where_} does not hold {article} {word}: it belongs to a .sky module"),
                    "declare it in a .sky module, and import that module here",
                );
            }
            let holds = if view.screen {
                "params(...), allow, outside tenant, local, presence, derived, was"
            } else {
                "props(...), derived"
            };
            let mut err = CompileError::new(
                t.span,
                format!(
                    "{where_} holds imports, {holds}, own values, pures, assets, styles, fonts, and texts, and not {word}"
                ),
            );
            err.help = self.setup_help(&word, view.screen);
            return Err(err);
        }
        Ok(())
    }

    // What a setup that does not read probably meant, by the word and what follows it.
    fn setup_help(&self, word: &str, screen: bool) -> Option<String> {
        let list = if screen { "params" } else { "props" };
        if matches!(word, "local" | "let" | "var") {
            return Some(if screen {
                "local name = ...".to_string()
            } else {
                "a component keeps a value of its own, on each instance, with own name = ...".to_string()
            });
        }
        if self.sym_at(1, ":") {
            return Some(format!(
                "a {} is written inside {list}(...), with the others: {list}({word}: Text, ...), which may run over several lines",
                if screen { "parameter" } else { "prop" }
            ));
        }
        if self.sym_at(1, "=") {
            return Some(if screen { format!("local {word} = ...") } else { format!("own {word} = ...") });
        }
        if word == "," {
            return Some(format!(
                "a setup says one thing on each line, each {} and import on a line of its own, and what {list}(...) takes is inside its parentheses",
                if screen { "local" } else { "own value" }
            ));
        }
        None
    }

    fn for_head(&mut self) -> Result<ForHead> {
        let Binder { name, shape, parts } = self.binder()?;
        self.eat_kw("in")?;
        let mut head = self.for_source(name)?;
        head.shape = shape;
        head.key.iter_mut().try_for_each(|key| unpack(key, &head.item, &parts))?;
        Ok(head)
    }

    // What a `for` walks, after `in`, and its key: shared by a screen's `for` and a view's `s-for`. A name, `all`, a name
    // of a module, `orders.all`, and either with arguments may be a flow, which the linker tells from a value; anything
    // else is a value read in place.
    fn for_source(&mut self, item: String) -> Result<ForHead> {
        let walked = self.expr()?;
        let mut key = None;
        if self.is_id("key") {
            self.i += 1;
            key = Some(self.expr()?);
        }
        let (flow, args) = match &walked.kind {
            ExprKind::Call { name, args, as_: None, .. } => (Some(name.clone()), args.clone()),
            ExprKind::Method { recv, name, args, kind: None, as_: None, .. } => {
                (dotted(recv).map(|recv| format!("{recv}.{name}")), args.clone())
            }
            _ => (dotted(&walked), Vec::new()),
        };
        Ok(match flow.filter(|flow| flow.split('.').next() != Some("presence")) {
            Some(flow) => ForHead { item, shape: None, flow, args, source: Some(walked), key },
            None => ForHead { item, shape: None, flow: String::new(), args: Vec::new(), source: Some(walked), key },
        })
    }

    // ---- statements ----

    // The brace before the lines of an `if`, an `else`, a loop, or a body.
    fn open_lines(&mut self) -> Result<()> {
        let here = self.peek();
        if self.is_sym("{") || matches!(here.kind, TokKind::Eof) {
            return self.eat_sym("{").map(|_| ());
        }
        let said = format!("expected {{, found {}", Parser::desc(here));
        fail_help(&here.span, said, "lines stand between braces, and one line does too: { ... }")
    }

    fn stmts(&mut self) -> Result<Vec<Stmt>> {
        self.enter(|p| {
            p.bracketed(|p| {
                p.open_lines()?;
                let body = p.stmts_to_end()?;
                p.eat_sym("}")?;
                Ok(body)
            })
        })
    }

    // The statements of a block up to its end.
    fn stmts_to_end(&mut self) -> Result<Vec<Stmt>> {
        let mut body = Vec::new();
        while !self.is_sym("}") {
            if let Some(guard) = self.stmt_into(&mut body)? {
                let then = self.enter(Parser::stmts_to_end)?;
                guard.over(then, &mut body)?;
            }
        }
        Ok(body)
    }

    // What a call ends a line with, `let id = place(order)?`, is asked of what the call gave: the call is a line of its
    // own, as one of an effect is.
    fn call_apart(expr: &mut Expr, body: &mut Vec<Stmt>) {
        if let ExprKind::Try(of) = &mut expr.kind
            && matches!(of.kind, ExprKind::Call { .. } | ExprKind::Method { .. })
        {
            let name = held_name(&show_expr(of), 0);
            let held = Box::new(plain(of.span.clone(), ExprKind::Name(name.clone())));
            let call = *std::mem::replace(of, held);
            body.push(stmt(expr.span.clone(), StmtKind::Let { name, shape: None, ty: None, expr: call }));
        }
    }

    // A statement, or the statements `let (count, name) = pair` is: the whole, and each name of the shape, of its place.
    // A `let` with an `else` is given back, for the statements after it.
    fn stmt_into(&mut self, body: &mut Vec<Stmt>) -> Result<Option<Guard>> {
        if self.is_kw("match") {
            return self.match_into(body).map(|()| None);
        }
        if !(self.is_kw("let") && self.shape_at(1)) {
            let mut one = self.stmt()?;
            if let StmtKind::Let { expr, .. } | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) = &mut one.kind {
                Parser::call_apart(expr, body);
            }
            if let StmtKind::Let { expr, .. }
            | StmtKind::Result(expr)
            | StmtKind::Return(Some(expr))
            | StmtKind::Write { expr, .. } = &mut one.kind
            {
                Parser::from_apart(expr, body);
            }
            body.push(one);
            return Ok(None);
        }
        let span = self.eat_kw("let")?;
        let shape = self.shape_named()?;
        self.eat_sym("=")?;
        let mut expr = self.expr()?;
        Parser::call_apart(&mut expr, body);
        self.let_shape(span, shape, expr, false, body)
    }

    // The rest of a `let` of a shape: its lines, or what it is with an `else`, for the lines after it.
    fn let_shape(
        &mut self,
        span: Span,
        shape: ast::Shape,
        expr: Expr,
        is_value: bool,
        body: &mut Vec<Stmt>,
    ) -> Result<Option<Guard>> {
        if self.is_kw("else") {
            return self.guard(span, shape, expr, is_value).map(Some);
        }
        if !is_value
            && self.in_test()
            && let Some(part) = shape.asks()
        {
            return fail_help(&part.span, may_not_be(part), let_in_test(&shape, &expr));
        }
        let Binder { name, shape, parts } = Binder::of(shape, Some(&expr))?;
        let names = lets(&name, parts);
        body.push(stmt(span, StmtKind::Let { name, shape, ty: None, expr }));
        body.extend(names);
        Ok(None)
    }

    // The `else` of a `let`, whose lines leave those the `let` is one of: a pure, or a loop in it, when they give a
    // value, and an effect when they do not.
    fn guard(&mut self, span: Span, shape: ast::Shape, of: Expr, is_value: bool) -> Result<Guard> {
        let otherwise = self.eat_kw("else")?;
        if shape.asks().is_none() {
            let said = format!("{} is what is always there, and this else is never reached", show_shape(&shape));
            let help = format!("let {} = {}", show_shape(&shape), show_expr(&of));
            return fail_help(&otherwise, said, help);
        }
        if !is_value && self.in_test() {
            return fail_help(
                &otherwise,
                "a test goes through all of its lines, and an else of a let leaves them",
                let_in_test(&shape, &of),
            );
        }
        let (els, help) = if is_value {
            (self.lines_between(false)?, "end its lines with a return, or in a loop with a continue or a break")
        } else {
            (self.stmts()?, "end its lines with reject \"why\", or with a return")
        };
        if !all_leave(&els) {
            return fail_help(
                &otherwise,
                "the lines after this let read what it names, and its else goes on to them",
                help,
            );
        }
        Ok(Guard { span, of, shape, otherwise, els })
    }

    // The rest of a `let` of one name.
    fn let_name(&mut self, span: Span) -> Result<Stmt> {
        let name = self.eat_id()?;
        let ty = self.said_kind()?;
        self.eat_sym("=")?;
        let expr = self.expr()?;
        if self.is_kw("else") {
            return fail_help(
                &self.peek().span,
                format!("{name} is given what is there, whatever it is, and an else is of a shape that may not be"),
                format!("let some({name}) = {} else {{ ... }}", show_expr(&expr)),
            );
        }
        Ok(stmt(span, StmtKind::Let { name, shape: None, ty, expr }))
    }

    // The kind that a line which makes a name may say after it, `let total: Int = 3`.
    fn said_kind(&mut self) -> Result<Option<ast::SType>> {
        if !self.is_sym(":") {
            return Ok(None);
        }
        self.eat_sym(":")?;
        self.ty().map(Some)
    }

    // Whether a shape is written `skip` tokens on, and not a name alone: `(k, v)`, `Order { id, total }`, and `some(x)`,
    // which a name is not given to.
    fn shape_at(&self, skip: isize) -> bool {
        let after = skip + self.dotted_from(skip);
        self.sym_at(skip, "(")
            || self.kw_at(skip, "some")
            || self.kw_at(skip, "none")
            || self.is_id_tok(skip) && (self.sym_at(after, "{") || self.sym_at(after, "("))
    }

    // The name of an item, or a shape for the names of what it holds, which holds of every value of its kind.
    fn binder(&mut self) -> Result<Binder> {
        if !self.shape_at(0) {
            return Ok(Binder { name: self.eat_id()?, shape: None, parts: Vec::new() });
        }
        Binder::of(self.shape_named()?, None)
    }

    // A shape written for the names of what a value holds.
    fn shape_named(&mut self) -> Result<ast::Shape> {
        let parens = self.is_sym("(");
        let shape = self.shape_one()?;
        if parens && matches!(shape.kind, ast::ShapeKind::Any | ast::ShapeKind::Name(_)) {
            return fail_help(&shape.span, "one name is bound without parentheses", show_shape(&shape));
        }
        named_once(&shape, &mut HashSet::new())?;
        Ok(shape)
    }

    // ---- lines that give a value ----

    // The body of a pure or of a function: lines between braces, the last of which is what it gives.
    fn value_block(&mut self) -> Result<Expr> {
        let span = self.peek().span.clone();
        let lines = self.lines_between(true)?;
        valued(&span, lines)
    }

    // Lines between braces; those that give a value are one at least.
    fn lines_between(&mut self, is_value: bool) -> Result<Vec<Stmt>> {
        self.enter(|p| {
            p.bracketed(|p| {
                p.open_lines()?;
                let lines = if is_value || !p.is_sym("}") { p.lines_to_end()? } else { Vec::new() };
                p.eat_sym("}")?;
                Ok(lines)
            })
        })
    }

    // The lines of a block, one or more, up to its end.
    fn lines_to_end(&mut self) -> Result<Vec<Stmt>> {
        let mut lines = Vec::new();
        loop {
            let guard = self.value_line(&mut lines)?;
            let ended = self.is_sym("}");
            if let Some(guard) = guard {
                let then = if ended { Vec::new() } else { self.enter(Parser::lines_to_end)? };
                guard.over(then, &mut lines)?;
                return Ok(lines);
            }
            if ended {
                return Ok(lines);
            }
            // Nothing goes on from a value: what follows it on its line is a mistake of its own.
            if self.on_line()
                && let Some(Stmt { kind: StmtKind::Result(value), .. }) = lines.last()
            {
                return self.after_value(value);
            }
        }
    }

    // What is wrong where something follows a value that does not go on from it.
    fn after_value<T>(&self, value: &Expr) -> Result<T> {
        let at = &self.peek().span;
        if self.is_sym("<-") {
            return fail_help(
                at,
                "only an effect writes, and these lines give a value",
                "an effect writes what a pure gives: orders[id].total <- total(lines)",
            );
        }
        if self.is_sym("=") {
            return fail_help(at, "a line changes a var, whole", written_whole(value));
        }
        self.not_here("}")
    }

    // A line of a block that gives a value. A `let` with an `else` is given back, for the lines after it.
    fn value_line(&mut self, lines: &mut Vec<Stmt>) -> Result<Option<Guard>> {
        let t = self.peek().clone();
        let Some(word) = self.line_word().map(str::to_string) else {
            // `total = total + 1` changes a var.
            if self.is_id_tok(0) && self.sym_at(1, "=") {
                let name = self.eat_id()?;
                self.eat_sym("=")?;
                lines.push(stmt(t.span, StmtKind::Assign { name, expr: self.expr()? }));
                return Ok(None);
            }
            lines.push(stmt(t.span, StmtKind::Result(self.expr()?)));
            return Ok(None);
        };
        match word.as_str() {
            "let" => {
                self.eat_kw("let")?;
                if self.shape_at(0) {
                    let shape = self.shape_named()?;
                    self.eat_sym("=")?;
                    let expr = self.expr()?;
                    return self.let_shape(t.span, shape, expr, true, lines);
                }
                lines.push(self.let_name(t.span)?);
            }
            "var" => {
                self.eat_kw("var")?;
                if self.is_sym("(") {
                    let help = "let (a, b) = pair names what a tuple holds, and var left = a starts one with it";
                    return fail_help(&self.peek().span, "a var is one name", help);
                }
                let name = self.eat_id()?;
                let ty = self.said_kind()?;
                self.eat_sym("=")?;
                lines.push(stmt(t.span, StmtKind::Var { name, ty, expr: self.expr()? }));
            }
            "if" => self.if_line(lines)?,
            "match" => self.match_line(lines)?,
            "for" => {
                self.eat_kw("for")?;
                let Binder { name: item, shape, parts } = self.binder()?;
                self.eat_kw("in")?;
                let list = self.condition()?;
                if self.is_id("limit") {
                    let said = "a for says how many it walks at most in an effect, and here its steps are counted";
                    let help = format!("for {item} in {} {{ ... }}", show_expr(&list));
                    self.slips.push(CompileError::new(self.peek().span.clone(), said).help(help));
                    self.i += 1;
                    self.eat_num()?;
                }
                let mut body = lets(&item, parts);
                body.extend(self.lines_between(false)?);
                lines.push(stmt(t.span, StmtKind::Each { item, shape, list, body }));
            }
            "while" => {
                self.eat_kw("while")?;
                let cond = self.condition()?;
                lines.push(stmt(t.span, StmtKind::While { cond, body: self.lines_between(false)? }));
            }
            "return" => lines.push(self.return_line()?),
            "break" | "continue" => {
                self.i += 1;
                lines.push(stmt(t.span, if word == "break" { StmtKind::Break } else { StmtKind::Continue }));
            }
            _ if EFFECT_LINES.contains(&word.as_str()) => {
                return fail_help(
                    &t.span,
                    format!("{word} is a line of an effect, and these lines give a value"),
                    match word.as_str() {
                        "reject" => {
                            "a pure says why it has no value with a Result, err(\"sold out\"), and an effect rejects on a line of its own, before it asks for the value"
                        }
                        "allow" => "a pure gives true or false, and the effect that calls it says allow",
                        _ => "a pure works a value out, and an effect does what follows from it",
                    },
                );
            }
            _ => lines.push(stmt(t.span, StmtKind::Result(self.expr()?))),
        }
        Ok(None)
    }

    // `return value`, or, for an effect that gives nothing back, `return` alone.
    fn return_line(&mut self) -> Result<Stmt> {
        let span = self.eat_kw("return")?;
        let gives = self.on_line() && !self.is_sym("}") && !self.is_sym(",");
        Ok(stmt(span, StmtKind::Return(if gives { Some(self.expr()?) } else { None })))
    }

    // An `if` on a line of its own: a value when its branches are values or an operator follows it, and it goes on as one
    // does.
    fn if_line(&mut self, lines: &mut Vec<Stmt>) -> Result<()> {
        let (Stmt { span, kind }, has_else) = self.if_lines(false)?;
        let kind = match kind {
            StmtKind::Result(value) => StmtKind::Result(self.expr_on(value)?),
            StmtKind::If { cond, then, els } if has_else && self.goes_on() => {
                let value = if_value(span.clone(), cond, then, els)?;
                StmtKind::Result(self.expr_on(value)?)
            }
            kind => kind,
        };
        lines.push(stmt(span, kind));
        Ok(())
    }

    // A `match` on a line of its own, as an `if` is.
    fn match_line(&mut self, lines: &mut Vec<Stmt>) -> Result<()> {
        let (span, of, read) = self.match_lines()?;
        if read.1.iter().all(|case| is_one_value(&case.then)) || self.goes_on() {
            let value = match_value(span.clone(), of, read)?;
            lines.push(stmt(span, StmtKind::Result(self.expr_on(value)?)));
            return Ok(());
        }
        match_apart(span, of, read, lines);
        Ok(())
    }

    fn call_ref(&mut self) -> Result<CallRef> {
        let name = self.qname()?;
        Ok(CallRef { name, args: self.args()? })
    }

    #[allow(clippy::too_many_lines)]
    fn stmt(&mut self) -> Result<Stmt> {
        let t = self.peek().clone();
        let kw = self.line_word().map(str::to_string);
        let id = self.word_at(0).map(str::to_string);
        match kw.as_deref() {
            Some("allow") => {
                let span = self.eat_kw("allow")?;
                return Ok(stmt(span, StmtKind::Allow(self.expr()?)));
            }
            Some("reject") => {
                let span = self.eat_kw("reject")?;
                return Ok(stmt(span, StmtKind::Reject(self.refusal()?)));
            }
            Some("forget") => {
                let span = self.eat_kw("forget")?;
                return Ok(stmt(span, StmtKind::Forget(self.expr()?)));
            }
            Some("return") if !self.in_test() => return self.return_line(),
            // What the lines of a pure do, and those of an effect or of a test do not.
            Some(word @ ("var" | "while" | "return" | "break" | "continue")) => {
                let help = match word {
                    "return" => "a test ends at its last line, and what it holds true is an expect",
                    "var" => {
                        "let names a value; one that changes as it is worked out is a var of a pure, which is called here"
                    }
                    _ => {
                        "for row in rows limit 20 { ... } goes over a list; a loop that works something out is of a pure, which is called here"
                    }
                };
                let has = if word == "return" { "a pure or an effect does" } else { "a pure does" };
                return fail_help(&t.span, format!("{} has no {word}, and {has}", self.lines_of), help);
            }
            Some("after") => {
                let span = self.eat_kw("after")?;
                let wait = self.wait("after")?;
                let name = self.qname()?;
                let args = self.args()?;
                // `in org`: the organisation the message runs in, said by an effect across them.
                let in_ = self.organisation()?;
                let conn = name.split_once('.').map(|(conn, _)| conn);
                let exec = conn.filter(|conn| self.secret_params.contains(*conn)).map(str::to_string);
                let key = if self.is_word("key") {
                    self.i += 1;
                    Some(self.expr()?)
                } else {
                    None
                };
                let then = if self.is_word("then") {
                    self.i += 1;
                    Some(self.call_ref()?)
                } else {
                    None
                };
                let compensate = if self.is_kw("else") {
                    self.eat_kw("else")?;
                    let is_nothing = self.is_id("nothing") && !self.sym_at(1, "(");
                    self.i += usize::from(is_nothing);
                    Some(if is_nothing { Else::Nothing } else { Else::Call(self.call_ref()?) })
                } else {
                    None
                };
                let after = super::ast::After { wait, name, args, in_, key, exec, then, compensate };
                return Ok(stmt(span, StmtKind::After(Box::new(after))));
            }
            Some("stop") => {
                let span = self.eat_kw("stop")?;
                let name = self.qname()?;
                return Ok(stmt(span, StmtKind::Stop { name, args: self.args()? }));
            }
            Some("drop") => {
                let span = self.eat_kw("drop")?;
                return Ok(stmt(span, StmtKind::Drop(self.path()?)));
            }
            Some("gate") => {
                let span = self.eat_kw("gate")?;
                let name = self.qname()?;
                self.eat_word("key")?;
                let key = self.eat_str()?;
                return Ok(stmt(span, StmtKind::GateCall { name, key, body: self.stmts()? }));
            }
            Some("let") => {
                let span = self.eat_kw("let")?;
                return self.let_name(span);
            }
            Some("if") => {
                let span = self.eat_kw("if")?;
                let cond = self.condition()?;
                let then = self.stmts()?;
                let mut els = Vec::new();
                if self.is_kw("else") {
                    self.eat_kw("else")?;
                    // `else if` is an `else` that holds one `if`.
                    els = if self.is_kw("if") { vec![self.enter(Parser::stmt)?] } else { self.stmts()? };
                }
                return Ok(stmt(span, StmtKind::If { cond, then, els }));
            }
            Some("for") => {
                let span = self.eat_kw("for")?;
                let Binder { name: item, shape, parts } = self.binder()?;
                self.eat_kw("in")?;
                let list = self.condition()?;
                // What a test goes over is its own, and no person waits behind it.
                if self.in_test() {
                    if self.is_id("limit") {
                        let help = format!("for {item} in {} {{ ... }}", show_expr(&list));
                        let wrong = format!("a for of {} goes over the whole list, and takes no limit", self.lines_of);
                        return fail_help(&self.peek().span, wrong, help);
                    }
                    let mut body = lets(&item, parts);
                    body.extend(self.stmts()?);
                    return Ok(stmt(span, StmtKind::Each { item, shape, list, body }));
                }
                if !self.is_id("limit") {
                    return fail_help(
                        &self.peek().span,
                        "a for in an effect says how many it walks at most",
                        format!("for {item} in {} limit 20 {{ ... }}", show_expr(&list)),
                    );
                }
                self.i += 1;
                let limit = self.eat_num()?;
                let mut body = lets(&item, parts);
                body.extend(self.stmts()?);
                return Ok(stmt(span, StmtKind::For { item, shape, list, limit, body }));
            }
            Some("session") => {
                let span = self.eat_kw("session")?;
                return Ok(stmt(span, StmtKind::Session(self.eat_id()?)));
            }
            _ => {}
        }
        if id.as_deref() == Some("at") && self.is_id_at(1, "once") && self.sym_at(2, "{") {
            self.i += 2;
            return Ok(stmt(t.span, StmtKind::AtOnce { body: self.stmts()? }));
        }
        // `at 5.min { }` and `at (visit.start) { }` are a step at a time; `at` followed by anything else is a name.
        if id.as_deref() == Some("at") && self.is_a_time_at(1) {
            self.i += 1;
            let wait = self.wait("at")?;
            return Ok(stmt(t.span, StmtKind::At { wait, body: self.stmts()? }));
        }
        if id.as_deref() == Some("measure") && self.sym_at(1, "{") {
            self.i += 1;
            return Ok(stmt(t.span, StmtKind::Measure { body: self.stmts()? }));
        }
        if id.as_deref() == Some("queue") && self.a_queue_is_full() {
            self.i += 1;
            let name = self.qname()?;
            self.eat_word("full")?;
            return Ok(stmt(t.span, StmtKind::QueueFull { name, body: self.stmts()? }));
        }
        if id.as_deref() == Some("database") && self.is_id_tok(1) && self.on_line_at(1) {
            self.i += 1;
            let name = self.qname()?;
            if self.is_id("from") {
                self.i += 1;
                let file = Some(self.eat_str()?);
                return Ok(stmt(t.span, StmtKind::Database { name, sql: None, file }));
            }
            let sql = Some(self.eat_str()?);
            return Ok(stmt(t.span, StmtKind::Database { name, sql, file: None }));
        }
        match kw.as_deref() {
            Some("close") => {
                let span = self.eat_kw("close")?;
                self.eat_kw("session")?;
                return Ok(stmt(span, StmtKind::Close(self.eat_id()?)));
            }
            Some("tell") => return self.tell(),
            Some("expect") => return self.expect_stmt(),
            _ => {}
        }
        // A line that does not start with a keyword is a write `path <- value`, a change `name = value`, a call on a
        // line of its own, or else a value: the result of an effect, whatever expression it is.
        let start = self.i;
        // `locks` belongs to the effect's header, since it says what the whole effect may write.
        if id.as_deref() == Some("locks")
            && self.on_line_at(1)
            && let Some(next) = self.word_at(1)
        {
            return fail_help(
                &t.span,
                "locks is written in the effect's header, before its body",
                format!("effect name(...) locks {next} {{"),
            );
        }
        if id.is_some() {
            let path = self.path()?;
            if self.is_sym("<-") {
                let span = self.eat_sym("<-")?;
                return Ok(stmt(span, StmtKind::Write { path, expr: self.expr()? }));
            }
            if self.is_sym("=") && path.steps.is_empty() {
                let span = self.eat_sym("=")?;
                return Ok(stmt(span, StmtKind::Assign { name: path.root, expr: self.expr()? }));
            }
            // `orders.place(x)` on a line of its own calls the effect of another file. It is a call only if every step
            // is a field.
            let fields = path.steps.iter().all(|step| matches!(step, Step::Field { .. }));
            if fields && !path.steps.is_empty() && self.arrow_after_args() {
                return self.answers(&path);
            }
            if self.is_sym("(") && self.on_line() && fields {
                let args = self.args()?;
                let (as_, in_) = self.caller()?;
                let name = path_name(&path);
                // `helper.ask(prompt) for support` sends to another system, and is an expression.
                let purpose = self.is_kw("for") && self.on_line();
                if !purpose && !self.continues_expr() {
                    return Ok(stmt(path.span, StmtKind::Call { name, args, as_, in_ }));
                }
            }
            self.i = start;
        }
        Ok(stmt(t.span, StmtKind::Result(self.expr()?)))
    }

    // Whether what follows is a call's arguments and, on the line of their end, an arrow.
    fn arrow_after_args(&self) -> bool {
        self.sign_after_brackets(0, "->")
    }

    // Whether what stands `n` tokens on is a time, as an `at` or an `after` says one, and not a use of a name `at`.
    fn is_a_time_at(&self, n: isize) -> bool {
        match self.peek_at(n).kind {
            TokKind::Num(_) => true,
            TokKind::Id(_) => self.on_line_at(n),
            _ => self.sign_after_brackets(n, "{"),
        }
    }

    // Whether a pair of brackets opens `n` tokens on, on the line, and a sign follows it on the line of its end.
    fn sign_after_brackets(&self, n: isize, sign: &str) -> bool {
        if !self.sym_at(n, "(") || !self.on_line_at(n) {
            return false;
        }
        let mut open = 0;
        for n in n.. {
            match &self.peek_at(n).kind {
                TokKind::Sym(s) if ["(", "[", "{"].contains(&s.as_str()) => open += 1,
                TokKind::Sym(s) if [")", "]", "}"].contains(&s.as_str()) => {
                    open -= 1;
                    if open == 0 {
                        return self.sym_at(n + 1, sign) && self.on_line_at(n + 1);
                    }
                }
                TokKind::Eof => return false,
                _ => {}
            }
        }
        false
    }

    // `bank.post("/charge", _) -> "paid"`, in a test: what a model or a service answers from here on, a value, `status
    // 402`, or `nothing`.
    fn answers(&mut self, path: &ast::Path) -> Result<Stmt> {
        let asked = self.request(&path_name(path))?;
        self.eat_sym("->")?;
        let reply = if self.is_id("nothing") {
            self.i += 1;
            ast::Reply::Nothing
        } else if self.is_id("status") && matches!(self.peek_at(1).kind, TokKind::Num(_)) && self.on_line_at(1) {
            self.i += 1;
            ast::Reply::Status(self.eat_num()?)
        } else {
            ast::Reply::Value(self.expr()?)
        };
        Ok(stmt(path.span.clone(), StmtKind::Answers(Box::new(ast::Answers { asked, reply }))))
    }

    // What a model or a service is asked, after its name and how, `bank.post`: `("/charge", _)`, where `_` is anything.
    fn request(&mut self, asked: &str) -> Result<ast::Request> {
        let (system, method) = asked.rsplit_once('.').map(|(a, b)| (a.to_string(), b.to_string())).expect("a method");
        let args = self.bracketed(|p| {
            p.eat_sym("(")?;
            let one = |p: &mut Parser| {
                let any = p.is_id(ast::NO_NAME) && (p.sym_at(1, ",") || p.sym_at(1, ")"));
                if any {
                    p.i += 1;
                }
                Ok(if any { None } else { Some(p.expr()?) })
            };
            let args = if p.is_sym(")") { Vec::new() } else { p.listed(")", one)? };
            p.eat_sym(")")?;
            Ok(args)
        })?;
        Ok(ast::Request { system, method, args })
    }

    // Whether `history` goes on as how many times a system was asked something does, `history.of(bank.get("/rate"))`,
    // and not as how many times an effect was called, `history.of(orders.place)`.
    fn of_a_request(&self) -> bool {
        let called = |at: isize| self.sym_at(at, "(") && self.on_line_at(at);
        if !(self.sym_at(1, ".") && self.is_id_at(2, "of") && called(3) && self.is_id_tok(4)) {
            return false;
        }
        let mut end = 5;
        while self.sym_at(end, ".") {
            end += 2;
        }
        // A database is asked neither, and is told so.
        let asks = ["ask", "get", "post", "query", "one"].iter().any(|method| self.is_id_at(end - 1, method));
        end > 5 && asks && called(end)
    }

    fn tell(&mut self) -> Result<Stmt> {
        let span = self.eat_kw("tell")?;
        if self.is_kw("go") {
            self.eat_kw("go")?;
            let name = self.qname()?;
            let args = if self.is_sym("(") { self.args()? } else { Vec::new() };
            let in_ = self.organisation()?;
            return Ok(stmt(span, StmtKind::Tell { op: "go".into(), arg: name, args, in_ }));
        }
        // The gestures are words: `back` is one of the language, and `focus`, `scroll`, and `download` are names.
        let op = if self.is_kw("back") {
            self.i += 1;
            "back".to_string()
        } else {
            self.eat_id()?
        };
        // What the gesture is given is on its line: a text or a call on the next line is a statement of its own.
        let arg = if matches!(self.peek().kind, TokKind::Str { .. }) && self.on_line() {
            self.eat_str()?
        } else {
            String::new()
        };
        let args = if self.is_sym("(") && self.on_line() { self.args()? } else { Vec::new() };
        Ok(stmt(span, StmtKind::Tell { op, arg, args, in_: None }))
    }

    fn expect_stmt(&mut self) -> Result<Stmt> {
        let span = self.eat_kw("expect")?;
        let ends = self.ends()?;
        if ends.is_empty() {
            return Ok(stmt(span, StmtKind::Expect(self.expr()?)));
        }
        // They say what happened to the call on the line before; a block after them is a mistake.
        if self.is_sym("{") && self.on_line() {
            let what = format!("expect {}", show_ends(&ends));
            return fail_help(
                &self.peek().span,
                format!("{what} says how the call on the line before it ended, and takes no block"),
                format!("call it on its own line, then {what} on the next"),
            );
        }
        Ok(stmt(span, StmtKind::ExpectEnd(ends)))
    }

    // How the calls before an `expect` ended, `reject "sold out"` or `done or reject "too low"`; none when what is
    // expected is a value.
    fn ends(&mut self) -> Result<Vec<End>> {
        let is_end = |p: &Parser, n: isize| {
            p.kw_at(n, "reject") || p.kw_at(n, "failure") && p.is_id_tok(n + 1) && p.on_line_at(n + 1)
        };
        let mut ends = Vec::new();
        if self.is_id("done") && self.kw_at(1, "or") && is_end(self, 2) {
            self.i += 2;
            ends.push(End::Done);
        } else if !is_end(self, 0) {
            return Ok(ends);
        }
        loop {
            if self.is_kw("reject") {
                self.eat_kw("reject")?;
                ends.push(End::Reject(self.awaited()?));
            } else {
                self.eat_kw("failure")?;
                ends.push(End::Failure(self.failure()?));
            }
            if !self.is_kw("or") {
                return Ok(ends);
            }
            let span = self.eat_kw("or")?;
            if !is_end(self, 0) {
                let help = if self.is_id("done") && !ends.contains(&End::Done) {
                    format!("expect done or {}", show_ends(&ends))
                } else {
                    "expect reject \"sold out\" or failure busy; what holds of a value is an expect of its own".into()
                };
                return fail_help(&span, "after this or stands another way that the call may end", help);
            }
        }
    }

    // The text a call is expected to be refused with, apart where a `{_}` of it stands for any other.
    fn awaited(&mut self) -> Result<Vec<Expr>> {
        let is_any = |part: &StrPart| {
            matches!(part, StrPart::Hole { toks, .. }
                if matches!(toks.as_slice(), [Tok { kind: TokKind::Id(any), .. }, Tok { kind: TokKind::Eof, .. }]
                    if any == "_"))
        };
        let span = self.peek().span.clone();
        let TokKind::Str { parts, .. } = self.peek().kind.clone() else { return Ok(vec![self.refusal()?]) };
        self.i += 1;
        parts.split(is_any).map(|parts| self.text_of(span.clone(), parts.to_vec())).collect()
    }

    fn failure(&mut self) -> Result<String> {
        let (span, name) = (self.peek().span.clone(), self.eat_id()?);
        if FAILURES.contains(&name.as_str()) {
            return Ok(name);
        }
        let help = did_you_mean(&name, FAILURES).unwrap_or_else(|| {
            let [others @ .., last] = &FAILURES;
            let refused = "one that its effect refuses is said with its text, expect reject \"sold out\"";
            format!("a call fails as {}, or {last}; {refused}", others.join(", "))
        });
        fail_help(&span, format!("unknown failure {name}"), help)
    }

    // What a refusal says, a text, which may show values: `reject "only {left} left"`.
    fn refusal(&mut self) -> Result<Expr> {
        if !matches!(self.peek().kind, TokKind::Str { .. }) && self.starts_value(0) {
            let at = self.peek().span.clone();
            let help = format!("reject \"{{{}}}\"", show_expr(&self.expr()?));
            return fail_help(&at, "a reject says why with a text", help);
        }
        self.text_expr()
    }

    // ---- the nodes of a screen of a `.sky` file ----

    // A node of a screen starts with its word, which is a name anywhere else; followed by `(`, it is a component.
    fn ui_word(&self) -> Option<String> {
        let word = self.word_at(0)?;
        (UI_WORDS.contains(&word) && !self.sym_at(1, "(")).then(|| word.to_string())
    }

    #[allow(clippy::too_many_lines)]
    fn ui(&mut self) -> Result<OldUi> {
        let t = self.peek().clone();
        let word = self.ui_word();
        if word.is_some() {
            self.i += 1;
        }
        let node = |kind, look| OldUi { span: t.span.clone(), look, kind };
        match word.as_deref() {
            Some(line @ ("column" | "row")) => {
                let mut gap = 0;
                let mut look = Look::default();
                let mut faced = false;
                loop {
                    if self.is_id("gap") {
                        self.eat_id()?;
                        gap = self.eat_num()?;
                        continue;
                    }
                    if !self.is_face() {
                        break;
                    }
                    faced = true;
                    self.read_face(&mut look)?;
                }
                let children = self.ui_block()?;
                return Ok(node(OldUiKind::Line { word: line.to_string(), gap, children }, faced.then_some(look)));
            }
            Some(block @ ("scroll" | "table" | "cell" | "layer" | "form")) => {
                let look = self.face()?;
                let children = self.ui_block()?;
                return Ok(node(OldUiKind::Block { word: block.to_string(), children }, look));
            }
            Some("text") => {
                let (_, parts) = self.eat_text()?;
                let look = self.face()?;
                return Ok(node(OldUiKind::Text(parts), look));
            }
            Some("button") => {
                // A label is a text like any other, so `button "Pay {total}"` says the total.
                let (label, parts) = self.eat_text()?;
                let look = self.face()?;
                self.eat_sym("->")?;
                let action = self.action()?;
                return Ok(node(OldUiKind::Button { label, parts, action }, look));
            }
            Some("input") => return self.input(&t.span),
            _ => {}
        }
        if self.is_kw("if") {
            let span = self.eat_kw("if")?;
            let cond = self.condition()?;
            self.eat_sym("{")?;
            let mut then = Vec::new();
            while !self.is_sym("}") {
                then.push(self.ui()?);
            }
            self.eat_sym("}")?;
            let mut els = Vec::new();
            if self.is_kw("else") {
                self.eat_kw("else")?;
                if self.is_kw("if") {
                    els = vec![self.enter(Parser::ui)?];
                } else {
                    self.eat_sym("{")?;
                    while !self.is_sym("}") {
                        els.push(self.ui()?);
                    }
                    self.eat_sym("}")?;
                }
            }
            return Ok(OldUi { span, look: None, kind: OldUiKind::If { cond, then, els } });
        }
        if self.is_kw("for") {
            let span = self.eat_kw("for")?;
            let item = self.eat_id()?;
            self.eat_kw("in")?;
            let head = self.for_source(item)?;
            self.eat_sym("{")?;
            let mut children = Vec::new();
            while !self.is_sym("}") {
                children.push(self.ui()?);
            }
            self.eat_sym("}")?;
            return Ok(OldUi { span, look: None, kind: OldUiKind::For { head, children } });
        }
        let dotted = self.dotted_ahead();
        if matches!(t.kind, TokKind::Id(_)) && self.sym_at(dotted, "(") {
            let name = self.qname()?;
            let args = self.component_args()?;
            return Ok(node(OldUiKind::Component { name, args }, None));
        }
        let mut words: Vec<&str> = UI_WORDS.to_vec();
        words.extend(["if", "for"]);
        fail_help(
            &t.span,
            format!("expected something a screen shows, found {}", Parser::desc(&t)),
            format!("a screen shows {}, or a component", words.join(", ")),
        )
    }

    fn input(&mut self, span: &Span) -> Result<OldUi> {
        let name = self.eat_id()?;
        let mut int = false;
        if self.is_sym(":") {
            self.eat_sym(":")?;
            let typed = self.peek().span.clone();
            let given = self.eat_id()?;
            if given != "Int" && given != "Text" {
                return fail_help(
                    &typed,
                    format!("an input reads a Text, or an Int with input {name}: Int, and not {given}"),
                    format!("input {name}: Int"),
                );
            }
            int = given == "Int";
        }
        let (mut check, mut hint, mut placeholder, mut label) = (None, None, None, None);
        // `label`, `check`, `hint`, and `placeholder` come in any order, and each once.
        loop {
            if self.is_word("label") && label.is_none() {
                self.i += 1;
                label = Some(self.eat_str()?);
            } else if self.is_word("check") && check.is_none() {
                self.i += 1;
                check = Some(self.qname()?);
            } else if self.is_word("hint") && hint.is_none() {
                self.i += 1;
                hint = Some(self.eat_str()?);
            } else if self.is_word("placeholder") && placeholder.is_none() {
                self.i += 1;
                placeholder = Some(self.eat_str()?);
            } else {
                break;
            }
        }
        let mut live_ms = 0.0;
        if self.is_kw("live") {
            self.eat_kw("live")?;
            live_ms = self.duration()?;
        }
        let mut call = None;
        if self.is_sym("->") {
            self.eat_sym("->")?;
            let Action::Call { name, args, .. } = self.action()? else {
                return fail(span, "input action must be a call");
            };
            call = Some(CallRef { name, args });
        }
        let mut els = None;
        if self.is_kw("else") {
            self.eat_kw("else")?;
            let Action::Call { name, args, .. } = self.action()? else {
                return fail(span, "input else must be a call");
            };
            els = Some(CallRef { name, args });
        }
        let look = self.face()?;
        let input = OldInput { name, live_ms, check, hint, placeholder, label, call, els, int };
        Ok(OldUi { span: span.clone(), look, kind: OldUiKind::Input(Box::new(input)) })
    }

    fn component_args(&mut self) -> Result<Vec<Arg>> {
        self.eat_sym("(")?;
        let mut args = Vec::new();
        if !self.is_sym(")") {
            loop {
                if !args.is_empty() {
                    self.eat_sym(",")?;
                }
                let (named, span) = (self.sym_at(1, ":"), self.peek().span.clone());
                let name = if named { self.eat_id()? } else { String::new() };
                if named {
                    self.eat_sym(":")?;
                }
                if self.is_sym("{") {
                    self.eat_sym("{")?;
                    let action = self.action()?;
                    self.eat_sym("}")?;
                    args.push(Arg { name, expr: None, action: Some(action), span });
                } else {
                    args.push(Arg { name, expr: Some(self.expr()?), action: None, span });
                }
                if !self.is_sym(",") {
                    break;
                }
            }
        }
        self.eat_sym(")")?;
        Ok(args)
    }

    fn face(&mut self) -> Result<Option<Look>> {
        let mut look = Look::default();
        let mut any = false;
        while self.is_face() {
            any = true;
            self.read_face(&mut look)?;
        }
        Ok(any.then_some(look))
    }

    fn is_face(&self) -> bool {
        matches!(self.word_at(0), Some("ink" | "paper" | "pad" | "radius" | "size" | "cap" | "grow" | "face"))
    }

    fn read_face(&mut self, look: &mut Look) -> Result<()> {
        let name = self.eat_id()?;
        let set = match name.as_str() {
            "ink" => look.ink.is_some(),
            "paper" => look.paper.is_some(),
            "pad" => look.pad.is_some(),
            "radius" => look.radius.is_some(),
            "size" => look.size.is_some(),
            "cap" => look.cap.is_some(),
            "grow" => look.grow.is_some(),
            _ => look.face.is_some(),
        };
        if set {
            return fail(&self.peek().span, format!("{name} is already set"));
        }
        let span = self.peek().span.clone();
        if name == "face" {
            let face = self.eat_str()?;
            let valid = face.starts_with(|c: char| c.is_ascii_lowercase())
                && face.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !valid {
                return fail(&span, "a face is a name");
            }
            look.face = Some(face);
            return Ok(());
        }
        if name == "ink" || name == "paper" {
            let color = self.eat_str()?;
            if color.len() != 7 || !color.starts_with('#') || !color[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
                return fail(&span, "ink and paper are a color #RRGGBB");
            }
            let color = Some(color.to_uppercase());
            if name == "ink" {
                look.ink = color;
            } else {
                look.paper = color;
            }
            return Ok(());
        }
        let n = self.eat_num()?;
        let cap = match name.as_str() {
            "radius" => 999,
            "cap" => 960,
            "size" => 96,
            "grow" => 8,
            _ => 64,
        };
        if n > cap {
            return fail(&span, format!("{name} stays within {cap}"));
        }
        let slot = match name.as_str() {
            "pad" => &mut look.pad,
            "radius" => &mut look.radius,
            "size" => &mut look.size,
            "cap" => &mut look.cap,
            _ => &mut look.grow,
        };
        *slot = Some(n);
        Ok(())
    }

    fn ui_block(&mut self) -> Result<Vec<OldUi>> {
        self.enter(|p| {
            p.eat_sym("{")?;
            let mut children = Vec::new();
            while !p.is_sym("}") {
                children.push(p.ui()?);
            }
            p.eat_sym("}")?;
            Ok(children)
        })
    }

    fn action(&mut self) -> Result<Action> {
        if self.is_kw("back") && self.sym_at(1, "(") {
            let span = self.eat_kw("back")?;
            self.eat_sym("(")?;
            self.eat_sym(")")?;
            return Ok(Action::Back(span));
        }
        if self.is_kw("go") && self.is_id_tok(1) {
            let span = self.eat_kw("go")?;
            let name = self.qname()?;
            let args = if self.is_sym("(") { self.args()? } else { Vec::new() };
            let in_ = self.organisation()?;
            return Ok(Action::Go { name, args, in_, span });
        }
        let path = self.path()?;
        if self.is_sym("=") && path.steps.is_empty() {
            let span = self.eat_sym("=")?;
            return Ok(Action::Assign { name: path.root, expr: self.expr()?, span });
        }
        if self.is_sym("(") && path.steps.iter().all(|step| matches!(step, Step::Field { .. })) {
            let name = path_name(&path);
            return Ok(Action::Call { name, args: self.args()?, span: path.span });
        }
        fail(&path.span, "expected an action")
    }

    // Nothing goes on after an action.
    fn after_action(&self) -> Result<()> {
        if self.eof() {
            return Ok(());
        }
        // The effect that the line calls, before or after where it is read.
        let called = self.toks.windows(2).find_map(|two| match &two[0].kind {
            TokKind::Id(name) if matches!(&two[1].kind, TokKind::Sym(open) if open == "(") => Some(name),
            _ => None,
        });
        let told = called.map_or(String::new(), |name| {
            format!(", and a page tells what became of the call by pending {name} and refusal {name}")
        });
        let help = format!(
            "an effect that is called changes all that follows from it{told}; <form> and <button> each have an action \
             of their own"
        );
        fail_help(&self.peek().span, "an action does one thing, and nothing follows it but a when", help)
    }

    // A text in an expression: plain, or with holes that are shown when it is made.
    fn text_expr(&mut self) -> Result<Expr> {
        let t = self.peek().clone();
        let TokKind::Str { parts, .. } = t.kind else { return fail(&t.span, "expected a string") };
        self.i += 1;
        self.text_of(t.span, parts)
    }

    fn text_of(&mut self, span: Span, parts: Vec<StrPart>) -> Result<Expr> {
        let written = |part: &StrPart| if let StrPart::Lit(lit) = part { Some(lit.clone()) } else { None };
        if let Some(text) = parts.iter().map(written).collect() {
            return Ok(plain(span, ExprKind::Text(text)));
        }
        let parts = self.parts(parts)?;
        holding(span, ExprKind::Interp(parts))
    }

    // A text that a screen shows: what is written, and each hole parsed where it stands in the file.
    fn eat_text(&mut self) -> Result<(String, Vec<Part>)> {
        let t = self.peek().clone();
        let TokKind::Str { s, parts, .. } = t.kind else { return fail(&t.span, "expected a string") };
        self.i += 1;
        Ok((s, self.parts(parts)?))
    }

    fn parts(&mut self, parts: Vec<StrPart>) -> Result<Vec<Part>> {
        let read = |part| match part {
            StrPart::Lit(s) => Ok(Part::Lit(s)),
            StrPart::Hole { toks, .. } => Ok(Part::Expr(self.hole(toks)?)),
        };
        parts.into_iter().map(read).collect()
    }

    // A hole of a text.
    fn hole(&mut self, toks: Vec<Tok>) -> Result<Expr> {
        let mut parser = Parser::new(toks);
        parser.nest = self.nest;
        let e = parser.expr()?;
        self.slips.append(&mut parser.slips);
        if !parser.eof() {
            let (at, reason) = (&parser.peek().span, "a hole of a text holds one value, and nothing after it");
            // `{price:.2}`, how other languages say the form of a number.
            if parser.is_sym(":") {
                let help = "a method gives a number its form: {price.fixed(2)} has 2 digits after the point, and \
                            {\"{n}\".pad_start(2, \"0\")} is 07";
                return fail_help(at, reason, help);
            }
            return fail(at, reason);
        }
        Ok(e)
    }

    fn path(&mut self) -> Result<Path> {
        let span = self.peek().span.clone();
        let root = self.eat_id()?;
        let mut steps = Vec::new();
        // A place of a tuple, `pair.0`, is read and never written, and a `[` on a line of its own starts another.
        while (self.is_sym(".") && !matches!(self.peek_at(1).kind, TokKind::Num(_) | TokKind::Literal(_)))
            || (self.is_sym("[") && self.on_line())
        {
            if self.is_sym(".") {
                self.eat_sym(".")?;
                let at = self.peek().span.clone();
                steps.push(Step::Field { name: self.eat_field()?, at: Some(at), rec: None });
            } else {
                self.eat_sym("[")?;
                let i = self.bracketed(Parser::expr)?;
                self.eat_sym("]")?;
                steps.push(Step::Index(i));
            }
        }
        Ok(Path { root, steps, span })
    }

    // The `(` after a name, where no kinds are taken: a declaration that takes some has read them.
    fn open_params(&mut self) -> Result<()> {
        if self.is_sym("[") || self.is_sym("<") {
            return fail_help(
                &self.peek().span,
                "only a record, an enum, and a pure take kinds",
                "say the kind of each value here, which a pure that takes kinds is given",
            );
        }
        self.eat_sym("(").map(drop)
    }

    fn params(&mut self) -> Result<Vec<Param>> {
        self.open_params()?;
        let params = if self.is_sym(")") { Vec::new() } else { self.listed(")", Parser::param)? };
        self.eat_sym(")")?;
        Ok(params)
    }

    fn param(&mut self) -> Result<Param> {
        let span = self.peek().span.clone();
        if self.is_id("self") && (self.sym_at(1, ",") || self.sym_at(1, ")")) {
            return fail_help(
                &span,
                "self is the value that a pure of an interface is given, and is its first parameter",
                "give this one a name and a kind, shape: Circle",
            );
        }
        let (name, personal) = self.personal_mark(false)?;
        self.eat_sym(":")?;
        let secret = self.is_kw("secret");
        let ty = if secret {
            let at = self.eat_kw("secret")?;
            SType { name: "secret".into(), args: Vec::new(), span: at }
        } else {
            self.ty()?
        };
        Ok(Param { name, ty, span, personal, secret })
    }

    // What stands between two brackets, one or more with a comma between two, up to `close`, which is not read. A comma
    // may stand after the last, so that each can have a line of its own.
    fn listed<T>(&mut self, close: &str, mut one: impl FnMut(&mut Parser) -> Result<T>) -> Result<Vec<T>> {
        let first = one(self)?;
        self.listed_after(vec![first], close, one)
    }

    // The rest of what `listed` reads, after those that were read.
    fn listed_after<T>(
        &mut self,
        mut all: Vec<T>,
        close: &str,
        mut one: impl FnMut(&mut Parser) -> Result<T>,
    ) -> Result<Vec<T>> {
        while self.is_sym(",") {
            self.eat_sym(",")?;
            if self.is_sym(close) {
                break;
            }
            all.push(one(self)?);
        }
        Ok(all)
    }

    // The comma after the last of a list that is not read with `listed`.
    fn last_comma(&mut self) -> Result<()> {
        if self.is_sym(",") {
            self.eat_sym(",")?;
        }
        Ok(())
    }

    // Two values or more in parentheses are a tuple, and `(a,)` is one value and a comma.
    fn no_tuple_of_one(&self, count: usize, at: &Span, one: impl FnOnce() -> String) -> Result<()> {
        if count == 1 && matches!(&self.peek_at(-2).kind, TokKind::Sym(s) if s == ",") {
            return fail_help(at, "a tuple is of two values or more", one());
        }
        Ok(())
    }

    // The condition of an `if` is followed by its block, so `if state == Paid {` opens the block and is not a record.
    fn condition(&mut self) -> Result<Expr> {
        if self.is_kw("let") {
            return fail_help(
                &self.peek().span,
                "a condition names what it finds with is some",
                "if rows[id] is some(row) { ... }",
            );
        }
        let was = std::mem::replace(&mut self.no_record, true);
        let out = self.expr();
        self.no_record = was;
        if out.is_ok() && self.is_sym("=") {
            return Err(self.wrong_after("expected {, found =".into()));
        }
        out
    }

    // Inside brackets a record is a record again.
    fn bracketed<T>(&mut self, parse: impl FnOnce(&mut Parser) -> Result<T>) -> Result<T> {
        let was = std::mem::replace(&mut self.no_record, false);
        let value = std::mem::replace(&mut self.case_value, false);
        let out = parse(self);
        self.no_record = was;
        self.case_value = value;
        out
    }

    // `buy(go) as anna in acme`, in a test: whose window makes a call, and the organisation it runs in.
    fn caller(&mut self) -> Result<(Option<As>, Option<Expr>)> {
        if !self.is_kw("as") {
            return Ok((None, None));
        }
        self.eat_kw("as")?;
        let who = As::Window(self.eat_id()?);
        Ok((Some(who), self.organisation()?))
    }

    // `add(x) as anna in acme`, `go Projects() in id`, `after 0.ms remind() in org`.
    fn organisation(&mut self) -> Result<Option<Expr>> {
        if !self.is_kw("in") {
            return Ok(None);
        }
        self.eat_kw("in")?;
        Ok(Some(self.postfix()?))
    }

    fn args(&mut self) -> Result<Vec<Expr>> {
        self.bracketed(|p| {
            p.eat_sym("(")?;
            let args = if p.is_sym(")") { Vec::new() } else { p.listed(")", Parser::expr)? };
            if (p.is_sym(":") || p.is_sym("=") && !p.sym_at(1, ">"))
                && let Some(Expr { kind: ExprKind::Name(name), span, .. }) = args.last()
            {
                return fail_help(
                    span,
                    format!("{name} is said by its name, and what a call is given goes by its place"),
                    "place(3, note), in the order it is declared in; a record says its fields, Order { ..order, total: 3 }",
                );
            }
            p.eat_sym(")")?;
            Ok(args)
        })
    }

    fn ty(&mut self) -> Result<SType> {
        self.enter(Parser::type_in)
    }

    fn type_in(&mut self) -> Result<SType> {
        let span = self.peek().span.clone();
        // `(Int, Text)`, a tuple of two kinds or more.
        if self.is_sym("(") {
            if self.sym_at(1, ")") && self.sym_at(2, "->") {
                return Parser::given_nothing(&span);
            }
            let mut args = self.kinds()?;
            // `(Int) -> Bool`, as TypeScript writes a function: read as `pure(Int) -> Bool`, and said with its fix.
            if self.is_sym("->") {
                self.eat_sym("->")?;
                args.push(self.ty()?);
                let kind = SType { name: FUNCTION.into(), args, span: span.clone() };
                let mut slip = CompileError::new(span.clone(), "the kind of a function starts with pure");
                slip.help = Some(show_type(&kind));
                slip.replace = vec![Replace::Text { span, old: "(".into(), text: "pure(".into(), short: None }];
                self.slips.push(slip);
                return Ok(kind);
            }
            if let [one] = args.as_slice() {
                return fail_help(&span, "a tuple is of two kinds or more", show_type(one));
            }
            return Ok(SType { name: TUPLE.into(), args, span });
        }
        // `pure(Int) -> Bool`, a function.
        if self.is_kw("pure") {
            self.eat_kw("pure")?;
            if self.is_sym("(") && self.sym_at(1, ")") {
                return Parser::given_nothing(&self.peek().span);
            }
            let mut args = self.kinds()?;
            self.eat_sym("->")?;
            args.push(self.ty()?);
            return Ok(SType { name: FUNCTION.into(), args, span });
        }
        let name = self.qname()?;
        let args = self.kinds_after(&name, Parser::ty, show_type)?;
        Ok(SType { name, args, span })
    }

    // The kinds a record, an enum, or a pure takes, the `[T]` after its name, each with what it asks for, `[T: Shape]`.
    fn kind_params(&mut self, name: &str) -> Result<Vec<KindParam>> {
        let one = |p: &mut Parser| {
            let (span, name) = (p.peek().span.clone(), p.eat_id()?);
            let mut asks = Vec::new();
            if p.is_sym(":") {
                p.eat_sym(":")?;
                asks.push(p.interface_name()?);
                while p.is_sym("+") {
                    p.eat_sym("+")?;
                    asks.push(p.interface_name()?);
                }
            }
            Ok(KindParam { name, asks, span })
        };
        self.kinds_after(name, one, show_kind)
    }

    fn interface_name(&mut self) -> Result<Named> {
        let span = self.peek().span.clone();
        Ok(Named { name: self.qname()?, span })
    }

    // What is between the brackets after a name, the kinds it is given or the ones it takes: `List[Order]`, and
    // `List<Order>`, as TypeScript writes it, read the same and said with its fix. Nothing when no bracket follows.
    fn kinds_after<T>(
        &mut self,
        name: &str,
        one: impl Fn(&mut Parser) -> Result<T>,
        shown: impl Fn(&T) -> String,
    ) -> Result<Vec<T>> {
        let angled = self.is_sym("<");
        if !angled && !self.is_sym("[") {
            return Ok(Vec::new());
        }
        let open = self.eat_sym(if angled { "<" } else { "[" })?;
        let all = self.listed(if angled { ">" } else { "]" }, one)?;
        if !angled {
            self.eat_sym("]")?;
            return Ok(all);
        }
        let fix = format!("{name}[{}]", all.iter().map(shown).collect::<Vec<_>>().join(", "));
        if !self.is_sym(">") {
            return fail_help(&self.peek().span, "a kind takes what it holds in brackets, not in < >", fix);
        }
        let close = self.eat_sym(">")?;
        let mut slip = CompileError::new(open.clone(), "a kind takes what it holds in brackets, not in < >").help(fix);
        slip.replace = vec![
            Replace::Text { span: open, old: "<".into(), text: "[".into(), short: None },
            Replace::Text { span: close, old: ">".into(), text: "]".into(), short: None },
        ];
        self.slips.push(slip);
        Ok(all)
    }

    fn given_nothing<T>(at: &Span) -> Result<T> {
        fail_help(
            at,
            "a function is given one value or more",
            "pure(Int) -> Int; one that is given nothing is its value",
        )
    }

    // Kinds in parentheses, one or more, with a comma between two.
    fn kinds(&mut self) -> Result<Vec<SType>> {
        self.eat_sym("(")?;
        let kinds = self.listed(")", Parser::ty)?;
        self.eat_sym(")")?;
        Ok(kinds)
    }

    // ---- expressions ----

    // `if a { 1 } else { 2 }`, as a value.
    fn if_expr(&mut self) -> Result<Expr> {
        let (line, _) = self.if_lines(true)?;
        valued(&line.span.clone(), vec![line])
    }

    // An `if` whose branches are lines, a value when each of them is one, and whether it ends with an `else`; one that is
    // a value where it stands always does.
    fn if_lines(&mut self, is_value: bool) -> Result<(Stmt, bool)> {
        let span = self.eat_kw("if")?;
        let cond = self.condition()?;
        let then = self.lines_between(is_value)?;
        // The word another language goes on with is where the mistake is: on the line of the brace, or on the next, where
        // what follows it is no value of a name.
        let word = self.word_at(0).unwrap_or_default();
        let other =
            foreign::else_if(word) && !self.sym_at(1, "=") || self.on_line() && foreign::sign("", word, "").is_some();
        if !self.is_kw("else") {
            if is_value || other {
                let at = &self.peek().span;
                if foreign::else_if(word) {
                    return fail(at, format!("expected else if, found {word}"));
                }
                return fail(if other { at } else { &span }, "if expression needs else");
            }
            return Ok((stmt(span, StmtKind::If { cond, then, els: Vec::new() }), false));
        }
        self.eat_kw("else")?;
        // `else if` is an `else` that holds one `if`.
        let (els, has_else) = if self.is_kw("if") {
            let (line, has_else) = self.enter(|p| p.if_lines(is_value))?;
            (vec![line], has_else)
        } else {
            (self.lines_between(is_value)?, true)
        };
        let kind = if is_value || is_one_value(&then) && is_one_value(&els) {
            StmtKind::Result(if_value(span.clone(), cond, then, els)?)
        } else {
            StmtKind::If { cond, then, els }
        };
        Ok((stmt(span, kind), has_else))
    }

    // `match order.state { Paid -> 1, Open | Late -> 2 }`, as a value.
    fn match_expr(&mut self) -> Result<Expr> {
        let (span, of, read) = self.match_lines()?;
        match_value(span, of, read)
    }

    // A `match` whose cases are lines that may give a value: where it is, what it matches, and its cases.
    // One that does nothing, `Late -> {}`, is of a `match` that gives none.
    fn match_lines(&mut self) -> Result<(Span, Matched, ReadCases<Vec<Stmt>>)> {
        let span = self.eat_kw("match")?;
        let of = matched(self.condition()?);
        let read = self.cases(&of.at, |p| {
            if p.is_sym("{") {
                return p.lines_between(false);
            }
            let mut one = Vec::new();
            let guard = p.enter(|p| p.value_line(&mut one))?;
            followed(guard, one)
        })?;
        Ok((span, of, read))
    }

    // A `match` of an effect or a test, whose cases are statements: what it matches held under a name, and its cases as
    // the `if`s they are.
    fn match_into(&mut self, body: &mut Vec<Stmt>) -> Result<()> {
        let span = self.eat_kw("match")?;
        let of = matched(self.condition()?);
        let read = self.cases(&of.at, |p| {
            if p.is_sym("{") {
                return p.stmts();
            }
            let mut one = Vec::new();
            let guard = p.enter(|p| p.stmt_into(&mut one))?;
            followed(guard, one)
        })?;
        match_apart(span, of, read, body);
        Ok(())
    }

    // The cases of a `match` between its braces, a comma or a line between two, of the value at `at`. Those after one
    // that takes anything are never reached, which the checker says.
    fn cases<T>(&mut self, at: &Expr, mut then: impl FnMut(&mut Parser) -> Result<T>) -> Result<ReadCases<T>> {
        let nest = self.nest;
        let out = self.bracketed(|p| {
            let open = p.eat_sym("{")?;
            let (mut cases, mut read) = (Vec::new(), Vec::new());
            let mut rest = false;
            while !p.is_sym("}") {
                let shape = p.shape()?;
                named_once(&shape, &mut HashSet::new())?;
                let mut asks = Vec::new();
                asked(&shape, at, &mut 0, &mut asks)?;
                let guarded = p.is_kw("if");
                if guarded {
                    p.eat_kw("if")?;
                    asks.push(p.expr()?);
                }
                p.arrow()?;
                let was = std::mem::replace(&mut p.case_value, true);
                let done = then(p);
                p.case_value = was;
                let (span, done) = (shape.span.clone(), done?);
                let cond = joined(asks, "and")?;
                if !rest {
                    rest = cond.is_none();
                    read.push(ReadCase { span, cond, then: done });
                }
                cases.push(ast::Case { shape, guarded });
                // Each case is an `if` in the `else` of the one before.
                p.nest += 1;
                if p.is_sym(",") {
                    p.eat_sym(",")?;
                } else if !p.is_sym("}") && p.on_line() {
                    return fail_help(
                        &p.peek().span,
                        format!("expected a line or a comma before the next case, found {}", Parser::desc(p.peek())),
                        "match state { Open -> 1, Closed -> 2 }",
                    );
                }
            }
            p.eat_sym("}")?;
            if cases.is_empty() {
                return fail_help(&open, "a match has a case for each value", "match state { Open -> 1, Closed -> 2 }");
            }
            Ok((cases, read))
        });
        self.nest = nest;
        out
    }

    // The `->` of a case; `=>`, as Rust and JavaScript write it, is read as one, and said with its fix.
    fn arrow(&mut self) -> Result<()> {
        if self.is_sym("=") && self.sym_at(1, ">") {
            let span = self.eat_sym("=")?;
            self.i += 1;
            let mut slip = CompileError::new(span.clone(), "a case is written with ->").help("Paid -> 1");
            slip.replace = vec![Replace::Text { span, old: "=>".into(), text: "->".into(), short: None }];
            self.slips.push(slip);
            return Ok(());
        }
        if !self.is_sym("->") {
            return fail_help(
                &self.peek().span,
                format!("expected -> after what a case takes, found {}", Parser::desc(self.peek())),
                "Paid -> 1",
            );
        }
        self.i += 1;
        Ok(())
    }

    // What a case takes: `Paid | Shipped`, `some((id, total))`, `Order { state: Paid, total }`, `3`, `_`.
    fn shape(&mut self) -> Result<ast::Shape> {
        self.enter(|p| {
            let one = p.shape_one()?;
            if !p.is_sym("|") {
                return Ok(one);
            }
            let span = one.span.clone();
            let mut all = vec![one];
            while p.is_sym("|") {
                p.eat_sym("|")?;
                all.push(p.shape_one()?);
            }
            Ok(ast::Shape { span, kind: ast::ShapeKind::Either(all) })
        })
    }

    fn shape_one(&mut self) -> Result<ast::Shape> {
        let mut shape = self.shape_open()?;
        // The brace of a record is read here, as after an `is` it is of the block that follows.
        if let ast::ShapeKind::Tag(name, held) = &mut shape.kind
            && held.is_empty()
            && self.is_sym("{")
        {
            let name = std::mem::take(name);
            shape.kind = ast::ShapeKind::Record(name, self.shape_fields()?);
        }
        Ok(shape)
    }

    // The fields of a record that a shape says, between their braces.
    fn shape_fields(&mut self) -> Result<Vec<(String, ast::Shape)>> {
        self.eat_sym("{")?;
        let mut fields: Vec<(String, ast::Shape)> = Vec::new();
        while !self.is_sym("}") {
            let at = self.peek().span.clone();
            let named = self.is_id_tok(0);
            let field = self.eat_field()?;
            if fields.iter().any(|(known, _)| *known == field) {
                return fail(&at, format!("{field} is written twice in a shape"));
            }
            // `total` alone names the field as it is.
            let shape = if self.is_sym(":") {
                self.eat_sym(":")?;
                self.shape()?
            } else if !named {
                return fail_help(&at, not_a_name(&field), format!("name what the field holds, {field}: found"));
            } else {
                ast::Shape { span: at, kind: ast::ShapeKind::Name(field.clone()) }
            };
            fields.push((field, shape));
            if !self.is_sym("}") {
                self.eat_sym(",")?;
            }
        }
        self.eat_sym("}")?;
        Ok(fields)
    }

    // A shape up to a brace, which a record's fields would be in.
    fn shape_open(&mut self) -> Result<ast::Shape> {
        use ast::ShapeKind as S;
        let t = self.peek().clone();
        let make = |kind: S| ast::Shape { span: t.span.clone(), kind };
        match &t.kind {
            TokKind::Kw(k) if k == "none" => {
                self.i += 1;
                Ok(make(S::None))
            }
            TokKind::Kw(k) if k == "some" => {
                self.i += 1;
                Ok(make(S::Some(self.shape_held()?)))
            }
            // `ok.Paid` is a name of a module called ok.
            TokKind::Id(k) if (k == "ok" || k == "err") && !self.sym_at(1, ".") => {
                self.i += 1;
                let of = self.shape_held()?;
                Ok(make(if k == "ok" { S::Ok(of) } else { S::Err(of) }))
            }
            TokKind::Id(k) if k == "_" && !self.sym_at(1, ".") => {
                self.i += 1;
                Ok(make(S::Any))
            }
            TokKind::Id(_) => {
                let name = self.qname()?;
                if !starts_upper(own_name(&name)) {
                    if name.contains('.') {
                        return fail_help(
                            &t.span,
                            format!("{name} is a value, and not a shape"),
                            format!("a case asks for it with found if found == {name}, and a condition with == {name}"),
                        );
                    }
                    return Ok(make(S::Name(name)));
                }
                let held = if self.is_sym("(") && self.on_line() { self.shapes()? } else { Vec::new() };
                Ok(make(S::Tag(name, held)))
            }
            TokKind::Sym(s) if s == "(" => {
                let mut all = self.shapes()?;
                self.no_tuple_of_one(all.len(), &t.span, || show_shape(&all[0]))?;
                Ok(if all.len() == 1 { all.remove(0) } else { make(S::Tuple(all)) })
            }
            // A value written: a number, a text, `true`, an amount, `1.5`, `-3`, `10.min`.
            _ => {
                let minus = self.is_sym("-");
                self.i += usize::from(minus);
                let value = matches!(self.peek().kind, TokKind::Num(_) | TokKind::Literal(_))
                    || !minus
                        && (matches!(self.peek().kind, TokKind::Str { .. } | TokKind::Pattern(_))
                            || self.is_kw("true")
                            || self.is_kw("false"));
                if !value {
                    if let TokKind::Kw(word) = &self.peek().kind
                        && !minus
                    {
                        return fail_help(&self.peek().span, not_a_name(word), OTHER_NAME);
                    }
                    let found = Parser::desc(self.peek());
                    // A list has no shape yet, and its first and the rest are asked of it.
                    let help = if self.is_sym("[") {
                        "a list is taken apart by what it is asked: match xs.first() { some(first) -> ..., none -> ... }, and xs.skip(1) is the rest"
                    } else {
                        "Paid, some(found), ok((id, total)), Order { state: Paid, total }, 3, or _ for anything"
                    };
                    return fail_help(&self.peek().span, format!("expected a shape, found {found}"), help);
                }
                let mut value = self.primary()?;
                if let ExprKind::Interp(_) = value.kind {
                    return fail_help(
                        &t.span,
                        "a shape takes a text as it is, and this one has a hole",
                        "a case asks for it with found if found == \"{a}\", and a condition with == \"{a}\"",
                    );
                }
                if minus {
                    value = holding(t.span.clone(), ExprKind::Unop { op: Unop::Neg, a: Box::new(value) })?;
                }
                Ok(make(S::Value(value)))
            }
        }
    }

    // One shape or more between parentheses.
    fn shapes(&mut self) -> Result<Vec<ast::Shape>> {
        self.eat_sym("(")?;
        let all = self.listed(")", Parser::shape)?;
        self.eat_sym(")")?;
        Ok(all)
    }

    // What `some`, `ok`, and `err` hold, between parentheses; anything of one that is written alone.
    fn shape_held(&mut self) -> Result<Box<ast::Shape>> {
        if !(self.is_sym("(") && self.on_line()) {
            return Ok(Box::new(ast::Shape { span: self.peek_at(-1).span.clone(), kind: ast::ShapeKind::Any }));
        }
        self.eat_sym("(")?;
        let of = self.shape()?;
        self.eat_sym(")")?;
        Ok(Box::new(of))
    }

    fn expr(&mut self) -> Result<Expr> {
        self.enter(|p| {
            if p.is_sym("|") {
                return p.lambda();
            }
            let first = p.unary()?;
            p.expr_on(first)
        })
    }

    // An expression whose first operand was read: the operators after it, and `..` between two whole numbers, which
    // binds the least.
    fn expr_on(&mut self, first: Expr) -> Result<Expr> {
        let from = self.bin_on(first, 0)?;
        if !(self.is_sym("..") && self.on_line()) {
            return Ok(from);
        }
        let span = self.eat_sym("..")?;
        if self.is_sym("=") || self.is_sym(".") {
            return fail_help(&self.peek().span, "a range ends before its last number", "0..n + 1 holds n");
        }
        let to = self.bin(0)?;
        if self.is_sym("..") {
            return fail(&self.peek().span, "a range is between two numbers");
        }
        holding(span, ExprKind::Range { from: Box::new(from), to: Box::new(to) })
    }

    fn bin(&mut self, min: u8) -> Result<Expr> {
        let first = self.unary()?;
        self.bin_on(first, min)
    }

    fn bin_on(&mut self, mut left: Expr, min: u8) -> Result<Expr> {
        loop {
            let op = self.peek().clone();
            if matches!(&op.kind, TokKind::Kw(k) if k == "is") && COMPARED >= min {
                self.i += 1;
                left = self.is_shape(left, op.span)?;
                continue;
            }
            // `caller in project.members as owner`: whether a row of a relation ties the person to the row.
            if matches!(&op.kind, TokKind::Kw(k) if k == "in") && COMPARED >= min {
                self.i += 1;
                let right = self.bin(COMPARED + 1)?;
                let ExprKind::Field { a: row, name: relation, .. } = right.kind else {
                    let help = format!(
                        "{}.has({}) asks a list, a set, or a map; caller in project.members asks a relation",
                        asked_of(&right),
                        show_expr(&left)
                    );
                    return fail_help(&op.span, "in asks for a relation of a row", help);
                };
                let mut roles = None;
                if self.is_kw("as") {
                    self.eat_kw("as")?;
                    roles = Some(if self.is_sym("(") {
                        self.eat_sym("(")?;
                        let said = self.listed(")", Parser::qname)?;
                        self.eat_sym(")")?;
                        said
                    } else {
                        vec![self.qname()?]
                    });
                }
                let kind = ExprKind::Related { who: Box::new(left), row, relation, roles, rows: None, by: None };
                left = holding(op.span, kind)?;
                continue;
            }
            // Two `>` side by side shift bits; apart, or in a kind, each is its own.
            let shifts = op.kind == TokKind::Sym(">".into())
                && self.sym_at(1, ">")
                && self.peek_at(1).span.line == op.span.line
                && self.peek_at(1).span.col == op.span.col + 1;
            let text = match &op.kind {
                _ if shifts => ">>".to_string(),
                TokKind::Sym(s) | TokKind::Kw(s) => s.clone(),
                _ => String::new(),
            };
            let Some(p) = prec(&text).filter(|p| *p >= min) else { break };
            // `-3` on a line of its own reads as a value and would be taken from the line before.
            if text == "-" && self.starts_line_touching() {
                if self.case_value {
                    break;
                }
                return fail_help(
                    &op.span,
                    "a line that starts with a minus goes on from the line before",
                    "write a space after it to go on, `- 3`, or parentheses for a value of its own, `(-3)`",
                );
            }
            // `n--` ends its line, and is no `n - -m` of the line after.
            if text == "-" && self.sym_at(1, "-") && self.on_line_at(1) && (self.sym_at(2, "}") || !self.on_line_at(2))
            {
                return fail_help(
                    &op.span,
                    "-- goes on with nothing on its line",
                    "a var is written again whole, n = n - 1, and a shared value too, n <- n - 1",
                );
            }
            // `|x| x + 1` on a line of its own is a function, and `| x` goes on from the line before.
            if text == "|" && self.starts_line_touching() {
                break;
            }
            self.i += if shifts { 2 } else { 1 };
            let right = self.bin(p + 1)?;
            left = holding(op.span, ExprKind::Binop { op: text, a: Box::new(left), b: Box::new(right) })?;
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        // What a `not` turns is all that is compared after it: `not place is Start`.
        if self.is_kw("not") {
            let span = self.eat_kw("not")?;
            let a = self.enter(|parser| parser.bin(COMPARED))?;
            return holding(span, ExprKind::Unop { op: Unop::Not, a: Box::new(a) });
        }
        if self.is_sym("-") || self.is_sym("~") {
            let op = if self.is_sym("-") { Unop::Neg } else { Unop::Bits };
            let span = self.peek().span.clone();
            self.i += 1;
            let a = self.enter(Parser::unary)?;
            return holding(span, ExprKind::Unop { op, a: Box::new(a) });
        }
        if self.is_kw("preview") {
            let span = self.eat_kw("preview")?;
            let name = self.qname()?;
            let args = if self.is_sym("(") { self.args()? } else { Vec::new() };
            return holding(span, ExprKind::Preview { name, args });
        }
        // `refusal name` is why the window's last call of an effect was refused, and `refusal name(id)` its last call that
        // was given this first.
        if self.is_id("refusal") && self.is_id_tok(1) && self.on_line_at(1) {
            let span = self.peek().span.clone();
            self.i += 1;
            let (name, args) = self.call_named()?;
            return holding(span, ExprKind::Refusal { name, args, err: false });
        }
        // `pending name` asks whether a call of an effect is on its way, and `pending name(id)` one that was given this
        // first.
        if self.is_kw("pending") {
            let span = self.eat_kw("pending")?;
            let (name, args) = self.call_named()?;
            return holding(span, ExprKind::Pending { name, args });
        }
        if self.is_kw("forgotten") {
            let span = self.eat_kw("forgotten")?;
            return holding(span, ExprKind::Forgotten(Box::new(self.enter(Parser::unary)?)));
        }
        if self.is_kw("declassify") {
            let span = self.eat_kw("declassify")?;
            self.eat_sym("(")?;
            let expr = self.expr()?;
            // `declassify(total, 10)`: how many rows it counts at least.
            let rows = if self.is_sym(",") && !self.sym_at(1, ")") {
                self.eat_sym(",")?;
                let rows = self.bound(Self::eat_num)?;
                let value = rows.value;
                self.declassify_rows.push((span.clone(), rows));
                Some(value)
            } else {
                None
            };
            self.last_comma()?;
            self.eat_sym(")")?;
            return holding(span, ExprKind::Declassify { expr: Box::new(expr), rows });
        }
        if self.is_kw("if") {
            return self.if_expr();
        }
        if self.is_kw("match") {
            return self.match_expr();
        }
        self.postfix()
    }

    // `|x| x + 1`, `|a: Int, b| { ... }`, `|(id, qty)| qty > 0`: a function, whose body goes as far as an expression does.
    fn lambda(&mut self) -> Result<Expr> {
        let span = self.eat_sym("|")?;
        if self.is_sym("|") {
            return fail_help(&span, "a function is given one value or more", "|x| x + 1");
        }
        let (mut params, mut named): (Vec<ast::LambdaParam>, Vec<(String, Vec<PartName>)>) = (Vec::new(), Vec::new());
        loop {
            let at = self.peek().span.clone();
            let Binder { name, shape, parts } = self.binder()?;
            let own = parts.iter().map(|one| &one.name).chain(shape.is_none().then_some(&name));
            let given = |name: &String| {
                params.iter().any(|one| one.name == *name)
                    || named.iter().any(|(_, all)| all.iter().any(|one| one.name == *name))
            };
            if let Some(twice) = own.filter(|name| *name != NO_NAME).find(|name| given(name)) {
                return fail(&at, format!("{twice} is named twice"));
            }
            let ty = if self.is_sym(":") {
                self.eat_sym(":")?;
                Some(self.ty()?)
            } else {
                None
            };
            params.push(ast::LambdaParam { name: name.clone(), shape, ty, span: at });
            named.push((name, parts));
            if !self.is_sym(",") {
                break;
            }
            self.eat_sym(",")?;
        }
        self.eat_sym("|")?;
        let mut body = if self.is_sym("{") { self.value_block()? } else { self.expr()? };
        for (whole, parts) in &named {
            unpack(&mut body, whole, parts)?;
        }
        holding(span, ExprKind::Lambda(Box::new(ast::Lambda { params, body })))
    }

    // Whether a function starts here as another language writes one, `{ x in x + 1 }`, or `{ x -> x + 1 }`.
    fn is_closure(&self) -> bool {
        self.is_sym("{") && self.is_id_tok(1) && (self.kw_at(2, "in") || self.sym_at(2, "->"))
    }

    fn between_bars<T>(at: &Span) -> Result<T> {
        fail_help(at, "a function is written with what it is given between bars", "|x| x + 1")
    }

    // The places of a tuple the token after a dot names: `0`, or the two of `0.1`.
    fn places(&self) -> Option<Vec<String>> {
        match &self.peek().kind {
            TokKind::Num(n) => Some(vec![n.to_string()]),
            TokKind::Literal(literal) if literal.form == Form::Point => {
                Some(literal.text.split('.').map(str::to_string).collect())
            }
            _ => None,
        }
    }

    #[allow(clippy::too_many_lines)]
    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.primary()?;
        loop {
            // `xs.map { x in x + 1 }`, and `map(xs) { x in x + 1 }`.
            if let ExprKind::Field { name, .. } | ExprKind::Method { name, .. } | ExprKind::Call { name, .. } = &e.kind
                && Each::of(name).is_some()
                && self.is_closure()
                && self.on_line()
                && !self.no_record
            {
                return Parser::between_bars(&self.peek().span);
            }
            // A `(` or a `[` on a line of its own starts a value, a tuple or a map, and does not go on from this one.
            if self.is_sym("(") && self.on_line() {
                if let ExprKind::Index { a, i } = &e.kind
                    && let (ExprKind::Name(name), ExprKind::Name(kind)) = (&a.kind, &i.kind)
                    && kind.starts_with(|first: char| first.is_ascii_uppercase())
                {
                    return fail_help(
                        &i.span,
                        format!("a call does not say the kinds that {name} takes"),
                        format!("{name}(...): what it is given says them, and so does the kind asked for where it is"),
                    );
                }
                let ExprKind::Name(name) = &e.kind else { return fail(&e.span, "only a name can be called") };
                let name = name.clone();
                let args = self.args()?;
                if foreign::function(&name) && self.is_sym("{") && self.on_line() {
                    return Parser::between_bars(&e.span);
                }
                let (as_, in_) = self.caller()?;
                e = holding(e.span, ExprKind::Call { name, args, as_, in_: in_.map(Box::new) })?;
                continue;
            }
            if self.is_sym(".") {
                self.eat_sym(".")?;
                let at = self.peek().span.clone();
                // `pair.0` is what a tuple holds at a place, and `pair.0.1`, whose places read as one number, of it.
                if let Some(places) = self.places() {
                    self.i += 1;
                    for name in places {
                        e = holding(e.span.clone(), field(e, name, at.clone()))?;
                    }
                    continue;
                }
                let name = self.eat_field()?;
                // `db.query[Product](...)` names the kind of the rows a query gives, and `crm.get[Order](...)` the
                // kind a service's answer is read as.
                let kind =
                    if ["query", "one", "get", "post", "ask", "read"].contains(&name.as_str()) && self.is_sym("[") {
                        self.query_kind()?.map(Box::new)
                    } else {
                        None
                    };
                if self.is_sym("(") && self.on_line() {
                    let args = self.args()?;
                    let (as_, in_) = self.caller()?;
                    // `helper.ask(prompt) for support`: what the call sends a person's data for, on the line of the call.
                    let mut purpose = None;
                    if self.is_kw("for") && self.on_line() && self.is_id_tok(1) {
                        if self.kw_at(2, "in") {
                            let help = "a for starts a line of its own";
                            return fail_help(&self.peek().span, "expected the end of the line, found for", help);
                        }
                        self.eat_kw("for")?;
                        let span = self.peek().span.clone();
                        purpose = Some(Box::new(CallPurpose { name: self.eat_id()?, span }));
                    }
                    let span = e.span.clone();
                    let in_ = in_.map(Box::new);
                    e = holding(
                        span,
                        ExprKind::Method {
                            recv: Box::new(e),
                            name,
                            args,
                            kind,
                            reads: None,
                            as_,
                            in_,
                            purpose,
                            of_text: false,
                        },
                    )?;
                } else if let Some(kind) = kind {
                    return fail_help(
                        &at,
                        format!("{name}[{}] is a query, and is called with its SQL", kind.name),
                        format!("{name}[{}](\"select ...\")", kind.name),
                    );
                } else if name == "epoch" && matches!(&e.kind, ExprKind::Name(kind) if kind == "Time") {
                    // `Time.epoch`, the start of 1970, which the milliseconds of a Time are counted from.
                    e = plain(e.span, ExprKind::Number(Value::Time(0)));
                } else {
                    e = holding(e.span.clone(), field(e, name, at))?;
                }
                continue;
            }
            if self.is_sym("[") && self.on_line() {
                self.eat_sym("[")?;
                let i = self.expr()?;
                self.eat_sym("]")?;
                e = holding(e.span.clone(), ExprKind::Index { a: Box::new(e), i: Box::new(i) })?;
                continue;
            }
            // `place(order)?`: what it holds, or the end of the pure or the effect. `a ?? b` and `a ? b : c`, of other
            // languages, are not one, and `Int.parse(text)? eur` is an amount.
            if self.is_sym("?") && self.on_line() {
                // `rows[0]?[1]` reads what is held at a place, as `rows[0]?.name` reads a field of it.
                if self.currency_at(1).is_none() && !self.reads_held() && self.starts_value(1) {
                    let reason = "a value follows a ? on its line";
                    if self.is_other_if() || self.sym_at(-1, "?") {
                        return fail(&self.peek().span, reason);
                    }
                    return fail_help(&self.peek().span, reason, STARTS_A_LINE);
                }
                // Who makes a call is said with the call, and the `?` asks of what it gave.
                if self.kw_at(1, "as")
                    && self.on_line_at(1)
                    && let TokKind::Id(who) = &self.peek_at(2).kind
                    && let ExprKind::Call { as_: as_ @ None, .. } = &mut e.kind
                {
                    *as_ = Some(As::Window(who.clone()));
                    let help = format!("{}?", show_expr(&e));
                    return fail_help(&self.peek_at(1).span, "an as stands with the call, before the ?", help);
                }
                let span = self.eat_sym("?")?;
                e = holding(span, ExprKind::Try(Box::new(e)))?;
                continue;
            }
            // On the line of the value's last token, as `5 eur` is on its amount's: a value written over lines has its
            // currency after its end.
            if let Some(word) = self.currency_at(0) {
                let cur = word.to_uppercase();
                let span = self.peek().span.clone();
                self.i += 1;
                e = holding(span, ExprKind::Currency { a: Box::new(e), cur })?;
                continue;
            }
            break;
        }
        Ok(e)
    }

    // `Order { qty: 1 }`, and `Order { ..order, qty: 1 }`, whose other fields are those of `order`: a value that is no
    // name, nor a field of one, is worked out once, on a line before.
    fn record_value(&mut self) -> Result<Expr> {
        let span = self.peek().span.clone();
        let name = self.qname()?;
        self.eat_sym("{")?;
        let (mut from, mut fields) = (None, Vec::new());
        while !self.is_sym("}") {
            if self.is_sym(",") {
                self.i += 1;
                continue;
            }
            let at = self.peek().span.clone();
            if self.is_sym("..") {
                self.i += 1;
                let dots = self.is_sym(".");
                self.i += usize::from(dots);
                let of = self.expr()?;
                let example = format!("{name} {{ ..{}, total: 3 }}", show_expr(&of));
                // `...order`, as JavaScript writes it, is read as `..order`, and said with its fix.
                if dots {
                    let reason = "what a record is written from follows two dots";
                    let mut slip = CompileError::new(at.clone(), reason).help(example.clone());
                    slip.replace =
                        vec![Replace::Text { span: at.clone(), old: "...".into(), text: "..".into(), short: None }];
                    self.slips.push(slip);
                }
                if from.is_some() || !fields.is_empty() {
                    return fail_help(&at, "what a record is written from is said once, before its fields", example);
                }
                from = Some((at, of));
                continue;
            }
            fields.push(self.field_value()?);
        }
        self.eat_sym("}")?;
        let Some((at, of)) = from else {
            return holding(span, ExprKind::Record { name, fields, from: None });
        };
        if fields.is_empty() {
            let of = show_expr(&of);
            return fail_help(&at, format!("{name} {{ ..{of} }} is {of}, with no field changed"), of);
        }
        let held = dotted(&of).is_none().then(|| held_name(&show_expr(&of), 0));
        let Some(held) = held else {
            return holding(span, ExprKind::Record { name, fields, from: Some(Box::new(of)) });
        };
        let from = Some(Box::new(plain(of.span.clone(), ExprKind::Name(held.clone()))));
        let made = holding(span.clone(), ExprKind::Record { name, fields, from })?;
        let line = stmt(of.span.clone(), StmtKind::Let { name: held, shape: None, ty: None, expr: of });
        holding(span.clone(), ExprKind::Block(vec![line, stmt(span, StmtKind::Result(made))]))
    }

    // `total: 3`, a field of a record written.
    fn field_value(&mut self) -> Result<FieldValue> {
        let at = self.peek().span.clone();
        let name = self.eat_field()?;
        if !self.is_sym(":") {
            return fail_help(
                &self.peek().span,
                format!("expected : and the value of {name}, found {}", Parser::desc(self.peek())),
                format!("{name}: {name}"),
            );
        }
        self.eat_sym(":")?;
        Ok(FieldValue { name, value: self.expr()?, at: Some(at), copied: false })
    }

    // What a record that is a line's value is written from, `rows[id] <- Order { ..blank(), id: id }`, is a line of its
    // own, so the value is the record.
    fn from_apart(expr: &mut Expr, body: &mut Vec<Stmt>) {
        if let ExprKind::Block(lines) = &mut expr.kind
            && let [line, Stmt { kind: StmtKind::Result(made), .. }] = lines.as_mut_slice()
            && matches!((&line.kind, &made.kind), (StmtKind::Let { name, .. }, ExprKind::Record { .. }) if is_held(name))
        {
            let made = std::mem::replace(made, plain(expr.span.clone(), ExprKind::None));
            body.push(lines.remove(0));
            *expr = made;
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        let t = self.peek().clone();
        match &t.kind {
            TokKind::Num(n) => return self.whole(t.span, *n),
            TokKind::Literal(literal) => return self.literal(t.span, literal),
            TokKind::Str { .. } => return self.text_expr(),
            TokKind::Pattern(written) => {
                self.i += 1;
                return Ok(plain(t.span, ExprKind::Pattern(written.clone())));
            }
            TokKind::Kw(word) if word == "history" && self.of_a_request() => {
                self.i += 4;
                let asked = self.qname()?;
                let asked = self.request(&asked)?;
                self.i += usize::from(self.is_sym(","));
                self.eat_sym(")")?;
                return holding(t.span, ExprKind::Asked(Box::new(asked)));
            }
            TokKind::Kw(word) => {
                if let Some(kind) = match word.as_str() {
                    "true" | "false" => Some(ExprKind::Bool(word == "true")),
                    "anyone" | "history" | "presence" => Some(ExprKind::Name(word.clone())),
                    "none" => Some(ExprKind::None),
                    _ => None,
                } {
                    self.i += 1;
                    return Ok(plain(t.span, kind));
                }
                if word == "some" {
                    let span = self.eat_kw("some")?;
                    self.eat_sym("(")?;
                    let value = self.expr()?;
                    self.eat_sym(")")?;
                    return holding(span, ExprKind::Some(Box::new(value)));
                }
            }
            _ => {}
        }
        if self.starts_item() {
            return fail(&t.span, format!("expected an expression, found {}", Parser::desc(&t)));
        }
        let is_id = matches!(t.kind, TokKind::Id(_));
        let dots = if is_id { self.dotted_ahead() } else { 1 };
        if is_id
            && self.word_at(dots - 1).is_some_and(starts_upper)
            && self.sym_at(dots, "{")
            && !self.no_record
            && self.starts_record(dots - 1)
        {
            return self.record_value();
        }
        match &t.kind {
            // `lambda x: x + 1`.
            TokKind::Id(name) if foreign::function(name) && self.is_id_tok(1) && self.on_line_at(1) => {
                Parser::between_bars(&t.span)
            }
            TokKind::Sym(_) if self.is_closure() => Parser::between_bars(&t.span),
            TokKind::Id(name) => {
                self.i += 1;
                Ok(plain(t.span, ExprKind::Name(name.clone())))
            }
            TokKind::Sym(s) if s == "[" => self.bracketed(Parser::list_or_map),
            TokKind::Sym(s) if s == "(" => self.between_parentheses(),
            TokKind::Kw(k) if LINES.contains(&k.as_str()) => fail_help(
                &t.span,
                format!("{k} starts a line, and a value goes here"),
                "a pure, a function, a branch of an if, and a case of a match hold lines between their braces: if a { let b = 1  b + 1 } else { 2 }",
            ),
            // `{ id: 1, total: 3 }`, and `{ ..order, total: 3 }`.
            TokKind::Sym(s) if s == "{" && (self.sym_at(1, "..") || self.is_id_tok(1) && self.sym_at(2, ":")) => {
                fail_help(
                    &t.span,
                    "a record is written with its name",
                    "Order { id: id, total: 3 }, or Order { ..order, total: 3 } of one with a field changed",
                )
            }
            _ => fail(&t.span, format!("expected an expression, found {}", Parser::desc(&t))),
        }
    }

    // The currency an amount ends with, on its line: a word on the next starts what follows.
    fn currency(&self) -> Option<String> {
        let word = self.currency_at(0)?;
        (!self.sym_at(1, ".") && !self.sym_at(1, "{")).then(|| word.to_string())
    }

    // `3`, `120 eur`, and `10.min`, a Duration.
    fn whole(&mut self, span: Span, n: i64) -> Result<Expr> {
        self.i += 1;
        if let Some(word) = self.currency() {
            self.i += 1;
            return Ok(plain(span, ExprKind::Money { cents: n, cur: word.to_uppercase() }));
        }
        if self.is_sym(".")
            && let Some(unit) = self.word_at(1)
            && let Some(ms) = unit_ms(unit)
        {
            let Some(ms) = n.checked_mul(ms) else {
                return fail(&span, format!("{n}.{unit} is longer than a Duration holds"));
            };
            self.i += 2;
            return Ok(plain(span, ExprKind::Number(Value::Duration(ms))));
        }
        Ok(plain(span, ExprKind::Int(i128::from(n))))
    }

    // `1.5`, and a whole number that no Int holds.
    fn literal(&mut self, span: Span, literal: &ast::Literal) -> Result<Expr> {
        self.i += 1;
        match (self.currency(), &literal.form) {
            (None, _) => Ok(plain(span, ExprKind::Literal(literal.clone()))),
            (Some(_), Form::Whole) => {
                fail(&span, format!("{} is larger than an amount holds, {}", literal.text, i64::MAX))
            }
            (Some(word), _) => fail_help(
                &span,
                "an amount is written in the smallest unit of its currency, a whole number",
                format!("1050 {word} is 10.50 of it"),
            ),
        }
    }

    // `[1, 2]`, `["tea": 250]`, and `[:]`, a map of nothing.
    fn list_or_map(&mut self) -> Result<Expr> {
        let span = self.eat_sym("[")?;
        if self.is_sym(":") {
            self.eat_sym(":")?;
            self.eat_sym("]")?;
            return Ok(plain(span, ExprKind::Entries(Vec::new())));
        }
        let mut items = Vec::new();
        if !self.is_sym("]") {
            let first = self.expr()?;
            if self.is_sym(":") {
                return self.entries(span, first);
            }
            items = self.listed_after(vec![first], "]", Parser::expr)?;
        }
        self.eat_sym("]")?;
        holding(span, ExprKind::List(items))
    }

    // `(a + b)`, and `(1, "tea")`: two values or more are a tuple.
    fn between_parentheses(&mut self) -> Result<Expr> {
        let span = self.eat_sym("(")?;
        let first = self.bracketed(Parser::expr)?;
        if !self.is_sym(",") {
            self.eat_sym(")")?;
            return Ok(first);
        }
        let items = self.listed_after(vec![first], ")", |p| p.bracketed(Parser::expr))?;
        self.eat_sym(")")?;
        self.no_tuple_of_one(items.len(), &span, || show_expr(&items[0]))?;
        holding(span, ExprKind::Tuple(items))
    }

    // The entries of a map from the `:` of the first, whose key was read, to the end of the map.
    fn entries(&mut self, span: Span, first: Expr) -> Result<Expr> {
        self.eat_sym(":")?;
        let first = (first, self.expr()?);
        let entries = self.listed_after(vec![first], "]", |p| {
            let key = p.expr()?;
            p.eat_sym(":")?;
            Ok((key, p.expr()?))
        })?;
        self.eat_sym("]")?;
        holding(span, ExprKind::Entries(entries))
    }

    // Whether the token n ahead starts a value on the line of the one before it.
    fn starts_value(&self, n: isize) -> bool {
        self.on_line_at(n)
            && match &self.peek_at(n).kind {
                TokKind::Num(_) | TokKind::Literal(_) | TokKind::Str { .. } | TokKind::Pattern(_) | TokKind::Id(_) => {
                    !self.is_id_at(n, "where") && !self.is_id_at(n, "limit") && !self.is_id_at(n, "key")
                }
                TokKind::Kw(k) => ["none", "some", "true", "false"].contains(&k.as_str()),
                TokKind::Sym(s) => s == "(" || s == "[",
                TokKind::Eof => false,
            }
    }

    // Whether the `?` here is of an `a ? b : c`, whose `:` comes on its line.
    fn is_other_if(&self) -> bool {
        let mut deep = 0;
        for n in 1.. {
            let TokKind::Sym(sign) = &self.peek_at(n).kind else {
                if self.peek_at(n).kind == TokKind::Eof || !self.on_line_at(n) {
                    return false;
                }
                continue;
            };
            match sign.as_str() {
                _ if !self.on_line_at(n) => return false,
                "(" | "[" | "{" => deep += 1,
                ")" | "]" | "}" if deep == 0 => return false,
                ")" | "]" | "}" => deep -= 1,
                ":" if deep == 0 => return true,
                _ => {}
            }
        }
        unreachable!("the text ends")
    }

    // Whether the `?` here is of `rows[0]?[1]`, which reads what is held at a place: the bracket touches it.
    fn reads_held(&self) -> bool {
        let (at, next) = (&self.peek().span, &self.peek_at(1).span);
        self.sym_at(1, "[") && next.line == at.line && next.col == at.col + 1 && !self.is_other_if()
    }

    // The currency the token at `n` is after a value on its line, `eur`, and no name that starts what follows.
    fn currency_at(&self, n: isize) -> Option<&str> {
        self.word_at(n).filter(|word| {
            three_letters(word)
                && !NOT_CURRENCIES.contains(word)
                && self.on_line_at(n)
                && !(self.sym_at(n + 1, "(") && self.on_line_at(n + 1))
                && !["=", "<-"].iter().any(|s| self.sym_at(n + 1, s))
        })
    }

    // Whether an `if` or a `match` that starts a line goes on as a value does: an operator follows, on its line or at the
    // start of the next.
    fn goes_on(&self) -> bool {
        match &self.peek().kind {
            TokKind::Sym(s) if s == ".." => self.on_line(),
            TokKind::Sym(s) if s == "|" => !self.starts_line_touching(),
            TokKind::Sym(s) if s == "-" => !(self.case_value && self.starts_line_touching()),
            TokKind::Sym(s) | TokKind::Kw(s) => prec(s).is_some() || s == "is" || s == "in",
            _ => false,
        }
    }

    // Whether what stands here starts a line and touches what follows: the `-` of `-3`, and the first `|` of `|x| x`.
    fn starts_line_touching(&self) -> bool {
        let (at, next) = (&self.peek().span, &self.peek_at(1).span);
        !self.on_line() && next.line == at.line && next.col == at.col + 1
    }

    // Whether what was just read goes on as an expression: an operator, a field, an index, or a method follows.
    fn continues_expr(&self) -> bool {
        match &self.peek().kind {
            TokKind::Sym(s) if s == "[" => self.on_line(),
            TokKind::Sym(s) => {
                ["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "==", "!=", "<", ">", "<=", ">=", ".", "?"]
                    .contains(&s.as_str())
            }
            TokKind::Kw(k) => k == "and" || k == "or" || k == "is",
            _ => false,
        }
    }

    // What follows `is`: a shape, or some on the same line with `|` between two, `found is Paid | Sent(_)`. One that a
    // question asks is that question, and any other the conditions that a case of a `match` is written as.
    fn is_shape(&mut self, a: Expr, span: Span) -> Result<Expr> {
        let brace = self.dotted_ahead();
        if self.is_id_tok(0)
            && self.word_at(brace - 1).is_some_and(starts_upper)
            && self.sym_at(brace, "{")
            && self.is_id_tok(brace + 1)
            && (self.sym_at(brace + 2, ":") || self.sym_at(brace + 2, ","))
        {
            let shape = self.shape_one()?;
            return fail_help(
                &shape.span,
                "what is asks of a record is between parentheses, as a brace after is opens a block",
                format!("{} is {}", show_expr(&a), show_asked_shape(&shape)),
            );
        }
        if self.is_kw("not") {
            let not = self.eat_kw("not")?;
            let shape = self.shape_open()?;
            let help = format!("not {} is {}", show_expr(&a), show_asked_shape(&shape));
            return fail_help(&not, "expected a shape, found not", help);
        }
        let mut shape = self.shape_open()?;
        if self.is_sym("|") && self.on_line() {
            let mut all = vec![shape];
            while self.is_sym("|") && self.on_line() {
                self.eat_sym("|")?;
                all.push(self.shape_open()?);
            }
            shape = ast::Shape { span: all[0].span.clone(), kind: ast::ShapeKind::Either(all) };
        }
        named_once(&shape, &mut HashSet::new())?;
        if let ast::ShapeKind::Value(value) = &shape.kind {
            let (of, shown) = (show_expr(&a), show_expr(value));
            let (what, help) = if let ExprKind::Pattern(_) = value.kind {
                ("a pattern", format!("{of}.matches({shown})"))
            } else {
                ("a value", format!("{of} == {shown}"))
            };
            return fail_help(&shape.span, format!("is asks for a shape, and {shown} is {what}"), help);
        }
        if shape.asks().is_none() {
            let shown = show_shape(&shape);
            let help = match &shape.kind {
                ast::ShapeKind::Any => "take it out".to_string(),
                ast::ShapeKind::Name(name) => format!("{} == {name}, or let {name} = {}", show_expr(&a), show_expr(&a)),
                _ => format!("let {shown} = {}", show_expr(&a)),
            };
            return fail_help(&shape.span, format!("{shown} takes whatever is there, and asks nothing"), help);
        }
        if let Some(pattern) = one_question(&shape) {
            return holding(span, ExprKind::Is { a: Box::new(a), pattern });
        }
        let Matched { of, held, at } = matched(a);
        let mut asks = Vec::new();
        asked(&shape, &at, &mut 0, &mut asks)?;
        let pattern = Pattern::Shape(Box::new(ast::Asks { held, shape, conditions: asks.len() }));
        asks.insert(0, holding(span, ExprKind::Is { a: Box::new(of), pattern })?);
        Ok(joined(asks, "and")?.expect("a shape that asks something"))
    }

    // What a model's or a service's secret says after its address: that it keeps nothing of what it is sent, or the
    // path where a service deletes a person, how long it is waited for, and the header by which it knows a post that is
    // sent again.
    fn outside_clauses(&mut self, name: &str, model_kind: bool) -> Result<OutsideClauses> {
        let mut said = OutsideClauses::default();
        let word = if model_kind { "model" } else { "http" };
        if self.is_id("keeps") && self.on_line() {
            self.i += 1;
            if !self.is_id("nothing") {
                return fail_help(
                    &self.peek().span,
                    "a model or a service keeps nothing of what it is sent, or the program does not say it",
                    format!("secret {name} = {word}(...) keeps nothing"),
                );
            }
            self.i += 1;
            said.keeps_nothing = true;
        } else if self.is_kw("forget") && self.on_line() {
            // `forget "/people/{id}"`: the path of the service where a person is deleted, the person's Id in it.
            let at = self.eat_kw("forget")?;
            if model_kind {
                return fail_help(
                    &at,
                    "a model forgets nothing on request: it is sent a person's data only if it keeps nothing",
                    format!("secret {name} = model(...) keeps nothing"),
                );
            }
            let t = self.peek().clone();
            let TokKind::Str { parts, .. } = &t.kind else { return fail(&t.span, "expected a string") };
            self.i += 1;
            let holes = parts.iter().filter(|part| matches!(part, StrPart::Hole { .. })).count();
            let path: String = parts
                .iter()
                .map(|part| match part {
                    StrPart::Hole { src, .. } => format!("{{{}}}", js_trim(src)),
                    StrPart::Lit(s) => s.clone(),
                })
                .collect();
            if !path.starts_with('/') || holes != 1 || path.split("{id}").count() != 2 || path.contains(['?', '#']) {
                return fail_help(
                    &at,
                    "the path where a service deletes a person starts with / and holds {id} once, where the person's Id goes",
                    format!("secret {name} = http(...) forget \"/people/{{id}}\""),
                );
            }
            said.forget_path = Some(path);
        }
        // `waits 30.s`: how long the model or the service is waited for.
        if self.is_id("waits") && self.on_line() {
            self.i += 1;
            said.waits = Some(self.bound(|p| p.duration().map(crate::bounds::whole_ms))?);
        }
        if self.is_id("once") && self.on_line() {
            said.once_by = Some(self.once_by(name, model_kind)?);
        }
        if self.on_line() && (self.is_id("keeps") || self.is_kw("forget") || self.is_id("waits")) {
            let once = if model_kind { "" } else { " once by \"Idempotency-Key\"" };
            return fail_help(
                &self.peek().span,
                "what a secret says after its address is said once, and in one order",
                format!("secret {name} = {word}(...) keeps nothing waits 30.s{once}"),
            );
        }
        Ok(said)
    }

    // `once by "Idempotency-Key"`: the header of HTTP a post carries its key in.
    fn once_by(&mut self, name: &str, model_kind: bool) -> Result<String> {
        let at = self.peek().span.clone();
        self.i += 1;
        if model_kind {
            return fail_help(
                &at,
                "asking a model again changes nothing there, and only a service says once by",
                format!("secret {name} = model(...)"),
            );
        }
        let example = format!("secret {name} = http(...) once by \"Idempotency-Key\"");
        if !self.is_id("by") {
            return fail_help(&self.peek().span, "a service does once what is posted by the key of a header", example);
        }
        self.i += 1;
        let header = self.eat_str()?;
        // Those that say who asks, what is sent, and how: the client writes them itself.
        let own =
            ["authorization", "connection", "content-length", "content-type", "cookie", "host", "transfer-encoding"];
        let named = (1..=64).contains(&header.len())
            && header.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && !own.iter().any(|name| header.eq_ignore_ascii_case(name));
        if !named {
            return fail_help(&at, format!("{} is not a header of HTTP a key is sent in", quoted(&header)), example);
        }
        Ok(header)
    }

    // A number a program writes as a bound, read by `read`, with where it is and how it is written: its tokens, a
    // number and a unit after a dot, as a program writes them.
    fn bound(&mut self, read: impl FnOnce(&mut Parser) -> Result<i64>) -> Result<ast::Bound> {
        let (from, span) = (self.i, self.peek().span.clone());
        let value = read(self)?;
        let written = self.toks[from..self.i]
            .iter()
            .map(|tok| match (&tok.written, &tok.kind) {
                (Some(written), _) => written.to_string(),
                (None, TokKind::Num(n)) => n.to_string(),
                (None, TokKind::Id(word) | TokKind::Kw(word) | TokKind::Sym(word)) => word.clone(),
                _ => String::new(),
            })
            .collect();
        Ok(ast::Bound { value, span, written })
    }

    // A size, `256.kib`, in bytes.
    fn size(&mut self) -> Result<i64> {
        let n = self.eat_num()?;
        self.eat_sym(".")?;
        let at = self.peek().span.clone();
        let unit = self.eat_id()?;
        let shift = match unit.as_str() {
            "kib" => 10,
            "mib" => 20,
            _ => return fail_help(&at, format!("unknown size {unit}"), "a size is written in kib or mib, 256.kib"),
        };
        match n.checked_mul(1 << shift) {
            Some(bytes) => Ok(bytes),
            None => fail(&at, format!("{n}.{unit} is too large")),
        }
    }

    // When a message is due after `after`, or what a test goes on `at`: a length of time that is written, or, in
    // parentheses, a value.
    fn wait(&mut self, word: &str) -> Result<super::ast::Wait> {
        if self.is_sym("(") {
            self.eat_sym("(")?;
            let wait = self.expr()?;
            self.eat_sym(")")?;
            return Ok(super::ast::Wait::Worked(wait));
        }
        if let TokKind::Id(name) = &self.peek().kind {
            return fail_help(
                &self.peek().span,
                "a time that is worked out is written in parentheses",
                format!("{word} ({name}) ..."),
            );
        }
        Ok(super::ast::Wait::Ms(self.duration()?))
    }

    // A duration, `5.min`, in milliseconds, worked out as JavaScript's numbers are.
    fn duration(&mut self) -> Result<f64> {
        const FORM: &str = "a whole number and its unit, 10.min";
        if !matches!(self.peek().kind, TokKind::Num(_) | TokKind::Literal(_)) {
            return fail_help(&self.peek().span, "a length of time is written here, and not worked out", FORM);
        }
        let n = self.eat_num()?;
        if !self.is_sym(".") {
            return fail_help(&self.peek().span, format!("{n} has no unit"), FORM);
        }
        self.eat_sym(".")?;
        let at = self.peek().span.clone();
        let unit = self.eat_id()?;
        let Some(ms) = unit_ms(&unit) else {
            let units = UNITS.map(|(unit, _)| unit).join(", ");
            // `5.mins` and `1.h` are a unit written longer, or shorter.
            let near = UNITS.iter().rev().find(|(one, _)| one.starts_with(&unit) || unit.starts_with(one));
            let help = near.map_or_else(
                || format!("the units are {units}"),
                |(many, _)| {
                    let one = many.strip_suffix('s').filter(|one| n == 1 && unit_ms(one).is_some());
                    format!("{n}.{}; the units are {units}", one.unwrap_or(many))
                },
            );
            return fail_help(&at, format!("unknown duration {unit}"), help);
        };
        #[allow(clippy::cast_precision_loss)]
        Ok(n as f64 * ms as f64)
    }
}

// The name a path calls, `orders.place`.
fn path_name(path: &Path) -> String {
    let mut name = path.root.clone();
    for step in &path.steps {
        name.push('.');
        if let Step::Field { name: field, .. } = step {
            name.push_str(field);
        }
    }
    name
}

/// Whether a character is space as JavaScript's `\s` and `trim` take it.
#[must_use]
pub fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// A text without the space JavaScript's `trim` takes away at its ends.
#[must_use]
pub fn js_trim(text: &str) -> &str {
    text.trim_matches(js_space)
}
