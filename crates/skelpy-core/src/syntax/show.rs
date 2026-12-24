//! An expression written back as a program writes it, so it reads back as the same expression: for a failed
//! `expect`, for `skelpy map`, and for the move of a screen to a view. Parentheses are put where an operand is itself an
//! operation, so what is shown reads as it is evaluated.

use super::ast::{Case, Expr, ExprKind, Param, Part, Path, Pattern, SType, Shape, ShapeKind, Step, TUPLE, Unop};
use super::lexer::prec;
use crate::value::Value;
use crate::value::time::write_duration;
use std::fmt::Write as _;

// An operand of an operator, in parentheses when it binds less tightly: on the right, when it binds as tightly too,
// since the operators group to the left. An operand of a field, an index, or a method is an operation in parentheses.
fn operand(expr: &Expr, around: Option<u8>, right: bool, written: bool) -> String {
    let shown = show(expr, written);
    let ExprKind::Binop { op, .. } = &expr.kind else { return shown };
    let mine = prec(op).unwrap_or(0);
    let tighter = around.is_none_or(|around| mine < around || (right && mine == around));
    if tighter { format!("({shown})") } else { shown }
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
/// every text shown here escapes, so a text a program wrote, `"5'11"`, is never read as a name declared again.
pub const AGAIN: char = '\u{e000}';

/// A name as the program wrote it: `total` of the name `total` was bound again under.
#[must_use]
pub fn written_name(name: &str) -> &str {
    name.split_once(AGAIN).map_or(name, |(written, _)| written)
}

/// A name that stands for a value a program writes, as a mistake says it: the text of the value, marked as a local bound
/// again is, so it is no name a program gives. `times` tells two of one text apart.
#[must_use]
pub fn held_name(shown: &str, times: usize) -> String {
    format!("{shown}{AGAIN}0{times}")
}

/// Whether a name is one `held_name` made: the count of a local bound again never starts with 0.
#[must_use]
pub fn is_held(name: &str) -> bool {
    name.split_once(AGAIN).is_some_and(|(_, count)| count.starts_with('0'))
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
    let operand = |expr: &Expr, around: Option<u8>, right: bool| operand(expr, around, right, written);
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
                        if c == AGAIN {
                            let _ = write!(out, "\\u{:04x}", u32::from(c));
                        } else {
                            out.push(c);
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
            format!("{sign}{}", operand(a, None, false))
        }
        ExprKind::Binop { op, a, b } => {
            let mine = prec(op).unwrap_or(0);
            format!("{} {op} {}", operand(a, Some(mine), false), operand(b, Some(mine), true))
        }
        ExprKind::Field { a, name, .. } => format!("{}.{name}", operand(a, None, false)),
        ExprKind::Index { a, i } => format!("{}[{}]", operand(a, None, false), show_expr(i)),
        ExprKind::Call { name, args, as_, in_ } => {
            let by = as_.as_ref().map_or_else(String::new, |who| {
                format!(" as {who}{}", in_.as_ref().map_or_else(String::new, |org| format!(" in {}", show_expr(org))))
            });
            format!("{name}({}){by}", all(args))
        }
        ExprKind::Preview { name, args } => format!("preview {name}({})", all(args)),
        ExprKind::Method { recv, name, args, kind, purpose, .. } => format!(
            "{}.{name}{}({}){}",
            operand(recv, None, false),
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
                Pattern::Tag(name) => name.clone(),
                Pattern::None => "none".to_string(),
            };
            format!("{} is {asked}", operand(a, None, false))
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
        ExprKind::Err(value) => format!("err({})", show_expr(value)),
        ExprKind::Try(value) => format!("{}?", operand(value, None, false)),
        ExprKind::Match(one) => {
            let cases = cases_of(&one.cases, &one.body).into_iter().map(|(shape, guard, value)| {
                let guard = guard.map_or_else(String::new, |guard| format!(" if {}", show_expr(guard)));
                format!("{}{guard} -> {}", shown_shape(shape, written), show_expr(value))
            });
            format!("match {} {{ {} }}", show_expr(&one.of), cases.collect::<Vec<_>>().join(", "))
        }
        // Only a `match` holds one, and shows its cases.
        ExprKind::Unmatched => "unmatched".to_string(),
        ExprKind::Record { name, fields } => format!(
            "{name} {{ {} }}",
            fields
                .iter()
                .map(|field| format!("{}: {}", field.name, show_expr(&field.value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ExprKind::If { cond, then, els } => {
            format!("if {} {{ {} }} else {{ {} }}", show_expr(cond), show_expr(then), show_expr(els))
        }
        // As the parser reads it: in parentheses, which it always takes.
        ExprKind::Declassify { expr, rows: None } => format!("declassify({})", show_expr(expr)),
        ExprKind::Declassify { expr, rows: Some(rows) } => format!("declassify({}, {rows})", show_expr(expr)),
        ExprKind::Forgotten(subject) => format!("forgotten {}", show_expr(subject)),
        ExprKind::Related { who, row, relation, roles, .. } => {
            let roles = roles.as_ref().map_or_else(String::new, |roles| {
                if roles.len() == 1 { format!(" as {}", roles[0]) } else { format!(" as ({})", roles.join(", ")) }
            });
            let relation = relation.rsplit('.').next().unwrap_or(relation);
            format!("{} in {}.{relation}{roles}", operand(who, None, false), operand(row, None, false))
        }
        ExprKind::Currency { a, cur } => format!("{} {}", operand(a, None, false), cur.to_lowercase()),
        ExprKind::Fold { list, init, acc, item, body } => {
            format!(
                "fold({}, {}) {{ {}, {} in {} }}",
                show_expr(list),
                show_expr(init),
                name(acc),
                name(item),
                show_expr(body)
            )
        }
        ExprKind::Map { list, item, body, agg, init, by, where_ } => {
            let mut args = show_expr(list);
            // The zero the checker gives a sum that says no start is at the place of the sum, and no program wrote it.
            if let Some(init) = init.as_deref().filter(|init| init.span != expr.span) {
                args = format!("{args}, {}", show_expr(init));
            }
            format!(
                "{}({args}) {{ {} in {}{} }}{}",
                agg.map_or("map", |agg| agg.name()),
                name(item),
                show_expr(body),
                where_.as_ref().map_or_else(String::new, |cond| format!(" where {}", show_expr(cond))),
                by.as_ref().map_or_else(String::new, |by| format!(" by {by}"))
            )
        }
        ExprKind::Pending(name) => format!("pending {name}"),
        ExprKind::Refusal(name) => format!("refusal {name}"),
        ExprKind::Offline => "offline".to_string(),
        ExprKind::Phrase { key, args, .. } => {
            if args.is_empty() {
                format!("t.{key}")
            } else {
                format!("t.{key}({})", all(args))
            }
        }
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
                let guard = match &cond.kind {
                    _ if !case.guarded => None,
                    ExprKind::Binop { b, .. } if !free => Some(&**b),
                    _ => Some(&**cond),
                };
                out.push((&case.shape, guard, &**then));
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

fn shown_shape(shape: &Shape, written: bool) -> String {
    let all = |shapes: &[Shape], between: &str| {
        shapes.iter().map(|shape| shown_shape(shape, written)).collect::<Vec<_>>().join(between)
    };
    match &shape.kind {
        ShapeKind::Any => "_".to_string(),
        ShapeKind::Name(name) if written => written_name(name).to_string(),
        ShapeKind::Name(name) | ShapeKind::Tag(name) => name.clone(),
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

/// A kind as it is written: `Option[Id]`.
#[must_use]
pub fn show_type(ty: &SType) -> String {
    if ty.args.is_empty() {
        return ty.name.clone();
    }
    let args = ty.args.iter().map(show_type).collect::<Vec<_>>().join(", ");
    if ty.name == TUPLE { format!("({args})") } else { format!("{}[{args}]", ty.name) }
}

/// A parameter as it is written: `secret db: Secret`, `personal name of who: Text`.
#[must_use]
pub fn show_param(param: &Param) -> String {
    let name =
        param.personal.as_ref().map_or_else(|| param.name.clone(), |of| format!("personal {} of {of}", param.name));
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
        let file: std::sync::Arc<str> = "app.sky".into();
        let source = "total == \"5'11\" and sum(xs) { x in x } > 0";
        let mut expr = parse_expr_at(source, &file, &crate::errors::Span::default()).expect("it parses");
        crate::check::walk::walk_expr_mut(&mut expr, &mut |e| {
            if let crate::syntax::ast::ExprKind::Name(name) = &mut e.kind
                && name == "total"
            {
                name.push(a);
                name.push('1');
            }
            if let crate::syntax::ast::ExprKind::Map { item, .. } = &mut e.kind {
                item.push(a);
                item.push('4');
            }
        });
        assert_eq!(show_written(&expr), "total == \"5'11\" and sum(xs) { x in x } > 0");
        assert!(show_expr(&expr).contains(&format!("total{a}1")));
    }
}
