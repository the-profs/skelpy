//! The nodes of a screen with each component put in its place: a copy of the component's nodes, with its arguments in
//! place of its parameters, what it was given in place of its slots, and the attributes that fall through on its root.
//! Each instance's own values are renamed for it, and kept on it. And a screen's or a component's derived values,
//! worked out again where each is read, and the names a component reads, which it is given or the program declares.

use super::fresh::{copy, copy_condition};
use super::given::Said;
use super::json::reads_of;
use super::once;
use super::program::Program;
use super::walk::{
    bound_by, each_ui, free_places, inner_uis, inner_uis_mut, renew, renew_ui, ui_actions, ui_actions_mut, ui_exprs,
    ui_exprs_mut,
};
use crate::errors::suggest::{Slip, slip};
use crate::errors::{CompileError, Found, Result, Span, fail, fail_help};
use crate::syntax::ast::{
    self, Action, Arg, Attr, Expr, ExprKind, Given, Model, OwnValue, Part, SType, Stmt, StmtKind, TUPLE, Ui, UiKind,
    WidgetOn, WidgetUse,
};
use crate::syntax::show::{AGAIN, written_name};
use crate::text::own_name;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// The names a program's components and setups make for what they copy, and its functions for what they are given,
/// numbered in the order the program is read, so a program gives the same names each time it is compiled, whatever
/// else was compiled before.
#[derive(Debug, Default)]
pub struct Made {
    names: Cell<u32>,
    once: Cell<u32>,
}

impl Made {
    /// None made yet.
    #[must_use]
    pub fn new() -> Made {
        Made::default()
    }

    // A name made for a copy, with the mark of a name the compiler makes, which a program cannot write and which every
    // mistake and report takes away (`show::as_written`): the mark twice, so it is no local that `fresh.rs` numbers.
    pub(super) fn fresh(&self, name: &str) -> String {
        format!("{name}{AGAIN}{AGAIN}{}", next(&self.names))
    }

    // The number of a value that a page works out once (`once`).
    pub(super) fn number(&self) -> u32 {
        next(&self.once)
    }
}

fn next(of: &Cell<u32>) -> u32 {
    of.set(of.get() + 1);
    of.get()
}

// What a component is given: an expression for each parameter that is not an action, and an action for each that is.
// `owns` renames a component's own values for one instance, which its actions assign by name.
#[derive(Default)]
struct Subst {
    exprs: HashMap<String, Expr>,
    actions: HashMap<String, Action>,
    owns: HashMap<String, String>,
}

impl Subst {
    // What a node inside reads, with the names bound around it, each by the name it has in the copy.
    fn with(&self, names: impl IntoIterator<Item = (String, String)>, span: &Span) -> Subst {
        let exprs = with_names(&self.exprs, names, span);
        Subst { exprs, actions: self.actions.clone(), owns: self.owns.clone() }
    }
}

// What is given for the names of a copy, and what each name bound around a node is in it.
fn with_names(
    exprs: &HashMap<String, Expr>,
    names: impl IntoIterator<Item = (String, String)>,
    span: &Span,
) -> HashMap<String, Expr> {
    let bound = names.into_iter().map(|(old, new)| (old, Expr::new(span.clone(), ExprKind::Name(new))));
    exprs.clone().into_iter().chain(bound).collect()
}

/// The attributes that fall through to a component's root when it does not take them as props.
fn falls_through(name: &str) -> bool {
    let named = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
    };
    matches!(name, "class" | "style" | "id" | "title" | "role") || named("aria-") || named("data-")
}

/// The nodes of a screen with each component put in its place, and each widget used, but for one that is a mistake,
/// which is found and left out: a component that is not one, that holds itself, that nests too deep, or that is not given what it takes.
pub fn expand_ui(
    ui: Vec<Ui>,
    prog: &Program,
    made: &Made,
    depth: usize,
    chain: &[String],
    found: &mut Found,
) -> Vec<Ui> {
    let mut out = Vec::with_capacity(ui.len());
    for mut node in ui {
        let UiKind::Component { name, .. } = &node.kind else {
            for inner in inner_uis_mut(&mut node) {
                *inner = expand_ui(std::mem::take(inner), prog, made, depth, chain, found);
            }
            out.push(node);
            continue;
        };
        let made = match prog.widget(name) {
            Some(widget) => widget_node(prog, widget, node),
            None => component_node(node, prog, made, depth, chain, found),
        };
        match made {
            Ok(node) => out.push(node),
            Err(err) => found.push(err),
        }
    }
    out
}

fn component_node(
    node: Ui,
    prog: &Program,
    made: &Made,
    depth: usize,
    chain: &[String],
    found: &mut Found,
) -> Result<Ui> {
    let span = node.span.clone();
    let UiKind::Component { name, args, attrs, slots } = node.kind else { unreachable!() };
    let Some(component) = prog.component(&name) else {
        return Err(prog.unknown("component", &name, &span, prog.components.keys()));
    };
    if let Some(at) = chain.iter().position(|one| *one == name) {
        let path: Vec<&str> = chain[at..].iter().map(String::as_str).chain([name.as_str()]).collect();
        return fail_help(
            &span,
            format!("component {name} holds itself: {}", path.join(" -> ")),
            "a component shows what it is given, and a list of them is a for",
        );
    }
    if depth > 8 {
        return fail(&span, "component nesting is too deep");
    }
    let mut subst = bind_component(component, args, &attrs, &span, made)?;
    let mut renamed: Vec<(String, String)> = Vec::new();
    for own in &component.own {
        if let StmtKind::Own { name, .. } = &own.kind {
            renamed.push((name.clone(), made.fresh(name)));
        }
    }
    for (own, new) in &renamed {
        subst.exprs.insert(own.clone(), Expr::new(span.clone(), ExprKind::Name(new.clone())));
        subst.owns.insert(own.clone(), new.clone());
    }
    let mut owns = Vec::new();
    for own in &component.own {
        if let StmtKind::Own { name, ty, expr } = &own.kind {
            let mut expr = expr.clone();
            renew(&mut expr);
            copy(&mut expr, &subst.exprs, made);
            owns.push(OwnValue { name: subst.owns[name].clone(), ty: ty.clone(), expr });
        }
    }
    let mut body = component.ui.clone();
    renew_ui(&mut body);
    once::number_again(&mut body, made);
    for child in &mut body {
        subst_ui(child, &subst, made);
    }
    // What the component is given for its slots is the user's, put in place where the user wrote it: a Card in the
    // slot of a Card is two cards, and not a card that holds itself.
    let mut given = Vec::new();
    for slot in slots {
        given.push((slot.name, expand_ui(slot.children, prog, made, depth, chain, found)));
    }
    let mut body = fill_slots(body, component, &given, &span)?;
    fall_through(&mut body, component, attrs)?;
    let props = component
        .params
        .iter()
        .filter(|param| param.ty.name != "Action")
        .filter_map(|param| {
            subst.exprs.get(&param.name).map(|expr| Given {
                name: param.name.clone(),
                expr: expr.clone(),
                ty: param.ty.clone(),
            })
        })
        .collect();
    let mut inner = chain.to_vec();
    inner.push(name);
    let children = expand_ui(body, prog, made, depth + 1, &inner, found);
    Ok(Ui { span, kind: UiKind::Given { component: component.name.clone(), props, owns, children } })
}

// A widget used: each prop it is given, each event's action, and the attributes of its frame. It is given nothing to
// show inside it, which it draws itself, and each prop it takes that is not an Option.
fn widget_node(prog: &Program, widget: &ast::Widget, node: Ui) -> Result<Ui> {
    let span = node.span;
    let UiKind::Component { args, attrs, slots, .. } = node.kind else { unreachable!() };
    let short = own_name(&widget.name);
    if !slots.is_empty() {
        return fail_help(
            &span,
            format!("{short} draws what it shows itself, and is given nothing inside it"),
            format!("<{short} ... />"),
        );
    }
    let mut found = Found::default();
    let mut props: Vec<Given> = Vec::new();
    let mut on = Vec::new();
    let given = widget.props.iter().map(|one| format!(":{}", one.name));
    let takes: Vec<String> = given.chain(widget.events.iter().map(|one| format!("@{}", one.name))).collect();
    let mut is_slip = false;
    for arg in args {
        let event = arg.name.strip_prefix("on_").and_then(|name| widget.events.iter().find(|one| one.name == name));
        let asked = widget.props.iter().find(|one| one.name == arg.name);
        match (arg, event, asked) {
            (Arg { action: Some(action), span, .. }, Some(event), _) => {
                let params = event.params.clone();
                // A widget gives a list of what its event takes.
                let kinds = params.iter().map(|param| param.ty.clone()).collect();
                let all = SType { name: TUPLE.into(), args: kinds, span: span.clone() };
                let reads = reads_of(prog, Said::new(&all)).ok().map(Arc::new);
                on.push(WidgetOn { event: event.name.clone(), params, reads, action, span });
            }
            (Arg { expr: Some(expr), .. }, _, Some(asked)) => {
                props.push(Given { name: asked.name.clone(), expr, ty: asked.ty.clone() });
            }
            (arg, ..) => {
                is_slip = true;
                found.push(not_taken(short, &arg, &takes));
            }
        }
    }
    for prop in widget.props.iter().filter(|_| !is_slip) {
        if prop.ty.name != "Option" && !props.iter().any(|given| given.name == prop.name) {
            found.err(&span, format!("{short} needs {}", prop.name), Some(format!(":{}=\"...\"", prop.name)));
        }
    }
    found.settle()?;
    for attr in &attrs {
        if !falls_through(&attr.name) {
            return fail_help(
                &attr.span,
                format!("{short} takes no {}", attr.name),
                "a widget takes its props, with :, and class, style, id, title, role, aria-*, and data-* for its frame",
            );
        }
    }
    let address = widget.address.clone().unwrap_or_default();
    Ok(Ui { span, kind: UiKind::Widget(Box::new(WidgetUse { name: widget.name.clone(), address, props, on, attrs })) })
}

// A component's `<slot>`s with what its user gave them, which is written in the user's names and is not substituted,
// or what the slot holds when it was given nothing.
fn fill_slots(body: Vec<Ui>, component: &ast::Component, given: &[(String, Vec<Ui>)], span: &Span) -> Result<Vec<Ui>> {
    fn fill(nodes: Vec<Ui>, given: &[(String, Vec<Ui>)], used: &mut HashSet<String>) -> Vec<Ui> {
        let mut out = Vec::new();
        for mut node in nodes {
            if let UiKind::Slot { name, children } = node.kind {
                used.insert(name.clone());
                match given.iter().find(|(slot, _)| *slot == name) {
                    Some((_, mine)) => {
                        let mut mine = mine.clone();
                        renew_ui(&mut mine);
                        out.extend(mine);
                    }
                    None => out.extend(fill(children, given, used)),
                }
                continue;
            }
            for inner in inner_uis_mut(&mut node) {
                *inner = fill(std::mem::take(inner), given, used);
            }
            out.push(node);
        }
        out
    }
    let mut used = HashSet::new();
    let out = fill(body, given, &mut used);
    for (slot, _) in given {
        if used.contains(slot) {
            continue;
        }
        return Err(if slot.is_empty() {
            CompileError::new(
                span.clone(),
                format!("{} has no <slot>, and is given what to show inside it", component.name),
            )
            .help(format!("<{} ... />", component.name))
        } else {
            CompileError::new(span.clone(), format!("{} has no slot {slot}", component.name))
        });
    }
    Ok(out)
}

// The attributes a component's user wrote that it does not take as props, on its root: `class` and `style` added to
// the root's own, any other in place of the root's.
fn fall_through(body: &mut [Ui], component: &ast::Component, attrs: Vec<Attr>) -> Result<()> {
    let rest: Vec<Attr> = attrs.into_iter().filter(|attr| !component.takes(&attr.name)).collect();
    if rest.is_empty() {
        return Ok(());
    }
    let mut root = match body {
        [Ui { kind: UiKind::El(el), .. }] => Some(el),
        _ => None,
    };
    for attr in rest {
        if !falls_through(&attr.name) {
            return fail_help(
                &attr.span,
                format!("{} takes no {}", component.name, attr.name),
                "a component takes its props, and class, style, id, title, role, aria-*, and data-* for its root",
            );
        }
        let Some(root) = root.as_mut() else {
            return fail_help(
                &attr.span,
                format!("the root of {} is not one element, so {} has nowhere to go", component.name, attr.name),
                "put what it shows inside one element",
            );
        };
        match root.attrs.iter().position(|mine| mine.name == attr.name) {
            Some(at) if attr.name == "class" || attr.name == "style" => {
                let there = &mut root.attrs[at];
                there.parts.push(Part::Lit(if attr.name == "class" { " " } else { "; " }.into()));
                there.parts.extend(attr.parts);
                there.bound |= attr.bound;
            }
            Some(at) => root.attrs[at] = attr,
            None => root.attrs.push(attr),
        }
    }
    Ok(())
}

// What a component or a widget is given by a name, as its user writes it, `:order` or `@open`.
fn written_as(name: &str, is_action: bool) -> String {
    match name.strip_prefix("on_") {
        Some(event) if is_action => format!("@{event}"),
        _ => format!(":{name}"),
    }
}

// What it is given that it does not take, with the nearest of what it takes, or else all of it.
fn not_taken(of: &str, arg: &Arg, takes: &[String]) -> CompileError {
    let written = written_as(&arg.name, arg.action.is_some());
    let (sign, name) = written.split_at(1);
    let near = slip(&arg.span, name, takes.iter().filter_map(|one| one.strip_prefix(sign)));
    let all = || (!takes.is_empty()).then(|| format!("it is given {}", takes.join(", ")));
    let what = if sign == "@" { "event" } else { "prop" };
    Slip { help: near.help.or_else(all), ..near }.told(&arg.span, format!("{of} has no {what} {name}"))
}

fn bind_component(
    component: &ast::Component,
    given: Vec<Arg>,
    attrs: &[Attr],
    span: &Span,
    made: &Made,
) -> Result<Subst> {
    let mut found = Found::default();
    // A prop written as a plain attribute, `title="Tonight"` or `title="{n} seats"`, is given that text.
    let mut args = given;
    let written = args.len();
    for attr in attrs {
        if !component.takes(&attr.name) {
            continue;
        }
        if args[..written].iter().any(|arg| arg.name == attr.name) {
            found.err(&attr.span, format!("{} is given twice", attr.name), None);
            continue;
        }
        let expr = match attr.parts.as_slice() {
            [Part::Expr(e)] if attr.bound => e.clone(),
            parts if parts.iter().all(|part| matches!(part, Part::Lit(_))) => {
                let text = parts.iter().map(|part| if let Part::Lit(s) = part { s.as_str() } else { "" }).collect();
                Expr::new(attr.span.clone(), ExprKind::Text(text))
            }
            parts => Expr::new(attr.span.clone(), ExprKind::Interp(parts.to_vec())),
        };
        args.push(Arg { name: attr.name.clone(), expr: Some(expr), action: None, span: attr.span.clone() });
    }
    let takes: Vec<String> =
        component.params.iter().map(|param| written_as(written_name(&param.name), param.ty.name == "Action")).collect();
    let mut is_slip = false;
    for arg in args.iter().filter(|arg| !arg.name.is_empty() && !component.takes(&arg.name)) {
        is_slip = true;
        found.push(not_taken(&component.name, arg, &takes));
    }
    let positional: Vec<&Arg> = args.iter().filter(|arg| arg.name.is_empty()).collect();
    let mut subst = Subst::default();
    for (index, param) in component.params.iter().enumerate() {
        let written = written_name(&param.name);
        let given = args.iter().find(|arg| arg.name == written).or_else(|| positional.get(index).copied());
        // It is of the kind of its prop wherever the component reads it, `[]` or `3` as well.
        let said = Some(Arc::new(param.ty.clone()));
        match given.map(|arg| (&arg.span, &arg.expr, &arg.action)) {
            Some((_, _, Some(action))) if param.ty.name == "Action" => {
                subst.actions.insert(param.name.clone(), action.clone());
            }
            Some((_, Some(expr), _)) if param.ty.name != "Action" => {
                let mut given = Expr { said, ..expr.clone() };
                once::number(&mut given, made);
                subst.exprs.insert(param.name.clone(), given);
            }
            Some((at, _, action)) => {
                let is = if action.is_some() { "is not an action" } else { "is an action" };
                found.err(
                    at,
                    format!("{written} of {} {is}", component.name),
                    Some(format!("{}=\"...\"", takes[index])),
                );
            }
            None if param.ty.name == "Option" => {
                let none = Expr::new(span.clone(), ExprKind::None);
                subst.exprs.insert(param.name.clone(), Expr { said, ..none });
            }
            // What it is given by another name may be this one.
            None if is_slip => {}
            None => {
                let help = format!("{}=\"...\"", takes[index]);
                found.err(span, format!("{} needs {written}", component.name), Some(help));
            }
        }
    }
    found.settle()?;
    Ok(subst)
}

// An action of a component: one it was given, as its user wrote it, or its own, with its own values renamed. An action
// the component was given is put where it calls it, as the screen wrote it: it names the screen's names, and not the
// component's.
fn own_action(action: &mut Action, subst: &Subst) {
    if let Action::Call { name, args, .. } = action
        && args.is_empty()
        && let Some(given) = subst.actions.get(name.as_str())
    {
        let mut given = given.clone();
        for e in super::walk::action_exprs_mut(&mut given) {
            renew(e);
        }
        *action = given;
        return;
    }
    if let Action::Assign { name, .. } = action
        && let Some(new) = subst.owns.get(name.as_str())
    {
        name.clone_from(new);
    }
}

// A node of a component's copy, with the component's arguments in place of its parameters, changed in place.
fn subst_ui(node: &mut Ui, subst: &Subst, made: &Made) {
    // The loop name of a component is its own: it is renamed, so an argument that names the same thing as the screen is
    // not taken for the component's row.
    let mut key = None;
    let mut row = None;
    if let UiKind::For { head, .. } = &mut node.kind {
        let new = made.fresh(&head.item);
        row = Some((std::mem::replace(&mut head.item, new.clone()), new));
        key = head.key.take();
    }
    // What the condition of an `s-if` names is the component's own too, and its first branch reads it.
    if let UiKind::If { cond, then, els } = &mut node.kind {
        let named = copy_condition(cond, &subst.exprs, made);
        let inside = subst.with(named, &node.span);
        for child in then {
            subst_ui(child, &inside, made);
        }
        for child in els {
            subst_ui(child, subst, made);
        }
        return;
    }
    for e in ui_exprs_mut(node) {
        copy(e, &subst.exprs, made);
    }
    let inner_subst;
    let inner = match row {
        Some((old, new)) => {
            inner_subst = subst.with([(old, new)], &node.span);
            &inner_subst
        }
        None => subst,
    };
    if let UiKind::For { head, .. } = &mut node.kind
        && let Some(mut key) = key
    {
        copy(&mut key, &inner.exprs, made);
        head.key = Some(key);
    }
    for action in ui_actions_mut(node) {
        own_action(action, subst);
    }
    if let UiKind::El(el) = &mut node.kind
        && let Some(model) = &mut el.model
        && let Some(new) = subst.owns.get(model.name.as_str())
    {
        model.name.clone_from(new);
    }
    for children in inner_uis_mut(node) {
        for child in children {
            subst_ui(child, inner, made);
        }
    }
}

// A value that says its kind, where it is read: a line that says it, and what the line names.
fn of_a_kind(name: &str, ty: Option<&SType>, expr: Expr, made: &Made) -> Expr {
    let span = expr.span.clone();
    let of = |kind| Stmt { span: span.clone(), kind };
    let named = made.fresh(name);
    let value = Expr::new(span.clone(), ExprKind::Name(named.clone()));
    let line = of(StmtKind::Let { name: named, shape: None, ty: ty.cloned(), expr });
    let value = of(StmtKind::Result(value));
    Expr::new(span.clone(), ExprKind::Block(vec![line, value]))
}

/// A derived value of a screen or a component (docs/design/views.md): each read of its name in the template is its
/// expression, which keeps the marks of what it reads, and is worked out once for them all (`once`). It is read only: an
/// action that sets it or an input bound to it does not compile.
///
/// # Errors
///
/// An action that sets one, or an input bound to one.
pub fn derive(own: &[Stmt], ui: &mut [Ui], made: &Made) -> Result<()> {
    let mut exprs: HashMap<String, Expr> = HashMap::new();
    for stmt in own {
        if let StmtKind::Derived { name, ty, expr } = &stmt.kind {
            let mut expr = expr.clone();
            copy(&mut expr, &exprs, made);
            if ty.is_some() {
                expr = of_a_kind(name, ty.as_ref(), expr, made);
            }
            once::number(&mut expr, made);
            exprs.insert(name.clone(), expr);
        }
    }
    if exprs.is_empty() {
        return Ok(());
    }
    let mut found = Ok(());
    each_ui(ui, &mut |node| {
        if found.is_err() {
            return;
        }
        for action in ui_actions(node) {
            if let Action::Assign { name, span, .. } = action
                && exprs.contains_key(name.as_str())
            {
                found = fail_help(
                    span,
                    format!("{name} is derived: it is worked out from what it reads, and nothing sets it"),
                    "set what it reads, or make it a local",
                );
                return;
            }
        }
        if let UiKind::El(el) = &node.kind
            && let Some(Model { name, span, .. }) = &el.model
            && exprs.contains_key(name.as_str())
        {
            found = fail_help(
                span,
                format!("{name} is derived: it is worked out from what it reads, and an input does not hold it"),
                "bind the input to a local",
            );
        }
    });
    found?;
    subst_ui_exprs(ui, &exprs, made);
    Ok(())
}

// Each expression of nodes, with the values given in place of their names.
fn subst_ui_exprs(ui: &mut [Ui], exprs: &HashMap<String, Expr>, made: &Made) {
    for node in ui {
        if let UiKind::If { cond, then, els } = &mut node.kind {
            let named = copy_condition(cond, exprs, made);
            subst_ui_exprs(then, &with_names(exprs, named, &node.span), made);
            subst_ui_exprs(els, exprs, made);
            continue;
        }
        for e in ui_exprs_mut(node) {
            copy(e, exprs, made);
        }
        for inner in inner_uis_mut(node) {
            subst_ui_exprs(inner, exprs, made);
        }
    }
}

/// A component reads what it is given and what the whole program declares, and nothing of the screen it is put in: a
/// name it is not given would be whatever that screen calls by it.
///
/// # Errors
///
/// The first name a component reads that it is not given.
pub fn check_components(prog: &Program) -> Result<()> {
    let mut declared: HashSet<&str> = HashSet::from(["caller", "operator", "clock", "presence", "anyone", "Id"]);
    for names in [
        &prog.shared,
        &prog.pures,
        &prog.effects,
        &prog.flows,
        &prog.enums,
        &prog.records,
        &prog.screens,
        &prog.components,
    ] {
        declared.extend(names.keys());
    }
    declared.extend(prog.tags.keys());
    for name in prog.components.keys() {
        let component = prog.component(name).expect("a component");
        let mut given: Vec<String> = component.params.iter().map(|param| param.name.clone()).collect();
        for own in &component.own {
            if let StmtKind::Own { name, .. } = &own.kind {
                given.push(name.clone());
            }
        }
        let actions: Vec<&str> = (component.params.iter())
            .filter(|param| param.ty.name == "Action")
            .map(|param| param.name.as_str())
            .collect();
        let check_one = Checker { component: &component.name, given: &given, actions: &actions, declared: &declared };
        check_one.visit(&component.ui, &BTreeSet::new())?;
    }
    Ok(())
}

struct Checker<'a> {
    component: &'a str,
    given: &'a [String],
    // The actions it is given, each of which does what the one that uses the component wrote.
    actions: &'a [&'a str],
    declared: &'a HashSet<&'a str>,
}

impl Checker<'_> {
    fn check(&self, e: &Expr, bound: &BTreeSet<String>) -> Result<()> {
        let reads = free_places(e, bound);
        let known = |n: &str| self.given.iter().any(|one| one == n) || self.declared.contains(n);
        let Some((n, at)) = reads.into_iter().find(|(n, _)| !known(n)) else { return Ok(()) };
        let others = if self.given.is_empty() { "" } else { "..., " };
        fail_help(
            at,
            format!("component {} reads {n}, which it is not given", self.component),
            format!("add it to the props of its setup, with its kind: props({others}{n}: ...)"),
        )
    }

    // An action that the component is given is called alone: what it does, and with what, is written where the
    // component is used, with the names of that page.
    fn given_nothing(&self, action: &Action) -> Result<()> {
        let Action::Call { name, args, span } = action else { return Ok(()) };
        if args.is_empty() || !self.actions.contains(&name.as_str()) {
            return Ok(());
        }
        let event = name.strip_prefix("on_").unwrap_or(name);
        fail_help(
            span,
            format!("{name} is an action that {} is given, and it takes no value", self.component),
            format!(
                "call it alone, {name}: the page that uses {} says what is done and with what, @{event}=\"choose(3)\"",
                self.component
            ),
        )
    }

    // What a node binds: `is some(x)` in an if's condition binds `x` in its first branch, and a `for` its row in its key
    // and its children.
    fn visit(&self, ui: &[Ui], bound: &BTreeSet<String>) -> Result<()> {
        for node in ui {
            let mut inside = bound.clone();
            match &node.kind {
                UiKind::If { cond, then, els } => {
                    self.check(cond, bound)?;
                    bound_by(cond, &mut inside);
                    self.visit(then, &inside)?;
                    self.visit(els, bound)?;
                    continue;
                }
                UiKind::For { head, .. } => {
                    inside.insert(head.item.clone());
                    head.key.iter().try_for_each(|key| self.check(key, &inside))?;
                    let key = head.key.as_ref().map(|key| key.id);
                    let others = ui_exprs(node).into_iter().filter(|e| Some(e.id) != key);
                    others.into_iter().try_for_each(|e| self.check(e, bound))?;
                }
                _ => ui_exprs(node).into_iter().try_for_each(|e| self.check(e, bound))?,
            }
            for action in ui_actions(node) {
                self.given_nothing(action)?;
            }
            for inner in inner_uis(node) {
                self.visit(inner, &inside)?;
            }
        }
        Ok(())
    }
}
