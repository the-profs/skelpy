//! What an effect gives as its `err` reaches the page that calls it, which reads it as `refusal store`, a value of the
//! kind the effect says, and is refused when it says it nowhere (docs/design/results.md).

use skelpy_core::errors::CompileError;
use skelpy_core::errors::kinds::kind_of;
use skelpy_core::package::read::resolve_program;
use skelpy_core::package::{Failure, MapTree};

// `store` says what it fails with, `clear` a text, and `build` nothing.
const SHELVES: &str = "export enum Reason { NoShelf, Full(Int) }
export record Shelf { id: Id, owner: Id, room: Int, personal note of owner: Text }
shared shelves: List[Shelf] = []
export effect store(id: Id, boxes: Int) -> Result[Int, Reason] {
  allow anyone
  let shelf = shelves[id].or_err(NoShelf)?
  if boxes > shelf.room { err(Full(shelf.room)) } else { ok(shelf.room - boxes) }
}
export effect clear(id: Id) -> Result[Int, Text] {
  allow anyone
  let shelf = shelves[id].or_err(\"no such shelf\")?
  ok(shelf.room)
}
export effect build() {
  allow anyone
  reject \"not today\"
}
export effect whose(id: Id) -> Result[Int, Shelf] {
  allow anyone
  let shelf = shelves[id].or_err(Shelf { id: id, owner: caller, room: 0, note: \"\" })?
  ok(shelf.room)
}
";

const UNSAID: &str = "store may give err, which holds Reason, and nothing in Home says why";
const SAY: &str = "say it in the view: <p s-if=\"refusal store is some(why)\" role=\"alert\">{match why { NoShelf -> \"...\", Full(_) -> \"...\" }}</p>";
const CALLS: &str = "<button @click=\"app.store(caller, 1)\">Store</button>";
const WORDS: &str = "{match why { NoShelf -> \"gone\", Full(free) -> \"{free} fit\" }}";

fn read(files: &[(&str, &str)]) -> Result<(), CompileError> {
    let mut tree = MapTree::default();
    tree.files.insert("sky.json".into(), "{ \"name\": \"t\", \"version\": \"0.1.0\", \"main\": \"app.sky\" }".into());
    tree.files.extend(files.iter().map(|(name, text)| ((*name).to_string(), (*text).to_string())));
    match resolve_program(files[0].1, &tree, "app.sky", false).0 {
        Ok(_) => Ok(()),
        Err(Failure::Mistake(mistake)) => Err(mistake),
        Err(Failure::Said(why)) => panic!("{why}"),
    }
}

fn view(head: &str, setup: &str, drawn: &str) -> String {
    format!(
        "<skelpy setup{head}>\n  import app\n  {setup}\n</skelpy>\n<template>\n  <main>{drawn}</main>\n</template>\n"
    )
}

// A page that draws `drawn`, with what its setup says, and with a component that holds the button.
fn page(setup: &str, drawn: &str) -> Result<(), CompileError> {
    let import = if drawn.contains("<Box>") { "import Box\n  " } else { "" };
    let home = view(" screen home", &format!("{import}allow anyone\n  {setup}"), drawn);
    let held = view("", "", CALLS);
    read(&[("app.sky", SHELVES), ("Home.skyview", &home), ("Box.skyview", &held)])
}

fn passes(setup: &str, drawn: &str) {
    if let Err(why) = page(setup, drawn) {
        panic!("{setup}\n{drawn}\n{why}");
    }
}

fn refused(drawn: &str, says: &str, help: &str) {
    let wrong = page("", drawn).expect_err(says);
    assert_eq!((wrong.reason.as_str(), wrong.all.len().max(1)), (says, 1), "{wrong}");
    assert_eq!(wrong.help.as_deref().unwrap_or(""), help, "{says}");
    assert!(kind_of(says).is_some(), "{says} has no page");
}

#[test]
fn a_page_says_the_err_of_an_effect_it_calls() {
    let said = format!("<p s-if=\"refusal app.store is some(why)\">{WORDS}</p>");
    passes("", &format!("{CALLS}{said}"));
    passes("", &format!("<Box></Box>{said}"));
    // One line for each of the values it may be, or for one and then for any other.
    let full = "<p s-if=\"refusal app.store is some(Full(free))\">{free}</p>";
    passes("", &format!("{CALLS}{full}<p s-if=\"refusal app.store is some(NoShelf)\">gone</p>"));
    passes("", &format!("{CALLS}{full}<p s-else-if=\"refusal app.store is some\">no</p>"));
    // A text is one that the window says itself, as what a `reject` says.
    passes("", "<button @click=\"app.clear(caller)\">Clear</button><button @click=\"app.build()\">Build</button>");
    passes(
        "",
        "<p s-if=\"refusal app.clear is some(why)\">{why.upper()}</p>{(refusal app.build).default(\"\").upper()}",
    );
}

#[test]
fn a_page_that_says_it_nowhere_does_not_compile() {
    refused(CALLS, UNSAID, SAY);
    // By a component of the page, and beside the refusal of another effect.
    refused("<Box></Box>", UNSAID, SAY);
    refused(&format!("{CALLS}<p s-if=\"refusal app.clear is some(why)\">{{why}}</p>"), UNSAID, SAY);
}

#[test]
fn a_page_that_says_some_of_it_does_not_compile() {
    let full = "<p s-if=\"refusal app.store is some(Full(free))\">{free}</p>";
    let left = "refusal store may be some(NoShelf), and nothing in Home says it";
    refused(&format!("{CALLS}{full}"), left, SAY);
    refused(&format!("{CALLS}<p s-if=\"refusal app.store(caller) is some(Full(_))\">full</p>"), left, SAY);
    let other = "refusal store may be some(Full(_)), and nothing in Home says it";
    refused(&format!("{CALLS}<p s-if=\"refusal app.store is some(NoShelf)\">gone</p>"), other, SAY);
}

// `pending store(id)` and `refusal store(id)` ask of the calls that were given this first.
#[test]
fn a_call_is_asked_about_by_what_it_was_given_first() {
    let said = |of: &str| format!("{CALLS}<p s-if=\"refusal {of} is some(why)\">{WORDS}</p>");
    for of in ["app.store(caller)", "app.store(caller, 1)"] {
        passes("", &said(of));
        passes("", &format!("{}<button :aria-busy=\"pending {of}\">Store</button>", said(of)));
    }
    let wrong = |of: &str| {
        let wrong = page("", &said(of)).expect_err(of);
        (wrong.reason, wrong.help.unwrap_or_default())
    };
    assert_eq!(wrong("app.store(1)").0, "id of store is Id, found Int");
    assert_eq!(wrong("app.store(caller, 1, 2)").0, "store takes 2 arguments, found 3");
    let empty = "app.store is any call of it, and app.store(row.id) those that were given this first";
    assert_eq!(wrong("app.store()"), ("app.store() says nothing that its calls were given".into(), empty.into()));
    assert_eq!(wrong("app.stor(caller)").0, "app has no stor");
}

#[test]
fn it_is_of_the_kind_the_effect_says() {
    let wrong = page("", &format!("{CALLS}<p>{{(refusal app.store).default(\"\")}}</p>")).expect_err("a text");
    assert_eq!(wrong.reason, "default is Reason, as what Option[Reason] holds, found Text");
    let wrong =
        page("", &format!("{CALLS}<p s-if=\"refusal app.store is some(why)\">{{match why {{ NoShelf -> 1 }}}}</p>"));
    assert_eq!(wrong.expect_err("a case").reason, "this match has no case for Full(_)");
}

#[test]
fn it_holds_nothing_of_a_person() {
    refused(
        "<button @click=\"app.whose(caller)\">Whose</button><p s-if=\"refusal app.whose is some(shelf)\">{shelf.room}</p>",
        "a personal value cannot be given to a window by err",
        "say what is wrong without the value, which its person's window reads in a view",
    );
}
