//! What a person does on the page, as the window reads it: an event an element says it acts on, what an input bound by
//! `s-model` holds, a form that sends a call, and an event a widget gives. The page tells the window which element and
//! what; the window does what the element was drawn to do, with the names it was drawn inside.

use crate::ops;
use crate::paint::{bound_in, write_controlled};
use crate::window::Window;
use skelpy_client::holes::Binding;
use skelpy_client::session::Session;
use skelpy_core::sentences::{INVALID, sentence};
use skelpy_core::value::Value;
use skelpy_core::value::json::{Extra, How, Reads};
use skelpy_core::wire::model_kind;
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

// Whether an action, as the server sends it, reads a name.
fn reads(action: &Value, name: &str) -> bool {
    action.any(&|held| text_of(Some(held), "k") == "name" && text_of(Some(held), "n") == name)
}

// A record with the field a path names changed, through the records that hold it.
fn with_field(held: &Value, path: &[Value], value: Value) -> Option<Value> {
    let Some((Value::Text(field), rest)) = path.split_first() else { return Some(value) };
    let Value::Rec(rec) = held else { return None };
    let at = rec.names().iter().position(|name| **name == **field)?;
    Some(Value::Rec(rec.with_value_at(at, with_field(&rec.values()[at], rest, value)?)))
}

impl Window {
    /// What a control a person changed holds, kept as the local or own value `s-model` binds it to. One that is not a
    /// value of its kind, or is more than a window keeps, is said by the control, and nothing is kept.
    pub fn model(&mut self, id: u32, typed: &str) {
        self.page.touch(id);
        let Some(node) = self.page.nodes.get(&id) else { return };
        let Some(model @ Value::Rec(_)) = node.spec.field("model") else {
            // What the template says the control holds is shown again, unless what the change does says otherwise.
            self.ops.bare(ops::PAINT);
            return;
        };
        let name = text_of(Some(model), "name").to_string();
        let typed = model_kind(model).read(typed);
        let own = self.own_of(id, &name);
        let kept = match &own {
            Some(own) => self.owns.get(own),
            None => self.session.env.get(&name),
        };
        // The input shows what was typed until the value it is bound to is another than this.
        let given = typed.as_ref().or(kept.and_then(|kept| bound_in(kept, model))).map(|value| {
            let mut shown = String::new();
            write_controlled(&mut shown, value);
            shown
        });
        // The window keeps the value whole, a record with its field changed.
        let value = typed.and_then(|typed| {
            let fields = list_of(Some(model), "fields");
            if fields.is_empty() { Some(typed) } else { with_field(kept?, &fields, typed) }
        });
        let value = value.filter(|value| own.is_some() || Session::keepable(value));
        let Some(node) = self.page.nodes.get_mut(&id) else { return };
        node.given = given;
        if node.invalid != value.is_none() {
            node.invalid = value.is_none();
            let said = if value.is_none() { sentence(INVALID, &self.session.language) } else { "" };
            self.ops.node(ops::INVALID, id, &[said]);
        }
        if let Some(value) = value {
            self.keep(id, &name, value);
        }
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
        // A form a person reset, which the browser put back to what the attributes of its controls say: it goes back
        // to what it starts with, as when its call commits, and each control is told what it holds.
        if event == "reset" {
            self.reset_form(id);
            return false;
        }
        let Some(node) = self.page.nodes.get(&id) else { return false };
        let Some(on) = list_of(Some(&node.spec), "on").into_iter().find(|item| text_of(Some(item), "event") == event)
        else {
            return false;
        };
        let handled = matches!(event, "enter" | "click");
        // What an input does with what it holds waits until it holds a value of its kind.
        if node.invalid && matches!(event, "enter" | "change" | "input") {
            return handled;
        }
        if event == "submit"
            && let Some(wrong) = self.page.wrong_in(id)
        {
            self.ops.node(ops::REPORT, wrong, &[]);
            return handled;
        }
        let Some(node) = self.page.nodes.get(&id) else { return handled };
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
                self.ops.node(ops::REPORT, wrong, &[]);
                return handled;
            }
            let sent = self.call(&action, None, &captured, Some(form));
            self.page.form_out(form, sent);
            return handled;
        }
        // What reads the value of an input that does not hold its kind waits for one, wherever it is: the value the window
        // keeps is the one before.
        if let Some(wrong) = self.wrong_read(id, &action) {
            self.ops.node(ops::REPORT, wrong, &[]);
            return handled;
        }
        let live = if event == "input" { Some(self.typed_name(id)) } else { None };
        self.act(&action, &captured, live.as_deref());
        handled
    }

    // An input that does not hold its kind and whose value an action of another element reads.
    fn wrong_read(&self, id: u32, action: &Value) -> Option<u32> {
        let wrong = self.page.nodes.iter().filter(|(at, node)| **at != id && node.invalid).map(|(at, _)| *at);
        // One that sets the value itself, as a button that clears the input does, mends it.
        let sets = if text_of(Some(action), "k") == "assign" { text_of(Some(action), "name") } else { "" };
        wrong
            .filter(|at| {
                let name = self.page.model_name(*at);
                name != sets && reads(action, name) && self.own_of(*at, name) == self.own_of(id, name)
            })
            .min()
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
            "call" => {
                self.call(action, live, captured, None);
            }
            "assign" => {
                let value = self.value_in(action.field("expr"), captured);
                self.assign(text_of(Some(action), "name"), value);
            }
            _ => {}
        }
    }

    // A call of an effect, as an action makes it, from the form it is sent from: whether it is sent.
    fn call(&mut self, action: &Value, live: Option<&str>, captured: &[Binding], form: Option<u32>) -> bool {
        let args = self.args_in(action, captured);
        let sent = self.session.call(text_of(Some(action), "name"), args, live, form);
        self.ops.bare(ops::PAINT);
        sent
    }

    /// The inputs of a form cleared, when its call commits or a person resets it: each own value or local it resets, to
    /// its value again, and one paint shows them all.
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
            match self.own_of(input, &name) {
                Some(own) => drop(self.owns.insert(own, init)),
                None => drop(self.set(&name, init)),
            }
        }
        // Every input of the form shows its value again, also one that held what is not of its kind, or the value it
        // has, written another way: each is told at the next paint what it holds, as one a person changed is.
        for input in inputs {
            let Some(node) = self.page.nodes.get_mut(&input) else { continue };
            node.given = None;
            if std::mem::take(&mut node.invalid) {
                self.ops.node(ops::INVALID, input, &[""]);
            }
            self.page.touched.insert(input);
        }
        self.ops.bare(ops::PAINT);
    }

    /// An event a widget gave: one its import declares, with the JSON list of a value of each kind its parameters say, or
    /// nothing is done, and the console says why.
    pub fn widget_event(&mut self, id: u32, name: &str, args: &str) {
        let Some(node) = self.page.nodes.get(&id) else { return };
        let widget = text_of(Some(&node.spec), "name").to_string();
        let Some(on) = list_of(Some(&node.spec), "on").into_iter().find(|item| text_of(Some(item), "event") == name)
        else {
            self.warn(&format!("the widget {widget} gave {name}, which is not one of its events"));
            return;
        };
        let mut captured = node.captured.to_vec();
        let Some(reads) = on.field("reads").and_then(Reads::of_value) else { return };
        let at = format!("what the widget {widget} gave {name}");
        let version = |record: &str| self.session.versions.get(record).copied().unwrap_or(1);
        let given = match reads.read(args, How { at: &at, extra: Extra::Refused, shows: true, version: &version }) {
            Ok(Value::Tuple(given)) => given,
            Ok(_) => return,
            Err(why) => return self.warn(&why),
        };
        for (param, value) in list_of(Some(&on), "params").iter().zip(given.iter()) {
            let Value::Text(param) = param else { continue };
            captured.push(Binding { name: (&**param).into(), value: value.clone(), own: None });
        }
        if let Some(action) = on.field("action") {
            self.act(&action.clone(), &captured, None);
        }
    }

    pub(crate) fn warn(&mut self, line: &str) {
        self.ops.texts(ops::LOG, &["warn", &format!("skelpy: {line}")]);
    }
}
