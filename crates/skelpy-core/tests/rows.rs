//! What a page reads of the rows it is sent: a view says which fields of a record a window is told, and a program whose
//! page, or a pure, a component, or a function that the page gives a row to, reads another one does not compile
//! (docs/design/views.md).

use skelpy_core::errors::CompileError;
use skelpy_core::errors::kinds::kind_of;
use skelpy_core::package::read::resolve_program;
use skelpy_core::package::{Failure, MapTree};

// `Short` shows two fields of an order, and `Mine` two more, one of them to its owner alone.
const ORDERS: &str = "export record Order { id: Id, owner: Id, total: Int, note: Text, personal phone of owner: Text }
export record Room { id: Id, total: Int }
shared orders: List[Order] = []
export view Short(Order) { allow anyone  id total }
export view Mine(Order) { allow anyone  id total phone note to owner }
export flow short(orders) as Short limit 20
export flow mine(orders) as Mine limit 20
";

const SHORT: &str = "note is not in view Short";
const ADD: &str = "add note to view Short, which sends it to everyone it allows";
const PART: &str = "a row of view Short has id, total of Order, and not all of it";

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

// A screen that draws `drawn`, of a program with what `more` declares.
fn page(more: &str, setup: &str, drawn: &str) -> Result<(), CompileError> {
    let view = format!(
        "<skelpy setup screen home>\n  import app\n  allow anyone\n  {setup}\n</skelpy>\n<template>\n  <main>{drawn}</main>\n</template>\n"
    );
    read(&[("app.sky", &format!("{ORDERS}{more}")), ("Home.skyview", &view)])
}

// A row of `Short` for each order, with what it draws.
fn short(drawn: &str) -> String {
    format!("<p s-for=\"o in app.short key o.id\">{drawn}</p>")
}

fn mine(drawn: &str) -> String {
    short(drawn).replace("app.short", "app.mine")
}

fn passes(more: &str, drawn: &str) {
    if let Err(why) = page(more, "", drawn) {
        panic!("{more}\n{drawn}\n{why}");
    }
}

fn refused(found: Result<(), CompileError>, says: &str, help: &str) {
    let wrong = found.expect_err(says);
    assert_eq!((wrong.reason.as_str(), wrong.all.len().max(1)), (says, 1), "{wrong}");
    assert_eq!(wrong.help.as_deref().unwrap_or(""), help, "{says}");
    assert!(kind_of(says).is_some(), "{says} has no page");
}

#[test]
fn a_pure_reads_a_row_that_has_what_it_reads() {
    for (more, drawn) in [
        ("export pure line(o: Order) -> Text { \"{o.total}\" }", "{app.line(o)}"),
        // Through other pures, of a list of rows, and of what is given of it.
        (
            "pure big(all: List[Order]) -> List[Order] { all.filter(|o| o.total > 3) }
export pure tots(all: List[Order]) -> Int { big(all).sum(|o| o.total) }",
            "{app.tots([o])} {app.tots([])}",
        ),
        ("export pure same(o: Order) -> Order { o }", "{app.same(o).total} {app.same(o) == o}"),
        (
            "export pure walk(o: Order, n: Int) -> Order { if n == 0 { o } else { walk(o, n - 1) } }",
            "{app.walk(o, 3).total}",
        ),
        // A pure given by its name, and a function.
        (
            "export pure big(o: Order) -> Bool { o.total > 3 }
export pure keep(all: List[Order], f: pure(Order) -> Bool) -> List[Order] { all.filter(f) }",
            "{[o].any(app.big)} {app.keep([o], app.big).length()} {app.keep([o], |x| x.total > 1).length()}",
        ),
        // By an interface that the record has.
        (
            "interface Priced { pure price(self) -> Int }
implement Priced for Order { pure price(self) -> Int { self.total } }
export pure most[T: Priced](all: List[T]) -> Int { all.sum(|o| o.price()) }",
            "{app.most([o])}",
        ),
        ("export pure n(o: Order) -> Int { match o { Order { total } -> total } }", "{app.n(o)}"),
    ] {
        passes(more, &short(drawn));
    }
    passes("export pure n(o: Order) -> Text { \"{o.phone}\" }", &mine("{app.n(o)}"));
}

#[test]
fn a_page_does_not_read_what_its_view_does_not_send() {
    let reads = |of: &str| format!("{of} reads note, which is not in view Short");
    refused(page("", "", &short("{o.note}")), SHORT, ADD);
    for (more, drawn, of) in [
        ("export pure line(o: Order) -> Text { \"{o.total} {o.note}\" }", "{app.line(o)}", "line"),
        (
            "pure deep(o: Order) -> Text { o.note }\nexport pure line(o: Order) -> Text { deep(o) }",
            "{app.line(o)}",
            "line",
        ),
        ("export pure n(o: Order) -> Text { match o { Order { note } -> note } }", "{app.n(o)}", "n"),
        ("export pure noted(o: Order) -> Bool { o.note != \"\" }", "{[o].any(app.noted)}", "noted"),
        (
            "interface Named { pure name(self) -> Text }
implement Named for Order { pure name(self) -> Text { self.note } }
export pure all[T: Named](of: List[T]) -> Int { of.sum(|o| o.name().length()) }",
            "{app.all([o])}",
            "Named.name",
        ),
    ] {
        refused(page(more, "", &short(drawn)), &reads(of), ADD);
    }
    refused(page("export pure same(o: Order) -> Order { o }", "", &short("{app.same(o).note}")), SHORT, ADD);
    let keep = "export pure keep(all: List[Order], f: pure(Order) -> Bool) -> List[Order] { all.filter(f) }";
    refused(page(keep, "", &short("{app.keep([o], |x| x.note == \"\").length()}")), SHORT, ADD);
    // Two rows are the same when each field is, and one is copied whole.
    refused(
        page("export pure eq(a: Order, b: Order) -> Bool { a == b }", "", &short("{app.eq(o, o)}")),
        "eq reads owner, which is not in view Short",
        "add owner to view Short, which sends it to everyone it allows",
    );
    refused(
        page("export pure up(o: Order) -> Order { Order { ..o, total: 3 } }", "", &short("{app.up(o).total}")),
        "up takes Order, and is not read with a row of view Short",
        "with it, Order is written from another Order, and o is Short",
    );
    // Nor does it work out in the window, as a preview, what reads a collection, of which it has no more than the rows.
    let all = "export pure all() -> Int { orders.sum(|o| o.note.length()) }
export pure of(id: Id) -> Int { if orders[id] is some(o) { o.note.length() } else { 0 } }";
    for (drawn, of) in [("app.all()", "all"), ("app.of(o.id)", "of")] {
        for drawn in [format!("{{{drawn}}}"), format!("{{preview {drawn}}}")] {
            refused(
                page(all, "", &short(&drawn)),
                &format!("{of} reads orders, a collection, and a screen reads its rows through a flow"),
                "pass the pure the rows of a flow, or keep a total that an effect writes",
            );
        }
    }
    refused(
        page("export pure n(o: Order) -> Text { o.note }", "", &mine("{app.n(o)}")),
        "n reads note, which view Mine shows only to owner",
        "take the rows as the view shows them, of the kind Mine, where note is an Option",
    );
}

#[test]
fn a_view_is_the_kind_of_its_rows() {
    passes(
        "export pure s(o: Short) -> Text { \"{o.total}\" }
export pure t(all: List[Short]) -> Option[Short] { all.first() }
export pure n(o: Short) -> Int { match o { Short { total: 3 } -> 1, Order { total } -> total } }",
        &short("{app.s(o)} {app.t([o]) is some} {app.n(o)}"),
    );
    passes("export pure n(o: Mine) -> Text { o.note.default(\"\") }", &mine("{app.n(o)}"));
    refused(page("export pure s(o: Short) -> Text { \"{o.note}\" }", "", &short("{app.s(o)}")), SHORT, ADD);
    // A component's prop, and an own value, which a window makes again when the row goes.
    let line =
        "<skelpy setup>\n  import app\n  props(o: app.Short)\n</skelpy>\n<template><b>{o.total}</b></template>\n";
    let home = "<skelpy setup screen home>\n  import app\n  import Line\n  allow anyone\n  own picked: Option[app.Short] = none\n</skelpy>
<template><main><Line s-for=\"o in app.short key o.id\" :o=\"o\" /><button type=\"button\" s-for=\"o in app.short key o.id\" @click=\"picked = some(o)\">x</button><i s-if=\"picked is some(p)\">{p.total}</i></main></template>\n";
    if let Err(why) = read(&[("app.sky", ORDERS), ("Home.skyview", home), ("Line.skyview", line)]) {
        panic!("{why}");
    }
    let line = line.replace("o.total", "o.note");
    refused(read(&[("app.sky", ORDERS), ("Home.skyview", home), ("Line.skyview", &line)]), SHORT, ADD);
}

#[test]
fn a_row_of_a_view_is_not_kept_or_sent() {
    let kept = "Short is a view, whose rows a window reads, and is not kept or sent";
    for more in ["shared x: List[Short] = []", "effect e(o: Short) { allow anyone }", "record W { o: Short }"] {
        refused(page(more, "", &short("{o.total}")), kept, "its rows are of the record Order");
    }
    refused(
        page("", "local picked: Option[app.Short] = none", &short("{o.total}")),
        "picked keeps a row of view Short, which changes on the server",
        "keep which row it is, picked: Option[Id] = none, and read the row where a for draws it",
    );
    let button = |does: &str| short(&format!("<button type=\"button\" @click=\"{does}\">x</button>"));
    refused(
        page("", "local picked: Option[app.Order] = none", &button("picked = some(o)")),
        "picked is Option[Order], found Option[Short]",
        PART,
    );
    refused(
        page("export effect pay(o: Order) { allow anyone  orders[o.id].total <- 0 }", "", &button("app.pay(o)")),
        "o of pay is Order, found Short",
        &format!("{PART}: give its id, and read the row in the effect"),
    );
}

#[test]
fn a_loop_of_a_page_names_the_parts_of_each_row() {
    let each = |head: &str, drawn: &str| format!("<p s-for=\"{head}\">{drawn}</p>");
    let pairs = "export pure pairs(n: Int) -> List[(Int, (Text, List[Int]))] { [(n, (\"a\", [1, 2]))] }
shared rooms: List[Room] = []
export view Place(Room) { allow anyone  id total }
export flow places(rooms) as Place limit 20";
    for (head, drawn) in [
        ("app.Order { id, total } in app.short key id", "{total}"),
        ("app.Short { id, total: n } in app.short key id", "{n}"),
        // A view that shows all of its record names its rows too.
        ("app.Place { id, total } in app.places key id", "{total}"),
        // A part that is a list is walked inside, and a name of a part is any the page does not have.
        ("(n, (said, all)) in app.pairs(2) key n", "{said}<i s-for=\"one in all key one\">{one} of {n}</i>"),
        ("(short, (_, all)) in app.pairs(2) key short", "<i s-for=\"n in all key n\">{n + short}</i>"),
        // A key of two values, between parentheses.
        ("(n, (said, _)) in app.pairs(2) key (n, said)", "{said}"),
    ] {
        passes(pairs, &each(head, drawn));
    }
    let wrong = |head: &str, says: &str, help: &str| {
        refused(page(pairs, "local count = 0", &each(head, "{count}")), says, help);
    };
    wrong("app.Order { id, note } in app.short key id", SHORT, ADD);
    wrong(
        "app.Room { id, total } in app.short key id",
        "Room { id, total } is not a shape of Short",
        "Short { id, total }",
    );
    wrong(
        "app.Order { id, total: count } in app.short key id",
        "count is already made here, and a loop variable of that name would hide it",
        "use another name for the loop variable",
    );
    wrong(
        "app.Order { id, total: 3 } in app.short key id",
        "3 may not be what is there, and a name is given to what always is",
        "ask for it with a match, or with is: if found is (app.Order { id, total: 3 }) { ... }",
    );
    let set = "<button type=\"button\" @click=\"total = 3\">x</button>";
    refused(
        page("", "", &each("app.Order { id, total } in app.short key id", set)),
        "total is not a local or a presence of screen Home",
        "call an effect to change shared state",
    );
}

// A `local` and a `presence` start on the server, before their window is there, so from no row and nothing of the device.
#[test]
fn what_a_page_keeps_starts_from_what_the_server_has() {
    let more = "export shared seats = 3
export pure phones(who: Id) -> Int { orders.count(|o| o.owner == who) }
export pure left(asked: Int) -> Int { seats - asked }";
    let before = ", and a local or a presence starts before, on the server";
    let help = "an own value starts in the window, own name = ..., and a derived one follows what it reads";
    for (start, says, help) in [
        ("app.short.count()", format!("short is a flow, whose rows a window has once it is there{before}"), help),
        ("offline", format!("offline is on the device{before}"), help),
        (
            "app.phones(caller)",
            "phones reads orders, a collection, and a screen reads its rows through a flow".into(),
            "pass the pure the rows of a flow, or keep a total that an effect writes",
        ),
    ] {
        for word in ["local", "presence"] {
            refused(page(more, &format!("{word} x = {start}"), "{x}"), &says, help);
        }
    }
    assert!(page(more, "local x = app.left(1) + app.seats", "{x}").is_ok());
    assert!(page(more, "own x = app.short.count()", "{x}").is_ok());
    assert_eq!(kind_of(&format!("offline is on the device{before}")), Some("window-start"));
}
