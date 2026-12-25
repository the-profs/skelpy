//! How a window draws a view (docs/design/views.md): the elements of its template, as they are written, with no element
//! of Skelpy's own around them, so a stylesheet styles what the author wrote. Each paint walks the screen and sends the
//! page only what differs: an attribute, a text, an element that came or went. An element is the same element from one
//! paint to the next when it stands at the same place of the tree, in the same row of a `for` by the row's key, so what
//! a person is typing in it and the focus stay. A hole is put in as text, never as markup.
//!
//! A paint that changes nothing makes nothing: the key of each node is written in one buffer and its node found by it,
//! the attributes and texts are written in another and compared with what the page holds, and the names a node was
//! drawn inside are shared by every node drawn inside them.

use crate::ops;
use crate::page::Kind;
use crate::window::Window;
use skelpy_client::holes::Binding;
use skelpy_core::bounds::READ_STEPS;
use skelpy_core::map::{Map, Set};
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, json_of};
use skelpy_core::value::list::List;
use skelpy_core::wire::rows_name;
use std::borrow::Cow;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;

// The attributes whose value is an address. One whose scheme is not of the web, mailto, or none is not set: a value from
// the data is never code.
const ADDRESSES: [&str; 8] = ["href", "xlink:href", "src", "action", "formaction", "poster", "cite", "srcset"];

fn text_of<'v>(value: &'v Value, name: &str) -> &'v str {
    match value.field(name) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

fn arc_of(value: &Value, name: &str) -> Arc<str> {
    match value.field(name) {
        Some(Value::Text(text)) => text.into(),
        _ => Arc::from(""),
    }
}

// A list a node holds, or none.
fn list_of<'v>(value: &'v Value, name: &str) -> Option<&'v List> {
    match value.field(name) {
        Some(Value::List(list)) => Some(list),
        _ => None,
    }
}

/// A value as a page shows it, written after `out`: a text as it is, none as nothing, and `some` as what it holds.
pub fn write_shown(out: &mut String, value: &Value) {
    match value {
        Value::Text(text) => out.push_str(text),
        Value::None => {}
        Value::Some(inner) => write_shown(out, inner),
        other => out.push_str(&other.show()),
    }
}

/// What a control shows of the value it is bound to, written after `out`, as a person types one: an amount without its
/// currency, `12.50`, which the page says beside it.
pub fn write_controlled(out: &mut String, value: &Value) {
    match value {
        Value::Some(inner) => write_controlled(out, inner),
        Value::Money { amount, currency } => out.push_str(&currency.write(*amount)),
        other => write_shown(out, other),
    }
}

/// What a control is bound to in the value its window keeps: the value itself, or a field of the record it is.
#[must_use]
pub fn bound_in<'v>(kept: &'v Value, model: &Value) -> Option<&'v Value> {
    let Some(Value::List(fields)) = model.field("fields") else { return Some(kept) };
    fields.iter().try_fold(kept, |held, field| if let Value::Text(field) = field { held.field(field) } else { None })
}

// Whether a text starts with a scheme, `javascript:`, after the spaces before it.
fn has_scheme(text: &str) -> bool {
    let trimmed = text.trim_start();
    let Some(colon) = trimmed.find(':') else { return false };
    let scheme = &trimmed[..colon];
    let mut letters = scheme.chars();
    letters.next().is_some_and(|first| first.is_ascii_alphabetic())
        && letters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

// Whether an address is of the web or a mail.
fn is_safe(text: &str) -> bool {
    let trimmed = text.trim().as_bytes();
    let starts = |scheme: &[u8]| trimmed.len() >= scheme.len() && trimmed[..scheme.len()].eq_ignore_ascii_case(scheme);
    starts(b"http:") || starts(b"https:") || starts(b"mailto:")
}

/// A value as a widget is given it: a person's own value as it is, and another's, which the window holds sealed, as null.
#[must_use]
pub fn prop_json(value: &Value) -> Json {
    json_of(value, &mut |held| match held {
        Value::Personal(personal) => prop_json(&personal.value),
        _ => Json::Null,
    })
}

// Whether an attribute says which option a <select> holds, which is set once its options are there.
fn is_choice(node: &Value, name: &str) -> bool {
    name == "value" && text_of(node, "tag") == "select"
}

// An attribute the template writes, by its name.
fn written<'v>(node: &'v Value, name: &str) -> Option<&'v Value> {
    list_of(node, "attrs").into_iter().flat_map(List::iter).find(|attr| text_of(attr, "name") == name)
}

/// Where a paint is within the children of one element: what they were, by their keys, what they are now, and the key
/// of the node it is at, written as the walk goes down and taken back as it comes up.
/// What paints let go of, for the next to take.
#[derive(Default)]
pub struct Spare {
    maps: Vec<Map<String, u32>>,
    orders: Vec<Vec<u32>>,
    keys: Vec<String>,
}

struct Placing {
    before: Map<String, u32>,
    now: Map<String, u32>,
    order: Vec<u32>,
    svg: bool,
    parent: u32,
    key: String,
}

impl Window {
    /// The screen drawn now: the view whole, sending the page only what differs.
    pub fn paint(&mut self) {
        self.page.paint += 1;
        self.left = READ_STEPS;
        let mut drawn = Set::default();
        let ui = self.session.ui.clone();
        if let Value::List(nodes) = &ui {
            self.place(0, nodes, &mut drawn);
        }
        // An instance not drawn is gone: when it appears again, its own values start again.
        self.owns.retain(|at, _| drawn.contains(at));
        for id in self.page.sweep() {
            self.ops.node(ops::RELEASE, id, &[]);
        }
        let note = self.note();
        let arrived = std::mem::take(&mut self.session.arrived);
        self.ops.painted(self.session.told.slow, arrived, self.session.told.audits, &note);
    }

    /// The last paint took more than a frame, which the note says from then on.
    pub fn late(&mut self) {
        self.frame = true;
    }

    // The note under the page: what each patch cost, which the page shows under --slow.
    fn note(&self) -> String {
        let cost = &self.session.cost;
        let mut parts: Vec<String> = Vec::new();
        let mut add = |part: String| {
            if !part.is_empty() {
                parts.push(part);
            }
        };
        add(format!("patch {} B", cost.bytes));
        if !cost.fields.is_empty() {
            add(format!("fields {}", cost.fields));
        }
        if !cost.flows.is_empty() {
            add(format!("flows {}", cost.flows));
        }
        if !cost.cause.is_empty() {
            add(cost.cause.clone());
        } else if !cost.effects.is_empty() {
            add(format!("effects {}", cost.effects));
        }
        if self.frame {
            add("frame".into());
        }
        if self.session.told.slow {
            add("slow".into());
        }
        parts.join(" · ")
    }

    // A name of the window, a local, a flow, or one the nodes are drawn inside, as it is now.
    fn lookup(&self, name: &str) -> Option<&Value> {
        for binding in self.bound.iter().rev() {
            if *binding.name == *name {
                return Some(binding.own.as_ref().and_then(|own| self.owns.get(own)).unwrap_or(&binding.value));
            }
        }
        self.session.env.get(name)
    }

    // Runs `paint` with names bound, as the children of a `for` row or of an `if` that found a row see them.
    fn within(&mut self, bindings: impl IntoIterator<Item = Binding>, paint: impl FnOnce(&mut Window)) {
        let depth = self.bound.len();
        let outer = self.shared.take();
        self.bound.extend(bindings);
        paint(self);
        self.bound.truncate(depth);
        self.shared = outer;
    }

    // The names nodes are drawn inside now, shared by all of them.
    fn captured_now(&mut self) -> Rc<[Binding]> {
        self.shared.get_or_insert_with(|| Rc::from(self.bound.as_slice())).clone()
    }

    // The children of `parent`, made to be the nodes of `nodes`, in order.
    fn place(&mut self, parent: u32, nodes: &List, drawn: &mut Set<Arc<str>>) {
        let Some(node) = self.page.nodes.get_mut(&parent) else { return };
        let before = std::mem::take(&mut node.held);
        // The elements inside an `<svg>` are of SVG, but inside its `<foreignObject>`.
        let svg = match &node.kind {
            Kind::Element { svg, tag } => *svg && &**tag != "foreignObject",
            _ => false,
        };
        // What a paint holds as it goes is taken from what the paints before let go of, so one that changes nothing
        // asks for no memory.
        let mut placing = Placing {
            before,
            now: self.spare.maps.pop().unwrap_or_default(),
            order: self.spare.orders.pop().unwrap_or_default(),
            svg,
            parent,
            key: self.spare.keys.pop().unwrap_or_default(),
        };
        self.gather(nodes, &mut placing, drawn);
        let Placing { mut before, now, order, mut key, .. } = placing;
        before.clear();
        key.clear();
        self.spare.maps.push(before);
        self.spare.keys.push(key);
        // The page is told the children of an element only when they are not those it holds, in their order.
        if let Some(node) = self.page.nodes.get_mut(&parent) {
            let mut order = order;
            if node.children != order {
                self.ops.children(parent, &order);
                std::mem::swap(&mut node.children, &mut order);
            }
            order.clear();
            self.spare.orders.push(order);
            node.held = now;
        }
    }

    // The node of the key `placing` is at, when it held one of `kind` the paint before: its key is taken with it.
    fn claim(&mut self, placing: &mut Placing, kind: impl Fn(&Kind) -> bool) -> Option<(String, u32)> {
        let (key, id) = placing.before.remove_entry(placing.key.as_str())?;
        self.page.nodes.get(&id).is_some_and(|node| kind(&node.kind)).then_some((key, id))
    }

    // A node placed by this paint, at its key.
    fn placed(&mut self, placing: &mut Placing, key: String, id: u32) {
        if let Some(node) = self.page.nodes.get_mut(&id) {
            node.painted = self.page.paint;
        }
        placing.now.insert(key, id);
        placing.order.push(id);
    }

    // The nodes `nodes` draw under one parent: an `if`, a `for`, and an instance draw their nodes in its place.
    fn gather(&mut self, nodes: &List, placing: &mut Placing, drawn: &mut Set<Arc<str>>) {
        for (index, node) in nodes.iter().enumerate() {
            let mark = placing.key.len();
            let _ = write!(placing.key, "/{index}");
            match text_of(node, "k") {
                "el" => {
                    placing.key.push('<');
                    placing.key.push_str(text_of(node, "tag"));
                    let (key, id) = match self.claim(placing, |kind| matches!(kind, Kind::Element { .. })) {
                        Some(held) => held,
                        None => (placing.key.clone(), self.make(node, placing.svg, placing.parent)),
                    };
                    self.placed(placing, key, id);
                    self.fill(id, node, drawn);
                }
                "text" => {
                    placing.key.push('#');
                    let (key, id) = if let Some(held) = self.claim(placing, |kind| *kind == Kind::Text) {
                        held
                    } else {
                        let id = self.page.add(Kind::Text, placing.parent);
                        self.ops.node(ops::TEXT, id, &[]);
                        (placing.key.clone(), id)
                    };
                    self.placed(placing, key, id);
                    let mut text = std::mem::take(&mut self.scratch);
                    text.clear();
                    if let Some(parts) = list_of(node, "parts") {
                        self.write_parts(&mut text, parts);
                    }
                    if let Some(held) = self.page.nodes.get_mut(&id)
                        && held.data != text
                    {
                        self.ops.node(ops::DATA, id, &[&text]);
                        held.data.clone_from(&text);
                    }
                    self.scratch = text;
                }
                "if" => {
                    let (then, chosen, bindings) = self.branch(node);
                    placing.key.push_str(if then { "?t" } else { "?e" });
                    if let Some(Value::List(nodes)) = &chosen {
                        self.within(bindings, |window| window.gather(nodes, placing, drawn));
                    }
                }
                "for" => self.rows(node, placing, drawn),
                "given" => {
                    if let Some(owns) = list_of(node, "owns") {
                        let owns: Vec<&Value> = owns.iter().collect();
                        self.instance(node, &owns, placing, drawn);
                    }
                }
                "widget" => self.widget(node, placing, drawn),
                _ => {}
            }
            placing.key.truncate(mark);
        }
    }

    // A widget runs in a frame of its own, found again by its place, with the props this paint gives it.
    fn widget(&mut self, node: &Value, placing: &mut Placing, drawn: &mut Set<Arc<str>>) {
        placing.key.push_str("<widget");
        let (key, id) = if let Some(held) = self.claim(placing, |kind| *kind == Kind::Widget) {
            held
        } else {
            let id = self.page.add(Kind::Widget, placing.parent);
            self.ops.node(ops::WIDGET, id, &[text_of(node, "name"), text_of(node, "address")]);
            (placing.key.clone(), id)
        };
        self.placed(placing, key, id);
        self.fill(id, node, drawn);
        let props: Vec<(String, Json)> = list_of(node, "props")
            .map(|props| {
                props
                    .iter()
                    .map(|prop| {
                        let value = prop.field("expr").map_or(Value::None, |expr| self.value(expr));
                        (text_of(prop, "name").to_string(), prop_json(&value))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let props = Json::Object(props).line();
        if let Some(held) = self.page.nodes.get_mut(&id)
            && held.props != props
        {
            self.ops.node(ops::PROPS, id, &[&props]);
            held.props = props;
        }
    }

    // The branch of an `if` to show, its nodes, and what `is some(name)` found, which its children see by that name.
    fn branch(&mut self, node: &Value) -> (bool, Option<Value>, Vec<Binding>) {
        let cond = node.field("cond").unwrap_or(&Value::None);
        // `forgotten caller` is answered by the server's flag, whether or not the window was sent who its caller is.
        let subject = cond.field("subject");
        let (matched, bindings) = if text_of(cond, "k") == "forgotten"
            && subject.is_some_and(|subject| text_of(subject, "k") == "name" && text_of(subject, "n") == "caller")
        {
            (self.session.told.forgotten, Vec::new())
        } else {
            let (value, binds) = self.bound_value(cond);
            let bindings = binds.into_iter().map(|(name, value)| Binding { name: name.into(), value, own: None });
            (value.is_truthy(), bindings.collect())
        };
        let chosen = node.field(if matched { "then" } else { "else" }).cloned();
        (matched, chosen, if matched { bindings } else { Vec::new() })
    }

    // The name the window holds the rows of a flow by: with the arguments that read a row the node is drawn inside,
    // `by`, when the flow is given some, since each row has rows of its own.
    fn rows_of<'n>(&mut self, flow: &'n str, node: &Value, by: &str) -> Cow<'n, str> {
        match list_of(node, by) {
            Some(by) if !by.is_empty() => {
                let given: Vec<Value> = by.iter().map(|arg| self.value(arg)).collect();
                Cow::Owned(rows_name(flow, &given))
            }
            _ => Cow::Borrowed(flow),
        }
    }

    // One copy of the children for each row, found again by its key.
    fn rows(&mut self, node: &Value, placing: &mut Placing, drawn: &mut Set<Arc<str>>) {
        let list = match node.field("source") {
            Some(source) if !matches!(source, Value::None) => Some(self.value(source)),
            _ => {
                let name = self.rows_of(text_of(node, "flow"), node, "by");
                self.lookup(&name).cloned()
            }
        };
        let Some(Value::List(rows)) = list else { return };
        let item = arc_of(node, "item");
        let key_expr = node.field("key").filter(|expr| !matches!(expr, Value::None));
        let Some(children) = list_of(node, "children") else { return };
        let mut used: Set<String> = Set::default();
        let mark = placing.key.len();
        for (index, row) in rows.iter().enumerate() {
            let binding = Binding { name: item.clone(), value: row.clone(), own: None };
            self.within([binding], |window| {
                let mut row_key = match key_expr {
                    Some(expr) => window.value(expr).show(),
                    None => index.to_string(),
                };
                // Two rows of one key are two rows.
                while used.contains(&row_key) {
                    row_key.push('\'');
                }
                placing.key.push('@');
                placing.key.push_str(&row_key);
                used.insert(row_key);
                window.gather(children, placing, drawn);
                placing.key.truncate(mark);
            });
        }
    }

    // A component's instance, or a screen, with own values: each is found by the place of the instance, the element it
    // is drawn in and its key there, and starts at its value the first time the instance is drawn.
    fn instance(&mut self, node: &Value, owns: &[&Value], placing: &mut Placing, drawn: &mut Set<Arc<str>>) {
        let Some((own, rest)) = owns.split_first() else {
            placing.key.push('$');
            if let Some(children) = list_of(node, "children") {
                self.gather(children, placing, drawn);
            }
            return;
        };
        let name = arc_of(own, "name");
        let at: Arc<str> = format!("{}{}${name}", placing.parent, placing.key).into();
        drawn.insert(at.clone());
        if !self.owns.contains_key(&at) {
            let init = own.field("init").map_or(Value::None, |init| self.value(init));
            self.owns.insert(at.clone(), init);
        }
        let value = self.owns.get(&at).cloned().unwrap_or(Value::None);
        self.within([Binding { name, value, own: Some(at) }], |window| {
            window.instance(node, rest, placing, drawn);
        });
    }

    fn make(&mut self, node: &Value, svg: bool, parent: u32) -> u32 {
        let tag = arc_of(node, "tag");
        let svg = svg || &*tag == "svg";
        let id = self.page.add(Kind::Element { tag: tag.clone(), svg }, parent);
        self.ops.element(id, svg, &tag);
        if &*tag == "dialog" && !svg {
            self.ops.node(ops::DIALOG, id, &[]);
        }
        // Of the radios bound to one value one is chosen, and the arrows of the keyboard go from one to the next, which
        // a browser does for those of one name.
        if &*tag == "input"
            && written(node, "name").is_none()
            && let Some(kind) = written(node, "type")
            && let Some(model @ Value::Rec(_)) = node.field("model")
            && list_of(kind, "parts").and_then(|parts| parts.get(0)).is_some_and(|part| text_of(part, "s") == "radio")
        {
            let name = text_of(model, "name");
            let own =
                self.bound.iter().rev().find(|binding| *binding.name == *name).and_then(|bound| bound.own.clone());
            self.ops.node(ops::SET_ATTR, id, &["name", own.as_deref().unwrap_or(name)]);
        }
        id
    }

    fn fill(&mut self, id: u32, node: &Value, drawn: &mut Set<Arc<str>>) {
        let captured = self.captured_now();
        if let Some(held) = self.page.nodes.get_mut(&id) {
            held.spec = node.clone();
            held.captured = captured;
        }
        // What the person did to a control is taken back once no call of theirs is on its way, unless the data says so too.
        let again = self.page.nodes.get(&id).is_some_and(|held| held.touched) && !self.session.calling();
        if again && let Some(held) = self.page.nodes.get_mut(&id) {
            held.touched = false;
        }
        self.attributes(id, node, again);
        let live = match node.field("live") {
            Some(Value::Int(ms)) => *ms,
            _ => 0,
        };
        let Some(held) = self.page.nodes.get_mut(&id) else { return };
        if held.live != live {
            held.live = live;
            self.ops.number(ops::LIVE, id, u32::try_from(live.max(0)).unwrap_or(u32::MAX));
        }
        let flow = text_of(node, "scroll");
        if !flow.is_empty() {
            let flow = self.rows_of(flow, node, "scroll_by");
            if let Some(held) = self.page.nodes.get_mut(&id)
                && held.flow != flow
            {
                self.ops.node(ops::FLOW, id, &[&flow]);
                held.flow = flow.into_owned();
            }
        }
        if let Some(children) = list_of(node, "children") {
            self.place(id, children, drawn);
        } else if self.page.nodes.get(&id).is_some_and(|held| !held.children.is_empty()) {
            self.place(id, &List::default(), drawn);
        }
        self.control(id, node);
    }

    // What a control shows of the value it is bound to, once its options are there: what a person typed as they typed
    // it, while that is still the value, and the value once the program changed it, even with the focus.
    fn control(&mut self, id: u32, node: &Value) {
        let mut text = std::mem::take(&mut self.scratch);
        text.clear();
        let mut bound = true;
        if let Some(model @ Value::Rec(_)) = node.field("model") {
            let kept = self.lookup(text_of(model, "name"));
            if let Some(value) = kept.and_then(|kept| bound_in(kept, model)) {
                write_controlled(&mut text, value);
            }
        } else if text_of(node, "tag") == "select"
            && let Some(attr) = written(node, "value")
        {
            bound = self.attr_value(&mut text, "value", attr);
        } else {
            bound = false;
        }
        if bound
            && let Some(held) = self.page.nodes.get_mut(&id)
            && held.given.as_ref() != Some(&text)
        {
            held.given = None;
            if std::mem::take(&mut held.invalid) {
                self.ops.node(ops::INVALID, id, &[""]);
            }
            self.ops.node(ops::MODEL, id, &[&text]);
        }
        self.scratch = text;
    }

    // The attributes of an element as the template sets them now, each compared with what the page holds: those it
    // holds are in the template's order, so one walk finds what is new, what changed, and what went. `again` says anew
    // whether a control is ticked, which a person changed since.
    fn attributes(&mut self, id: u32, node: &Value, again: bool) {
        let mut text = std::mem::take(&mut self.scratch);
        let mut at = 0;
        for attr in list_of(node, "attrs").into_iter().flat_map(List::iter) {
            let Some(Value::Text(name)) = attr.field("name") else { continue };
            if is_choice(node, name) {
                continue;
            }
            text.clear();
            let set = self.attr_value(&mut text, name, attr);
            if again && &**name == "checked" && matches!(attr.field("bound"), Some(Value::Bool(true))) {
                if set {
                    self.ops.node(ops::SET_ATTR, id, &[name, &text]);
                } else {
                    self.ops.node(ops::REMOVE_ATTR, id, &[name]);
                }
            }
            if !set {
                continue;
            }
            let Some(held) = self.page.nodes.get_mut(&id) else { break };
            // Those the page holds before this one in the template and not set now are taken away.
            if let Some(found) = held.attrs[at..].iter().position(|(one, _)| **one == **name) {
                for (gone, _) in held.attrs.drain(at..at + found) {
                    self.ops.node(ops::REMOVE_ATTR, id, &[&gone]);
                }
                if held.attrs[at].1 != text {
                    self.ops.node(ops::SET_ATTR, id, &[name, &text]);
                    held.attrs[at].1.clone_from(&text);
                }
            } else {
                self.ops.node(ops::SET_ATTR, id, &[name, &text]);
                held.attrs.insert(at, (name.into(), text.clone()));
            }
            at += 1;
        }
        if let Some(held) = self.page.nodes.get_mut(&id) {
            for (gone, _) in held.attrs.drain(at..) {
                self.ops.node(ops::REMOVE_ATTR, id, &[&gone]);
            }
        }
        self.scratch = text;
    }

    // What an attribute holds now, written after `out`, or false when it is not set: a `Bool` sets it or takes it away,
    // `none` takes it away, and an address that is not of the web is not set.
    fn attr_value(&mut self, out: &mut String, name: &str, attr: &Value) -> bool {
        let Some(parts) = list_of(attr, "parts") else { return true };
        let bound = matches!(attr.field("bound"), Some(Value::Bool(true)));
        let single = parts.len() == 1 && parts.get(0).is_some_and(|part| text_of(part, "k") == "expr");
        if bound && single {
            let value = parts.get(0).and_then(|part| part.field("e")).map_or(Value::None, |expr| self.value(expr));
            match value {
                // An attribute of ARIA says `true` or `false`; any other is there or not.
                Value::Bool(on) if name.starts_with("aria-") => {
                    out.push_str(if on { "true" } else { "false" });
                    return true;
                }
                Value::Bool(true) => return true,
                Value::Bool(false) | Value::None => return false,
                other => write_shown(out, &other),
            }
        } else {
            self.write_parts(out, parts);
        }
        let address = ADDRESSES.iter().any(|one| one.eq_ignore_ascii_case(name));
        !(address && has_scheme(out) && !is_safe(out))
    }

    fn write_parts(&mut self, out: &mut String, parts: &List) {
        for part in parts.iter() {
            if text_of(part, "k") == "lit" {
                out.push_str(text_of(part, "s"));
            } else {
                let value = part.field("e").map_or(Value::None, |expr| self.value(expr));
                write_shown(out, &value);
            }
        }
    }
}
