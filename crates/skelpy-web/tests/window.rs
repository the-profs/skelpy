//! The window against a world of the runtime, as a browser holds it: what the world sends is read, the screen drawn to
//! a page kept here as the JavaScript of the page keeps it, a person's gestures given to the window, and its messages
//! given to the world, as the server gives them.

use skelpy_core::check::program::Program;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, Outcome, World};
use skelpy_web::Window;
use skelpy_web::ops::{self, Op};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

fn program(example: &str, entry: &str) -> Arc<Program> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(example);
    let source = std::fs::read_to_string(dir.join(entry)).expect("the example");
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(dir);
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, entry, false).0.expect("it compiles");
    Arc::new(prog)
}

// A node of the page: an element with its tag, attributes, and children, or a text.
#[derive(Default, Debug)]
struct Node {
    tag: String,
    text: Option<String>,
    attrs: Vec<(String, String)>,
    children: Vec<u32>,
    value: String,
    invalid: String,
}

// The page as the JavaScript keeps it, and what the window asked of it besides.
#[derive(Default)]
struct Page {
    nodes: HashMap<u32, Node>,
    sent: Vec<Value>,
    focused: Option<u32>,
    says: String,
    paint: bool,
    logs: Vec<String>,
    // The attributes the window set or took away, in order, each with its element.
    said: Vec<(u32, String)>,
    // The controls the window told what they hold, in order, each with what.
    told: Vec<(u32, String)>,
    // What the window said of itself beside what it draws, each time it did: that its link is slow, that it came to
    // another place, that it looks at what it shows, and its note.
    beside: Vec<(bool, bool, bool, String)>,
}

impl Page {
    fn new() -> Page {
        let mut page = Page::default();
        page.nodes.insert(0, Node { tag: "div".into(), ..Node::default() });
        page
    }

    fn apply(&mut self, bytes: &[u8]) {
        for op in ops::read(bytes).expect("operations the page reads") {
            match op {
                Op::Element(id, _, tag) => {
                    self.nodes.insert(id, Node { tag, ..Node::default() });
                }
                Op::Widget(id, _, _) => {
                    self.nodes.insert(id, Node { tag: "widget".into(), ..Node::default() });
                }
                Op::Text(id) => {
                    self.nodes.insert(id, Node { text: Some(String::new()), ..Node::default() });
                }
                Op::Data(id, text) => self.nodes.get_mut(&id).expect("a text").text = Some(text),
                Op::SetAttr(id, name, value) => {
                    self.said.push((id, name.clone()));
                    let attrs = &mut self.nodes.get_mut(&id).expect("an element").attrs;
                    match attrs.iter_mut().find(|(held, _)| *held == name) {
                        Some(slot) => slot.1 = value,
                        None => attrs.push((name, value)),
                    }
                }
                Op::RemoveAttr(id, name) => {
                    self.said.push((id, name.clone()));
                    self.nodes.get_mut(&id).expect("an element").attrs.retain(|(held, _)| *held != name);
                }
                Op::Children(parent, ids) => {
                    for id in &ids {
                        assert!(self.nodes.contains_key(id), "a child the page holds: {id}");
                    }
                    self.nodes.get_mut(&parent).expect("a parent").children = ids;
                }
                Op::Model(id, text) => {
                    self.told.push((id, text.clone()));
                    self.nodes.get_mut(&id).expect("an input").value = text;
                }
                Op::Release(id) => {
                    self.nodes.remove(&id).expect("a node released once");
                }
                Op::Focus(id) | Op::Report(id) => self.focused = Some(id),
                Op::Says(says) => self.says = says,
                Op::Send(bytes) => self.sent.push(codec::decode(&bytes).expect("a message")),
                Op::Paint => self.paint = true,
                Op::Painted(slow, arrived, audits, note) => self.beside.push((slow, arrived, audits, note)),
                Op::Invalid(id, said) => self.nodes.get_mut(&id).expect("an input").invalid = said,
                Op::Log(level, line) => self.logs.push(format!("{level}: {line}")),
                _ => {}
            }
        }
    }

    // The page as markup, which a test reads.
    fn html(&self, id: u32) -> String {
        let node = &self.nodes[&id];
        if let Some(text) = &node.text {
            return text.clone();
        }
        let mut attrs = String::new();
        for (name, value) in &node.attrs {
            let _ = write!(attrs, " {name}=\"{value}\"");
        }
        let inner: String = node.children.iter().map(|child| self.html(*child)).collect();
        format!("<{}{attrs}>{inner}</{}>", node.tag, node.tag)
    }

    // The first element of a tag, in the order of the document.
    fn find(&self, tag: &str) -> u32 {
        self.find_in(0, tag).unwrap_or_else(|| panic!("a <{tag}>"))
    }

    fn find_in(&self, id: u32, tag: &str) -> Option<u32> {
        let node = &self.nodes[&id];
        if node.tag == tag && id != 0 {
            return Some(id);
        }
        node.children.iter().find_map(|child| self.find_in(*child, tag))
    }

    // Every element of a tag, in the order of the document.
    fn all(&self, tag: &str) -> Vec<u32> {
        let mut found = Vec::new();
        let mut stack = vec![0];
        while let Some(id) = stack.pop() {
            if self.nodes[&id].tag == tag && id != 0 {
                found.push(id);
            }
            stack.extend(self.nodes[&id].children.iter().rev());
        }
        found
    }

    // All the page holds, node by node: what a paint that changes nothing leaves as it is.
    fn state(&self) -> String {
        let mut ids: Vec<&u32> = self.nodes.keys().collect();
        ids.sort();
        ids.into_iter().fold(String::new(), |mut out, id| {
            let _ = writeln!(out, "{id}: {:?}", self.nodes[id]);
            out
        })
    }

    // Every node the page holds is in its tree once, and nothing else is.
    fn whole(&self) {
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![0];
        while let Some(id) = stack.pop() {
            assert!(seen.insert(id), "{id} is in the tree once");
            stack.extend(&self.nodes[&id].children);
        }
        assert_eq!(seen.len(), self.nodes.len(), "the page holds only its tree");
    }
}

// A window, its page, and the world it talks to, as a browser and a server.
struct Browser {
    world: World,
    window: Window,
    page: Page,
    session: String,
    // Whether each time the window settles the page is compared with what a paint that draws every part again makes
    // of it. That paint also says anew the mistakes of the screen, so a test of those does without it.
    proving: bool,
    // How many parts the paints drew when a test last asked, and how many of them the paints that draw every part;
    // and the same of the rows the paints went through.
    seen: u64,
    whole: u64,
    walked: (u64, u64),
}

impl Browser {
    fn open(prog: Arc<Program>) -> Browser {
        let mut world = World::new(prog, Ids::Seeded(5));
        world.logs.echo = false;
        let mut browser = Browser {
            world,
            window: Window::new(&[], "seed"),
            page: Page::new(),
            session: "w".into(),
            proving: true,
            seen: 0,
            whole: 0,
            walked: (0, 0),
        };
        browser.world.session("w", None);
        browser.window.opened("/", &[], &["en".into()]);
        browser.settle();
        let snapshot = browser.world.snapshot("w", true).expect("a snapshot");
        browser.receive(&snapshot);
        browser
    }

    fn receive(&mut self, message: &Value) {
        self.window.receive(&codec::encode(message).expect("bytes"));
        self.settle();
    }

    // What the window asked done, done: the page changed, a paint asked for drawn, and what it sent given to the
    // world, whose answers it is given in turn.
    fn settle(&mut self) {
        for _ in 0..20 {
            let bytes = self.window.take_ops();
            self.page.apply(&bytes);
            if std::mem::take(&mut self.page.paint) {
                self.window.paint();
                self.page.apply(&self.window.take_ops());
                self.prove();
                continue;
            }
            let sent = std::mem::take(&mut self.page.sent);
            if sent.is_empty() {
                self.page.whole();
                self.prove();
                return;
            }
            for message in sent {
                self.serve(&message);
            }
        }
        panic!("the window settles");
    }

    // A part a paint took as it stood is the part a paint would draw: one that draws every part again changes nothing
    // of the page, and tells no control what it holds.
    fn prove(&mut self) {
        if !self.proving {
            return;
        }
        let (before, sent, paint) = (self.page.state(), self.page.sent.len(), self.page.paint);
        let (remembered, told, drew) = (self.window.remembered(), self.page.told.len(), self.window.drew());
        let walked = self.window.walked();
        self.window.paint_whole();
        self.whole += self.window.drew() - drew;
        self.walked.1 += self.window.walked() - walked;
        self.page.apply(&self.window.take_ops());
        assert_eq!(self.page.state(), before, "a paint that takes no part as it stood changes nothing");
        assert!(self.page.sent.len() == sent && self.page.paint == paint, "and asks for nothing");
        assert_eq!(self.page.told[told..], [], "nor tells a control what it holds");
        // Nor what the paint after goes by, so a paint after one that took rows as they stood is as right as it.
        assert_eq!(self.window.remembered(), remembered, "what a paint remembers is what a whole paint does");
    }

    fn serve(&mut self, message: &Value) {
        let text = |name: &str| match message.field(name) {
            Some(Value::Text(text)) => text.to_string(),
            _ => String::new(),
        };
        let session = self.session.clone();
        match text("k").as_str() {
            "call" => {
                let args: Vec<Value> =
                    message.field("args").map(|args| args.items().iter().cloned().collect()).unwrap();
                let outcome = self.world.call(&text("name"), &session, args, None);
                let id = ("id", Value::text(text("id")));
                let answer = skelpy_core::log::event::record(match &outcome {
                    Outcome::Failed(failure) => {
                        vec![("k", Value::text("fail")), id, ("failure", Value::text(failure.as_str()))]
                    }
                    Outcome::Rejected(reject) => {
                        vec![("k", Value::text("fail")), id, ("reject", Value::text(reject.as_str()))]
                    }
                    Outcome::Done(_) | Outcome::Waiting => vec![("k", Value::text("ok")), id],
                });
                let patch = self.world.snapshot(&session, false).expect("a patch");
                self.window.receive(&codec::encode(&patch).unwrap());
                self.window.receive(&codec::encode(&answer).unwrap());
            }
            "assign" => {
                let value = message.field("value").cloned().unwrap_or(Value::None);
                self.world.set_local(&session, &text("name"), value);
                let patch = self.world.snapshot(&session, false).expect("a patch");
                self.window.receive(&codec::encode(&patch).unwrap());
            }
            _ => {}
        }
    }

    fn html(&self) -> String {
        self.page.html(0)
    }

    // What the window remembers beside its nodes: each row with the part it is drawn in, the parts that said a
    // mistake, and how many things are read.
    fn kept(&self) -> String {
        let remembered = self.window.remembered();
        remembered[remembered.rfind("rows [").expect("the rows")..].to_string()
    }

    // How many parts the paints drew since a test last asked, but for the paints that draw every part.
    fn drew(&mut self) -> u64 {
        let now = self.window.drew() - self.whole;
        now - std::mem::replace(&mut self.seen, now)
    }

    // How many rows the paints went through since a test last asked, but for the paints that draw every part.
    fn walked(&mut self) -> u64 {
        let now = self.window.walked() - self.walked.1;
        now - std::mem::replace(&mut self.walked.0, now)
    }

    fn typed(&mut self, id: u32, text: &str) {
        self.page.nodes.get_mut(&id).unwrap().value = text.to_string();
        self.window.model(id, text);
        self.window.fire(id, "input");
        self.settle();
    }

    fn fire(&mut self, id: u32, event: &str) -> bool {
        let handled = self.window.fire(id, event);
        self.settle();
        handled
    }
}

#[test]
fn a_form_previews_a_pure_and_is_cleared_when_its_call_commits() {
    let mut browser = Browser::open(program("signup", "signup.sky"));
    let html = browser.html();
    assert!(html.contains("<p>0 joined</p>"), "{html}");
    assert!(!html.contains("An address has an @"), "{html}");
    // An attribute of ARIA says `false`.
    assert!(html.contains("aria-invalid=\"false\""), "{html}");
    let input = browser.page.find("input");
    browser.page.focused = Some(input);
    // `has_at` runs in the window: the hint shows as the address is typed, before anything is called.
    browser.typed(input, "anna");
    let html = browser.html();
    assert!(html.contains("An address has an @"), "{html}");
    assert!(html.contains("aria-invalid=\"true\""), "{html}");
    // Enter does nothing while `when` does not hold, but the page does nothing of its own either.
    assert!(browser.fire(input, "enter"));
    assert!(browser.html().contains("<p>0 joined</p>"));
    browser.typed(input, "anna@example.com");
    let html = browser.html();
    assert!(!html.contains("An address has an @"), "{html}");
    assert!(html.contains("aria-invalid=\"false\""), "{html}");
    assert!(browser.fire(input, "enter"));
    let html = browser.html();
    assert!(html.contains("<p>1 joined</p>"), "{html}");
    // The form's call committed: its input is emptied, even with the focus.
    assert_eq!(browser.page.nodes[&input].value, "");
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

#[test]
fn a_flow_keeps_its_rows_by_their_keys_and_a_dialog_comes_and_goes() {
    let prog = program("notes", "notes.sky");
    let mut browser = Browser::open(prog);
    for n in [3, 1, 2] {
        assert!(
            browser
                .world
                .operator_call("write", vec![Value::Int(n), Value::text(format!("body {n}"))], None, None, None)
                .ok()
        );
    }
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    let html = browser.html();
    let first = html.find("note 1: body 1").expect("note 1");
    let third = html.find("note 3: body 3").expect("note 3");
    assert!(first < third, "{html}");
    // A row is the same element after another comes before it.
    let p_of_one = browser.page.find("p");
    assert!(browser.world.operator_call("write", vec![Value::Int(0), Value::text("body 0")], None, None, None).ok());
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    assert!(browser.page.nodes.contains_key(&p_of_one), "the row of note 1 is kept");
    assert!(browser.html().contains("note 0: body 0"));
    // The dialog is drawn when `about` is set, and taken away when it is set back.
    let button = browser.page.find("button");
    assert!(browser.fire(button, "click"));
    assert!(browser.html().contains("<dialog"), "{}", browser.html());
    let dialog = browser.page.find("dialog");
    browser.window.fire(dialog, "cancel");
    browser.settle();
    assert!(!browser.html().contains("<dialog"), "{}", browser.html());
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

// An expression a window was sent, read and written again: the body of a pure says where it is written, which no
// other does, and is written as one.
fn written_again(sent: &Value) -> Value {
    let read = skelpy_core::wire::expr_of(sent);
    if sent.field("line").is_some() || sent.field("file").is_some() {
        skelpy_core::wire::body_value(&read)
    } else {
        skelpy_core::wire::expr_value(&read)
    }
}

// Every expression a screen holds, as the server sends it: the holes of its texts and attributes, its conditions, its
// lists and their keys, its actions with their arguments, and its own values; and the body of each pure.
fn expressions(node: &Value, out: &mut Vec<Value>) {
    match node {
        Value::Rec(rec) => {
            for (name, value) in rec.iter() {
                if matches!(&**name, "e" | "cond" | "source" | "key" | "when" | "expr" | "init" | "body" | "subject")
                    && matches!(value, Value::Rec(_))
                {
                    out.push(value.clone());
                } else if &**name == "args"
                    && matches!(rec.get("k"), Some(Value::Text(k)) if matches!(&**k, "call" | "go"))
                {
                    out.extend(value.items().iter().cloned());
                } else {
                    expressions(value, out);
                }
            }
        }
        Value::List(items) => {
            for item in items.iter() {
                expressions(item, out);
            }
        }
        _ => {}
    }
}

#[test]
fn every_expression_of_the_screens_reads_back_as_it_was_sent() {
    let mut seen = 0;
    for (folder, entry) in [
        ("examples/bistro", "bistro.sky"),
        ("examples/life", "life.sky"),
        ("examples/notes", "notes.sky"),
        ("examples/register", "register.sky"),
        ("examples/rooms", "rooms.sky"),
        ("examples/signup", "signup.sky"),
        ("examples/stock", "stock.sky"),
        ("projects/booking", "booking.sky"),
        ("projects/courses", "courses.sky"),
        ("projects/teams", "teams.sky"),
    ] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(folder);
        let source = skelpy_core::syntax::lexer::read_source(&std::fs::read_to_string(dir.join(entry)).unwrap());
        let tree = skelpy_runtime::disk::DiskTree::new(dir);
        let prog = Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, entry, false).0.unwrap());
        let world = World::new(prog.clone(), Ids::Seeded(1));
        let mut names: Vec<&str> = prog.screens.keys().collect();
        names.sort_unstable();
        for name in names {
            let mut found = Vec::new();
            expressions(&world.screen_payload(name), &mut found);
            for sent in found {
                seen += 1;
                assert_eq!(written_again(&sent), sent, "{folder}, {name}");
            }
        }
    }
    assert!(seen > 100, "{seen} expressions");
}

// A program written to a folder of its own, its files given, and compiled as a server reads it.
fn written(name: &str, files: &[(&str, &str)]) -> Arc<Program> {
    let dir = std::env::temp_dir().join(format!("skelpy-web-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let manifest = ("sky.json", r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#);
    for (file, text) in std::iter::once(&manifest).chain(files) {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let source = skelpy_core::syntax::lexer::read_source(&std::fs::read_to_string(dir.join("app.sky")).unwrap());
    let tree = skelpy_runtime::disk::DiskTree::new(dir.clone());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let _ = std::fs::remove_dir_all(&dir);
    Arc::new(prog)
}

#[test]
fn an_instance_keeps_its_own_values_wherever_another_stands_at_the_same_place_of_its_parent() {
    let prog = written(
        "owns",
        &[
            ("app.sky", "export shared n = 0\n"),
            (
                "Page.skyview",
                "<skelpy setup screen home>\n  import ui.Toggle\n</skelpy>\n\n<template>\n  <main>\n    <section><Toggle /></section>\n    <aside><Toggle /></aside>\n  </main>\n</template>\n",
            ),
            (
                "ui/Toggle.skyview",
                "<skelpy setup>\n  own open = false\n</skelpy>\n\n<template>\n  <button type=\"button\" :data-open=\"open\" @click=\"open = not open\">toggle</button>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    let html = browser.html();
    // A `Bool` that is false takes the attribute away, and one that is true sets it.
    assert!(!html.contains("data-open"), "{html}");
    let first = browser.page.find("button");
    browser.fire(first, "click");
    let html = browser.html();
    assert!(html.contains("<section><button type=\"button\" data-open=\"\">"), "{html}");
    assert!(html.contains("<aside><button type=\"button\">"), "{html}");
}

#[test]
fn an_instance_in_each_row_keeps_its_own_values() {
    let prog = written(
        "rows",
        &[
            (
                "app.sky",
                "record Item {\n  id: Id\n  n: Int\n}\nview Line(Item) {\n  allow anyone\n  id\n  n\n}\nshared items: List[Item] = []\nexport flow all(items) as Line limit 10 sort n\nexport effect add(n: Int) {\n  allow anyone\n  let id = Id.new()\n  items[id] <- Item { id: id, n: n }\n}\n",
            ),
            (
                "Page.skyview",
                "<skelpy setup screen home>\n  import app { all }\n  import ui.Toggle\n</skelpy>\n\n<template>\n  <ul>\n    <li s-for=\"r in all key r.id\"><Toggle /></li>\n  </ul>\n</template>\n",
            ),
            (
                "ui/Toggle.skyview",
                "<skelpy setup>\n  own open = false\n</skelpy>\n\n<template>\n  <button type=\"button\" :data-open=\"open\" @click=\"open = not open\">toggle</button>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    for n in [1, 2] {
        assert!(browser.world.call("add", "w", vec![Value::Int(n)], None).ok());
    }
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    let first = browser.page.find("button");
    browser.fire(first, "click");
    let html = browser.html();
    assert_eq!(html.matches("<button").count(), 2, "{html}");
    assert_eq!(html.matches("data-open").count(), 1, "the row clicked alone is open: {html}");
}

// A button that reads the value of an input which holds no number does nothing, wherever it stands, and the input takes
// the focus; one that does not read it, or sets it, acts.
#[test]
fn a_button_does_not_send_the_value_an_input_held_before_what_is_wrong_in_it() {
    let prog = written(
        "wrong",
        &[
            (
                "app.sky",
                "export shared n = 0\nexport effect set(to: Int) {\n  allow anyone\n  n <- to\n}\nexport effect more() {\n  allow anyone\n  n <- n + 100\n}\n",
            ),
            (
                "Page.skyview",
                "<skelpy setup screen home>\n  import app\n  local many = 1\n</skelpy>\n\n<template>\n  <main>\n    <input aria-label=\"many\" s-model=\"many\" />\n    <button type=\"button\" @click=\"app.set(many)\">set</button>\n    <a href=\"#more\" @click=\"app.more()\">more</a>\n    <b><button type=\"button\" @click=\"many = 7\">seven</button></b>\n    <p>{app.n}</p>\n  </main>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    let (input, set) = (browser.page.find("input"), browser.page.find("button"));
    browser.typed(input, "two");
    browser.fire(set, "click");
    assert!(browser.html().contains("<p>0</p>"), "{}", browser.html());
    let more = browser.page.find("a");
    browser.fire(more, "click");
    assert!(browser.html().contains("<p>100</p>"), "{}", browser.html());
    let seven = browser.page.find_in(browser.page.find("b"), "button").expect("the button of seven");
    browser.fire(seven, "click");
    browser.fire(set, "click");
    assert!(browser.html().contains("<p>7</p>"), "{}", browser.html());
}

// A `match`, a `?` of a pure, and what takes the place of nothing are worked out by the window from what it was sent,
// each expression read back as it was sent.
#[test]
fn a_window_works_out_a_match_and_a_question_mark_as_the_server_does() {
    let prog = written(
        "match",
        &[
            (
                "app.sky",
                "export enum State {\n  Open\n  Paid\n  Late\n}\nexport shared state: State = Open\nexport shared last: Result[Int, State] = err(Late)\nexport shared limit: Option[Int] = none\npure room(n: Int, most: Option[Int]) -> Option[Int] {\n  some(most? - n)\n}\nexport pure left(n: Int, most: Option[Int]) -> Text {\n  match room(n, most) {\n    some(0) -> \"full\"\n    some(k) if k < 0 -> \"over\"\n    some(k) -> \"{k} left\"\n    none -> \"no limit\"\n  }\n}\nexport effect turn(to: State, most: Int) {\n  allow anyone\n  state <- to\n  last <- if to is Paid { ok(most) } else { err(to) }\n  limit <- some(most)\n}\n",
            ),
            (
                "Page.skyview",
                "<skelpy setup screen home>\n  import app { State, last, left, limit, state }\n  local n = 3\n</skelpy>\n\n<template>\n  <main>\n    <p>{match state { Open -> \"open\", Paid | Late -> \"closed\" }}</p>\n    <b>{match (state, last) { (Paid, ok(k)) -> \"paid {k}\", (_, err(Late)) -> \"late\", (s, _) -> \"other\" }}</b>\n    <i>{preview left(n, limit)}</i>\n    <u>{limit.default(n)}</u>\n    <em s-if=\"last is ok(k)\">{k}</em>\n  </main>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    let mut found = Vec::new();
    expressions(&browser.world.screen_payload("Page"), &mut found);
    assert!(found.len() >= 5, "{}", found.len());
    for sent in found {
        assert_eq!(written_again(&sent), sent);
    }
    let html = browser.html();
    for part in ["<p>open</p>", "<b>late</b>", "<i>no limit</i>", "<u>3</u>"] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert!(!html.contains("<em>"), "{html}");
    for (to, most, parts) in [
        ("Paid", 3, ["<p>closed</p>", "<b>paid 3</b>", "<i>full</i>", "<u>3</u>", "<em>3</em>"]),
        ("Paid", 5, ["<p>closed</p>", "<b>paid 5</b>", "<i>2 left</i>", "<u>5</u>", "<em>5</em>"]),
        ("Open", 1, ["<p>open</p>", "<b>other</b>", "<i>over</i>", "<u>1</u>", "</main>"]),
    ] {
        let tag = Value::Tag(to.into());
        assert!(browser.world.call("turn", "w", vec![tag, Value::Int(most)], None).ok());
        let patch = browser.world.snapshot("w", false).expect("a patch");
        browser.receive(&patch);
        let html = browser.html();
        for part in parts {
            assert!(html.contains(part), "{part}: {html}");
        }
    }
}

// The window makes a record as the server does, one written in a view and one that a pure gives, and a value given to a
// component is of the kind its `props` say.
// A text and a list have methods of one name, `take`, and the window knows of which each is as the server does.
#[test]
fn a_window_asks_a_text_what_the_server_does() {
    let page = r#"<skelpy setup screen home>
  import app { level }
  local typed = "Cave 09"
</skelpy>

<template>
  <main title="{typed.replace(r'\d', '#')}">
    <input aria-label="name" s-model="typed" />
    <p>{typed.take(4)}|{typed.skip(5)}|{typed.skip(1).take(2)}|{typed.split(" ").take(1).join("")}</p>
    <b>{typed.find_all(r"\w+").map(|word| word.take(1)).join(", ")}</b>
    <i>{typed.replace_by(r"\d+", |n| "<{n}>")}</i>
    <u>{preview level(typed)}</u>
    <em s-if="typed.matches(r'(?i)[a-z ]+')">no number</em>
  </main>
</template>
"#;
    let app = "export pure level(name: Text) -> Int {\n  match name {\n    r\"\\d+\" -> 0\n    _ -> Int.parse(name.find(r\"0*(\\d+)$\").default(\"0\")).default(0)\n  }\n}\n";
    let mut browser = Browser::open(written("texts", &[("app.sky", app), ("Page.skyview", page)]));
    let shown = |html: &str, parts: &[&str]| {
        for part in parts {
            assert!(html.contains(part), "{part}: {html}");
        }
    };
    shown(
        &browser.html(),
        &["title=\"Cave ##\"", "<p>Cave|09|av|Cave</p>", "<b>C, 0</b>", "<i>Cave <09></i>", "<u>9</u>"],
    );
    assert!(!browser.html().contains("<em>"), "{}", browser.html());
    let input = browser.page.find("input");
    browser.typed(input, "Deep sea");
    shown(&browser.html(), &["<p>Deep|sea|ee|Deep</p>", "<b>D, s</b>", "<u>0</u>", "<em>no number</em>"]);
}

#[test]
fn a_window_makes_records_and_gives_a_component_values_of_its_kinds() {
    let prog = written(
        "made",
        &[
            (
                "app.sky",
                "export record Fig {\n  n: Int\n}\nexport interface Shape {\n  pure area(self) -> Int\n}\nimplement Shape for Fig {\n  pure area(self) -> Int { self.n * self.n }\n}\nexport pure grown(one: Fig) -> Fig { Fig { n: one.n + 1 } }\nexport pure total[T: Shape](all: List[T]) -> Int { all.sum(|one| one.area()) }\n",
            ),
            (
                "Page.skyview",
                "<skelpy setup screen home>\n  import app { Fig, Shape, grown, total }\n  import ui.Rate\n  own f = Fig { n: 4 }\n</skelpy>\n\n<template>\n  <main>\n    <p>{Fig { n: 2 }.area()}</p>\n    <b>{grown(f).n}</b>\n    <i>{total([f, Fig { n: 3 }, grown(f)])}</i>\n    <button type=\"button\" @click=\"f = grown(f)\">grow</button>\n    <Rate :rate=\"3\" :most=\"1\" :all=\"[]\" />\n  </main>\n</template>\n",
            ),
            (
                "ui/Rate.skyview",
                "<skelpy setup>\n  props(rate: Float, most: Option[Int], all: List[Int])\n</skelpy>\n\n<template>\n  <u>{rate / 2} {most.default(0)} {all.length()}</u>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    let html = browser.html();
    for part in ["<p>4</p>", "<b>5</b>", "<i>50</i>", "<u>1.5 1 0</u>"] {
        assert!(html.contains(part), "{part}: {html}");
    }
    let grow = browser.page.find("button");
    browser.fire(grow, "click");
    let html = browser.html();
    for part in ["<p>4</p>", "<b>6</b>", "<i>70</i>"] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert_eq!(browser.page.logs, Vec::<String>::new());
}

// A record whose kind has changed is made at the version the program says, in a window as on the server: one made at
// the first would be read by the server as a row of before the change, and be given the change again.
#[test]
fn a_window_makes_a_record_at_the_version_its_program_says() {
    let prog = written(
        "versions",
        &[
            (
                "app.sky",
                "export record Crate {\n  size: Int\n  weight: Int\n}\n\nmigrate Crate 1 -> 2 (size: Int) { Crate { size: size, weight: 0 } }\n\nexport shared last = Crate { size: 0, weight: 1 }\n\nexport effect keep(crate: Crate) {\n  allow anyone\n  last <- crate\n}\n\nexport pure packed(size: Int) -> Crate { Crate { size: size, weight: 9 } }\n\nexport pure empty() -> Crate { Crate { size: 0, weight: 1 } }\n",
            ),
            (
                "Page.skyview",
                "<skelpy setup screen home>\n  import app { Crate, empty, keep, last, packed }\n  own made = Crate { size: 4, weight: 5 }\n</skelpy>\n\n<template>\n  <main>\n    <p>{last.size} {last.weight}</p>\n    <button type=\"button\" @click=\"keep(made)\">keep</button>\n    <button type=\"button\" @click=\"keep(Crate { size: 6, weight: 7 })\">write</button>\n    <button type=\"button\" @click=\"keep(packed(8))\">pack</button>\n    <b s-if=\"last == made\">same</b>\n    <i s-if=\"last == packed(8)\">packed</i>\n    <u s-if=\"last == empty()\">empty</u>\n  </main>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    let mut buttons = browser.page.all("button");
    buttons.sort_unstable();
    assert_eq!(buttons.len(), 3);
    // What a pure that takes nothing makes is worked out once, before the screen is drawn.
    assert!(browser.html().contains("<p>0 1</p>") && browser.html().contains("<u>empty</u>"), "{}", browser.html());
    // One the screen holds, one an event writes, and one a pure makes: each is kept as it was made.
    for (button, kept, same) in
        [(0, "<p>4 5</p>", Some("<b>same</b>")), (1, "<p>6 7</p>", None), (2, "<p>8 9</p>", Some("<i>packed</i>"))]
    {
        browser.fire(buttons[button], "click");
        let html = browser.html();
        assert!(html.contains(kept), "{kept}: {html}");
        assert_eq!(html.contains("<b>same</b>"), same == Some("<b>same</b>"), "{html}");
        assert_eq!(html.contains("<i>packed</i>"), same == Some("<i>packed</i>"), "{html}");
    }
    assert_eq!(browser.page.logs, Vec::<String>::new());
}

// What a widget gives is made in the window, from JSON: a record of it is at the version the program says too, so it is
// the same as one the server sent.
#[test]
fn a_record_a_widget_gives_is_at_the_version_its_program_says() {
    let prog = written(
        "widget",
        &[
            (
                "app.sky",
                "export record Crate {\n  size: Int\n  weight: Int\n}\n\nmigrate Crate 1 -> 2 (size: Int) { Crate { size: size, weight: 0 } }\n\nexport shared last = Crate { size: 4, weight: 5 }\n",
            ),
            ("picker.js", ""),
            (
                "Page.skyview",
                "<skelpy setup screen home>\n  import app { Crate, last }\n  import widget Picker from \"picker.js\" {\n    on pick(crate: Crate)\n  }\n  local same = false\n</skelpy>\n\n<template>\n  <main>\n    <Picker @pick=\"same = crate == last\" />\n    <p>{same}</p>\n  </main>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    for (given, same) in [(r#"[{"size":4,"weight":5}]"#, "true"), (r#"[{"size":4,"weight":6}]"#, "false")] {
        browser.window.widget_event(browser.page.find("widget"), "pick", given);
        browser.settle();
        assert!(browser.html().contains(&format!("<p>{same}</p>")), "{given}: {}", browser.html());
    }
    assert_eq!(browser.page.logs, Vec::<String>::new());
}

// What the condition of an `s-if` finds is read by its first branch, whatever else the screen names: a `derived` value,
// which takes its place wherever it is read, a function that calls what it is given the same, and the row and the value
// of a component around it.
#[test]
fn what_an_if_finds_is_drawn_beside_a_derived_value_and_after_a_function_of_the_same_names() {
    let prog = written(
        "found",
        &[
            (
                "app.sky",
                "export shared n = 1\nexport effect set(to: Int) {\n  allow anyone\n  if to < 0 { reject \"below zero\" }\n  n <- to\n}\n",
            ),
            (
                "Page.skyview",
                "<skelpy setup screen home>
  import app { n, set }
  import ui.Shown
  derived twice = n * 2
</skelpy>

<template>
  <main>
    <b s-if=\"[n, 5].find(|x| x > 3) is some(x)\">{x} of {twice}</b>
    <i s-else>none of {twice}</i>
    <u s-if=\"[1, 2].any(|x| x == n) and [twice].first() is some(x)\">{x} <s s-if=\"[x].find(|x| x > 3) is some(y)\">{y + x}</s></u>
    <em s-for=\"x in [twice, 7]\"><q s-if=\"[1].any(|y| y == n) and [x].first() is some(y)\">{y}</q></em>
    <Shown :of=\"twice\" />
    <button type=\"button\" s-if=\"[twice].first() is some(x)\" @click=\"set(x)\">double</button>
  </main>
</template>
",
            ),
            (
                "ui/Shown.skyview",
                "<skelpy setup>\n  props(of: Int)\n  derived more = of + 1\n</skelpy>\n\n<template>\n  <p s-if=\"[1].any(|x| x > 0) and [more].first() is some(x)\">{x} after {of}</p>\n</template>\n",
            ),
        ],
    );
    let mut browser = Browser::open(prog);
    let draws = |browser: &Browser, parts: &[&str]| {
        let html = browser.html();
        for part in parts {
            assert!(html.contains(part), "{part}: {html}");
        }
    };
    draws(&browser, &["<b>5 of 2</b>", "<u>2 </u>", "<em><q>2</q></em><em><q>7</q></em>", "<p>3 after 2</p>"]);
    let button = browser.page.find("button");
    browser.fire(button, "click");
    draws(&browser, &["<b>5 of 4</b>", "<u>4 <s>8</s></u>", "<em></em><em></em>", "<p>5 after 4</p>"]);
    browser.fire(button, "click");
    draws(&browser, &["<b>4 of 8</b>", "<p>9 after 8</p>"]);
}

// Each of 1,000 cells reads two values that go over 30,000 numbers, which a paint could not work out for each of them. A
// value is worked out again when something it reads is another, one of a component's for each use of it.
#[test]
fn a_value_that_many_places_read_is_worked_out_once() {
    let app = "export shared least = 0
export pure picked(from: List[Int], floor: Int) -> List[Int] { from.filter(|n| n % 3 == 0 and n >= floor) }
export effect raise(to: Int) {
  allow anyone
  if to > 9 { reject \"too high\" }
  least <- to
}
";
    let page = "<skelpy setup screen home>
  import app { least, picked, raise }
  import ui.Cell
  own by = 1
  derived thirds: List[Int] = picked(0..30000, least)
  derived largest = thirds.map(|n| n * by).sort_by(|n| -n)
  derived why = (if refusal raise is some(why) { why } else { \"fine\" }).upper()
  derived busy = [1, 2].map(|n| if pending raise { n } else { 0 }).sum()
</skelpy>

<template>
  <main>
    <b>{largest.length()} to {largest[0].default(0)}, {busy}, {why}</b>
    <s><Cell s-for=\"n in 0..1000\" :at=\"n\" :of=\"largest.take(2000)\" /></s>
    <i><Cell :at=\"0\" :of=\"thirds.map(|n| n + 5)\" /></i>
    <u><Cell :at=\"0\" :of=\"thirds.map(|n| n + 7)\" /></u>
    <button type=\"button\" @click=\"by = by + 1\">by</button>
    <nav><button type=\"button\" @click=\"raise(if least == 6 { 10 } else { 6 })\">least</button></nav>
  </main>
</template>
";
    let cell = "<skelpy setup>
  props(at: Int, of: List[Int])
  derived mine = of.skip(at).first().default(-1)
</skelpy>

<template>
  <em>{mine}</em>
</template>
";
    let prog = written("once", &[("app.sky", app), ("Page.skyview", page), ("ui/Cell.skyview", cell)]);
    let mut browser = Browser::open(prog);
    let draws = |browser: &Browser, parts: &[&str]| {
        assert_eq!(browser.page.logs, Vec::<String>::new());
        let html = browser.html();
        for part in parts {
            assert!(html.contains(part), "{part}: {}", html.chars().take(300).collect::<String>());
        }
    };
    draws(&browser, &["<b>10000 to 29997, 0, FINE</b>", "<s><em>29997</em><em>29994</em>", "<em>27000</em></s>"]);
    draws(&browser, &["<i><em>5</em></i>", "<u><em>7</em></u>"]);
    let by = browser.page.find("button");
    let least = browser.page.find_in(browser.page.find("nav"), "button").expect("a button");
    browser.fire(by, "click");
    draws(&browser, &["<b>10000 to 59994, 0, FINE</b>", "<s><em>59994</em><em>59988</em>", "<i><em>5</em></i>"]);
    // On its way, which no name says.
    browser.window.fire(least, "click");
    let ops = browser.window.take_ops();
    browser.page.apply(&ops);
    browser.window.paint();
    let ops = browser.window.take_ops();
    browser.page.apply(&ops);
    draws(&browser, &["<b>10000 to 59994, 3, FINE</b>"]);
    browser.settle();
    draws(&browser, &["<b>9998 to 59994, 0, FINE</b>", "<i><em>11</em></i>", "<u><em>13</em></u>"]);
    browser.fire(least, "click");
    draws(&browser, &["<b>9998 to 59994, 0, TOO HIGH</b>"]);
}

// Every name of a page is its own, also one that the program's file declares: a page or a component of a package is
// written without knowing them, and `app.limit` beside `limit` is the program's.
#[test]
fn a_name_of_a_page_is_none_of_the_program_s_file() {
    let app = "record Item { id: Id, tag: Text }
view Line(Item) { allow anyone  id tag }
shared items: List[Item] = []
export shared limit = 5
export shared line = 6
export shared mark = 7
export shared typing = 8
export shared twice = 9
export flow all(items) as Line limit 20
export effect add(t: Text) { allow anyone  let id = Id.new()  items[id] <- Item { id: id, tag: t } }
export effect on_close() { allow anyone  mark <- 70 }
";
    let page = "<skelpy setup screen home>
  import app
  import more
  import Card
  local limit = \"mine\"
  presence typing = false
</skelpy>
<template>
  <main>
    <p>{limit} {app.limit}, {typing} {app.typing} {presence.typing.count(|t| t)}</p>
    <p s-for=\"line in app.all key line.id\">{line.tag} {app.line}</p>
    <p s-if=\"app.all[0] is some(mark)\">{mark.tag} {app.mark}</p>
    <Card :limit=\"limit\" @close=\"limit = 'closed'\" />
    <input aria-label=\"limit\" s-model=\"limit\" />
    <a @click=\"more.reset(2)\" href=\"#\">reset</a>
  </main>
</template>
";
    let card = "<skelpy setup>
  import app
  props(limit: Text, on_close: Action)
  own mark = 1
  derived twice = mark * 2
</skelpy>
<template>
  <section>
    <i>{limit} {app.limit}, {mark} {app.mark}, {twice} {app.twice}</i>
    <button type=\"button\" @click=\"on_close()\">close</button>
    <b><button type=\"button\" @click=\"mark = mark + 1\">mark</button></b>
  </section>
</template>
";
    // An effect of a module sets what the page keeps, and its own `limit` is what it is given and worked out.
    let more = "export effect reset(limit: Int) {
  allow anyone
  let limit = limit * 2
  typing = limit > 3
  limit_said = limit
}
";
    let page =
        page.replace("  presence", "  local limit_said = 0\n  presence").replace("reset</a>", "{limit_said}</a>");
    let files = [("app.sky", app), ("more.sky", more), ("Page.skyview", &page), ("Card.skyview", card)];
    let mut browser = Browser::open(written("names", &files));
    let holds = |browser: &Browser, parts: &[&str]| {
        let html = browser.html();
        for part in parts {
            assert!(html.contains(part), "{part} in {html}");
        }
    };
    holds(&browser, &["<p>mine 5, false 8 0</p>", "<i>mine 5, 1 7, 2 9</i>"]);
    assert!(browser.world.call("add", "w", vec![Value::text("first")], None).ok());
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    holds(&browser, &["<p>first 6</p>", "<p>first 7</p>"]);
    let close = browser.page.find("button");
    browser.fire(close, "click");
    holds(&browser, &["<p>closed 5,", "<i>closed 5, 1 7,"]);
    let inner = browser.page.find("b");
    let mark = browser.page.find_in(inner, "button").expect("a button");
    browser.fire(mark, "click");
    holds(&browser, &["<i>closed 5, 2 7, 4 9</i>"]);
    let input = browser.page.find("input");
    browser.typed(input, "typed");
    holds(&browser, &["<p>typed 5,", "<i>typed 5,"]);
    let reset = browser.page.find("a");
    browser.fire(reset, "click");
    holds(&browser, &["<p>typed 5, true 8 0</p>", ">4</a>"]);
}

// The rows of a flow that takes arguments are read by a call wherever a page reads a value: those an `s-for` of the same
// arguments draws, those of the row they are read inside, and those of what an `s-if` found, the arguments of one flow
// read from the rows of another; and a total of them counts every row, past the limit.
#[test]
fn a_page_reads_the_rows_of_a_flow_by_its_arguments_in_any_value() {
    let app = "record Item { id: Id, tag: Text, of: Text }
view Line(Item) { allow anyone  id  tag  of }
shared items: List[Item] = []
export flow named(items, word: Text) as Line limit 2 where tag.contains(word) sort tag
export flow within(items, name: Text) as Line limit 5 where of == name sort tag
export effect add(tag: Text, of: Text) { allow anyone  let id = Id.new()  items[id] <- Item { id: id, tag: tag, of: of } }
";
    let page = "<skelpy setup screen home>
  import app { named, within }
  import Badge
  local q = \"\"
  derived shown = named(q).length()
</skelpy>
<template>
  <main>
    <input aria-label=\"search\" s-model=\"q\" />
    <p s-if=\"named(q).length() == 0\">nothing</p>
    <p s-else>{shown} of {named(q).count()}, {named(q).fold(\"\", |all, l| all + \"+\" + l.tag)}</p>
    <i s-for=\"line in named(q) key line.id\">{line.tag}:{within(line.tag).length()}</i>
    <u s-if=\"named('a').first() is some(one)\">{one.tag} has {within(one.tag).length()}<s s-for=\"in_it in within(one.tag) key in_it.id\">{in_it.tag}</s></u>
    <b s-if=\"named('a').first() is some(one) and within(one.tag).last() is some(last)\">last {last.tag} {within(last.tag).length()}</b>
    <Badge :of=\"q\" />
  </main>
</template>
";
    let badge = "<skelpy setup>
  import app { named }
  props(of: Text)
</skelpy>
<template>
  <em>{of}={named(of).sum(|l| l.tag.length())}</em>
</template>
";
    let files = [("app.sky", app), ("Page.skyview", page), ("Badge.skyview", badge)];
    let mut browser = Browser::open(written("by-arguments", &files));
    let holds = |browser: &Browser, parts: &[&str]| {
        let html = browser.html();
        for part in parts {
            assert!(html.contains(part), "{part} in {html}");
        }
    };
    holds(&browser, &["<p>nothing</p>", "<em>=0</em>"]);
    for (tag, of) in [("a", ""), ("ab", "a"), ("abc", "a"), ("b", "ab"), ("x", "abc")] {
        assert!(browser.world.call("add", "w", vec![Value::text(tag), Value::text(of)], None).ok());
    }
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    holds(&browser, &["<p>2 of 5, +a+ab</p>", "<i>a:2</i><i>ab:1</i>", "<u>a has 2<s>ab</s><s>abc</s></u>"]);
    holds(&browser, &["<b>last abc 1</b>", "<em>=8</em>"]);
    let input = browser.page.find("input");
    browser.typed(input, "b");
    holds(&browser, &["<p>2 of 3, +ab+abc</p>", "<i>ab:1</i><i>abc:1</i>", "<u>a has 2", "<em>b=6</em>"]);
    browser.typed(input, "z");
    holds(&browser, &["<p>nothing</p>", "<em>z=0</em>"]);
    // A row another person writes reaches what reads it.
    assert!(browser.world.call("add", "w", vec![Value::text("z"), Value::text("a")], None).ok());
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    holds(&browser, &["<p>1 of 1, +z</p>", "<i>z:0</i>", "<u>a has 3", "<b>last z 0</b>", "<em>z=1</em>"]);
    assert_eq!(browser.page.logs, Vec::<String>::new());
}

// Why a call was refused is said by the page that reads it, where it does, and else by the window itself, until the
// person does something else: what the program said, or a sentence in the program's language for the word a call fails
// with, which no person is shown. So is a page that cannot be opened.
#[test]
fn a_refusal_the_page_does_not_say_is_said_by_the_window() {
    let app = "shared taken = 0
export effect take(n: Int) {
  allow anyone
  if n > 2 { reject \"only two are left\" }
  taken <- taken + n
}
export effect close_all() { allow caller == operator  taken <- 0 }
export effect give(n: Int) { allow anyone  if n > taken { reject \"none to give\" }  taken <- taken - n }
";
    let page = "<skelpy setup screen home>
  import app { take, close_all, give }
  local n = 3
</skelpy>
<template>
  <main>
    <button @click=\"take(n)\">take</button>
    <button @click=\"close_all()\">close</button>
    <button @click=\"give(9)\">give</button>
    <p s-if=\"refusal give is some(why)\">not given: {why}</p>
    <input aria-label=\"n\" s-model=\"n\" />
  </main>
</template>
";
    let sky = "{ \"name\": \"Prese\", \"version\": \"0.1.0\", \"main\": \"app.sky\", \"language\": \"it\" }";
    let files = [("app.sky", app), ("Page.skyview", page), ("sky.json", sky)];
    let mut browser = Browser::open(written("says", &files));
    let mut buttons: Vec<u32> = browser.page.nodes.keys().copied().collect();
    buttons.retain(|id| browser.page.nodes[id].tag == "button");
    buttons.sort_unstable();
    let [take, close, give] = buttons[..] else { panic!("three buttons") };
    browser.fire(take, "click");
    assert_eq!(browser.page.says, "only two are left");
    browser.fire(close, "click");
    assert_eq!(browser.page.says, "Questa azione non è permessa.");
    // One the page says is not said twice, and what was said of the call before goes.
    browser.fire(give, "click");
    assert_eq!(browser.page.says, "");
    assert!(browser.html().contains("<p>not given: none to give</p>"), "{}", browser.html());
    // A call that commits says nothing.
    browser.fire(take, "click");
    let input = browser.page.find("input");
    browser.typed(input, "1");
    browser.fire(take, "click");
    assert_eq!(browser.page.says, "");
    browser.receive(&skelpy_core::log::event::record(vec![("k", Value::text("stays"))]));
    assert_eq!(browser.page.says, "Questa pagina non può essere aperta.");
    // What is typed and is no number is said at its input, which a call that reads it gives the focus.
    browser.typed(input, "tre");
    assert_eq!(browser.page.nodes[&input].invalid, "Questo valore non è valido.");
    browser.page.focused = None;
    browser.fire(take, "click");
    assert_eq!(browser.page.focused, Some(input));
    browser.typed(input, "2");
    assert_eq!(browser.page.nodes[&input].invalid, "");
}

// A form of many inputs is one record: each control is bound to a field of it, an amount and a choice of a row among
// them, and a choice not made yet is none. A page that changes a field leaves the others as they are.
#[test]
fn a_control_holds_a_field_of_a_record_an_amount_and_a_choice_that_may_be_none() {
    let app = "enum Rate { Low, High }
export record Draft { item: Text, price: Money[eur], rate: Option[Rate], of: Who }
export record Who { name: Text, age: Option[Int] }
export record Person { id: Id, name: Text }
shared people: List[Person] = []
export effect add(name: Text) { allow caller == operator  let id = Id.new()  people[id] <- Person { id: id, name: name } }
shared done: List[Draft] = []
export view Named(Person) { allow anyone  id  name }
export flow all(people) as Named sort name
export shared said = \"\"
export effect open(chosen: Option[Id], draft: Draft) locks people {
  allow anyone
  let some(who) = chosen else { reject \"choose who\" }
  let some(person) = people[who] else { reject \"no one\" }
  let rate = match draft.rate { some(Low) -> \"low\", some(High) -> \"high\", none -> \"-\" }
  said <- \"{person.name} {draft.item} {draft.price} {rate} {draft.of.name} {draft.of.age.default(0)}\"
}
";
    let page = "<skelpy setup screen home>
  import app { all, open, said, Draft, Who }
  local chosen: Option[Id] = none
  local draft = Draft { item: \"bike\", price: 5 eur, rate: none, of: Who { name: \"\", age: none } }
</skelpy>
<template>
  <main>
    <form s-form @submit=\"open(chosen, draft)\">
      <select aria-label=\"who\" s-model=\"chosen\">
        <option value=\"\">no one</option>
        <option s-for=\"one in all key one.id\" :value=\"one.id\">{one.name}</option>
      </select>
      <input aria-label=\"item\" s-model=\"draft.item\" />
      <input aria-label=\"price\" s-model=\"draft.price\" />
      <select aria-label=\"rate\" s-model=\"draft.rate\"><option value=\"\"></option><option>Low</option><option>High</option></select>
      <input aria-label=\"name\" s-model=\"draft.of.name\" />
      <input aria-label=\"age\" s-model=\"draft.of.age\" />
    </form>
    <p>{said}</p>
    <b>{draft.item} {draft.price} {draft.of.name}</b>
  </main>
</template>
";
    let mut browser = Browser::open(written("fields", &[("app.sky", app), ("Page.skyview", page)]));
    for name in ["Anna", "Bruno"] {
        assert!(browser.world.operator_call("add", vec![Value::text(name)], None, None, None).ok());
    }
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    let labelled = |browser: &Browser, label: &str| {
        let is_it = |node: &Node| node.attrs.iter().any(|(name, value)| name == "aria-label" && value == label);
        *browser.page.nodes.iter().find(|(_, node)| is_it(node)).unwrap_or_else(|| panic!("{label}")).0
    };
    let value = |browser: &Browser, label: &str| browser.page.nodes[&labelled(browser, label)].value.clone();
    let all = |browser: &Browser| ["who", "item", "price", "rate", "name", "age"].map(|label| value(browser, label));
    let start = ["", "bike", "0.05", "", "", ""].map(String::from);
    assert_eq!(all(&browser), start);
    let form = browser.page.find("form");
    // Nothing is chosen: the effect is what says so, and what was typed stays.
    let item = labelled(&browser, "item");
    browser.typed(item, "lamp");
    browser.fire(form, "submit");
    assert_eq!(browser.page.says, "choose who");
    assert_eq!(value(&browser, "item"), "lamp");
    // What is no amount of the currency is said at its input, and the call is not sent.
    let price = labelled(&browser, "price");
    for wrong in ["12,5", "1.234", "a lot", ""] {
        browser.typed(price, wrong);
        assert_eq!(browser.page.nodes[&price].invalid, "This value is not valid.", "{wrong}");
    }
    browser.typed(price, "12.5");
    assert_eq!(browser.page.nodes[&price].invalid, "");
    assert!(browser.html().contains("<b>lamp EUR 12.50 </b>"), "{}", browser.html());
    // A row is chosen by its id, as its option holds it.
    let html = browser.html();
    let bruno = html.split("value=\"").find(|part| part.ends_with("Bruno</option><") || part.contains(">Bruno<"));
    let id = bruno.and_then(|part| part.split('"').next()).expect("the option of Bruno").to_string();
    let who = labelled(&browser, "who");
    browser.typed(who, &id);
    for (label, text) in [("rate", "High"), ("name", "Rosa"), ("age", "41")] {
        let at = labelled(&browser, label);
        browser.typed(at, text);
    }
    browser.fire(form, "submit");
    assert!(browser.html().contains("<p>Bruno lamp EUR 12.50 high Rosa 41</p>"), "{}", browser.html());
    // The call committed, so each control is what it started as, and the record whole.
    assert_eq!(all(&browser), start);
    assert!(browser.html().contains("<b>bike EUR 0.05 </b>"), "{}", browser.html());
    // An effect gives the focus to the control of a field as the view writes it.
    let tell = [("k", "tell"), ("op", "focus"), ("arg", "draft.of.name")].map(|(name, said)| (name, Value::text(said)));
    browser.receive(&skelpy_core::log::event::record(tell.into()));
    assert_eq!(browser.page.focused, Some(labelled(&browser, "name")));
    // One that holds an Option and is emptied is none, and not a mistake.
    let age = labelled(&browser, "age");
    browser.typed(age, "x");
    assert_eq!(browser.page.nodes[&age].invalid, "This value is not valid.");
    browser.typed(age, "");
    assert_eq!(browser.page.nodes[&age].invalid, "");
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

// A list of things, each with a number it is sorted by and a label, which the rows of the tests below are drawn from.
const SHELF: &str = "record Item {
  id: Id
  n: Int
  label: Text
}
view Line(Item) {
  allow anyone
  id
  n
  label
}
shared items: List[Item] = []
export flow all(items) as Line limit 50 sort n
export effect add(n: Int, label: Text) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, n: n, label: label }
}
export effect rename(id: Id, label: Text) {
  allow anyone
  if label == \"no\" { reject \"not that\" }
  if items[id] is some(item) {
    items[id] <- Item { id: id, n: item.n, label: label }
  }
}
export effect place(id: Id, n: Int) {
  allow anyone
  if items[id] is some(item) {
    items[id] <- Item { id: id, n: n, label: item.label }
  }
}
export effect take(id: Id) {
  allow anyone
  drop items[id]
}
";

impl Browser {
    // What the operator's call of an effect changed, sent to the window.
    fn does(&mut self, effect: &str, args: Vec<Value>) {
        assert!(self.world.call(effect, "w", args, None).ok(), "{effect}");
        let patch = self.world.snapshot("w", false).expect("a patch");
        self.receive(&patch);
    }

    // The id of the item of a number.
    fn item(&self, n: i64) -> Value {
        let Some(Value::List(items)) = self.world.read("items") else { panic!("items") };
        let item = items.iter().find(|item| item.field("n") == Some(&Value::Int(n))).expect("the item");
        item.field("id").cloned().expect("its id")
    }

    // Makes the list hold these items, each a number and a label, and sends the window all that changed at once. An
    // item that is there with its label and its number is not written, so its row is the row it was; one whose number
    // is another is placed anew; one that is not there is added; and the rest are taken.
    fn arrange(&mut self, rows: &[(i64, &str)]) {
        let Some(Value::List(items)) = self.world.read("items") else { panic!("items") };
        let of = |item: &Value, field: &str| item.field(field).cloned().expect("a field");
        let mut held: Vec<(Value, Value, Value)> =
            items.iter().map(|item| (of(item, "id"), of(item, "n"), of(item, "label"))).collect();
        let mut calls = Vec::new();
        for (n, label) in rows {
            let (n, label) = (Value::Int(*n), Value::text(*label));
            let found = held.iter().position(|(_, was, text)| *was == n && *text == label);
            match found.or_else(|| held.iter().position(|(_, _, text)| *text == label)) {
                Some(at) => {
                    let (id, was, _) = held.remove(at);
                    if was != n {
                        calls.push(("place", vec![id, n]));
                    }
                }
                None => calls.push(("add", vec![n, label])),
            }
        }
        calls.extend(held.into_iter().map(|(id, ..)| ("take", vec![id])));
        if calls.is_empty() {
            return;
        }
        for (effect, args) in calls {
            assert!(self.world.call(effect, "w", args, None).ok(), "{effect}");
        }
        let patch = self.world.snapshot("w", false).expect("a patch");
        self.receive(&patch);
    }
}

// A row that was drawn is not drawn again while nothing it was drawn from changed. What it was drawn from is more than
// its row: a local, an own value, whether a call is on its way, why one was refused, whether the server is there. The
// page is compared, after every paint, with what a paint that draws every row makes of it (`Browser::prove`), so a row
// left as it stood when one of these changed would be found here.
#[test]
fn a_row_is_drawn_again_when_what_it_read_of_the_window_changes() {
    let page = "<skelpy setup screen home>
  import app { all, rename }
  local picked = 0
  own loud = false
</skelpy>

<template>
  <main>
    <ul>
      <li s-for=\"r in all key r.id\" :class='if r.n == picked { \"on\" } else { \"off\" }' :aria-busy=\"pending rename(r.id)\" :data-away=\"offline\">
        <b>{if loud { r.label.upper() } else { r.label }}</b>
        <i s-if=\"refusal rename(r.id) is some(why)\">{why}</i>
        <button type=\"button\" @click=\"picked = r.n\">pick</button>
        <button type=\"button\" @click='rename(r.id, \"no\")'>no</button>
        <button type=\"button\" @click=\"rename(r.id, r.label)\">same</button>
      </li>
    </ul>
    <ol>
      <li s-for=\"r in all key r.id\"><i s-if=\"refusal rename(r.id) is some(why)\">{why}</i></li>
    </ol>
    <button type=\"button\" @click=\"loud = not loud\">loud</button>
  </main>
</template>
";
    let mut browser = Browser::open(written("reads", &[("app.sky", SHELF), ("Page.skyview", page)]));
    for (n, label) in [(1, "ash"), (2, "oak"), (3, "elm")] {
        browser.does("add", vec![Value::Int(n), Value::text(label)]);
    }
    let html = browser.html();
    assert_eq!(html.matches("class=\"off\"").count(), 3, "{html}");
    let buttons = browser.page.all("button");
    // A local every row reads.
    browser.fire(buttons[3], "click");
    let html = browser.html();
    assert_eq!(html.matches("class=\"on\"").count(), 1, "{html}");
    assert!(html.contains("class=\"on\" aria-busy=\"false\"><b>oak</b>"), "{html}");
    // An own value of the screen.
    browser.fire(buttons[9], "click");
    let html = browser.html();
    assert!(html.contains("<b>ASH</b>") && html.contains("<b>ELM</b>"), "{html}");
    // A call that is refused: the row says why, and no other does; and so does a row that reads only why.
    browser.fire(buttons[1], "click");
    let html = browser.html();
    assert_eq!(html.matches("<i>not that</i>").count(), 2, "{html}");
    assert!(html.contains("<b>ASH</b><i>not that</i>"), "{html}");
    assert!(html.contains("<ol><li><i>not that</i></li><li></li><li></li></ol>"), "{html}");
    // A call on its way: its row is the row it was, and says that it waits, in a paint that is compared too. The call
    // is made again, so it is refused no more.
    browser.fire(buttons[2], "click");
    let html = browser.html();
    assert_eq!(html.matches("aria-busy=\"false\"").count(), 3, "{html}");
    assert!(!html.contains("not that"), "{html}");
    // The server is lost.
    assert!(!html.contains("data-away"), "{html}");
    browser.window.closed();
    browser.settle();
    let html = browser.html();
    assert_eq!(html.matches("data-away").count(), 3, "{html}");
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

// The rows of a `for` inside a row hold the names of the row around them for what their events do. When that row is
// another, they are drawn again, though each is the row it was: a click then says the name as it is now.
#[test]
fn a_row_inside_another_is_drawn_again_when_the_row_around_it_changes() {
    let app = "record Shelf {
  id: Id
  name: Text
}
view Named(Shelf) {
  allow anyone
  id
  name
}
record Item {
  id: Id
  n: Int
}
view Line(Item) {
  allow anyone
  id
  n
}
shared shelves: List[Shelf] = []
shared items: List[Item] = []
export shared last = \"\"
export shared number = 0
export flow named(shelves) as Named limit 10 sort name
export flow all(items) as Line limit 10 sort n
export effect shelf(name: Text) {
  allow anyone
  let id = Id.new()
  shelves[id] <- Shelf { id: id, name: name }
}
export effect call(id: Id, name: Text) {
  allow anyone
  shelves[id] <- Shelf { id: id, name: name }
}
export effect add(n: Int) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, n: n }
}
export effect pick(name: Text, n: Int) {
  allow anyone
  last <- name
  number <- n
}
";
    let page = "<skelpy setup screen home>
  import app { named, all, pick }
</skelpy>

<template>
  <main>
    <section s-for=\"s in named key s.id\">
      <h2>{s.name}</h2>
      <button s-for=\"i in all key i.id\" type=\"button\" @click=\"pick(s.name, i.n)\">{i.n}</button>
    </section>
  </main>
</template>
";
    let mut browser = Browser::open(written("inside", &[("app.sky", app), ("Page.skyview", page)]));
    // What a whole paint would say anew is what this test is about, so the page is not compared with one.
    browser.proving = false;
    browser.does("shelf", vec![Value::text("ash")]);
    browser.does("shelf", vec![Value::text("birch")]);
    browser.does("add", vec![Value::Int(1)]);
    browser.does("add", vec![Value::Int(2)]);
    let html = browser.html();
    assert!(
        html.contains("<h2>ash</h2><button type=\"button\">1</button><button type=\"button\">2</button>"),
        "{html}"
    );
    let buttons = browser.page.all("button");
    assert_eq!(buttons.len(), 4);
    browser.fire(buttons[1], "click");
    assert_eq!(browser.world.read("last"), Some(&Value::text("ash")));
    assert_eq!(browser.world.read("number"), Some(&Value::Int(2)));
    // The first shelf is called another name, and so comes after the other: its buttons are the buttons they were.
    let Some(Value::List(shelves)) = browser.world.read("shelves") else { panic!("shelves") };
    let ash = shelves.iter().find(|shelf| shelf.field("name") == Some(&Value::text("ash"))).expect("the shelf");
    browser.does("call", vec![ash.field("id").cloned().unwrap(), Value::text("cedar")]);
    let html = browser.html();
    let (birch, cedar) = (html.find("<h2>birch</h2>").expect("birch"), html.find("<h2>cedar</h2>").expect("cedar"));
    assert!(birch < cedar, "{html}");
    let after = browser.page.all("button");
    assert_eq!(after[2..], buttons[..2], "the buttons of the shelf moved with it");
    browser.fire(after[2], "click");
    assert_eq!(browser.world.read("last"), Some(&Value::text("cedar")));
    assert_eq!(browser.world.read("number"), Some(&Value::Int(1)));
    browser.page.whole();
}

// A person ticks a box whose tick the template says, and the call that the tick makes is refused: the template says
// again whether the box is ticked, though its row is the row it was. A control bound to a value is told what it holds
// when that is another than it was last told, or given by a person, and not at every paint: a browser gives the window
// all a person does to a control, a form put back as it was written too (`reset`, in the page's script), so the window
// knows what each control holds. Here the page is made to hold another text behind the window's back, which no browser
// does, to tell a control that is told from one that is not.
#[test]
fn a_control_is_told_what_it_holds_when_that_changes_and_not_at_every_paint() {
    let page = "<skelpy setup screen home>
  import app { all, rename }
  import ui.Note
  local turns = 0
</skelpy>

<template>
  <main>
    <ul>
      <li s-for=\"r in all key r.id\"><input type=\"checkbox\" :checked=\"r.n > 1\" @change='rename(r.id, \"no\")' /> {r.label}</li>
    </ul>
    <ol>
      <li s-for=\"r in all key r.id\"><Note /></li>
    </ol>
    <button type=\"button\" @click=\"turns = turns + 1\">turn</button>
  </main>
</template>
";
    let note = "<skelpy setup>\n  own text = \"x\"\n</skelpy>\n\n<template>\n  <span><input aria-label=\"note\" s-model=\"text\" /><button type=\"button\" @click='text = \"z\"'>z</button></span>\n</template>\n";
    let files = [("app.sky", SHELF), ("Page.skyview", page), ("ui/Note.skyview", note)];
    let mut browser = Browser::open(written("controls", &files));
    browser.does("add", vec![Value::Int(1), Value::text("ash")]);
    browser.does("add", vec![Value::Int(2), Value::text("oak")]);
    let inputs = browser.page.all("input");
    assert_eq!(inputs.len(), 4);
    // The box of the first row is ticked by a person, which the page tells the window, and the call is refused.
    browser.page.said.clear();
    browser.window.model(inputs[0], "");
    browser.window.fire(inputs[0], "change");
    browser.settle();
    assert!(browser.page.said.contains(&(inputs[0], "checked".to_string())), "{:?}", browser.page.said);
    assert!(!browser.page.said.iter().any(|(id, _)| *id == inputs[1]), "the other box was not touched");
    // A bound control was told what it holds when it was drawn, and is told nothing by a paint that changes nothing of
    // it: the row it is in stands.
    assert_eq!(browser.page.nodes[&inputs[2]].value, "x");
    browser.page.told.clear();
    let buttons = browser.page.all("button");
    let turn = buttons[2];
    browser.fire(turn, "click");
    assert!(browser.page.told.is_empty(), "{:?}", browser.page.told);
    // Nor when its row, the row it was, is found by its key after another moved before it.
    let oak = browser.item(2);
    browser.does("place", vec![oak, Value::Int(0)]);
    assert_eq!(browser.page.all("input")[3], inputs[2], "the row moved with its control");
    assert!(browser.page.told.is_empty(), "{:?}", browser.page.told);
    // What a person types in it is what it holds, and it is told nothing.
    browser.typed(inputs[2], "y");
    assert!(browser.page.told.is_empty(), "{:?}", browser.page.told);
    assert_eq!(browser.page.nodes[&inputs[2]].value, "y");
    // The program gives its value another: it is told once, and the control of the other row, whose value is its
    // own, is not.
    browser.fire(buttons[0], "click");
    assert_eq!(browser.page.told, [(inputs[2], "z".to_string())]);
    browser.fire(turn, "click");
    assert_eq!(browser.page.told.len(), 1, "{:?}", browser.page.told);
    // A paint that draws every part tells it nothing either: every paint of this test was compared with one.
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

// A form a person resets, with a `<button type="reset">`: the browser put its controls back to what their attributes
// say, which is nothing for a control bound to a value. A form with `s-form` goes back to what it starts with, as when
// its call commits; one without shows again what the program holds. Each control is told what it holds.
#[test]
fn a_form_a_person_resets_goes_back_to_what_it_starts_with() {
    let app = "export shared n = 0\nexport effect more() {\n  allow anyone\n  n <- n + 1\n}\n";
    let page = "<skelpy setup screen home>
  import app
  local word = \"lamp\"
  local seats = 2
  local note = \"none\"
</skelpy>

<template>
  <main>
    <form s-form @submit=\"more()\">
      <input aria-label=\"word\" s-model=\"word\" /><input aria-label=\"seats\" s-model=\"seats\" />
      <button type=\"reset\">clear</button>
    </form>
    <form><input aria-label=\"note\" s-model=\"note\" /><button type=\"reset\">clear</button></form>
    <p>{word} {seats} {note}</p>
  </main>
</template>
";
    let mut browser = Browser::open(written("reset", &[("app.sky", app), ("Page.skyview", page)]));
    let (inputs, forms) = (browser.page.all("input"), browser.page.all("form"));
    browser.typed(inputs[0], "desk");
    browser.typed(inputs[1], "9");
    browser.typed(inputs[2], "soon");
    assert!(browser.html().contains("<p>desk 9 soon</p>"), "{}", browser.html());
    browser.page.told.clear();
    browser.fire(forms[0], "reset");
    assert!(browser.html().contains("<p>lamp 2 soon</p>"), "{}", browser.html());
    assert_eq!(browser.page.told, [(inputs[0], "lamp".to_string()), (inputs[1], "2".to_string())]);
    browser.page.told.clear();
    browser.fire(forms[1], "reset");
    assert!(browser.html().contains("<p>lamp 2 soon</p>"), "{}", browser.html());
    assert_eq!(browser.page.told, [(inputs[2], "soon".to_string())]);
}

// A form whose call commits shows the value of each of its inputs again, as the program writes it: also of one whose
// value is the one it had, typed another way, which nothing else would tell what it holds.
#[test]
fn an_input_shows_its_value_as_the_program_writes_it_when_its_form_commits() {
    let app = "export shared n = 0\nexport effect more() {\n  allow anyone\n  n <- n + 1\n}\n";
    let page = "<skelpy setup screen home>
  import app
  local many = 4
</skelpy>

<template>
  <main>
    <form s-form @submit=\"more()\"><input aria-label=\"many\" s-model=\"many\" /></form>
    <p>{n}</p>
  </main>
</template>
";
    let mut browser = Browser::open(written("committed", &[("app.sky", app), ("Page.skyview", page)]));
    let (input, form) = (browser.page.find("input"), browser.page.find("form"));
    assert_eq!(browser.page.nodes[&input].value, "4");
    browser.typed(input, "04");
    assert_eq!(browser.page.nodes[&input].value, "04", "it shows what was typed, which is the number it held");
    browser.fire(form, "submit");
    assert!(browser.html().contains("<p>1</p>"), "{}", browser.html());
    assert_eq!(browser.page.nodes[&input].value, "4");
}

// A `<select>` holds one of its options. When the page is told anything of them, one that came, went, or stands for
// another value, the select is told again what it holds, once they are all there: a browser makes it hold another of
// them on its own, and says nothing. An input beside it is told nothing.
#[test]
fn a_select_is_told_what_it_holds_when_its_options_change() {
    let page = "<skelpy setup screen home>
  import app { all }
  local chosen = \"oak\"
  local word = \"x\"
  local turns = 0
</skelpy>

<template>
  <main>
    <select aria-label=\"wood\" s-model=\"chosen\">
      <optgroup label=\"woods\"><option s-for=\"r in all key r.id\" :value=\"r.label\">{r.label} {r.n}</option></optgroup>
    </select>
    <input aria-label=\"word\" s-model=\"word\" />
    <button type=\"button\" @click=\"turns = turns + 1\">turn</button>
  </main>
</template>
";
    let mut browser = Browser::open(written("choices", &[("app.sky", SHELF), ("Page.skyview", page)]));
    browser.arrange(&[(1, "ash"), (2, "oak")]);
    let select = browser.page.find("select");
    assert_eq!(browser.page.nodes[&select].value, "oak");
    // A paint that changes nothing of them tells it nothing.
    browser.page.told.clear();
    let turn = browser.page.find("button");
    browser.fire(turn, "click");
    assert!(browser.page.told.is_empty(), "{:?}", browser.page.told);
    // An option comes; one goes; one says another text, drawn where it stands, with nothing around it drawn.
    browser.arrange(&[(1, "ash"), (2, "oak"), (3, "elm")]);
    assert_eq!(browser.page.told, [(select, "oak".to_string())]);
    browser.arrange(&[(2, "oak"), (3, "elm")]);
    assert_eq!(browser.page.told.len(), 2, "{:?}", browser.page.told);
    let elm = browser.item(3);
    browser.does("place", vec![elm, Value::Int(4)]);
    assert_eq!(browser.page.told.len(), 3, "{:?}", browser.page.told);
    assert!(browser.page.told.iter().all(|told| *told == (select, "oak".to_string())), "{:?}", browser.page.told);
    assert!(browser.html().contains("elm 4"), "{}", browser.html());
}

// What a paint costs is the parts that read what changed: an element or a row of a `for` is drawn again when what it
// read is no more what it was, where it stands, and nothing around it or beside it is. The parts each paint drew are
// counted, and every paint is compared with one that draws them all.
#[test]
fn a_paint_draws_the_parts_that_read_what_changed_and_no_other() {
    let page = "<skelpy setup screen home>
  import app { all }
  local title = \"shelf\"
  local picked = 0
  local turns = 0
  own loud = false
</skelpy>

<template>
  <main>
    <h1>{title}</h1>
    <ul>
      <li s-for=\"r in all key r.id\" :class='if r.n == picked { \"on\" } else { \"off\" }'><b>{r.label}</b> <button type=\"button\" @click=\"picked = r.n\">pick</button></li>
    </ul>
    <footer><span>{all.count()} things</span> <em>{if loud { \"LOUD\" } else { \"quiet\" }}</em></footer>
    <button type=\"button\" @click='title = \"tools\"'>title</button>
    <button type=\"button\" @click=\"turns = turns + 1\">turn</button>
    <button type=\"button\" @click=\"loud = not loud\">loud</button>
  </main>
</template>
";
    let mut browser = Browser::open(written("parts", &[("app.sky", SHELF), ("Page.skyview", page)]));
    browser.arrange(&[(1, "ash"), (2, "oak"), (3, "elm")]);
    let buttons = browser.page.all("button");
    browser.drew();
    // A local one element reads: that element.
    browser.fire(buttons[3], "click");
    assert!(browser.html().contains("<h1>tools</h1>"), "{}", browser.html());
    assert_eq!(browser.drew(), 1, "the heading");
    // A local nothing reads: nothing.
    browser.fire(buttons[4], "click");
    assert_eq!(browser.drew(), 0);
    // An own value of the screen.
    browser.fire(buttons[5], "click");
    assert!(browser.html().contains("<em>LOUD</em>"), "{}", browser.html());
    assert_eq!(browser.drew(), 1, "the element that says it");
    // A local the element of every row reads: each of them, and not what is in it, nor the list they are in.
    browser.fire(buttons[1], "click");
    assert_eq!(browser.html().matches("class=\"on\"").count(), 1, "{}", browser.html());
    assert_eq!(browser.drew(), 3, "an element in each row");
    // A row changes: the list its rows are in, which goes through them, and the row with its three elements. The
    // element that says how many rows there are is not drawn: they are as many.
    let oak = browser.item(2);
    browser.does("rename", vec![oak.clone(), Value::text("pine")]);
    assert!(browser.html().contains("<b>pine</b>"), "{}", browser.html());
    assert_eq!(browser.drew(), 5);
    // A row comes, drawn for the first time, and the element that counts them is drawn; and one goes, which draws
    // no row.
    browser.does("add", vec![Value::Int(4), Value::text("fir")]);
    assert_eq!(browser.drew(), 6);
    browser.does("take", vec![oak]);
    assert_eq!(browser.drew(), 2, "the list and the count");
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

// A part is drawn after the parts it is in, whatever order they are found to be drawn again in. When what changed lets
// go of a part that is to be drawn again, the part is never drawn with what it would no more be shown for: here a
// division by what became zero, which would be said as a mistake. And a part that said a mistake says it at every
// paint, and no more once it is drawn without one.
#[test]
fn a_part_is_drawn_after_the_parts_it_is_in_and_a_mistaken_one_at_every_paint() {
    // The paragraph is the first part drawn that reads `low`, before the element with the `if`, which reads `high`: a
    // paint finds what to draw again in that order.
    let page = "<skelpy setup screen home>
  import app { low, high }
  local turns = 0
</skelpy>

<template>
  <main>
    <section s-if=\"high > 0\"><p>{10 / low}</p></section>
    <footer><b>{10 / (low - 1)}</b></footer>
    <button type=\"button\" @click=\"turns = turns + 1\">turn</button>
  </main>
</template>
";
    let app = "export shared low = 2
export shared high = 2
export effect lower() {
  allow anyone
  low <- low - 1
  high <- high - 1
}
";
    let mut browser = Browser::open(written("order", &[("app.sky", app), ("Page.skyview", page)]));
    // A whole paint would say a mistake again, so the paints of this test are not compared with one.
    browser.proving = false;
    assert!(browser.html().contains("<p>5</p>") && browser.html().contains("<b>10</b>"), "{}", browser.html());
    let turn = browser.page.find("button");
    browser.drew();
    // One of the two divides by zero now, and says so; the other is drawn again where it stands, as is what holds the
    // `if`.
    browser.does("lower", vec![]);
    assert!(browser.html().contains("<p>10</p>"), "{}", browser.html());
    assert_eq!(browser.page.logs.len(), 1, "{:?}", browser.page.logs);
    assert_eq!(browser.drew(), 3);
    // It says so at every paint, and is the one part such a paint draws.
    browser.page.logs.clear();
    browser.fire(turn, "click");
    assert_eq!(browser.page.logs.len(), 1, "{:?}", browser.page.logs);
    assert_eq!(browser.drew(), 1);
    // The `if` shows its element no more: the paragraph is let go of, and is not drawn with a zero before that. The
    // other divides by another number, says nothing, and is drawn no more by the paints after.
    browser.page.logs.clear();
    browser.does("lower", vec![]);
    assert!(!browser.html().contains("<section>") && browser.html().contains("<b>-10</b>"), "{}", browser.html());
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
    assert_eq!(browser.drew(), 2);
    browser.fire(turn, "click");
    assert_eq!(browser.drew(), 0);
    browser.proving = true;
    browser.prove();
}

// A paint draws a part once: an element drawn with the part it is in, which gave it another row to be drawn from, is
// not drawn again for what it read.
#[test]
fn a_part_drawn_with_the_part_it_is_in_is_drawn_once() {
    let page = "<skelpy setup screen home>
  import app { all }
</skelpy>

<template>
  <main>
    <ul><li s-for=\"r in all key r.id\">{r.label} of {all.skip(1).length()}</li></ul>
  </main>
</template>
";
    let mut browser = Browser::open(written("once", &[("app.sky", SHELF), ("Page.skyview", page)]));
    browser.arrange(&[(1, "ash"), (2, "oak"), (3, "elm")]);
    assert!(browser.html().contains("<li>ash of 2</li><li>oak of 2</li><li>elm of 2</li>"), "{}", browser.html());
    browser.drew();
    // Every item reads the list, which is another: the element of the list is drawn, the row that changed with its
    // item, and the two other items, each where it stands.
    let oak = browser.item(2);
    browser.does("rename", vec![oak, Value::text("pine")]);
    assert!(browser.html().contains("<li>ash of 2</li><li>pine of 2</li><li>elm of 2</li>"), "{}", browser.html());
    assert_eq!(browser.drew(), 5);
}

// A row that holds nothing, `none`, is a row all the same: one that comes is drawn, though a row never drawn holds
// nothing either.
#[test]
fn a_row_of_none_that_comes_is_drawn() {
    let page = "<skelpy setup screen home>
  local more = false
</skelpy>

<template>
  <main>
    <p s-for=\"x in (if more { [none, some(1), none] } else { [none, some(1)] }) key x.default(0)\">{x.default(9)}</p>
    <button type=\"button\" @click=\"more = not more\">more</button>
  </main>
</template>
";
    let app = "export shared none_of_it = 0\n";
    let mut browser = Browser::open(written("nones", &[("app.sky", app), ("Page.skyview", page)]));
    assert!(browser.html().contains("<p>9</p><p>1</p><button"), "{}", browser.html());
    let button = browser.page.find("button");
    browser.fire(button, "click");
    assert!(browser.html().contains("<p>9</p><p>1</p><p>9</p><button"), "{}", browser.html());
    browser.fire(button, "click");
    assert!(browser.html().contains("<p>9</p><p>1</p><button"), "{}", browser.html());
}

// A row whose expression is mistaken says so at every paint, as long as it is on the screen.
#[test]
fn a_mistake_of_a_row_is_said_at_every_paint() {
    let page = "<skelpy setup screen home>
  import app { all }
  local turns = 0
</skelpy>

<template>
  <main>
    <p s-for=\"r in all key r.id\">{10 / r.n}</p>
    <button type=\"button\" @click=\"turns = turns + 1\">turn</button>
  </main>
</template>
";
    let mut browser = Browser::open(written("mistakes", &[("app.sky", SHELF), ("Page.skyview", page)]));
    browser.proving = false;
    browser.does("add", vec![Value::Int(0), Value::text("none")]);
    browser.does("add", vec![Value::Int(5), Value::text("five")]);
    assert!(browser.html().contains("<p>2</p>"), "{}", browser.html());
    assert!(!browser.page.logs.is_empty(), "the mistake is said");
    browser.page.logs.clear();
    let button = browser.page.find("button");
    browser.fire(button, "click");
    assert_eq!(browser.page.logs.len(), 1, "and said again by the paint after: {:?}", browser.page.logs);
    // The row goes, and its mistake with it.
    let none = browser.item(0);
    browser.does("take", vec![none]);
    browser.page.logs.clear();
    browser.fire(button, "click");
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
    assert!(browser.kept().contains("mistaken []"), "{}", browser.kept());
}

// A row that goes is remembered no more: neither what it read, nor that it said a mistake, nor the part it was drawn
// in. Here each row reads a local and says a mistake where its key is worked out, which is the row's and no element's.
#[test]
fn a_row_that_goes_leaves_nothing_remembered() {
    let page = "<skelpy setup screen home>
  import app { all }
  local shift = 0
</skelpy>

<template>
  <main>
    <p s-for=\"r in all key 100 / r.n + shift\">{r.label}</p>
  </main>
</template>
";
    let mut browser = Browser::open(written("gone", &[("app.sky", SHELF), ("Page.skyview", page)]));
    let none = browser.kept();
    browser.does("add", vec![Value::Int(5), Value::text("five")]);
    let one = browser.kept();
    assert_ne!(one, none);
    browser.does("add", vec![Value::Int(0), Value::text("zero")]);
    assert!(browser.html().contains("<p>zero</p><p>five</p>"), "{}", browser.html());
    assert!(!browser.page.logs.is_empty(), "the mistake is said");
    // The mistake is the row's, and not of the parts the row is in, which are not drawn at every paint for it.
    let kept = browser.kept();
    let mistaken = &kept[kept.find("mistaken [").expect("the mistaken") + 10..kept.find("] read").expect("the read")];
    assert!(!mistaken.is_empty() && !mistaken.contains(','), "{kept}");
    // Rows come and go between the two: the row after them is found by its key, far from where it was, and stands.
    // The mistake said before it is still the first row's alone.
    browser.arrange(&[(0, "zero"), (1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "five")]);
    browser.arrange(&[(0, "zero"), (5, "five")]);
    assert_eq!(browser.kept(), kept);
    let zero = browser.item(0);
    browser.does("take", vec![zero]);
    assert_eq!(browser.kept(), one);
    let five = browser.item(5);
    browser.does("take", vec![five]);
    assert_eq!(browser.kept(), none);
}

// The window is given another screen: all of it is drawn, and nothing of the screen before is remembered.
#[test]
fn another_screen_is_drawn_whole_and_the_one_before_is_remembered_no_more() {
    let shelf = "<skelpy setup screen home>
  import app { all }
  local title = \"shelf\"
</skelpy>

<template>
  <main><h1>{title}</h1><ul><li s-for=\"r in all key r.id\">{r.label}</li></ul></main>
</template>
";
    let lamp = "<skelpy setup screen home>
  local word = \"lamp\"
</skelpy>

<template>
  <section><p>{word}</p></section>
</template>
";
    let mut browser = Browser::open(written("shelf", &[("app.sky", SHELF), ("Page.skyview", shelf)]));
    browser.arrange(&[(1, "ash"), (2, "oak")]);
    assert!(browser.html().contains("<li>ash</li><li>oak</li>"), "{}", browser.html());
    // What a window that opens the other screen is first sent.
    let mut other = Browser::open(written("lamp", &[("app.sky", SHELF), ("Page.skyview", lamp)]));
    other.world.session("x", None);
    let snapshot = other.world.snapshot("x", true).expect("a snapshot");
    browser.receive(&snapshot);
    assert!(browser.html().contains("<section><p>lamp</p></section>"), "{}", browser.html());
    assert!(!browser.html().contains("<main>"), "{}", browser.html());
    assert_eq!(browser.kept(), other.kept());
}

// Rows found by their keys, as they come, go, move, and share a key; and by their places, without keys. Each step is
// one patch, so one paint sees all that changed: a row that is the row it was stands where it is found, and the others
// are drawn from what their keys held.
#[test]
fn rows_come_go_and_move_by_their_keys() {
    let page = "<skelpy setup screen home>
  import app { all }
</skelpy>

<template>
  <main>
    <ul><li s-for=\"r in all key r.label\">{r.label}</li></ul>
    <ol><li s-for=\"r in all\">{r.label}</li></ol>
  </main>
</template>
";
    let mut browser = Browser::open(written("keys", &[("app.sky", SHELF), ("Page.skyview", page)]));
    let drawn = |browser: &Browser, rows: &[(i64, &str)]| {
        let rows = rows.iter().fold(String::new(), |rows, (_, label)| rows + "<li>" + label + "</li>");
        assert_eq!(browser.html(), format!("<div><main><ul>{rows}</ul><ol>{rows}</ol></main></div>"));
    };
    let at = |browser: &Browser, place: usize| browser.page.all("li")[place];
    let start = [(10, "a"), (20, "b"), (30, "c")];
    browser.arrange(&start);
    drawn(&browser, &start);
    // The element of the row of `b`, with a key: the same wherever the row stands, while there is one.
    let b = at(&browser, 1);
    for (rows, place) in [
        // One row moves to the front, and the two others are the rows they were, each a place later.
        (&[(5, "c"), (10, "a"), (20, "b")][..], 2),
        // One goes and one comes whose key another has.
        (&[(10, "a"), (15, "a"), (20, "b")], 2),
        (&[(10, "a"), (20, "b")], 1),
        (&[(20, "b"), (25, "a"), (26, "a")], 0),
        // More come before a row that stands than a paint looks ahead for.
        (&[(1, "i"), (2, "h"), (3, "g"), (4, "f"), (5, "e"), (6, "d"), (20, "b"), (25, "a")], 6),
        // And more go.
        (&[(20, "b")], 0),
        (&[(10, "z"), (20, "b"), (30, "d")], 1),
        // Two change places around one that stands.
        (&[(10, "d"), (20, "b"), (30, "z")], 1),
    ] {
        browser.arrange(rows);
        drawn(&browser, rows);
        assert_eq!(at(&browser, place), b, "the row of b in {rows:?}");
    }
    browser.arrange(&[]);
    drawn(&browser, &[]);
    browser.arrange(&[(20, "b")]);
    drawn(&browser, &[(20, "b")]);
    assert_ne!(at(&browser, 0), b, "a row that went and came is another");
}

// What an instance kept goes with its row: a row of the same key that comes later starts again, in the same place of
// the same element. Two rows of one key are two rows, and each keeps its own, whichever came first and whichever goes.
// A row whose key says another thing is another row. And what an instance under an `s-if` kept goes when the `s-if`
// is no more.
#[test]
fn what_a_row_kept_goes_with_it() {
    let page = "<skelpy setup screen home>
  import app { all }
  import ui.Toggle
  local shown = true
  local round = 0
</skelpy>

<template>
  <main>
    <Toggle s-for='r in all key \"{r.label}{round}\"' :of=\"r.label\" />
    <Toggle s-if=\"shown\" :of='\"last\"' />
    <a href=\"/\" @click=\"shown = not shown\">show</a>
    <a href=\"/\" @click=\"round = round + 1\">round</a>
  </main>
</template>
";
    let toggle = "<skelpy setup>\n  props(of: Text)\n  own open = false\n</skelpy>\n\n<template>\n  <button type=\"button\" :data-open=\"open\" @click=\"open = not open\">{of}</button>\n</template>\n";
    let files = [("app.sky", SHELF), ("Page.skyview", page), ("ui/Toggle.skyview", toggle)];
    let mut browser = Browser::open(written("kept", &files));
    // Each toggle in order, and whether it is open: one that is has a `+` before what it says.
    let toggles = |browser: &Browser| {
        let buttons = browser.page.all("button");
        let said = buttons.iter().map(|id| {
            let node = &browser.page.nodes[id];
            let open = node.attrs.iter().any(|(name, _)| name == "data-open");
            format!(
                "{}{}",
                if open { "+" } else { "" },
                browser.page.html(*id).split(['>', '<']).nth(2).unwrap_or_default()
            )
        });
        said.collect::<Vec<_>>().join(" ")
    };
    browser.arrange(&[(1, "ash"), (2, "oak")]);
    let buttons = browser.page.all("button");
    browser.fire(buttons[0], "click");
    assert_eq!(toggles(&browser), "+ash oak last");
    // Another row changes, and the one that is open stays open.
    let oak = browser.item(2);
    browser.does("rename", vec![oak, Value::text("yew")]);
    assert_eq!(toggles(&browser), "+ash yew last");
    // The open row goes, and one of its key comes: it is closed.
    browser.arrange(&[(2, "yew")]);
    assert_eq!(toggles(&browser), "yew last");
    browser.arrange(&[(1, "ash"), (2, "yew")]);
    assert_eq!(toggles(&browser), "ash yew last");
    // Two rows of one key: the second is opened, and the first is not.
    browser.arrange(&[(1, "ash"), (2, "yew"), (3, "yew")]);
    let buttons = browser.page.all("button");
    browser.fire(buttons[2], "click");
    assert_eq!(toggles(&browser), "ash yew +yew last");
    // The first of the two goes: the second is the row it was, open, though no row before it has its key now.
    browser.arrange(&[(1, "ash"), (3, "yew")]);
    assert_eq!(toggles(&browser), "ash +yew last");
    assert_eq!(browser.page.all("button")[1], buttons[2], "in the element it had");
    // A row comes after a row of its key that stands, in a paint that looks for keys since another came first: it is
    // another row, closed.
    browser.fire(buttons[0], "click");
    browser.arrange(&[(0, "fir"), (1, "ash"), (2, "ash"), (3, "yew")]);
    assert_eq!(toggles(&browser), "fir +ash ash +yew last");
    // The instance of the `s-if` is opened, goes, and comes closed.
    let last = *browser.page.all("button").last().expect("the last toggle");
    browser.fire(last, "click");
    assert_eq!(toggles(&browser), "fir +ash ash +yew +last");
    let links = browser.page.all("a");
    browser.fire(links[0], "click");
    assert_eq!(toggles(&browser), "fir +ash ash +yew");
    browser.fire(links[0], "click");
    assert_eq!(toggles(&browser), "fir +ash ash +yew last");
    // The key of each row says another thing, so each is another row, and starts as one does.
    browser.fire(links[1], "click");
    assert_eq!(toggles(&browser), "fir ash ash yew last");
    assert!(!browser.page.all("button").contains(&buttons[0]));
}

// What a part read is its own, and not of the parts it is in: a row inside another is drawn again when what it read
// changes, whether the row around it was last drawn with it or while it stood, and that row stands.
#[test]
fn a_row_inside_another_is_drawn_again_for_what_it_read_while_the_row_around_it_stands() {
    let page = "<skelpy setup screen home>
  import app { all }
  local outer = 0
  local inner = 0
</skelpy>

<template>
  <main>
    <section s-for=\"s in all key s.id\" :data-outer=\"outer\">
      <b s-for=\"r in all key r.id\">{r.label}{inner}</b>
    </section>
    <button type=\"button\" @click=\"outer = outer + 1\">outer</button>
    <button type=\"button\" @click=\"inner = inner + 1\">inner</button>
  </main>
</template>
";
    let mut browser = Browser::open(written("nested", &[("app.sky", SHELF), ("Page.skyview", page)]));
    browser.arrange(&[(1, "ash"), (2, "oak")]);
    // Every paint is of the rows the paint before it left, with none drawn whole between them.
    browser.proving = false;
    let buttons = browser.page.all("button");
    // The elements around are drawn again, and those inside them stand.
    browser.drew();
    browser.fire(buttons[0], "click");
    assert_eq!(browser.html().matches("data-outer=\"1\"").count(), 2, "{}", browser.html());
    assert_eq!(browser.drew(), 2, "the two around");
    // What those inside read changes: the first time each is in an element that was drawn while it stood; the second
    // time in one that was last drawn with it. Both times the four inside are drawn, and no other part.
    for turn in 1..=2 {
        browser.fire(buttons[1], "click");
        let html = browser.html();
        assert_eq!(html.matches(&format!("<b>ash{turn}</b><b>oak{turn}</b>")).count(), 2, "{html}");
        assert_eq!(browser.drew(), 4, "the four inside");
    }
    browser.proving = true;
    browser.prove();
}

// A list made from the one a `for` was drawn from, with rows written again where they were, costs the `for` those rows:
// they are found through what the two lists do not share, and no other row is looked at. A row that comes, goes, or
// moves, one whose key is no more what it was, and a row that is to be drawn again for what it read, are found by the
// walk of every row, as before. Each paint is held to what a paint of every part leaves, the rows a `for` goes by
// among it.
#[test]
fn a_for_goes_through_the_rows_written_again_and_no_other() {
    let page = "<skelpy setup screen home>
  import app { all }
  import ui.Mark
  local mark = \"\"
</skelpy>

<template>
  <main>
    <ul><li s-for=\"r in all key r.id\">{r.label}</li></ul>
    <ol><li s-for=\"r in all\">{r.label}</li></ol>
    <nav><Mark s-for=\"r in all key r.id\" :of='\"{r.label}{mark}\"' /></nav>
    <menu><li s-for=\"r in all key r.label\">{r.n}</li></menu>
    <button type=\"button\" @click='mark = \"!\"'>mark</button>
  </main>
</template>
";
    let mark = "<skelpy setup>
  props(of: Text)
</skelpy>

<template>
  <b s-if='of != \"none\"'>{of}</b>
</template>
";
    let files = [("app.sky", SHELF), ("Page.skyview", page), ("ui/Mark.skyview", mark)];
    let mut browser = Browser::open(written("few", &files));
    browser.arrange(&[(1, "ash"), (2, "oak"), (3, "elm"), (4, "fir"), (5, "yew"), (6, "box")]);
    let (ash, oak, elm) = (browser.item(1), browser.item(2), browser.item(3));
    browser.walked();
    // One row written again: of the three lists whose rows keep their keys, that row; of the one whose key says its
    // label, that row, which is found to be another one, and then every row.
    browser.does("rename", vec![oak.clone(), Value::text("pine")]);
    assert_eq!(browser.html().matches("pine").count(), 3, "{}", browser.html());
    assert_eq!(browser.walked(), 1 + 1 + 1 + 7);
    // Two rows written again in one patch.
    for (id, label) in [(&ash, "teak"), (&elm, "lime")] {
        assert!(browser.world.call("rename", "w", vec![id.clone(), Value::text(label)], None).ok());
    }
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.receive(&patch);
    assert_eq!(browser.walked(), 2 + 2 + 2 + 7);
    // A row whose nodes are no more those it had, since what it shows is under an `s-if`, and are again.
    browser.does("rename", vec![oak.clone(), Value::text("none")]);
    assert_eq!(browser.html().matches("<b>").count(), 5, "{}", browser.html());
    browser.does("rename", vec![oak.clone(), Value::text("gum")]);
    assert!(browser.html().contains("<b>teak</b><b>gum</b><b>lime</b>"), "{}", browser.html());
    assert_eq!(browser.walked(), 2 * (1 + 1 + 1 + 7));
    // A row that moves past four others, which leaves five places with another row each. Where rows have keys, the
    // first of them is found to be another row, and every row is gone through; where they have none, the five are
    // drawn where they are.
    browser.does("place", vec![oak.clone(), Value::Int(9)]);
    assert!(
        browser.html().contains("<li>lime</li><li>fir</li><li>yew</li><li>box</li><li>gum</li></ul>"),
        "{}",
        browser.html()
    );
    assert_eq!(browser.walked(), 7 + 5 + 7 + 7);
    // A row that comes, and one that goes: every row of each list.
    browser.does("add", vec![Value::Int(7), Value::text("bay")]);
    assert_eq!(browser.walked(), 4 * 7);
    browser.does("take", vec![elm]);
    assert_eq!(browser.walked(), 4 * 6);
    // A row written again in the paint that draws rows again for what they read, here what each gives its instance:
    // every row of that list is gone through, and each is drawn; the other lists go through the row written, as
    // the paint after does in each.
    assert!(browser.world.call("rename", "w", vec![ash.clone(), Value::text("fig")], None).ok());
    let patch = browser.world.snapshot("w", false).expect("a patch");
    browser.window.receive(&codec::encode(&patch).unwrap());
    let mark = browser.page.find("button");
    browser.fire(mark, "click");
    assert!(browser.html().contains("<nav><b>fig!</b><b>fir!</b>"), "{}", browser.html());
    assert_eq!(browser.walked(), 1 + 1 + 6 + 7);
    browser.does("rename", vec![ash, Value::text("nut")]);
    assert_eq!(browser.walked(), 1 + 1 + 1 + 7);
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

// The page is told what the window says of itself beside what it draws, that its link is slow, that it came to
// another place, that it looks at what it shows, and what a patch cost, when that is no more what the page was last
// told, and not at every paint: a paint for one row then tells the page of that row and of nothing else. The note is
// of a link that is slow, the one page that shows it.
#[test]
fn the_page_is_told_what_is_beside_the_screen_when_that_is_another() {
    let page = "<skelpy setup screen home>
  import app { all }
  local seen = 0
</skelpy>

<template>
  <main>
    <ul><li s-for=\"r in all key r.id\">{r.label}</li></ul>
    <button type=\"button\" @click=\"seen = seen + 1\">{seen}</button>
  </main>
</template>
";
    let mut browser = Browser::open(written("beside", &[("app.sky", SHELF), ("Page.skyview", page)]));
    browser.arrange(&[(1, "ash"), (2, "oak")]);
    let (oak, button) = (browser.item(2), browser.page.find("button"));
    // A link that is not slow, and a window that looks at nothing: there is nothing to tell, at the first paint, at
    // one for a patch, at one for what the window holds itself, or at one that took more than a frame.
    browser.does("rename", vec![oak.clone(), Value::text("elm")]);
    browser.window.late();
    browser.fire(button, "click");
    assert_eq!(browser.page.beside, []);
    // A slow link: each patch says what it cost, and a paint for what the window holds says nothing more.
    browser.world.dev.causes = true;
    browser.world.dev.slow = true;
    browser.does("rename", vec![oak.clone(), Value::text("fir")]);
    let told = browser.page.beside.clone();
    let [(true, false, false, note)] = &told[..] else { panic!("{told:?}") };
    assert!(note.starts_with("patch ") && note.contains("rename") && note.ends_with(" · frame · slow"), "{note}");
    browser.fire(button, "click");
    assert_eq!(browser.page.beside.len(), 1);
    browser.does("place", vec![oak.clone(), Value::Int(0)]);
    assert_eq!(browser.page.beside.len(), 2);
    assert!(browser.page.beside[1].3.contains("place"), "{:?}", browser.page.beside);
    // A link that is slow no more: said once, with no note.
    browser.world.dev.causes = false;
    browser.world.dev.slow = false;
    browser.does("rename", vec![oak.clone(), Value::text("yew")]);
    browser.does("rename", vec![oak.clone(), Value::text("box")]);
    assert_eq!(browser.page.beside[2..], [(false, false, false, String::new())]);
    // A window that looks at what it shows, as the screen it is sent says: said once.
    browser.world.dev.audits = true;
    let screen = browser.world.snapshot("w", true).expect("a screen");
    browser.receive(&screen);
    browser.does("rename", vec![oak, Value::text("gum")]);
    assert_eq!(browser.page.beside[3..], [(false, false, true, String::new())]);
    // Under `skelpy dev` a patch says why it came, and nothing else was said.
    assert!(browser.page.logs.iter().all(|line| line.starts_with("info: skelpy: ")), "{:?}", browser.page.logs);
    // A window that came to another place: said at the paint that draws it, and not at the one after.
    let page = "<skelpy setup screen home>
  import app { all }
</skelpy>

<template>
  <ul><li s-for=\"r in all key r.id\">{r.label}</li></ul>
</template>
";
    let mut browser = Browser::open(written("arrived", &[("app.sky", SHELF), ("Page.skyview", page)]));
    browser.arrange(&[(1, "ash")]);
    let ash = browser.item(1);
    let Value::Rec(screen) = browser.world.snapshot("w", true).expect("a screen") else { panic!("a screen") };
    let mut said = screen.fields();
    said.retain(|(name, _)| &**name != "path");
    said.push(("path".into(), Value::text("/elsewhere")));
    browser.receive(&Value::Rec(skelpy_core::value::rec::Rec::new(said, None)));
    browser.does("rename", vec![ash, Value::text("oak")]);
    assert_eq!(browser.page.beside, [(false, true, false, String::new())]);
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}

// A person's field that was forgotten is read in a window as it is read anywhere: as the empty value of its kind, so a
// page shows nothing of it, compares it as a test does, and a pure gives of it what the server's gives. One of a kind
// with no empty value shows nothing either.
#[test]
fn a_window_reads_what_was_forgotten_as_the_program_does() {
    let app = "export record Card {
  id: Id
  personal motto of id: Text
  personal born of id: Date
  personal lucky of id: Int
}
view Face(Card) {
  allow anyone
  id
  motto
  born
  lucky
}
shared cards: List[Card] = []
export flow faces(cards) as Face limit 10
export pure said(card: Face) -> Text { \"says {card.motto}, born {card.born}\" }
export effect write(motto: Text) {
  allow anyone
  cards[caller] <- Card { id: caller, motto: motto, born: Date.of(2001, 2, 3), lucky: 7 }
}
export effect leave() {
  allow anyone
  forget caller
}
";
    let page = "<skelpy setup screen home>
  import app { faces, leave, said, write }
</skelpy>

<template>
  <main>
    <p s-for=\"card in faces key card.id\">[{card.motto}] [{card.born}] [{card.lucky + 1}] [{said(card)}] <b s-if=\"card.motto == ''\">blank</b></p>
    <button type=\"button\" @click=\"write('onward')\">write</button>
    <button type=\"button\" @click=\"leave()\">leave</button>
  </main>
</template>
";
    let mut browser = Browser::open(written("forgotten", &[("app.sky", app), ("Page.skyview", page)]));
    let buttons = browser.page.all("button");
    browser.fire(buttons[0], "click");
    assert!(
        browser.html().contains("<p>[onward] [2001-02-03] [8] [says onward, born 2001-02-03] </p>"),
        "{}",
        browser.html()
    );
    browser.fire(buttons[1], "click");
    assert!(browser.html().contains("<p>[] [] [1] [says , born ] <b>blank</b></p>"), "{}", browser.html());
    assert!(browser.page.logs.is_empty(), "{:?}", browser.page.logs);
}
