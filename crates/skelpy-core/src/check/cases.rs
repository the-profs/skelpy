//! The cases of a `match`: whether each takes a shape of the kind matched, whether every value has a case, and whether
//! each case has a value. A `match` that leaves a value without a case does not compile, and the mistake says which.
//!
//! The cases are read as the rows of a table, a column for each part of the value, as Maranget describes it (Warnings
//! for pattern matching, 2007): a row is of use when some value reaches it and none before it, and a value is missing
//! when a row that takes anything, put after them all, would be of use.

use super::program::Program;
use super::types::{Named, Ty, TyKind, show};
use crate::errors::Span;
use crate::syntax::ast::{Case, ExprKind, Shape, ShapeKind, Unop};
use crate::syntax::show::{show_expr, show_many};

/// What is wrong with the cases of a `match`: where, what, and the help. None where the `match` itself is.
pub(super) type Wrong = (Option<Span>, String, Option<String>);

// How many steps the table is read for before a `match` is refused as one too tangled to tell.
const STEPS: usize = 200_000;

// How many of the shapes that have no case are said.
const SAID: usize = 4;

// What builds a value, as a case asks for it.
#[derive(Clone, Debug, PartialEq)]
enum Built {
    None,
    Some,
    Ok,
    Err,
    Bool(bool),
    // A tag, and how many values it holds.
    Tag(String, usize),
    Tuple(usize),
    // A record, and the fields some case of the match says of it, in one order.
    Record(String, Vec<String>),
    // One of the values no list of cases goes through: a number, a text, an amount.
    Value(String),
}

// What a place of a row takes.
#[derive(Clone, Debug)]
enum Takes {
    Any,
    Built(Built, Vec<Takes>),
    Either(Vec<Takes>),
}

impl Built {
    fn parts(&self) -> usize {
        match self {
            Built::Some | Built::Ok | Built::Err => 1,
            Built::Tag(_, n) | Built::Tuple(n) => *n,
            Built::Record(_, fields) => fields.len(),
            _ => 0,
        }
    }

    // What builds the values of the same kind, this one among them; none when no list holds them all.
    fn all(&self, prog: &Program) -> Option<Vec<Built>> {
        Some(match self {
            Built::None | Built::Some => vec![Built::Some, Built::None],
            Built::Ok | Built::Err => vec![Built::Ok, Built::Err],
            Built::Bool(_) => vec![Built::Bool(true), Built::Bool(false)],
            Built::Tag(tag, _) => {
                let tags = &prog.enum_of(prog.tags.get(tag)?)?.tags;
                tags.iter().map(|tag| Built::Tag(tag.name.clone(), tag.holds.len())).collect()
            }
            Built::Tuple(_) | Built::Record(..) => vec![self.clone()],
            Built::Value(_) => return None,
        })
    }
}

// The fields the cases say of each record, so every row has a place for each.
fn fields_said(prog: &Program, shape: &Shape, out: &mut Vec<(String, Vec<String>)>) {
    if let ShapeKind::Record(name, fields) = &shape.kind {
        let name = record_named(prog, name);
        let at = out.iter().position(|(known, _)| known == name).unwrap_or_else(|| {
            out.push((name.to_string(), Vec::new()));
            out.len() - 1
        });
        for (field, _) in fields {
            if !out[at].1.contains(field) {
                out[at].1.push(field.clone());
            }
        }
    }
    for part in shape.parts() {
        fields_said(prog, part, out);
    }
}

// The record that a shape is of: a row of a view may be said by the name of the view and by that of its record.
fn record_named<'p>(prog: &'p Program, name: &'p str) -> &'p str {
    prog.record_behind(name).map_or(name, |record| &record.name)
}

fn takes(prog: &Program, shape: &Shape, said: &[(String, Vec<String>)]) -> Takes {
    let of = |shape: &Shape| takes(prog, shape, said);
    let built = |built: Built, parts: Vec<Takes>| Takes::Built(built, parts);
    match &shape.kind {
        ShapeKind::Any | ShapeKind::Name(_) => Takes::Any,
        ShapeKind::None => built(Built::None, Vec::new()),
        ShapeKind::Some(one) => built(Built::Some, vec![of(one)]),
        ShapeKind::Ok(one) => built(Built::Ok, vec![of(one)]),
        ShapeKind::Err(one) => built(Built::Err, vec![of(one)]),
        // A tag alone takes it whatever it holds.
        ShapeKind::Tag(tag, held) => {
            let holds = prog.tag(tag).map_or(0, |tag| tag.holds.len());
            let parts = if held.is_empty() { vec![Takes::Any; holds] } else { held.iter().map(of).collect() };
            built(Built::Tag(tag.clone(), parts.len()), parts)
        }
        ShapeKind::Value(value) => match &value.kind {
            ExprKind::Bool(held) => built(Built::Bool(*held), Vec::new()),
            _ => built(Built::Value(value_said(value)), Vec::new()),
        },
        ShapeKind::Tuple(all) => built(Built::Tuple(all.len()), all.iter().map(of).collect()),
        ShapeKind::Either(all) => Takes::Either(all.iter().map(of).collect()),
        ShapeKind::Record(name, fields) => {
            let name = record_named(prog, name);
            let all = said.iter().find(|(known, _)| known == name).map(|(_, all)| all.clone()).unwrap_or_default();
            let parts = all
                .iter()
                .map(|field| fields.iter().find(|(name, _)| name == field).map_or(Takes::Any, |(_, shape)| of(shape)))
                .collect();
            built(Built::Record(name.to_string(), all), parts)
        }
    }
}

// A value written, as another writing of it is said: `1.50` as `1.5`, and `0x10` as `16`.
fn value_said(value: &crate::syntax::ast::Expr) -> String {
    match &value.kind {
        ExprKind::Literal(literal) if literal.text.contains('.') && !literal.text.contains(['e', 'E']) => {
            literal.text.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        ExprKind::Unop { op: Unop::Neg, a } => format!("-{}", value_said(a)),
        _ => show_expr(value),
    }
}

struct Table<'p> {
    prog: &'p Program,
    steps: usize,
}

impl Table<'_> {
    // The parts of a value that `row` takes and none of `rows` does, as cases would take them; none when there is no
    // such value.
    fn left(&mut self, rows: &[Vec<Takes>], row: &[Takes]) -> Option<Vec<Takes>> {
        self.steps = self.steps.saturating_sub(1 + rows.len());
        let Some((first, rest)) = row.split_first() else { return rows.is_empty().then(Vec::new) };
        if self.steps == 0 {
            // It is not known, and said by the caller.
            return Some(vec![Takes::Any; row.len()]);
        }
        match first {
            Takes::Either(all) => all.iter().find_map(|one| {
                let mut row = vec![one.clone()];
                row.extend_from_slice(rest);
                self.left(rows, &row)
            }),
            Takes::Built(built, parts) => self.within(rows, built, parts, rest),
            Takes::Any => {
                let mut met: Vec<Built> = Vec::new();
                for row in rows {
                    heads(&row[0], &mut met);
                }
                let all = met.first().and_then(|one| one.all(self.prog));
                let missing: Option<Option<&Built>> = match &all {
                    // Every value of the kind is built by one of the cases.
                    Some(all) => all.iter().find(|one| !met.contains(one)).map(Some),
                    None => Some(None),
                };
                if let Some(missing) = missing {
                    // What no case builds is taken only by the rows that take anything here.
                    let others: Vec<Vec<Takes>> =
                        rows.iter().filter(|row| free(&row[0])).map(|row| row[1..].to_vec()).collect();
                    let mut left = self.left(&others, rest)?;
                    let anything = |one: &Built| Takes::Built(one.clone(), vec![Takes::Any; one.parts()]);
                    left.insert(0, missing.map_or(Takes::Any, anything));
                    return Some(left);
                }
                all.into_iter().flatten().find_map(|one| {
                    let parts = vec![Takes::Any; one.parts()];
                    self.within(rows, &one, &parts, rest)
                })
            }
        }
    }

    // As `left`, of the values that one thing builds: its parts take the place of the first column.
    fn within(&mut self, rows: &[Vec<Takes>], built: &Built, parts: &[Takes], rest: &[Takes]) -> Option<Vec<Takes>> {
        let mut inner = Vec::new();
        for row in rows {
            opened(&row[0], built, &row[1..], &mut inner);
        }
        let row: Vec<Takes> = parts.iter().chain(rest).cloned().collect();
        let mut left = self.left(&inner, &row)?;
        let after = left.split_off(built.parts());
        let mut out = vec![Takes::Built(built.clone(), left)];
        out.extend(after);
        Some(out)
    }
}

// What the cases ask for at a place.
fn heads(takes: &Takes, out: &mut Vec<Built>) {
    match takes {
        Takes::Any => {}
        Takes::Built(built, _) => {
            if !out.contains(built) {
                out.push(built.clone());
            }
        }
        Takes::Either(all) => all.iter().for_each(|one| heads(one, out)),
    }
}

// Whether a place takes anything.
fn free(takes: &Takes) -> bool {
    match takes {
        Takes::Any => true,
        Takes::Built(..) => false,
        Takes::Either(all) => all.iter().any(free),
    }
}

// The rows a row is of the values one thing builds: its parts, and the rest of the row.
fn opened(takes: &Takes, built: &Built, rest: &[Takes], out: &mut Vec<Vec<Takes>>) {
    match takes {
        Takes::Any => out.push(vec![Takes::Any; built.parts()].into_iter().chain(rest.iter().cloned()).collect()),
        Takes::Built(one, parts) if one == built => out.push(parts.iter().chain(rest).cloned().collect()),
        Takes::Built(..) => {}
        Takes::Either(all) => all.iter().for_each(|one| opened(one, built, rest, out)),
    }
}

// What a place takes, as a case writes it.
fn shown(takes: &Takes) -> String {
    let Takes::Built(built, parts) = takes else { return "_".into() };
    let parts: Vec<String> = parts.iter().map(shown).collect();
    match built {
        Built::None => "none".into(),
        Built::Some => format!("some({})", parts[0]),
        Built::Ok => format!("ok({})", parts[0]),
        Built::Err => format!("err({})", parts[0]),
        Built::Bool(held) => held.to_string(),
        Built::Tag(tag, 0) => tag.clone(),
        Built::Tag(tag, _) => format!("{tag}({})", parts.join(", ")),
        Built::Tuple(_) => format!("({})", parts.join(", ")),
        Built::Record(name, fields) => {
            let said: Vec<String> = fields
                .iter()
                .zip(&parts)
                .filter(|(_, part)| *part != "_")
                .map(|(field, part)| format!("{field}: {part}"))
                .collect();
            if said.is_empty() { "_".into() } else { format!("{name} {{ {} }}", said.join(", ")) }
        }
        Built::Value(value) => value.clone(),
    }
}

/// What the kinds of a program are made of, as the checker reads them.
pub(super) trait Kinds {
    /// Whether a shape of this name is one of a row of a record or of a view.
    fn is_of(&self, of: &Named, name: &str) -> bool;
    /// The kind of a field of a record, named at a place; when it has no such field, the one that may be meant, as a help.
    fn field(&mut self, of: &Named, name: &str, at: &Span) -> Result<Ty, Option<String>>;
    /// The kinds a tag holds, in the use of its enum that `of` is when it is known; none when no enum has it.
    fn held(&mut self, tag: &str, of: Option<&Named>) -> Option<Vec<Ty>>;
}

/// What is wrong with a tag written with so many values, or shapes of them, when it holds so many: the reason, and the
/// tag as it is written.
pub(super) fn miscounted(tag: &str, said: usize, holds: usize) -> Option<(String, String)> {
    if said == holds {
        return None;
    }
    let many = show_many(holds);
    if holds == 0 {
        return Some((format!("{tag} holds {many}, and is written alone"), tag.to_string()));
    }
    let said = if said == 0 { "none".to_string() } else { said.to_string() };
    let places = vec!["_"; holds].join(", ");
    Some((format!("{tag} holds {many}, and this says {said}"), format!("{tag}({places})")))
}

/// What a shape asks of a value of a kind that is not of its kind.
pub(super) fn unfit(shape: &Shape, of: &Ty, kinds: &mut dyn Kinds) -> Option<Wrong> {
    let wrong = |reason: String, help: Option<String>| Some((Some(shape.span.clone()), reason, help));
    let written = crate::syntax::show::show_shape(shape);
    // What is there of an Option is inside `some`, and of a Result inside `ok`.
    let inside = || match &of.kind {
        TyKind::Opt(_) => Some(format!("some({written})")),
        TyKind::Result(..) => Some(format!("ok({written})")),
        _ => None,
    };
    let is_pattern = matches!(&shape.kind, ShapeKind::Value(value) if matches!(value.kind, ExprKind::Pattern(_)));
    let of_a_text = || is_pattern.then(|| "a pattern is a shape of a Text".to_owned());
    let other = || wrong(format!("{written} is not a shape of {}", show(of)), inside().or_else(of_a_text));
    match (&shape.kind, &of.kind) {
        // The condition the case is written as says a tag of another enum.
        (ShapeKind::Any | ShapeKind::Name(_), _) | (ShapeKind::None, TyKind::Opt(_)) => None,
        (ShapeKind::Either(all), _) => all.iter().find_map(|one| unfit(one, of, kinds)),
        (ShapeKind::Tag(tag, parts), TyKind::Tag(_) | TyKind::Any) => {
            let of = if let TyKind::Tag(of) = &of.kind { of.as_ref() } else { None };
            // One that no enum has is said by the cases of the whole `match`.
            let held = kinds.held(tag, of)?;
            if let Some((reason, help)) = miscounted(tag, parts.len(), held.len()).filter(|_| !parts.is_empty()) {
                return wrong(reason, Some(help));
            }
            parts.iter().zip(&held).find_map(|(one, kind)| unfit(one, kind, kinds))
        }
        (_, TyKind::Any) => shape.parts().into_iter().find_map(|part| unfit(part, &Ty::any(), kinds)),
        (ShapeKind::Some(one), TyKind::Opt(held))
        | (ShapeKind::Ok(one), TyKind::Result(held, _))
        | (ShapeKind::Err(one), TyKind::Result(_, held)) => unfit(one, held, kinds),
        // And a value of another kind.
        (ShapeKind::Value(value), _) => {
            let yes_or_no = matches!(value.kind, ExprKind::Bool(_));
            if yes_or_no != (of.kind == TyKind::Bool)
                || is_pattern && of.kind != TyKind::Text
                || inside().is_some()
                || !of.holds().is_empty()
                || matches!(of.kind, TyKind::Rec(_))
            {
                other()
            } else {
                None
            }
        }
        (ShapeKind::Tuple(all), TyKind::Tuple(places)) => {
            if all.len() != places.len() {
                return wrong(
                    format!("{written} takes a tuple of {}, and this is {}", all.len(), show(of)),
                    Some(format!("({})", vec!["_"; places.len()].join(", "))),
                );
            }
            all.iter().zip(places).find_map(|(one, kind)| unfit(one, kind, kinds))
        }
        (ShapeKind::Record(name, fields), TyKind::Rec(rec)) if kinds.is_of(rec, name) => {
            fields.iter().find_map(|(said, one)| match kinds.field(rec, said, &one.span) {
                Ok(kind) => unfit(one, &kind, kinds),
                Err(help) => Some((Some(one.span.clone()), format!("{name} has no field {said}"), help)),
            })
        }
        // A row of another record that has the fields it names.
        (ShapeKind::Record(_, fields), TyKind::Rec(rec))
            if fields.iter().all(|(said, one)| kinds.field(rec, said, &one.span).is_ok()) =>
        {
            let kind = ShapeKind::Record(rec.name.clone(), fields.clone());
            let ours = Shape { kind, span: shape.span.clone() };
            wrong(format!("{written} is not a shape of {}", show(of)), Some(crate::syntax::show::show_shape(&ours)))
        }
        _ => other(),
    }
}

// The first tag of a shape that no enum has.
fn no_tag<'a>(prog: &Program, shape: &'a Shape) -> Option<(&'a Span, &'a str)> {
    match &shape.kind {
        ShapeKind::Tag(tag, _) if !prog.tags.contains(tag) => Some((&shape.span, tag)),
        _ => shape.parts().into_iter().find_map(|part| no_tag(prog, part)),
    }
}

// The shapes that no row takes, a few of them, and whether there are more; none when they are too many to tell.
fn missing(table: &mut Table, mut rows: Vec<Vec<Takes>>) -> Option<(Vec<String>, bool)> {
    let mut missing: Vec<String> = Vec::new();
    while let Some(left) = table.left(&rows, &[Takes::Any]) {
        if table.steps == 0 {
            return None;
        }
        if missing.len() == SAID {
            return Some((missing, true));
        }
        // One more case, which takes what was left, and what is left after it is another.
        missing.push(shown(&left[0]));
        rows.push(left);
    }
    Some((missing, false))
}

fn listed(missing: &[String], more: bool) -> String {
    match missing {
        all if more => format!("{}, and others", all.join(", ")),
        [all @ .., last] if !all.is_empty() => format!("{} and {last}", all.join(", ")),
        all => all.concat(),
    }
}

/// The values that none of some shapes takes, as a mistake lists them; none when they take every one, or when they are
/// too many to tell.
pub(super) fn left_by(prog: &Program, shapes: &[&Shape]) -> Option<String> {
    let mut said = Vec::new();
    for shape in shapes {
        fields_said(prog, shape, &mut said);
    }
    let rows = shapes.iter().map(|shape| vec![takes(prog, shape, &said)]).collect();
    let (missing, more) = missing(&mut Table { prog, steps: STEPS }, rows)?;
    (!missing.is_empty()).then(|| listed(&missing, more))
}

/// What is wrong with the cases of a `match` over a value of a kind: a case nothing reaches, and the values that have
/// none. Those of a `let` with an `else`, which `goes_on` to the lines after it, are its shape and what is left.
pub(super) fn wrong_cases(prog: &Program, of: &Ty, cases: &[Case], goes_on: bool) -> Vec<Wrong> {
    let mut said = Vec::new();
    for case in cases {
        fields_said(prog, &case.shape, &mut said);
    }
    let asked = if let TyKind::Tag(Some(of)) = &of.kind { Some(of.name.as_str()) } else { None };
    let mut table = Table { prog, steps: STEPS };
    let mut rows: Vec<Vec<Takes>> = Vec::new();
    let mut out: Vec<Wrong> = Vec::new();
    let mut unknown = false;
    for case in cases {
        // Each of `Open | Late` is reached or not on its own.
        let each: Vec<&Shape> = match &case.shape.kind {
            ShapeKind::Either(all) => all.iter().collect(),
            _ => vec![&case.shape],
        };
        for shape in each {
            let row = vec![takes(prog, shape, &said)];
            if let Some((at, tag)) = no_tag(prog, shape) {
                // The condition of a case after one that takes anything is not kept, so its tags are read here.
                let mistake = super::expr::unknown_tag(prog, at, tag, asked.filter(|_| *at == shape.span));
                out.push((Some(mistake.span), mistake.reason, mistake.help));
                unknown = true;
            } else if table.left(&rows, &row).is_none() {
                let written = crate::syntax::show::show_shape(shape);
                let (reason, help) = if goes_on {
                    let first = crate::syntax::show::show_shape(&cases[0].shape);
                    let help = format!("a match with one case: {first} -> ...");
                    (format!("no value is left for this else, as {first} takes every one"), help)
                } else {
                    let help = "remove it, or put it before them".to_string();
                    if matches!(shape.kind, ShapeKind::Any) {
                        ("no value is left for _, as the cases before it take every one".to_string(), help)
                    } else {
                        (format!("no value reaches {written}, which the cases before it take"), help)
                    }
                };
                out.push((Some(shape.span.clone()), reason, Some(help)));
            }
            // A case with an `if` may leave what it takes to the ones after it.
            if !case.guarded {
                rows.push(row);
            }
        }
    }
    // What is left depends on what the tag was to be.
    if unknown {
        return out;
    }
    let Some((missing, more)) = missing(&mut table, rows) else {
        out.push((
            None,
            "the cases of this match are too many together to tell whether one is missing".into(),
            Some("match a part of the value in a case of the other, or end with _ -> ...".into()),
        ));
        return out;
    };
    if missing.is_empty() {
        return out;
    }
    if missing == ["_"] {
        out.push((
            None,
            format!("a match of {} says what to do with any other value", show(of)),
            Some("_ -> ...".into()),
        ));
        return out;
    }
    out.push((
        None,
        format!("this match has no case for {}", listed(&missing, more)),
        Some(format!("{} -> ..., or _ -> ... for all that is left", missing[0])),
    ));
    out
}
