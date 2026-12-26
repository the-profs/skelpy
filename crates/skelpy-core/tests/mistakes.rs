//! The mistakes of syntax of a file, told together: a mistake hides what is after it in its own declaration, line of a
//! setup, or element, and no other, and what follows one is not told as another.

use skelpy_core::check::compile::compile;
use skelpy_core::errors::Result;
use skelpy_core::syntax::ast::Item;
use skelpy_core::syntax::parser::parse;
use skelpy_core::syntax::view::parse_view;

fn told(read: Result<Vec<Item>>) -> Vec<String> {
    let Err(err) = read else { return Vec::new() };
    let all = err.into_each();
    all.iter().map(|err| format!("{}:{} {}", err.span.line, err.span.col, err.reason)).collect()
}

fn module(source: &str) -> Vec<String> {
    told(parse(source, None))
}

#[test]
fn each_declaration_with_a_mistake_is_told() {
    let source = "effect add( {
  allow anyone
  count <- count + 1
}
shared count = 0
pure twice(n: Int) -> Int { n * }
record Item {
  id Id
}
test \"it adds\" {
  add(
}
";
    let all = [
        "1:13 expected a name, found {",
        "6:33 expected an expression, found }",
        "8:6 expected :, found Id",
        "12:1 expected an expression, found }",
    ];
    assert_eq!(module(source), all);
}

#[test]
fn a_brace_that_is_missing_or_too_many_is_one_mistake() {
    let missing = "effect one() {
  allow anyone
  if ready {
    count <- 1
}
effect two() {
  allow anyone
  count <- 2
}
export pure three() -> Int { 3
import other
";
    assert_eq!(module(missing).len(), 2, "{:?}", module(missing));
    let many = "effect one() {
  allow anyone
}
}
effect two() {
  allow anyone
}
";
    assert_eq!(module(many), ["4:1 unexpected }"]);
}

#[test]
fn what_follows_a_mistake_and_starts_no_declaration_is_of_the_mistake() {
    // Lines that are not set in, as one pasted, and words that are none of the language.
    let source = "effect add( {
allow anyone
count <- count + 1
}
function sub() {
return 1
}
pure one() -> Int { 1 }
class Item {
}
";
    assert_eq!(module(source), ["1:13 expected a name, found {", "9:1 unexpected class"]);
    // A declaration set in further than the one with the mistake is a part of it.
    assert_eq!(module("record A {\n  id Id\n  view: Int\n}\n"), ["2:6 expected :, found Id"]);
}

#[test]
fn a_mistake_that_is_read_past_is_told_with_those_that_are_not() {
    let source = "pure a(n: Int) -> Bool { n == 1 && n == 2 }\npure b( { 1 }\npure c(n: Int) -> Bool { !n }\n";
    let lines: Vec<String> = module(source).iter().map(|said| said[..1].to_string()).collect();
    assert_eq!(lines, ["1", "2", "3"]);
}

#[test]
fn a_mistake_in_a_hole_of_a_text_is_told_as_one_outside_is() {
    let source = "pure a() -> Text { \"{of(|xs: List<Int>| 1)}\" }";
    assert_eq!(module(source), ["1:34 a kind takes what it holds in brackets, not in < >"]);
}

// Each name that takes the place of another is said where it is made, and nothing that is so only because of it.
#[test]
fn each_name_that_hides_another_is_told_and_is_read_as_what_it_is_made_for() {
    let source = "record Card { id: Id  face: Text  worth: Int }
shared deck: List[Card] = []
pure c() -> Int { 1 }
pure high(c: Card) -> Bool { c.worth > 3 }
pure all() -> List[Card] { deck.filter(|c| c.worth > 3) }
effect add(c: Card, now: Int, now: Int) locks deck {
  allow anyone
  let worth = c.worth
  deck[c.id] <- c
}
";
    let hides = |what: &str| format!("c is already a pure, and a {what} of that name would hide it");
    let now = "now is the time of the event an effect makes, and a parameter cannot take its name";
    assert_eq!(
        told(parse(source, None).and_then(compile).map(|_| Vec::new())),
        [
            format!("4:11 {}", hides("parameter")),
            format!("5:41 {}", hides("function's variable")),
            format!("6:12 {}", hides("parameter")),
            format!("6:21 {now}"),
            format!("6:31 {now}"),
        ]
    );
}

#[test]
fn each_line_of_a_setup_and_each_element_with_a_mistake_is_told() {
    let source = "<skelpy setup screen home>
  import app
  local q =
  local r = 2
  derived s = r +
</skelpy>

<template>
  <main>
    <p s-if=\"q ==\">a</p>
    <p s-else>{1 +}</p>
    <a @clack=\"x\"><b>{y +}</b></a>
    <i s-for=\"x of y\">x</i>
    <p s-else>b</p>
    {r} and {r *}
  </main>
</template>
";
    let found = told(parse_view(source, &"Home.skyview".into()));
    let lines: Vec<&str> = found.iter().map(|said| said.split(':').next().unwrap()).collect();
    assert_eq!(lines, ["4", "6", "10", "11", "12", "13", "14", "15"], "{found:#?}");
}
