//! Skelpy Front: the screens of a program compiled to JavaScript (docs/design/compiled.md, step E6 of the foundation
//! roadmap). A page draws a compiled screen with no engine of the language in it. What it computes, it computes
//! exactly as the evaluator does (`skelpy_core::eval`), or it does not compute it: an expression that JavaScript would
//! not give the same value for is not compiled, and is said with its reason, for the evaluator to work out.
//!
//! Its parts so far: the pures of a program as functions of JavaScript (`pures`); a screen as a module that draws it
//! (`screen`); what a page downloads (`build`), each screen of a program and one module of what they are drawn
//! and compute with, which holds only what they reach (`KINDS`, `VALUES`, `FRONT`); and what a page of a Skelpy
//! server downloads (`served`), the same with the window's session and its socket (`CODEC`, `SESSION`, `CONNECT`),
//! and the sentences Skelpy says of its own (`says`).

mod expr;
mod js;
mod link;
mod reserve;
mod screen;

pub use screen::Left;

use expr::From;
use skelpy_core::check::program::Program;
use skelpy_core::sentences::{FAILURES, INVALID, NO_PAGE, sentence};
use std::collections::BTreeSet;
use std::fmt::Write;

/// The values of Skelpy as JavaScript holds them (`js/kinds.js`).
pub const KINDS: &str = include_str!("../js/kinds.js");
/// The operations compiled code computes with, each the evaluator's by construction (`js/values.js`).
pub const VALUES: &str = include_str!("../js/values.js");
/// The bytes of a value, read and written in JavaScript (`js/codec.js`).
pub const CODEC: &str = include_str!("../js/codec.js");
/// What a compiled screen is drawn with, and the window that holds it (`js/front.js`).
pub const FRONT: &str = include_str!("../js/front.js");
/// A window's session with a Skelpy server, the protocol of a window in JavaScript (`js/session.js`).
pub const SESSION: &str = include_str!("../js/session.js");
/// A window of compiled screens on a Skelpy server: its socket, the history of the browser, and what a page keeps for
/// the one loaded after it (`js/connect.js`).
pub const CONNECT: &str = include_str!("../js/connect.js");

/// The engine as a page asks it: what gives it the expressions of a screen and asks each (`js/engine.js`).
pub const ENGINE_JS: &str = include_str!("../js/engine.js");
/// The engine, a module of WebAssembly: the evaluator (`skelpy-engine`), which a page fetches only when one of its
/// screens asks it an expression.
pub const ENGINE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/engine.wasm"));

/// A pure compiled to a function of JavaScript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiled {
    /// Its name in the program.
    pub name: String,
    /// The function of the module that is it. It is given what holds the names of the program, then its arguments.
    pub function: String,
}

/// The pures of a program as a module of JavaScript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pures {
    /// The module: the functions, and `pures`, each compiled pure by its name.
    pub module: String,
    /// The pures that are compiled, in the order of the program.
    pub compiled: Vec<Compiled>,
    /// The pures that are the evaluator's, each with the reason, in the order of the program.
    pub engine: Vec<(String, String)>,
}

/// The pures of a program compiled to one module of JavaScript, which imports what it computes with from the folder
/// `runtime`, `./runtime` or an address. A pure whose body holds what is not compiled is left to the evaluator, with
/// the reason.
#[must_use]
pub fn pures(prog: &Program, runtime: &str) -> Pures {
    let mut writer = expr::Compiler::new(prog);
    let (mut compiled, mut engine) = (Vec::new(), Vec::new());
    for name in prog.pures.keys() {
        match writer.pure(name) {
            Ok(function) => compiled.push(Compiled { name: name.to_string(), function }),
            Err(why) => engine.push((name.to_string(), why.0)),
        }
    }
    let mut module = writer.module(From::Sources(runtime));
    module.push_str("export const pures = {\n");
    for pure in &compiled {
        let _ = writeln!(module, "  {}: {},", js::text(&pure.name), pure.function);
    }
    module.push_str("}\n");
    Pures { module, compiled, engine }
}

/// A screen compiled to modules of its own, which import the sources as they are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apart {
    /// The screen.
    pub module: String,
    /// What it gives the engine, a module the screen looks for beside itself as `<name>.e.js`: none for a screen that
    /// asks the engine nothing.
    pub reserve: Option<String>,
}

/// A screen of a program compiled to a module of JavaScript, which imports what it is drawn with from the folder
/// `runtime`, the sources as they are written. What of the screen is not compiled is said, each with the line of the
/// view and the reason: such a screen is the window's of today until the compiler takes what it holds.
///
/// # Errors
///
/// When the program has no screen of this name, or the screen holds what is not compiled.
pub fn screen(prog: &Program, name: &str, runtime: &str) -> Result<Apart, Vec<Left>> {
    let Some(screen) = prog.screen(name) else {
        return Err(vec![Left { line: 0, what: format!("the screen {name}, which the program has not") }]);
    };
    let screen::Module { text: mut module, reserve, .. } = screen::screen(prog, screen, From::Sources(runtime))?;
    let reserve = reserve.map(|given| {
        module.push_str(&more(&format!("./{name}.e.js")));
        given_by(&format!("{runtime}/engine.js"), &given.text)
    });
    Ok(Apart { module, reserve })
}

// What a screen says of what it gives the engine, a module it fetches when it asks the engine and not before.
fn more(reserve: &str) -> String {
    format!("export const more=()=>import({})\n", js::text(reserve))
}

// What a screen gives the engine as a module, with what asks the engine it is given to.
fn given_by(asks: &str, given: &str) -> String {
    format!("export{{load}}from{}\nexport const given={}\n", js::text(asks), js::text(given))
}

/// The screens of a program that hold what is not compiled, in the order of their names: each by its name, with what
/// it holds. They are the window's of today.
pub type LeftScreens = Vec<(String, Vec<Left>)>;

/// A file a page downloads: its path from the folder that holds every file of the page, and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Its path, `front.js`.
    pub path: String,
    /// The module.
    pub text: String,
}

/// What the page of a program some of whose screens ask the engine downloads the first time one does, and not before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    /// What asks the engine (`ENGINE_JS`), with what of the page's module it does not find there.
    pub asks: File,
    /// Where it fetches the engine from, whose bytes are `ENGINE`.
    pub engine: String,
    /// What each screen that may ask the engine gives it, in the order of the screens.
    pub gives: Vec<Gives>,
}

/// What a screen gives the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gives {
    /// The name of the screen.
    pub screen: String,
    /// The module, which the screen fetches when it asks the engine.
    pub file: File,
    /// Whether the screen asks the engine as soon as it is drawn, whatever it shows.
    pub at_once: bool,
    /// What of the screen is not compiled, and is the engine's whatever it is given. A screen of which nothing is asks
    /// the engine only for what leaves what JavaScript computes as the evaluator does, a number past 2^53.
    pub left: Vec<Left>,
}

/// The screens of a program as a page downloads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    /// Each compiled screen, in the order of their names: its name and its module.
    pub screens: Vec<(String, File)>,
    /// What the compiled screens are drawn and compute with, one module that holds what they reach and no more. It
    /// gives `open`, which makes the window of a page.
    pub common: File,
    /// What is downloaded when a screen asks the engine: none when no screen may.
    pub asking: Option<Asking>,
}

/// The name of a file of a page, given what it is, `screens/Home`, its extension, and its bytes: a server names it by
/// what it holds, so that a browser keeps it for as long as it is that one.
pub type Naming<'n> = &'n dyn Fn(&str, &str, &[u8]) -> String;

/// The name of a file of a page that is named by what it is alone, `screens/Home.js`.
#[must_use]
pub fn plainly(what: &str, extension: &str, _: &[u8]) -> String {
    format!("{what}.{extension}")
}

/// The screens of a program compiled for a page of any server, and those that hold what is not compiled. Each file
/// is written without what only a reader needs, and names another from where it is itself.
#[must_use]
pub fn build(prog: &Program) -> (Built, LeftScreens) {
    let (compiled, left) = screens(prog);
    (joined(compiled, &[KINDS, VALUES, FRONT], &["open"], link::Gives::Held, &plainly), left)
}

// The address a screen imports what it is drawn with by until that has one, which is of what it holds.
const HELD: &str = "front";

// Each screen of a program compiled to a module, in the order of their names, and the screens that hold what is not
// compiled.
fn screens(prog: &Program) -> (Vec<(String, screen::Module)>, LeftScreens) {
    let (mut compiled, mut left) = (Vec::new(), Vec::new());
    for name in prog.screens.keys() {
        let Some(screen) = prog.screen(name) else { continue };
        match screen::screen(prog, screen, From::Joined(HELD)) {
            Ok(module) => compiled.push((name.to_string(), module)),
            Err(what) => left.push((name.to_string(), what)),
        }
    }
    (compiled, left)
}

// Compiled screens with what they are drawn with, the modules `of`, and, where one may ask the engine, what asks it.
// Each file is named once what it imports is: the module of the page, what asks the engine, what each screen gives it,
// and then the screen, which says where that is.
fn joined(
    compiled: Vec<(String, screen::Module)>,
    of: &[&str],
    wanted: &[&str],
    gives: link::Gives,
    named: Naming,
) -> Built {
    let mut wanted: BTreeSet<&str> = wanted.iter().copied().collect();
    wanted.extend(compiled.iter().flat_map(|(_, module)| &module.imports));
    let asks = compiled.iter().any(|(_, module)| module.reserve.is_some());
    if asks {
        // What the engine is asked with is given by the module of the page where that holds it: the steps it has
        // left, and with a session the bytes of a value.
        wanted.extend(["rest", "encode", "decode"]);
    }
    let common = link::link(of, &wanted, gives, None);
    let front = named("front", "js", common.text.as_bytes());
    let mut asking = asks.then(|| {
        let engine = named("engine", "wasm", ENGINE);
        let source = ENGINE_JS.replace("./engine.wasm", &format!("./{engine}"));
        let beside = link::Beside { address: &format!("./{front}"), module: &common };
        let asks =
            link::link(&[KINDS, VALUES, CODEC, &source], &BTreeSet::from(["load"]), link::Gives::Wanted, Some(beside));
        let path = named("engine", "js", asks.text.as_bytes());
        Asking { asks: File { path, text: asks.text }, engine, gives: Vec::new() }
    });
    let held = js::text(HELD);
    let screens = compiled
        .into_iter()
        .map(|(name, module)| {
            let mut text = match module.text.split_once('\n') {
                Some((import, rest)) if import.starts_with("import ") && import.ends_with(&held) => {
                    format!("{}{}\n{rest}", &import[..import.len() - held.len()], js::text(&format!("../{front}")))
                }
                _ => module.text,
            };
            if let (Some(given), Some(asking)) = (module.reserve, &mut asking) {
                let reserve = given_by(&format!("../{}", asking.asks.path), &given.text);
                let path = named(&format!("screens/{name}"), "e.js", reserve.as_bytes());
                text.push_str(&more(&format!("./{}", path.trim_start_matches("screens/"))));
                let file = File { path, text: reserve };
                asking.gives.push(Gives { screen: name.clone(), file, at_once: given.at_once, left: given.left });
            }
            let text = link::compact(&text);
            let path = named(&format!("screens/{name}"), "js", text.as_bytes());
            (name, File { path, text })
        })
        .collect();
    Built { screens, common: File { path: front, text: common.text }, asking }
}

/// Where the page of a server holds what its window opens on, each as the JavaScript of the page says it. A name
/// that stands alone in the module of the page is the module's own, and is written shorter: what the page holds is
/// said as the browser's own holds it, `window.name`.
#[derive(Clone, Copy, Debug)]
pub struct Opens<'a> {
    /// The element the screen is drawn in.
    pub app: &'a str,
    /// The element the sentences Skelpy says of its own are said in.
    pub says: &'a str,
    /// The socket of the window, which the page opened as it was read.
    pub live: &'a str,
}

/// The screens of a program compiled for a page of a Skelpy server. As its module is read the page opens its window
/// on what `opens` names (`connect`, in `js/connect.js`).
///
/// The module holds what the program reaches and no more. What reads the rows of a flow after what changed of them,
/// and what reads a map or a set, is each in the page of a program of which a window may hold one
/// (`Program::shows_rows`, `Program::shows_a_table`), and in no other.
///
/// # Errors
///
/// When a screen holds what is not compiled, each such screen with what: the page of such a program is the window's
/// of today, whole, until the compiler takes what its screens hold.
pub fn served(prog: &Program, opens: Opens, named: Naming) -> Result<Built, LeftScreens> {
    let (compiled, left) = screens(prog);
    if !left.is_empty() {
        return Err(left);
    }
    let reads = match (prog.shows_rows(), prog.shows_a_table()) {
        (false, false) => "",
        (true, false) => ", rowsAfter",
        (false, true) => ", 0, entriesAfter",
        (true, true) => ", rowsAfter, entriesAfter",
    };
    let starts = format!("connect({}, {}, {}{reads})\n", opens.app, opens.says, opens.live);
    // The page runs the module and its screens import from it: it gives what they take, and nothing to anyone else.
    let of = [KINDS, VALUES, CODEC, FRONT, SESSION, CONNECT, &starts];
    Ok(joined(compiled, &of, &[], link::Gives::Wanted, named))
}

/// The sentences Skelpy says of its own to a person at a window, in the language of a tag, as JSON: each sentence by
/// its word (`skelpy_core::sentences`). It is no module: a page asks for it again when it did not come, which a
/// browser does not do of a module in every version of it.
#[must_use]
pub fn says(language: &str) -> String {
    let words = FAILURES.iter().chain([NO_PAGE, INVALID].iter());
    let said: Vec<String> =
        words.map(|word| format!("{}:{}", js::text(word), js::text(sentence(word, language)))).collect();
    format!("{{{}}}\n", said.join(","))
}
