//! An expression written back as a program writes it, so it reads back as the same expression: for a failed
//! `expect`, for `skelpy map`, and for the move of a screen to a view. Parentheses are put where an operand is itself an
//! operation, so what is shown reads as it is evaluated.

use super::ast::{
    After, CallRef, Case, Else, Expr, ExprKind, FUNCTION, KindParam, NO_NAME, Named, Param, Part, Path, Pattern, SType,
    Shape, ShapeKind, Signature, Step, Stmt, StmtKind, TUPLE, Tag, Unop, Wait, copied_from,
};
use super::lexer::prec;
use crate::bounds::whole_ms;
use crate::text::own_name;
use crate::value::Value;
use crate::value::time::write_duration;
use std::fmt::Write as _;

// How tightly what is written as this expression binds: an operator by its own, a word before a value and an `if` as a
// sign does, and a name, a call, or a value between brackets the most.
fn binds(expr: &Expr) -> u8 {
    match &expr.kind {
        ExprKind::Lambda(_) | ExprKind::Range { .. } => 0,
        ExprKind::Binop { op, .. } => match conditions(expr) {
            Some(all) if all.len() == 1 => IS,
            _ => prec(op).unwrap_or(0),
        },
        ExprKind::Is { .. } | ExprKind::Related { .. } => IS,
        ExprKind::Unop { .. }
        | ExprKind::If { .. }
        | ExprKind::Match(_)
        | ExprKind::Preview { .. }
        | ExprKind::Forgotten(_)
        | ExprKind::Pending(_)
        | ExprKind::Refusal(_) => SIGN,
        ExprKind::Int(n) if *n < 0 => SIGN,
        ExprKind::Number(n) if n.show().starts_with('-') => SIGN,
        ExprKind::Money { cents, .. } if *cents < 0 => SIGN,
        ExprKind::Some(value) if expr.lifted().is_some() => binds(value),
        _ => VALUE,
    }
}

// How tightly `is` binds, and a sign, tighter than any operator, and what a field, an index, or a method is read of.
const IS: u8 = 3;
const SIGN: u8 = 10;
const VALUE: u8 = 11;

// What an `and` joins, when it has an `is` that the parser wrote as many conditions: that `is` alone stands for them, as
// the program writes it.
fn conditions(expr: &Expr) -> Option<Vec<&Expr>> {
    fn joined<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
        match &e.kind {
            ExprKind::Binop { op, a, b } if op == "and" => {
                joined(a, out);
                joined(b, out);
            }
            _ => out.push(e),
        }
    }
    let asks = |e: &Expr| match &e.kind {
        ExprKind::Is { pattern: Pattern::Shape(asks), .. } => asks.conditions,
        _ => 0,
    };
    let mut all = Vec::new();
    joined(expr, &mut all);
    if all.iter().all(|one| asks(one) == 0) {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(one) = all.get(at) {
        out.push(*one);
        at += 1 + asks(one);
    }
    Some(out)
}

// An operand, in parentheses when it binds less tightly than its place asks: an operator's own on its left, and more on
// its right, since the operators group to the left.
fn operand(expr: &Expr, least: u8, written: bool) -> String {
    let shown = show(expr, written);
    if binds(expr) < least { format!("({shown})") } else { shown }
}

fn all(exprs: &[Expr], written: bool) -> String {
    exprs.iter().map(|expr| show(expr, written)).collect::<Vec<_>>().join(", ")
}

/// A text as JavaScript's `JSON.stringify` writes it; the marker of a name declared again (`AGAIN`) is escaped as
/// `\ue000`, so no text a program wrote is read as such a name.
#[must_use]
pub fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ch if u32::from(ch) < 0x20 || ch == AGAIN => {
                let _ = write!(out, "\\u{:04x}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// What marks a name a local was bound again under, after the name the program wrote and before a number: `total`, the
/// marker, and `1` (`check/fresh.rs`). It is a character of Unicode's private use, which no name can hold and which
/// every text shown here escapes, so a text a program wrote, `"5'11"`, is never read as a name declared again. A name
/// made for a copy (`check/expand.rs`) has the marker twice before its number, so it is none of those.
pub const AGAIN: char = '\u{e000}';

/// A name as the program wrote it: `total` of the name `total` was bound again under.
#[must_use]
pub fn written_name(name: &str) -> &str {
    name.split_once(AGAIN).map_or(name, |(written, _)| written)
}

/// A name as it was before the checker told it apart from one bound before it in the same declaration: a name that holds
/// a value a program writes (`held_name`) is kept.
#[must_use]
pub fn before_again(name: &str) -> &str {
    let (before, count) = name.rsplit_once(AGAIN).unwrap_or((name, "0"));
    if count.starts_with('0') { name } else { before.strip_suffix(AGAIN).unwrap_or(before) }
}

/// A name that stands for a value a program writes, as a mistake says it: the text of the value, marked as a local bound
/// again is, so it is no name a program gives. `times` tells two of one text apart.
#[must_use]
pub fn held_name(shown: &str, times: usize) -> String {
    format!("{}{AGAIN}0{times}", as_written(shown))
}

/// Whether a name is one `held_name` made: the count of a local bound again never starts with 0.
#[must_use]
pub fn is_held(name: &str) -> bool {
    name.split_once(AGAIN).is_some_and(|(_, count)| count.starts_with('0'))
}

/// Whether a name is the text of the shape a program wrote in its place, `(a, b)` or `Order { id, total }`, which no
/// name that a program gives is.
#[must_use]
pub fn is_shape(name: &str) -> bool {
    !is_held(name) && (name.starts_with('(') || written_name(name).ends_with('}'))
}

// What the text of a shape says at a step in it, `b` at 1 of `(a, b)`, and at `total` of `Order { id, total: b }`.
fn part_of<'t>(shape: &'t str, step: &str) -> Option<&'t str> {
    let (inside, is_tuple) = match shape.strip_prefix('(') {
        Some(rest) => (rest.strip_suffix(')')?, true),
        None => (shape.split_once(" { ")?.1.strip_suffix(" }")?, false),
    };
    let mut depth = 0;
    let mut parts = inside.split(|c| {
        depth += i32::from(matches!(c, '(' | '{')) - i32::from(matches!(c, ')' | '}'));
        c == ',' && depth == 0
    });
    if is_tuple {
        return parts.nth(step.parse().ok()?).map(str::trim_start);
    }
    parts.map(str::trim_start).find_map(|part| match part.split_once(": ") {
        Some((field, of)) => (field == step).then_some(of),
        None => (part == step).then_some(part),
    })
}

// What the text of the shape that names a whole says where a chain of fields of it ends.
fn part_at<'e>(of: &'e Expr, step: &str) -> Option<&'e str> {
    let of = match &of.kind {
        ExprKind::Name(whole) if is_shape(whole) => written_name(whole),
        ExprKind::Field { a, name, .. } => part_at(a, name)?,
        _ => return None,
    };
    part_of(of, step)
}

// The name a part of a shape was given, `b` of `(a, b).1`: a program reads the part by it.
fn place_name<'e>(of: &'e Expr, step: &str) -> Option<&'e str> {
    part_at(of, step).filter(|part| !part.contains(['(', '{']) && *part != NO_NAME)
}

/// Whether a line gives a part of a shape its name, as each name of `let (a, b) = pair` is after the whole.
#[must_use]
pub fn names_a_place(line: &Stmt) -> bool {
    let StmtKind::Let { expr, .. } = &line.kind else { return false };
    matches!(&expr.kind, ExprKind::Field { a, name, .. } if place_name(a, name).is_some())
}

/// A text with each name a local was bound again under said as the program wrote it, the marker and the number after
/// it taken away. A text a program wrote is shown with the marker escaped (`quoted`), so it is said as it is.
#[must_use]
pub fn as_written(text: &str) -> String {
    if !text.contains(AGAIN) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == AGAIN {
            while chars.peek().is_some_and(char::is_ascii_digit) {
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// An expression as the program wrote it, each local bound again under the name the program gave it, for a person to
/// read; `show_expr` keeps them apart, for what compares expressions.
#[must_use]
pub fn show_written(expr: &Expr) -> String {
    show(expr, true)
}

/// An expression as a program writes it, each name as the checker holds it.
#[must_use]
pub fn show_expr(expr: &Expr) -> String {
    show(expr, false)
}

// An expression as a program writes it: each name as the checker holds it, or as the program wrote it.
#[allow(clippy::too_many_lines)]
fn show(expr: &Expr, written: bool) -> String {
    let name = |name: &str| if written { written_name(name).to_string() } else { name.to_string() };
    let show_expr = |expr: &Expr| show(expr, written);
    let operand = |expr: &Expr, least: u8| operand(expr, least, written);
    let all = |exprs: &[Expr]| all(exprs, written);
    let named = |word: &str, held: &str| {
        if held.is_empty() { word.to_string() } else { format!("{word}({})", name(held)) }
    };
    match &expr.kind {
        ExprKind::Name(n) => name(n),
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Literal(n) => n.text.clone(),
        ExprKind::Number(Value::Duration(ms)) => write_duration(*ms),
        ExprKind::Number(Value::Time(0)) => "Time.epoch".to_string(),
        ExprKind::Number(n) => n.show(),
        ExprKind::Text(s) => quoted(s),
        ExprKind::Interp(parts) => {
            let inner: String = parts
                .iter()
                .map(|part| match part {
                    Part::Lit(s) => s.chars().fold(String::new(), |mut out, c| {
                        if matches!(c, '"' | '\\' | '{' | '}') {
                            out.push('\\');
                        }
                        match c {
                            AGAIN => {
                                let _ = write!(out, "\\u{:04x}", u32::from(c));
                            }
                            '\n' => out.push_str("\\n"),
                            c => out.push(c),
                        }
                        out
                    }),
                    Part::Expr(e) => format!("{{{}}}", show_expr(e)),
                })
                .collect();
            format!("\"{inner}\"")
        }
        ExprKind::Bool(v) => v.to_string(),
        ExprKind::Money { cents, cur } => format!("{cents} {}", cur.to_lowercase()),
        ExprKind::Unop { op, a } => {
            let sign = match op {
                Unop::Not => "not ",
                Unop::Neg => "-",
                Unop::Bits => "~",
            };
            format!("{sign}{}", operand(a, SIGN))
        }
        ExprKind::Binop { .. } if let Some(all) = conditions(expr) => {
            all.iter().map(|one| operand(one, IS)).collect::<Vec<_>>().join(" and ")
        }
        ExprKind::Binop { op, a, b } => {
            let mine = prec(op).unwrap_or(0);
            format!("{} {op} {}", operand(a, mine), operand(b, mine + 1))
        }
        ExprKind::Field { a, name, .. } => match place_name(a, name).filter(|_| written) {
            Some(name) => name.to_string(),
            None => format!("{}.{name}", operand(a, VALUE)),
        },
        ExprKind::Index { a, i } => format!("{}[{}]", operand(a, VALUE), show_expr(i)),
        ExprKind::Call { name: called, args, as_, in_ } => {
            let by = as_.as_ref().map_or_else(String::new, |who| {
                format!(" as {who}{}", in_.as_ref().map_or_else(String::new, |org| format!(" in {}", show_expr(org))))
            });
            // A pure of an interface that a method is, `x.area()`, starts where its value does.
            match (called.split_once(AGAIN).and_then(|(called, _)| called.rsplit_once('.')), args.as_slice()) {
                (Some((_, method)), [of, rest @ ..]) if written && of.span == expr.span => {
                    format!("{}.{method}({}){by}", operand(of, VALUE), all(rest))
                }
                _ => format!("{}({}){by}", name(called), all(args)),
            }
        }
        ExprKind::Preview { name, args } => format!("preview {name}({})", all(args)),
        ExprKind::Method { recv, name, args, kind, purpose, .. } => format!(
            "{}.{name}{}({}){}",
            operand(recv, VALUE),
            kind.as_ref().map_or_else(String::new, |kind| format!("[{}]", kind.name)),
            all(args),
            purpose.as_ref().map_or_else(String::new, |purpose| format!(" for {}", purpose.name))
        ),
        ExprKind::Is { a, pattern } => {
            let asked = match pattern {
                Pattern::Some(held) => named("some", held),
                Pattern::Ok(held) => named("ok", held),
                Pattern::Err(held) => named("err", held),
                Pattern::Held(held) => name(held),
                Pattern::Shape(asks) => after_is(&asks.shape, written),
                Pattern::Tag(name, held) if held.is_empty() => name.clone(),
                Pattern::Tag(name, held) => {
                    let held: Vec<&str> =
                        held.iter().map(|held| if held.is_empty() { NO_NAME } else { held }).collect();
                    format!("{name}({})", held.join(", "))
                }
                Pattern::None => "none".to_string(),
            };
            format!("{} is {asked}", operand(a, IS))
        }
        ExprKind::List(xs) => format!("[{}]", all(xs)),
        ExprKind::Tuple(xs) => format!("({})", all(xs)),
        ExprKind::Entries(entries) if entries.is_empty() => "[:]".to_string(),
        ExprKind::Entries(entries) => format!(
            "[{}]",
            entries
                .iter()
                .map(|(key, value)| format!("{}: {}", show_expr(key), show_expr(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ExprKind::None => "none".to_string(),
        ExprKind::Some(value) if expr.lifted().is_some() => show_expr(value),
        ExprKind::Some(value) => format!("some({})", show_expr(value)),
        ExprKind::Ok(value) => format!("ok({})", show_expr(value)),
        ExprKind::Tag { name, args } => format!("{name}({})", all(args)),
        ExprKind::Err(value) => format!("err({})", show_expr(value)),
        ExprKind::Try(value) => format!("{}?", operand(value, VALUE)),
        ExprKind::Match(one) => {
            let cases = cases_of(&one.cases, &one.body).into_iter().map(|(shape, guard, value)| {
                let guard = guard.map_or_else(String::new, |guard| format!(" if {}", show_expr(guard)));
                let value = if let ExprKind::Block(_) = value.kind { braced(value, written) } else { show_expr(value) };
                format!("{}{guard} -> {value}", shown_shape(shape, written))
            });
            format!("match {} {{ {} }}", show_expr(&one.of), cases.collect::<Vec<_>>().join(", "))
        }
        // Only a `match` holds one, and shows its cases.
        ExprKind::Unmatched => "unmatched".to_string(),
        ExprKind::Record { name, fields, from } => {
            let from = from.as_deref().or_else(|| copied_from(fields)).map(|of| format!("..{}", show_expr(of)));
            let said = fields.iter().filter(|field| !field.copied);
            let said = said.map(|field| format!("{}: {}", field.name, show_expr(&field.value)));
            format!("{name} {{ {} }}", from.into_iter().chain(said).collect::<Vec<_>>().join(", "))
        }
        ExprKind::If { cond, then, els } => {
            format!("if {} {} else {}", show_expr(cond), braced(then, written), braced(els, written))
        }
        ExprKind::Block(lines) => apart(lines).map_or_else(|| braced(expr, written), show_expr),
        ExprKind::Lambda(it) => {
            let params = it.params.iter().map(|param| match &param.ty {
                Some(ty) => format!("{}: {}", name(&param.name), show_type(ty)),
                None => name(&param.name),
            });
            let body = match &it.body.kind {
                ExprKind::Block(_) => braced(&it.body, written),
                _ => show_expr(&it.body),
            };
            format!("|{}| {body}", params.collect::<Vec<_>>().join(", "))
        }
        ExprKind::Apply { of, args } => format!("{}({})", operand(of, VALUE), all(args)),
        ExprKind::Range { from, to } => format!("{}..{}", operand(from, 1), operand(to, 1)),
        // As the parser reads it: in parentheses, which it always takes.
        ExprKind::Declassify { expr, rows: None } => format!("declassify({})", show_expr(expr)),
        ExprKind::Declassify { expr, rows: Some(rows) } => format!("declassify({}, {rows})", show_expr(expr)),
        ExprKind::Forgotten(subject) => format!("forgotten {}", operand(subject, SIGN)),
        ExprKind::Related { who, row, relation, roles, .. } => {
            let roles = roles.as_ref().map_or_else(String::new, |roles| {
                if roles.len() == 1 { format!(" as {}", roles[0]) } else { format!(" as ({})", roles.join(", ")) }
            });
            let relation = own_name(relation);
            format!("{} in {}.{relation}{roles}", operand(who, 3), operand(row, VALUE))
        }
        ExprKind::Currency { a, cur } => format!("{} {}", operand(a, VALUE), cur.to_lowercase()),
        ExprKind::Fold { list, init, acc, item, body, .. } => {
            format!(
                "fold({}, {}) {{ {}, {} in {}",
                show_expr(list),
                show_expr(init),
                name(acc),
                name(item),
                to_end(body, "", written)
            )
        }
        ExprKind::Map { list, item, body, agg, init, by, where_, .. } => {
            let mut args = show_expr(list);
            // The zero the checker gives a sum that says no start is at the place of the sum, and no program wrote it.
            if let Some(init) = init.as_deref().filter(|init| init.span != expr.span) {
                args = format!("{args}, {}", show_expr(init));
            }
            format!(
                "{}({args}) {{ {} in {}{}",
                agg.map_or("map", |agg| agg.name()),
                name(item),
                to_end(
                    body,
                    &where_.as_ref().map_or_else(String::new, |cond| format!("where {}", show_expr(cond))),
                    written
                ),
                by.as_ref().map_or_else(String::new, |by| format!(" by {by}"))
            )
        }
        ExprKind::Pending(name) => format!("pending {name}"),
        ExprKind::Refusal(name) => format!("refusal {name}"),
        ExprKind::Offline => "offline".to_string(),
        ExprKind::Rows { flow, args, .. } => format!("{}({})", name(flow), all(args)),
        ExprKind::Phrase { key, args, .. } => {
            if args.is_empty() {
                format!("t.{key}")
            } else {
                format!("t.{key}({})", all(args))
            }
        }
    }
}

// The record that lines are, whose first holds what it is written from under a name that shows it: `Order { ..blank(),
// total: 3 }`.
fn apart(lines: &[Stmt]) -> Option<&Expr> {
    match lines {
        [Stmt { kind: StmtKind::Let { name, .. }, .. }, Stmt { kind: StmtKind::Result(made), .. }] if is_held(name) => {
            matches!(made.kind, ExprKind::Record { .. }).then_some(made)
        }
        _ => None,
    }
}

// What a pure, a function, or a branch gives, between its braces: a value on their line, and the lines of a block each
// on its own.
fn braced(value: &Expr, written: bool) -> String {
    match &value.kind {
        ExprKind::Block(lines) if apart(lines).is_none() => format!("{{\n{}\n}}", inside(lines, written)),
        _ => format!("{{ {} }}", show(value, written)),
    }
}

// A value on a line after others, where one that starts with a minus would go on from the line before.
fn next_value(value: &Expr, written: bool) -> String {
    let shown = show(value, written);
    if shown.starts_with('-') { format!("({shown})") } else { shown }
}

// What a `map` or a `fold` does with each, to the brace that ends it, with what comes before that.
fn to_end(body: &Expr, before: &str, written: bool) -> String {
    match &body.kind {
        ExprKind::Block(lines) if before.is_empty() => format!("\n{}\n}}", inside(lines, written)),
        ExprKind::Block(lines) => format!("\n{}\n  {}\n}}", inside(lines, written), before.replace('\n', "\n  ")),
        _ if before.is_empty() => format!("{} }}", show(body, written)),
        _ => format!("{} {before} }}", show(body, written)),
    }
}

// Lines, each two spaces in.
fn inside(lines: &[Stmt], written: bool) -> String {
    let shown = shown_lines(lines, written);
    shown.iter().map(|line| format!("  {}", line.replace('\n', "\n  "))).collect::<Vec<_>>().join("\n")
}

/// The lines of an effect as the program wrote them, each with the lines it holds after it, two spaces in.
#[must_use]
pub fn show_lines(lines: &[Stmt]) -> Vec<String> {
    shown_lines(lines, true).iter().flat_map(|line| line.lines()).map(str::to_string).collect()
}

// The lines of a block that gives a value, or of an effect, as a program writes them.
fn shown_lines(lines: &[Stmt], written: bool) -> Vec<String> {
    let name = |name: &str| if written { written_name(name).to_string() } else { name.to_string() };
    let value = |e: &Expr| show(e, written);
    let block = |lines: &[Stmt]| {
        if lines.is_empty() { "{}".to_string() } else { format!("{{\n{}\n}}", inside(lines, written)) }
    };
    let mut out = Vec::new();
    // What a `match` that goes on over lines matches, under the name that holds it.
    let mut held: Option<(&str, &Expr)> = None;
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        at += 1;
        out.push(match &line.kind {
            StmtKind::Let { name, expr, .. } if is_held(name) => match lines.get(at).map(|next| &next.kind) {
                // The call of an effect that a line gives the result of.
                Some(StmtKind::Result(Expr { kind: ExprKind::Name(given), .. })) if given == name => {
                    at += 1;
                    value(expr)
                }
                // `check(order)?` on a line that goes on.
                next if matches!(expr.kind, ExprKind::Try(_)) && !matches!(next, Some(StmtKind::Cases { .. })) => {
                    value(expr)
                }
                _ => {
                    held = Some((name, expr));
                    continue;
                }
            },
            StmtKind::Cases { of, cases, goes_on } => {
                let of = match (&of.kind, held) {
                    (ExprKind::Name(name), Some((under, value))) if name == under => value,
                    _ => of,
                };
                if *goes_on && let [(shape, _, then), (_, _, els)] = line_cases(cases, &lines[at..])[..] {
                    out.push(format!("let {} = {} else {}", shown_shape(shape, written), value(of), block(els)));
                    out.extend(shown_lines(then, written));
                    break;
                }
                let shown = line_cases(cases, &lines[at..]).into_iter().map(|(shape, guard, then)| {
                    let guard = guard.map_or_else(String::new, |guard| format!(" if {}", value(guard)));
                    format!("  {}{guard} -> {}", shown_shape(shape, written), block(then).replace('\n', "\n  "))
                });
                let shown = format!("match {} {{\n{}\n}}", value(of), shown.collect::<Vec<_>>().join("\n"));
                // The `if`s of its cases are one line, or those of a case that takes anything, which end the block.
                at = if cases.first().is_some_and(|case| case.shape.asks_nothing() && !case.guarded) {
                    lines.len()
                } else {
                    at + 1
                };
                shown
            }
            // The names of a tuple are written with it.
            StmtKind::Let { .. } if written && names_a_place(line) => continue,
            StmtKind::Let { name: held, ty, expr, .. } => {
                format!("let {}{} = {}", name(held), show_said(ty.as_ref()), value(expr))
            }
            StmtKind::Var { name: held, ty, expr } => {
                format!("var {}{} = {}", name(held), show_said(ty.as_ref()), value(expr))
            }
            StmtKind::Assign { name: held, expr } => format!("{} = {}", name(held), value(expr)),
            StmtKind::If { cond, then, els } if els.is_empty() => format!("if {} {}", value(cond), block(then)),
            StmtKind::If { cond, then, els } => format!("if {} {} else {}", value(cond), block(then), block(els)),
            StmtKind::Each { item, list, body, .. } => format!("for {} in {} {}", name(item), value(list), block(body)),
            StmtKind::While { cond, body } => format!("while {} {}", value(cond), block(body)),
            StmtKind::Return(expr) => format!("return {}", value(expr)),
            StmtKind::Break => "break".to_string(),
            StmtKind::Continue => "continue".to_string(),
            StmtKind::Result(expr) if out.is_empty() => value(expr),
            StmtKind::Result(expr) => next_value(expr, written),
            StmtKind::Allow(expr) => format!("allow {}", value(expr)),
            StmtKind::For { item, list, limit, body, .. } => {
                format!("for {} in {} limit {limit} {}", name(item), value(list), block(body))
            }
            StmtKind::Write { path, expr } => format!("{} <- {}", path_shown(path, written), value(expr)),
            StmtKind::Drop(path) => format!("drop {}", path_shown(path, written)),
            StmtKind::Call { name, args, in_, .. } => {
                format!("{name}({}){}", all(args, written), shown_in(in_.as_ref(), written))
            }
            StmtKind::Reject(why) => format!("reject {}", value(why)),
            StmtKind::Forget(who) => format!("forget {}", value(who)),
            StmtKind::After(after) => shown_after(after, written),
            StmtKind::Stop { name, args } => format!("stop {name}({})", all(args, written)),
            // No other line is one of a block that gives a value, or of an effect.
            _ => continue,
        });
    }
    out
}

// The organisation a call or a message runs in, as it is written after it.
fn shown_in(in_: Option<&Expr>, written: bool) -> String {
    in_.map_or_else(String::new, |org| format!(" in {}", show(org, written)))
}

fn shown_after(after: &After, written: bool) -> String {
    let After { wait, name, args, in_, key, exec: _, then, compensate } = after;
    let wait = match wait {
        Wait::Ms(ms) => write_duration(whole_ms(*ms)),
        Wait::Worked(wait) => format!("({})", show(wait, written)),
    };
    let call = |word: &str, call: &CallRef| format!(" {word} {}({})", call.name, all(&call.args, written));
    format!(
        "after {wait} {name}({}){}{}{}{}",
        all(args, written),
        shown_in(in_.as_ref(), written),
        key.as_ref().map_or_else(String::new, |key| format!(" key {}", show(key, written))),
        then.as_ref().map_or_else(String::new, |then| call("then", then)),
        match compensate {
            None => String::new(),
            Some(Else::Nothing) => " else nothing".into(),
            Some(Else::Call(undo)) => call("else", undo),
        }
    )
}

/// The cases of a `match` over lines, each with its `if` and its lines, read back of the `if`s that follow it.
#[must_use]
pub fn line_cases<'e>(cases: &'e [Case], after: &'e [Stmt]) -> Vec<(&'e Shape, Option<&'e Expr>, &'e [Stmt])> {
    let mut out = Vec::new();
    let mut rest = after;
    for case in cases {
        let free = case.shape.asks_nothing();
        if free && !case.guarded {
            out.push((&case.shape, None, rest));
            break;
        }
        let Some(StmtKind::If { cond, then, els }) = rest.first().map(|line| &line.kind) else { break };
        out.push((&case.shape, guard_of(case, cond), then));
        rest = els;
    }
    out
}

// The `if` of a case, of the condition the parser wrote it as.
fn guard_of<'e>(case: &Case, cond: &'e Expr) -> Option<&'e Expr> {
    match &cond.kind {
        _ if !case.guarded => None,
        ExprKind::Binop { b, .. } if !case.shape.asks_nothing() => Some(b),
        _ => Some(cond),
    }
}

// The cases of a `match`, each with its `if` and its value, read back of the `if`s the parser wrote them as.
fn cases_of<'e>(cases: &'e [Case], body: &'e Expr) -> Vec<(&'e Shape, Option<&'e Expr>, &'e Expr)> {
    let mut out = Vec::new();
    let mut rest = body.lifted().unwrap_or(body);
    for case in cases {
        let free = case.shape.asks_nothing();
        match &rest.kind {
            _ if free && !case.guarded => {
                out.push((&case.shape, None, rest));
                break;
            }
            ExprKind::If { cond, then, els } => {
                out.push((&case.shape, guard_of(case, cond), &**then));
                rest = els.lifted().unwrap_or(els);
            }
            _ => break,
        }
    }
    out
}

/// What a case takes, as a program writes it.
#[must_use]
pub fn show_shape(shape: &Shape) -> String {
    shown_shape(shape, false)
}

/// A shape as it is written after `is`, where the braces of a record would open a block.
#[must_use]
pub fn show_asked_shape(shape: &Shape) -> String {
    after_is(shape, false)
}

fn after_is(shape: &Shape, written: bool) -> String {
    let shown = shown_shape(shape, written);
    if matches!(shape.kind, ShapeKind::Record(..)) { format!("({shown})") } else { shown }
}

/// What a case takes, each name as the program wrote it.
#[must_use]
pub fn show_shape_written(shape: &Shape) -> String {
    shown_shape(shape, true)
}

fn shown_shape(shape: &Shape, written: bool) -> String {
    let all = |shapes: &[Shape], between: &str| {
        shapes.iter().map(|shape| shown_shape(shape, written)).collect::<Vec<_>>().join(between)
    };
    match &shape.kind {
        ShapeKind::Any => "_".to_string(),
        ShapeKind::Name(name) if written => written_name(name).to_string(),
        ShapeKind::Name(name) => name.clone(),
        ShapeKind::Tag(name, held) if held.is_empty() => name.clone(),
        ShapeKind::Tag(name, held) => format!("{name}({})", all(held, ", ")),
        ShapeKind::None => "none".to_string(),
        ShapeKind::Some(of) => format!("some({})", shown_shape(of, written)),
        ShapeKind::Ok(of) => format!("ok({})", shown_shape(of, written)),
        ShapeKind::Err(of) => format!("err({})", shown_shape(of, written)),
        ShapeKind::Value(value) => show(value, written),
        ShapeKind::Tuple(shapes) => format!("({})", all(shapes, ", ")),
        ShapeKind::Either(shapes) => all(shapes, " | "),
        ShapeKind::Record(name, fields) => {
            let fields = fields.iter().map(|(field, shape)| match &shape.kind {
                ShapeKind::Name(name) if written_name(name) == field => field.clone(),
                _ => format!("{field}: {}", shown_shape(shape, written)),
            });
            format!("{name} {{ {} }}", fields.collect::<Vec<_>>().join(", "))
        }
    }
}

/// A path as it is written: `notes[id].text`, each name as the checker holds it.
#[must_use]
pub fn show_path(path: &Path) -> String {
    path_shown(path, false)
}

/// A path as the program wrote it, for a person to read.
#[must_use]
pub fn show_path_written(path: &Path) -> String {
    path_shown(path, true)
}

fn path_shown(path: &Path, written: bool) -> String {
    path.steps.iter().fold(path.root.clone(), |out, step| match step {
        Step::Field { name, .. } => format!("{out}.{name}"),
        Step::Index(i) => format!("{out}[{}]", show(i, written)),
    })
}

/// The kind that a line which makes a name says after it, `: Int`, and nothing when it says none.
#[must_use]
pub fn show_said(ty: Option<&SType>) -> String {
    ty.map_or_else(String::new, |ty| format!(": {}", show_type(ty)))
}

/// A kind as it is written: `Option[Id]`.
#[must_use]
pub fn show_type(ty: &SType) -> String {
    if ty.args.is_empty() {
        return ty.taken().unwrap_or(&ty.name).to_string();
    }
    if ty.name == FUNCTION
        && let Some((gives, given)) = ty.args.split_last()
    {
        let given = given.iter().map(show_type).collect::<Vec<_>>().join(", ");
        return format!("pure({given}) -> {}", show_type(gives));
    }
    let args = ty.args.iter().map(show_type).collect::<Vec<_>>().join(", ");
    if ty.name == TUPLE { format!("({args})") } else { format!("{}[{args}]", ty.name) }
}

/// Names as a list says them, `id, total`.
#[must_use]
pub fn show_names(all: &[Named]) -> String {
    all.iter().map(|one| one.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// The kinds a declaration takes, by their names, after its own, `[T]`; nothing of one that takes none.
#[must_use]
pub fn show_kinds(kinds: &[KindParam]) -> String {
    in_brackets(kinds, |kind| kind.name.clone())
}

/// The kinds a declaration takes as it writes them, each with what it asks for, `[T: Shape]`.
#[must_use]
pub fn show_asked(kinds: &[KindParam]) -> String {
    in_brackets(kinds, show_kind)
}

fn in_brackets(kinds: &[KindParam], one: impl Fn(&KindParam) -> String) -> String {
    if kinds.is_empty() {
        return String::new();
    }
    format!("[{}]", kinds.iter().map(one).collect::<Vec<_>>().join(", "))
}

/// A kind that a declaration takes, with what it asks for, `T: Shape + Ordered`.
#[must_use]
pub fn show_kind(kind: &KindParam) -> String {
    let asks = kind.asks.iter().map(|one| one.name.as_str()).collect::<Vec<_>>().join(" + ");
    if asks.is_empty() { kind.name.clone() } else { format!("{}: {asks}", kind.name) }
}

/// A pure as an interface asks for it, `pure scaled(self, by: Float) -> Self`.
#[must_use]
pub fn show_signature(one: &Signature) -> String {
    let rest = one.params.iter().skip(1).map(show_param);
    let params = std::iter::once("self".to_string()).chain(rest).collect::<Vec<_>>().join(", ");
    format!("pure {}({params}) -> {}", one.name, show_type(&one.ret))
}

/// How many values a tag holds, as a mistake says it: `nothing`, `one value`, `2 values`.
#[must_use]
pub fn show_many(holds: usize) -> String {
    match holds {
        0 => "nothing".into(),
        1 => "one value".into(),
        _ => format!("{holds} values"),
    }
}

/// A tag as its enum writes it, `Rect(Float, Float)`, and `Dot` of one that holds nothing.
#[must_use]
pub fn show_tag(tag: &Tag) -> String {
    if tag.holds.is_empty() {
        return tag.name.clone();
    }
    format!("{}({})", tag.name, tag.holds.iter().map(show_type).collect::<Vec<_>>().join(", "))
}

/// A parameter as it is written: `secret db: Secret`, `personal name of who: Text`.
#[must_use]
pub fn show_param(param: &Param) -> String {
    let written = written_name(&param.name);
    let name = param
        .personal
        .as_ref()
        .map_or_else(|| written.to_string(), |of| format!("personal {written} of {}", written_name(of)));
    format!("{}{name}: {}", if param.secret { "secret " } else { "" }, show_type(&param.ty))
}

/// A duration as a person reads it: in years or days when it is a whole number of them, else in milliseconds.
#[must_use]
pub fn show_duration(ms: f64) -> String {
    const DAY: f64 = 86_400_000.0;
    let say = |n: f64, unit: &str| {
        let shown = crate::value::json::js_number(n);
        let plural = if shown == "1" { "" } else { "s" };
        format!("{shown} {unit}{plural}")
    };
    if ms % (365.0 * DAY) == 0.0 {
        return say(ms / (365.0 * DAY), "year");
    }
    if ms % DAY == 0.0 {
        return say(ms / DAY, "day");
    }
    format!("{} ms", crate::value::json::js_number(ms))
}

#[cfg(test)]
mod tests {
    use super::{AGAIN, as_written, quoted, show_expr, show_written, written_name};
    use crate::syntax::parser::parse_expr_at;

    #[test]
    fn a_name_declared_again_is_said_as_written() {
        let a = AGAIN;
        assert_eq!(as_written(&format!("total{a}2 is Int, found Text")), "total is Int, found Text");
        assert_eq!(as_written("a text 'quoted' and it's 3"), "a text 'quoted' and it's 3");
        assert_eq!(as_written(&format!("x{a}1 + y{a}12")), "x + y");
        assert_eq!(written_name(&format!("total{a}3")), "total");
        assert_eq!(written_name("total"), "total");
    }

    #[test]
    fn a_text_the_program_wrote_keeps_what_it_holds_also_the_marker_itself() {
        let a = AGAIN;
        assert_eq!(as_written(&format!("x{a}1 == \"5'11\"")), "x == \"5'11\"");
        let held = quoted(&format!("item{a}2"));
        assert_eq!(held, "\"item\\ue0002\"");
        assert_eq!(as_written(&held), held);
    }

    #[test]
    fn an_expression_is_shown_with_its_names_as_written_and_its_texts_as_they_are() {
        let a = AGAIN;
        let source = "most(total) == \"5'11\" and sum(xs) { x in x } > 0";
        let mut expr = parse_expr_at(source, &crate::errors::Span::default()).expect("it parses");
        crate::check::walk::walk_expr_mut(&mut expr, &mut |e| {
            if let crate::syntax::ast::ExprKind::Name(name) | crate::syntax::ast::ExprKind::Call { name, .. } =
                &mut e.kind
                && (name == "total" || name == "most")
            {
                name.push(a);
                name.push('1');
            }
            if let crate::syntax::ast::ExprKind::Map { item, .. } = &mut e.kind {
                item.push(a);
                item.push('4');
            }
        });
        assert_eq!(show_written(&expr), "most(total) == \"5'11\" and sum(xs) { x in x } > 0");
        assert!(show_expr(&expr).contains(&format!("most{a}1(total{a}1)")));
    }

    // The names of what a tuple holds are lines that read its places, and a program that names them wrote none of those.
    #[test]
    fn what_a_tuple_holds_is_shown_by_the_names_the_program_gave_it() {
        for source in [
            "sum(xs) { (x, y) in x + y }",
            "sum(xs) { (x, _) in x.0 }",
            "xs.any(|(x, y): (Int, Int), z| x > z)",
            "if a { let (x, y) = pair\n x + y } else { pair.0 }",
            "if a { for (x, y) in xs { if x > y { return x } }\n 1 } else { 2 }",
            "if a { let ((x, _), Order { id, lines: (y, z) }) = pair\n x + y + z + id } else { pair.0 }",
            "sum(xs) { Order { total, state: s } in total where s is Paid }",
            "fold(xs, (0, 1)) { (a, b), shop.Order { qty } in (a + qty, b) }",
            "a and x is Paid | Sent(_) and b",
            "Order { ..order, total: 3 }",
            "[shop.Order { ..page.first, total: 3 }, Order { ..f(x), id: 1, note: none }]",
            "sum(xs) { x in Order { ..Order { ..x[0], a: 1 }, b: 2 }.c }",
            "not (x.y is (1, some(n)) and n > 2) or f(x) is (Order { state: Paid, total })",
        ] {
            let expr = parse_expr_at(source, &crate::errors::Span::default()).expect("it parses");
            let shown: String = show_written(&expr).split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(shown, source.replace('\n', ""));
        }
    }
}
