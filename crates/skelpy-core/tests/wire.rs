//! An expression as a server sends it to what evaluates it elsewhere (docs/spec/protocols.md, `wire`): what is read
//! of what was written is the expression, with the line and the file each part of it is written in, so that what
//! stops there says where as the server would, and with which fields of a record are copied from another.

use skelpy_core::check::program::Program;
use skelpy_core::check::walk::walk_expr;
use skelpy_core::errors::Span;
use skelpy_core::eval::code::{Code, Kinds};
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoNames};
use skelpy_core::package::read::resolve_program;
use skelpy_core::package::{Failure, MapTree};
use skelpy_core::syntax::ast::{Expr, ExprKind};
use skelpy_core::syntax::parser::parse_expr_at;
use skelpy_core::value::{Rec, Value, codec, hex, unhex};
use skelpy_core::wire::{body_value, expr_of, expr_value};
use std::collections::HashSet;

// The program of these files, the first of them its entry.
fn files(texts: &[(&str, &str)]) -> Program {
    let manifest = ("sky.json", r#"{ "name": "s", "version": "0.1.0", "main": "s.sky" }"#);
    let files = [manifest].iter().chain(texts).map(|(path, text)| (path.to_string(), text.to_string())).collect();
    let tree = MapTree { files, ..MapTree::default() };
    let (entry, text) = texts[0];
    match resolve_program(text, &tree, entry, false).0 {
        Ok(prog) => prog,
        Err(Failure::Mistake(err)) => panic!("{}:{}: {}", err.span.line, err.span.col, err.reason),
        Err(Failure::Said(why)) => panic!("{why}"),
    }
}

fn body<'p>(prog: &'p Program, pure: &str) -> &'p Expr {
    &prog.pure(pure).unwrap_or_else(|| panic!("no pure {pure}")).body
}

// The line and the file of each part of an expression, each before what it holds.
fn places(expr: &Expr) -> Vec<(u32, Option<String>)> {
    let mut places = Vec::new();
    walk_expr(expr, &mut |part| places.push((part.span.line, part.span.file().map(str::to_string))));
    places
}

// Whether what was written says this of any part of it.
fn says(written: &Value, field: &str) -> bool {
    match written {
        Value::Rec(record) => record.get(field).is_some() || record.values().iter().any(|value| says(value, field)),
        Value::List(items) => items.iter().any(|item| says(item, field)),
        _ => false,
    }
}

const SHELVES: &str = "record Shelf {
  label: Text
  books: Int
  open: Bool
}

pure fuller(shelf: Shelf, more: Int) -> Shelf {
  let books = if more > 0 {
    shelf.books + more
  } else {
    shelf.books
  }
  Shelf { ..shelf, books: books }
}

pure spread(books: Int, shelves: Int) -> Int { books / shelves }

pure labels(shelves: List[Shelf]) -> List[Text] {
  shelves
    .filter(|shelf| shelf.open)
    .map(|shelf| \"{shelf.label}: {shelf.books}\")
}
";

#[test]
fn the_body_of_a_pure_is_read_with_the_line_of_each_of_its_parts() {
    let prog = files(&[("s.sky", SHELVES)]);
    for pure in ["fuller", "spread", "labels"] {
        let body = body(&prog, pure);
        let read = expr_of(&body_value(body));
        assert_eq!(places(&read), places(body), "{pure}");
        // And it is written again as it was.
        assert_eq!(body_value(&read), body_value(body), "{pure}");
    }
    // The parts are not all on one line, or this says nothing of lines.
    let lines: Vec<u32> = places(body(&prog, "fuller")).into_iter().map(|(line, _)| line).collect();
    assert!(lines.contains(&7) && lines.contains(&9) && lines.contains(&13), "{lines:?}");
    assert_eq!(places(body(&prog, "spread")).first(), Some(&(16, None)));
}

#[test]
fn a_line_is_said_only_where_it_is_not_the_line_of_what_is_around() {
    let prog = files(&[("s.sky", SHELVES)]);
    // A pure of one line says its line once, and each part of it is on that line.
    let spread = body_value(body(&prog, "spread"));
    assert_eq!(spread.field("line"), Some(&Value::Int(16)));
    let Value::Rec(whole) = &spread else { panic!("{spread:?} is no record") };
    assert!(!whole.values().iter().any(|part| says(part, "line")), "{spread:?}");
    // What a screen writes is on a line of a view, which is not said: it is read as at line 1, and says no line.
    let shown = parse_expr_at("total * 2 + fee", &Span::at(40, 7, None)).expect("an expression");
    let written = expr_value(&shown);
    assert!(!says(&written, "line") && !says(&written, "file"), "{written:?}");
    assert!(places(&expr_of(&written)).iter().all(|place| *place == (1, None)));
    // And a program of one file says no file.
    assert!(!says(&body_value(body(&prog, "fuller")), "file"));
}

#[test]
fn the_body_of_a_pure_of_another_file_is_read_with_its_file() {
    let prog = files(&[
        ("s.sky", "import sums\n\npure quartered(n: Int) -> Int {\n  sums.halved(sums.halved(n))\n}\n"),
        ("sums.sky", "\n\nexport pure halved(n: Int) -> Int {\n  n / 2\n}\n"),
    ]);
    let halved = body(&prog, "sums.halved");
    assert!(places(halved).iter().all(|(_, file)| file.as_deref() == Some("sums.sky")), "{:?}", places(halved));
    let written = body_value(halved);
    // The file is said once, by the body, and not again by what it holds.
    assert_eq!(written.field("file"), Some(&Value::text("sums.sky")));
    let Value::Rec(whole) = &written else { panic!("{written:?} is no record") };
    assert!(!whole.values().iter().any(|part| says(part, "file")), "{written:?}");
    let read = expr_of(&written);
    assert_eq!(places(&read), places(halved));
    assert_eq!(places(&read).iter().map(|(line, _)| *line).max(), Some(4));
    // One of the entry says none.
    let quartered = body_value(body(&prog, "quartered"));
    assert!(!says(&quartered, "file"), "{quartered:?}");
    assert_eq!(places(&expr_of(&quartered)), places(body(&prog, "quartered")));
}

// The fields of the records an expression writes, each with whether it is copied.
fn fields(expr: &Expr) -> Vec<(String, bool)> {
    let mut fields = Vec::new();
    walk_expr(expr, &mut |part| {
        if let ExprKind::Record { fields: written, .. } = &part.kind {
            fields.extend(written.iter().map(|field| (field.name.clone(), field.copied)));
        }
    });
    fields
}

#[test]
fn a_field_copied_from_another_record_is_read_as_copied() {
    let prog = files(&[("s.sky", SHELVES)]);
    let fuller = body(&prog, "fuller");
    let copied = fields(fuller);
    // What the checker made of `Shelf { ..shelf, books: books }`: the fields it does not say, copied.
    assert_eq!(copied.iter().filter(|(_, copied)| *copied).count(), 2, "{copied:?}");
    assert!(copied.contains(&("books".to_string(), false)), "{copied:?}");
    assert_eq!(fields(&expr_of(&body_value(fuller))), copied);
    // A record that copies none says nothing of it.
    let whole = parse_expr_at("Shelf { label: name, books: 0, open: true }", &Span::default()).expect("a record");
    assert!(!says(&expr_value(&whole), "copied"));
    assert_eq!(fields(&expr_of(&expr_value(&whole))).iter().filter(|(_, copied)| *copied).count(), 0);
}

// What a server gives a run: the version each record is made at, and steps, of which it keeps how many were taken.
struct Server<'p> {
    prog: &'p Program,
    spent: u64,
}

impl Hooks for Server<'_> {
    fn version(&self, record: &str) -> i64 {
        self.prog.version_of(record)
    }

    fn spent(&mut self, steps: u64) {
        self.spent += steps;
    }
}

// What a pure gives of these, as its bytes, which say the version of each record it made, or why it stopped, and the
// steps it took.
fn ran(prog: &Program, code: &Code, pure: &str, given: &[Value]) -> (Result<String, String>, u64) {
    let mut server = Server { prog, spent: 0 };
    let func = code.pure(pure).unwrap_or_else(|| panic!("no pure {pure}"));
    let gave = match Machine::new().run(code, func, given.iter().cloned(), &mut server, &NoNames) {
        Ok(value) => Ok(hex(&codec::encode(&value).expect("a value that has bytes"))),
        Err(stop) => Err(stop.in_a_screen()),
    };
    (gave, server.spent)
}

const LAMPS: &str = "enum Light {
  Red
  Amber
  Green
}

record Post {
  height: Int
  marks: List[Text]
}

record Lamp {
  light: Light
  post: Post
}

migrate Lamp 1 -> 2 (light: Light) { Lamp { light: light, post: Post { height: 0, marks: [] } } }

record Branch {
  leaves: Int
  twigs: List[Branch]
}

pure next(light: Light) -> Light {
  match light {
    Red -> Green
    Green -> Amber
    Amber -> Red
  }
}

pure lamps(count: Int) -> List[Lamp] {
  (0..count).map(|n| Lamp { light: if n % 2 == 0 { Red } else { next(Red) }, post: Post { height: n, marks: [\"a\"] } })
}

pure raised(lamp: Lamp, by: Int) -> Lamp {
  Lamp { ..lamp, post: Post { ..lamp.post, height: lamp.post.height / by } }
}

pure grown(branch: Branch, times: Int) -> Branch {
  var tree = branch
  for n in 0..times {
    tree = Branch { leaves: n, twigs: [tree, tree] }
  }
  tree
}

pure first(count: Int) -> Lamp { raised(lamps(count)[0].default(Lamp { light: Amber, post: Post { height: 1, marks: [] } }), count) }

pure spare() -> Lamp { Lamp { light: Amber, post: Post { height: 1, marks: [] } } }

pure marked(count: Int) -> Post { Post { height: count, marks: (0..count).map(|n| \"mark {n}\") } }
";

#[test]
fn pures_sent_with_what_their_program_says_of_its_kinds_run_as_the_programs_own() {
    let prog = files(&[("s.sky", LAMPS)]);
    let own = Code::new(&prog);
    // As what evaluates them elsewhere is given them: each body read of what was written of it.
    let sent: Vec<(&str, Vec<&str>, Expr)> = prog
        .pures
        .keys()
        .map(|name| {
            let pure = prog.pure(name).expect("a pure");
            (name, pure.params.iter().map(|param| param.name.as_str()).collect(), expr_of(&body_value(&pure.body)))
        })
        .collect();
    let kinds = Kinds::of(&prog, prog.pures.keys().filter_map(|name| prog.pure(name)).map(|pure| &pure.body));
    // Of its tags, those its pures name; of its records, the one that may hold another of its kind; and the one that
    // is not at its first version.
    let mut tags: Vec<&str> = kinds.tags.iter().map(String::as_str).collect();
    tags.sort_unstable();
    assert_eq!(tags, ["Amber", "Green", "Red"]);
    assert_eq!(kinds.nests, Some(["Branch".to_string()].into()));
    assert_eq!(kinds.versions, [("Lamp".to_string(), 2)].into());
    // And of some of its pures alone, what those name and make: one that makes a post and nothing else says nothing.
    let marked = Kinds::of(&prog, prog.pure("marked").map(|pure| &pure.body));
    assert_eq!(marked, Kinds { nests: Some(HashSet::new()), ..Kinds::default() });
    let elsewhere = Code::of_pures(sent.iter().map(|(name, params, body)| (*name, params.clone(), body)), &kinds);
    // The bytes of a record say the version it was made at: of one a pure makes of what it is given, and of one that
    // a pure that takes nothing makes.
    for (pure, given) in [("first", vec![Value::Int(3)]), ("spare", Vec::new())] {
        let lamp = ran(&prog, &own, pure, &given).0.expect("a lamp");
        let Ok(Value::Rec(lamp)) = codec::decode(&unhex(&lamp).expect("bytes")) else { panic!("{lamp} is no record") };
        assert_eq!(lamp.ty().as_ref().map(|(name, version)| (&**name, *version)), Some(("Lamp", 2)), "{pure}");
    }
    let branch = || Value::Rec(Rec::named(vec![("leaves", Value::Int(1)), ("twigs", Value::List(Vec::new().into()))]));
    let calls: Vec<(&str, Vec<Value>)> = vec![
        ("lamps", vec![Value::Int(0)]),
        ("lamps", vec![Value::Int(9)]),
        // One that takes nothing is worked out as the code is made, at the version the program says.
        ("spare", Vec::new()),
        // A record that holds none of its kind is not asked how deep it nests, however much it holds.
        ("marked", vec![Value::Int(400)]),
        ("first", vec![Value::Int(3)]),
        // What stops says the pure and the line, and the pure that called it.
        ("first", vec![Value::Int(0)]),
        ("grown", vec![branch(), Value::Int(0)]),
        ("grown", vec![branch(), Value::Int(6)]),
        // More levels than a value may nest.
        ("grown", vec![branch(), Value::Int(300)]),
    ];
    for (pure, given) in calls {
        let theirs = ran(&prog, &own, pure, &given);
        assert_eq!(ran(&prog, &elsewhere, pure, &given), theirs, "{pure} of {given:?}");
    }
    let stopped = ran(&prog, &elsewhere, "first", &[Value::Int(0)]).0;
    assert_eq!(stopped, Err("division by zero, in raised at line 37, called by first at line 48".to_string()));
    let deep = ran(&prog, &elsewhere, "grown", &[branch(), Value::Int(300)]).0;
    assert_eq!(deep, Err("Branch nests deeper than 448 values, each inside another, in grown at line 43".to_string()));
}

// What a pure makes is not only the records it writes: a tag that holds values is one, which may hold another of its
// enum, and what it reads JSON as is made of each record that kind holds, at the version the program says. How deep
// that nests is the JSON's to say, as it is read.
#[test]
fn what_a_pure_makes_is_also_the_tags_it_writes_and_what_it_reads_json_as() {
    let source = "export enum Shape { Dot, Ring(List[Shape]), Pair(Int, Int) }
export record Folder { name: Text, folders: List[Folder], shape: Shape }
migrate Folder 1 -> 2 (name: Text, folders: List[Folder]) { shape: Dot }
export record Shelf { folder: Folder }
pure ringed(of: Shape) -> Shape { Ring([of]) }
pure paired(n: Int) -> Shape { Pair(n, n) }
pure read(said: Text) -> Int {
  if Json.read[Shelf](said) is ok(shelf) { shelf.folder.folders.length() } else { 0 }
}
";
    let prog = files(&[("s.sky", source)]);
    let of = |pure: &str| {
        let kinds = Kinds::of(&prog, prog.pure(pure).map(|pure| &pure.body));
        let mut nests: Vec<String> = kinds.nests.expect("told").into_iter().collect();
        nests.sort_unstable();
        (nests, kinds.versions.into_iter().collect::<Vec<_>>())
    };
    let named = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
    assert_eq!(of("ringed"), (named(&["Ring"]), Vec::new()));
    assert_eq!(of("paired"), (named(&["Pair"]), Vec::new()), "a tag of an enum that may");
    assert_eq!(of("read"), (Vec::new(), vec![("Folder".to_string(), 2)]));
}
