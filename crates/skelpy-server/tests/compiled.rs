//! The page of compiled screens as a built server serves it (docs/design/compiled.md, "With a Skelpy server"): the
//! module of the page, a module of each screen, and the sentences Skelpy says of its own, each at an address with the
//! hash of what it holds and compressed as the browser takes it; the page and its stylesheet compressed too; and the
//! version of its module said with each screen a window is sent whole. A program with a screen that is not compiled,
//! and `skelpy dev`, serve the window of today.

use skelpy_core::value::Value;
use skelpy_server::{Files, Options, page};
use std::io::Read as _;
use std::sync::Arc;

mod common;
use common::{Window, hello, request, served};

const PANTRY: &str = "export shared jars = 0

export effect fill() {
  allow anyone
  jars <- jars + 1
}
";
const HOME: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
    <h1>Pantry</h1>
    <p>{app.jars} jars</p>
    <button type=\"button\" @click=\"app.fill()\">Fill</button>
    <button type=\"button\" @click=\"go Shelf()\">The shelf</button>
  </main>
</template>
";
const SHELF: &str = "<skelpy setup screen>
  import app
</skelpy>

<template>
  <main>
    <h1>The shelf</h1>
    <p>{app.jars} jars on it</p>
  </main>
</template>
";
// A program that shows the rows of a flow and a set of the state: its page holds the whole of the session, with what
// reads the changes of each.
const CELLAR: &str = "record Jar {
  id: Id
  holds: Text
}

view JarCard(Jar) {
  allow anyone
  id
  holds
}

shared jars: List[Jar] = []
export flow shelf(jars) as JarCard limit 50 sort holds
export shared kinds: Set[Text] = Set.of([\"jam\"])

export effect put(holds: Text) {
  allow anyone
  let id = Id.new()
  jars[id] <- Jar { id: id, holds: holds }
  kinds <- kinds.with(holds)
}
";
const RACKS: &str = "<skelpy setup screen home>
  import app { kinds, shelf }
</skelpy>

<template>
  <main>
    <h1>Cellar</h1>
    <p>{kinds.length()} kinds</p>
    <ul>
      <li s-for=\"jar in shelf key jar.id\">{jar.holds}</li>
    </ul>
  </main>
</template>
";
// A screen that holds what is not compiled yet.
const LARDER: &str = "<skelpy setup screen>
</skelpy>

<template>
  <main>
    <h1>The larder</h1>
    <dialog open><p>Closed for the winter</p></dialog>
  </main>
</template>
";

fn built() -> Options {
    Options { embedded: true, ..Options::default() }
}

// What the server answers to a GET with an `Accept-Encoding`: its status, its headers in lower case, and its body.
fn get(port: u16, path: &str, accepted: &str) -> (u16, String, Vec<u8>) {
    request(port, "GET", path, &[("accept-encoding", accepted)], b"")
}

fn text(port: u16, path: &str) -> String {
    let (status, _, body) = get(port, path, "identity");
    assert_eq!(status, 200, "{path}");
    String::from_utf8(body).expect("text")
}

// The address a page names after `before`, up to the quote that ends it.
fn named<'a>(html: &'a str, before: &str) -> &'a str {
    let from = html.find(before).unwrap_or_else(|| panic!("{before} in {html}")) + before.len();
    &html[from..from + html[from..].find('"').expect("a quote")]
}

fn unbrotli(packed: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    brotli::Decompressor::new(packed, 1 << 16).read_to_end(&mut out).expect("Brotli");
    out
}

// The screen a window is sent first, whole.
fn first_screen(port: u16, path: Option<&str>) -> Value {
    first_frame(port, "/live", path)
}

// What a window whose socket is opened at an address is sent first.
fn first_frame(port: u16, socket: &str, path: Option<&str>) -> Value {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut window = Window::connect_at(port, socket, None, None).await;
        let said = match (hello(), path) {
            (Value::Rec(said), Some(path)) => {
                let mut fields: Vec<_> = said.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
                fields.push(("path".into(), Value::text(path)));
                Value::Rec(skelpy_core::value::Rec::sorted(fields))
            }
            (said, _) => said,
        };
        window.send(said).await;
        window.next().await.expect("its screen")
    })
}

fn said<'a>(frame: &'a Value, name: &str) -> &'a str {
    match frame.field(name) {
        Some(Value::Text(said)) => said,
        _ => "",
    }
}

#[test]
fn a_built_server_serves_the_compiled_page_with_each_module_at_an_address_of_what_it_holds() {
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    let html = text(port, "/");
    // The page is the module of the page, and nothing of the window of today.
    let front = named(&html, "<script type=\"module\" src=\"");
    let hash = front.strip_prefix("/front.").and_then(|rest| rest.strip_suffix(".js")).unwrap_or_default();
    assert!(hash.len() == 16 && hash.bytes().all(|digit| digit.is_ascii_hexdigit()), "{front}");
    assert!(html.ends_with(&format!("<script type=\"module\" src=\"{front}\"></script>")), "{html}");
    assert!(!html.contains("/runtime."), "{html}");
    // The socket of the window is opened as the page is read, before its module is there, and keeps what it is told
    // until then: the one script written in the page, ahead of all it asks for. Its address says the version of the
    // page.
    let version = named(&html, "+\"/live?");
    assert!(version.len() == 16 && version.bytes().all(|digit| digit.is_ascii_hexdigit()), "{version}");
    let early = format!(
        "<script>(skelpyLive=new WebSocket(location.origin.replace(\"http\",\"ws\")+\"/live?{version}\"))\
         .binaryType=\"arraybuffer\";skelpyLive.onopen=skelpyLive.onmessage=skelpyLive.onclose=\
         e=>(skelpyLive.came??=[]).push(e)</script>"
    );
    assert_eq!(html.matches("<script>").count(), 1, "{html}");
    assert!(html.contains(&early), "{html}");
    assert!(html.find(&early) < html.find("<link").or(html.find("<style")), "{html}");
    assert!(html.contains("<div id=\"app\"></div><p id=\"skelpy-says\" role=\"alert\" data-from=\"/says/"), "{html}");

    let (status, head, module) = get(port, front, "identity");
    assert_eq!(status, 200);
    assert!(head.contains("content-type: text/javascript"), "{head}");
    assert!(head.contains("cache-control: public, max-age=31536000, immutable"), "{head}");
    assert!(head.contains("x-content-type-options: nosniff"), "{head}");
    assert!(!head.contains("content-encoding"), "{head}");
    let module = String::from_utf8(module).expect("text");
    // It opens the window as it is read, on the socket the page opened, and holds its session and its socket. What
    // it names of its own is written short, so the call is known by what it is given.
    assert!(
        module.contains("(document.getElementById('app'),document.getElementById('skelpy-says'),window.skelpyLive)"),
        "{module}"
    );
    assert!(!module.contains("connect(") && !module.contains("const session="), "its own names are written short");
    assert!(module.contains("new WebSocket("), "the socket is in it");
    assert!(!module.contains("The window of a page") && !module.contains("\n\n"), "no note of the sources is in it");

    // Brotli where the browser takes it, gzip where it takes only that, and neither where it refuses both.
    let (_, head, packed) = get(port, front, "gzip, deflate, br");
    assert!(head.contains("content-encoding: br") && head.contains("vary: accept-encoding"), "{head}");
    assert_eq!(unbrotli(&packed), module.as_bytes());
    assert!(
        packed.len() * 5 < module.len() * 2,
        "Brotli takes three fifths off at least: {} of {}",
        packed.len(),
        module.len()
    );
    let (_, head, packed) = get(port, front, "gzip;q=1, br;q=0");
    assert!(head.contains("content-encoding: gzip"), "{head}");
    let mut unpacked = String::new();
    flate2::read::GzDecoder::new(packed.as_slice()).read_to_string(&mut unpacked).expect("gzip");
    assert_eq!(unpacked, module);

    // A module of another version is not there, and is not answered with the page, which is no script.
    for gone in ["/screens/Home.0000000000000000.js", "/screens/Home.js", "/says/0000000000000000/en.json"] {
        assert_eq!(get(port, gone, "identity").0, 404, "{gone}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// The headers of an answer that say how it is kept, and its tag.
fn kept(head: &str) -> (&str, &str) {
    let of = |name: &str| head.lines().find_map(|line| line.strip_prefix(name)).unwrap_or("");
    (of("cache-control: "), of("etag: "))
}

// A browser keeps the page of compiled screens and asks at each visit whether it changed, with the tag of what it
// holds: it is told that it has not, and is not sent the page again. The bytes of each encoding have their own tag,
// as each address has its own page; and a device that is given its cookie is sent the page with it.
#[test]
fn a_browser_keeps_the_compiled_page_and_is_not_sent_it_again_while_it_is_the_same() {
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    let asked = |path: &str, headers: &[(&str, &str)]| request(port, "GET", path, headers, b"");
    let me = ("cookie", "skelpy=0123456789abcdef0123456789abcdef");
    // The page as it is first sent: kept by the browser alone, asked about before each use, with a tag of its bytes.
    let (status, head, page) = asked("/", &[("accept-encoding", "br")]);
    let (how, tag) = kept(&head);
    assert_eq!((status, how), (200, "private,no-cache"), "{head}");
    assert!(tag.len() == 14 && tag.starts_with('"') && tag.ends_with('"'), "{head}");
    assert!(head.contains("set-cookie: skelpy=") && !head.contains("no-store"), "{head}");
    for held in [tag.to_string(), format!("W/{tag}"), format!("\"other\", {tag}"), "*".to_string()] {
        // The browser that holds it, and has its cookie, is told it is the same: no byte of it, and how it is kept.
        let (status, head, body) = asked("/", &[("accept-encoding", "br"), me, ("if-none-match", &held)]);
        assert_eq!((status, body.len()), (304, 0), "{held}: {head}");
        assert_eq!(kept(&head), ("private,no-cache", tag), "{held}: {head}");
        assert!(head.contains("vary: accept-encoding"), "{head}");
        assert!(!head.contains("content-encoding") && !head.contains("set-cookie"), "{head}");
    }
    // A device with no cookie is given one, and the page with it, though its browser holds the page.
    let (status, head, body) = asked("/", &[("accept-encoding", "br"), ("if-none-match", tag)]);
    assert_eq!((status, body.as_slice()), (200, page.as_slice()), "{head}");
    assert!(head.contains("set-cookie: skelpy="), "{head}");
    // What is held is another thing: a tag of no page, and the tag of the page in another encoding, which is other
    // bytes.
    let (_, plain, _) = asked("/", &[("accept-encoding", "identity"), me]);
    let (_, zipped, _) = asked("/", &[("accept-encoding", "gzip"), me]);
    let (plain, zipped) = (kept(&plain).1, kept(&zipped).1);
    assert!(plain != tag && zipped != tag && plain != zipped, "{tag}, {plain}, {zipped}");
    for other in ["\"000000000000\"", plain, zipped, ""] {
        let (status, head, body) = asked("/", &[("accept-encoding", "br"), me, ("if-none-match", other)]);
        assert_eq!((status, body.as_slice()), (200, page.as_slice()), "{other}: {head}");
        assert_eq!(kept(&head).1, tag, "{head}");
    }
    assert_eq!(asked("/", &[("accept-encoding", "identity"), me, ("if-none-match", plain)]).0, 304);
    // The page at the address of a screen asks for that screen's module, so it is another page with its own tag.
    let (_, shelf, _) = asked("/shelf", &[("accept-encoding", "br"), me]);
    let shelf = kept(&shelf).1;
    assert!(shelf.len() == 14 && shelf != tag, "{shelf}");
    assert_eq!(asked("/shelf", &[("accept-encoding", "br"), me, ("if-none-match", tag)]).0, 200);
    assert_eq!(asked("/shelf", &[("accept-encoding", "br"), me, ("if-none-match", shelf)]).0, 304);
    // `/account`, and the page of the window that interprets its screens, are kept by no cache and have no tag.
    let (_, account, _) = asked("/account", &[me]);
    assert_eq!(kept(&account), ("no-store", ""), "{account}");
    let _ = std::fs::remove_dir_all(&dir);
    for opts in [Options::default(), built()] {
        let views = [("Home", HOME), ("Shelf", SHELF), ("Larder", LARDER)];
        let (port, dir) = served(PANTRY, if opts.embedded { &views } else { &views[..2] }, opts);
        let (status, head, _) = request(port, "GET", "/", &[me, ("if-none-match", "*")], b"");
        assert_eq!((status, kept(&head)), (200, ("no-store", "")), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// The socket of the compiled page says the version of its page in its address. A window whose socket said the
// version of this page is not told it; one whose socket said another is of a page a browser kept from before this
// version, and is told to load its page again before anything else; and a window whose socket said none is told the
// version with its first screen, and says it in each hello after. The module of a page of another version, which
// such a page names when the browser no longer holds it, loads the page again too.
#[test]
fn a_page_says_its_version_with_its_socket_and_one_of_another_version_is_loaded_again() {
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    let html = text(port, "/");
    let version = named(&html, "+\"/live?");
    // Every address of the program is the same version of the page.
    assert_eq!(named(&text(port, "/shelf"), "+\"/live?"), version);
    let told = first_frame(port, "/live", None);
    assert_eq!((said(&told, "k"), said(&told, "page")), ("snap", version));
    let known = first_frame(port, &format!("/live?{version}"), None);
    assert_eq!((said(&known, "k"), said(&known, "page"), said(&known, "screen")), ("snap", "", "Home"));
    for other in ["0000000000000000", &version[..15], &format!("{version}0"), &"9".repeat(4000)] {
        let stale = first_frame(port, &format!("/live?{other}"), None);
        assert_eq!(said(&stale, "k"), "reload", "{other}: {stale:?}");
    }
    // A window that was told the version says it, whatever its socket said.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let with_page = |said: &str| {
        let Value::Rec(hello) = hello() else { panic!("a hello is a record") };
        let mut fields: Vec<_> = hello.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
        fields.push(("page".into(), Value::text(said)));
        Value::Rec(skelpy_core::value::Rec::sorted(fields))
    };
    for (socket, says, answered) in [
        ("/live".to_string(), version, "snap"),
        ("/live".to_string(), "0000000000000000", "reload"),
        (format!("/live?{version}"), "0000000000000000", "reload"),
    ] {
        let first = runtime.block_on(async {
            let mut window = Window::connect_at(port, &socket, None, None).await;
            window.send(with_page(says)).await;
            window.next().await.expect("an answer")
        });
        assert_eq!(said(&first, "k"), answered, "{socket}, {says}");
    }

    // The module of a page of another version loads its page again, once for its address, and is not kept.
    let front = named(&html, "<script type=\"module\" src=\"");
    for stale in ["/front.0000000000000000.js", "/front.1.js"] {
        let (status, head, module) = get(port, stale, "br");
        assert_eq!(status, 200, "{stale}");
        assert!(head.contains("content-type: text/javascript") && head.contains("cache-control: no-store"), "{head}");
        assert!(head.contains("x-content-type-options: nosniff") && !head.contains("content-encoding"), "{head}");
        let module = String::from_utf8(module).expect("text");
        assert!(module.contains("location.reload()") && module.contains("import.meta.url"), "{module}");
        assert_ne!(module, text(port, front));
    }
    // What names no version is no module of a page, and neither is another file whose name begins so.
    for other in ["/front.js", "/front.0000000000000000.css", "/front.0000000000000000.JS"] {
        assert_eq!(get(port, other, "br").0, 404, "{other}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_window_is_told_the_version_of_the_module_of_its_screen_and_the_page_asks_for_it_beside_its_own() {
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    let home = first_screen(port, None);
    assert_eq!((said(&home, "k"), said(&home, "screen")), ("snap", "Home"));
    let view = said(&home, "view");
    assert!(view.len() == 16 && view.bytes().all(|b| b.is_ascii_hexdigit()), "{view}");
    let front = named(&text(port, "/"), "<script type=\"module\" src=\"").to_string();

    // The module of the screen is at the address the version makes, and imports the module of the page from where
    // it is itself.
    let at = format!("/screens/Home.{view}.js");
    let (status, head, module) = get(port, &at, "identity");
    assert_eq!(status, 200, "{at}");
    assert!(head.contains("cache-control: public, max-age=31536000, immutable"), "{head}");
    let module = String::from_utf8(module).expect("text");
    assert!(module.starts_with("import{") && module.contains(&format!("}}from\"..{front}\"\n")), "{module}");
    assert!(module.contains("export let draw="), "{module}");
    let (_, head, packed) = get(port, &at, "br");
    assert!(head.contains("content-encoding: br"), "{head}");
    assert_eq!(unbrotli(&packed), module.as_bytes());

    // The page asked at the address of a screen asks for that screen's module as it is read; at one that names no
    // screen it asks for none.
    assert!(text(port, "/").contains(&format!("<link rel=\"modulepreload\" href=\"{at}\">")));
    let shelf = first_screen(port, Some("/Shelf"));
    assert_eq!(said(&shelf, "screen"), "Shelf");
    let other = format!("/screens/Shelf.{}.js", said(&shelf, "view"));
    assert_ne!(said(&shelf, "view"), view);
    assert!(text(port, "/Shelf").contains(&format!("<link rel=\"modulepreload\" href=\"{other}\">")));
    assert!(text(port, &other).contains("The shelf"));
    assert!(!text(port, "/no/such/place").contains("modulepreload"));
    // The version of the page is of its module and its look, which each page says the same.
    assert_eq!(said(&shelf, "page"), said(&home, "page"));
    let _ = std::fs::remove_dir_all(&dir);
}

// Two screens that hold what the compiler leaves to the engine: one asks it as it is drawn, and the other once a button
// is pressed.
const LABEL: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
    <h1>{app.label.trim()}</h1>
  </main>
</template>
";
const WRITE: &str = "<skelpy setup screen>
  import app
</skelpy>

<template>
  <main>
    <h1>Label</h1>
    <button type=\"button\" @click=\"app.write(app.label.trim())\">Trim</button>
  </main>
</template>
";
const LABELS: &str = "export shared label = \" plum \"

export effect write(text: Text) {
  allow anyone
  label <- text
}
";

#[test]
fn the_engine_is_beside_the_page_and_asked_for_with_a_screen_that_asks_it_as_it_is_drawn() {
    let (port, dir) = served(LABELS, &[("Home", LABEL), ("Write", WRITE)], built());
    let html = text(port, "/");
    let front = named(&html, "<script type=\"module\" src=\"");
    let preloads: Vec<&str> =
        html.split("<link rel=\"modulepreload\" href=\"").skip(1).filter_map(|rest| rest.split('"').next()).collect();
    let [home, asks, given] = preloads.as_slice() else { panic!("three modules and not {preloads:?}") };
    let engine = named(&html, "<link rel=\"preload\" href=\"");
    assert!(html.contains(&format!("<link rel=\"preload\" href=\"{engine}\" as=\"fetch\" crossorigin>")), "{html}");
    assert!(asks.starts_with("/engine.") && asks.split('.').next_back() == Some("js"), "{asks}");
    assert!(engine.starts_with("/engine.") && engine.split('.').next_back() == Some("wasm"), "{engine}");
    // The screen names what it gives the engine, which names what asks the engine, which names the engine: each from
    // where it is itself.
    let beside = |address: &str| address.rsplit_once('/').expect("a path").1.to_string();
    assert!(text(port, home).contains(&format!("import(\"./{}\")", beside(given))));
    assert!(text(port, given).starts_with(&format!("export{{load}}from\"..{asks}\"\nexport const given=\"")));
    let asking = text(port, asks);
    assert!(asking.contains(&format!("'./{}'", beside(engine))), "{asking}");
    assert!(asking.contains(&format!("}}from\"./{}\"", beside(front))), "{asking}");
    // Each is kept by a browser for as long as it is that one, and the engine is the one this server was built with.
    for (address, kind) in [(*asks, "text/javascript"), (*given, "text/javascript"), (engine, "application/wasm")] {
        let (status, head, _) = get(port, address, "br");
        assert_eq!(status, 200, "{address}");
        assert!(head.contains(&format!("content-type: {kind}")), "{address}: {head}");
        assert!(head.contains("content-encoding: br"), "{address}: {head}");
        assert!(head.contains("cache-control: public, max-age=31536000, immutable"), "{address}: {head}");
    }
    assert_eq!(get(port, engine, "identity").2, page::ENGINE_WASM.plain);
    assert_eq!(unbrotli(&get(port, engine, "br").2), page::ENGINE_WASM.plain);
    // One of another version is not there, and is not answered with the page.
    for other in ["/engine.0000000000000000.wasm", "/engine.0000000000000000.js", "/engine.wasm"] {
        assert_eq!(get(port, other, "identity").0, 404, "{other}");
    }
    // A screen that asks the engine only when something is done is not sent it before.
    let write = text(port, "/Write");
    assert_eq!(write.matches("<link rel=\"modulepreload\"").count(), 1, "{write}");
    assert!(!write.contains("engine"), "{write}");
    assert!(text(port, named(&write, "<link rel=\"modulepreload\" href=\"")).contains("import(\"./Write."));
    let _ = std::fs::remove_dir_all(&dir);

    // And a program none of whose screens asks it has no such address.
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    assert!(!text(port, "/").contains("engine"));
    assert_eq!(get(port, engine, "identity").0, 404);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_version_of_a_view_is_another_module_of_its_screen_and_the_same_page() {
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    let again = SHELF.replace("jars on it", "jars, all on one board");
    let (next, other) = served(PANTRY, &[("Home", HOME), ("Shelf", &again)], built());
    let (old, new) = (first_screen(port, Some("/Shelf")), first_screen(next, Some("/Shelf")));
    assert_ne!(said(&old, "view"), said(&new, "view"), "the screen that changed is another module");
    assert_eq!(
        said(&old, "page"),
        said(&new, "page"),
        "and its page is the one the window has: it is not loaded again"
    );
    let (home, same) = (first_screen(port, None), first_screen(next, None));
    assert_eq!(said(&home, "view"), said(&same, "view"), "a screen that did not change is the module a browser kept");
    // A view that reaches more of what the screens are drawn with makes another module of the page, and another page.
    let more = SHELF.replace("<h1>The shelf</h1>", "<h1>The shelf</h1>\n    <p s-if=\"app.jars > 3\">It bends</p>");
    let (third, last) = served(PANTRY, &[("Home", HOME), ("Shelf", &more)], built());
    assert_ne!(said(&first_screen(third, None), "page"), said(&home, "page"));
    for dir in [dir, other, last] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn the_sentences_of_each_language_are_at_an_address_and_the_first_for_one_they_are_not_in() {
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    let html = text(port, "/");
    let from = named(&html, "data-from=\"");
    let italian = text(port, &format!("{from}it.json"));
    assert!(italian.starts_with("{\"forbidden\":") && italian.ends_with("}\n"), "{italian}");
    assert!(italian.contains("\"forbidden\":\"Questa azione non è permessa.\""), "{italian}");
    for word in ["forbidden", "busy", "quota", "unavailable", "too_few", "page", "invalid"] {
        assert!(italian.contains(&format!("\"{word}\":\"")), "{word} in {italian}");
    }
    let english = text(port, &format!("{from}en.json"));
    assert!(english.contains("\"busy\":\"Busy right now. Try again in a moment.\""), "{english}");
    // Each language is JSON of the seven words, each with the sentence of that language.
    for language in skelpy_core::sentences::LANGUAGES {
        let file = text(port, &format!("{from}{language}.json"));
        let Ok(skelpy_core::value::json::Json::Object(held)) = skelpy_core::value::json::parse_json(&file) else {
            panic!("{language} is no JSON object: {file}");
        };
        assert_eq!(held.len(), 7, "{file}");
        for (word, sentence) in held {
            let said = skelpy_core::sentences::sentence(&word, language);
            assert_eq!(sentence, skelpy_core::value::json::Json::Text(said.into()), "{word} in {language}");
        }
    }
    assert_eq!(text(port, &format!("{from}IT.json")), italian);
    assert_eq!(text(port, &format!("{from}pl.json")), english);
    assert_eq!(text(port, &format!("{from}any.json")), english);
    let (_, head, _) = get(port, &format!("{from}it.json"), "br");
    assert!(head.contains("content-encoding: br") && head.contains("immutable"), "{head}");
    // They are no script: a page reads them as what they are, and asks again for those that did not come.
    assert!(head.contains("content-type: application/json"), "{head}");
    assert_eq!(get(port, &format!("{from}it.js"), "identity").0, 404);
    let _ = std::fs::remove_dir_all(&dir);
}

// The files a server reads beside a program: its stylesheet, and the files a view of it imports.
fn beside(files: &[(&str, &str)]) -> Files {
    let mut tree = skelpy_core::package::MapTree::default();
    tree.files.insert("app.css".into(), "main { color: teal }\n".repeat(40));
    tree.files.extend(files.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())));
    Files(Arc::new(tree))
}

#[test]
fn a_built_server_sends_its_page_and_its_stylesheet_compressed_and_dev_as_they_are() {
    let files = || beside(&[]);
    let views = [("Home", HOME), ("Shelf", SHELF)];
    let (port, dir) = served(PANTRY, &views, Options { files: files(), ..built() });
    let html = text(port, "/");
    let (_, head, packed) = get(port, "/", "br");
    assert!(head.contains("content-encoding: br") && head.contains("vary: accept-encoding"), "{head}");
    assert_eq!(unbrotli(&packed), html.as_bytes());
    let sheet = text(port, page::SHEET);
    let (_, head, packed) = get(port, page::SHEET, "br");
    assert!(head.contains("content-encoding: br") && head.contains("content-type: text/css"), "{head}");
    assert_eq!(unbrotli(&packed), sheet.as_bytes());
    assert!(packed.len() * 4 < sheet.len(), "{} of {}", packed.len(), sheet.len());

    // `skelpy dev` reads both as they are now for each request, and sends them so; its page is the window of today.
    let (dev, other) = served(PANTRY, &views, Options { files: files(), ..Options::default() });
    let (_, head, body) = get(dev, "/", "br");
    assert!(!head.contains("content-encoding") && !head.contains("vary"), "{head}");
    let html = String::from_utf8(body).expect("text");
    assert!(html.contains(&format!("<script src=\"{}\"></script>", page::RUNTIME)), "{html}");
    assert!(!get(dev, page::SHEET, "br").1.contains("content-encoding"));
    assert_eq!(said(&first_screen(dev, None), "view"), "", "and a window of it is told no module");
    for dir in [dir, other] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

// A screen that shows a drawing and a picture it imports.
const GALLERY: &str = "<skelpy setup screen home>
  asset kite = \"kite.svg\"
  asset sky = \"sky.png\"
</skelpy>

<template>
  <main>
    <h1>Kites</h1>
    <img src=\"{kite}\" alt=\"A kite\" />
    <img src=\"{sky}\" alt=\"The sky\" />
  </main>
</template>
";

#[test]
fn a_built_server_compresses_a_text_a_view_imports_once_and_dev_sends_it_as_it_is() {
    let tail = "<circle cx=\"60\" cy=\"150\" r=\"2\"/>".repeat(40);
    let kite = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 200\">{tail}</svg>\n");
    // A picture is compressed as it is written; what is in this one is only long enough that compressing would show.
    let sky = "a picture of the sky ".repeat(40);
    let imported = [("kite.svg", kite.as_str()), ("sky.png", sky.as_str())];
    let views = [("Home", GALLERY), imported[0], imported[1]];
    let at = |name: &str, bytes: &str, ext: &str| {
        format!("{}/{name}.{}.{ext}", page::ASSETS, &skelpy_core::hash::sha256_hex(bytes.as_bytes())[..12])
    };
    let (drawing, picture) = (at("kite", &kite, "svg"), at("sky", &sky, "png"));

    let (port, dir) = served("", &views, Options { files: beside(&imported), ..built() });
    for _ in 0..2 {
        // The second time it is what the server kept of the first.
        let (status, head, packed) = get(port, &drawing, "gzip, br");
        assert_eq!(status, 200, "{head}");
        assert!(head.contains("content-encoding: br") && head.contains("vary: accept-encoding"), "{head}");
        assert!(head.contains("content-type: image/svg+xml") && head.contains("immutable"), "{head}");
        assert_eq!(unbrotli(&packed), kite.as_bytes());
        assert!(packed.len() * 3 < kite.len(), "{} of {}", packed.len(), kite.len());
    }
    let (_, head, zipped) = get(port, &drawing, "gzip");
    assert!(head.contains("content-encoding: gzip"), "{head}");
    let mut unzipped = Vec::new();
    flate2::read::GzDecoder::new(&zipped[..]).read_to_end(&mut unzipped).expect("gzip");
    assert_eq!(unzipped, kite.as_bytes());
    let (_, head, plain) = get(port, &drawing, "identity");
    assert!(!head.contains("content-encoding") && head.contains("vary: accept-encoding"), "{head}");
    assert_eq!(plain, kite.as_bytes());
    // A picture is sent as it is, whatever the one who asks takes.
    let (status, head, body) = get(port, &picture, "gzip, br");
    assert!(status == 200 && !head.contains("content-encoding") && !head.contains("vary"), "{status} {head}");
    assert_eq!(body, sky.as_bytes());
    // An address the program does not name is none of its files.
    assert_eq!(get(port, &at("kite", "another", "svg"), "br").0, 404);

    // `skelpy dev` reads the file for each request, and sends it as it is, while it still has the bytes of its address.
    let now = beside(&[imported[0], ("sky.png", "the sky as it was painted again")]);
    let (dev, other) = served("", &views, Options { files: now, ..Options::default() });
    let (status, head, body) = get(dev, &drawing, "gzip, br");
    assert!(status == 200 && !head.contains("content-encoding") && !head.contains("vary"), "{status} {head}");
    assert_eq!(body, kite.as_bytes());
    assert_eq!(get(dev, &picture, "identity").0, 404);
    for dir in [dir, other] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

// A window that says it has the modules of its screens is sent what its screen holds and not what it is drawn with, by
// a built server and by `skelpy dev` alike, as the page may be one another server sent: each `hello` says it again.
#[test]
fn a_window_that_says_it_has_the_modules_of_its_screens_is_sent_neither_the_nodes_nor_the_pures() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    for opts in [built(), Options::default()] {
        let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], opts);
        let with = |modules: Option<bool>| {
            let Value::Rec(said) = hello() else { unreachable!() };
            let mut fields: Vec<_> = said.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
            fields.extend(modules.map(|has| ("modules".into(), Value::Bool(has))));
            Value::Rec(skelpy_core::value::Rec::sorted(fields))
        };
        runtime.block_on(async {
            let mut window = Window::connect(port, None, None).await;
            let mut sent = Vec::new();
            for modules in [Some(true), None, Some(true), Some(false)] {
                window.send(with(modules)).await;
                let screen = window.next().await.expect("its screen");
                assert_eq!((said(&screen, "k"), said(&screen, "screen")), ("snap", "Home"));
                let drawn_with = (screen.field("ui").is_some(), screen.field("pures").is_some());
                assert_eq!(drawn_with, (modules != Some(true), modules != Some(true)), "{modules:?}: {screen:?}");
                assert!(matches!(screen.field("env"), Some(Value::Rec(_))), "{screen:?}");
                sent.push(skelpy_core::value::codec::encode(&screen).expect("bytes").len());
            }
            assert!(sent[0] == sent[2] && sent[1] == sent[3], "{sent:?}");
            assert!(sent[0] * 2 < sent[1], "a screen of a few values is mostly what it is drawn with: {sent:?}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_program_with_a_screen_that_is_not_compiled_is_served_the_window_of_today_whole() {
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF), ("Larder", LARDER)], built());
    let html = text(port, "/");
    assert!(html.contains(&format!("<script src=\"{}\"></script>", page::RUNTIME)), "{html}");
    assert!(!html.contains("/front.") && !html.contains("modulepreload"), "{html}");
    assert_eq!(said(&first_screen(port, None), "view"), "");
    // A screen of it at the address of a module is what it is to the window of today.
    assert_eq!(get(port, "/screens/Home.bin", "identity").0, 200);
    assert_eq!(get(port, "/screens/Home.0000000000000000.js", "identity").0, 404);
    let _ = std::fs::remove_dir_all(&dir);
}

// What a first visit downloads of the compiled page of a small program, as a browser takes it: a bound a little over
// what each is. Code that makes one larger fails this, and is then weighed against what it gives. The page and a
// screen name the module of the page by the hash of what it holds, whose digits compress to a few bytes more or
// fewer from one module to the next, which their bounds leave room for. The module of a page holds what reads the
// changes of rows, and of a map or a set, only for a program that shows one: the small program shows none, and the
// module of one that shows both is the whole of it, with a bound of its own.
#[test]
fn the_compiled_page_is_no_larger_than_it_was_made() {
    const PAGE_MOST: usize = 470;
    const FRONT_MOST: usize = 9_130;
    const WHOLE_MOST: usize = 11_420;
    const SCREEN_MOST: usize = 345;
    let (port, dir) = served(PANTRY, &[("Home", HOME), ("Shelf", SHELF)], built());
    let html = text(port, "/");
    let front = named(&html, "<script type=\"module\" src=\"");
    let screen = named(&html, "<link rel=\"modulepreload\" href=\"");
    let weighs = |path: &str| get(port, path, "br").2.len();
    let (page, module, home) = (weighs("/"), weighs(front), weighs(screen));
    let all = format!("the page, its module, and a screen are {page}, {module}, and {home} bytes compressed");
    assert!(page <= PAGE_MOST, "{all}: the page is over {PAGE_MOST}");
    assert!(module <= FRONT_MOST, "{all}: the module of the page is over {FRONT_MOST}");
    assert!(home <= SCREEN_MOST, "{all}: the module of a screen is over {SCREEN_MOST}");
    let _ = std::fs::remove_dir_all(&dir);
    let (port, dir) = served(CELLAR, &[("Home", RACKS)], built());
    let whole = get(port, named(&text(port, "/"), "<script type=\"module\" src=\""), "br").2.len();
    assert!(module < whole, "a page that shows no rows is {module} bytes and one that shows them {whole}");
    assert!(whole <= WHOLE_MOST, "the module of a page that shows rows and a set is {whole} bytes, over {WHOLE_MOST}");
    let _ = std::fs::remove_dir_all(&dir);
}
