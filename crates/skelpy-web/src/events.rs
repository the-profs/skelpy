//! What a person does on the page, as the window reads it: an event an element says it acts on, what an input bound by
//! `s-model` holds, a form that sends a call, and an event a widget gives. The page tells the window which element and
//! what; the window does what the element was drawn to do, with the names it was drawn inside.

use crate::ops;
use crate::page::Kind;
use crate::paint::shown;
use crate::window::Window;
use skelpy_client::holes::Binding;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::number::Number;
use skelpy_core::value::{Value, unbase64};
use std::sync::Arc;

fn text_of<'v>(value: Option<&'v Value>, name: &str) -> &'v str {
    match value.and_then(|value| value.field(name)) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

fn list_of(value: Option<&Value>, name: &str) -> Vec<Value> {
    value.and_then(|value| value.field(name)).map(|list| list.items().iter().cloned().collect()).unwrap_or_default()
}

// A value a widget gave for a parameter of a kind: a number, by its digits where a double does not hold it, a text of at
// most 4096 characters, a `Bool`, an `Id` as its 32 hex digits, a time and a length of time in milliseconds, a day as
// its text, and bytes in base64, each as a widget is given one; anything else is not one.
fn widget_value(kind: &str, raw: &Json) -> Option<Value> {
    if let Some(kind) = Number::of(kind) {
        return match raw {
            Json::Int(n) => kind.convert(&Value::Int(*n)),
            Json::Number(_) | Json::Digits(_) => kind.read(&raw.line()),
            Json::Text(digits) => kind.parse(digits),
            _ => None,
        };
    }
    match (kind, raw) {
        ("Text", Json::Text(text)) if text.encode_utf16().count() <= 4096 => Some(Value::text(text.as_str())),
        ("Bool", Json::Bool(b)) => Some(Value::Bool(*b)),
        ("Id", Json::Text(text)) if text.len() == 32 => Value::id_of_hex(text),
        ("Time", Json::Int(at)) => Some(Value::Time(*at)),
        ("Duration", Json::Int(ms)) => Some(Value::Duration(*ms)),
        ("Date", Json::Text(day)) => Value::typed(kind, day),
        ("Bytes", Json::Text(text)) => unbase64(text).map(|bytes| Value::Bytes(bytes.into())),
        _ => None,
    }
}

impl Window {
    /// What an input bound by `s-model` holds, kept as its local or own value: false when it is not a value of its
    /// kind, which the input says, and nothing is kept.
    pub fn model(&mut self, id: u32, typed: &str) -> bool {
        let Some(node) = self.page.nodes.get(&id) else { return true };
        let Some(model @ Value::Rec(_)) = node.spec.field("model") else { return true };
        let name = text_of(Some(model), "name").to_string();
        let kind = text_of(Some(model), "kind");
        let value = if kind == "Text" {
            Value::text(typed)
        } else {
            let Some(value) = Value::typed(kind, typed.trim()) else {
                if let Some(node) = self.page.nodes.get_mut(&id)
                    && !node.invalid
                {
                    node.invalid = true;
                    self.ops.flag(ops::INVALID, id, true);
                }
                return false;
            };
            value
        };
        if let Some(node) = self.page.nodes.get_mut(&id)
            && node.invalid
        {
            node.invalid = false;
            self.ops.flag(ops::INVALID, id, false);
        }
        self.keep(id, &name, value);
        true
    }

    // A value set by the window: an own value stays on the device, and a local is told to the server.
    fn keep(&mut self, id: u32, name: &str, value: Value) {
        if let Some(own) = self.own_of(id, name) {
            self.owns.insert(own, value);
            self.ops.bare(ops::PAINT);
        } else {
            self.assign(name, value);
        }
    }

    fn own_of(&self, id: u32, name: &str) -> Option<Arc<str>> {
        let node = self.page.nodes.get(&id)?;
        node.captured.iter().rev().find(|binding| *binding.name == *name).and_then(|binding| binding.own.clone())
    }

    /// What an element does on an event it says, with the names it was drawn inside: whether the page is to do nothing
    /// more of its own, as a link it would follow.
    pub fn fire(&mut self, id: u32, event: &str) -> bool {
        let Some(node) = self.page.nodes.get(&id) else { return false };
        let Some(on) = list_of(Some(&node.spec), "on").into_iter().find(|item| text_of(Some(item), "event") == event)
        else {
            return false;
        };
        let handled = matches!(event, "enter" | "click");
        let captured = node.captured.clone();
        // An event with `when` does nothing while its condition does not hold.
        if let Some(when) = on.field("when")
            && !self.value_in(Some(when), &captured).is_truthy()
        {
            return handled;
        }
        let Some(action) = on.field("action").cloned() else { return handled };
        let kind = text_of(Some(&action), "k");
        if kind == "assign" {
            let name = text_of(Some(&action), "name");
            if let Some(own) = self.own_of(id, name) {
                let value = self.value_in(action.field("expr"), &captured);
                self.owns.insert(own, value);
                self.ops.bare(ops::PAINT);
                return handled;
            }
        }
        // A call made inside an element with `s-form` clears its inputs when it commits, and is made once at a time.
        if kind == "call"
            && let Some(form) = self.page.form_of(id)
        {
            if self.page.nodes.get(&form).is_some_and(|node| node.out) {
                return handled;
            }
            // An input of the form that does not hold its kind stops the call, and has the focus, so it is seen.
            if let Some(wrong) = self.page.wrong_in(form) {
                self.ops.node(ops::FOCUS, wrong, &[]);
                return handled;
            }
            self.page.form_out(form, true);
            self.call(&action, None, &captured, Some(form));
            return handled;
        }
        let live = if event == "input" { Some(self.typed_name(id)) } else { None };
        self.act(&action, &captured, live.as_deref());
        handled
    }

    // The name of an input whose calls are made as it is typed, given the first time.
    fn typed_name(&mut self, id: u32) -> String {
        if let Some(name) = self.page.nodes.get(&id).and_then(|node| node.typed.clone()) {
            return name;
        }
        self.page.inputs += 1;
        let name = format!("input-{}", self.page.inputs);
        if let Some(node) = self.page.nodes.get_mut(&id) {
            node.typed = Some(name.clone());
        }
        name
    }

    /// An action, with the names it reads.
    pub(crate) fn act(&mut self, action: &Value, captured: &[Binding], live: Option<&str>) {
        match text_of(Some(action), "k") {
            "back" => self.session.back(),
            "go" => {
                let args = self.args_in(action, captured);
                let place = action.field("in").map(|place| self.value_in(Some(place), captured));
                self.session.go(text_of(Some(action), "name"), args, place);
            }
            "call" => self.call(action, live, captured, None),
            "assign" => {
                let value = self.value_in(action.field("expr"), captured);
                self.assign(text_of(Some(action), "name"), value);
            }
            _ => {}
        }
    }

    // A call of an effect, as an action makes it, from the form it is sent from.
    fn call(&mut self, action: &Value, live: Option<&str>, captured: &[Binding], form: Option<u32>) {
        let args = self.args_in(action, captured);
        self.session.call(text_of(Some(action), "name"), args, live, form);
        self.ops.bare(ops::PAINT);
    }

    /// The inputs of a form cleared, when its call commits: each own value or local it resets, to its value again.
    pub(crate) fn reset_form(&mut self, form: u32) {
        let Some(node) = self.page.nodes.get(&form) else { return };
        let resets = list_of(Some(&node.spec), "resets");
        let inputs = self.page.inputs_of(form);
        for reset in resets {
            // An own value is the instance's of the input that binds it.
            let name = text_of(Some(&reset), "name").to_string();
            let input = inputs.iter().copied().find(|input| self.page.model_name(*input) == name).unwrap_or(form);
            let captured = self.page.captured(input);
            let init = self.value_in(reset.field("init"), &captured);
            self.keep(input, &name, init.clone());
            // The input is emptied even while it has the focus, which a paint leaves alone.
            let is_input = self.page.nodes.get(&input).is_some_and(|node| {
                matches!(node.kind, Kind::Element { .. }) && matches!(node.tag(), "input" | "textarea" | "select")
            });
            if is_input {
                self.ops.node(ops::VALUE, input, &[&shown(&init)]);
            }
        }
    }

    /// An event a widget gave: one its import declares, with a value of each kind its parameters say, as JSON, or
    /// nothing is done.
    pub fn widget_event(&mut self, id: u32, name: &str, args: &str) {
        let Some(node) = self.page.nodes.get(&id) else { return };
        let widget = text_of(Some(&node.spec), "name").to_string();
        let Some(on) = list_of(Some(&node.spec), "on").into_iter().find(|item| text_of(Some(item), "event") == name)
        else {
            self.warn(&format!("the widget {widget} gave {name}, which is not one of its events"));
            return;
        };
        let mut captured = node.captured.to_vec();
        let given = match parse_json(args) {
            Some(Json::List(given)) => given,
            _ => Vec::new(),
        };
        let params = list_of(Some(&on), "params");
        if given.len() != params.len() {
            let message =
                format!("the widget {widget} gave {name} {} values, and it takes {}", given.len(), params.len());
            self.warn(&message);
            return;
        }
        for (param, raw) in params.iter().zip(&given) {
            let kind = text_of(Some(param), "kind");
            let param_name = text_of(Some(param), "name");
            let Some(value) = widget_value(kind, raw) else {
                self.warn(&format!("the widget {widget} gave {name} a {param_name} that is not {kind}"));
                return;
            };
            captured.push(Binding { name: param_name.into(), value, own: None });
        }
        if let Some(action) = on.field("action") {
            self.act(&action.clone(), &captured, None);
        }
    }

    fn warn(&mut self, line: &str) {
        self.ops.texts(ops::LOG, &["warn", &format!("skelpy: {line}")]);
    }
}
