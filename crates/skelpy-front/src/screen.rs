//! The compiler of a screen: a module of JavaScript that draws what the template of the screen says, and that draws
//! again only what a change reaches (docs/design/compiled.md, "What a compiled screen is").
//!
//! A screen is compiled to blocks. A block is what is drawn together and goes together: the screen, a row of an
//! `s-for`, a side of an `s-if`. It is a function that copies a template, finds in the copy the nodes that change,
//! and gives its first node, its last, and the function that draws it again. A block inside another is a function
//! written inside the other's, so a name bound around it, the row of a list or what a condition found, is a variable
//! of JavaScript that it reads where it is.
//!
//! What changes is a part: a text with holes, an attribute with holes, the condition of an `s-if`, the list of an
//! `s-for`, what a control shows. The compiler knows what each part reads, and gives each thing a screen reads of its
//! window one bit (`Writer::bit`). A block is drawn again with the bits of what changed, and a part whose bits are not
//! among them is one test of a number. The first bit says that what is bound around the block may be another value:
//! the row of a list that came again, what a condition found.
//!
//! A part computes as an expression does (`expr`), and what the page does not compute of it is asked of the engine,
//! which is given those expressions beside the screen (`reserve`). What only the window of today does, a dialog, a
//! widget, makes the screen one that is not compiled, said with its line and its reason (`Left`).

use crate::expr::{Asks, Body, Compiler, From, Made, Reads, Why, no};
use crate::js;
use crate::reserve::Written;
use skelpy_core::check::draws::Draws;
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::{
    Action, Attr, El, Expr, ForHead, ModelKind, On, OwnValue, Part, Screen, StmtKind, Ui, UiKind,
};
use skelpy_core::syntax::view::ADDRESSES;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// What of a screen is not compiled, and why, by the line of the view that writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    /// The line of the view, from 1.
    pub line: u32,
    /// What is there, and why it is not compiled.
    pub what: String,
}

// A node of a template: what a block copies before it draws anything.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    // An element with the attributes that never change.
    El { tag: String, attrs: Vec<(String, String)>, children: Vec<Node> },
    // A text: the one the template writes, or a space where a part writes its own.
    Text(String),
    // A comment that holds a place: where what comes and goes is put before, or what keeps two texts apart.
    Anchor,
}

// A block as it is written: one function of JavaScript.
struct Block {
    body: Body,
    // The nodes of the copy that the function holds, each by its place in the template and the variable that holds it.
    found: Vec<(Vec<usize>, String)>,
    // The variables that hold what a part wrote last, by how many there are.
    lasts: usize,
    // The own values declared in the block.
    owned: Vec<String>,
    // How many blocks that come and go it holds.
    inner: usize,
    // What runs once, when the block is made, and what runs each time it is drawn.
    made: String,
    drawn: String,
    // The bits of what is read inside it, of its window.
    bits: u32,
    // The outermost name bound around its parts that one of them reads, by its place in the scope.
    bound: Option<usize>,
    // Whether it holds a heading or a title the page is named by.
    named: bool,
}

impl Block {
    fn new(body: Body) -> Block {
        Block {
            body,
            found: Vec::new(),
            lasts: 0,
            owned: Vec::new(),
            inner: 0,
            made: String::new(),
            drawn: String::new(),
            bits: 0,
            bound: None,
            named: false,
        }
    }

    // The variable that holds the node at a place of the template.
    fn need(&mut self, path: &[usize]) -> String {
        if let Some((_, held)) = self.found.iter().find(|(known, _)| known == path) {
            return held.clone();
        }
        let held = format!("n{}", self.found.len());
        self.found.push((path.to_vec(), held.clone()));
        held
    }

    // A variable for what a part wrote last.
    fn last(&mut self) -> String {
        self.lasts += 1;
        format!("l{}", self.lasts - 1)
    }

    // A variable for a block that comes and goes.
    fn part(&mut self) -> String {
        self.inner += 1;
        format!("b{}", self.inner - 1)
    }
}

// A block inside another, as the one around it holds it: the function that makes it, and the bits a change of which
// reaches something inside it.
struct Inner {
    function: String,
    mask: u32,
    // Whether the key of a row may stop.
    halts: bool,
}

struct Writer<'p> {
    cx: Compiler<'p>,
    draws: Draws<'p>,
    // What the screen reads of its window, in the order of the bits: the first is the second bit.
    held: Vec<String>,
    templates: Vec<String>,
    left: Vec<Left>,
    // How many variables hold a row, and how many an own value.
    rows: usize,
    owns: usize,
    // How many blocks are around what is written, the one of the screen itself not counted.
    inside: usize,
}

/// The most things a screen reads of its window that have a bit each: those after share the last.
const BITS: usize = 30;

/// A module as it was written, the names it imports of what it is drawn with, and what it gives the engine:
/// none for a screen that asks it nothing.
pub(crate) struct Module {
    pub(crate) text: String,
    pub(crate) imports: BTreeSet<&'static str>,
    pub(crate) reserve: Option<Written>,
}

/// A screen as a module of JavaScript, which imports what it is drawn with. It exports
/// `reads`, what the screen reads of its window in the order of the bits, `params`, the names of what it is opened
/// with, `starts`, what each value its window keeps starts as, by its name, and `draw`, which makes the block that is
/// the screen.
pub(crate) fn screen<'p>(prog: &'p Program, screen: &'p Screen, from: From) -> Result<Module, Vec<Left>> {
    let mut writer = Writer {
        cx: Compiler::new(prog),
        draws: Draws::of(&screen.ui),
        held: Vec::new(),
        templates: Vec::new(),
        left: Vec::new(),
        rows: 0,
        inside: 0,
        owns: 0,
    };
    let starts = writer.starts(screen);
    let mut block = Block::new(Body::of_screen(Vec::new(), BTreeMap::new(), 0));
    let mut nodes = writer.children(&screen.ui, &mut Vec::new(), &mut block, false, false);
    if nodes.is_empty() {
        nodes.push(Node::Anchor);
    }
    let draw = writer.function("w", "const e=w.e;", None, &nodes, block, false);
    if !writer.left.is_empty() {
        return Err(writer.left);
    }
    let mut module = writer.cx.module(from);
    for (at, template) in writer.templates.iter().enumerate() {
        let _ = writeln!(module, "const t{at}={template}");
    }
    let names = |names: &mut dyn Iterator<Item = &str>| names.map(js::text).collect::<Vec<_>>().join(",");
    let _ = writeln!(module, "export const reads=[{}]", names(&mut writer.held.iter().map(String::as_str)));
    let _ = writeln!(module, "export const params=[{}]", names(&mut screen.params.iter().map(|param| &*param.name)));
    let _ = writeln!(module, "export const starts={starts}");
    let _ = writeln!(module, "export const draw={draw}");
    let imports = writer.cx.imports();
    Ok(Module { text: module, imports, reserve: writer.cx.reserve.written(prog) })
}

impl<'p> Writer<'p> {
    // The bit of something the screen reads of its window.
    fn bit(&mut self, held: &str) -> u32 {
        let at = self.held.iter().position(|known| known == held).unwrap_or_else(|| {
            self.held.push(held.to_string());
            self.held.len() - 1
        });
        1 << (at + 1).min(BITS + 1)
    }

    fn leave(&mut self, line: u32, what: impl Into<String>) {
        self.left.push(Left { line, what: what.into() });
    }

    // A part of the screen starts, drawn with its block: what it reads from here, and whether it may stop, is its own.
    fn begin(&mut self, block: &mut Block) {
        block.body.begin();
        self.cx.may_halt();
        self.cx.at_once = self.inside == 0;
    }

    // What is asked when something happens starts, and not as the block is drawn.
    fn begin_later(&mut self, block: &mut Block) {
        self.begin(block);
        self.cx.at_once = false;
    }

    // A part of the screen was written: its JavaScript, and the bits a change of which reaches it. None when it is not
    // compiled, which is said.
    fn end(&mut self, block: &mut Block, made: Made, line: u32) -> Option<(String, u32)> {
        let reads = block.body.read();
        match made {
            Ok(js) => Some((js, self.reached(block, &reads))),
            Err(Why(why)) => {
                self.leave(line, why);
                None
            }
        }
    }

    // What a part does, kept from what stops it where something may.
    fn guarded(&mut self, done: &str) -> String {
        if self.cx.may_halt() { format!("try{{{done}}}catch(x){{w.x(x)}}") } else { done.to_string() }
    }

    // The bits a change of which reaches what read these. What reads nothing that changes is drawn with the first
    // bit, which a block is always made with.
    fn reached(&mut self, block: &mut Block, reads: &Reads) -> u32 {
        let mut mask = 0;
        for held in &reads.held {
            mask |= self.bit(held);
        }
        block.bits |= mask;
        if let Some(at) = reads.bound {
            mask |= 1;
            block.bound = Some(block.bound.map_or(at, |outer| outer.min(at)));
        }
        mask.max(1)
    }

    // What the values the window of the screen keeps start as: by the name of each, in the order they are written, a
    // function of what holds the names the window has by then, which are those before it too.
    fn starts(&mut self, screen: &'p Screen) -> String {
        let mut fields = Vec::new();
        for stmt in screen.locals.iter().chain(&screen.presence) {
            let (StmtKind::Local { name, expr, .. } | StmtKind::Presence { name, expr, .. }) = &stmt.kind else {
                continue;
            };
            let mut body = Body::of_screen(Vec::new(), BTreeMap::new(), 0);
            match self.cx.asked_by_screen(expr, Asks::Value, &mut body) {
                Ok(value) if body.declared.is_empty() => fields.push(format!("{}:(e,w)=>{value}", js::text(name))),
                Ok(value) => {
                    let held = body.declared.join(",");
                    fields.push(format!("{}:(e,w)=>{{let {held};return {value}}}", js::text(name)));
                }
                Err(Why(why)) => self.leave(stmt.span.line, format!("what {name} starts as: {why}")),
            }
        }
        format!("{{{}}}", fields.join(","))
    }

    // The nodes of one element, or of a block, written as the nodes of a template, with what changes in them written
    // into the block. `path` is the place of the element that holds them, empty at the top of a block.
    fn children(
        &mut self,
        ui: &'p [Ui],
        path: &mut Vec<usize>,
        block: &mut Block,
        svg: bool,
        named: bool,
    ) -> Vec<Node> {
        let mut items = Vec::new();
        self.flat(ui, block, &mut items);
        let top = path.is_empty();
        let mut nodes: Vec<Node> = Vec::new();
        for (at, node) in items.iter().enumerate() {
            let line = node.span.line;
            match &node.kind {
                UiKind::Text(parts) => {
                    let fixed = fixed(parts);
                    if fixed.as_deref() == Some("") {
                        continue;
                    }
                    // Two texts one after the other are two nodes, which HTML would read as one.
                    if matches!(nodes.last(), Some(Node::Text(_))) {
                        nodes.push(Node::Anchor);
                    }
                    path.push(nodes.len());
                    nodes.push(Node::Text(if let Some(text) = fixed {
                        text
                    } else {
                        self.text(parts, line, path, block, named);
                        " ".to_string()
                    }));
                    path.pop();
                }
                UiKind::El(el) => {
                    path.push(nodes.len());
                    let made = self.element(el, line, path, block, svg, named);
                    path.pop();
                    nodes.push(made);
                }
                UiKind::If { .. } | UiKind::For { .. } => {
                    // A block that comes and goes is put before the node after it: the element that follows, or a
                    // comment that holds the place, or at the end of the element it is the last of. At the top of a
                    // block there is no such element, and the first node of a block is one that stays.
                    if top && nodes.is_empty() {
                        nodes.push(Node::Anchor);
                    }
                    let followed = matches!(items.get(at + 1).map(|next| &next.kind), Some(UiKind::El(_)));
                    let before = if !followed && !top && at + 1 == items.len() {
                        "null".to_string()
                    } else {
                        path.push(nodes.len());
                        let held = block.need(path);
                        path.pop();
                        if !followed {
                            nodes.push(Node::Anchor);
                        }
                        held
                    };
                    let parent = if top { "0".to_string() } else { block.need(path) };
                    match &node.kind {
                        UiKind::If { cond, then, els } => {
                            self.when(cond, then, els, line, (&parent, &before), block, svg, named);
                        }
                        UiKind::For { head, children } => {
                            self.each(node, head, children, (&parent, &before), block, svg, named);
                        }
                        _ => {}
                    }
                }
                UiKind::Widget(widget) => {
                    self.leave(line, format!("the widget {}, which is not compiled yet", widget.name));
                }
                UiKind::Component { name, .. } => {
                    self.leave(line, format!("the component {name}, which the checker did not put in its place"));
                }
                UiKind::Slot { .. } | UiKind::Given { .. } => {}
            }
        }
        nodes
    }

    // The nodes as the window draws them: a component put in its place is its nodes, after its own values.
    fn flat(&mut self, ui: &'p [Ui], block: &mut Block, into: &mut Vec<&'p Ui>) {
        for node in ui {
            match &node.kind {
                UiKind::Given { owns, children, .. } => {
                    for own in owns {
                        self.own(own, block);
                    }
                    self.flat(children, block, into);
                }
                _ => into.push(node),
            }
        }
    }

    // An own value of one instance of a component, or of the screen: a variable of the block the instance is drawn
    // in, which starts as its expression says once, when the block is made, and stays while the block does. One that
    // the engine may be asked for starts when the block is drawn, before what reads it: a block made before the engine
    // is there is drawn again once it is.
    fn own(&mut self, own: &'p OwnValue, block: &mut Block) {
        let held = format!("o{}", self.owns);
        self.owns += 1;
        self.begin(block);
        let made = self.cx.asked_by_screen(&own.expr, Asks::Value, &mut block.body);
        let late = self.cx.may_stop();
        let guarded = made.as_ref().ok().map(|value| self.guarded(&format!("{held}={value}")));
        let (into, unless) =
            if late { (&mut block.drawn, format!("if({held}===undefined)")) } else { (&mut block.made, String::new()) };
        if let Some(guarded) = guarded {
            let _ = writeln!(into, "{unless}{guarded}");
        }
        let made = made.map_err(|Why(why)| Why(format!("what {} starts as: {why}", own.name)));
        self.end(block, made, own.expr.span.line);
        block.owned.push(held.clone());
        block.body.own(&own.name, &held, late);
    }

    // A text with holes: each value as a page shows it, one after the other, and what is written between two holes as
    // one text, however many parts it came in.
    fn shown(&mut self, parts: &[Part], body: &mut Body) -> Made {
        let (mut pieces, mut written) = (Vec::new(), String::new());
        // Whether one of the first two pieces is a text whatever it holds: what is put after it is put after a text.
        let mut texts = false;
        for part in parts {
            match part {
                Part::Lit(text) => written.push_str(text),
                Part::Expr(hole) => {
                    if !written.is_empty() {
                        texts |= pieces.len() < 2;
                        pieces.push(js::text(&std::mem::take(&mut written)));
                    }
                    pieces.push(self.cx.asked_by_screen(hole, Asks::Shown, body)?);
                }
            }
        }
        if !written.is_empty() || pieces.is_empty() {
            texts |= pieces.len() < 2;
            pieces.push(js::text(&written));
        }
        // Two numbers one after the other are their digits, and not their sum.
        if !texts && pieces.len() > 1 {
            pieces.insert(0, js::text(""));
        }
        Ok(pieces.join("+"))
    }

    // A text node that a part writes.
    fn text(&mut self, parts: &[Part], line: u32, path: &[usize], block: &mut Block, named: bool) {
        let node = block.need(path);
        self.begin(block);
        let made = self.shown(parts, &mut block.body);
        let Some((text, mask)) = self.end(block, made, line) else { return };
        let last = block.last();
        // A heading or a title the page is named by says that it changed.
        let told = if named { format!(",{}()", self.cx.front("named")) } else { String::new() };
        let part = self.guarded(&format!("(t={text})!=={last}&&({node}.data={last}=t{told})"));
        let _ = writeln!(block.drawn, "if(d&{}){part}", mask.cast_signed());
    }

    // An element: its node in the template, with the attributes that never change, and what changes written into the
    // block.
    fn element(
        &mut self,
        el: &'p El,
        line: u32,
        path: &mut Vec<usize>,
        block: &mut Block,
        svg: bool,
        named: bool,
    ) -> Node {
        let tag = el.tag.as_str();
        let svg = svg || tag == "svg";
        let naming = !svg && matches!(tag, "h1" | "title");
        block.named |= naming;
        if let Some(later) = later(el) {
            self.leave(line, format!("{later}, which is not compiled yet"));
        }
        let mut attrs = Vec::new();
        for attr in &el.attrs {
            match fixed(&attr.parts) {
                // What is written with no hole never changes, also when it is two attributes the checker joined.
                Some(value) => attrs.push((attr.name.clone(), value)),
                None => self.attribute(attr, path, block),
            }
        }
        for on in &el.on {
            self.on(on, path, block);
        }
        if let Some(model) = &el.model {
            let text = model.fields.is_empty() && model.kind == Some(ModelKind::Of("Text"));
            if text {
                self.model(&model.name, line, path, block);
            } else {
                self.leave(line, format!("a control bound to {}, which is no text", model.written()));
            }
        }
        if el.form {
            self.form(el, line, path, block);
        }
        if let Some(ms) = el.live_ms.filter(|ms| *ms > 0) {
            let node = block.need(path);
            let _ = writeln!(block.made, "{node}.$live={ms}");
        }
        let inside = svg && tag != "foreignObject";
        let children = self.children(&el.children, path, block, inside, named || naming);
        Node::El { tag: tag.to_string(), attrs, children }
    }

    // An attribute with holes, or one given a value: what it holds now, or that it is not there (`G`, `U` and `A`, in
    // `front.js`).
    fn attribute(&mut self, attr: &'p Attr, path: &[usize], block: &mut Block) {
        let node = block.need(path);
        let name = attr.name.as_str();
        let address = ADDRESSES.iter().any(|one| one.eq_ignore_ascii_case(name));
        self.begin(block);
        let made = (|| {
            let text = match attr.parts.as_slice() {
                // An attribute of ARIA says `true` or `false`; any other is there or not.
                [Part::Expr(given)] if attr.bound => {
                    self.cx.asked_by_screen(given, Asks::Given { aria: name.starts_with("aria-") }, &mut block.body)?
                }
                parts => self.shown(parts, &mut block.body)?,
            };
            Ok(if address { format!("{}({text})", self.cx.front("U")) } else { text })
        })();
        let Some((text, mask)) = self.end(block, made, attr.span.line) else { return };
        let (last, set) = (block.last(), self.cx.front("A"));
        let part = self.guarded(&format!("(t={text})!=={last}&&{set}({node},{},{last}=t)", js::text(name)));
        let _ = writeln!(block.drawn, "if(d&{}){part}", mask.cast_signed());
    }

    // What an element does on an event: a function the page calls when the event passes through the element
    // (`front.js`, `act`), which reads the names bound around the element as they are then.
    fn on(&mut self, on: &'p On, path: &[usize], block: &mut Block) {
        let event = on.event.as_str();
        if !matches!(event, "click" | "change" | "submit" | "enter" | "input") {
            return self.leave(on.span.line, format!("what is done on {event}, which is not compiled yet"));
        }
        let node = block.need(path);
        let names = block.body.scope.len();
        self.begin_later(block);
        let made = (|| {
            // An event with `when` does nothing while its condition does not hold.
            let when = match &on.when {
                Some(cond) => {
                    format!("if(!{})return;", self.cx.asked_by_screen(cond, Asks::Bound, &mut block.body)?)
                }
                None => String::new(),
            };
            Ok(format!("{when}{}", self.action(&on.action, &node, event == "input", block)?))
        })();
        block.body.scope.truncate(names);
        if let Some((done, _)) = self.end(block, made, on.span.line) {
            let _ = writeln!(block.made, "{node}.${event}=()=>{{{done}}}");
        }
    }

    // An action, as the window does it: a call, a value given to a name, another screen, the one before.
    fn action(&mut self, action: &'p Action, node: &str, typed: bool, block: &mut Block) -> Made {
        match action {
            Action::Call { name, args, .. } => {
                let args = self.values(args, block)?;
                // A call made as a person types says so, which lets the one before it go.
                Ok(format!("w.c({},[{args}],{node}{})", js::text(name), if typed { ",1" } else { "" }))
            }
            Action::Assign { name, expr, .. } => {
                let value = self.cx.asked_by_screen(expr, Asks::Value, &mut block.body)?;
                self.set(name, &value, block)
            }
            Action::Go { name, args, in_, .. } => {
                let args = self.values(args, block)?;
                let within = match in_ {
                    Some(place) => format!(",{}", self.cx.asked_by_screen(place, Asks::Value, &mut block.body)?),
                    None => String::new(),
                };
                Ok(format!("w.g({},[{args}]{within})", js::text(name)))
            }
            Action::Back(_) => Ok("w.b()".to_string()),
        }
    }

    // The values an action gives, one after the other.
    fn values(&mut self, args: &[Expr], block: &mut Block) -> Made {
        let made: Result<Vec<String>, Why> =
            args.iter().map(|arg| self.cx.asked_by_screen(arg, Asks::Value, &mut block.body)).collect();
        Ok(made?.join(","))
    }

    // A value given to a name: to an own value, which is a variable, and the window draws again what reads it; or
    // to a value the window keeps, which the window is told.
    fn set(&mut self, name: &str, value: &str, block: &Block) -> Made {
        match block.body.scope.iter().rev().find(|(known, _)| known == name) {
            Some((_, held)) if block.body.owns().contains_key(held) => {
                let bit = self.bit(&format!("${held}"));
                Ok(format!("({held}={value},w.d({}))", bit.cast_signed()))
            }
            Some(_) => no(format!("a value given to {name}, which is bound where it is read")),
            None => Ok(format!("w.s({},{value})", js::text(name))),
        }
    }

    // A control bound to a text: what a person types is given to the value, and the control shows the value when it
    // is not what the person typed (`C`, in `front.js`).
    fn model(&mut self, name: &str, line: u32, path: &[usize], block: &mut Block) {
        let node = block.need(path);
        match self.set(name, "v", block) {
            Ok(set) => {
                // The control is also known by the name it is bound to, as the program wrote it, for the focus the
                // program gives (`tell focus`).
                let of = js::text(skelpy_core::syntax::show::written_name(name));
                let _ = writeln!(block.made, "{node}.$model=(v)=>{set}\n{node}.$of={of}");
            }
            Err(Why(why)) => self.leave(line, why),
        }
        self.begin(block);
        let made = self.cx.name(name, &mut block.body);
        let Some((value, mask)) = self.end(block, made, line) else { return };
        let (shown, control) = (self.cx.front("S"), self.cx.front("C"));
        let part = self.guarded(&format!("{control}({node},{shown}({value}))"));
        let _ = writeln!(block.drawn, "if(d&{}){part}", mask.cast_signed());
    }

    // An element with `s-form`: a call made inside it is made once at a time, and when it commits each input inside
    // goes back to what it starts with.
    fn form(&mut self, el: &'p El, line: u32, path: &[usize], block: &mut Block) {
        let node = block.need(path);
        let mut resets = Vec::new();
        for (name, init) in el.resets.iter().flatten() {
            self.begin_later(block);
            let made = self
                .cx
                .asked_by_screen(init, Asks::Value, &mut block.body)
                .and_then(|value| self.set(name, &value, block));
            resets.extend(self.end(block, made, line).map(|(reset, _)| reset));
        }
        let _ = writeln!(block.made, "{node}.$form=()=>{{{}}}", resets.join(";"));
    }

    // An `s-if`: the condition is a part, and each side a block that is made when the condition turns to it.
    #[allow(clippy::too_many_arguments)]
    fn when(
        &mut self,
        cond: &'p Expr,
        then: &'p [Ui],
        els: &'p [Ui],
        line: u32,
        (parent, before): (&str, &str),
        block: &mut Block,
        svg: bool,
        named: bool,
    ) {
        let known = block.body.scope.len();
        self.begin(block);
        let made = self.cx.asked_by_screen(cond, Asks::Bound, &mut block.body);
        // What the condition found is bound in the side that is drawn when it holds.
        let binds = block.body.scope.len() > known;
        let asked = self.end(block, made, line);
        let halts = self.cx.may_halt();
        let then = self.inner(then, None, block, svg, named);
        block.body.scope.truncate(known);
        let other = self.inner(els, None, block, svg, named);
        let Some((asked, mask)) = asked else { return };
        let (held, last) = (block.part(), block.last());
        let when = self.cx.front("when");
        let _ = writeln!(block.made, "const {held}={when}({parent},{before},{},{})", then.function, other.function);
        // The side that is drawn is drawn again with what changed, and with what the condition found when it was
        // asked again.
        let (all, mask) = ((mask | then.mask | other.mask).cast_signed(), mask.cast_signed());
        let with = if binds { format!("d&{mask}?d|1:d") } else { "d".to_string() };
        let asked = format!("{last}={asked}");
        let asked = if halts { format!("try{{{asked}}}catch(x){{w.x(x)}}") } else { format!("{asked};") };
        let asked = format!("{}{asked}", only(all, mask));
        let _ = writeln!(block.drawn, "if(d&{all}){{{asked}{held}({last},{with})}}");
    }

    // An `s-for`: the list is a part, and each row a block, kept by its key while the list holds a row of that key.
    #[allow(clippy::too_many_arguments)]
    fn each(
        &mut self,
        node: &'p Ui,
        head: &'p ForHead,
        children: &'p [Ui],
        (parent, before): (&str, &str),
        block: &mut Block,
        svg: bool,
        named: bool,
    ) {
        let line = node.span.line;
        self.begin(block);
        let made = match &head.source {
            Some(source) => self.cx.asked_by_screen(source, Asks::Rows, &mut block.body),
            // The rows of a flow, which the window holds by a name.
            None => match self.draws.at(node) {
                Some(draw) if head.args.is_empty() && draw.by.is_empty() => {
                    let name = draw.name.clone();
                    Ok(self.cx.rows(&name, &mut block.body))
                }
                _ => no(format!("the rows of {} given arguments", head.flow)),
            },
        };
        let list = self.end(block, made, line);
        let halts = self.cx.may_halt();
        let row = self.inner(children, Some((&head.item, head.key.as_ref(), line)), block, svg, named);
        let Some((list, mask)) = list else { return };
        let (part, value) = (block.part(), block.last());
        let each = self.cx.front("each");
        let inside = row.mask.cast_signed();
        let _ = writeln!(block.made, "const {part}={each}({parent},{before},{},{inside})", row.function);
        let (all, mask) = ((mask | row.mask).cast_signed(), mask.cast_signed());
        let list = format!("{value}={list}");
        let list = if halts { format!("try{{{list}}}catch(x){{w.x(x)}}") } else { format!("{list};") };
        let list = format!("{}{list}", only(all, mask));
        // The keys of the rows are worked out as the list is drawn.
        let drawn = format!("{part}({value},d)");
        let drawn = if row.halts { format!("try{{{drawn}}}catch(x){{w.x(x)}}") } else { drawn };
        let _ = writeln!(block.drawn, "if(d&{all}){{{list}{drawn}}}");
    }

    // A block inside another: a side of an `s-if`, or, with the name of each row and the key, a row of an `s-for`,
    // whose function is then followed by the one that gives the key of a row.
    fn inner(
        &mut self,
        ui: &'p [Ui],
        row: Option<(&str, Option<&'p Expr>, u32)>,
        around: &mut Block,
        svg: bool,
        named: bool,
    ) -> Inner {
        let base = around.body.scope.len();
        let mut scope = around.body.scope.clone();
        let held = row.map(|(item, ..)| {
            let held = format!("v{}", self.rows);
            self.rows += 1;
            scope.push((item.to_string(), held.clone()));
            held
        });
        // A name bound before the block is bound outside it.
        let mut block = Block::new(Body::of_screen(scope, around.body.owns().clone(), around.body.next()));
        self.inside += 1;
        let mut nodes = self.children(ui, &mut Vec::new(), &mut block, svg, named);
        self.inside -= 1;
        if nodes.is_empty() {
            if row.is_none() {
                return Inner { function: "null".to_string(), mask: 0, halts: false };
            }
            // A row that draws nothing still has its place among the rows.
            nodes.push(Node::Anchor);
        }
        // The key of a row, which reads the row and what is bound around it, in a function beside the one that draws
        // the row: what it binds itself is its own.
        let mut halts = false;
        let key = match row {
            Some((_, Some(key), line)) => {
                self.begin_later(&mut block);
                let known = block.body.declared.len();
                let made = self.cx.asked_by_screen(key, Asks::Key, &mut block.body);
                halts = self.cx.may_halt();
                let binds = block.body.declared.split_off(known).join(",");
                self.end(&mut block, made, line).map(|(key, _)| {
                    let row = held.as_deref().unwrap_or_default();
                    if binds.is_empty() {
                        format!("({row})=>{key}")
                    } else {
                        format!("({row})=>{{let {binds};return {key}}}")
                    }
                })
            }
            _ => None,
        };
        // What the block reads, the one around it reads: of what is bound around it, what is bound outside the block.
        let outer = block.bound.filter(|at| *at < base);
        let mask = block.bits | u32::from(outer.is_some());
        around.bits |= block.bits;
        around.named |= block.named;
        if let Some(at) = outer {
            around.bound = Some(around.bound.map_or(at, |known| known.min(at)));
        }
        let function = self.function(held.as_deref().unwrap_or_default(), "", held.as_deref(), &nodes, block, svg);
        let function = match (row, key) {
            (Some(_), Some(key)) => format!("{function},{key}"),
            (Some(_), None) => format!("{function},0"),
            (None, _) => function,
        };
        Inner { function, mask, halts }
    }

    // The function that makes a block: it copies the template, finds the nodes, runs what runs once, draws the block
    // with every bit, and gives it. A row is given its value again each time it is drawn.
    fn function(
        &mut self,
        params: &str,
        first: &str,
        row: Option<&str>,
        nodes: &[Node],
        mut block: Block,
        svg: bool,
    ) -> String {
        let template = self.template(nodes, svg);
        // A block in which nothing changes is the copy of its template.
        if row.is_none() && block.made.is_empty() && block.drawn.is_empty() && !block.named {
            return format!("{}({template})", self.cx.front("still"));
        }
        let single = nodes.len() == 1;
        let (start, end) = (block.need(&[0]), block.need(&[nodes.len().saturating_sub(1)]));
        let found = locate(&mut block.found, single, &template);
        // What a part computes is held in one variable until it is compared with what the part wrote last.
        let mut lets: Vec<String> = if block.drawn.contains("(t=") { vec!["t".to_string()] } else { Vec::new() };
        lets.extend((0..block.lasts).map(|at| format!("l{at}")));
        lets.extend(block.body.declared.iter().cloned());
        lets.extend(block.owned.iter().cloned());
        let lets = if lets.is_empty() { String::new() } else { format!("let {};", lets.join(",")) };
        let named = if block.named { "n:1," } else { "" };
        let (given, again, with) = match row {
            Some(row) => (",c", format!("{row}=c;"), format!(",{row}")),
            None => ("", String::new(), String::new()),
        };
        format!(
            "({params})=>{{{first}{lets}const {found}\n{}const k={{a:{start},b:{end},{named}p(d{given}){{{again}\n{}}}}};k.p(-1{with});return k}}",
            block.made, block.drawn
        )
    }

    // The template of a block, made once for the page: read from its HTML when a browser reads that as these nodes
    // and no others (`plain`), and built node by node when not.
    fn template(&mut self, nodes: &[Node], svg: bool) -> String {
        let made = if !svg && plain(nodes, Around::default()) {
            let mut out = String::new();
            html(nodes, &mut out);
            format!("{}({})", self.cx.front("T"), js::html(&out))
        } else {
            let mut out = String::new();
            built(nodes, &mut out);
            format!("{}([{out}]{})", self.cx.front("Y"), if svg { ",1" } else { "" })
        };
        let at = self.templates.iter().position(|known| *known == made).unwrap_or_else(|| {
            self.templates.push(made);
            self.templates.len() - 1
        });
        format!("t{at}")
    }
}

// The test of the bits of a part that is asked inside the test of more bits: none when they are the same.
fn only(all: i32, mask: i32) -> String {
    if all == mask { String::new() } else { format!("if(d&{mask})") }
}

// The text a list of parts is when none of them is a hole.
fn fixed(parts: &[Part]) -> Option<String> {
    parts
        .iter()
        .map(|part| match part {
            Part::Lit(text) => Some(text.as_str()),
            Part::Expr(_) => None,
        })
        .collect()
}

// What an element is that this part of the compiler leaves for a later one.
fn later(el: &El) -> Option<String> {
    let tag = el.tag.as_str();
    let written = |name: &str| el.attrs.iter().find(|attr| attr.name == name).and_then(|attr| fixed(&attr.parts));
    if el.scroll.is_some() {
        return Some("the window of the rows of a flow (`s-scroll`)".to_string());
    }
    if matches!(tag, "dialog" | "select" | "option" | "optgroup") {
        return Some(format!("a `<{tag}>`"));
    }
    let kind = written("type").unwrap_or_default();
    if tag == "input" && matches!(kind.as_str(), "checkbox" | "radio" | "file") {
        return Some(format!("an input of the type {kind}"));
    }
    // What a person changes of a control that nothing binds is told to the control again in ways of its own.
    let changed = |name: &str| matches!(name, "value" | "checked" | "selected");
    if matches!(tag, "input" | "textarea")
        && el.attrs.iter().any(|attr| changed(&attr.name) && fixed(&attr.parts).is_none())
    {
        return Some(format!("a `<{tag}>` whose value an attribute gives"));
    }
    None
}

// The declarations of the nodes a block holds, each found from the one found before it: the copy of the template,
// then each node from the element that holds it or from the node before it there.
fn locate(found: &mut Vec<(Vec<usize>, String)>, single: bool, template: &str) -> String {
    // The element that holds a node the block holds is held too.
    let mut at = 0;
    while at < found.len() {
        let path = found[at].0.clone();
        if let Some((_, around)) = path.split_last()
            && !around.is_empty()
            && !found.iter().any(|(known, _)| known == around)
        {
            found.push((around.to_vec(), format!("n{}", found.len())));
        }
        at += 1;
    }
    found.sort_by(|one, other| one.0.cmp(&other.0));
    let mut out = Vec::new();
    if !single {
        out.push(format!("r={template}.cloneNode(true)"));
    }
    for (at, (path, held)) in found.iter().enumerate() {
        let Some((place, around)) = path.split_last() else { continue };
        if around.is_empty() && single {
            out.push(format!("{held}={template}.cloneNode(true)"));
            continue;
        }
        let beside = found[..at].iter().rev().find(|(known, _)| known.len() == path.len() && known.starts_with(around));
        let (from, steps) = if let Some((known, beside)) = beside {
            (beside.clone(), place - known[known.len() - 1])
        } else {
            let holder = found.iter().find(|(known, _)| known == around).map_or("r", |(_, holder)| holder.as_str());
            (format!("{holder}.firstChild"), *place)
        };
        out.push(format!("{held}={from}{}", ".nextSibling".repeat(steps)));
    }
    out.join(",")
}

// The elements that hold nothing.
const VOID: &[&str] = &["br", "hr", "img", "input", "source", "track", "wbr"];
// The elements whose start ends a paragraph that is open, so none is read inside one.
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "header",
    "hgroup",
    "hr",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "search",
    "section",
    "summary",
    "ul",
    "li",
    "dd",
    "dt",
];
const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
// The elements a browser reads with no rule but that they hold what is written inside them.
const PHRASES: &[&str] = &[
    "span", "em", "strong", "b", "i", "u", "s", "small", "code", "kbd", "samp", "var", "cite", "q", "abbr", "time",
    "mark", "sub", "sup", "label", "output", "data", "bdi", "bdo", "ins", "del", "dfn", "img", "br", "input", "wbr",
    "a", "button", "picture", "source", "track", "progress", "meter",
];

// What a node of a template is inside, of what changes how a browser reads it: each a fact of its own.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Default)]
struct Around {
    paragraph: bool,
    heading: bool,
    item: bool,
    term: bool,
    link: bool,
    button: bool,
    form: bool,
}

// Whether a browser that reads the HTML of these nodes inside a `<template>` makes these nodes and no others. The
// rules of HTML move, close or drop what some elements hold: a paragraph ends where a block starts, a list item where
// the next starts, a table takes only its rows. Only what no such rule touches is read from HTML, and the list is
// one of what is known to be safe: any other template is built node by node, which always gives the nodes asked.
fn plain(nodes: &[Node], around: Around) -> bool {
    nodes.iter().all(|node| match node {
        Node::Anchor => true,
        Node::Text(text) => !text.contains('\0'),
        Node::El { tag, attrs, children } => {
            let tag = tag.as_str();
            let heading = HEADINGS.contains(&tag);
            let block = heading || BLOCKS.contains(&tag);
            let custom = tag.contains('-')
                && tag.starts_with(|c: char| c.is_ascii_lowercase())
                && tag.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            let known = block || custom || PHRASES.contains(&tag);
            let closed = (block && around.paragraph)
                || (heading && around.heading)
                || (tag == "li" && around.item)
                || (matches!(tag, "dd" | "dt") && around.term)
                || (tag == "a" && around.link)
                || (tag == "button" && around.button)
                || (tag == "form" && around.form);
            let written = |text: &str| !text.contains('\0');
            let named = |name: &str| {
                !name.is_empty()
                    && !name.chars().any(|c| c.is_ascii_uppercase() || c.is_whitespace() || "/>=\"'<\0".contains(c))
            };
            let once = attrs.iter().enumerate().all(|(at, (name, _))| !attrs[..at].iter().any(|(one, _)| one == name));
            let inside = Around {
                paragraph: around.paragraph || tag == "p",
                heading: around.heading || heading,
                item: tag == "li" || (around.item && !matches!(tag, "ul" | "ol" | "menu")),
                term: matches!(tag, "dd" | "dt") || (around.term && tag != "dl"),
                link: around.link || tag == "a",
                button: around.button || tag == "button",
                form: around.form || tag == "form",
            };
            known
                && !closed
                && once
                && attrs.iter().all(|(name, value)| named(name) && written(value))
                && (children.is_empty() || !VOID.contains(&tag))
                && plain(children, inside)
        }
    })
}

// The nodes as HTML, which `plain` says a browser reads as them.
fn html(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Anchor => out.push_str("<!>"),
            Node::Text(text) => escaped(text, false, out),
            Node::El { tag, attrs, children } => {
                let _ = write!(out, "<{tag}");
                for (name, value) in attrs {
                    let _ = write!(out, " {name}");
                    if !value.is_empty() {
                        out.push_str("=\"");
                        escaped(value, true, out);
                        out.push('"');
                    }
                }
                out.push('>');
                if !VOID.contains(&tag.as_str()) {
                    html(children, out);
                    let _ = write!(out, "</{tag}>");
                }
            }
        }
    }
}

// A text of HTML: what would start a tag or a reference is written as a reference, and so is a return, which a
// browser reads as the end of a line.
fn escaped(text: &str, quoted: bool, out: &mut String) {
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' if quoted => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            other => out.push(other),
        }
    }
}

// The nodes as what `Y` builds them from (`front.js`): a text is a text, a place held is 0, and an element is its
// tag, its attributes as names and values one after the other, then its nodes.
fn built(nodes: &[Node], out: &mut String) {
    for (at, node) in nodes.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        match node {
            Node::Anchor => out.push('0'),
            Node::Text(text) => out.push_str(&js::text(text)),
            Node::El { tag, attrs, children } => {
                let pairs: Vec<String> =
                    attrs.iter().flat_map(|(name, value)| [js::text(name), js::text(value)]).collect();
                let _ = write!(out, "[{},[{}]", js::text(tag), pairs.join(","));
                if !children.is_empty() {
                    out.push(',');
                    built(children, out);
                }
                out.push(']');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Around, Node, built, html, locate, plain, screen};
    use crate::expr::From;
    use skelpy_core::package::MapTree;
    use skelpy_core::package::read::resolve_program;
    use skelpy_core::syntax::ast::{Ui, UiKind};
    use skelpy_core::syntax::lexer::read_source;

    fn el(tag: &str, attrs: &[(&str, &str)], children: Vec<Node>) -> Node {
        let attrs = attrs.iter().map(|(name, value)| ((*name).to_string(), (*value).to_string())).collect();
        Node::El { tag: tag.to_string(), attrs, children }
    }

    fn text(text: &str) -> Node {
        Node::Text(text.to_string())
    }

    #[test]
    fn a_template_is_read_from_html_only_when_a_browser_reads_it_as_written() {
        let is = |nodes: Vec<Node>| plain(&nodes, Around::default());
        assert!(is(vec![el("main", &[("class", "page")], vec![el("p", &[], vec![text("a "), el("b", &[], vec![])])])]));
        assert!(is(vec![el("ul", &[], vec![el("li", &[], vec![el("ul", &[], vec![el("li", &[], vec![])])])])]));
        assert!(is(vec![el("my-part", &[], vec![]), Node::Anchor, text("after")]));
        // A block ends the paragraph it is written in, and a heading the heading.
        assert!(!is(vec![el("p", &[], vec![el("div", &[], vec![])])]));
        assert!(!is(vec![el("p", &[], vec![el("span", &[], vec![el("ul", &[], vec![])])])]));
        assert!(!is(vec![el("h1", &[], vec![el("h2", &[], vec![])])]));
        // An item ends the item it is written in, unless a list of its own holds it.
        assert!(!is(vec![el("li", &[], vec![el("span", &[], vec![el("li", &[], vec![])])])]));
        assert!(!is(vec![el("dt", &[], vec![el("dd", &[], vec![])])]));
        // A link, a button and a form hold none of their own kind.
        assert!(!is(vec![el("a", &[], vec![el("em", &[], vec![el("a", &[], vec![])])])]));
        assert!(!is(vec![el("button", &[], vec![el("button", &[], vec![])])]));
        assert!(!is(vec![el("form", &[], vec![el("div", &[], vec![el("form", &[], vec![])])])]));
        // What has rules of its own, or is not known, is built.
        for tag in ["table", "tr", "select", "option", "textarea", "pre", "svg", "math", "title", "script", "blink"] {
            assert!(!is(vec![el(tag, &[], vec![])]), "{tag}");
        }
        // An element that holds nothing holds nothing, a name is written in small letters once, and no text holds
        // what a browser drops.
        assert!(!is(vec![el("input", &[], vec![text("a")])]));
        assert!(!is(vec![el("div", &[("viewBox", "0 0 1 1")], vec![])]));
        assert!(!is(vec![el("div", &[("id", "a"), ("id", "b")], vec![])]));
        assert!(!is(vec![text("a\0b")]));
    }

    #[test]
    fn the_html_of_a_template_says_its_nodes() {
        let nodes = vec![
            el("p", &[("class", "a \"b\" & c"), ("hidden", "")], vec![text("1 < 2 & 3\r\n"), el("br", &[], vec![])]),
            Node::Anchor,
        ];
        let mut out = String::new();
        html(&nodes, &mut out);
        assert_eq!(out, "<p class=\"a &quot;b&quot; &amp; c\" hidden>1 &lt; 2 &amp; 3&#13;\n<br></p><!>");
        let mut out = String::new();
        built(&nodes, &mut out);
        assert_eq!(
            out,
            "[\"p\",[\"class\",\"a \\\"b\\\" & c\",\"hidden\",\"\"],\"1 \\u003c 2 & 3\\r\\n\",[\"br\",[]]],0"
        );
    }

    #[test]
    fn a_text_of_nothing_is_no_node() {
        // No view is read to a text of nothing, and the program the checker made may still hold one: HTML has no
        // such node, so the nodes after it would be found one place off.
        let app = "export shared count = 0\n";
        let view =
            "<skelpy setup screen home>\n</skelpy>\n\n<template>\n  <main><b>jars</b> {count}</main>\n</template>\n";
        let mut tree = MapTree::default();
        for (path, text) in
            [("sky.json", r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#), ("app.sky", app)]
        {
            tree.files.insert(path.to_string(), text.to_string());
        }
        tree.files.insert("Page.skyview".to_string(), view.to_string());
        let prog = resolve_program(&read_source(app), &tree, "app.sky", false).0.expect("the program compiles");
        let page = prog.screen("Page").expect("the screen");
        let written =
            screen(&prog, page, From::Sources("./runtime")).map(|module| module.text).expect("it is compiled");
        assert!(written.contains("T('<main><b>jars</b> </main>')"), "{written}");
        let mut with = page.clone();
        let UiKind::El(main) = &mut with.ui[0].kind else { panic!("the root of the template") };
        for at in [0, 2] {
            main.children.insert(at, Ui { span: main.children[0].span.clone(), kind: UiKind::Text(Vec::new()) });
        }
        let again = screen(&prog, &with, From::Sources("./runtime")).map(|module| module.text).expect("it is compiled");
        assert_eq!(again, written);
    }

    #[test]
    fn each_node_is_found_from_the_one_found_before_it() {
        let path = |path: &[usize], held: &str| (path.to_vec(), held.to_string());
        // One node at the top is the copy itself.
        let mut found = vec![path(&[0], "n0"), path(&[0, 2, 1], "n1"), path(&[0, 0], "n2"), path(&[0, 2], "n3")];
        assert_eq!(
            locate(&mut found, true, "t4"),
            "n0=t4.cloneNode(true),n2=n0.firstChild,n3=n2.nextSibling.nextSibling,n1=n3.firstChild.nextSibling"
        );
        // Several are found in the copy, and the element that holds a node is found for it.
        let mut found = vec![path(&[0], "n0"), path(&[2], "n1"), path(&[1, 0], "n2")];
        assert_eq!(
            locate(&mut found, false, "t0"),
            "r=t0.cloneNode(true),n0=r.firstChild,n3=n0.nextSibling,n2=n3.firstChild,n1=n3.nextSibling"
        );
    }
}
