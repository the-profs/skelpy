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
use crate::value::json::Reads;
use crate::value::list::List;
use crate::value::number::Number;
use crate::value::{Currency, Rec, Value, codec, hex};
use std::sync::Arc;

fn rec(fields: Vec<(&str, Value)>) -> Value {
    Value::Rec(Rec::named(fields))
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

// The parts of a text: those of an expression are written in it, and those of a node are each where it is.
fn parts_value(parts: &[Part], around: Option<&Span>) -> Value {
    list(parts.iter().map(|part| match part {
        Part::Lit(s) => rec(vec![("k", text("lit")), ("s", text(s))]),
        Part::Expr(e) => rec(vec![("k", text("expr")), ("e", written(e, around.unwrap_or(&e.span)))]),
    }))
}

fn attrs_value(attrs: &[Attr]) -> Value {
    list(attrs.iter().map(|attr| {
        rec(vec![
            ("name", text(&attr.name)),
            ("parts", parts_value(&attr.parts, None)),
            ("bound", Value::Bool(attr.bound)),
        ])
    }))
}

fn one_ui(node: &Ui, draws: &Draws) -> Value {
    match &node.kind {
        UiKind::Text(parts) => rec(vec![("k", text("text")), ("parts", parts_value(parts, None))]),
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
            (
                "owns",
                list(owns.iter().map(|own| rec(vec![("name", text(&own.name)), ("init", expr_value(&own.expr))]))),
            ),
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
                    let params = list(on.params.iter().map(|param| text(&param.name)));
                    let reads = on.reads.as_ref().map_or(Value::None, |reads| reads.value());
                    rec(vec![
                        ("event", text(&on.event)),
                        ("params", params),
                        ("reads", reads),
                        ("action", action_value(&on.action)),
                    ])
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
            let known = ["Bool", "Date", "TimeOfDay", "Duration", "Zone", "Id"].into_iter().find(|one| *one == kind);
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

/// An expression as the window reads it. Where it is written is not said, and of what is in it only the line that is
/// not its own.
#[must_use]
pub fn expr_value(e: &Expr) -> Value {
    written(e, &e.span)
}

/// The body of a pure as the window reads it: with the line it is written on, and its file when that is named, which
/// a run that stops in the pure says (`eval::stopped`).
#[must_use]
pub fn body_value(e: &Expr) -> Value {
    written(e, &Span::at(1, 1, None))
}

// Where something is written, said when it is not where what is around it is: its line, and its file.
fn place_of(at: &Span, around: &Span, fields: &mut Vec<(&str, Value)>) {
    if at.line != around.line {
        fields.push(("line", Value::Int(at.line.into())));
    }
    if at.file() != around.file() {
        fields.push(("file", at.file().map_or(Value::None, text)));
    }
}

// An expression written in what is at a place.
#[allow(clippy::too_many_lines)]
fn written(e: &Expr, around: &Span) -> Value {
    let node = |k: &str, mut fields: Vec<(&str, Value)>| {
        fields.push(("k", text(k)));
        if let Some(once) = e.once {
            fields.push(("once", Value::Int(once.into())));
        }
        place_of(&e.span, around, &mut fields);
        rec(fields)
    };
    let at = |inside: &Expr| written(inside, &e.span);
    let all = |inside: &[Expr]| list(inside.iter().map(at));
    match &e.kind {
        // The checker holds a number to 64 bits.
        ExprKind::Int(n) => node("int", vec![("n", i64::try_from(*n).map_or(Value::None, Value::Int))]),
        // The checker says the kind of every number a program writes.
        ExprKind::Literal(n) => node("number", vec![("n", text(&n.text))]),
        ExprKind::Number(n) => node("number", vec![("n", n.clone())]),
        ExprKind::Text(s) => node("text", vec![("s", text(s))]),
        ExprKind::Pattern(written) => node("pattern", vec![("s", text(written))]),
        ExprKind::Interp(parts) => node("interp", vec![("parts", parts_value(parts, Some(&e.span)))]),
        ExprKind::Bool(v) => node("bool", vec![("v", Value::Bool(*v))]),
        ExprKind::Money { cents, cur } => node("money", vec![("cents", Value::Int(*cents)), ("cur", text(cur))]),
        ExprKind::Name(n) => node("name", vec![("n", text(n))]),
        ExprKind::Pending { name, args } => node("pending", vec![("name", text(name)), ("args", all(args))]),
        ExprKind::Refusal { name, args, err } => {
            node("refusal", vec![("name", text(name)), ("args", all(args)), ("err", Value::Bool(*err))])
        }
        ExprKind::Offline => node("offline", Vec::new()),
        // Rows that are one for the window are the value of a name; else its name for them starts with this one.
        ExprKind::Rows { held, by, .. } if by.is_empty() => node("name", vec![("n", text(held))]),
        ExprKind::Rows { held, args, by, .. } => {
            node("rows", vec![("name", text(held)), ("by", list(by.iter().map(|nth| at(&args[*nth]))))])
        }
        ExprKind::Phrase { set, key, args } => {
            node("phrase", vec![("set", text(set)), ("key", text(key)), ("args", all(args))])
        }
        ExprKind::Forgotten(subject) => node("forgotten", vec![("subject", at(subject))]),
        ExprKind::Related { who, row, relation, roles, .. } => {
            let mut fields = vec![("who", at(who)), ("row", at(row)), ("relation", text(relation))];
            if let Some(roles) = roles {
                fields.push(("roles", list(roles.iter().map(|role| text(role)))));
            }
            node("related", fields)
        }
        ExprKind::List(xs) => node("list", vec![("xs", all(xs))]),
        ExprKind::Tuple(xs) => node("tuple", vec![("xs", all(xs))]),
        // Each key, and its value after it.
        ExprKind::Entries(entries) => {
            node("entries", vec![("xs", list(entries.iter().flat_map(|(key, value)| [key, value]).map(at)))])
        }
        ExprKind::Unop { op, a } => {
            let op = match op {
                Unop::Not => "not",
                Unop::Neg => "neg",
                Unop::Bits => "bits",
            };
            node("unop", vec![("op", text(op)), ("a", at(a))])
        }
        ExprKind::Binop { op, a, b } => node("binop", vec![("op", text(op)), ("a", at(a)), ("b", at(b))]),
        ExprKind::Preview { name, args } => node("preview", vec![("name", text(name)), ("args", all(args))]),
        // What a person's field reads as once forgotten goes with it, so a window reads one as the server does.
        ExprKind::Field { a, name, blank, base, .. } => {
            let mut fields = vec![("a", at(a)), ("name", text(name))];
            if *base == Base::Maybe {
                fields.push(("maybe", Value::Bool(true)));
            }
            if let Some(blank) = blank {
                fields.push(("blank", at(blank)));
            }
            node("field", fields)
        }
        ExprKind::Index { a, i } => node("index", vec![("a", at(a)), ("i", at(i))]),
        ExprKind::None => node("none", Vec::new()),
        ExprKind::Some(value) => node("some", vec![("value", at(value))]),
        ExprKind::Ok(value) => node("ok", vec![("value", at(value))]),
        ExprKind::Err(value) => node("err", vec![("value", at(value))]),
        ExprKind::Tag { name, args } => node("tag", vec![("name", text(name)), ("args", all(args))]),
        ExprKind::Try(value) => node("try", vec![("value", at(value))]),
        ExprKind::Match(it) => {
            let mut fields = vec![("of", at(&it.of)), ("body", at(&it.body))];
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
            let mut fields = vec![("a", at(a)), ("pat", text(pat)), ("name", text(name))];
            if let Pattern::Tag(_, names) = pattern
                && !names.is_empty()
            {
                fields.push(("names", list(names.iter().map(|name| text(name)))));
            }
            node("is", fields)
        }
        ExprKind::Call { name, args, .. } => node("call", vec![("name", text(name)), ("args", all(args))]),
        ExprKind::Method { recv, name, args, of_text, reads, .. } => {
            let mut fields = vec![("recv", at(recv)), ("name", text(name)), ("args", all(args))];
            // Which `take` it is, that of a text or of a list, the window cannot tell before it has the value.
            fields.extend(of_text.then_some(("text", Value::Bool(true))));
            fields.extend(reads.as_ref().map(|reads| ("reads", reads.value())));
            node("method", fields)
        }
        ExprKind::If { cond, then, els } => node("if", vec![("cond", at(cond)), ("then", at(then)), ("else", at(els))]),
        ExprKind::Currency { a, cur } => node("currency", vec![("a", at(a)), ("cur", text(cur))]),
        ExprKind::Block(lines) => node("block", vec![("lines", lines_value(lines, &e.span))]),
        ExprKind::Lambda(it) => {
            let params = list(it.params.iter().map(|param| text(&param.name)));
            node("function", vec![("params", params), ("body", at(&it.body))])
        }
        ExprKind::Apply { of, args } => node("apply", vec![("of", at(of)), ("args", all(args))]),
        ExprKind::Range { from, to } => node("range", vec![("from", at(from)), ("to", at(to))]),
        ExprKind::Record { name, fields, .. } => {
            // A field taken from the record `..order` names is said to be, so that a window copies that record as the
            // server does, which makes no new one of a record nothing else holds.
            let fields = fields.iter().map(|one| {
                let mut field = vec![("name", text(&one.name)), ("value", at(&one.value))];
                field.extend(one.copied.then_some(("copied", Value::Bool(true))));
                rec(field)
            });
            node("record", vec![("name", text(name)), ("fields", list(fields))])
        }
        // What a window never evaluates is sent as what it is.
        ExprKind::Declassify { .. } => node("declassify", Vec::new()),
        ExprKind::Asked(_) => node("asked", Vec::new()),
    }
}

// The lines of a block that gives a value, as the window reads them. The cases of a `match` are for the checker alone.
fn lines_value(lines: &[Stmt], around: &Span) -> Value {
    list(lines.iter().filter_map(|line| line_value(line, around)))
}

fn line_value(line: &Stmt, around: &Span) -> Option<Value> {
    let node = |k: &str, mut fields: Vec<(&str, Value)>| {
        fields.push(("k", text(k)));
        place_of(&line.span, around, &mut fields);
        Some(rec(fields))
    };
    let at = |inside: &Expr| written(inside, &line.span);
    let lines_value = |inside: &[Stmt]| lines_value(inside, &line.span);
    match &line.kind {
        StmtKind::Let { name, expr, .. } => node("let", vec![("name", text(name)), ("value", at(expr))]),
        StmtKind::Var { name, expr, .. } => node("var", vec![("name", text(name)), ("value", at(expr))]),
        StmtKind::Assign { name, expr } => node("set", vec![("name", text(name)), ("value", at(expr))]),
        StmtKind::If { cond, then, els } => {
            node("if", vec![("cond", at(cond)), ("then", lines_value(then)), ("else", lines_value(els))])
        }
        StmtKind::Each { item, list, body, .. } => {
            node("for", vec![("item", text(item)), ("list", at(list)), ("lines", lines_value(body))])
        }
        StmtKind::While { cond, body } => node("while", vec![("cond", at(cond)), ("lines", lines_value(body))]),
        StmtKind::Result(value) => node("value", vec![("value", at(value))]),
        StmtKind::Return(value) => node("return", value.iter().map(|value| ("value", at(value))).collect()),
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
    read(v, &Span::at(1, 1, None))
}

// Where something is written, by what it was sent with and where what is around it is.
fn placed_in(v: &Value, around: &Span) -> Span {
    let line = match v.field("line") {
        Some(Value::Int(line)) => u32::try_from(*line).unwrap_or(around.line),
        _ => around.line,
    };
    match v.field("file") {
        Some(Value::Text(file)) => Span::at(line, 1, Some(&Arc::from(&**file))),
        Some(_) => Span::at(line, 1, None),
        None => around.to(line, 1),
    }
}

// An expression written in what is at a place, as it was sent.
#[allow(clippy::too_many_lines)]
fn read(v: &Value, around: &Span) -> Expr {
    let span = placed_in(v, around);
    let expr_of = |inside: &Value| read(inside, &span);
    let once = match v.field("once") {
        Some(Value::Int(once)) => u32::try_from(*once).ok(),
        _ => None,
    };
    let make = |kind: ExprKind| Expr { span: span.clone(), kind, level: 0, id: 0, said: None, once };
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
        "pattern" => ExprKind::Pattern(text_at("s", "")),
        "interp" => ExprKind::Interp(parts_of(v.field("parts"), &span)),
        "bool" => ExprKind::Bool(matches!(v.field("v"), Some(Value::Bool(true)))),
        "money" => ExprKind::Money {
            cents: match v.field("cents") {
                Some(Value::Int(n)) => *n,
                _ => 0,
            },
            cur: text_at("cur", "EUR"),
        },
        "name" => ExprKind::Name(text_at("n", "")),
        "pending" => ExprKind::Pending { name: text_at("name", ""), args: args("args") },
        "refusal" => ExprKind::Refusal {
            name: text_at("name", ""),
            args: args("args"),
            err: matches!(v.field("err"), Some(Value::Bool(true))),
        },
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
            blank: v.field("blank").map(|blank| Box::new(expr_of(blank))),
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
                Some(Value::List(fields)) => fields.iter().map(|field| field_of(field, &span)).collect(),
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
        "call" => ExprKind::Call { name: text_at("name", ""), args: args("args"), as_: None, in_: None },
        "method" => ExprKind::Method {
            recv: boxed("recv"),
            name: text_at("name", ""),
            args: args("args"),
            kind: None,
            reads: v.field("reads").and_then(Reads::of_value).map(Arc::new),
            as_: None,
            in_: None,
            purpose: None,
            of_text: matches!(v.field("text"), Some(Value::Bool(true))),
        },
        "if" => ExprKind::If { cond: boxed("cond"), then: boxed("then"), els: boxed("else") },
        "block" => ExprKind::Block(lines_of(v.field("lines"), &span)),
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

fn field_of(field: &Value, around: &Span) -> FieldValue {
    let name = field.field("name").map(name_of).unwrap_or_default();
    let copied = matches!(field.field("copied"), Some(Value::Bool(true)));
    FieldValue { name, value: read(field.field("value").unwrap_or(&Value::None), around), at: None, copied }
}

fn param_of(name: &Value) -> LambdaParam {
    LambdaParam { name: name_of(name), shape: None, ty: None, span: Span::at(1, 1, None) }
}

// The lines of a block: one it does not know does nothing.
fn lines_of(lines: Option<&Value>, around: &Span) -> Vec<Stmt> {
    let Some(Value::List(lines)) = lines else { return Vec::new() };
    lines
        .iter()
        .filter_map(|line| {
            let span = placed_in(line, around);
            Some(Stmt { kind: line_of(line, &span)?, span })
        })
        .collect()
}

// A line written at a place.
fn line_of(v: &Value, span: &Span) -> Option<StmtKind> {
    let text_at = |name: &str| match v.field(name) {
        Some(Value::Text(s)) => s.to_string(),
        _ => String::new(),
    };
    let expr_of = |inside: &Value| read(inside, span);
    let at = |name: &str| v.field(name).map_or_else(|| expr_of(&Value::None), expr_of);
    let lines = |name: &str| lines_of(v.field(name), span);
    Some(match text_at("k").as_str() {
        "let" => StmtKind::Let { name: text_at("name"), shape: None, ty: None, expr: at("value") },
        "var" => StmtKind::Var { name: text_at("name"), ty: None, expr: at("value") },
        "set" => StmtKind::Assign { name: text_at("name"), expr: at("value") },
        "if" => StmtKind::If { cond: at("cond"), then: lines("then"), els: lines("else") },
        "for" => StmtKind::Each { item: text_at("item"), shape: None, list: at("list"), body: lines("lines") },
        "while" => StmtKind::While { cond: at("cond"), body: lines("lines") },
        "value" => StmtKind::Result(at("value")),
        "return" => StmtKind::Return(v.field("value").map(expr_of)),
        "break" => StmtKind::Break,
        "continue" => StmtKind::Continue,
        "unmatched" => StmtKind::Unmatched,
        _ => return None,
    })
}

// The parts of an interpolation, each a literal or an expression.
fn parts_of(parts: Option<&Value>, around: &Span) -> Vec<Part> {
    let expr_of = |inside: &Value| read(inside, around);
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
