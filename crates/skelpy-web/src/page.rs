//! The page as the window drew it: each element and text by the number it gave it, where it stands, what it was drawn
//! from, and what the window set of it; so a paint sends the page only what differs, and an event on an element is read
//! with what the element was drawn from.

use skelpy_client::holes::Binding;
use skelpy_core::map::Map;
use skelpy_core::value::Value;
use skelpy_core::wire::model_written;
use std::rc::Rc;
use std::sync::Arc;

/// What a node of the page is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An element, with its tag, and whether it is of SVG.
    Element { tag: Arc<str>, svg: bool },
    /// A text.
    Text,
    /// The frame of a widget.
    Widget,
}

/// A node of the page.
#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    pub parent: u32,
    /// The paint that last placed it.
    pub painted: u64,
    /// What it was drawn from: the node of the screen.
    pub spec: Value,
    /// The attributes the template set, each its name and what it holds.
    pub attrs: Vec<(Arc<str>, String)>,
    /// What a text holds.
    pub data: String,
    /// The names it was drawn inside, for its actions, shared with the nodes drawn inside the same.
    pub captured: Rc<[Binding]>,
    /// Its children by their keys, and in order.
    pub held: Map<String, u32>,
    pub children: Vec<u32>,
    /// What an input bound to a value holds is not of its kind.
    pub invalid: bool,
    /// The name of an input whose calls are made as it is typed.
    pub typed: Option<String>,
    /// The value an input bound to a value was given by what the person typed in it, as a text: while the value is that
    /// one the input shows what was typed, `05` and not `5`, and once the program changes it, the value.
    pub given: Option<String>,
    /// A person changed the control since the template last said what it holds.
    pub touched: bool,
    /// The flow whose window the element is, by the name the window holds its rows by.
    pub flow: String,
    /// A form whose call is on its way.
    pub out: bool,
    /// The props a widget was last given, as JSON, and the pause of an input's calls.
    pub props: String,
    pub live: i64,
}

impl Node {
    fn new(kind: Kind, parent: u32) -> Node {
        Node {
            kind,
            parent,
            painted: 0,
            spec: Value::None,
            attrs: Vec::new(),
            data: String::new(),
            captured: Rc::from(Vec::new()),
            held: Map::default(),
            children: Vec::new(),
            invalid: false,
            typed: None,
            given: None,
            touched: false,
            flow: String::new(),
            out: false,
            props: String::new(),
            live: 0,
        }
    }

    /// The tag of an element, and nothing of another node.
    #[must_use]
    pub fn tag(&self) -> &str {
        match &self.kind {
            Kind::Element { tag, .. } => tag,
            _ => "",
        }
    }
}

/// The page.
pub struct Page {
    pub nodes: Map<u32, Node>,
    next: u32,
    /// How many paints there were: a node this one did not place is taken away.
    pub paint: u64,
    /// How many inputs were typed into, for the names of their calls.
    pub inputs: u32,
}

impl Default for Page {
    fn default() -> Page {
        let mut nodes = Map::default();
        nodes.insert(0, Node::new(Kind::Element { tag: "div".into(), svg: false }, 0));
        Page { nodes, next: 1, paint: 0, inputs: 0 }
    }
}

fn text_of<'v>(value: Option<&'v Value>, name: &str) -> &'v str {
    match value.and_then(|value| value.field(name)) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

impl Page {
    /// A node made, under a parent: its number, given to no other.
    pub fn add(&mut self, kind: Kind, parent: u32) -> u32 {
        let id = self.next;
        self.next += 1;
        self.nodes.insert(id, Node::new(kind, parent));
        id
    }

    /// The nodes of the page under one, in the order of the document.
    #[must_use]
    pub fn under(&self, root: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> =
            self.nodes.get(&root).map(|node| node.children.iter().rev().copied().collect()).unwrap_or_default();
        while let Some(id) = stack.pop() {
            out.push(id);
            if let Some(node) = self.nodes.get(&id) {
                stack.extend(node.children.iter().rev().copied());
            }
        }
        out
    }

    /// The name of the value an element is bound to, `s-model`.
    #[must_use]
    pub fn model_name(&self, id: u32) -> &str {
        self.nodes.get(&id).map_or("", |node| text_of(node.spec.field("model"), "name"))
    }

    fn is_input(&self, id: u32) -> bool {
        self.nodes.get(&id).is_some_and(|node| matches!(node.tag(), "input" | "textarea" | "select"))
    }

    /// A person changed a control: and, of a radio, the others of its name, one of which the browser unticked.
    pub fn touch(&mut self, id: u32) {
        let attr = |node: &Node, name: &str| {
            node.attrs.iter().find(|(held, _)| **held == *name).map(|(_, value)| value.clone())
        };
        let Some(node) = self.nodes.get_mut(&id) else { return };
        node.touched = true;
        if attr(node, "type").as_deref() != Some("radio") {
            return;
        }
        let name = attr(node, "name");
        for other in self.nodes.values_mut() {
            if attr(other, "type").as_deref() == Some("radio") && attr(other, "name") == name {
                other.touched = true;
            }
        }
    }

    /// The input bound to a value, as the view writes it, `draft.item`, for `tell focus`: the first of the page.
    #[must_use]
    pub fn modelled(&self, written: &str) -> Option<u32> {
        let bound = |id: u32| self.nodes.get(&id).and_then(|node| node.spec.field("model"));
        let is_it = |id: &u32| self.is_input(*id) && bound(*id).is_some_and(|model| model_written(model) == written);
        self.under(0).into_iter().find(is_it)
    }

    /// The element that is the window of a flow, for `tell scroll`.
    #[must_use]
    pub fn scrolled(&self) -> Option<u32> {
        self.under(0).into_iter().find(|id| {
            self.nodes.get(id).is_some_and(|node| {
                matches!(node.kind, Kind::Element { .. }) && !text_of(Some(&node.spec), "scroll").is_empty()
            })
        })
    }

    /// The names an element was drawn inside.
    #[must_use]
    pub fn captured(&self, id: u32) -> Rc<[Binding]> {
        self.nodes.get(&id).map_or_else(|| Rc::from(Vec::new()), |node| node.captured.clone())
    }

    /// A form whose call is on its way, or answered.
    pub fn form_out(&mut self, id: u32, out: bool) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.out = out;
        }
    }

    /// The form an element is in: the nearest element above it, or itself, made with `s-form`.
    #[must_use]
    pub fn form_of(&self, id: u32) -> Option<u32> {
        let mut at = id;
        loop {
            let node = self.nodes.get(&at)?;
            if matches!(node.spec.field("form"), Some(Value::Bool(true))) {
                return Some(at);
            }
            if at == 0 {
                return None;
            }
            at = node.parent;
        }
    }

    /// The inputs of a form, in the order of the document.
    #[must_use]
    pub fn inputs_of(&self, form: u32) -> Vec<u32> {
        self.under(form).into_iter().filter(|id| self.is_input(*id)).collect()
    }

    /// The first element of a form whose input does not hold its kind.
    #[must_use]
    pub fn wrong_in(&self, form: u32) -> Option<u32> {
        self.under(form).into_iter().find(|id| self.nodes.get(id).is_some_and(|node| node.invalid))
    }

    /// The nodes this paint did not place, taken away.
    pub fn sweep(&mut self) -> Vec<u32> {
        let paint = self.paint;
        let gone: Vec<u32> =
            self.nodes.iter().filter(|(id, node)| **id != 0 && node.painted != paint).map(|(id, _)| *id).collect();
        for id in &gone {
            self.nodes.remove(id);
        }
        gone
    }
}
