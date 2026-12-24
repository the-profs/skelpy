//! The nodes of a screen with each component put in its place: a copy of the component's nodes, with its arguments in
//! place of its parameters, what it was given in place of its slots, and the attributes that fall through on its root.
//! Each instance's own values are renamed for it, and kept on it. And a screen's or a component's derived values,
//! worked out again where each is read, and the names a component reads, which it is given or the program declares.

use super::program::Program;
use super::walk::{children, children_mut, each_ui, inner_uis, inner_uis_mut, renew, renew_ui, ui_exprs, ui_exprs_mut};
use crate::errors::{CompileError, Result, Span, fail, fail_help};
use crate::syntax::ast::{
    self, Action, Arg, Attr, Expr, ExprKind, Given, Part, Stmt, StmtKind, Ui, UiKind, WidgetOn, WidgetUse,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

/// The names a program's components and setups make for what they copy, numbered in the order the program is read,
/// so a program gives the same names each time it is compiled, whatever else was compiled before.
#[derive(Debug, Default)]
pub struct Made(Cell<u32>);

impl Made {
    /// None made yet.
    #[must_use]
    pub fn new() -> Made {
        Made::default()
    }

    // A name made for a copy, with the mark of a name the compiler makes, which a program cannot write and which every
    // mistake and report takes away (`show::as_written`).
    fn fresh(&self, name: &str) -> String {
        self.0.set(self.0.get() + 1);
        format!("{name}{}{}", crate::syntax::show::AGAIN, self.0.get())
    }
}

// What a component is given: an expression for each parameter that is not an action, and an action for each that is.
// `owns` renames a component's own values for one instance, which its actions assign by name.
#[derive(Default)]
struct Subst {
    exprs: HashMap<String, Expr>,
    actions: HashMap<String, Action>,
    owns: HashMap<String, String>,
}

/// The attributes that fall through to a component's root when it does not take them as props.
fn falls_through(name: &str) -> bool {
    let named = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
    };
    matches!(name, "class" | "style" | "id" | "title" | "role") || named("aria-") || named("data-")
}

/// The nodes of a screen with each component put in its place, and each widget used.
///
/// # Errors
///
/// A component that is not one, that holds itself, that nests too deep, or that is not given what it takes.
pub fn expand_ui(ui: Vec<Ui>, prog: &Program, made: &Made, depth: usize, chain: &[String]) -> Result<Vec<Ui>> {
    let mut out = Vec::with_capacity(ui.len());
    for mut node in ui {
        let UiKind::Component { name, .. } = &node.kind else {
            for inner in inner_uis_mut(&mut node) {
                *inner = expand_ui(std::mem::take(inner), prog, made, depth, chain)?;
            }
            out.push(node);
            continue;
        };
        if let Some(widget) = prog.widget(name) {
            out.push(widget_node(widget, node)?);
            continue;
        }
        out.push(component_node(node, prog, made, depth, chain)?);
    }
    Ok(out)
}

fn component_node(node: Ui, prog: &Program, made: &Made, depth: usize, chain: &[String]) -> Result<Ui> {
    let span = node.span.clone();
    let UiKind::Component { name, args, attrs, slots } = node.kind else { unreachable!() };
    let Some(component) = prog.component(&name) else { return fail(&span, format!("unknown component {name}")) };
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
    let mut subst = bind_component(component, args, &attrs, &span)?;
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
        if let StmtKind::Own { name, expr } = &own.kind {
            let mut expr = expr.clone();
            renew(&mut expr);
            subst_expr(&mut expr, &subst.exprs, made);
            owns.push((subst.owns[name].clone(), expr));
        }
    }
    let mut body = component.ui.clone();
    renew_ui(&mut body);
    for child in &mut body {
        subst_ui(child, &subst, made);
    }
    // What the component is given for its slots is the user's, put in place where the user wrote it: a Card in the
    // slot of a Card is two cards, and not a card that holds itself.
    let mut given = Vec::new();
    for slot in slots {
        given.push((slot.name, expand_ui(slot.children, prog, made, depth, chain)?));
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
    let children = expand_ui(body, prog, made, depth + 1, &inner)?;
    Ok(Ui { span, kind: UiKind::Given { component: component.name.clone(), props, owns, children } })
}

// A widget used: each prop it is given, each event's action, and the attributes of its frame. It is given nothing to
// show inside it, which it draws itself, and each prop it takes that is not an Option.
fn widget_node(widget: &ast::Widget, node: Ui) -> Result<Ui> {
    let span = node.span;
    let UiKind::Component { args, attrs, slots, .. } = node.kind else { unreachable!() };
    let short = widget.name.rsplit('.').next().unwrap_or(&widget.name);
    if !slots.is_empty() {
        return fail_help(
            &span,
            format!("{short} draws what it shows itself, and is given nothing inside it"),
            format!("<{short} ... />"),
        );
    }
    let mut props = Vec::new();
    let mut on = Vec::new();
    for arg in args {
        if let Some(action) = arg.action {
            let name = arg.name.strip_prefix("on_").unwrap_or(&arg.name).to_string();
            let Some(event) = widget.events.iter().find(|one| one.name == name) else {
                let help = if widget.events.is_empty() {
                    "it says its events in its import, on name(...)".to_string()
                } else {
                    widget.events.iter().map(|one| format!("@{}", one.name)).collect::<Vec<_>>().join(", ")
                };
                return fail_help(&span, format!("{short} has no event {name}"), help);
            };
            on.push(WidgetOn { event: name, params: event.params.clone(), action, span: span.clone() });
            continue;
        }
        let Some(prop) = widget.props.iter().find(|one| one.name == arg.name) else {
            let help = if widget.props.is_empty() {
                "it says its props in its import".to_string()
            } else {
                widget.props.iter().map(|one| format!(":{}", one.name)).collect::<Vec<_>>().join(", ")
            };
            return fail_help(&span, format!("{short} takes no {}", arg.name), help);
        };
        props.push(Given { name: prop.name.clone(), expr: arg.expr.expect("a prop's value"), ty: prop.ty.clone() });
    }
    for prop in &widget.props {
        if prop.ty.name != "Option" && !props.iter().any(|given| given.name == prop.name) {
            return fail_help(&span, format!("{short} needs {}", prop.name), format!(":{}=\"...\"", prop.name));
        }
    }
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
    let rest: Vec<Attr> =
        attrs.into_iter().filter(|attr| !component.params.iter().any(|param| param.name == attr.name)).collect();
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

fn bind_component(component: &ast::Component, given: Vec<Arg>, attrs: &[Attr], span: &Span) -> Result<Subst> {
    // A prop written as a plain attribute, `title="Tonight"` or `title="{n} seats"`, is given that text.
    let mut args = given;
    let written = args.len();
    for attr in attrs {
        if !component.params.iter().any(|param| param.name == attr.name) {
            continue;
        }
        if args[..written].iter().any(|arg| arg.name == attr.name) {
            return fail(&attr.span, format!("{} is given twice", attr.name));
        }
        let expr = match attr.parts.as_slice() {
            [Part::Expr(e)] if attr.bound => e.clone(),
            parts if parts.iter().all(|part| matches!(part, Part::Lit(_))) => {
                let text = parts.iter().map(|part| if let Part::Lit(s) = part { s.as_str() } else { "" }).collect();
                Expr::new(attr.span.clone(), ExprKind::Text(text))
            }
            parts => Expr::new(attr.span.clone(), ExprKind::Interp(parts.to_vec())),
        };
        args.push(Arg { name: attr.name.clone(), expr: Some(expr), action: None });
    }
    for arg in &args {
        if !arg.name.is_empty() && !component.params.iter().any(|param| param.name == arg.name) {
            let what = match arg.name.strip_prefix("on_") {
                Some(event) => format!("event @{event}"),
                None => format!("prop {}", arg.name),
            };
            return fail(span, format!("{} has no {what}", component.name));
        }
    }
    let positional: Vec<&Arg> = args.iter().filter(|arg| arg.name.is_empty()).collect();
    let mut subst = Subst::default();
    for (index, param) in component.params.iter().enumerate() {
        let Some(arg) = args.iter().find(|arg| arg.name == param.name).or_else(|| positional.get(index).copied())
        else {
            return fail(span, format!("missing {}", param.name));
        };
        if param.ty.name == "Action" {
            let Some(action) = &arg.action else { return fail(span, format!("{} expects an action", param.name)) };
            subst.actions.insert(param.name.clone(), action.clone());
            continue;
        }
        if arg.action.is_some() {
            return fail(span, format!("{} is not an action", param.name));
        }
        let Some(expr) = &arg.expr else { return fail(span, format!("missing {}", param.name)) };
        subst.exprs.insert(param.name.clone(), expr.clone());
    }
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
    for e in ui_exprs_mut(node) {
        subst_expr(e, &subst.exprs, made);
    }
    let inner_subst;
    let inner = match row {
        Some((old, new)) => {
            let mut exprs = subst.exprs.clone();
            exprs.insert(old, Expr::new(node.span.clone(), ExprKind::Name(new)));
            inner_subst = Subst { exprs, actions: subst.actions.clone(), owns: subst.owns.clone() };
            &inner_subst
        }
        None => subst,
    };
    if let UiKind::For { head, .. } = &mut node.kind
        && let Some(mut key) = key
    {
        subst_expr(&mut key, &inner.exprs, made);
        head.key = Some(key);
    }
    match &mut node.kind {
        UiKind::Component { args, .. } => {
            for arg in args {
                if let Some(action) = &mut arg.action {
                    own_action(action, subst);
                }
            }
        }
        UiKind::El(el) => {
            for on in &mut el.on {
                own_action(&mut on.action, subst);
            }
            if let Some((model, _)) = &mut el.model
                && let Some(new) = subst.owns.get(model.as_str())
            {
                model.clone_from(new);
            }
        }
        _ => {}
    }
    for children in inner_uis_mut(node) {
        for child in children {
            subst_ui(child, inner, made);
        }
    }
}

// An expression with the values a component or a setup gives in place of the names they are given for. A fold or a
// map names its own row and sum, renamed in the same way.
fn subst_expr(e: &mut Expr, exprs: &HashMap<String, Expr>, made: &Made) {
    let span = e.span.clone();
    let rename = |exprs: &HashMap<String, Expr>, names: &[(&str, &str)]| {
        let mut inner = exprs.clone();
        for (old, new) in names {
            inner.insert((*old).to_string(), Expr::new(span.clone(), ExprKind::Name((*new).to_string())));
        }
        inner
    };
    match &mut e.kind {
        ExprKind::Name(n) => {
            if let Some(given) = exprs.get(n.as_str()) {
                let mut given = given.clone();
                renew(&mut given);
                *e = given;
            }
        }
        ExprKind::Fold { list, init, acc, item, body } => {
            let (new_acc, new_item) = (made.fresh(acc), made.fresh(item));
            let inner = rename(exprs, &[(acc, &new_acc), (item, &new_item)]);
            *acc = new_acc;
            *item = new_item;
            subst_expr(list, exprs, made);
            subst_expr(init, exprs, made);
            subst_expr(body, &inner, made);
        }
        ExprKind::Map { list, item, body, init, where_, .. } => {
            let new_item = made.fresh(item);
            let inner = rename(exprs, &[(item, &new_item)]);
            *item = new_item;
            subst_expr(list, exprs, made);
            if let Some(init) = init {
                subst_expr(init, exprs, made);
            }
            subst_expr(body, &inner, made);
            if let Some(where_) = where_ {
                subst_expr(where_, &inner, made);
            }
        }
        _ => {
            for child in children_mut(e) {
                subst_expr(child, exprs, made);
            }
        }
    }
}

/// A derived value of a screen or a component (docs/design/views.md): each read of its name in the template is its
/// expression, so it is worked out again where it is read, and keeps the marks of what it reads. It is read only: an
/// action that sets it or an input bound to it does not compile.
///
/// # Errors
///
/// An action that sets one, or an input bound to one.
pub fn derive(own: &[Stmt], ui: &mut [Ui], made: &Made) -> Result<()> {
    let mut exprs: HashMap<String, Expr> = HashMap::new();
    for stmt in own {
        if let StmtKind::Derived { name, expr } = &stmt.kind {
            let mut expr = expr.clone();
            subst_expr(&mut expr, &exprs, made);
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
        // A component's events, a widget's among them, are actions too.
        let actions: Vec<&Action> = match &node.kind {
            UiKind::El(el) => el.on.iter().map(|on| &on.action).collect(),
            UiKind::Component { args, .. } => args.iter().filter_map(|arg| arg.action.as_ref()).collect(),
            _ => Vec::new(),
        };
        for action in actions {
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
            && let Some((model, span)) = &el.model
            && exprs.contains_key(model.as_str())
        {
            found = fail_help(
                span,
                format!("{model} is derived: it is worked out from what it reads, and an input does not hold it"),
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
        for e in ui_exprs_mut(node) {
            subst_expr(e, exprs, made);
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
        let check_one = Checker { component: &component.name, given: &given, declared: &declared };
        check_one.visit(&component.ui, &HashSet::new())?;
    }
    Ok(())
}

struct Checker<'a> {
    component: &'a str,
    given: &'a [String],
    declared: &'a HashSet<&'a str>,
}

impl Checker<'_> {
    fn check(&self, e: &Expr, inner: &mut HashSet<String>) -> Result<()> {
        if let ExprKind::Name(n) = &e.kind
            && !inner.contains(n)
            && !self.given.contains(n)
            && !self.declared.contains(n.as_str())
        {
            let mut all = self.given.to_vec();
            all.push(n.clone());
            return fail_help(
                &e.span,
                format!("component {} reads {n}, which it is not given", self.component),
                format!("give it: component {}({}: ...)", self.component, all.join(", ")),
            );
        }
        match &e.kind {
            ExprKind::Fold { list, init, acc, item, body } => {
                self.check(list, inner)?;
                self.check(init, inner)?;
                let mut bound = inner.clone();
                bound.extend([acc.clone(), item.clone()]);
                return self.check(body, &mut bound);
            }
            ExprKind::Map { list, item, body, init, where_, .. } => {
                self.check(list, inner)?;
                if let Some(init) = init {
                    self.check(init, inner)?;
                }
                let mut bound = inner.clone();
                bound.insert(item.clone());
                self.check(body, &mut bound.clone())?;
                if let Some(where_) = where_ {
                    self.check(where_, &mut bound)?;
                }
                return Ok(());
            }
            ExprKind::Match(one) => {
                self.check(&one.of, inner)?;
                let mut bound = inner.clone();
                bound.extend(one.held.clone());
                return self.check(&one.body, &mut bound);
            }
            ExprKind::Is { pattern, .. } => inner.extend(pattern.named().cloned()),
            _ => {}
        }
        for child in children(e) {
            self.check(child, inner)?;
        }
        Ok(())
    }

    // What a node binds: `is some(x)` in an if's condition binds `x` in its first branch, and a `for` its row in its key
    // and its children.
    fn visit(&self, ui: &[Ui], bound: &HashSet<String>) -> Result<()> {
        for node in ui {
            let mut own = bound.clone();
            let mut row = bound.clone();
            if let UiKind::For { head, .. } = &node.kind {
                row.insert(head.item.clone());
            }
            let key = match &node.kind {
                UiKind::For { head, .. } => head.key.as_ref().map(|key| key.id),
                _ => None,
            };
            for e in ui_exprs(node) {
                if Some(e.id) == key {
                    self.check(e, &mut row)?;
                } else if matches!(node.kind, UiKind::If { .. }) {
                    self.check(e, &mut own)?;
                } else {
                    // What an expression of another node binds, `is some(x)`, it binds inside itself alone.
                    let mut shared = bound.clone();
                    self.check(e, &mut shared)?;
                }
            }
            if let UiKind::If { then, els, .. } = &node.kind {
                self.visit(then, &own)?;
                self.visit(els, bound)?;
            } else {
                for inner in inner_uis(node) {
                    self.visit(inner, &row)?;
                }
            }
        }
        Ok(())
    }
}
