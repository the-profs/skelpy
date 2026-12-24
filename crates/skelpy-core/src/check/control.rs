//! What a control of a page bound by `s-model` holds: an input types a text or a value a text writes, a checkbox is
//! ticked or not, and a radio and a select choose one of the values they are given. The kind of the value the control
//! is bound to says which controls it may be, and which values they give.

use super::program::Program;
use super::types::{Ty, TyKind};
use crate::syntax::ast::{Attr, El, ModelKind, Part, Ui, UiKind};
use crate::value::Value;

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

/// The kind a control reads what a person gives it as, when the value `name` it is bound to, of the kind `kept`, is one
/// it may hold.
///
/// # Errors
///
/// A value the control cannot hold, or a choice that is no value of its kind; `shown` is `kept` as a program writes it.
pub fn control_kind(prog: &Program, el: &El, name: &str, kept: &Ty, shown: &str) -> Result<ModelKind, Wrong> {
    let input = if el.tag == "input" { written(el, "type").unwrap_or_default().to_lowercase() } else { String::new() };
    let kind = match &kept.kind {
        TyKind::Number(kind) => ModelKind::Of(kind.name()),
        TyKind::Date => ModelKind::Of("Date"),
        TyKind::Duration => ModelKind::Of("Duration"),
        TyKind::Bool => ModelKind::Of("Bool"),
        TyKind::Text | TyKind::Any => ModelKind::Of("Text"),
        TyKind::Tag(Some(of)) if let Some(found) = prog.enum_of(&of.name).filter(|found| found.plain()) => {
            ModelKind::Tags(found.names().map(str::to_string).collect())
        }
        _ => {
            let what = "a control holds a Text, a number, a Date, a Duration, a Bool, or a tag that holds nothing";
            return Err((format!("{name} is {shown}, and {what}"), None));
        }
    };
    let typed = !matches!(kind, ModelKind::Of("Bool") | ModelKind::Tags(_));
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
                Some(format!("local {name} = false, or type=\"radio\" with a value for each choice")),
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
            let help = if kind == ModelKind::Of("Bool") {
                format!("<input type=\"checkbox\" s-model=\"{name}\" />")
            } else {
                format!(
                    "<select s-model=\"{name}\"> with an <option> for each tag, or an input of type=\"radio\" for each"
                )
            };
            return Err((format!("{name} is {shown}, which is not typed in an <{}>", el.tag), Some(help)));
        }
        _ => {}
    }
    Ok(kind)
}

// A choice a template writes is a value of the kind the control is bound to; an empty one stands for no choice yet.
fn holds(kind: &ModelKind, value: &str, name: &str, shown: &str) -> Result<(), Wrong> {
    if value.is_empty() || kind.read(value).is_some() {
        return Ok(());
    }
    let help = match kind {
        ModelKind::Tags(tags) => {
            Some(tags.iter().map(|tag| Value::Tag(tag.as_str().into()).show()).collect::<Vec<_>>().join(", "))
        }
        ModelKind::Of("Bool") => Some("true, or false".into()),
        ModelKind::Of(_) => None,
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
