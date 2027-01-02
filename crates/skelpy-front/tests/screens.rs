//! The compiler of screens, by what it writes and by what it leaves. What a written screen draws is held to the window
//! of today elsewhere, page by page (scripts/screens.ts): here, that a template becomes the module it should.

use skelpy_core::check::program::Program;
use skelpy_core::package::MapTree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::{codec, unbase64};
use skelpy_engine::data::{self, As, Given};
use skelpy_front::{Apart, Gives, Left, Opens, build, plainly, screen, served};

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

// A screen of a program, which is compiled.
fn apart(prog: &Program, name: &str) -> Apart {
    screen(prog, name, "./runtime").unwrap_or_else(|left| panic!("the screen is compiled: {left:?}"))
}

// The module of the screen `Page` of the shelf, whose view has this setup and this template.
fn written(setup: &str, template: &str) -> String {
    let prog = program(SHELF, &[("Page.skyview", &page(setup, template))]);
    let module = apart(&prog, "Page").module;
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
        "import { N } from \"./runtime/values.js\"\n\
         import { T } from \"./runtime/front.js\"\n\
         const t0=T('<main><p> </p></main>')\n\
         export const reads=[\"=count\"]\n\
         export const params=[]\n\
         export const starts={}\n\
         export const draw=(w)=>{const e=w.e;let t,l0;const n1=t0.cloneNode(true),n2=n1.firstChild,n0=n2.firstChild\n\
         const k={a:n1,b:n1,p(d){\n\
         if(d&2)try{(t=N(e, \"count\")+\" jars\")!==l0&&(n0.data=l0=t)}catch(x){w.x(x)}\n\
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
    holds(&module, &["if(d&6)try{(t=N(e, \"count\")+\" of \"+N(e, \"name\"))!==l0&&(n0.data=l0=t)}"]);
    holds(&module, &["if(d&4)try{(t=N(e, \"name\"))!==l1&&(n1.data=l1=t)}"]);
    // What reads nothing that changes is drawn once, with the first bit, which a block is always made with.
    holds(&module, &["if(d&1)try{(t=V(w,()=>add(1, 1),16,0))!==l2&&(n2.data=l2=t)}"]);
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
    holds(&module, &["if(d&2){try{l0=(N(e, \"count\")>0)}catch(x){w.x(x)}b0(l0,d)}"]);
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
    holds(&module, &["if(d&6){if(d&2)l0=R(w.r,\"shelf\");b0(l0,d)}"]);
    // A row is a function of its value, followed by the key of a row and by the bits of what a row reads outside.
    holds(&module, &["const b0=each(n0,null,(v0)=>{", "},(v0)=>v0.id.hex,4)"]);
    // It is given its value again each time it is drawn, and what reads the row is drawn with the first bit.
    holds(&module, &["p(d,c){v0=c;", "k.p(-1,v0);return k}"]);
    holds(&module, &["if(d&5)try{(t=v0.label+\" of \"+N(e, \"count\"))!==l0&&(n0.data=l0=t)}"]);
    // What a condition found is bound in the side drawn when it holds, which is told when the condition was asked
    // again that what is bound around it may be another value.
    holds(&module, &["if(d&5){if(d&1)l1=((x0 = v0.note) instanceof Some && (x1 = x0.value, true));b0(l1,d&1?d|1:d)}"]);
    holds(&module, &["if(d&5)try{(t=x1+\" \"+N(e, \"count\"))!==l0&&(n0.data=l0=t)}"]);
    // A list that is computed is a part as any other, and rows with no key are kept by their places.
    let module = written("", "  <main><p s-for=\"n in 0..count\">{n}</p></main>");
    holds(&module, &["l0=V(w,()=>range(0, N(e, \"count\")),16,0)", "},0,0)", "if(d&1)(t=v0)!==l0&&(n0.data=l0=t)"]);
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
    holds(&module, &["(t=v0.label)!==l0&&A(n0,\"title\",l0=t)"]);
    holds(&module, &["(t=G(v0.open))!==l1&&A(n0,\"data-open\",l1=t)"]);
    // One of ARIA says `true` or `false`.
    holds(&module, &["(t=G(v0.open,1))!==l2&&A(n0,\"aria-expanded\",l2=t)"]);
    // One written with holes is the text of its parts.
    holds(&module, &["(t=\"jar \"+v0.label)!==l3&&A(n0,\"data-at\",l3=t)"]);
    // An address is one a page may follow, or is not set, in whatever letters its name is written.
    holds(&module, &["(t=U(v0.link))!==l4&&A(n1,\"href\",l4=t)"]);
    holds(
        &written("", "  <main><a :HREF=\"name\">shelf</a></main>"),
        &["(t=U(N(e, \"name\")))!==l0&&A(n0,\"HREF\",l0=t)"],
    );
    // Two attributes that are one, a class and what a component's root is given, are in the template when neither
    // changes, and a part when one does.
    let lid = "<skelpy setup>\n</skelpy>\n\n<template>\n  <p class=\"lid\">a lid</p>\n</template>\n";
    let home =
        page("  import ui.Lid\n", "  <main><Lid class=\"wide\" /><p class=\"jar\" :class=\"name\">shelf</p></main>");
    let prog = program(SHELF, &[("Page.skyview", &home), ("ui/Lid.skyview", lid)]);
    let module = apart(&prog, "Page").module;
    holds(&module, &["T('<main><p class=\"lid wide\">a lid</p><p>shelf</p></main>')"]);
    holds(&module, &["if(d&2)try{(t=\"jar \"+N(e, \"name\"))!==l0&&A(n0,\"class\",l0=t)}"]);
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
    holds(&module, &["n0.$click=()=>{w.c(\"add\",[N(e, \"name\")],n0)}"]);
    // A call made as a person types says so, which lets the one before it go.
    holds(&module, &["n1.$input=()=>{w.c(\"add\",[N(e, \"name\")],n1,1)}"]);
    holds(&module, &["n2.$click=()=>{w.g(\"Page\",[])}", "n3.$click=()=>{w.b()}"]);
    // With `when`, nothing is done while the condition does not hold.
    holds(&module, &["n4.$click=()=>{if(!(N(e, \"count\")>0))return;w.c(\"add\",[N(e, \"name\")],n4)}"]);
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
    let module = apart(&prog, "Page").module;
    holds(&module, &["n0.$click=()=>{w.g(\"Ledge\",[N(e, \"name\"),V(w,()=>add(N(e, \"count\"), 1),16,0)])}"]);
    // The screen that is opened says the names it takes them by, which it reads as any value of the window.
    let module = apart(&prog, "Ledge").module;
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
            "if(d&4)try{(t=N(e, \"name\"))!==l0&&(n0.data=l0=t)}catch(x){w.x(x)}",
            "if(d&6){if(d&2)try{l0=(N(e, \"count\")>1)}catch(x){w.x(x)}b0(l0,d)}",
            "if(d&6){if(d&2)try{l0=(N(e, \"count\")>0)}catch(x){w.x(x)}b0(l0,d)}",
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
    holds(&module, &["n1.$submit=()=>{w.c(\"add\",[N(e, \"search\")],n1)}"]);
    holds(&module, &["n1.$form=()=>{w.s(\"search\",N(e, \"name\"))}"]);
    // A value given to a name the window keeps is told to the window.
    holds(&module, &["n3.$click=()=>{w.s(\"search\",N(e, \"name\"))}"]);
}

#[test]
fn what_a_window_keeps_starts_as_a_function_by_its_name() {
    let view = "<skelpy setup screen home>\n  params(first: Int, second: Text)\n  local third = first + 1\n  \
                local fourth = if third > 2 { second } else { name }\n</skelpy>\n\n\
                <template>\n  <main>{third} {fourth}</main>\n</template>\n";
    let module = apart(&program(SHELF, &[("Page.skyview", view)]), "Page").module;
    holds(&module, &["export const params=[\"first\",\"second\"]"]);
    // Each is computed from what holds the names the window has by then, in the order they are written.
    holds(
        &module,
        &["export const starts={\"third\":(e,w)=>V(w,()=>add(N(e, \"first\"), 1),16,0),\
           \"fourth\":(e,w)=>((N(e, \"third\")>2) ? N(e, \"second\") : N(e, \"name\"))}"],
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
    let module = apart(&prog, "Page").module;
    // It starts once, when the block is made, and the window draws again what reads it when it is given a value.
    holds(&module, &["n0=n2.firstChild\no0=false\nn0.$click=()=>{(o0=!(o0),w.d(2))}\n"]);
    holds(&module, &["if(d&2)try{(t=G(o0))!==l0&&A(n0,\"data-open\",l0=t)}"]);
    // Each row of a list has its own, which a row reads as it reads what is outside it.
    holds(&module, &["(v0)=>{let t,l0,o1;", "n0=n1.firstChild\no1=false\nn0.$click=", "(o1=!(o1),w.d(8))", "},0,8)"]);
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
    // An expression that is not compiled is the engine's, unless it asks what only a page not compiled yet knows: it
    // is said then with the reason the compiler of expressions gives.
    assert_eq!(one("  <main><b s-if=\"offline\">{text}</b></main>"), "an expression that is what only a window knows");
    // So is one that asks whether a person was forgotten, in a pure it calls too, and one that holds a text of the
    // language of its reader, or rows that are asked for.
    let source = format!(
        "{}export pure gone(of: Id) -> Bool {{ forgotten(of) }}\nexport flow kept(jars, was: Bool) as Card limit 9 where open == was\n",
        SHELF.replace("flow shelf", "export flow shelf")
    );
    let words = ("words/en.json", "{ \"title\": \"The shelf\" }");
    for (setup, template, why) in [
        (
            "  import app { gone, shelf }\n",
            "  <main><p s-for=\"jar in shelf key jar.id\"><b s-if=\"gone(jar.id)\">{jar.label}</b></p></main>",
            "an expression that is whether a person was forgotten",
        ),
        (
            "  import app { kept }\n",
            "  <main><p s-for=\"jar in kept(true) key jar.id\">{jar.label}</p></main>",
            "the rows of kept given arguments",
        ),
        (
            "  import app { kept, shelf }\n",
            "  <main><p s-for=\"jar in shelf key jar.id\">{kept(jar.open).length()} of them</p></main>",
            "an expression that is the rows of a flow",
        ),
        ("  texts \"words/en.json\"\n", "  <main>{t.title}</main>", "an expression that is a text of a language"),
    ] {
        let prog = program(&source, &[("Page.skyview", &page(setup, template)), words]);
        let left = screen(&prog, "Page", "./runtime").expect_err("the screen is not compiled");
        assert_eq!(left, [Left { line: 6, what: why.to_string() }]);
    }
    // So is what a value the window keeps starts as, with the name of the value.
    let kept = left("  own alone = offline\n", "  <main><b s-if=\"alone\">{name}</b></main>");
    assert_eq!(
        kept,
        [Left { line: 2, what: "what alone starts as: an expression that is what only a window knows".to_string() }]
    );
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
    let (built, left) = build(&prog);
    // Each compiled screen, by its name, imports from the one module at the address given, and is written without
    // what only a reader needs, in the fewer letters a browser reads the same.
    assert_eq!(built.screens.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Page", "Third"]);
    assert_eq!(
        built.screens[0].1.text,
        "import{N,T}from\"../front.js\"\n\
         let t0=T('<main><p> </p></main>')\n\
         export let reads=[\"=count\"]\n\
         export let params=[]\n\
         export let starts={}\n\
         export let draw=w=>{let e=w.e;let t,l0;let n1=t0.cloneNode(!0),n2=n1.firstChild,n0=n2.firstChild\n\
         let k={a:n1,b:n1,p(d){if(d&2)try{(t=N(e,\"count\")+\" jars\")!==l0&&(n0.data=l0=t)}catch(x){w.x(x)}}};\
         k.p(-1);return k}\n"
    );
    assert!(
        built.screens[1].1.text.starts_with("import{N,T,when}from\"../front.js\"\n"),
        "{}",
        built.screens[1].1.text
    );
    // A screen that holds what is not compiled is the window's of today, and is said with what it holds.
    let dialog = Left { line: 5, what: "a `<dialog>`, which is not compiled yet".to_string() };
    assert_eq!(left, [("Other".to_string(), vec![dialog])]);
    // The one module gives the window of a page and what the screens import, each by the name its source gave it,
    // whatever short name it is written with inside, and holds nothing none of them reaches: no list, no template
    // built node by node, no address.
    let given = built.common.text.rsplit_once("export{").expect("what it gives").1;
    let given: Vec<&str> = given
        .trim_end()
        .trim_end_matches('}')
        .split(',')
        .map(|one| one.rsplit_once(" as ").map_or(one, |(_, name)| name))
        .collect();
    for name in ["open", "N", "T", "when"] {
        assert!(given.contains(&name), "{name} of {given:?}");
    }
    for unreached in ["each", "Y", "U", "K", "V", "W", "gt"] {
        assert!(!given.contains(&unreached), "{unreached} of {given:?}");
    }
    // What a source names is written short: the module says no name of the window's own as its source wrote it.
    for long in ["const when=", "const open=", "const paint="] {
        assert!(!built.common.text.contains(long), "{long}");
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
        let served = served(&prog, opens, &plainly);
        (prog.shows_a_table(), served.unwrap_or_else(|left| panic!("the screen is compiled: {left:?}")).common.text)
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
    let module = served(&shelf, opens, &plainly).expect("the screen is compiled").common.text;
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
        let served = served(&prog, opens, &plainly);
        (prog.shows_rows(), served.unwrap_or_else(|left| panic!("the screen is compiled: {left:?}")).common.text)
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
    let module = served(&prog, opens, &plainly).expect("the screen is compiled").common.text;
    let given = module.rsplit_once("(window.app,window.says,window.live,").expect("its session is given the two");
    let (first, second) = given.1.split_once(')').and_then(|call| call.0.split_once(',')).expect("two things");
    let starts = |name: &str| {
        let written = module.split_once(&format!("\nlet {name}=")).map(|found| found.1.lines().next().unwrap_or(""));
        written.unwrap_or_else(|| panic!("{name} is written in the module")).to_string()
    };
    assert!(starts(first).contains(".drop"), "what reads rows is given first: {}", starts(first));
    assert!(starts(second).contains(".entries"), "and what reads a map or a set after it: {}", starts(second));
}

// What the module of what a screen gives the engine holds, read as the engine reads it.
fn given_by(reserve: &str) -> Given {
    let (asks, given) = reserve.split_once('\n').expect("two lines");
    assert_eq!(asks, "export{load}from\"./runtime/engine.js\"");
    let text = given.strip_prefix("export const given=\"").and_then(|rest| rest.strip_suffix("\"\n")).expect("a text");
    let bytes = unbase64(text).expect("bytes as a text");
    data::read(&codec::decode(&bytes).expect("a value"))
}

// A screen with what the compiler does not take in each place an expression may be: what a value starts as, a text,
// an attribute and one of ARIA, a condition that binds, what is given to an effect.
const ASKS: &str = "  <main><h1>{tidy(first)}</h1><p>{count}</p>
  <ul><li s-for=\"jar in shelf key jar.id\" :title=\"jar.label.trim()\" :aria-pressed=\"jar.label.trim() == name\">
  <b s-if=\"jar.note is some(note) and note.trim() == name\">{note}</b></li></ul>
  <button @click=\"add(name.lower())\">{shown}</button></main>";

// The shelf, with two pures the compiler does not take, one of which reads a name of the program.
fn asking() -> Program {
    let pures = "pure tidy(of: Text) -> Text { worn(of).trim() }\npure worn(of: Text) -> Text { name + of }\npure spare() -> Int { 1 }\n";
    let view = page("  local first = tidy(name)\n  own shown = name.upper()\n", ASKS);
    program(&format!("{SHELF}{pures}"), &[("Page.skyview", &view)])
}

// What a value starts as is asked twice, as the screen starts and where a form puts it back, and said once; and what is
// left is said in the order of its lines, whichever was compiled first.
#[test]
fn what_is_asked_of_the_engine_is_said_once_and_in_the_order_of_its_lines() {
    let view = page(
        "  local sought = name.trim()\n",
        "  <main><h1>{name.upper()}</h1>\n  <form s-form><input aria-label=\"sought\" s-model=\"sought\" /></form></main>",
    );
    let (built, _) = build(&program(SHELF, &[("Page.skyview", &view)]));
    let gives = &built.asking.expect("what asks the engine").gives[0];
    let said: Vec<(u32, &str)> = gives.left.iter().map(|left| (left.line, left.what.as_str())).collect();
    assert_eq!(said, [(2, "the method `trim` of `Text`"), (6, "the method `upper` of `Text`")]);
}

// A row's field read twice is given once; and what was written of an expression before the part of it that is not
// compiled is in the module no more.
#[test]
fn what_an_expression_of_the_engine_wrote_and_read_is_taken_back() {
    let row = written("", "  <main><p s-for=\"jar in shelf key jar.id\">{jar.label.trim() + jar.label}</p></main>");
    holds(&row, &["V(w,0,0,0,v0)"]);
    let found = "{if name.contains(\"a\") and name.trim() == name { Jam } else { Honey }}";
    let module = written("", &format!("  <main>{found}</main>"));
    holds(&module, &["V(w,0,0,0)"]);
    assert!(!module.contains("contains") && !module.contains("new Tag") && !module.contains("Honey"), "{module}");
}

// A field of a row, a place of a tuple, and how long a text is stop only at a value of another kind, which a row of a
// flow never holds: the page reads each alone. What was a person's may be a value that was forgotten.
#[test]
fn a_part_of_a_value_whose_kind_is_sure_is_not_asked_of_the_engine() {
    let source = "export purpose keeping \"Keeping the crates\"
export record Crate {
  id: Id
  label: Text
  spot: (Int, Int)
  keeper: Id
  cost: Money[eur]
  seal: Text
  personal word of keeper: Text for keeping
}
export view Card(Crate) for keeping { allow anyone id label spot cost seal to keeper word }
shared crates: List[Crate] = []
export flow stack(crates) as Card limit 50
effect put(label: Text, word: Text) for keeping {
  allow anyone
  let id = Id.new()
  crates[id] <- Crate { id: id, label: label, spot: (1, 2), keeper: caller, cost: 2 eur, seal: label, word: word }
}
";
    let of = |holes: &str| {
        let view = format!("<main><p s-for=\"one in stack key one.id\">{holes}</p></main>");
        apart(&program(source, &[("Page.skyview", &page("  import app { stack }\n", &view))]), "Page")
    };
    let Apart { module, reserve } = of("{one.word} at {one.spot.1}, {one.label.length()}");
    holds(&module, &["(t=S(fieldOr(v0, \"word\", \"\"))+\" at \"+place(v0.spot, 1)+\", \"+length(v0.label))"]);
    assert!(reserve.is_none(), "{module}");
    // It stops at a value of another kind all the same, and the page is on its guard.
    holds(&of("{one.spot.0}").module, &["try{(t=place(v0.spot, 0))!==l0&&(n0.data=l0=t)}catch(x){w.x(x)}"]);
    let Apart { module, reserve } = of("{one.word.length()}");
    holds(&module, &["(t=V(w,()=>S(length(fieldOr(v0, \"word\", \"\"))),20,0,v0))"]);
    assert!(reserve.is_some());
    // A field that reaches some people comes as theirs, and is read as such; and an amount may be past 2^53.
    holds(&of("{one.seal is some(said) and said == one.label}").module, &["field(v0, \"seal\")"]);
    holds(&of("{one.cost}").module, &["V(w,()=>S(v0.cost,priced),12,0,v0)"]);
}

#[test]
fn what_is_not_compiled_is_asked_of_the_engine_by_its_place() {
    let Apart { module, reserve } = apart(&asking(), "Page");
    // Each is asked by its place, with the values of the names bound around it. What a condition found is given to
    // the variables of its names, and what reads one of them is written as for a condition the page works out.
    holds(
        &module,
        &[
            "export const starts={\"first\":(e,w)=>V(w,0,0,0)}",
            "if(o0===undefined)try{o0=V(w,0,0,1)}catch(x){w.x(x)}",
            "if(d&6)try{(t=V(w,0,0,2))!==l0&&(n0.data=l0=t,named())}catch(x){w.x(x)}",
            "if(d&1)try{(t=V(w,0,0,3,v0))!==l0&&A(n0,\"title\",l0=t)}catch(x){w.x(x)}",
            "if(d&3)try{(t=V(w,0,0,4,v0))!==l1&&A(n0,\"aria-pressed\",l1=t)}catch(x){w.x(x)}",
            "if(d&3){try{l2=W(w,(b)=>{[x0]=b},0,0,5,v0)}catch(x){w.x(x)}b0(l2,d&3?d|1:d)}",
            "if(d&1)(t=x0)!==l0&&(n0.data=l0=t)",
            "n3.$click=()=>{w.c(\"add\",[V(w,0,0,6)],n3)}",
            // An own value the engine is asked for starts as the block is drawn, and may not be there yet.
            "if(d&32)try{(t=there(o0))!==l3&&(n4.data=l3=t)}catch(x){w.x(x)}",
        ],
    );
    // What each reads is found without its JavaScript, through the pures it calls too: `worn` reads `name`.
    holds(&module, &["export const reads=[\"=name\",\"=first\",\"=count\",\"*shelf\",\"$o0\"]"]);
    // What it gives the engine is beside it, in a module it fetches when it asks the engine and not before.
    assert!(module.ends_with("\nexport const more=()=>import(\"./Page.e.js\")\n"), "{module}");
    let given = given_by(&reserve.expect("what it gives the engine"));
    let asked: Vec<(As, Vec<&str>)> =
        given.exprs.iter().map(|one| (one.asked, one.params.iter().map(String::as_str).collect())).collect();
    assert_eq!(
        asked,
        [
            (As::Value, vec![]),
            (As::Value, vec![]),
            (As::Shown, vec![]),
            (As::Given { aria: false }, vec!["jar"]),
            (As::Given { aria: true }, vec!["jar"]),
            (As::Bound, vec!["jar"]),
            (As::Value, vec![]),
        ]
    );
    // With the pures they reach, and no other.
    assert_eq!(given.pures.iter().map(|pure| pure.name.as_str()).collect::<Vec<_>>(), ["tidy", "worn"]);
}

// What a component is given is put where its name is read, with a number by which the engine works it out once while
// what it was worked out from stays as it was. One that reads the row it is given in is another for each row.
#[test]
fn what_a_row_gives_a_component_is_worked_out_for_each_row_and_what_the_window_gives_once() {
    let lid = "<skelpy setup>\n  props(label: Text)\n</skelpy>\n\n<template>\n  <b>{label}</b>\n</template>\n";
    let view = page(
        "  import ui.Lid\n",
        "  <main><p s-for=\"jar in shelf key jar.id\"><Lid :label=\"jar.label.trim()\" /></p><Lid :label=\"name.trim()\" /></main>",
    );
    let prog = program(SHELF, &[("Page.skyview", &view), ("ui/Lid.skyview", lid)]);
    let given = given_by(&apart(&prog, "Page").reserve.expect("what it gives the engine"));
    let once: Vec<(usize, bool)> = given.exprs.iter().map(|one| (one.params.len(), one.body.once.is_some())).collect();
    assert_eq!(once, [(1, false), (0, true)]);
}

#[test]
fn a_page_is_given_the_engine_beside_it_when_a_screen_may_ask_it() {
    // A screen that asks it as it is drawn, one of which a row does, one that asks it only where a sum leaves the whole
    // numbers JavaScript holds, and one that never does.
    let views = [
        ("Each.skyview", page("", "  <main><p s-for=\"jar in shelf key jar.id\">{jar.label.trim()}</p></main>")),
        ("Once.skyview", page("", "  <main>{name.trim()}</main>")),
        ("Never.skyview", page("", "  <main>{name}</main>")),
        ("Sum.skyview", page("", "  <main>{count + 1}</main>")),
        ("Touch.skyview", page("", "  <main><button @click=\"add(name.trim())\">add</button></main>")),
    ]
    .map(|(path, view)| (path, if path == "Once.skyview" { view } else { view.replace(" home>", ">") }));
    let views: Vec<(&str, &str)> = views.iter().map(|(path, view)| (*path, view.as_str())).collect();
    let (built, left) = build(&program(SHELF, &views));
    assert_eq!(left, []);
    let asking = built.asking.expect("what asks the engine");
    assert_eq!((asking.asks.path.as_str(), asking.engine.as_str()), ("engine.js", "engine.wasm"));
    // It is fetched beside what asks it, which reads what the page holds already from the module of the page.
    assert!(asking.asks.text.contains("new URL('./engine.wasm',import.meta.url)"), "{}", asking.asks.text);
    assert!(asking.asks.text.starts_with("import{"), "{}", asking.asks.text);
    assert!(
        asking.asks.text.lines().next().is_some_and(|line| line.ends_with("from\"./front.js\"")),
        "{}",
        asking.asks.text
    );
    let gives: Vec<(&str, &str, bool)> =
        asking.gives.iter().map(|one| (one.screen.as_str(), one.file.path.as_str(), one.at_once)).collect();
    assert_eq!(
        gives,
        [
            ("Once", "screens/Once.e.js", true),
            ("Each", "screens/Each.e.js", false),
            ("Sum", "screens/Sum.e.js", false),
            ("Touch", "screens/Touch.e.js", false),
        ]
    );
    // What is not compiled is said with its line and why: of the sum nothing is, for the page works it out.
    let trim = || vec![Left { line: 5, what: "the method `trim` of `Text`".to_string() }];
    let left: Vec<Vec<Left>> = asking.gives.iter().map(|one| one.left.clone()).collect();
    assert_eq!(left, [trim(), trim(), vec![], trim()]);
    for Gives { screen: name, file, .. } in &asking.gives {
        assert!(file.text.starts_with("export{load}from\"../engine.js\"\nexport const given=\""), "{}", file.text);
        let (_, screen) = built.screens.iter().find(|(screen, _)| screen == name).expect("the screen");
        assert!(screen.text.ends_with(&format!("export let more=()=>import(\"./{name}.e.js\")\n")), "{}", screen.text);
    }
    // One that asks it as it is drawn does, whatever else it asks.
    let both = page("", "  <main>{name.trim()}<p s-for=\"jar in shelf key jar.id\">{jar.label.trim()}</p></main>");
    let (both, _) = build(&program(SHELF, &[("Page.skyview", &both)]));
    assert!(both.asking.expect("what asks the engine").gives[0].at_once);
    // The page of a server gives what asks the engine the steps that are left and the bytes of a value, which it holds.
    let served = skelpy_front::served(
        &program(SHELF, &views),
        skelpy_front::Opens { app: "app", says: "says", live: "live" },
        &skelpy_front::plainly,
    );
    let served = served.expect("every screen is compiled");
    let asks = served.asking.expect("what asks the engine").asks.text;
    let taken = asks.lines().next().expect("what it takes");
    for name in ["rest", "encode", "decode"] {
        assert!(taken.contains(name), "{name} in {taken}");
    }
    let (_, never) = built.screens.iter().find(|(name, _)| name == "Never").expect("the screen");
    assert!(!never.text.contains("more"), "{}", never.text);
    // A program none of whose screens may ask the engine has none beside it.
    let (built, _) = build(&program(SHELF, &[("Never.skyview", &page("", "  <main>{name}</main>"))]));
    assert_eq!(built.asking, None);
}
