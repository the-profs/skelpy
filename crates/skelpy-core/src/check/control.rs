//! What a control of a page bound by `s-model` holds: an input types a text or a value a text writes, a checkbox is
//! ticked or not, and a radio and a select choose one of the values they are given. The kind of the value the control
//! is bound to says which controls it may be, and which values they give.

use super::program::Program;
use super::types::{Ty, TyKind};
use crate::syntax::ast::{Attr, El, Model, ModelKind, Part, Ui, UiKind};
use crate::value::number::Number;
use crate::value::{Currency, Value};

/// What is wrong with a control, and what to write.
pub type Wrong = (String, Option<String>);

fn attr<'e>(el: &'e El, name: &str) -> Option<&'e Attr> {
    el.attrs.iter().find(|attr| attr.name == name)
}

// The text an attribute or a node is written with, when it holds no hole.
fn literal(parts: &[Part]) -> Option<String> {
    parts.iter().map(|part| if let Part::Lit(text) = part { Some(text.as_str()) } else { None }).collect()
}

fn written(el: &El, name: &str) -> Option<String> {
    attr(el, name).filter(|attr| !attr.bound).and_then(|attr| literal(&attr.parts))
}

// The kind a control reads a value of a kind of the language as: none of one no control holds.
fn read_as(prog: &Program, kept: &Ty) -> Option<ModelKind> {
    Some(match &kept.kind {
        TyKind::Number(kind) => ModelKind::Of(kind.name()),
        TyKind::Date => ModelKind::Of("Date"),
        TyKind::TimeOfDay => ModelKind::Of("TimeOfDay"),
        TyKind::Zone => ModelKind::Of("Zone"),
        TyKind::Duration => ModelKind::Of("Duration"),
        TyKind::Bool => ModelKind::Of("Bool"),
        TyKind::Id => ModelKind::Of("Id"),
        TyKind::Text | TyKind::Any => ModelKind::Of("Text"),
        TyKind::Money(Some(currency)) => ModelKind::Money(Currency::of(&currency.to_uppercase())?),
        TyKind::Tag(Some(of)) => {
            let found = prog.enum_of(&of.name).filter(|found| found.plain())?;
            ModelKind::Tags(found.names().map(str::to_string).collect())
        }
        TyKind::Opt(held) if !matches!(held.kind, TyKind::Opt(_)) => ModelKind::Maybe(Box::new(read_as(prog, held)?)),
        _ => return None,
    })
}

/// The kind a control reads what a person gives it as, when what it is bound to, of the kind `kept`, is one it may hold.
///
/// # Errors
///
/// A value the control cannot hold, or a choice that is no value of its kind; `shown` is `kept` as a program writes it.
pub fn control_kind(prog: &Program, el: &El, model: &Model, kept: &Ty, shown: &str) -> Result<ModelKind, Wrong> {
    let name = &model.written();
    let input = if el.tag == "input" { written(el, "type").unwrap_or_default().to_lowercase() } else { String::new() };
    let Some(kind) = read_as(prog, kept) else {
        let what = "a control holds a Text, a number, an amount, a Date, a TimeOfDay, a Duration, a Zone, a Bool, an Id, a \
                    tag that holds nothing, or an Option of one";
        // One of a record holds a field of it.
        let first = if let TyKind::Rec(of) = &kept.kind { prog.record(&of.name) } else { None };
        let first = first.and_then(|record| record.fields.iter().find(|field| field.personal.is_none()));
        let help = first.map(|field| format!("a control for each field of it, s-model=\"{name}.{}\"", field.name));
        return Err((format!("{name} is {shown}, and {what}"), help));
    };
    let one = if let ModelKind::Maybe(held) = &kind { held } else { &kind };
    let typed = !matches!(one, ModelKind::Of("Bool" | "Id") | ModelKind::Tags(_));
    match (el.tag.as_str(), input.as_str()) {
        ("input", "file") => {
            return Err((
                "a file a person chooses is not a value of a window".into(),
                Some("s-model binds an input of another type".into()),
            ));
        }
        ("input", "checkbox") if kind != ModelKind::Of("Bool") => {
            return Err((
                format!("{name} is {shown}, and a checkbox holds a Bool"),
                Some(if model.fields.is_empty() {
                    format!("local {name} = false, or type=\"radio\" with a value for each choice")
                } else {
                    "type=\"radio\" with a value for each choice, or a field that is a Bool".into()
                }),
            ));
        }
        ("input", "checkbox") => {}
        ("input", "radio") => {
            if attr(el, "value").is_none() {
                return Err((
                    format!("this radio of {name} does not say which value it stands for"),
                    Some(format!("<input type=\"radio\" s-model=\"{name}\" value=\"...\" />")),
                ));
            }
            if let Some(value) = written(el, "value") {
                holds(&kind, &value, name, shown)?;
            }
        }
        ("select", _) => {
            if attr(el, "multiple").is_some() {
                return Err((
                    format!("a <select multiple> holds many values, and {name} is one"),
                    Some("a checkbox for each choice, each bound to a Bool".into()),
                ));
            }
            options(&el.children, &mut |value| holds(&kind, value, name, shown))?;
        }
        _ if !typed => {
            let help = match one {
                ModelKind::Of("Bool") if *one == kind => format!("<input type=\"checkbox\" s-model=\"{name}\" />"),
                ModelKind::Of("Id") => {
                    format!("<select s-model=\"{name}\"> with an <option :value=\"row.id\"> for each row it may name")
                }
                _ => format!(
                    "<select s-model=\"{name}\"> with an <option> for each choice, or an input of type=\"radio\" for each"
                ),
            };
            return Err((format!("{name} is {shown}, which is not typed in an <{}>", el.tag), Some(help)));
        }
        ("input", _) => gives(one, &input, name, shown)?,
        _ => {}
    }
    Ok(kind)
}

// An input whose type is of one kind of value gives that kind, or the text of it: a `type="time"` never gives a day.
fn gives(kind: &ModelKind, input: &str, name: &str, shown: &str) -> Result<(), Wrong> {
    let number = |kind: &ModelKind| match kind {
        ModelKind::Money(_) => true,
        ModelKind::Of(name) => Number::of(name).is_some(),
        _ => false,
    };
    let what = match input {
        "date" if *kind != ModelKind::Of("Date") => "a day, 2026-12-25",
        "time" if *kind != ModelKind::Of("TimeOfDay") => "an hour of the day, 09:30",
        "number" | "range" if !number(kind) => "a number",
        "datetime-local" => "a day and an hour, 2026-12-25T09:30",
        "month" => "a month, 2026-12",
        "week" => "a week, 2026-W52",
        "color" => "a color, #33aa77",
        _ => return Ok(()),
    };
    if *kind == ModelKind::Of("Text") {
        return Ok(());
    }
    let its = match kind {
        ModelKind::Of("Date") => " type=\"date\"",
        ModelKind::Of("TimeOfDay") => " type=\"time\"",
        _ if number(kind) => " type=\"number\"",
        _ => "",
    };
    Err((
        format!("{name} is {shown}, and an input of type=\"{input}\" gives {what}"),
        Some(format!("<input{its} s-model=\"{name}\" />")),
    ))
}

// A choice a template writes is a value of the kind the control is bound to; an empty one stands for no choice yet.
fn holds(kind: &ModelKind, value: &str, name: &str, shown: &str) -> Result<(), Wrong> {
    if value.is_empty() || kind.read(value).is_some() {
        return Ok(());
    }
    let help = match if let ModelKind::Maybe(held) = kind { held } else { kind } {
        ModelKind::Tags(tags) => {
            Some(tags.iter().map(|tag| Value::Tag(tag.as_str().into()).show()).collect::<Vec<_>>().join(", "))
        }
        ModelKind::Of("Bool") => Some("true, or false".into()),
        ModelKind::Of(_) | ModelKind::Money(_) | ModelKind::Maybe(_) => None,
    };
    Err((format!("the choice \"{value}\" of {name} is not a {shown}"), help))
}

// The value of each option a template writes: its `value`, or else its text.
fn options(nodes: &[Ui], check: &mut dyn FnMut(&str) -> Result<(), Wrong>) -> Result<(), Wrong> {
    for node in nodes {
        match &node.kind {
            UiKind::El(el) if el.tag == "option" => {
                let value = match (attr(el, "value"), el.children.as_slice()) {
                    (Some(_), _) => written(el, "value"),
                    (None, [Ui { kind: UiKind::Text(parts), .. }]) => {
                        literal(parts).map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
                    }
                    _ => None,
                };
                if let Some(value) = value {
                    check(&value)?;
                }
            }
            _ => {
                for inner in super::walk::inner_uis(node) {
                    options(inner, check)?;
                }
            }
        }
    }
    Ok(())
}
