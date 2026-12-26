//! What a template draws of its texts and its blank space, which is what a browser shows of them, and the kinds that the
//! own values of a page say.

use skelpy_core::package::read::resolve_program;
use skelpy_core::package::{Failure, MapTree};
use skelpy_core::syntax::ast::{ItemKind, Part, Ui, UiKind};
use skelpy_core::syntax::show::show_written;
use skelpy_core::syntax::view::parse_view;

// The markup of what is drawn, each element by its tag alone and an `if` between brackets.
fn markup(nodes: &[Ui]) -> String {
    let each = nodes.iter().map(|node| match &node.kind {
        UiKind::Text(parts) => parts
            .iter()
            .map(|part| match part {
                Part::Lit(text) => text.clone(),
                Part::Expr(e) => format!("{{{}}}", show_written(e)),
            })
            .collect(),
        UiKind::El(el) => format!("<{0}>{1}</{0}>", el.tag, markup(&el.children)),
        UiKind::If { then, els, .. } => format!("[{}|{}]", markup(then), markup(els)),
        UiKind::For { children, .. } => format!("({})", markup(children)),
        _ => "?".to_string(),
    });
    each.collect()
}

fn drawn(template: &str) -> String {
    let file =
        format!("<skelpy setup screen home>\nallow anyone\n</skelpy>\n<template>\n<p>{template}</p>\n</template>\n");
    let items = parse_view(&file, &"Home.skyview".into()).unwrap_or_else(|why| panic!("{template}: {why}"));
    let shown = items.iter().find_map(|item| match &item.kind {
        ItemKind::Screen(screen) => Some(markup(&screen.ui)),
        _ => None,
    });
    let shown = shown.expect("a screen");
    shown.strip_prefix("<p>").and_then(|shown| shown.strip_suffix("</p>")).expect("the root").to_string()
}

#[test]
fn a_space_between_two_elements_of_a_line_is_shown() {
    for (written, shown) in [
        ("<b>Cable</b> <i>metre</i>", "<b>Cable</b> <i>metre</i>"),
        ("<b>Cable</b><i>metre</i>", "<b>Cable</b><i>metre</i>"),
        // A line that ends between two elements lays the file out.
        ("\n  <b>one</b>\n  <i>two</i>\n", "<b>one</b><i>two</i>"),
        ("\n  <b>one</b> <!-- why -->\n  <i>two</i>\n", "<b>one</b><i>two</i>"),
        // Blank space at either end of an element is of no text.
        (" <b>one</b> ", "<b>one</b>"),
        // In a text a line is a space, at its ends too.
        ("one\n  <b>two</b>\n  three\n", "one <b>two</b> three "),
        // A comment is nothing, and what is around it stays.
        ("one<!-- why --> two", "one two"),
        ("<b>one</b> <!-- why --> <i>two</i>", "<b>one</b> <i>two</i>"),
        ("<b>one</b> <!-- why -->two", "<b>one</b> two"),
        ("<b>one</b><!-- why --><i>two</i>", "<b>one</b><i>two</i>"),
        // One `if` stands in one place, whatever is between its elements.
        (
            "<b s-if=\"1 > 2\">x</b> <b s-else-if=\"2 > 1\">y</b> <b s-else>z</b> <i>w</i>",
            "[<b>x</b>|[<b>y</b>|<b>z</b>]] <i>w</i>",
        ),
        // What does not break a line is no blank space to HTML.
        ("a\u{a0} \u{a0}b", "a\u{a0} \u{a0}b"),
        ("<b>a</b>\u{a0}<b>b</b>", "<b>a</b>\u{a0}<b>b</b>"),
    ] {
        assert_eq!(drawn(written), shown, "{written}");
    }
}

#[test]
fn a_pre_shows_each_space_and_line_as_it_is_written() {
    assert_eq!(
        drawn("<pre>\none  two\n  {1 + 2}  <b> three  </b>\n\n</pre>"),
        "<pre>one  two\n  {1 + 2}  <b> three  </b>\n\n</pre>"
    );
    assert_eq!(drawn("<pre>\n\n  one</pre> <b>  two  </b>"), "<pre>\n  one</pre> <b> two </b>");
}

fn page(setup: &str, drawn: &str) -> String {
    let mut tree = MapTree::default();
    let home = format!(
        "<skelpy setup screen home>\n  import app\n  allow anyone\n  {setup}\n</skelpy>\n<template>\n  <main>{drawn}</main>\n</template>\n"
    );
    let app = "export shared length = 2.5\n";
    tree.files.insert("sky.json".into(), r#"{ "name": "t", "version": "0.1.0", "main": "app.sky" }"#.into());
    tree.files.insert("app.sky".into(), app.into());
    tree.files.insert("Home.skyview".into(), home);
    match resolve_program(app, &tree, "app.sky", false).0 {
        Ok(_) => String::new(),
        Err(Failure::Mistake(mistake)) => mistake.reason,
        Err(Failure::Said(why)) => panic!("{why}"),
    }
}

// `own at: TimeOfDay = "09:30"` and `derived` say the kind of what they hold, as a `let` does, whether or not the page
// reads it.
#[test]
fn an_own_value_and_a_derived_one_say_their_kind() {
    let hours = "{at.hour()}{many}";
    let one = "own at: TimeOfDay = \"09:30\"\n  derived many: Option[Int] = some(3)";
    assert_eq!(page(one, "{at.hour()}{many.default(0)}"), "");
    assert_eq!(page("own at: TimeOfDay = \"09:30\"", ""), "");
    for (setup, drawn, says) in [
        ("own at: TimeOfDay = \"9:3\"", "", "9:3 is not a time of day"),
        ("own at: Int = \"a\"\n  own many = 1", hours, "at is Int, found Text"),
        ("derived many: Int = app.length", "", "many is Int, found Decimal"),
        ("derived many: Int = app.length", "{many}", "many is Int, found Decimal"),
        ("own at: Hour = 9", "", "unknown type Hour"),
    ] {
        assert_eq!(page(setup, drawn), says, "{setup}");
    }
}
