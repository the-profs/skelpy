//! The page as the window drew it: each element and text by the number it gave it, where it stands, what it was drawn
//! from, and what the window set of it; so a paint sends the page only what differs, and an event on an element is read
//! with what the element was drawn from.

use skelpy_client::holes::{Binding, Read};
use skelpy_core::map::{Map, Set};
use skelpy_core::value::Value;
use skelpy_core::wire::model_written;
use std::fmt::Write as _;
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

/// What is drawn in one place, the children of an element or one row of a `for`: its nodes with their keys, in the
/// order they were drawn, the rows of each `for` written there, and the places of the instances that keep own values
/// there. A paint finds in it what stands, and lets go of the rest: a node it found is taken with its key, so the nodes
/// that still have one are those it did not find.
#[derive(Debug, Default)]
pub struct Held {
    pub nodes: Vec<(String, u32)>,
    pub fors: Vec<Rows>,
    pub places: Vec<Arc<str>>,
}

impl Held {
    /// The node of a key, taken with its key. A paint draws the nodes of a place in the order the paint before did,
    /// but for what an `if` shows no more or shows anew, so the node is looked for at `next`, the place after the last
    /// one found, and only then among them all.
    pub fn node_at(&mut self, key: &str, next: &mut usize) -> Option<(String, u32)> {
        let at = match self.nodes.get(*next) {
            Some((held, _)) if held == key => *next,
            _ => self.nodes.iter().position(|(held, _)| held == key)?,
        };
        *next = at + 1;
        let (held, id) = &mut self.nodes[at];
        Some((std::mem::take(held), *id))
    }

    /// The rows of the `for` written at a key, taken.
    pub fn rows_at(&mut self, key: &str) -> Option<Rows> {
        let at = self.fors.iter().position(|rows| rows.at == key)?;
        Some(self.fors.swap_remove(at))
    }

    /// What it remembers, written in one order whatever order it was drawn in (`Window::remembered`).
    pub fn write(&self, out: &mut String) {
        let mut nodes: Vec<&(String, u32)> = self.nodes.iter().collect();
        nodes.sort_unstable();
        let mut fors: Vec<&Rows> = self.fors.iter().collect();
        fors.sort_unstable_by(|one, other| one.at.cmp(&other.at));
        let _ = write!(out, "{{nodes {nodes:?} places {:?}", self.places);
        for rows in fors {
            let _ = write!(out, " for {:?} [", rows.at);
            for drawn in rows.drawn.iter().flatten() {
                let _ = write!(out, "({:?} {} {:?} {:?} ", drawn.key, drawn.said, drawn.ids, drawn.read);
                drawn.held.write(out);
                out.push(')');
            }
            out.push(']');
        }
        out.push('}');
    }
}

/// The rows of a `for` as they were last drawn.
#[derive(Debug, Default)]
pub struct Rows {
    /// Where the `for` is written among what is drawn in its place: its key there.
    pub at: String,
    /// What it was drawn from, the node of the screen, and the names it was drawn inside.
    pub spec: Value,
    pub inside: Vec<Binding>,
    /// Its rows, in order: each is there between two paints, and taken while one draws.
    pub drawn: Vec<Option<Box<Drawn>>>,
}

/// A row of a `for` as it was last drawn.
#[derive(Debug, Default)]
pub struct Drawn {
    /// The row it was drawn from.
    pub row: Value,
    /// The key it was drawn by, of a `for` whose rows have one, and how much of it the key of the `for` said of the
    /// row: what comes after tells it from the rows before it that said the same.
    pub key: Rc<str>,
    pub said: usize,
    /// What drawing it read beside its row and the names around its `for`; nothing of a row that is drawn at every
    /// paint, since it holds a control bound to a value, or said a mistake.
    pub read: Option<Vec<Read>>,
    /// What is drawn in it.
    pub held: Held,
    /// Its nodes among the children of the element its `for` is in, in order.
    pub ids: Vec<u32>,
}

/// A node of the page.
#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    pub parent: u32,
    /// What it was drawn from: the node of the screen.
    pub spec: Value,
    /// The attributes the template set, each its name and what it holds.
    pub attrs: Vec<(Arc<str>, String)>,
    /// What a text holds.
    pub data: String,
    /// The names it was drawn inside, for its actions, shared with the nodes drawn inside the same.
    pub captured: Rc<[Binding]>,
    /// What is drawn in it, and its children in order.
    pub held: Held,
    pub children: Vec<u32>,
    /// What an input bound to a value holds is not of its kind.
    pub invalid: bool,
    /// The name of an input whose calls are made as it is typed.
    pub typed: Option<String>,
    /// The value an input bound to a value was given by what the person typed in it, as a text: while the value is that
    /// one the input shows what was typed, `05` and not `5`, and once the program changes it, the value.
    pub given: Option<String>,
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
            spec: Value::None,
            attrs: Vec::new(),
            data: String::new(),
            captured: Rc::from(Vec::new()),
            held: Held::default(),
            children: Vec::new(),
            invalid: false,
            typed: None,
            given: None,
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
    /// The controls a person changed since the template last said what they hold.
    pub touched: Set<u32>,
    /// How many inputs were typed into, for the names of their calls.
    pub inputs: u32,
}

impl Default for Page {
    fn default() -> Page {
        let mut nodes = Map::default();
        nodes.insert(0, Node::new(Kind::Element { tag: "div".into(), svg: false }, 0));
        Page { nodes, next: 1, touched: Set::default(), inputs: 0 }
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
        let Some(node) = self.nodes.get(&id) else { return };
        self.touched.insert(id);
        if attr(node, "type").as_deref() != Some("radio") {
            return;
        }
        let name = attr(node, "name");
        for (at, other) in &self.nodes {
            if attr(other, "type").as_deref() == Some("radio") && attr(other, "name") == name {
                self.touched.insert(*at);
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
}
