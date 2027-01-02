//! The compiler of screens, by what it writes and by what it leaves. What a written screen draws is held to the window
//! of today elsewhere, page by page (scripts/screens.ts): here, that a template becomes the module it should.

use skelpy_core::check::program::Program;
use skelpy_core::package::MapTree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_front::{Left, Opens, build, screen, served};

// A program of one file and its views, each by its path.
fn program(source: &str, views: &[(&str, &str)]) -> Program {
    let mut tree = MapTree::default();
    let manifest = r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#;
    tree.files.insert("sky.json".to_string(), manifest.to_string());
    tree.files.insert("app.sky".to_string(), source.to_string());
    for (path, text) in views {
        tree.files.insert((*path).to_string(), (*text).to_string());
    }
    let (made, _) = resolve_program(&read_source(source), &tree, "app.sky", false);
    made.unwrap_or_else(|errors| panic!("the program compiles: {errors:?}"))
}

// A view that is the screen `Page`, with what its setup says and its template.
fn page(setup: &str, template: &str) -> String {
    format!("<skelpy setup screen home>\n{setup}</skelpy>\n\n<template>\n{template}\n</template>\n")
}

// A shelf of jars: two values every window has, the rows of a flow, and an effect.
const SHELF: &str = "export enum Kind { Jam Honey }
export record Jar { id: Id, label: Text, open: Bool, link: Text, note: Option[Text] }
export view Card(Jar) {
  allow anyone
  id
  label
  open
  link
  note
}
shared jars: List[Jar] = []
export shared count = 0
export shared name = \"shelf\"
flow shelf(jars) as Card limit 50
effect add(label: Text) {
  allow anyone
  count <- count + 1
}
";

// The module of the screen `Page` of the shelf, whose view has this setup and this template.
fn written(setup: &str, template: &str) -> String {
    let prog = program(SHELF, &[("Page.skyview", &page(setup, template))]);
    let module = screen(&prog, "Page", "./runtime").unwrap_or_else(|left| panic!("the screen is compiled: {left:?}"));
    // A name a module said twice at its top is one a browser reads none of it for.
    let top = module.lines().take_while(|line| !line.starts_with("export "));
    let consts = top.filter_map(|line| line.strip_prefix("const "));
    let mut names: Vec<&str> = consts.filter_map(|line| line.split([' ', '=']).next()).collect();
    names.sort_unstable();
    assert!(names.windows(2).all(|two| two[0] != two[1]), "{names:?}:\n{module}");
    module
}

// What of such a screen is not compiled.
fn left(setup: &str, template: &str) -> Vec<Left> {
    let prog = program(SHELF, &[("Page.skyview", &page(setup, template))]);
    screen(&prog, "Page", "./runtime").expect_err("the screen is not compiled")
}

// Each of these is in the module, as it is written here.
#[track_caller]
fn holds(module: &str, all: &[&str]) {
    for one in all {
        assert!(module.contains(one), "the module has no `{one}`:\n{module}");
    }
}

#[test]
fn a_screen_is_a_module_that_copies_its_template_and_writes_what_a_change_reaches() {
    assert_eq!(
        written("", "  <main><p>{count} jars</p></main>"),
        "import { N, cost } from \"./runtime/values.js\"\n\
         import { S, T } from \"./runtime/front.js\"\n\
         const t0=T('<main><p> </p></main>')\n\
         export const reads=[\"=count\"]\n\
         export const params=[]\n\
         export const starts={}\n\
         export const draw=(w)=>{const e=w.e;let t,l0;const n1=t0.cloneNode(true),n2=n1.firstChild,n0=n2.firstChild\n\
         const k={a:n1,b:n1,p(d){\n\
         if(d&2)try{cost(8);(t=S(N(e, \"count\"))+\" jars\")!==l0&&(n0.data=l0=t)}catch(x){w.x(x)}\n\
         }};k.p(-1);return k}\n"
    );
}

#[test]
fn a_part_is_drawn_again_when_what_it_reads_is_among_what_changed() {
    let module = written("", "  <main><p>{count} of {name}</p><p>{name}</p><p>fixed</p><p>{1 + 1}</p></main>");
    // What never changes is in the template, and each text a part writes is a space there.
    holds(&module, &["const t0=T('<main><p> </p><p> </p><p>fixed</p><p> </p></main>')"]);
    // Each thing a screen reads of its window has a bit, in the order it is first read: the first is the second bit.
    holds(&module, &["export const reads=[\"=count\",\"=name\"]"]);
    holds(&module, &["if(d&6)try{cost(12);(t=S(N(e, \"count\"))+\" of \"+S(N(e, \"name\")))!==l0&&(n0.data=l0=t)}"]);
    holds(&module, &["if(d&4)try{cost(8);(t=S(N(e, \"name\")))!==l1&&(n1.data=l1=t)}"]);
    // What reads nothing that changes is drawn once, with the first bit, which a block is always made with.
    holds(&module, &["if(d&1)try{cost(16);(t=S(add(1, 1)))!==l2&&(n2.data=l2=t)}"]);
    assert_eq!(module.matches("if(d&").count(), 3, "{module}");
}

#[test]
fn two_texts_one_after_the_other_are_kept_apart() {
    // A comment of the view ends a text: HTML would read the two as one node, so a place is held between them.
    holds(&written("", "  <main><p>one<!-- then --> {count}</p></main>"), &["T('<main><p>one<!> </p></main>')"]);
    let module = written("", "  <main><p>{count}<!-- then -->{name}</p></main>");
    holds(&module, &["T('<main><p> <!> </p></main>')", "n0=n3.firstChild,n1=n0.nextSibling.nextSibling"]);
}

#[test]
fn what_comes_and_goes_is_put_before_what_follows_it() {
    // Before the element that follows it, which is held for that.
    let module = written("", "  <main><b s-if=\"count > 0\">some</b><p>after</p></main>");
    holds(&module, &["const t0=T('<b>some</b>')", "const t1=T('<main><p>after</p></main>')"]);
    holds(&module, &["const n1=t1.cloneNode(true),n0=n1.firstChild", "const b0=when(n1,n0,still(t0),null)"]);
    // The condition is a part: it is asked again when what it reads changed, and the side it turns to is told.
    holds(&module, &["if(d&2){try{cost(16);l0=B(gt(N(e, \"count\"), 0))}catch(x){w.x(x)}b0(l0,d)}"]);
    // At the end of its element, it is put at the end; and each side is a block of its own.
    let module = written("", "  <main><p>before</p><b s-if=\"count > 0\">some</b><i s-else>none</i></main>");
    holds(&module, &["const t2=T('<main><p>before</p></main>')", "const b0=when(n0,null,still(t0),still(t1))"]);
    // Before a text, a place is held for it.
    let module = written("", "  <main><b s-if=\"count > 0\">some</b> after</main>");
    holds(&module, &["const t1=T('<main><!> after</main>')", "const b0=when(n1,n0,still(t0),null)"]);
}

#[test]
fn a_row_is_a_block_given_its_value_again_and_kept_by_its_key() {
    let module = written(
        "",
        "  <main><ul><li s-for=\"jar in shelf key jar.id\">{jar.label} of {count}\
         <b s-if=\"jar.note is some(said)\">{said} {count}</b></li></ul></main>",
    );
    // The rows of a flow are held by the window under the name of the flow, and have a bit as a value has.
    holds(&module, &["export const reads=[\"*shelf\",\"=count\"]", "l0=R(w.r,\"shelf\")"]);
    // The list is asked again when the rows changed; a row is told when the rows did or what it reads outside did.
    holds(&module, &["if(d&6){if(d&2)try{cost(4);l0=R(w.r,\"shelf\")}catch(x){w.x(x)}try{b0(l0,d)}catch(x){w.x(x)}}"]);
    // A row is a function of its value, followed by the key of a row and by the bits of what a row reads outside.
    holds(&module, &["const b0=each(n0,null,(v0)=>{", "},(v0)=>(cost(12),K(field(v0, \"id\"))),4)"]);
    // It is given its value again each time it is drawn, and what reads the row is drawn with the first bit.
    holds(&module, &["p(d,c){v0=c;", "k.p(-1,v0);return k}"]);
    holds(
        &module,
        &["if(d&5)try{cost(16);(t=S(field(v0, \"label\"))+\" of \"+S(N(e, \"count\")))!==l0&&(n0.data=l0=t)}"],
    );
    // What a condition found is bound in the side drawn when it holds, which is told when the condition was asked
    // again that what is bound around it may be another value.
    holds(
        &module,
        &["if(d&5){if(d&1)try{cost(16);l1=((x0 = field(v0, \"note\")) instanceof Some && (x1 = x0.value, true))}\
           catch(x){w.x(x)}b0(l1,d&1?d|1:d)}"],
    );
    holds(&module, &["if(d&5)try{cost(12);(t=S(x1)+\" \"+S(N(e, \"count\")))!==l0&&(n0.data=l0=t)}"]);
    // A list that is computed is a part as any other, and rows with no key are kept by their places.
    let module = written("", "  <main><p s-for=\"n in 0..count\">{n}</p></main>");
    holds(&module, &["l0=range(0, N(e, \"count\"))", "},0,0)", "if(d&1)try{cost(8);(t=S(v0))!==l0&&(n0.data=l0=t)}"]);
}

#[test]
fn an_attribute_that_never_changes_is_in_the_template_and_one_that_does_is_a_part() {
    let module = written(
        "",
        "  <main><ul><li s-for=\"jar in shelf key jar.id\" class=\"jar\" :title=\"jar.label\" :data-open=\"jar.open\" \
         :aria-expanded=\"jar.open\" data-at=\"jar {jar.label}\"><a :href=\"jar.link\">more</a></li></ul></main>",
    );
    holds(&module, &["const t0=T('<li class=\"jar\"><a>more</a></li>')"]);
    // An attribute given a value is there with what the value shows, or is not there.
    holds(&module, &["(t=G(field(v0, \"label\")))!==l0&&A(n0,\"title\",l0=t)"]);
    holds(&module, &["(t=G(field(v0, \"open\")))!==l1&&A(n0,\"data-open\",l1=t)"]);
    // One of ARIA says `true` or `false`.
    holds(&module, &["(t=G(field(v0, \"open\"),1))!==l2&&A(n0,\"aria-expanded\",l2=t)"]);
    // One written with holes is the text of its parts.
    holds(&module, &["(t=\"jar \"+S(field(v0, \"label\")))!==l3&&A(n0,\"data-at\",l3=t)"]);
    // An address is one a page may follow, or is not set, in whatever letters its name is written.
    holds(&module, &["(t=U(G(field(v0, \"link\"))))!==l4&&A(n1,\"href\",l4=t)"]);
    holds(
        &written("", "  <main><a :HREF=\"name\">shelf</a></main>"),
        &["(t=U(G(N(e, \"name\"))))!==l0&&A(n0,\"HREF\",l0=t)"],
    );
    // Two attributes that are one, a class and what a component's root is given, are in the template when neither
    // changes, and a part when one does.
    let lid = "<skelpy setup>\n</skelpy>\n\n<template>\n  <p class=\"lid\">a lid</p>\n</template>\n";
    let home =
        page("  import ui.Lid\n", "  <main><Lid class=\"wide\" /><p class=\"jar\" :class=\"name\">shelf</p></main>");
    let prog = program(SHELF, &[("Page.skyview", &home), ("ui/Lid.skyview", lid)]);
    let module = screen(&prog, "Page", "./runtime").expect("it is compiled");
    holds(&module, &["T('<main><p class=\"lid wide\">a lid</p><p>shelf</p></main>')"]);
    holds(&module, &["if(d&2)try{cost(8);(t=\"jar \"+S(N(e, \"name\")))!==l0&&A(n0,\"class\",l0=t)}"]);
    assert_eq!(module.matches("if(d&").count(), 1, "{module}");
}

#[test]
fn what_an_element_does_is_a_function_the_page_calls_with_the_names_as_they_are_then() {
    let module = written(
        "",
        "  <main><button @click=\"add(name)\">add</button><input aria-label=\"label\" @input=\"add(name)\" />\
         <button @click=\"go Page\">again</button><button @click=\"back\">back</button>\
         <button @click=\"add(name) when count > 0\">more</button></main>",
    );
    holds(&module, &["n0.$click=()=>{cost(8);w.c(\"add\",[N(e, \"name\")],n0)}"]);
    // A call made as a person types says so, which lets the one before it go.
    holds(&module, &["n1.$input=()=>{cost(8);w.c(\"add\",[N(e, \"name\")],n1,1)}"]);
    holds(&module, &["n2.$click=()=>{cost(4);w.g(\"Page\",[])}", "n3.$click=()=>{cost(4);w.b()}"]);
    // With `when`, nothing is done while the condition does not hold.
    holds(&module, &["n4.$click=()=>{cost(20);if(!B(gt(N(e, \"count\"), 0)))return;w.c(\"add\",[N(e, \"name\")],n4)}"]);
    // An event reads nothing for the page to draw: the screen has no part.
    assert_eq!(module.matches("if(d&").count(), 0, "{module}");
}

#[test]
fn a_tag_a_screen_names_is_made_once_beside_the_templates_of_the_screen() {
    let module = written(
        "  import app { Honey, Jam, Kind }\n  local best: Kind = Jam\n",
        "  <main><button @click=\"best = Honey\">honey</button><p s-if=\"best == Honey\">{best}</p></main>",
    );
    holds(&module, &["const c0 = new Tag(\"Jam\")", "const c1 = new Tag(\"Honey\")", "const t0=", "const t1="]);
    holds(&module, &["\"best\":(e,w)=>c0", "w.s(\"best\",c1)"]);
}

#[test]
fn another_screen_is_opened_with_what_it_is_given() {
    let ledge = "<skelpy setup screen>\n  params(label: Text, place: Int)\n</skelpy>\n\n\
                 <template>\n  <main><p>{label} {place}</p></main>\n</template>\n";
    let start = page("", "  <main><button @click=\"go Ledge(name, count + 1)\">open</button></main>");
    let prog = program(SHELF, &[("Page.skyview", &start), ("Ledge.skyview", ledge)]);
    // The values are worked out when the person asks, in the order the screen names what it is given.
    let module = screen(&prog, "Page", "./runtime").unwrap_or_else(|left| panic!("the screen is compiled: {left:?}"));
    holds(&module, &["n0.$click=()=>{cost(20);w.g(\"Ledge\",[N(e, \"name\"), add(N(e, \"count\"), 1)])}"]);
    // The screen that is opened says the names it takes them by, which it reads as any value of the window.
    let module = screen(&prog, "Ledge", "./runtime").unwrap_or_else(|left| panic!("the screen is compiled: {left:?}"));
    holds(&module, &["export const reads=[\"=label\",\"=place\"]", "export const params=[\"label\",\"place\"]"]);
}

#[test]
fn a_block_reads_what_the_blocks_inside_it_read() {
    // The name is read two sides in, by neither of the two around it: the part of each of them that draws the side
    // inside it is drawn again when the name changes, or the change would never come to what shows it.
    let module = written("", "  <main><div s-if=\"count > 0\"><p s-if=\"count > 1\">{name}</p></div></main>");
    holds(
        &module,
        &[
            "if(d&4)try{cost(8);(t=S(N(e, \"name\")))!==l0&&(n0.data=l0=t)}catch(x){w.x(x)}",
            "if(d&6){if(d&2)try{cost(16);l0=B(gt(N(e, \"count\"), 1))}catch(x){w.x(x)}b0(l0,d)}",
            "if(d&6){if(d&2)try{cost(16);l0=B(gt(N(e, \"count\"), 0))}catch(x){w.x(x)}b0(l0,d)}",
        ],
    );
}

#[test]
fn a_control_bound_to_a_text_gives_what_is_typed_and_shows_the_value() {
    let module = written(
        "  local search = name\n",
        "  <main><input aria-label=\"search\" s-model=\"search\" s-live=\"300.ms\" @input=\"add(search)\" />\
         <form s-form @submit=\"add(search)\"><input aria-label=\"again\" s-model=\"search\" /></form>\
         <button @click=\"search = name\">reset</button></main>",
    );
    holds(&module, &["export const reads=[\"=search\",\"=name\"]"]);
    holds(&module, &["n0.$model=(v)=>w.s(\"search\",v)", "if(d&2)try{C(n0,S(N(e, \"search\")))}catch(x){w.x(x)}"]);
    // How long a call made as a person types waits, in milliseconds.
    holds(&module, &["n0.$live=300"]);
    // A form gives each value an input inside it is bound to what the value starts as, when a call of it commits.
    holds(&module, &["n1.$submit=()=>{cost(8);w.c(\"add\",[N(e, \"search\")],n1)}"]);
    holds(&module, &["n1.$form=()=>{cost(8);w.s(\"search\",N(e, \"name\"))}"]);
    // A value given to a name the window keeps is told to the window.
    holds(&module, &["n3.$click=()=>{cost(8);w.s(\"search\",N(e, \"name\"))}"]);
}

#[test]
fn what_a_window_keeps_starts_as_a_function_by_its_name() {
    let view = "<skelpy setup screen home>\n  params(first: Int, second: Text)\n  local third = first + 1\n  \
                local fourth = if third > 2 { second } else { name }\n</skelpy>\n\n\
                <template>\n  <main>{third} {fourth}</main>\n</template>\n";
    let module = screen(&program(SHELF, &[("Page.skyview", view)]), "Page", "./runtime").expect("it is compiled");
    holds(&module, &["export const params=[\"first\",\"second\"]"]);
    // Each is computed from what holds the names the window has by then, in the order they are written.
    holds(
        &module,
        &["export const starts={\"third\":(e,w)=>add(N(e, \"first\"), 1),\
           \"fourth\":(e,w)=>(B(gt(N(e, \"third\"), 2)) ? N(e, \"second\") : N(e, \"name\"))}"],
    );
    holds(&module, &["export const reads=[\"=fourth\",\"=third\"]"]);
}

#[test]
fn an_own_value_is_a_variable_of_the_block_its_instance_is_drawn_in() {
    let toggle = "<skelpy setup>\n  own open = false\n</skelpy>\n\n<template>\n  \
                  <button type=\"button\" :data-open=\"open\" @click=\"open = not open\">toggle</button>\n</template>\n";
    let home = page(
        "  import ui.Toggle\n",
        "  <main><section><Toggle /></section><p s-for=\"n in 0..count\"><Toggle /></p></main>",
    );
    let prog = program(SHELF, &[("Page.skyview", &home), ("ui/Toggle.skyview", toggle)]);
    let module = screen(&prog, "Page", "./runtime").expect("it is compiled");
    // It starts once, when the block is made, and the window draws again what reads it when it is given a value.
    holds(
        &module,
        &["n0=n2.firstChild\ntry{cost(8);o0=false}catch(x){w.x(x)}\nn0.$click=()=>{cost(12);(o0=not(o0),w.d(2))}\n"],
    );
    holds(&module, &["if(d&2)try{cost(8);(t=G(o0))!==l0&&A(n0,\"data-open\",l0=t)}"]);
    // Each row of a list has its own, which a row reads as it reads what is outside it.
    holds(
        &module,
        &[
            "(v0)=>{let t,l0,o1;",
            "n0=n1.firstChild\ntry{cost(8);o1=false}catch(x){w.x(x)}\nn0.$click=",
            "(o1=not(o1),w.d(8))",
            "},0,8)",
        ],
    );
    holds(&module, &["export const reads=[\"$o0\",\"=count\",\"$o1\"]"]);
}

#[test]
fn a_heading_or_a_title_says_that_the_name_of_the_page_changed() {
    let module = written("", "  <main><h1>{name}</h1><p>{name}</p></main>");
    holds(&module, &["const k={a:n2,b:n2,n:1,p(d){", "(n0.data=l0=t,named())", "(n1.data=l1=t)}"]);
    // A block that holds one is never a copy and no more, even when nothing in it changes.
    let module = written("", "  <main><h1 s-if=\"count > 0\">Shelf</h1></main>");
    holds(
        &module,
        &["when(n0,null,()=>{const n0=t0.cloneNode(true)\nconst k={a:n0,b:n0,n:1,p(d){\n}};k.p(-1);return k},null)"],
    );
    // A title inside a drawing is the title of the drawing, and names no page.
    let module = written("", "  <main><svg viewBox=\"0 0 1 1\"><title>{name}</title></svg></main>");
    assert!(!module.contains("named()") && !module.contains("n:1"), "{module}");
}

#[test]
fn a_template_is_read_from_html_where_a_browser_reads_it_as_written_and_built_where_not() {
    let module = written(
        "",
        "  <main><p>a &amp; b &lt; c</p><table><tr><td>{count}</td></tr></table>\
         <svg viewBox=\"0 0 1 1\"><circle s-for=\"n in 0..count\" r=\"4\" :cx=\"n\" /></svg></main>",
    );
    // A table takes only its rows, so the template is built node by node; and what is inside a drawing is built as
    // part of one.
    holds(&module, &["const t0=Y([[\"circle\",[\"r\",\"4\"]]],1)"]);
    holds(
        &module,
        &["const t1=Y([[\"main\",[],[\"p\",[],\"a & b \\u003c c\"],[\"table\",[],[\"tr\",[],[\"td\",[],\" \"]]],\
           [\"svg\",[\"viewBox\",\"0 0 1 1\"]]]])"],
    );
    // So is what HTML knows by the same name outside a drawing.
    let module =
        written("", "  <main><svg viewBox=\"0 0 1 1\"><a s-if=\"count > 0\" href=\"#shelf\"></a></svg></main>");
    holds(&module, &["const t0=Y([[\"a\",[\"href\",\"#shelf\"]]],1)"]);
    // Written as HTML, what would start a tag or a reference is a reference.
    holds(
        &written("", "  <main><p title='\"a\" &amp; b'>a &amp; b &lt; c</p></main>"),
        &["T('<main><p title=\"&quot;a&quot; &amp; b\">a &amp; b &lt; c</p></main>')"],
    );
    // Two blocks with the same nodes share one template.
    let module =
        written("", "  <main><b s-if=\"count > 0\">same</b><p>between</p><b s-if=\"count > 1\">same</b></main>");
    assert_eq!(module.matches("=T('<b>same</b>')").count(), 1, "{module}");
    holds(&module, &["when(n1,n0,still(t0),null)", "when(n1,null,still(t0),null)"]);
}

#[test]
fn what_is_not_compiled_yet_is_said_with_its_line_and_the_screen_is_the_window_s_of_today() {
    let said = |template: &str| left("  local many = 1\n  local text = \"\"\n", template);
    let one = |template: &str| {
        let all = said(template);
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!(all[0].line, 7, "{all:?}");
        all[0].what.clone()
    };
    assert_eq!(one("  <main><dialog>{many}</dialog></main>"), "a `<dialog>`, which is not compiled yet");
    assert_eq!(
        one("  <main><select aria-label=\"many\" s-model=\"text\"></select></main>"),
        "a `<select>`, which is not compiled yet"
    );
    assert_eq!(
        one("  <main><input aria-label=\"many\" type=\"number\" s-model=\"many\" /></main>"),
        "a control bound to many, which is no text"
    );
    assert_eq!(
        one("  <main><input aria-label=\"text\" :value=\"text\" /></main>"),
        "a `<input>` whose value an attribute gives, which is not compiled yet"
    );
    assert_eq!(
        one("  <main><ul s-scroll=\"shelf\"><li s-for=\"jar in shelf key jar.id\">{jar.label}</li></ul></main>"),
        "the window of the rows of a flow (`s-scroll`), which is not compiled yet"
    );
    // An expression that is not compiled is said with the reason the compiler of expressions gives.
    assert_eq!(one("  <main>{text.trim()}</main>"), "the method trim of this kind");
    // So is what a value the window keeps starts as, with the name of the value.
    let kept = left("  local bare = name.trim()\n", "  <main>{bare}</main>");
    assert_eq!(kept, [Left { line: 2, what: "what bare starts as: the method trim of this kind".to_string() }]);
    // Everything that is left is said, not the first alone.
    let all = said("  <main><dialog>{many}</dialog>\n  <dialog>{text}</dialog></main>");
    assert_eq!(all.iter().map(|left| left.line).collect::<Vec<_>>(), [7, 8]);
    // A program has the screens it has.
    let none = screen(&program(SHELF, &[("Page.skyview", &page("", "  <main>shelf</main>"))]), "Other", "./runtime");
    assert_eq!(none, Err(vec![Left { line: 0, what: "the screen Other, which the program has not".to_string() }]));
}

#[test]
fn the_screens_of_a_program_are_built_with_one_module_of_what_they_reach() {
    let other =
        "<skelpy setup screen>\n</skelpy>\n\n<template>\n  <main><dialog>{count}</dialog></main>\n</template>\n";
    let third = "<skelpy setup screen>\n</skelpy>\n\n<template>\n  <main><b s-if=\"count > 0\">{name}</b></main>\n</template>\n";
    let home = page("", "  <main><p>{count} jars</p></main>");
    let prog = program(SHELF, &[("Page.skyview", &home), ("Other.skyview", other), ("Third.skyview", third)]);
    let built = build(&prog, "../front.js");
    // Each compiled screen, by its name, imports from the one module at the address given, and is written without
    // what only a reader needs, in the fewer letters a browser reads the same.
    assert_eq!(built.screens.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Page", "Third"]);
    assert_eq!(
        built.screens[0].1,
        "import{N,S,T,cost}from\"../front.js\"\n\
         let t0=T('<main><p> </p></main>')\n\
         export let reads=[\"=count\"]\n\
         export let params=[]\n\
         export let starts={}\n\
         export let draw=w=>{let e=w.e;let t,l0;let n1=t0.cloneNode(!0),n2=n1.firstChild,n0=n2.firstChild\n\
         let k={a:n1,b:n1,p(d){if(d&2)try{cost(8);(t=S(N(e,\"count\"))+\" jars\")!==l0&&(n0.data=l0=t)}catch(x){w.x(x)}}};\
         k.p(-1);return k}\n"
    );
    assert!(
        built.screens[1].1.starts_with("import{B,N,S,T,cost,gt,when}from\"../front.js\"\n"),
        "{}",
        built.screens[1].1
    );
    // A screen that holds what is not compiled is the window's of today, and is said with what it holds.
    let dialog = Left { line: 5, what: "a `<dialog>`, which is not compiled yet".to_string() };
    assert_eq!(built.left, [("Other".to_string(), vec![dialog])]);
    // The one module gives the window of a page and what the screens import, each by the name its source gave it,
    // whatever short name it is written with inside, and holds nothing none of them reaches: no list, no template
    // built node by node, no address.
    let given = built.common.rsplit_once("export{").expect("what it gives").1;
    let given: Vec<&str> = given
        .trim_end()
        .trim_end_matches('}')
        .split(',')
        .map(|one| one.rsplit_once(" as ").map_or(one, |(_, name)| name))
        .collect();
    for name in ["open", "B", "N", "S", "T", "cost", "gt", "when"] {
        assert!(given.contains(&name), "{name} of {given:?}");
    }
    for unreached in ["each", "Y", "U", "K"] {
        assert!(!given.contains(&unreached), "{unreached} of {given:?}");
    }
    // What a source names is written short: the module says no name of the window's own as its source wrote it.
    for long in ["const when=", "const open=", "const paint="] {
        assert!(!built.common.contains(long), "{long}");
    }
}

// What reads a map or a set after what changed of it, and the order of keys with it, is in the page of a program of
// which a window may hold one: some screen reads a shared map or a shared set. A record that holds one is sent
// whole, what no screen reads is not sent, and the rows of a flow are no map.
#[test]
fn what_reads_the_changes_of_a_map_is_in_the_page_of_a_program_that_shows_one() {
    // The ranks of the kinds of a key, which nothing else of the module reads.
    const ORDER: &str = "{17:2,18:3,19:4,20:9,21:10,22:11,31:12,32:13,24:14}";
    const LAMPS: &str = "export record Lamp { shades: Set[Text] }
export shared shades: Set[Text] = Set.of([\"amber\"])
export shared prices: Map[Text, Int] = [\"amber\": 3]
export shared lamp = Lamp { shades: Set.of([\"jade\"]) }
export shared count = 0
";
    let opens = Opens { app: "window.app", says: "window.says", live: "window.live" };
    let page_of = |template: &str| {
        let prog = program(LAMPS, &[("Page.skyview", &page("", template))]);
        let served = served(&prog, opens, |_| "/front.js".to_string());
        (prog.shows_a_table(), served.unwrap_or_else(|left| panic!("the screen is compiled: {left:?}")).common)
    };
    for template in ["<p>{shades.length()}</p>", "<p>{prices.length()}</p>"] {
        let (shows, module) = page_of(template);
        assert!(shows, "a screen that draws {template} shows a map or a set");
        assert!(module.contains(ORDER), "its page reads what changed of one");
        assert!(module.contains("(window.app,window.says,window.live,0,"), "and its session is given what reads it");
    }
    for template in ["<p>{count}</p>", "<p>{lamp.shades.length()}</p>"] {
        let (shows, module) = page_of(template);
        assert!(!shows, "a screen that draws {template} shows no map and no set");
        assert!(!module.contains(ORDER), "its page does not hold what reads one:\n{module}");
        assert!(module.contains("(window.app,window.says,window.live)"), "nor is its session given it");
    }
    let rows = page("", "  <main><ul><li s-for=\"jar in shelf key jar.id\">{jar.label}</li></ul></main>");
    let shelf = program(SHELF, &[("Page.skyview", &rows)]);
    let module = served(&shelf, opens, |_| "/front.js".to_string()).expect("the screen is compiled").common;
    assert!(!shelf.shows_a_table(), "a screen that draws the rows of a flow shows no map and no set");
    assert!(!module.contains(ORDER), "its page does not hold what reads one:\n{module}");
}

#[test]
fn what_reads_the_changes_of_rows_is_in_the_page_of_a_program_that_shows_the_rows_of_a_flow() {
    // The order a delta gives its rows, which nothing else of the module reads.
    const ORDER: &str = ".order";
    let opens = Opens { app: "window.app", says: "window.says", live: "window.live" };
    let page_of = |template: &str| {
        let prog = program(SHELF, &[("Page.skyview", &page("", template))]);
        let served = served(&prog, opens, |_| "/front.js".to_string());
        (prog.shows_rows(), served.unwrap_or_else(|left| panic!("the screen is compiled: {left:?}")).common)
    };
    let rows = "  <main><ul><li s-for=\"jar in shelf key jar.id\">{jar.label}</li></ul></main>";
    let (shows, module) = page_of(rows);
    assert!(shows, "a screen that draws the rows of a flow shows them");
    assert!(module.contains(ORDER), "its page reads what changed of them");
    let given =
        module.rsplit_once("(window.app,window.says,window.live,").expect("its session is given what reads them");
    let given = given.1.split_once(')').expect("a call that ends").0;
    assert!(!given.contains(','), "and nothing for a map or a set: {given}");
    let (shows, module) = page_of("  <main><p>{count} jars</p></main>");
    assert!(!shows, "a screen that draws a value shows the rows of no flow");
    assert!(!module.contains(ORDER), "its page does not hold what reads them:\n{module}");
    assert!(module.contains("(window.app,window.says,window.live)"), "nor is its session given it");
    // The page of a program that shows rows and a set gives its session each where the session takes it: what reads
    // rows, which starts with the rows a delta drops, and then what reads a map or a set, which starts with the
    // entries held.
    let kinds = format!("{SHELF}export shared kinds: Set[Text] = Set.of([\"jam\"])\n");
    let both = format!(
        "  <main><p>{{kinds.length()}}</p>\n{}</main>",
        rows.trim_start_matches("  <main>").trim_end_matches("</main>")
    );
    let prog = program(&kinds, &[("Page.skyview", &page("", &both))]);
    let module = served(&prog, opens, |_| "/front.js".to_string()).expect("the screen is compiled").common;
    let given = module.rsplit_once("(window.app,window.says,window.live,").expect("its session is given the two");
    let (first, second) = given.1.split_once(')').and_then(|call| call.0.split_once(',')).expect("two things");
    let starts = |name: &str| {
        let written = module.split_once(&format!("\nlet {name}=")).map(|found| found.1.lines().next().unwrap_or(""));
        written.unwrap_or_else(|| panic!("{name} is written in the module")).to_string()
    };
    assert!(starts(first).contains(".drop"), "what reads rows is given first: {}", starts(first));
    assert!(starts(second).contains(".entries"), "and what reads a map or a set after it: {}", starts(second));
}
