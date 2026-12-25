//! What a screen's elements say to a person who uses a screen reader, which the compiler can see: an input bound by
//! `s-model` has a label, a button has a name, and a picture says what it shows. And what a person who uses the
//! keyboard reaches: a click is on an element Tab goes to and Enter presses, and the order Tab goes in is the page's.
//! Contrast and the rest of how a page looks are its stylesheet's. It reads the screen with its components in place, so
//! a label around a component's input counts.

use super::walk::inner_uis;
use crate::errors::{Result, fail_help};
use crate::syntax::ast::{self, El, Part, Ui, UiKind};
use std::collections::HashSet;

/// Checks what a screen's elements say to a screen reader, and what the keyboard reaches.
///
/// # Errors
///
/// The first element that says nothing, or that the keyboard does not reach.
pub fn check_markup(screen: &ast::Screen) -> Result<()> {
    fn walk(nodes: &[Ui], in_label: bool, labelled: &HashSet<String>) -> Result<()> {
        for node in nodes {
            if let UiKind::El(el) = &node.kind {
                check(el, &node.span, in_label, labelled)?;
                walk(&el.children, in_label || el.tag == "label", labelled)?;
            } else {
                for inner in inner_uis(node) {
                    walk(inner, in_label, labelled)?;
                }
            }
        }
        Ok(())
    }
    // The ids a `<label for>` names anywhere in the screen.
    let mut labelled = HashSet::new();
    visit(&screen.ui, &mut |el| {
        if el.tag == "label"
            && let Some(target) = static_attr(el, "for")
        {
            labelled.insert(target);
        }
    });
    walk(&screen.ui, false, &labelled)
}

fn check(el: &El, span: &crate::errors::Span, in_label: bool, labelled: &HashSet<String>) -> Result<()> {
    let named = has(el, "aria-label") || has(el, "aria-labelledby");
    if let Some(model) = &el.model
        && let model = model.written()
        && !in_label
        && !named
        && !static_attr(el, "id").is_some_and(|id| labelled.contains(&id))
    {
        return fail_help(
            span,
            format!("the <{}> of {model} has no label, which a screen reader says", el.tag),
            format!("<label>Name <{} s-model=\"{model}\" /></label>, or aria-label=\"...\"", el.tag),
        );
    }
    if el.tag == "button" && !named && !has(el, "title") && !speaks(&el.children) {
        return fail_help(
            span,
            "this button says nothing to a screen reader: it has no text",
            "aria-label=\"what it does\"",
        );
    }
    if el.tag == "img" && !has(el, "alt") {
        return fail_help(
            span,
            "this <img> has no alt, which a screen reader says in its place",
            "alt=\"what it shows\", or alt=\"\" when it only decorates",
        );
    }
    // A click on an element the keyboard does not reach, or does not press with Enter, is a pointer's only.
    if el.on.iter().any(|on| on.event == "click") && !pressed(el) {
        let reason = if el.tag == "a" {
            "an <a> with @click and no href is not reached by the keyboard".to_string()
        } else {
            format!("a <{}> with @click is not reached by the keyboard, and Enter does not press it", el.tag)
        };
        return fail_help(
            span,
            reason,
            "<button type=\"button\" @click=\"...\">, which Tab reaches and Enter and Space press",
        );
    }
    if let Some(tab) = static_attr(el, "tabindex") {
        let digits = tab.trim();
        if !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && !digits.trim_start_matches('0').is_empty()
        {
            return fail_help(
                span,
                format!("a tabindex of {digits} changes the order the keyboard goes in, which is the page's"),
                "tabindex=\"0\", and the element where it comes in the page",
            );
        }
    }
    Ok(())
}

// The elements Tab reaches and Enter presses, which a click is on.
fn pressed(el: &El) -> bool {
    matches!(el.tag.as_str(), "button" | "input" | "select" | "textarea" | "summary")
        || (el.tag == "a" && has(el, "href"))
}

// Whether what an element holds is read aloud: a text, or a picture that says what it shows.
fn speaks(nodes: &[Ui]) -> bool {
    nodes.iter().any(|node| match &node.kind {
        UiKind::Text(parts) => parts.iter().any(|part| match part {
            Part::Expr(_) => true,
            Part::Lit(s) => !crate::syntax::parser::js_trim(s).is_empty(),
        }),
        UiKind::El(el) if el.tag == "img" => {
            has(el, "alt") && static_attr(el, "alt").is_some_and(|alt| !crate::syntax::parser::js_trim(&alt).is_empty())
        }
        UiKind::El(el) if has(el, "aria-label") || has(el, "aria-hidden") => has(el, "aria-label"),
        _ => inner_uis(node).into_iter().any(|inner| speaks(inner)),
    })
}

fn has(el: &El, name: &str) -> bool {
    el.attrs.iter().any(|attr| attr.name == name)
}

fn static_attr(el: &El, name: &str) -> Option<String> {
    let attr = el.attrs.iter().find(|one| one.name == name)?;
    if attr.bound || attr.parts.iter().any(|part| matches!(part, Part::Expr(_))) {
        return None;
    }
    Some(attr.parts.iter().map(|part| if let Part::Lit(s) = part { s.as_str() } else { "" }).collect())
}

fn visit(nodes: &[Ui], visit_el: &mut impl FnMut(&El)) {
    for node in nodes {
        if let UiKind::El(el) = &node.kind {
            visit_el(el);
        }
        for inner in inner_uis(node) {
            visit(inner, visit_el);
        }
    }
}
