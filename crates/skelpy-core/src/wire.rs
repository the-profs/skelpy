//! What a window is sent of how to draw its screen (docs/spec/protocols.md): its nodes, and the expressions they and
//! the pures a window previews read, each as a value, a record whose `k` says what it is, as the first build sends
//! them. A component put in its place is sent as its nodes, which are all the window draws of it, and with its own
//! values when it has some, which the window keeps for it.

use crate::syntax::ast::{Action, Attr, Expr, ExprKind, Part, Pattern, Ui, UiKind, Unop};
use crate::value::{Rec, Value};
use std::sync::Arc;

fn rec(fields: Vec<(&str, Value)>) -> Value {
    Value::Rec(Arc::new(Rec::sorted(fields.into_iter().map(|(name, value)| (Arc::from(name), value)).collect())))
}

fn text(s: &str) -> Value {
    Value::text(s)
}

fn list(items: impl IntoIterator<Item = Value>) -> Value {
    Value::List(items.into_iter().collect())
}

fn exprs(es: &[Expr]) -> Value {
    list(es.iter().map(expr_value))
}

/// The nodes of a screen as the window reads them.
#[must_use]
pub fn ui_value(ui: &[Ui]) -> Value {
    let mut nodes = Vec::new();
    placed(ui, &mut nodes);
    list(nodes)
}

// A component that keeps nothing of its own is sent as its nodes.
fn placed(ui: &[Ui], into: &mut Vec<Value>) {
    for node in ui {
        match &node.kind {
            UiKind::Given { owns, children, .. } if owns.is_empty() => placed(children, into),
            _ => into.push(one_ui(node)),
        }
    }
}

fn parts_value(parts: &[Part]) -> Value {
    list(parts.iter().map(|part| match part {
        Part::Lit(s) => rec(vec![("k", text("lit")), ("s", text(s))]),
        Part::Expr(e) => rec(vec![("k", text("expr")), ("e", expr_value(e))]),
    }))
}

fn attrs_value(attrs: &[Attr]) -> Value {
    list(attrs.iter().map(|attr| {
        rec(vec![("name", text(&attr.name)), ("parts", parts_value(&attr.parts)), ("bound", Value::Bool(attr.bound))])
    }))
}

/// A node of a screen as the window reads it.
#[must_use]
pub fn one_ui(node: &Ui) -> Value {
    match &node.kind {
        UiKind::Text(parts) => rec(vec![("k", text("text")), ("parts", parts_value(parts))]),
        UiKind::If { cond, then, els } => {
            rec(vec![("k", text("if")), ("cond", expr_value(cond)), ("then", ui_value(then)), ("else", ui_value(els))])
        }
        UiKind::For { head, children } => rec(vec![
            ("k", text("for")),
            ("item", text(&head.item)),
            ("flow", text(&head.flow)),
            ("args", exprs(&head.args)),
            ("key", head.key.as_ref().map_or(Value::None, expr_value)),
            ("source", head.source.as_ref().map_or(Value::None, expr_value)),
            ("children", ui_value(children)),
        ]),
        UiKind::El(el) => rec(vec![
            ("k", text("el")),
            ("tag", text(&el.tag)),
            ("attrs", attrs_value(&el.attrs)),
            (
                "on",
                list(el.on.iter().map(|on| {
                    let mut fields = vec![("event", text(&on.event)), ("action", action_value(&on.action))];
                    if let Some(when) = &on.when {
                        fields.push(("when", expr_value(when)));
                    }
                    rec(fields)
                })),
            ),
            (
                "model",
                el.model.as_ref().map_or(Value::None, |(name, _)| {
                    rec(vec![("name", text(name)), ("kind", text(if el.model_int { "Int" } else { "Text" }))])
                }),
            ),
            ("scroll", text(el.scroll.as_deref().unwrap_or(""))),
            ("form", Value::Bool(el.form)),
            ("live", Value::Int(el.live_ms.unwrap_or(0))),
            (
                "resets",
                list(
                    el.resets
                        .iter()
                        .flatten()
                        .map(|(name, init)| rec(vec![("name", text(name)), ("init", expr_value(init))])),
                ),
            ),
            ("children", ui_value(&el.children)),
        ]),
        UiKind::Given { owns, children, .. } => rec(vec![
            ("k", text("given")),
            ("owns", list(owns.iter().map(|(name, expr)| rec(vec![("name", text(name)), ("init", expr_value(expr))])))),
            ("children", ui_value(children)),
        ]),
        UiKind::Widget(widget) => rec(vec![
            ("k", text("widget")),
            ("name", text(&widget.name)),
            ("address", text(&widget.address)),
            (
                "props",
                list(
                    widget
                        .props
                        .iter()
                        .map(|prop| rec(vec![("name", text(&prop.name)), ("expr", expr_value(&prop.expr))])),
                ),
            ),
            (
                "on",
                list(widget.on.iter().map(|on| {
                    let params = list(
                        on.params
                            .iter()
                            .map(|param| rec(vec![("name", text(&param.name)), ("kind", text(&param.ty.name))])),
                    );
                    rec(vec![("event", text(&on.event)), ("params", params), ("action", action_value(&on.action))])
                })),
            ),
            ("attrs", attrs_value(&widget.attrs)),
        ]),
        // A component and a slot are put in their place by the compiler, and never reach a window.
        UiKind::Component { .. } => rec(vec![("k", text("component"))]),
        UiKind::Slot { .. } => rec(vec![("k", text("slot"))]),
    }
}

/// What an element does when acted on, as the window reads it.
#[must_use]
pub fn action_value(action: &Action) -> Value {
    match action {
        Action::Back(_) => rec(vec![("k", text("back"))]),
        Action::Assign { name, expr, .. } => {
            rec(vec![("k", text("assign")), ("name", text(name)), ("expr", expr_value(expr))])
        }
        Action::Call { name, args, .. } => rec(vec![("k", text("call")), ("name", text(name)), ("args", exprs(args))]),
        Action::Go { name, args, in_, .. } => {
            let mut fields = vec![("k", text("go")), ("name", text(name)), ("args", exprs(args))];
            if let Some(org) = in_ {
                fields.push(("in", expr_value(org)));
            }
            rec(fields)
        }
    }
}

/// An expression as the window reads it.
#[must_use]
pub fn expr_value(e: &Expr) -> Value {
    let node = |k: &str, mut fields: Vec<(&str, Value)>| {
        fields.push(("k", text(k)));
        rec(fields)
    };
    match &e.kind {
        // The checker holds a number to 64 bits.
        ExprKind::Int(n) => node("int", vec![("n", i64::try_from(*n).map_or(Value::None, Value::Int))]),
        ExprKind::Text(s) => node("text", vec![("s", text(s))]),
        ExprKind::Interp(parts) => node("interp", vec![("parts", parts_value(parts))]),
        ExprKind::Bool(v) => node("bool", vec![("v", Value::Bool(*v))]),
        ExprKind::Money { cents, cur } => node("money", vec![("cents", Value::Int(*cents)), ("cur", text(cur))]),
        ExprKind::Name(n) => node("name", vec![("n", text(n))]),
        ExprKind::Pending(name) => node("pending", vec![("name", text(name))]),
        ExprKind::Refusal(name) => node("refusal", vec![("name", text(name))]),
        ExprKind::Offline => node("offline", Vec::new()),
        ExprKind::Phrase { set, key, args } => {
            node("phrase", vec![("set", text(set)), ("key", text(key)), ("args", exprs(args))])
        }
        ExprKind::Forgotten(subject) => node("forgotten", vec![("subject", expr_value(subject))]),
        ExprKind::Related { who, row, relation, roles, .. } => {
            let mut fields = vec![("who", expr_value(who)), ("row", expr_value(row)), ("relation", text(relation))];
            if let Some(roles) = roles {
                fields.push(("roles", list(roles.iter().map(|role| text(role)))));
            }
            node("related", fields)
        }
        ExprKind::List(xs) => node("list", vec![("xs", exprs(xs))]),
        ExprKind::Unop { op, a } => {
            let op = match op {
                Unop::Not => "not",
                Unop::Neg => "neg",
            };
            node("unop", vec![("op", text(op)), ("a", expr_value(a))])
        }
        ExprKind::Binop { op, a, b } => {
            node("binop", vec![("op", text(op)), ("a", expr_value(a)), ("b", expr_value(b))])
        }
        ExprKind::Preview { name, args } => node("preview", vec![("name", text(name)), ("args", exprs(args))]),
        ExprKind::Field { a, name, .. } => node("field", vec![("a", expr_value(a)), ("name", text(name))]),
        ExprKind::Index { a, i } => node("index", vec![("a", expr_value(a)), ("i", expr_value(i))]),
        ExprKind::None => node("none", Vec::new()),
        ExprKind::Some(value) => node("some", vec![("value", expr_value(value))]),
        ExprKind::Is { a, pattern } => {
            let (pat, name) = match pattern {
                Pattern::None => ("none", ""),
                Pattern::Some(name) => ("some", name.as_str()),
                Pattern::Tag(name) => ("tag", name.as_str()),
            };
            node("is", vec![("a", expr_value(a)), ("pat", text(pat)), ("name", text(name))])
        }
        ExprKind::Fold { list, init, acc, item, body } => node(
            "fold",
            vec![
                ("list", expr_value(list)),
                ("init", expr_value(init)),
                ("acc", text(acc)),
                ("item", text(item)),
                ("body", expr_value(body)),
            ],
        ),
        ExprKind::Map { list, item, body, agg, init, by, where_ } => {
            let mut fields = vec![
                ("list", expr_value(list)),
                ("item", text(item)),
                ("body", expr_value(body)),
                ("agg", text(agg.map_or("", |agg| agg.name()))),
            ];
            if let Some(init) = init {
                fields.push(("init", expr_value(init)));
            }
            if let Some(by) = by {
                fields.push(("by", text(by)));
            }
            if let Some(where_) = where_ {
                fields.push(("where", expr_value(where_)));
            }
            node("map", fields)
        }
        ExprKind::Call { name, args, .. } => node("call", vec![("name", text(name)), ("args", exprs(args))]),
        ExprKind::Method { recv, name, args, .. } => {
            node("method", vec![("recv", expr_value(recv)), ("name", text(name)), ("args", exprs(args))])
        }
        ExprKind::If { cond, then, els } => {
            node("if", vec![("cond", expr_value(cond)), ("then", expr_value(then)), ("else", expr_value(els))])
        }
        ExprKind::Currency { a, cur } => node("currency", vec![("a", expr_value(a)), ("cur", text(cur))]),
        // What a window never evaluates is sent as what it is.
        ExprKind::Declassify(_) => node("declassify", Vec::new()),
        ExprKind::Record { .. } => node("record", Vec::new()),
    }
}
