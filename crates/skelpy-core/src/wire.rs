//! What a window is sent of how to draw its screen (docs/spec/protocols.md): its nodes, and the expressions they and
//! the pures a window previews read, each as a value, a record whose `k` says what it is, as the first build sends
//! them. A component put in its place is sent as its nodes, which are all the window draws of it, and with its own
//! values when it has some, which the window keeps for it.

use crate::check::draws::{Draw, Draws, flow_of};
use crate::errors::Span;
use crate::syntax::ast::{
    Action, Attr, Base, El, Expr, ExprKind, FieldValue, Lambda, LambdaParam, Match, ModelKind, Part, Pattern, Stmt,
    StmtKind, Ui, UiKind, Unop,
};
use crate::syntax::show::written_name;
use crate::value::list::List;
use crate::value::number::Number;
use crate::value::{Currency, Rec, Value, codec, hex};
use std::sync::Arc;

fn rec(fields: Vec<(&str, Value)>) -> Value {
    Value::Rec(Rec::sorted(fields.into_iter().map(|(name, value)| (Arc::from(name), value)).collect()))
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

/// The name a window holds the rows of a flow by: the flow's as the screen names it, and, of a flow whose arguments
/// read a row it is drawn inside, those arguments after it, since each row has rows of its own.
#[must_use]
pub fn rows_name(flow: &str, given: &[Value]) -> String {
    let bytes = codec::encode(&Value::List(given.iter().cloned().collect())).unwrap_or_default();
    format!("{flow}={}", hex(&bytes))
}

/// The nodes of a screen as the window reads them.
#[must_use]
pub fn ui_value(ui: &[Ui]) -> Value {
    nodes(ui, &Draws::of(ui))
}

fn nodes(ui: &[Ui], draws: &Draws) -> Value {
    let mut out = Vec::new();
    placed(ui, draws, &mut out);
    list(out)
}

// A component that keeps nothing of its own is sent as its nodes.
fn placed(ui: &[Ui], draws: &Draws, into: &mut Vec<Value>) {
    for node in ui {
        match &node.kind {
            UiKind::Given { owns, children, .. } if owns.is_empty() => placed(children, draws, into),
            _ => into.push(one_ui(node, draws)),
        }
    }
}

// The rows of a flow a node draws, or is the window of: the name the window holds them by, and, when it has rows for
// each value of the arguments that read a row, those arguments, under the names given.
fn rows_value(draw: Option<&Draw>, flow: &str, names: [&'static str; 2]) -> Vec<(&'static str, Value)> {
    let Some(draw) = draw else { return vec![(names[0], text(flow))] };
    let mut fields = vec![(names[0], text(&draw.name))];
    if !draw.by.is_empty() {
        fields.push((names[1], list(draw.by.iter().map(|at| expr_value(&draw.args[*at])))));
    }
    fields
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

fn one_ui(node: &Ui, draws: &Draws) -> Value {
    match &node.kind {
        UiKind::Text(parts) => rec(vec![("k", text("text")), ("parts", parts_value(parts))]),
        UiKind::If { cond, then, els } => rec(vec![
            ("k", text("if")),
            ("cond", expr_value(cond)),
            ("then", nodes(then, draws)),
            ("else", nodes(els, draws)),
        ]),
        UiKind::For { head, children } => {
            let mut fields = rows_value(draws.at(node), &head.flow, ["flow", "by"]);
            fields.extend([
                ("k", text("for")),
                ("item", text(&head.item)),
                ("args", exprs(&head.args)),
                ("key", head.key.as_ref().map_or(Value::None, expr_value)),
                ("source", head.source.as_ref().map_or(Value::None, expr_value)),
                ("children", nodes(children, draws)),
            ]);
            rec(fields)
        }
        UiKind::El(el) => element_value(el, draws),
        UiKind::Given { owns, children, .. } => rec(vec![
            ("k", text("given")),
            ("owns", list(owns.iter().map(|(name, expr)| rec(vec![("name", text(name)), ("init", expr_value(expr))])))),
            ("children", nodes(children, draws)),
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

// An element of a view as the window reads it.
fn element_value(el: &El, draws: &Draws) -> Value {
    let mut fields = rows_value(draws.scrolled(el), el.scroll.as_deref().unwrap_or(""), ["scroll", "scroll_by"]);
    fields.extend([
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
            el.model.as_ref().map_or(Value::None, |model| {
                let mut fields = vec![("name", text(&model.name))];
                if !model.fields.is_empty() {
                    fields.push(("fields", list(model.fields.iter().map(|field| text(field)))));
                }
                let mut kind = model.kind.as_ref().unwrap_or(&ModelKind::Of("Text"));
                if let ModelKind::Maybe(held) = kind {
                    fields.push(("maybe", Value::Bool(true)));
                    kind = held;
                }
                match kind {
                    ModelKind::Tags(tags) => {
                        fields.push(("kind", text("Tag")));
                        fields.push(("tags", list(tags.iter().map(|tag| text(tag)))));
                    }
                    ModelKind::Money(currency) => {
                        fields.push(("kind", text("Money")));
                        fields.push(("cur", text(currency.as_str())));
                    }
                    ModelKind::Of(kind) => fields.push(("kind", text(kind))),
                    // An Option of an Option is no kind a control holds.
                    ModelKind::Maybe(_) => {}
                }
                rec(fields)
            }),
        ),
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
        ("children", nodes(&el.children, draws)),
    ]);
    rec(fields)
}

/// What a control is bound to as its view writes it, `draft.item`, read back from what [`node_value`] wrote of it.
#[must_use]
pub fn model_written(model: &Value) -> String {
    let fields = model.field("fields").map_or(List::empty(), Value::items);
    let name = if let Some(Value::Text(name)) = model.field("name") { written_name(name) } else { "" };
    fields.iter().fold(name.to_string(), |path, field| format!("{path}.{}", field.show()))
}

/// The kind of the value a control is bound to, read back from what [`node_value`] wrote of it.
#[must_use]
pub fn model_kind(model: &Value) -> ModelKind {
    let said = |name: &str| if let Some(Value::Text(said)) = model.field(name) { &**said } else { "" };
    let kind = match said("kind") {
        "Tag" => {
            ModelKind::Tags(model.field("tags").map_or(List::empty(), Value::items).iter().map(Value::show).collect())
        }
        "Money" => Currency::of(said("cur")).map_or(ModelKind::Of("Text"), ModelKind::Money),
        kind => {
            let known = ["Bool", "Date", "Duration", "Id"].into_iter().find(|one| *one == kind);
            ModelKind::Of(known.or_else(|| Number::of(kind).map(Number::name)).unwrap_or("Text"))
        }
    };
    if model.field("maybe").is_some() { ModelKind::Maybe(Box::new(kind)) } else { kind }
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
#[allow(clippy::too_many_lines)]
pub fn expr_value(e: &Expr) -> Value {
    let node = |k: &str, mut fields: Vec<(&str, Value)>| {
        fields.push(("k", text(k)));
        rec(fields)
    };
    match &e.kind {
        // The checker holds a number to 64 bits.
        ExprKind::Int(n) => node("int", vec![("n", i64::try_from(*n).map_or(Value::None, Value::Int))]),
        // The checker says the kind of every number a program writes.
        ExprKind::Literal(n) => node("number", vec![("n", text(&n.text))]),
        ExprKind::Number(n) => node("number", vec![("n", n.clone())]),
        ExprKind::Text(s) => node("text", vec![("s", text(s))]),
        ExprKind::Interp(parts) => node("interp", vec![("parts", parts_value(parts))]),
        ExprKind::Bool(v) => node("bool", vec![("v", Value::Bool(*v))]),
        ExprKind::Money { cents, cur } => node("money", vec![("cents", Value::Int(*cents)), ("cur", text(cur))]),
        ExprKind::Name(n) => node("name", vec![("n", text(n))]),
        ExprKind::Pending(name) => node("pending", vec![("name", text(name))]),
        ExprKind::Refusal(name) => node("refusal", vec![("name", text(name))]),
        ExprKind::Offline => node("offline", Vec::new()),
        // Rows that are one for the window are the value of a name; else its name for them starts with this one.
        ExprKind::Rows { held, by, .. } if by.is_empty() => node("name", vec![("n", text(held))]),
        ExprKind::Rows { held, args, by, .. } => {
            node("rows", vec![("name", text(held)), ("by", list(by.iter().map(|at| expr_value(&args[*at]))))])
        }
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
        ExprKind::Tuple(xs) => node("tuple", vec![("xs", exprs(xs))]),
        // Each key, and its value after it.
        ExprKind::Entries(entries) => {
            node("entries", vec![("xs", list(entries.iter().flat_map(|(key, value)| [key, value]).map(expr_value)))])
        }
        ExprKind::Unop { op, a } => {
            let op = match op {
                Unop::Not => "not",
                Unop::Neg => "neg",
                Unop::Bits => "bits",
            };
            node("unop", vec![("op", text(op)), ("a", expr_value(a))])
        }
        ExprKind::Binop { op, a, b } => {
            node("binop", vec![("op", text(op)), ("a", expr_value(a)), ("b", expr_value(b))])
        }
        ExprKind::Preview { name, args } => node("preview", vec![("name", text(name)), ("args", exprs(args))]),
        ExprKind::Field { a, name, base, .. } => {
            let mut fields = vec![("a", expr_value(a)), ("name", text(name))];
            if *base == Base::Maybe {
                fields.push(("maybe", Value::Bool(true)));
            }
            node("field", fields)
        }
        ExprKind::Index { a, i } => node("index", vec![("a", expr_value(a)), ("i", expr_value(i))]),
        ExprKind::None => node("none", Vec::new()),
        ExprKind::Some(value) => node("some", vec![("value", expr_value(value))]),
        ExprKind::Ok(value) => node("ok", vec![("value", expr_value(value))]),
        ExprKind::Err(value) => node("err", vec![("value", expr_value(value))]),
        ExprKind::Tag { name, args } => node("tag", vec![("name", text(name)), ("args", exprs(args))]),
        ExprKind::Try(value) => node("try", vec![("value", expr_value(value))]),
        ExprKind::Match(it) => {
            let mut fields = vec![("of", expr_value(&it.of)), ("body", expr_value(&it.body))];
            if let Some(held) = &it.held {
                fields.push(("held", text(held)));
            }
            node("match", fields)
        }
        ExprKind::Unmatched => node("unmatched", Vec::new()),
        ExprKind::Is { a, pattern } => {
            let (pat, name) = match pattern {
                Pattern::None => ("none", ""),
                Pattern::Some(name) => ("some", name.as_str()),
                Pattern::Tag(name, _) => ("tag", name.as_str()),
                Pattern::Ok(name) => ("ok", name.as_str()),
                Pattern::Err(name) => ("err", name.as_str()),
                Pattern::Held(name) => ("held", name.as_str()),
                // The conditions after it ask the shape, which is for the checker alone.
                Pattern::Shape(asks) => ("held", asks.held.as_deref().unwrap_or_default()),
            };
            let mut fields = vec![("a", expr_value(a)), ("pat", text(pat)), ("name", text(name))];
            if let Pattern::Tag(_, names) = pattern
                && !names.is_empty()
            {
                fields.push(("names", list(names.iter().map(|name| text(name)))));
            }
            node("is", fields)
        }
        ExprKind::Fold { list, init, acc, item, body, .. } => node(
            "fold",
            vec![
                ("list", expr_value(list)),
                ("init", expr_value(init)),
                ("acc", text(acc)),
                ("item", text(item)),
                ("body", expr_value(body)),
            ],
        ),
        ExprKind::Map { list, item, body, agg, init, by, where_, .. } => {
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
        ExprKind::Block(lines) => node("block", vec![("lines", lines_value(lines))]),
        ExprKind::Lambda(it) => {
            let params = list(it.params.iter().map(|param| text(&param.name)));
            node("function", vec![("params", params), ("body", expr_value(&it.body))])
        }
        ExprKind::Apply { of, args } => node("apply", vec![("of", expr_value(of)), ("args", exprs(args))]),
        ExprKind::Range { from, to } => node("range", vec![("from", expr_value(from)), ("to", expr_value(to))]),
        ExprKind::Record { name, fields, .. } => {
            let fields =
                fields.iter().map(|one| rec(vec![("name", text(&one.name)), ("value", expr_value(&one.value))]));
            node("record", vec![("name", text(name)), ("fields", list(fields))])
        }
        // What a window never evaluates is sent as what it is.
        ExprKind::Declassify { .. } => node("declassify", Vec::new()),
    }
}

// The lines of a block that gives a value, as the window reads them. The cases of a `match` are for the checker alone.
fn lines_value(lines: &[Stmt]) -> Value {
    list(lines.iter().filter_map(line_value))
}

fn line_value(line: &Stmt) -> Option<Value> {
    let node = |k: &str, mut fields: Vec<(&str, Value)>| {
        fields.push(("k", text(k)));
        Some(rec(fields))
    };
    match &line.kind {
        StmtKind::Let { name, expr, .. } => node("let", vec![("name", text(name)), ("value", expr_value(expr))]),
        StmtKind::Var { name, expr, .. } => node("var", vec![("name", text(name)), ("value", expr_value(expr))]),
        StmtKind::Assign { name, expr } => node("set", vec![("name", text(name)), ("value", expr_value(expr))]),
        StmtKind::If { cond, then, els } => {
            node("if", vec![("cond", expr_value(cond)), ("then", lines_value(then)), ("else", lines_value(els))])
        }
        StmtKind::Each { item, list, body, .. } => {
            node("for", vec![("item", text(item)), ("list", expr_value(list)), ("lines", lines_value(body))])
        }
        StmtKind::While { cond, body } => node("while", vec![("cond", expr_value(cond)), ("lines", lines_value(body))]),
        StmtKind::Result(value) => node("value", vec![("value", expr_value(value))]),
        StmtKind::Return(value) => node("return", vec![("value", expr_value(value))]),
        StmtKind::Break => node("break", Vec::new()),
        StmtKind::Continue => node("continue", Vec::new()),
        StmtKind::Unmatched => node("unmatched", Vec::new()),
        _ => None,
    }
}

/// An expression as a window reads it from what it was sent, as the first build reads one: a kind it does not know is
/// a name no one gives, and a field missing is what the first build takes for it.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn expr_of(v: &Value) -> Expr {
    let make = |kind: ExprKind| Expr { span: Span::at(1, 1, None), kind, level: 0, id: 0, said: None };
    let boxed = |name: &str| Box::new(v.field(name).map_or_else(|| expr_of(&Value::None), expr_of));
    let text_at = |name: &str, or: &str| match v.field(name) {
        Some(Value::Text(s)) => s.to_string(),
        _ => or.to_string(),
    };
    let args = |name: &str| match v.field(name) {
        Some(Value::List(items)) => items.iter().map(expr_of).collect(),
        _ => Vec::new(),
    };
    if !matches!(v, Value::Rec(_)) {
        return make(ExprKind::Int(0));
    }
    let kind = match text_at("k", "").as_str() {
        "int" => ExprKind::Int(match v.field("n") {
            Some(Value::Int(n)) => i128::from(*n),
            _ => 0,
        }),
        "number" => ExprKind::Number(v.field("n").cloned().unwrap_or_default()),
        "text" => ExprKind::Text(text_at("s", "")),
        "interp" => ExprKind::Interp(parts_of(v.field("parts"))),
        "bool" => ExprKind::Bool(matches!(v.field("v"), Some(Value::Bool(true)))),
        "money" => ExprKind::Money {
            cents: match v.field("cents") {
                Some(Value::Int(n)) => *n,
                _ => 0,
            },
            cur: text_at("cur", "EUR"),
        },
        "name" => ExprKind::Name(text_at("n", "")),
        "pending" => ExprKind::Pending(text_at("name", "")),
        "refusal" => ExprKind::Refusal(text_at("name", "")),
        "offline" => ExprKind::Offline,
        "rows" => {
            let (held, args) = (text_at("name", ""), args("by"));
            ExprKind::Rows { flow: flow_of(&held).to_string(), by: (0..args.len()).collect(), args, held }
        }
        "phrase" => ExprKind::Phrase { set: text_at("set", ""), key: text_at("key", ""), args: args("args") },
        "forgotten" => ExprKind::Forgotten(boxed("subject")),
        "unop" => {
            let op = match text_at("op", "").as_str() {
                "neg" => Unop::Neg,
                "bits" => Unop::Bits,
                _ => Unop::Not,
            };
            ExprKind::Unop { op, a: boxed("a") }
        }
        "binop" => ExprKind::Binop { op: text_at("op", "+"), a: boxed("a"), b: boxed("b") },
        "preview" => ExprKind::Preview { name: text_at("name", ""), args: args("args") },
        "field" => ExprKind::Field {
            a: boxed("a"),
            name: text_at("name", ""),
            at: None,
            rec: None,
            blank: None,
            base: if v.field("maybe") == Some(&Value::Bool(true)) { Base::Maybe } else { Base::There },
        },
        "index" => ExprKind::Index { a: boxed("a"), i: boxed("i") },
        "currency" => ExprKind::Currency { a: boxed("a"), cur: text_at("cur", "EUR") },
        "none" => ExprKind::None,
        "some" => ExprKind::Some(boxed("value")),
        "ok" => ExprKind::Ok(boxed("value")),
        "err" => ExprKind::Err(boxed("value")),
        "tag" => ExprKind::Tag { name: text_at("name", ""), args: args("args") },
        "record" => {
            let fields = match v.field("fields") {
                Some(Value::List(fields)) => fields.iter().map(field_of).collect(),
                _ => Vec::new(),
            };
            ExprKind::Record { name: text_at("name", ""), fields, from: None }
        }
        "try" => ExprKind::Try(boxed("value")),
        // Its cases are for the checker alone.
        "match" => ExprKind::Match(Box::new(Match {
            of: expr_of(v.field("of").unwrap_or(&Value::None)),
            held: match v.field("held") {
                Some(Value::Text(held)) => Some(held.to_string()),
                _ => None,
            },
            cases: Vec::new(),
            body: expr_of(v.field("body").unwrap_or(&Value::None)),
        })),
        "unmatched" => ExprKind::Unmatched,
        "is" => {
            let name = text_at("name", "");
            let pattern = match text_at("pat", "none").as_str() {
                "some" => Pattern::Some(name),
                "tag" => {
                    let names = match v.field("names") {
                        Some(Value::List(names)) => names.iter().map(name_of).collect(),
                        _ => Vec::new(),
                    };
                    Pattern::Tag(name, names)
                }
                "ok" => Pattern::Ok(name),
                "err" => Pattern::Err(name),
                "held" => Pattern::Held(name),
                _ => Pattern::None,
            };
            ExprKind::Is { a: boxed("a"), pattern }
        }
        "fold" => ExprKind::Fold {
            list: boxed("list"),
            init: boxed("init"),
            acc: text_at("acc", "acc"),
            item: text_at("item", "item"),
            shapes: [None, None],
            body: boxed("body"),
        },
        "map" => ExprKind::Map {
            list: boxed("list"),
            item: text_at("item", "item"),
            shape: None,
            body: boxed("body"),
            agg: aggregate_of(&text_at("agg", "")),
            init: v.field("init").map(|init| Box::new(expr_of(init))),
            by: match v.field("by") {
                Some(Value::Text(by)) => Some(by.to_string()),
                _ => None,
            },
            where_: v.field("where").map(|where_| Box::new(expr_of(where_))),
        },
        "call" => ExprKind::Call { name: text_at("name", ""), args: args("args"), as_: None, in_: None },
        "method" => ExprKind::Method {
            recv: boxed("recv"),
            name: text_at("name", ""),
            args: args("args"),
            kind: None,
            as_: None,
            in_: None,
            purpose: None,
        },
        "if" => ExprKind::If { cond: boxed("cond"), then: boxed("then"), els: boxed("else") },
        "block" => ExprKind::Block(lines_of(v.field("lines"))),
        "function" => {
            let params = match v.field("params") {
                Some(Value::List(names)) => names.iter().map(param_of).collect(),
                _ => Vec::new(),
            };
            ExprKind::Lambda(Box::new(Lambda { params, body: *boxed("body") }))
        }
        "apply" => ExprKind::Apply { of: boxed("of"), args: args("args") },
        "range" => ExprKind::Range { from: boxed("from"), to: boxed("to") },
        "list" => ExprKind::List(args("xs")),
        "tuple" => ExprKind::Tuple(args("xs")),
        "entries" => {
            let mut all = args("xs").into_iter();
            ExprKind::Entries(std::iter::from_fn(|| Some((all.next()?, all.next()?))).collect())
        }
        _ => ExprKind::Name(String::new()),
    };
    make(kind)
}

fn name_of(name: &Value) -> String {
    if let Value::Text(name) = name { name.to_string() } else { String::new() }
}

fn field_of(field: &Value) -> FieldValue {
    let name = field.field("name").map(name_of).unwrap_or_default();
    FieldValue { name, value: expr_of(field.field("value").unwrap_or(&Value::None)), at: None, copied: false }
}

fn param_of(name: &Value) -> LambdaParam {
    LambdaParam { name: name_of(name), shape: None, ty: None, span: Span::at(1, 1, None) }
}

// The lines of a block: one it does not know does nothing.
fn lines_of(lines: Option<&Value>) -> Vec<Stmt> {
    let Some(Value::List(lines)) = lines else { return Vec::new() };
    lines.iter().filter_map(|line| Some(Stmt { span: Span::at(1, 1, None), kind: line_of(line)? })).collect()
}

fn line_of(v: &Value) -> Option<StmtKind> {
    let text_at = |name: &str| match v.field(name) {
        Some(Value::Text(s)) => s.to_string(),
        _ => String::new(),
    };
    let at = |name: &str| v.field(name).map_or_else(|| expr_of(&Value::None), expr_of);
    let lines = |name: &str| lines_of(v.field(name));
    Some(match text_at("k").as_str() {
        "let" => StmtKind::Let { name: text_at("name"), shape: None, ty: None, expr: at("value") },
        "var" => StmtKind::Var { name: text_at("name"), ty: None, expr: at("value") },
        "set" => StmtKind::Assign { name: text_at("name"), expr: at("value") },
        "if" => StmtKind::If { cond: at("cond"), then: lines("then"), els: lines("else") },
        "for" => StmtKind::Each { item: text_at("item"), shape: None, list: at("list"), body: lines("lines") },
        "while" => StmtKind::While { cond: at("cond"), body: lines("lines") },
        "value" => StmtKind::Result(at("value")),
        "return" => StmtKind::Return(at("value")),
        "break" => StmtKind::Break,
        "continue" => StmtKind::Continue,
        "unmatched" => StmtKind::Unmatched,
        _ => return None,
    })
}

// The parts of an interpolation, each a literal or an expression.
fn parts_of(parts: Option<&Value>) -> Vec<Part> {
    let Some(Value::List(parts)) = parts else { return Vec::new() };
    parts
        .iter()
        .map(|part| match (part.field("k"), part.field("s")) {
            (Some(Value::Text(k)), Some(Value::Text(s))) if &**k == "lit" => Part::Lit(s.to_string()),
            (Some(Value::Text(k)), _) if &**k == "lit" => Part::Lit(String::new()),
            _ => Part::Expr(part.field("e").map_or_else(|| expr_of(&Value::None), expr_of)),
        })
        .collect()
}

// The aggregate of a `map`, by its name.
fn aggregate_of(name: &str) -> Option<crate::syntax::ast::Aggregate> {
    use crate::syntax::ast::Aggregate;
    match name {
        "sum" => Some(Aggregate::Sum),
        "count" => Some(Aggregate::Count),
        "mean" => Some(Aggregate::Mean),
        "first" => Some(Aggregate::First),
        "last" => Some(Aggregate::Last),
        _ => None,
    }
}
