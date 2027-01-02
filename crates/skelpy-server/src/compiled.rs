//! The page of compiled screens, which a built server sends when every screen of its program is compiled
//! (docs/design/compiled.md, "With a Skelpy server"): one module of what the screens are drawn with and of the window's
//! session, a module of each screen, and the sentences Skelpy says of its own in each language. Each is at an address
//! with the hash of what it holds, so a browser keeps it for as long as it is that one, and each is compressed once.

use crate::page::{Sheet, digest, takes};
use hyper::body::Bytes;
use skelpy_core::check::program::Program;
use skelpy_core::sentences::LANGUAGES;
use std::collections::HashMap;
use std::io::Write as _;

/// What a server sends many times: as it is, and compressed with Brotli and with gzip.
#[derive(Clone, Debug)]
pub struct Packed {
    plain: Bytes,
    brotli: Bytes,
    gzip: Bytes,
}

impl Packed {
    /// What does not change while the server runs, compressed once.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        let mut brotli = Vec::new();
        // The window is the most a text of a page needs, and the quality the highest: it is done once.
        let wrote = brotli::CompressorWriter::new(&mut brotli, 1 << 16, 11, 22).write_all(bytes);
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        let gzip = gzip.write_all(bytes).and_then(|()| gzip.finish()).unwrap_or_default();
        Packed {
            plain: Bytes::copy_from_slice(bytes),
            brotli: if wrote.is_ok() { Bytes::from(brotli) } else { Bytes::new() },
            gzip: Bytes::from(gzip),
        }
    }

    /// A text as it is, which is sent so: one that is read again for each request, as a file `skelpy dev` serves.
    #[must_use]
    pub fn plain(text: String) -> Self {
        Packed { plain: Bytes::from(text), brotli: Bytes::new(), gzip: Bytes::new() }
    }

    /// The bytes of a file that was compressed as it was built.
    #[must_use]
    pub fn built(plain: &'static [u8], brotli: &'static [u8], gzip: &'static [u8]) -> Self {
        Packed { plain: Bytes::from_static(plain), brotli: Bytes::from_static(brotli), gzip: Bytes::from_static(gzip) }
    }

    /// Whether it is held compressed too, so what is sent of it is by what the one who asks takes.
    #[must_use]
    pub fn encoded(&self) -> bool {
        !self.brotli.is_empty() || !self.gzip.is_empty()
    }

    /// The bytes for who takes these encodings, `Accept-Encoding`, and the encoding they are in.
    #[must_use]
    pub fn taken(&self, accepted: &str) -> (Bytes, Option<&'static str>) {
        if !self.brotli.is_empty() && takes(accepted, "br") {
            (self.brotli.clone(), Some("br"))
        } else if !self.gzip.is_empty() && takes(accepted, "gzip") {
            (self.gzip.clone(), Some("gzip"))
        } else {
            (self.plain.clone(), None)
        }
    }
}

/// Where the module of the page is: `/front.<hash>.js`.
const FRONT: &str = "/front.";
/// Where the sentences are: `/says/<hash>/<language>.json`.
const SAYS: &str = "/says/";
/// What a module is served as, and what the sentences are.
const SCRIPT: &str = "text/javascript";
const JSON: &str = "application/json";

/// The compiled screens of a program, as a server sends them.
pub(crate) struct Compiled {
    // The module of the page, and its address.
    front: (String, Packed),
    // Each screen by its name: the version of its module, and the module.
    screens: HashMap<String, (String, Packed)>,
    // Where the sentences are, and those of each language.
    says: (String, Vec<Packed>),
}

impl Compiled {
    /// The page of a program whose screens are all compiled, and none of one that has a screen that is not: the
    /// window of such a program is today's, whole.
    pub(crate) fn of(prog: &Program) -> Option<Self> {
        // What the page does as its module is read: its window opens in the two elements the page holds for it, on
        // the socket the page opened. The socket is said as the browser's own holds it, since a name that stands
        // alone in the module is the module's, and is written shorter.
        let starts =
            "connect(document.getElementById('app'), document.getElementById('skelpy-says'), window.skelpyLive)\n";
        let served = skelpy_front::served(prog, starts, |module| format!("{FRONT}{}.js", digest(module))).ok()?;
        let screens = served
            .screens
            .iter()
            .map(|(name, module)| (name.clone(), (digest(module), Packed::of(module.as_bytes()))))
            .collect();
        let said: Vec<String> = LANGUAGES.iter().map(|language| skelpy_front::says(language)).collect();
        let says = format!("{SAYS}{}/", digest(&said.join("\0")));
        Some(Compiled {
            front: (served.address, Packed::of(served.common.as_bytes())),
            screens,
            says: (says, said.iter().map(|sentences| Packed::of(sentences.as_bytes())).collect()),
        })
    }

    /// The version of the module of a screen, which a window is told with the screen: its module is at
    /// `/screens/<screen>.<version>.js`.
    pub(crate) fn view(&self, screen: &str) -> Option<&str> {
        self.screens.get(screen).map(|(view, _)| view.as_str())
    }

    /// What is at an address, its path with what a URL encodes read back, and what it is served as: a module, or
    /// the sentences of a language. None of an address that names none, as one of another version does.
    pub(crate) fn module(&self, path: &str) -> Option<(&Packed, &'static str)> {
        if path == self.front.0 {
            return Some((&self.front.1, SCRIPT));
        }
        if let Some(language) = path.strip_prefix(&self.says.0).and_then(|rest| rest.strip_suffix(".json")) {
            // The language of a tag, and the first for one the sentences are not written in (`sentences::sentence`).
            let at = LANGUAGES.iter().position(|one| one.eq_ignore_ascii_case(language)).unwrap_or(0);
            return Some((self.says.1.get(at)?, JSON));
        }
        let (name, view) = path.strip_prefix("/screens/")?.strip_suffix(".js")?.rsplit_once('.')?;
        self.screens.get(name).filter(|(held, _)| held == view).map(|(_, module)| (module, SCRIPT))
    }

    /// The page: what [`crate::page::page_html`] says of a page, with the module of the page in place of the window
    /// of today, and, when the address it is asked at names a screen, that screen's module asked for beside it, so
    /// it is there when the server says which screen the window is at.
    pub(crate) fn html(&self, prog: &Program, sheets: &[Sheet], first: Option<&str>) -> String {
        let first = first.and_then(|screen| Some((screen, self.view(screen)?)));
        let preload = first.map_or_else(String::new, |(screen, view)| {
            let name = skelpy_core::url::encode_component(screen);
            format!("<link rel=\"modulepreload\" href=\"/screens/{name}.{view}.js\">")
        });
        crate::page::compiled_html(prog, sheets, &self.front.0, &self.says.0, &preload)
    }
}

/// Whether an address is one of a module of a compiled page, of this version or of another: what is not found there
/// is not the page, which is no script.
pub(crate) fn is_module(path: &str) -> bool {
    // An address is written as the server wrote it, in the case it wrote it in.
    let screen = path.strip_prefix("/screens/").and_then(|rest| rest.strip_suffix(".js"));
    path.starts_with(FRONT) || path.starts_with(SAYS) || screen.is_some()
}
