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
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    runtime.block_on(async {
        let mut window = Window::connect(port, None, None).await;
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
    // until then: the one script written in the page, ahead of all it asks for.
    let early = "<script>(skelpyLive=new WebSocket(location.origin.replace(\"http\",\"ws\")+\"/live\")).binaryType=\"arraybuffer\";\
                 skelpyLive.onopen=skelpyLive.onmessage=skelpyLive.onclose=e=>(skelpyLive.came??=[]).push(e)</script>";
    assert_eq!(html.matches("<script>").count(), 1, "{html}");
    assert!(html.contains(early), "{html}");
    assert!(html.find(early) < html.find("<link").or(html.find("<style")), "{html}");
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
    for gone in ["/front.0000000000000000.js", "/front.js", "/screens/Home.0000000000000000.js", "/screens/Home.js"] {
        assert_eq!(get(port, gone, "identity").0, 404, "{gone}");
    }
    assert_eq!(get(port, "/says/0000000000000000/en.json", "identity").0, 404);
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

    // The module of the screen is at the address the version makes, and imports the module of the page by its own.
    let at = format!("/screens/Home.{view}.js");
    let (status, head, module) = get(port, &at, "identity");
    assert_eq!(status, 200, "{at}");
    assert!(head.contains("cache-control: public, max-age=31536000, immutable"), "{head}");
    let module = String::from_utf8(module).expect("text");
    assert!(module.starts_with("import{") && module.contains(&format!("}}from\"{front}\"\n")), "{module}");
    assert!(module.contains("export const draw="), "{module}");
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
    assert!(head.contains("cache-control: no-store"), "{head}");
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
// fewer from one module to the next, which their bounds leave room for.
#[test]
fn the_compiled_page_is_no_larger_than_it_was_made() {
    const PAGE_MOST: usize = 470;
    const FRONT_MOST: usize = 10_650;
    const SCREEN_MOST: usize = 370;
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
}
