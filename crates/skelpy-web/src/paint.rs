//! How a window draws a view (docs/design/views.md): the elements of its template, as they are written, with no element
//! of Skelpy's own around them, so a stylesheet styles what the author wrote. Each paint walks the screen and sends the
//! page only what differs: an attribute, a text, an element that came or went. An element is the same element from one
//! paint to the next when it stands at the same place of the tree, in the same row of a `for` by the row's key, so what
//! a person is typing in it and the focus stay. A hole is put in as text, never as markup.
//!
//! A paint that changes nothing makes nothing: the key of each node is written in one buffer and its node found by it,
//! the attributes and texts are written in another and compared with what the page holds, and the names a node was
//! drawn inside are shared by every node drawn inside them.
//!
//! A paint costs what changed, and not what the screen holds. An element and a row of a `for` are each a part: one is
//! not drawn again while it is drawn from what it was drawn from, inside the same names, and nothing it read of the
//! window changed. The window keeps who read what (`Watch`), looks at each thing read once as a paint begins, and
//! draws again the elements that read one that changed, each where it stands: it does not walk the screen to reach
//! them, nor draw what they are in. What goes is what a place held that the paint did not find there, so no paint
//! looks at every node to tell.

use crate::ops;
use crate::page::{Drawn, Held, Kind, Rows};
use crate::window::Window;
use skelpy_client::holes::{Binding, Read, Scope};
use skelpy_core::bounds::READ_STEPS;
use skelpy_core::map::{Map, Set};
use skelpy_core::value::Value;
use skelpy_core::value::json::{Private, write_json};
use skelpy_core::value::list::List;
use skelpy_core::value::rec::Rec;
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

// Whether an attribute says which option a <select> holds, which is set once its options are there.
fn is_choice(node: &Value, name: &str) -> bool {
    name == "value" && text_of(node, "tag") == "select"
}

// An attribute the template writes, by its name.
fn written<'v>(node: &'v Value, name: &str) -> Option<&'v Value> {
    list_of(node, "attrs").into_iter().flat_map(List::iter).find(|attr| text_of(attr, "name") == name)
}

/// What paints let go of, for the next to take.
#[derive(Default)]
pub struct Spare {
    helds: Vec<Held>,
    orders: Vec<Vec<u32>>,
    keys: Vec<String>,
    rows: Vec<Vec<Option<Box<Drawn>>>>,
}

// Where a paint is within what is drawn in one place, the children of an element or a row of a `for`: what the place
// held, what it holds now, the children of the element in order, and the key of the node the paint is at, written as
// the walk goes down and taken back as it comes up. The key is the node's among the children of the element; what a
// row holds is found by what comes after the key of the row, from `base`. `next` is where the next node is looked for
// among those the place held (`Held::node_at`).
struct Placing {
    before: Held,
    now: Held,
    order: Vec<u32>,
    svg: bool,
    parent: u32,
    key: String,
    base: usize,
    next: usize,
}

impl Placing {
    // The key of the node the paint is at, in the place it is drawn in.
    fn at(&self) -> &str {
        &self.key[self.base..]
    }

    // A node placed by this paint, at its key.
    fn placed(&mut self, key: String, id: u32) {
        self.now.nodes.push((key, id));
        self.order.push(id);
    }
}

// How many rows after the one a row would be a `for` with keys looks at for it, so a few rows that went cost nothing.
const AHEAD: usize = 4;

// The rows of a `for` as a paint goes through them: those drawn before, each taken when a row of this paint is found to
// be it, and those of this paint.
struct Each<'n> {
    item: Arc<str>,
    key: Option<&'n Value>,
    children: &'n List,
    // Whether what was drawn stands: it was drawn from the same `for`, inside the same names.
    stands: bool,
    was: Vec<Option<Box<Drawn>>>,
    now: Vec<Option<Box<Drawn>>>,
    // Where the row drawn before is that the next row is, when no row came or went.
    next: usize,
    // From the first row whose key no row at its place had, one that came or moved. Until then each row keeps the key
    // of the row it takes the place of, which no other has, and no key is looked for.
    keys: Option<Keys>,
    // How long the key of the `for` is, after which each row writes its own.
    mark: usize,
}

// The keys of a `for` as a paint looks for them: those the rows of this paint took, and where the row drawn before by
// each key is.
struct Keys {
    used: Set<Rc<str>>,
    places: Map<Rc<str>, usize>,
}

impl Each<'_> {
    // Where the row drawn from this very row is. A row of a `for` without keys is its place in the list. One of a
    // `for` with keys is looked for where the next row is when none came or went, and a few after, when some went.
    fn same(&mut self, index: usize, row: &Value) -> Option<usize> {
        let is = |drawn: &Option<Box<Drawn>>| drawn.as_ref().is_some_and(|drawn| drawn.row.same(row));
        if self.key.is_none() {
            return self.was.get(index).is_some_and(is).then_some(index);
        }
        while self.was.get(self.next).is_some_and(Option::is_none) {
            self.next += 1;
        }
        (self.next..self.was.len()).take(AHEAD).find(|at| is(&self.was[*at]))
    }

    // The row drawn before at a place, taken to be a row of this paint by the key it had. No row of this paint took
    // that key before it: one that is given a key takes with it the row that had it.
    fn take(&mut self, at: usize) -> Option<Box<Drawn>> {
        let drawn = self.was[at].take()?;
        if let Some(keys) = &mut self.keys {
            keys.used.insert(drawn.key.clone());
        }
        if self.key.is_some() {
            self.next = at + 1;
        }
        Some(drawn)
    }

    // The key of a row whose key expression said `key`, how much of it that is, and the row drawn before by it, taken.
    // The row at `hint` is it when its expression said that key: a row that changed where it stands keeps its key, also
    // one that tells it from a row that said the same, and no key is looked for.
    fn by_key(&mut self, mut key: String, hint: usize) -> (Rc<str>, usize, Option<Box<Drawn>>) {
        if let Some(Some(drawn)) = self.was.get(hint)
            && drawn.key[..drawn.said] == *key
        {
            return (drawn.key.clone(), drawn.said, self.take(hint));
        }
        let keys = self.keys.get_or_insert_with(|| {
            let places = self.was.iter().enumerate().filter_map(|(at, drawn)| Some((drawn.as_ref()?.key.clone(), at)));
            Keys { used: self.now.iter().flatten().map(|drawn| drawn.key.clone()).collect(), places: places.collect() }
        });
        let said = key.len();
        // Two rows of one key are two rows.
        while keys.used.contains(key.as_str()) {
            key.push('\'');
        }
        let key: Rc<str> = key.into();
        keys.used.insert(key.clone());
        let drawn = keys.places.remove(&key).and_then(|at| self.was[at].take().inspect(|_| self.next = at + 1));
        (key, said, drawn)
    }
}

// Whether the names a part is drawn inside are those it was drawn inside before: each the same value, or the own value
// of the same instance, which is read where the instance keeps it. Its nodes hold these names for what their events
// do, so a part stands only inside the same.
fn inside(was: &[Binding], is: &[Binding]) -> bool {
    was.len() == is.len()
        && was.iter().zip(is).all(|(was, is)| {
            was.name == is.name && was.own == is.own && (is.own.is_some() || was.value.same(&is.value))
        })
}

// Where a part began to be drawn: where what it reads begins, the part it is drawn in, how many mistakes were said by
// then, and how many of those of the part it is drawn in were said by the parts in that one.
struct Began {
    reads: Option<usize>,
    around: u32,
    said: usize,
    inner: usize,
}

impl Window {
    /// The screen drawn now: the parts that are to be drawn again, sending the page only what differs.
    pub fn paint(&mut self) {
        self.left = READ_STEPS;
        // The parts to draw again: a control a person changed since the template last said what it holds, so the
        // template says it; a part that said a mistake, which is said at every paint; and those that read what is no
        // more what it was. A row is drawn by the part its `for` is drawn in, which finds it by its key among the
        // others, so that part is drawn again.
        let mut turned = std::mem::take(&mut self.turned);
        turned.extend(&self.page.touched);
        turned.extend(&self.mistaken);
        self.watch.changed(&self.session, &self.owns, &mut turned);
        self.stirred.clear();
        self.rowed.clear();
        let mut again = std::mem::take(&mut self.again);
        // Another screen, or none drawn yet, is drawn whole.
        if self.whole || !self.session.ui.same(&self.screen) {
            self.screen = self.session.ui.clone();
            self.stirred.insert(0);
        }
        for part in turned.drain(..) {
            let mut at = part;
            while self.stirred.insert(at) {
                if let Some(around) = self.page.rows.get(&at) {
                    self.rowed.insert(*around);
                    at = *around;
                } else {
                    if at != 0 {
                        again.push((self.depth(at), at));
                    }
                    break;
                }
            }
        }
        self.turned = turned;
        // What is outside every element is the screen's own part, drawn before the elements in it.
        if self.stirred.contains(&0) {
            let nodes = match &self.session.ui {
                Value::List(nodes) => nodes.clone(),
                _ => List::default(),
            };
            self.draw(0, |window| window.place(0, &nodes));
        }
        // Each element is drawn where it stands, one that others are in before them: drawing it may let go of them,
        // or give them other names to be drawn inside, and it then drew those just under it that were to be drawn.
        if again.len() > 1 {
            again.sort_unstable();
        }
        for (_, id) in again.drain(..) {
            self.again(id);
        }
        self.again = again;
        // A `<select>` whose options were drawn after it was told what it holds is told again, now that they are there.
        while let Some(select) = self.choices.last().copied() {
            self.again(select);
            self.choices.retain(|held| *held != select);
        }
        // The page lets go of what went once every element holds the children it has now.
        let mut gone = std::mem::take(&mut self.gone);
        for id in gone.drain(..) {
            self.ops.node(ops::RELEASE, id, &[]);
        }
        self.gone = gone;
        // The page is told what it shows of the window beside what is drawn when that is no more what it was told, or
        // when the window came to another place. The note is of a link that is slow, the one page that shows it, and
        // says so: a link that is slow no more has another note.
        let (slow, audits) = (self.session.told.slow, self.session.told.audits);
        let note = if slow { self.note() } else { String::new() };
        let arrived = std::mem::take(&mut self.session.arrived);
        if arrived || audits != self.beside.0 || note != self.beside.1 {
            self.ops.painted(slow, arrived, audits, &note);
            self.beside = (audits, note);
        }
    }

    /// The screen drawn with every part drawn again, as if none had been drawn before. A paint that takes a part as it
    /// stood leaves the page as this one would, which is how the tests tell that it does.
    pub fn paint_whole(&mut self) {
        self.whole = true;
        self.paint();
        self.whole = false;
    }

    /// What the window remembers of what it drew, which the paint after goes by: the nodes of each place, each row
    /// with its key and its nodes, what each part read and the part it is drawn in, what each control was last told,
    /// and the parts that said a mistake. A paint that takes a part as it stood leaves this, too, as the paint that
    /// draws every part leaves it, so the paints after one are right when one is; the tests compare the two.
    #[must_use]
    pub fn remembered(&self) -> String {
        let mut ids: Vec<&u32> = self.page.nodes.keys().collect();
        ids.sort_unstable();
        let mut out = String::new();
        for id in ids {
            let node = &self.page.nodes[id];
            let read: Vec<&Read> = self.watch.of(&node.reads).collect();
            let _ = write!(out, "{id} in {} {read:?} {:?} ", node.within, node.given);
            node.held.write(&self.watch, &mut out);
            out.push('\n');
        }
        let mut rows: Vec<(&u32, &u32)> = self.page.rows.iter().collect();
        rows.sort_unstable();
        let mut mistaken: Vec<&u32> = self.mistaken.iter().collect();
        mistaken.sort_unstable();
        let _ = write!(out, "rows {rows:?} mistaken {mistaken:?} read {}", self.watch.len());
        out
    }

    /// How many rows the paints went through, all told, to find those to draw: each row of a `for` gone through,
    /// and of one whose list was the one before but for rows written again, those rows.
    #[must_use]
    pub fn walked(&self) -> u64 {
        self.walked
    }

    /// How many parts the paints drew, all told, elements and rows: what they cost, which the tests go by.
    #[must_use]
    pub fn drew(&self) -> u64 {
        self.drew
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
        Scope { env: &self.session.env, bound: &self.bound, owns: &self.owns, reads: &self.reads }.find(name)
    }

    // Runs `paint` with names bound, as the children of a `for` row or of an `if` that found a row see them.
    fn within<T>(&mut self, bindings: impl IntoIterator<Item = Binding>, paint: impl FnOnce(&mut Window) -> T) -> T {
        let depth = self.bound.len();
        let outer = self.shared.take();
        self.bound.extend(bindings);
        let painted = paint(self);
        self.bound.truncate(depth);
        self.shared = outer;
        painted
    }

    // The names nodes are drawn inside now, shared by all of them.
    fn captured_now(&mut self) -> Rc<[Binding]> {
        self.shared.get_or_insert_with(|| Rc::from(self.bound.as_slice())).clone()
    }

    // The children of `parent`, made to be the nodes of `nodes`, in order.
    fn place(&mut self, parent: u32, nodes: &List) {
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
            now: self.spare.helds.pop().unwrap_or_default(),
            order: self.spare.orders.pop().unwrap_or_default(),
            svg,
            parent,
            key: self.spare.keys.pop().unwrap_or_default(),
            base: 0,
            next: 0,
        };
        self.gather(nodes, &mut placing);
        let Placing { before, now, order, mut key, .. } = placing;
        self.settle(before, &now);
        key.clear();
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

    // What a place held and holds no more goes: the nodes no one took, the rows of each `for` that was not walked, and
    // what the instances that were not drawn kept, so one that appears again starts again.
    fn settle(&mut self, mut before: Held, now: &Held) {
        if before.places == now.places {
            before.places.clear();
        } else {
            before.places.retain(|at| !now.places.contains(at));
        }
        self.let_go(&mut before);
        self.spare.helds.push(before);
    }

    // All that is drawn in a place goes: of its nodes, those a paint did not take, which have their keys.
    fn let_go(&mut self, held: &mut Held) {
        for at in held.places.drain(..) {
            self.owns.remove(&at);
        }
        for (key, id) in held.nodes.drain(..) {
            if !key.is_empty() {
                self.release(id);
            }
        }
        for rows in held.fors.drain(..) {
            for mut drawn in rows.drawn.into_iter().flatten() {
                self.row_gone(&mut drawn);
            }
        }
    }

    // A node goes, with all that is drawn in it, and reads nothing from now on.
    fn release(&mut self, id: u32) {
        let Some(mut node) = self.page.nodes.remove(&id) else { return };
        self.gone.push(id);
        self.page.touched.remove(&id);
        self.watch.gone(id, &mut node.reads);
        self.mistaken.remove(&id);
        self.let_go(&mut node.held);
    }

    // A row of a `for` goes, with all that is drawn in it, and reads nothing from now on.
    fn row_gone(&mut self, drawn: &mut Drawn) {
        self.watch.gone(drawn.part, &mut drawn.reads);
        self.page.rows.remove(&drawn.part);
        self.mistaken.remove(&drawn.part);
        self.let_go(&mut drawn.held);
    }

    // What follows is drawn as a part: what it reads and the mistakes it says are its own, and not of the part it is
    // drawn in. What to end it with.
    fn begin(&mut self, part: u32) -> Began {
        Began {
            reads: self.reads.begin(),
            around: std::mem::replace(&mut self.part, part),
            said: self.said.len(),
            inner: std::mem::take(&mut self.inner),
        }
    }

    // The part is drawn, and what it read kept as what it is drawn again for: a part that said a mistake is drawn at
    // every paint, so the mistake is said at every paint.
    fn end(&mut self, began: &Began) {
        let part = self.part;
        self.drew += 1;
        if self.said.len() - began.said > self.inner {
            self.mistaken.insert(part);
        } else if !self.mistaken.is_empty() {
            self.mistaken.remove(&part);
        }
        self.leave(began);
    }

    // The part around is the one drawn again, and all that was said since is of the parts in it.
    fn leave(&mut self, began: &Began) {
        self.part = began.around;
        self.inner = began.inner + (self.said.len() - began.said);
    }

    // Whether an element drawn before stands where the part around it is drawn: it is drawn from the node it was drawn
    // from, inside the same names. One that read what changed is drawn after, where it stands.
    fn stands(&self, id: u32, node: &Value) -> bool {
        !self.whole
            && self.page.nodes.get(&id).is_some_and(|held| held.spec.same(node) && inside(&held.captured, &self.bound))
    }

    // How many parts a part is drawn in.
    fn depth(&self, mut part: u32) -> u32 {
        let mut depth = 0;
        while part != 0 {
            part = self.page.around(part);
            depth += 1;
        }
        depth
    }

    // A part that is a node, an element or the screen, drawn: what drawing it read is kept for it, and this paint is
    // to draw it no more.
    fn draw(&mut self, id: u32, draw: impl FnOnce(&mut Window)) {
        let around = self.begin(id);
        draw(self);
        self.reads.end(around.reads, &mut self.read);
        match self.page.nodes.get_mut(&id) {
            Some(held) => self.watch.read(id, &mut self.read, &mut held.reads),
            None => self.read.clear(),
        }
        self.end(&around);
        if !self.stirred.is_empty() {
            self.stirred.remove(&id);
        }
    }

    // An element that is still to be drawn again, drawn where it stands, from the node it was drawn from, inside the
    // names it was drawn inside. They are the names it is inside now: the parts it is in are drawn before it, and one
    // that gives it other names draws it then.
    fn again(&mut self, id: u32) {
        if !self.stirred.contains(&id) && !self.choices.contains(&id) {
            return;
        }
        let Some(held) = self.page.nodes.get(&id) else { return };
        let (node, captured) = (held.spec.clone(), held.captured.clone());
        self.bound.extend(captured.iter().cloned());
        self.shared = Some(captured);
        self.draw(id, |window| window.fill(id, &node));
        self.bound.clear();
        self.shared = None;
    }

    // The node of the key `placing` is at, when it held one of `kind` the paint before: its key is taken with it.
    fn claim(&mut self, placing: &mut Placing, kind: impl Fn(&Kind) -> bool) -> Option<(String, u32)> {
        let (key, id) = placing.before.node_at(&placing.key[placing.base..], &mut placing.next)?;
        if self.page.nodes.get(&id).is_some_and(|node| kind(&node.kind)) {
            return Some((key, id));
        }
        // What stood there is of another kind, and goes.
        self.release(id);
        None
    }

    // The nodes `nodes` draw under one parent: an `if`, a `for`, and an instance draw their nodes in its place.
    fn gather(&mut self, nodes: &List, placing: &mut Placing) {
        for (index, node) in nodes.iter().enumerate() {
            let mark = placing.key.len();
            let _ = write!(placing.key, "/{index}");
            match text_of(node, "k") {
                "el" => {
                    placing.key.push('<');
                    placing.key.push_str(text_of(node, "tag"));
                    let (key, id) = match self.claim(placing, |kind| matches!(kind, Kind::Element { .. })) {
                        Some(held) => held,
                        None => (placing.at().to_string(), self.make(node, placing.svg, placing.parent)),
                    };
                    placing.placed(key, id);
                    // An element that stands is not drawn again, nor is anything in it looked at.
                    if !self.stands(id, node) {
                        self.draw(id, |window| window.fill(id, node));
                    }
                }
                "text" => {
                    placing.key.push('#');
                    let (key, id) = if let Some(held) = self.claim(placing, |kind| *kind == Kind::Text) {
                        held
                    } else {
                        let id = self.page.add(Kind::Text, placing.parent, self.part);
                        self.ops.node(ops::TEXT, id, &[]);
                        (placing.at().to_string(), id)
                    };
                    placing.placed(key, id);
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
                        self.within(bindings, |window| window.gather(nodes, placing));
                    }
                }
                "for" => self.rows(node, placing),
                "given" => {
                    if let Some(owns) = list_of(node, "owns") {
                        let owns: Vec<&Value> = owns.iter().collect();
                        self.instance(node, &owns, placing);
                    }
                }
                "widget" => self.widget(node, placing),
                _ => {}
            }
            placing.key.truncate(mark);
        }
    }

    // A widget runs in a frame of its own, found again by its place, with the props this paint gives it.
    fn widget(&mut self, node: &Value, placing: &mut Placing) {
        placing.key.push_str("<widget");
        let (key, id) = if let Some(held) = self.claim(placing, |kind| *kind == Kind::Widget) {
            held
        } else {
            let id = self.page.add(Kind::Widget, placing.parent, self.part);
            self.ops.node(ops::WIDGET, id, &[text_of(node, "name"), text_of(node, "address")]);
            (placing.at().to_string(), id)
        };
        placing.placed(key, id);
        self.fill(id, node);
        let mut props = Vec::new();
        for prop in list_of(node, "props").into_iter().flatten() {
            let value = prop.field("expr").map_or(Value::None, |expr| self.value(expr));
            props.push((arc_of(prop, "name"), value));
        }
        // A person's own value is as it is, and another's, which the window holds sealed, null.
        let props = Value::Rec(Rec::new(props, None));
        let props = write_json(&props, usize::MAX, &mut |_| Private::Open).unwrap_or_default();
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
            let forgotten = self.session.told.forgotten;
            self.reads.add(|| Read::Forgotten(forgotten));
            (forgotten, Vec::new())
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

    // One copy of the children for each row, found again by its key. A row is not drawn again while it is the row it
    // was drawn from, inside the same names, and neither it nor a part in it read what changed: its nodes stand as
    // they stood.
    fn rows(&mut self, node: &Value, placing: &mut Placing) {
        let list = match node.field("source") {
            Some(source) if !matches!(source, Value::None) => Some(self.value(source)),
            _ => {
                let name = self.rows_of(text_of(node, "flow"), node, "by");
                self.lookup(&name).cloned()
            }
        };
        let Some(Value::List(rows)) = list else { return };
        let Some(children) = list_of(node, "children") else { return };
        let mut held = placing.before.rows_at(&placing.key[placing.base..]).unwrap_or_default();
        // What was drawn stands for the same `for` inside the same names. Of another, each row is drawn again, in the
        // nodes the row of its key had.
        let stands = !self.whole && held.spec.same(node) && inside(&held.inside, &self.bound);
        if !stands {
            held.at.clear();
            held.at.push_str(placing.at());
            held.spec = node.clone();
            held.inside.clone_from(&self.bound);
        }
        let item = arc_of(node, "item");
        let key = node.field("key").filter(|expr| !matches!(expr, Value::None));
        let first = placing.order.len();
        // No row is looked for among the others when none came, went, or took another key, and none is to be drawn
        // again for what it read.
        let few =
            stands && !self.rowed.contains(&self.part) && self.few(&mut held, &rows, &item, key, children, placing);
        if !few {
            let mut each = Each {
                item,
                key,
                children,
                stands,
                was: std::mem::take(&mut held.drawn),
                now: self.spare.rows.pop().unwrap_or_default(),
                next: 0,
                keys: None,
                mark: placing.key.len(),
            };
            self.walked += rows.len() as u64;
            for (index, row) in rows.iter().enumerate() {
                self.row(&mut each, index, row, placing);
            }
            // The rows that are no more go, with their nodes and what their instances kept.
            for mut gone in each.was.drain(..).flatten() {
                self.row_gone(&mut gone);
            }
            self.spare.rows.push(each.was);
            held.drawn = each.now;
            held.ids.clear();
            held.ids.extend_from_slice(&placing.order[first..]);
        }
        held.from = Some(rows);
        placing.now.fors.push(held);
    }

    // The rows of a `for` that stands, when its list is the one its rows were drawn from but for rows written again
    // where they were: those are found through what the two lists do not share, and each is drawn again in its place,
    // so the `for` costs the rows that changed and not the rows there are. Whether that was so. A list a row came to
    // or went from says so before a row is read; one whose row has another key than the row drawn at its place, as
    // a short list a row moved in, which is made again whole, is left at that row to the walk of every row, which
    // takes the rows drawn here as they stand.
    fn few(
        &mut self,
        held: &mut Rows,
        rows: &List,
        item: &Arc<str>,
        key: Option<&Value>,
        children: &List,
        placing: &mut Placing,
    ) -> bool {
        let Some(written) = held.from.as_ref().and_then(|earlier| rows.rewritten_from(earlier)) else { return false };
        let mark = placing.key.len();
        let first = placing.order.len();
        let mut kept = true;
        for (slot, row) in written {
            let at = rows.place(slot);
            self.walked += 1;
            let Some(mut drawn) = held.drawn.get_mut(at).and_then(Option::take) else { return false };
            let binding = Binding { name: item.clone(), value: row.clone(), own: None };
            let done = self.within([binding], |window| {
                let around = window.begin(0);
                if let Some(expr) = key {
                    if drawn.key[..drawn.said] != *window.value(expr).show() {
                        window.reads.end(around.reads, &mut Vec::new());
                        window.leave(&around);
                        return false;
                    }
                    placing.key.push('@');
                    placing.key.push_str(&drawn.key);
                } else {
                    let _ = write!(placing.key, "@{at}");
                }
                kept &= window.row_drawn(&mut drawn, &around, row, children, mark, placing);
                placing.order.truncate(first);
                true
            });
            held.drawn[at] = Some(drawn);
            if !done {
                return false;
            }
        }
        if !kept {
            held.ids.clear();
            for drawn in held.drawn.iter().flatten() {
                held.ids.extend_from_slice(&drawn.ids);
            }
        }
        placing.order.extend_from_slice(&held.ids);
        true
    }

    // A row of a `for`: as it was drawn, when that stands, or drawn now.
    fn row(&mut self, each: &mut Each, index: usize, row: &Value, placing: &mut Placing) {
        let found = each.same(index, row);
        if let Some(at) = found
            && each.was[at].as_deref().is_some_and(|drawn| self.row_stands(each, drawn))
            && let Some(drawn) = each.take(at)
        {
            return Window::stood(each, drawn, placing);
        }
        let hint = found.unwrap_or(each.next);
        let binding = Binding { name: each.item.clone(), value: row.clone(), own: None };
        self.within([binding], |window| {
            // What the key of the row reads is the row's, which is known only by its key.
            let around = window.begin(0);
            let mut drawn = if let Some(expr) = each.key {
                let (key, of, drawn) = each.by_key(window.value(expr).show(), hint);
                let mut drawn = drawn.unwrap_or_default();
                (drawn.key, drawn.said) = (key, of);
                // A row that moved among the others is found by its key, and stands as one that did not: it read
                // what it had read, its key among it.
                if drawn.row.same(row) && window.row_stands(each, &drawn) {
                    window.reads.end(around.reads, &mut Vec::new());
                    window.leave(&around);
                    return Window::stood(each, drawn, placing);
                }
                placing.key.push('@');
                placing.key.push_str(&drawn.key);
                drawn
            } else {
                let _ = write!(placing.key, "@{index}");
                each.was.get_mut(index).and_then(Option::take).unwrap_or_default()
            };
            window.row_drawn(&mut drawn, &around, row, each.children, each.mark, placing);
            each.now.push(Some(drawn));
        });
    }

    // A row drawn, inside its name and at its key, which is written after `mark`: its nodes are put after those of the
    // rows before it, and what it read since `around` began, the key of the row among it, is the row's. Whether its
    // nodes are those it had.
    fn row_drawn(
        &mut self,
        drawn: &mut Drawn,
        around: &Began,
        row: &Value,
        children: &List,
        mark: usize,
        placing: &mut Placing,
    ) -> bool {
        if drawn.part == 0 {
            drawn.part = self.page.row(around.around);
        }
        self.part = drawn.part;
        // The row's own nodes, rows and instances are found in what it held, and put in what it holds now.
        let before = std::mem::replace(&mut placing.before, std::mem::take(&mut drawn.held));
        let now = std::mem::replace(&mut placing.now, self.spare.helds.pop().unwrap_or_default());
        let base = std::mem::replace(&mut placing.base, placing.key.len());
        let next = std::mem::replace(&mut placing.next, 0);
        let from = placing.order.len();
        self.gather(children, placing);
        placing.key.truncate(mark);
        (placing.base, placing.next) = (base, next);
        let gone = std::mem::replace(&mut placing.before, before);
        drawn.held = std::mem::replace(&mut placing.now, now);
        self.settle(gone, &drawn.held);
        let kept = drawn.ids == placing.order[from..];
        if !kept {
            drawn.ids.clear();
            drawn.ids.extend_from_slice(&placing.order[from..]);
        }
        drawn.row = row.clone();
        self.reads.end(around.reads, &mut self.read);
        self.watch.read(drawn.part, &mut self.read, &mut drawn.reads);
        self.end(around);
        kept
    }

    // Whether a row drawn before stands: its `for` does, and neither it nor a part in it is to be drawn again.
    fn row_stands(&self, each: &Each, drawn: &Drawn) -> bool {
        each.stands && drawn.part != 0 && !self.stirred.contains(&drawn.part)
    }

    // A row that stands: its nodes are the children they were.
    fn stood(each: &mut Each, drawn: Box<Drawn>, placing: &mut Placing) {
        placing.order.extend_from_slice(&drawn.ids);
        each.now.push(Some(drawn));
    }

    // A component's instance, or a screen, with own values: each is found by the place of the instance, the element it
    // is drawn in and its key there, and starts at its value the first time the instance is drawn.
    fn instance(&mut self, node: &Value, owns: &[&Value], placing: &mut Placing) {
        let Some((own, rest)) = owns.split_first() else {
            placing.key.push('$');
            if let Some(children) = list_of(node, "children") {
                self.gather(children, placing);
            }
            return;
        };
        let name = arc_of(own, "name");
        let at: Arc<str> = format!("{}{}${name}", placing.parent, placing.key).into();
        placing.now.places.push(at.clone());
        if !self.owns.contains_key(&at) {
            let init = own.field("init").map_or(Value::None, |init| self.value(init));
            self.owns.insert(at.clone(), init);
        }
        let value = self.owns.get(&at).cloned().unwrap_or(Value::None);
        self.within([Binding { name, value, own: Some(at) }], |window| {
            window.instance(node, rest, placing);
        });
    }

    fn make(&mut self, node: &Value, svg: bool, parent: u32) -> u32 {
        let tag = arc_of(node, "tag");
        let svg = svg || &*tag == "svg";
        let id = self.page.add(Kind::Element { tag: tag.clone(), svg }, parent, self.part);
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

    fn fill(&mut self, id: u32, node: &Value) {
        let captured = self.captured_now();
        if let Some(held) = self.page.nodes.get_mut(&id) {
            held.spec = node.clone();
            held.captured = captured;
        }
        // What the person did to a control is taken back once no call of theirs is on its way, unless the data says so too.
        let again = !self.page.touched.is_empty() && !self.session.calling() && self.page.touched.remove(&id);
        let told = self.ops.0.len();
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
            self.place(id, children);
        } else if self.page.nodes.get(&id).is_some_and(|held| !held.children.is_empty()) {
            self.place(id, &List::default());
        }
        // A `<select>` holds one of its options: once the page is told anything of them, or of it, it is told again
        // what it holds, when all of them are there.
        if self.ops.0.len() != told && matches!(text_of(node, "tag"), "option" | "optgroup" | "select") {
            let mut at = id;
            while let Some(held) = self.page.nodes.get(&at) {
                match held.tag() {
                    "option" | "optgroup" => at = held.parent,
                    "select" if !self.choices.contains(&at) => {
                        self.choices.push(at);
                        break;
                    }
                    _ => break,
                }
            }
        }
        self.control(id, node);
    }

    // What a control shows of the value it is bound to, once its options are there: what a person typed as they typed
    // it, while that is still the value, and the value once the program changed it, even with the focus. A control is
    // told what it holds when that is not what it was last told or given by a person, and not at every paint: the page
    // gives the window all a person does to a control (`Window::model`), so the window knows what each one holds. A
    // `<select>` holds one of its options, which may be others now: it is told again each time the page is told
    // anything of its options.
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
        let options = self.choices.len();
        self.choices.retain(|held| *held != id);
        if bound
            && let Some(held) = self.page.nodes.get_mut(&id)
            && let other = held.given.as_ref() != Some(&text)
            && (other || self.choices.len() != options)
        {
            if other {
                held.given.get_or_insert_default().clone_from(&text);
            }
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
