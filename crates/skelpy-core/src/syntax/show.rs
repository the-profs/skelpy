//! An expression written back as a program writes it, so it reads back as the same expression: for a failed
//! `expect`, for `skelpy map`, and for the move of a screen to a view. Parentheses are put where an operand is itself an
//! operation, so what is shown reads as it is evaluated.

use super::ast::{Expr, ExprKind, Param, Part, Path, Pattern, SType, Step, Unop};
use super::lexer::prec;
use std::fmt::Write as _;

// An operand of an operator, in parentheses when it binds less tightly: on the right, when it binds as tightly too,
// since the operators group to the left. An operand of a field, an index, or a method is an operation in parentheses.
fn operand(expr: &Expr, around: Option<u8>, right: bool) -> String {
    let shown = show_expr(expr);
    let ExprKind::Binop { op, .. } = &expr.kind else { return shown };
    let mine = prec(op).unwrap_or(0);
    let tighter = around.is_none_or(|around| mine < around || (right && mine == around));
    if tighter { format!("({shown})") } else { shown }
}

fn all(exprs: &[Expr]) -> String {
    exprs.iter().map(show_expr).collect::<Vec<_>>().join(", ")
}

/// A text as JavaScript's `JSON.stringify` writes it.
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
            ch if u32::from(ch) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// What marks a name a local was declared again under, after the name the program wrote: `total'1`, which no program
/// can write (`check/fresh.rs`).
pub const AGAIN: char = '\'';

/// A text with each name a local was declared again under said as the program wrote it, `total'1` as `total`.
#[must_use]
pub fn as_written(text: &str) -> String {
    if !text.contains(AGAIN) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    let mut last: Option<char> = None;
    while let Some((_, c)) = chars.next() {
        let after_name = last.is_some_and(|last| last.is_alphanumeric() || last == '_');
        if c == AGAIN && after_name && chars.peek().is_some_and(|(_, next)| next.is_ascii_digit()) {
            while chars.peek().is_some_and(|(_, next)| next.is_ascii_digit()) {
                chars.next();
            }
            continue;
        }
        out.push(c);
        last = Some(c);
    }
    out
}

/// An expression as the program wrote it, each local declared again under the name the program gave it, for a person
/// to read; `show_expr` keeps them apart, for what compares expressions.
#[must_use]
pub fn show_written(expr: &Expr) -> String {
    as_written(&show_expr(expr))
}

/// An expression as a program writes it, each name as the checker holds it.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn show_expr(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Name(n) => n.clone(),
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Text(s) => quoted(s),
        ExprKind::Interp(parts) => {
            let inner: String = parts
                .iter()
                .map(|part| match part {
                    Part::Lit(s) => s.chars().fold(String::new(), |mut out, c| {
                        if matches!(c, '"' | '\\' | '{' | '}') {
                            out.push('\\');
                        }
                        out.push(c);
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
            format!("{}{}", if *op == Unop::Not { "not " } else { "-" }, operand(a, None, false))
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
                Pattern::Some(name) if name.is_empty() => "some".to_string(),
                Pattern::Some(name) => format!("some({name})"),
                Pattern::Tag(name) => name.clone(),
                Pattern::None => "none".to_string(),
            };
            format!("{} is {asked}", operand(a, None, false))
        }
        ExprKind::List(xs) => format!("[{}]", all(xs)),
        ExprKind::None => "none".to_string(),
        ExprKind::Some(value) => format!("some({})", show_expr(value)),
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
        ExprKind::Declassify { expr, rows: None } => format!("declassify {}", operand(expr, None, false)),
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
            format!("fold({}, {}) {{ {acc}, {item} in {} }}", show_expr(list), show_expr(init), show_expr(body))
        }
        ExprKind::Map { list, item, body, agg, init, by, where_ } => {
            let mut args = show_expr(list);
            if let Some(init) = init {
                args = format!("{args}, {}", show_expr(init));
            }
            format!(
                "{}({args}) {{ {item} in {}{} }}{}",
                agg.map_or("map", |agg| agg.name()),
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

/// A path as it is written: `notes[id].text`.
#[must_use]
pub fn show_path(path: &Path) -> String {
    path.steps.iter().fold(path.root.clone(), |out, step| match step {
        Step::Field { name, .. } => format!("{out}.{name}"),
        Step::Index(i) => format!("{out}[{}]", show_expr(i)),
    })
}

/// A kind as it is written: `Option[Id]`.
#[must_use]
pub fn show_type(ty: &SType) -> String {
    match &ty.arg {
        Some(arg) => format!("{}[{}]", ty.name, show_type(arg)),
        None => ty.name.clone(),
    }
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
    use super::as_written;

    #[test]
    fn a_name_declared_again_is_said_as_written() {
        assert_eq!(as_written("total'2 is Int, found Text"), "total is Int, found Text");
        assert_eq!(as_written("a text 'quoted' and it's 3"), "a text 'quoted' and it's 3");
        assert_eq!(as_written("x'1 + y'12"), "x + y");
    }
}
