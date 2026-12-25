//! A `.skyview` file: a screen or a component, as Vue writes one. `<skelpy setup>` holds the Skelpy of it, read by
//! the parser of every program, and `<template>` its markup, read here into the tree a screen has: elements, texts
//! with holes, and `if` and `for` for `s-if` and `s-for`. Every expression is read from its place in the file, so a
//! mistake in it names that place. An icon, `icons/Trash.svg`, is read as a template is.

use super::ast;
use super::ast::{Action, Arg, Attr, El, Expr, ExprKind, Item, ItemKind, Model, On, Part, Slot, Ui, UiKind};
use super::lexer::{check_order, read_source};
use super::parser::{
    ViewHead, js_space, js_trim, on_stack, parse_action_at, parse_condition_at, parse_expr_at, parse_for_at,
    parse_on_at, parse_setup, unpack_drawn,
};
use crate::errors::{CompileError, Found, Result, Span};
use std::cell::RefCell;
use std::sync::Arc;

/// The elements that have no end tag.
pub const VOID: &[&str] =
    &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];

/// What runs code or puts markup into the page, which a view never holds.
pub const FORBIDDEN: &[&str] =
    &["script", "style", "iframe", "object", "embed", "base", "meta", "link", "frame", "frameset", "applet", "portal"];

/// What an element does when the user acts on it, by the name written after `@`.
pub const EVENTS: &[&str] = &["click", "submit", "input", "change", "enter", "cancel"];

/// The attributes whose value is an address, which is a page's own, or of the web, and never code.
const ADDRESSES: &[&str] = &["href", "xlink:href", "src", "action", "formaction", "poster", "cite", "srcset"];

/// The characters HTML writes by name that a view writes.
pub const NAMED: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{a0}"),
    ("lbrace", "{"),
    ("rbrace", "}"),
];

fn fail<T>(span: &Span, reason: impl Into<String>) -> Result<T> {
    Err(CompileError::new(span.clone(), reason))
}

fn fail_help<T>(span: &Span, reason: impl Into<String>, help: impl Into<String>) -> Result<T> {
    Err(CompileError::new(span.clone(), reason).help(help))
}

fn first_line(file: &Arc<str>) -> Span {
    Span::at(1, 1, Some(file))
}

// The name of a view or an icon: its file's, without its folder and its ending.
fn base_name<'a>(file: &'a str, ending: &str) -> &'a str {
    let name = file.rsplit('/').next().unwrap_or(file);
    name.strip_suffix(ending).unwrap_or(name)
}

/// A view's file read whole: its setup's items, with the screen or the component last, its template in it.
///
/// # Errors
///
/// The mistakes of its markup, of its setup, and of each piece of code it holds.
pub fn parse_view(text: &str, file: &Arc<str>) -> Result<Vec<Item>> {
    on_stack(|| read_view(text, file, None))
}

/// Every piece of code a view holds, its setup and what its template binds, each with its place in the file: `skelpy
/// move` renames what a view names with them, as it does in a module.
///
/// # Errors
///
/// The mistakes of the view, as `parse_view` says them.
pub fn view_code(text: &str, file: &Arc<str>) -> Result<Vec<(String, Span)>> {
    let pieces = Pieces::default();
    on_stack(|| read_view(text, file, Some(&pieces)))?;
    Ok(pieces.into_inner().unwrap_or_default())
}

fn read_view(text: &str, file: &Arc<str>, pieces: Option<&Pieces>) -> Result<Vec<Item>> {
    let source = read_source(text);
    check_order(&source, Some(file))?;
    let source: Vec<char> = source.chars().collect();
    let name = base_name(file, ".skyview").to_string();
    let mut reader = Reader { src: &source, i: 0, line: 1, col: 1, first: first_line(file) };
    let mut blocks = reader.blocks()?;
    let Some(setup_at) = blocks.iter().position(|block| block.tag == "skelpy") else {
        return fail_help(&first_line(file), format!("{file} has no <skelpy setup>"), "<skelpy setup> ... </skelpy>");
    };
    let Some(template_at) = blocks.iter().position(|block| block.tag == "template") else {
        return fail_help(&first_line(file), format!("{file} has no <template>"), "<template> ... </template>");
    };
    let setup = &blocks[setup_at];
    let words: Vec<&str> = setup.attrs.iter().map(|attr| attr.name.as_str()).collect();
    if !words.contains(&"setup") {
        return fail(&setup.span, "the block of Skelpy in a view is <skelpy setup>");
    }
    if let Some(word) = words.iter().find(|word| !["setup", "screen", "home"].contains(word)) {
        return fail(&setup.span, format!("<skelpy setup> takes screen and home, and not {word}"));
    }
    let screen = words.contains(&"screen");
    let home = words.contains(&"home");
    if home && !screen {
        return fail(&setup.span, "home is said of a screen: <skelpy setup screen home>");
    }
    let capital = name.starts_with(|c: char| c.is_ascii_uppercase()) && name.chars().all(|c| c.is_ascii_alphanumeric());
    if !capital {
        return fail(
            &first_line(file),
            format!(
                "{name} is not the name of a screen or a component: it starts with a capital letter, as a tag that uses it does"
            ),
        );
    }
    let head = ViewHead { name, screen, span: first_line(file) };
    if let Some(mut pieces) = pieces.and_then(|pieces| pieces.lock().ok()) {
        pieces.push((setup.body.clone(), setup.body_at.clone()));
    }
    // What is wrong in the setup and in each element is told together.
    let mut found = Found::default();
    let mut items = parse_setup(&setup.body, &setup.body_at, &head).unwrap_or_else(|err| {
        found.push(err);
        Vec::new()
    });
    let template = blocks.swap_remove(template_at);
    let roots = template.children.iter().filter(|node| matches!(node, RawNode::El(_))).count();
    let loose = template.children.iter().any(|node| matches!(node, RawNode::Text { s, .. } if !js_trim(s).is_empty()));
    if roots != 1 || loose {
        let help = "put what it shows inside one element";
        found.err(&template.span, "a <template> holds one element, the root", Some(help.into()));
    }
    let ui = Template { screen, pieces, found: RefCell::default() }.read_whole(template.children, &mut found);
    found.settle()?;
    match items.last_mut().map(|view| &mut view.kind) {
        Some(ItemKind::Screen(view)) => {
            view.ui = ui;
            view.home = home;
        }
        Some(ItemKind::Component(ast::Component { ui: own, .. })) => *own = ui,
        _ => {}
    }
    Ok(items)
}

/// An icon, `icons/Trash.svg`: a component with no props, named by its file, whose root is its `<svg>`.
///
/// # Errors
///
/// The mistakes of its markup.
pub fn parse_icon(text: &str, file: &Arc<str>) -> Result<Item> {
    on_stack(|| read_icon(text, file))
}

fn read_icon(text: &str, file: &Arc<str>) -> Result<Item> {
    let source: Vec<char> = read_source(text).chars().collect();
    let name = base_name(file, ".svg").to_string();
    let root = Reader { src: &source, i: 0, line: 1, col: 1, first: first_line(file) }.svg()?;
    let mut found = Found::default();
    let icon = Template { screen: false, pieces: None, found: RefCell::default() };
    let ui = icon.read_whole(vec![root], &mut found);
    found.settle()?;
    let kind = ItemKind::Component(ast::Component { name, params: Vec::new(), own: Vec::new(), ui });
    Ok(Item { span: first_line(file), kind, exported: false })
}

struct Raw {
    tag: String,
    attrs: Vec<RawAttr>,
    children: Vec<RawNode>,
    span: Span,
}

#[derive(Clone)]
struct RawAttr {
    name: String,
    value: Option<String>,
    span: Span,
    value_at: Span,
}

enum RawNode {
    El(Raw),
    Text { s: String, span: Span },
}

// The markup of a template, as the tree a screen has.
struct Template<'p> {
    screen: bool,
    /// Each piece of code read, with its place, while `view_code` asks for them.
    pieces: Option<&'p Pieces>,
    /// The mistakes of its elements: one in an element hides what is inside it, and not what is beside it.
    found: RefCell<Found>,
}

/// The pieces of code of a view, each with its place in the file.
type Pieces = std::sync::Mutex<Vec<(String, Span)>>;

impl Template<'_> {
    // A piece of code read at its place, and kept when the pieces are asked for.
    fn read<T>(&self, source: &str, at: &Span, parse: impl FnOnce(&str, &Span) -> Result<T>) -> Result<T> {
        if let Some(mut pieces) = self.pieces.and_then(|pieces| pieces.lock().ok()) {
            pieces.push((source.to_string(), at.clone()));
        }
        parse(source, at)
    }

    // The nodes of a template, and the mistakes of its elements, added to `found`.
    fn read_whole(self, raw: Vec<RawNode>, found: &mut Found) -> Vec<Ui> {
        let ui = self.nodes(raw);
        found.attempt(self.found.into_inner().settle());
        ui
    }

    // What was read, or, when it has a mistake, which is told with the others, what stands in its place.
    fn kept<T>(&self, read: Result<T>, instead: impl FnOnce() -> T) -> T {
        read.unwrap_or_else(|err| {
            self.found.borrow_mut().push(err);
            instead()
        })
    }

    fn placed(&self, el: Raw) -> Ui {
        let span = el.span.clone();
        self.kept(self.element(el), || Ui { span, kind: UiKind::Text(Vec::new()) })
    }

    // The condition of an `s-if` or an `s-else-if`.
    fn condition(&self, cond: &RawAttr) -> Expr {
        let read = Self::code(cond).and_then(|code| self.read(&code, &cond.value_at, parse_condition_at));
        self.kept(read, || Expr::new(cond.span.clone(), ExprKind::Bool(true)))
    }

    fn nodes(&self, raw: Vec<RawNode>) -> Vec<Ui> {
        let mut out: Vec<Ui> = Vec::new();
        // `s-if`, `s-else-if`, and `s-else` are one `if`, read from the elements that stand side by side: `chain`
        // is the path, from the last node of `out`, to the last `if` of the chain, whose `else` an element may be.
        let mut chain: Option<usize> = None;
        for node in raw {
            let el = match node {
                RawNode::Text { s, span } => {
                    if js_trim(&s).is_empty() {
                        continue;
                    }
                    chain = None;
                    // Blank space is one space, as a browser shows it; each hole is read where it is written.
                    let read = self.parts(&s, &span).and_then(|parts| {
                        let shown = parts.into_iter().map(|part| match part {
                            Part::Lit(s) => Ok(Part::Lit(entities(&collapse(&s), &span)?)),
                            other @ Part::Expr(_) => Ok(other),
                        });
                        shown.collect::<Result<Vec<_>>>()
                    });
                    let parts = self.kept(read, Vec::new);
                    out.push(Ui { span, kind: UiKind::Text(parts) });
                    continue;
                }
                RawNode::El(el) => el,
            };
            let cond =
                el.attrs.iter().find(|attr| matches!(attr.name.as_str(), "s-if" | "s-else-if" | "s-else")).cloned();
            match cond {
                Some(cond) if cond.name == "s-if" => {
                    let test = self.condition(&cond);
                    let then = vec![self.placed(el)];
                    out.push(Ui { span: cond.span, kind: UiKind::If { cond: test, then, els: Vec::new() } });
                    chain = Some(0);
                }
                Some(cond) => {
                    let Some(depth) = chain else {
                        let said = format!("{} follows an element with s-if or s-else-if", cond.name);
                        self.found.borrow_mut().err(&cond.span, said, None);
                        continue;
                    };
                    // The last `if` of the chain, whose `else` this element is.
                    let mut last = out.last_mut().expect("the chain");
                    for _ in 0..depth {
                        let UiKind::If { els, .. } = &mut last.kind else { unreachable!("a chain of ifs") };
                        last = els.last_mut().expect("the chain");
                    }
                    if cond.name == "s-else" {
                        if cond.value.is_some() {
                            let help = "s-else-if=\"...\"".to_string();
                            self.found.borrow_mut().err(&cond.span, "s-else takes no condition", Some(help));
                        }
                        let element = self.placed(el);
                        let UiKind::If { els, .. } = &mut last.kind else { unreachable!("a chain of ifs") };
                        *els = vec![element];
                        chain = None;
                    } else {
                        let test = self.condition(&cond);
                        let then = vec![self.placed(el)];
                        let next = Ui { span: cond.span, kind: UiKind::If { cond: test, then, els: Vec::new() } };
                        let UiKind::If { els, .. } = &mut last.kind else { unreachable!("a chain of ifs") };
                        *els = vec![next];
                        chain = Some(depth + 1);
                    }
                }
                None => {
                    chain = None;
                    out.push(self.placed(el));
                }
            }
        }
        out
    }

    // An element, with `s-for` around it when it has one.
    fn element(&self, el: Raw) -> Result<Ui> {
        let each = el.attrs.iter().find(|attr| attr.name == "s-for").cloned();
        let node = self.plain(el)?;
        let Some(each) = each else { return Ok(node) };
        let head = self.read(&Self::code(&each)?, &each.value_at, parse_for_at)?;
        let mut children = vec![node];
        unpack_drawn(&head, &mut children)?;
        Ok(Ui { span: each.span, kind: UiKind::For { head: Box::new(head), children } })
    }

    #[allow(clippy::too_many_lines)]
    fn plain(&self, el: Raw) -> Result<Ui> {
        if el.tag == "slot" {
            if self.screen {
                return fail_help(
                    &el.span,
                    "a screen is given nothing to show, and has no <slot>",
                    "a component has slots",
                );
            }
            if let Some(attr) = el.attrs.iter().find(|attr| attr.name != "name") {
                return fail(&attr.span, format!("a <slot> takes a name, and not {}", attr.name));
            }
            let name = el
                .attrs
                .iter()
                .find(|attr| attr.name == "name")
                .and_then(|attr| attr.value.clone())
                .unwrap_or_default();
            let children = self.nodes(el.children);
            return Ok(Ui { span: el.span, kind: UiKind::Slot { name, children } });
        }
        if el.tag.starts_with(|c: char| c.is_ascii_uppercase()) {
            return self.component(el);
        }
        if FORBIDDEN.contains(&el.tag.as_str()) {
            let help = if el.tag == "style" || el.tag == "link" {
                "style \"file.css\" in the setup brings a stylesheet"
            } else {
                "a view runs no code of its own and loads nothing but its files"
            };
            return fail_help(&el.span, format!("a view does not hold <{}>", el.tag), help);
        }
        let (mut attrs, mut on) = (Vec::new(), Vec::new());
        let (mut model, mut scroll, mut form, mut live_ms) = (None, None, false, None);
        for attr in &el.attrs {
            if matches!(attr.name.as_str(), "s-if" | "s-else-if" | "s-else" | "s-for") {
                continue;
            }
            if let Some(event) = attr.name.strip_prefix('@') {
                if !EVENTS.contains(&event) {
                    let all: Vec<String> = EVENTS.iter().map(|name| format!("@{name}")).collect();
                    return fail_help(&attr.span, format!("@{event} is not an event of a view"), all.join(", "));
                }
                let (action, when) = self.on(attr)?;
                on.push(On { event: event.to_string(), action, when, span: attr.span.clone() });
            } else if attr.name == "s-model" {
                let mut path = js_trim(Self::value(attr)?).split('.').map(str::to_string);
                let is_name = |name: &String| {
                    name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                };
                let (name, fields) = (path.next().unwrap_or_default(), path.collect::<Vec<_>>());
                if !is_name(&name) || !fields.iter().all(is_name) {
                    return fail_help(
                        &attr.value_at,
                        "s-model names a local or an own value of the view, or a field of one",
                        "s-model=\"name\", or s-model=\"draft.name\"",
                    );
                }
                model = Some(Model { name, fields, span: attr.value_at.clone(), kind: None });
            } else if attr.name == "s-scroll" {
                scroll = Some(js_trim(Self::value(attr)?).to_string());
            } else if attr.name == "s-form" {
                if attr.value.is_some() {
                    return fail(&attr.span, "s-form takes no value");
                }
                form = true;
            } else if attr.name == "s-live" {
                live_ms = Some(Self::duration(attr)?);
            } else if attr.name.starts_with("s-") {
                return fail_help(
                    &attr.span,
                    format!("{} is not an attribute of a view", attr.name),
                    "s-if, s-else-if, s-else, s-for, s-model, s-scroll, s-form, s-live",
                );
            } else {
                attrs.push(self.attr(attr)?);
            }
        }
        // `class` and `:class` are one class, the static one first, as `style` and `:style` are; any other attribute is
        // written once.
        let mut i = 0;
        while i < attrs.len() {
            let first = attrs.iter().position(|other: &Attr| other.name == attrs[i].name).expect("itself");
            if first == i {
                i += 1;
                continue;
            }
            let (a, b) = (attrs[first].clone(), attrs.remove(i));
            if a.name != "class" && a.name != "style" {
                return fail(&b.span, format!("{} is written twice on <{}>", a.name, el.tag));
            }
            let joint = Part::Lit(if a.name == "class" { " " } else { "; " }.to_string());
            let (one, two) = if a.bound { (b.parts, a.parts) } else { (a.parts, b.parts) };
            let parts = one.into_iter().chain([joint]).chain(two).collect();
            attrs[first] = Attr { name: a.name, parts, bound: true, span: a.span };
        }
        if live_ms.is_some() && !on.iter().any(|item| item.event == "input") {
            return fail(&el.span, "s-live says how long @input waits, and the element has no @input");
        }
        if let Some(model) = &model
            && !["input", "textarea", "select"].contains(&el.tag.as_str())
        {
            return fail(
                &model.span,
                format!("s-model is of an input, a textarea, or a select, and not of a <{}>", el.tag),
            );
        }
        let children = self.nodes(el.children);
        let node = El { tag: el.tag, attrs, on, model, scroll, form, live_ms, children, resets: None };
        Ok(Ui { span: el.span, kind: UiKind::El(Box::new(node)) })
    }

    // A component used: its props by `:name`, its actions by `@name`, the attributes that fall through to its root, and
    // what is given to its slots, by `<template #name>` or between its tags.
    fn component(&self, el: Raw) -> Result<Ui> {
        let (mut args, mut attrs) = (Vec::new(), Vec::new());
        for attr in &el.attrs {
            if matches!(attr.name.as_str(), "s-if" | "s-else-if" | "s-else" | "s-for") {
                continue;
            }
            if let Some(prop) = attr.name.strip_prefix(':') {
                let expr = self.read(&Self::code(attr)?, &attr.value_at, parse_expr_at)?;
                args.push(Arg { name: prop.to_string(), expr: Some(expr), action: None, span: attr.span.clone() });
            } else if let Some(event) = attr.name.strip_prefix('@') {
                let action = Some(self.action(attr)?);
                args.push(Arg { name: format!("on_{event}"), expr: None, action, span: attr.span.clone() });
            } else if attr.name.starts_with("s-") {
                return fail_help(
                    &attr.span,
                    format!("{} is not given to a component", attr.name),
                    "put it on an element around it",
                );
            } else {
                attrs.push(self.attr(attr)?);
            }
        }
        let mut slots: Vec<Slot> = Vec::new();
        let mut loose = Vec::new();
        for child in el.children {
            match child {
                RawNode::El(inner) if inner.tag == "template" => {
                    let named = inner.attrs.iter().find(|attr| attr.name.starts_with('#'));
                    let Some(named) = named.filter(|_| inner.attrs.len() == 1) else {
                        return fail_help(
                            &inner.span,
                            "a <template> in a component's tags names its slot, and nothing else",
                            "<template #actions> ... </template>",
                        );
                    };
                    let name = named.name[1..].to_string();
                    if slots.iter().any(|slot| slot.name == name) {
                        return fail(&inner.span, format!("the slot {name} is given twice"));
                    }
                    slots.push(Slot { name, children: self.nodes(inner.children) });
                }
                other => loose.push(other),
            }
        }
        let rest = self.nodes(loose);
        if !rest.is_empty() {
            slots.push(Slot { name: String::new(), children: rest });
        }
        Ok(Ui { span: el.span, kind: UiKind::Component { name: el.tag, args, attrs, slots } })
    }

    // A plain attribute: a text with holes, or `:name`, a value. An address is never code, and an `on...` is code.
    fn attr(&self, attr: &RawAttr) -> Result<Attr> {
        let bound = attr.name.starts_with(':');
        let name = if bound { &attr.name[1..] } else { attr.name.as_str() };
        // `@click="buy()" when not sold_out`: the condition is inside the quotes.
        if name == "when" && attr.value.as_deref().is_none_or(str::is_empty) && !bound {
            return fail_help(
                &attr.span,
                "when is part of an event's value, inside its quotes",
                "@click=\"buy() when not sold_out\"",
            );
        }
        // An attribute of HTML is in lower case; one of SVG may not be, `viewBox`, or have its space, `xlink:href`.
        if !attribute_name(name) {
            return fail(&attr.span, format!("{} is not an attribute a view writes", attr.name));
        }
        if name.starts_with("v-") {
            return fail_help(
                &attr.span,
                format!("{name} is not an attribute a view writes"),
                "a view's own attributes start with s-, and none of them puts markup into the page",
            );
        }
        let lower = name.to_lowercase();
        // An animation of SVG that sets an address sets it to what it says, code included.
        if lower == "attributename" && attr.value.as_deref().unwrap_or("").to_lowercase().ends_with("href") {
            return fail_help(
                &attr.span,
                "an animation does not set an address",
                "show the element with s-if, or bind the address with :href",
            );
        }
        if lower.starts_with("on") {
            return fail_help(
                &attr.span,
                format!("{name} runs code, and a view acts by @{} or another event of its own", &name[2..]),
                "@click=\"...\"",
            );
        }
        if name == "srcdoc" {
            return fail(&attr.span, "srcdoc puts markup into the page, which a view does not do");
        }
        if bound {
            let expr = self.read(&Self::code(attr)?, &attr.value_at, parse_expr_at)?;
            return Ok(Attr {
                name: name.to_string(),
                parts: vec![Part::Expr(expr)],
                bound: true,
                span: attr.span.clone(),
            });
        }
        let value = attr.value.clone().unwrap_or_default();
        // An address is of the web, `mailto:`, or a path of the program; any other scheme may run code.
        if ADDRESSES.contains(&lower.as_str())
            && let Some(scheme) = scheme_of(&value)
            && !["http", "https", "mailto"].contains(&scheme.to_lowercase().as_str())
        {
            return fail(
                &attr.value_at,
                format!("{name} is an address of the web, mailto:, or a path, and not {scheme}:"),
            );
        }
        let parts = if attr.value.is_none() {
            Vec::new()
        } else {
            self.parts(&value, &attr.value_at)?
                .into_iter()
                .map(|part| match part {
                    Part::Lit(s) => Ok(Part::Lit(entities(&s, &attr.value_at)?)),
                    other @ Part::Expr(_) => Ok(other),
                })
                .collect::<Result<Vec<_>>>()?
        };
        Ok(Attr { name: name.to_string(), parts, bound: false, span: attr.span.clone() })
    }

    // An event's action, and the condition after `when` it waits on.
    fn on(&self, attr: &RawAttr) -> Result<(Action, Option<Expr>)> {
        let text = Self::code(attr)?;
        if !has_word(&text, "when") {
            return Ok((self.action(attr)?, None));
        }
        // A bare name is an event a component was given, called as it is: `on_close when open`.
        if let Some((name, rest)) = bare_when(&text) {
            let action = if name == "back" {
                Action::Back(attr.value_at.clone())
            } else {
                Action::Call { name, args: Vec::new(), span: attr.value_at.clone() }
            };
            let chars: Vec<char> = text.chars().collect();
            let before: String = chars[..rest].iter().collect();
            let after: String = chars[rest..].iter().collect();
            let when = self.read(&after, &advance(&attr.value_at, &before), parse_condition_at)?;
            return Ok((action, Some(when)));
        }
        self.read(&text, &attr.value_at, parse_on_at)
    }

    // An action: an effect called, `go`, `back`, an assignment, or the name of an action a component was given.
    fn action(&self, attr: &RawAttr) -> Result<Action> {
        let text = Self::code(attr)?;
        let word = js_trim(&text);
        let bare = word.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if bare {
            return Ok(if word == "back" {
                Action::Back(attr.value_at.clone())
            } else {
                Action::Call { name: word.to_string(), args: Vec::new(), span: attr.value_at.clone() }
            });
        }
        self.read(&text, &attr.value_at, parse_action_at)
    }

    // The value of an attribute that is Skelpy: a text in it may be written between single quotes.
    fn code(attr: &RawAttr) -> Result<String> {
        single_quoted(Self::value(attr)?, &attr.value_at)
    }

    fn value(attr: &RawAttr) -> Result<&str> {
        match attr.value.as_deref() {
            Some(value) if !js_trim(value).is_empty() => Ok(value),
            _ => fail_help(&attr.span, format!("{} needs a value", attr.name), format!("{}=\"...\"", attr.name)),
        }
    }

    fn duration(attr: &RawAttr) -> Result<i64> {
        let value = js_trim(Self::value(attr)?);
        let found = value.split_once('.').and_then(|(n, unit)| {
            let digits = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
            (digits && (unit == "ms" || unit == "s")).then_some((n, unit))
        });
        let Some((n, unit)) = found else {
            return fail_help(&attr.value_at, "s-live is a duration", "s-live=\"300.ms\"");
        };
        let n: i64 = n.parse().unwrap_or(i64::MAX);
        Ok(n.saturating_mul(if unit == "s" { 1000 } else { 1 }))
    }

    // A text with holes, `{seats} seats`: each hole read as an expression at its place.
    fn parts(&self, text: &str, at: &Span) -> Result<Vec<Part>> {
        let chars: Vec<char> = text.chars().collect();
        let mut parts = Vec::new();
        let mut lit = String::new();
        let mut i = 0;
        let place = |index: usize| advance(at, &chars[..index].iter().collect::<String>());
        while i < chars.len() {
            let ch = chars[i];
            if ch != '{' {
                if ch == '}' {
                    return fail_help(&place(i), "a } without its {", "a text writes } as &rbrace;, and { as &lbrace;");
                }
                lit.push(ch);
                i += 1;
                continue;
            }
            let Some(end) = closing(&chars, i) else {
                return fail_help(&place(i), "a hole that is not closed", "{expression}");
            };
            if !lit.is_empty() {
                parts.push(Part::Lit(std::mem::take(&mut lit)));
            }
            let inner: String = chars[i + 1..end].iter().collect();
            if js_trim(&inner).is_empty() {
                return fail(&place(i), "an empty hole");
            }
            let from = place(i + 1);
            parts.push(Part::Expr(self.read(&single_quoted(&inner, &from)?, &from, parse_expr_at)?));
            i = end + 1;
        }
        if !lit.is_empty() {
            parts.push(Part::Lit(lit));
        }
        Ok(parts)
    }
}

// An attribute's name as a view writes one: `^[A-Za-z][A-Za-z0-9-]*(:[A-Za-z][A-Za-z0-9-]*)?$`.
fn attribute_name(name: &str) -> bool {
    let word = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphabetic())
            && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    match name.split_once(':') {
        Some((first, second)) => word(first) && word(second),
        None => word(name),
    }
}

// The scheme an address starts with, `javascript`, after its blank space.
fn scheme_of(value: &str) -> Option<&str> {
    let value = value.trim_start_matches(js_space);
    let end = value.find(':')?;
    let scheme = &value[..end];
    let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    valid.then_some(scheme)
}

// Whether a text holds a word, as `\bword\b` finds it.
fn has_word(text: &str, word: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let target: Vec<char> = word.chars().collect();
    let inner = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (0..chars.len()).any(|at| {
        chars[at..].starts_with(&target)
            && (at == 0 || !inner(chars[at - 1]))
            && chars.get(at + target.len()).is_none_or(|c| !inner(*c))
    })
}

// `on_close when open`: the bare name, and where what follows `when` starts, as `^(\s*)([a-z_]\w*)\s+when\b` finds
// it, the index counted in characters.
fn bare_when(text: &str) -> Option<(String, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    while at < chars.len() && js_space(chars[at]) {
        at += 1;
    }
    let start = at;
    if !chars.get(at).is_some_and(|c| c.is_ascii_lowercase() || *c == '_') {
        return None;
    }
    while at < chars.len() && (chars[at].is_ascii_alphanumeric() || chars[at] == '_') {
        at += 1;
    }
    let name: String = chars[start..at].iter().collect();
    let spaces = at;
    while at < chars.len() && js_space(chars[at]) {
        at += 1;
    }
    if at == spaces || !chars[at..].starts_with(&['w', 'h', 'e', 'n']) {
        return None;
    }
    at += 4;
    if chars.get(at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_') {
        return None;
    }
    Some((name, at))
}

// Blank space as one space, as a browser shows it.
fn collapse(text: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in text.chars() {
        if js_space(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

// The characters HTML writes by name, `&amp;`, and by number, `&#39;`: any other name is a mistake.
fn entities(text: &str, at: &Span) -> Result<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&'
            && let Some((name, end)) = entity_at(&chars, i + 1)
        {
            let whole: String = chars[i..=end].iter().collect();
            if let Some(number) = name.strip_prefix('#') {
                let code = match number.strip_prefix('x') {
                    Some(hex) => u128::from_str_radix(hex, 16).unwrap_or(u128::MAX),
                    None => number.parse::<u128>().unwrap_or(u128::MAX),
                };
                let ch = u32::try_from(code).ok().and_then(char::from_u32).filter(|c| *c != '\0');
                let Some(ch) = ch else { return fail(at, format!("{whole} is not a character")) };
                out.push(ch);
            } else {
                let Some((_, found)) = NAMED.iter().find(|(named, _)| *named == name) else {
                    return fail_help(
                        at,
                        format!("{whole} is not a character a view names"),
                        "&amp; &lt; &gt; &quot; &apos; &nbsp; &lbrace; &rbrace;, or the character itself",
                    );
                };
                out.push_str(found);
            }
            i = end + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    Ok(out)
}

// After `&`: `#x` and hex digits, `#` and digits, or letters, then `;`; the name and the index of the `;`.
fn entity_at(chars: &[char], from: usize) -> Option<(String, usize)> {
    let mut at = from;
    let kind: fn(char) -> bool = if chars.get(at) == Some(&'#') {
        at += 1;
        if chars.get(at) == Some(&'x') {
            at += 1;
            |c: char| c.is_ascii_hexdigit()
        } else {
            |c: char| c.is_ascii_digit()
        }
    } else {
        |c: char| c.is_ascii_alphabetic()
    };
    let start = at;
    while at < chars.len() && kind(chars[at]) {
        at += 1;
    }
    (at > start && chars.get(at) == Some(&';')).then(|| (chars[from..at].iter().collect(), at))
}

// A Skelpy text written between single quotes, `'Ada'`, as `"Ada"`: each quote put in the place of the other, so every
// place in the value stays where it was.
fn single_quoted(text: &str, at: &Span) -> Result<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch != '\'' && ch != '"' {
            out.push(ch);
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < chars.len() && chars[end] != ch {
            end += if chars[end] == '\\' { 2 } else { 1 };
        }
        let before: String = chars[..i].iter().collect();
        if end >= chars.len() {
            return fail_help(&advance(at, &before), "a text that is not closed", format!("{ch}...{ch}"));
        }
        let inner: String = chars[i + 1..end].iter().collect();
        if ch == '\'' && inner.contains('"') {
            return fail_help(
                &advance(at, &before),
                "a text between single quotes holds no double quote",
                "write the attribute between single quotes, @click='name = \"Ada\"'",
            );
        }
        out.push('"');
        out.push_str(&inner);
        out.push('"');
        i = end + 1;
    }
    Ok(out)
}

// The place after `text`, read from `at`: a column for each character.
fn advance(at: &Span, text: &str) -> Span {
    let (mut line, mut col) = (at.line, at.col);
    for ch in text.chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    at.to(line, col)
}

// The index of the `}` that closes the hole at `start`, over the strings and the braces inside it.
fn closing(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = start;
    while i < text.len() {
        let ch = text[i];
        if ch == '\'' {
            // A text between single quotes is read whole: a brace inside it is the text's.
            i += 1;
            while i < text.len() && text[i] != '\'' {
                i += if text[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            // A text inside a hole has its own holes, which have their own braces.
            i += 1;
            while i < text.len() && text[i] != '"' {
                if text[i] == '\\' {
                    i += 1;
                } else if text[i] == '{' {
                    i = closing(text, i)?;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

struct Block {
    tag: String,
    attrs: Vec<RawAttr>,
    span: Span,
    body: String,
    body_at: Span,
    children: Vec<RawNode>,
}

// The markup of a view file, as elements and texts, each at its place.
struct Reader<'a> {
    src: &'a [char],
    i: usize,
    line: u32,
    col: u32,
    // The first place of the file, whose text every other is of.
    first: Span,
}

impl Reader<'_> {
    fn span(&self) -> Span {
        self.first.to(self.line, self.col)
    }

    fn step(&mut self, n: usize) {
        for _ in 0..n {
            let Some(ch) = self.src.get(self.i) else { return };
            if *ch == '\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += u32::try_from(ch.len_utf16()).unwrap_or(1);
            }
            self.i += 1;
        }
    }

    fn at(&self, text: &str) -> bool {
        (self.i..).zip(text.chars()).all(|(at, ch)| self.src.get(at) == Some(&ch))
    }

    fn find(&self, text: &str, from: usize) -> Option<usize> {
        let target: Vec<char> = text.chars().collect();
        (from..self.src.len()).find(|at| self.src[*at..].starts_with(&target))
    }

    fn space_here(&self) -> bool {
        self.src.get(self.i).is_some_and(|c| js_space(*c))
    }

    // The two blocks of the file, and nothing else but blank lines and comments around them.
    fn blocks(&mut self) -> Result<Vec<Block>> {
        let mut out: Vec<Block> = Vec::new();
        loop {
            self.space()?;
            if self.i >= self.src.len() {
                break;
            }
            let span = self.span();
            if !self.at("<") {
                return fail(&span, "a view holds <skelpy setup> and <template>, and nothing else outside them");
            }
            let (tag, attrs, _) = self.open_tag()?;
            if tag != "skelpy" && tag != "template" {
                return fail(
                    &span,
                    format!("a view holds <skelpy setup> and <template>, and not <{tag}> outside them"),
                );
            }
            if out.iter().any(|block| block.tag == tag) {
                let said = if tag == "skelpy" { "skelpy setup" } else { "template" };
                return fail(&span, format!("a view holds one <{said}>"));
            }
            if tag == "skelpy" {
                let body_at = self.span();
                let Some(end) = self.find("</skelpy>", self.i) else {
                    return fail_help(&span, "<skelpy setup> is not closed", "</skelpy>");
                };
                let body: String = self.src[self.i..end].iter().collect();
                self.step(end - self.i + "</skelpy>".len());
                out.push(Block { tag, attrs, span, body, body_at, children: Vec::new() });
            } else {
                if !attrs.is_empty() {
                    return fail(&span, "<template> takes no attribute");
                }
                let children = self.children("template")?;
                out.push(Block {
                    tag,
                    attrs: Vec::new(),
                    span: span.clone(),
                    body: String::new(),
                    body_at: span,
                    children,
                });
            }
        }
        Ok(out)
    }

    // The one `<svg>` of an icon's file, after what a file of SVG may start with.
    fn svg(&mut self) -> Result<RawNode> {
        loop {
            self.space()?;
            if self.at("<?") || self.at("<!DOCTYPE") || self.at("<!doctype") {
                let Some(end) = self.find(">", self.i) else {
                    return fail_help(&self.span(), "a declaration that is not closed", ">");
                };
                self.step(end + 1 - self.i);
            } else {
                break;
            }
        }
        let span = self.span();
        if !self.at("<svg") {
            return fail_help(&span, "an icon is one <svg> element", "<svg viewBox=\"0 0 24 24\"> ... </svg>");
        }
        let (_, attrs, closed) = self.open_tag()?;
        let children = if closed { Vec::new() } else { self.children("svg")? };
        self.space()?;
        if self.i < self.src.len() {
            return fail(&self.span(), "an icon is one <svg> element, and nothing after it");
        }
        Ok(RawNode::El(Raw { tag: "svg".into(), attrs, children, span }))
    }

    // Blank space and comments.
    fn space(&mut self) -> Result<()> {
        loop {
            if self.space_here() {
                self.step(1);
            } else if self.at("<!--") {
                let Some(end) = self.find("-->", self.i) else {
                    return fail_help(&self.span(), "a comment that is not closed", "-->");
                };
                self.step(end + 3 - self.i);
            } else {
                return Ok(());
            }
        }
    }

    fn open_tag(&mut self) -> Result<(String, Vec<RawAttr>, bool)> {
        self.step(1);
        let tag = self.name();
        if tag.is_empty() {
            return fail(&self.span(), "a tag without a name");
        }
        let mut attrs: Vec<RawAttr> = Vec::new();
        loop {
            while self.space_here() {
                self.step(1);
            }
            if self.at("/>") {
                self.step(2);
                return Ok((tag, attrs, true));
            }
            if self.at(">") {
                self.step(1);
                return Ok((tag, attrs, false));
            }
            if self.i >= self.src.len() {
                return fail(&self.span(), format!("<{tag}> is not closed with >"));
            }
            let span = self.span();
            let name = self.name();
            if name.is_empty() {
                let found = super::show::quoted(&self.src[self.i].to_string());
                return fail(&span, format!("unexpected {found} in <{tag}>"));
            }
            if attrs.iter().any(|attr| attr.name == name) {
                return fail(&span, format!("{name} is written twice in <{tag}>"));
            }
            let mut value = None;
            let mut value_at = span.clone();
            if self.at("=") {
                self.step(1);
                let quote = self.src.get(self.i).copied();
                let Some(quote) = quote.filter(|q| *q == '"' || *q == '\'') else {
                    return fail_help(
                        &self.span(),
                        format!("the value of {name} is written between quotes"),
                        format!("{name}=\"...\""),
                    );
                };
                self.step(1);
                value_at = self.span();
                let Some(end) = self.find(&quote.to_string(), self.i) else {
                    return fail(&value_at, format!("the value of {name} is not closed"));
                };
                value = Some(self.src[self.i..end].iter().collect());
                self.step(end - self.i + 1);
            }
            attrs.push(RawAttr { name, value, span, value_at });
        }
    }

    // A name of a tag or an attribute, `^[A-Za-z_:@#][A-Za-z0-9_:.@#-]*`, of at most 200 characters.
    fn name(&mut self) -> String {
        let window = &self.src[self.i..(self.i + 200).min(self.src.len())];
        let first = |c: &char| c.is_ascii_alphabetic() || matches!(c, '_' | ':' | '@' | '#');
        let rest = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '@' | '#' | '-');
        if !window.first().is_some_and(first) {
            return String::new();
        }
        let len = 1 + window[1..].iter().take_while(|c| rest(c)).count();
        let name: String = window[..len].iter().collect();
        self.step(len);
        name
    }

    // What is inside an element, up to its end tag.
    fn children(&mut self, parent: &str) -> Result<Vec<RawNode>> {
        let mut out = Vec::new();
        let mut text = String::new();
        let mut text_at = self.span();
        loop {
            if self.i >= self.src.len() {
                return fail_help(&self.span(), format!("<{parent}> is not closed"), format!("</{parent}>"));
            }
            if self.at("<!--") {
                if !text.is_empty() {
                    out.push(RawNode::Text { s: std::mem::take(&mut text), span: text_at.clone() });
                }
                self.space()?;
                text_at = self.span();
                continue;
            }
            if self.at("</") {
                if !text.is_empty() {
                    out.push(RawNode::Text { s: std::mem::take(&mut text), span: text_at.clone() });
                }
                let span = self.span();
                self.step(2);
                let name = self.name();
                while self.space_here() {
                    self.step(1);
                }
                if !self.at(">") {
                    return fail(&self.span(), format!("</{name}> is not closed with >"));
                }
                self.step(1);
                if name != parent {
                    return fail_help(&span, format!("</{name}> closes <{parent}>"), format!("</{parent}>"));
                }
                return Ok(out);
            }
            if self.at("<") {
                if !text.is_empty() {
                    out.push(RawNode::Text { s: std::mem::take(&mut text), span: text_at.clone() });
                }
                let span = self.span();
                let (tag, attrs, closed) = self.open_tag()?;
                let children = if closed || VOID.contains(&tag.as_str()) { Vec::new() } else { self.children(&tag)? };
                out.push(RawNode::El(Raw { tag, attrs, children, span }));
                text_at = self.span();
                continue;
            }
            if text.is_empty() {
                text_at = self.span();
            }
            // A hole is read whole, so a < inside it, `{a < b}`, is not taken for a tag.
            if self.src[self.i] == '{' {
                let Some(end) = closing(self.src, self.i) else {
                    return fail_help(&self.span(), "a hole that is not closed", "{expression}");
                };
                text.extend(&self.src[self.i..=end]);
                self.step(end + 1 - self.i);
                continue;
            }
            text.push(self.src[self.i]);
            self.step(1);
        }
    }
}
