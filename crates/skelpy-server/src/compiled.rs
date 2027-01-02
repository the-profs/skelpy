//! The page of compiled screens, which a built server sends when every screen of its program is compiled
//! (docs/design/compiled.md, "With a Skelpy server"): one module of what the screens are drawn with and of the window's
//! session, a module of each screen, and the sentences Skelpy says of its own in each language. Each is at an address
//! with the hash of what it holds, so a browser keeps it for as long as it is that one, and each is compressed once.

use crate::page::{ENGINE_WASM, Sheet, digest, takes};
use hyper::body::Bytes;
use hyper::header::HeaderValue;
use skelpy_core::check::program::Program;
use skelpy_core::hash::sha256_hex;
use skelpy_core::sentences::LANGUAGES;
use skelpy_front::{File, Opens};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;

/// What a server sends many times: as it is, and compressed with Brotli and with gzip.
#[derive(Clone, Debug)]
pub struct Packed {
    plain: Bytes,
    brotli: Bytes,
    gzip: Bytes,
    // A tag of each of the three, in that order, when a browser keeps it and asks whether it changed.
    tags: Option<Arc<[HeaderValue; 3]>>,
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
            tags: None,
        }
    }

    /// With a tag of its bytes in each encoding, `ETag`: what a browser keeps at an address that does not change
    /// with it, a page, and asks about with the tag of what it holds. Each encoding has its own, as each is other
    /// bytes: the first 12 hex digits of their SHA-256, as the address of a file a view imports has, in quotes.
    #[must_use]
    pub fn tagged(mut self) -> Self {
        let tag = |bytes: &Bytes| {
            let tag = format!("\"{}\"", &sha256_hex(bytes)[..12]);
            HeaderValue::from_str(&tag).unwrap_or_else(|_| HeaderValue::from_static("\"\""))
        };
        self.tags = Some(Arc::new([tag(&self.plain), tag(&self.brotli), tag(&self.gzip)]));
        self
    }

    /// A text as it is, which is sent so: one that is read again for each request, as a file `skelpy dev` serves.
    #[must_use]
    pub fn plain(text: String) -> Self {
        Packed { plain: Bytes::from(text), brotli: Bytes::new(), gzip: Bytes::new(), tags: None }
    }

    /// The bytes of a file that was compressed as it was built.
    #[must_use]
    pub fn built(plain: &'static [u8], brotli: &'static [u8], gzip: &'static [u8]) -> Self {
        Packed {
            plain: Bytes::from_static(plain),
            brotli: Bytes::from_static(brotli),
            gzip: Bytes::from_static(gzip),
            tags: None,
        }
    }

    /// Whether it is held compressed too, so what is sent of it is by what the one who asks takes.
    #[must_use]
    pub fn encoded(&self) -> bool {
        !self.brotli.is_empty() || !self.gzip.is_empty()
    }

    /// The bytes for who takes these encodings, `Accept-Encoding`, the encoding they are in, and their tag when it
    /// has tags.
    #[must_use]
    pub fn taken(&self, accepted: &str) -> (Bytes, Option<&'static str>, Option<&HeaderValue>) {
        let (plain, brotli, gzip) = match self.tags.as_deref() {
            Some([plain, brotli, gzip]) => (Some(plain), Some(brotli), Some(gzip)),
            None => (None, None, None),
        };
        if !self.brotli.is_empty() && takes(accepted, "br") {
            (self.brotli.clone(), Some("br"), brotli)
        } else if !self.gzip.is_empty() && takes(accepted, "gzip") {
            (self.gzip.clone(), Some("gzip"), gzip)
        } else {
            (self.plain.clone(), None, plain)
        }
    }
}

/// Where the module of the page is: `/front.<hash>.js`.
const FRONT: &str = "/front.";
/// Where what asks the engine is, and the engine: `/engine.<hash>.js` and `/engine.<hash>.wasm`.
const ENGINE: &str = "/engine.";
/// Where the modules of the screens are, and what each gives the engine: `/screens/<screen>.<hash>.js` and
/// `/screens/<screen>.<hash>.e.js`.
const SCREENS: &str = "/screens/";
/// Where the sentences are: `/says/<hash>/<language>.json`.
const SAYS: &str = "/says/";
/// What a module is served as, what the engine is, and what the sentences are.
const SCRIPT: &str = "text/javascript";
const WASM: &str = "application/wasm";
const JSON: &str = "application/json";

/// The compiled screens of a program, as a server sends them.
pub(crate) struct Compiled {
    // The address of the module of the page.
    front: String,
    // Each module by its address, and the engine, with what it is served as.
    files: HashMap<String, (Packed, &'static str)>,
    // Each screen by its name.
    screens: HashMap<String, View>,
    // Where the sentences are, and those of each language.
    says: (String, Vec<Packed>),
}

// A screen as a page is told of it.
struct View {
    // The version of its module, which its address says.
    version: String,
    // What the page asks for with the screen, when the screen asks the engine as soon as it is drawn: the addresses of
    // the modules, and of the engine.
    early: Option<([String; 2], String)>,
}

impl Compiled {
    /// The page of a program whose screens are all compiled, and none of one that has a screen that is not: the
    /// window of such a program is today's, whole.
    pub(crate) fn of(prog: &Program) -> Option<Self> {
        // As its module is read the window of the page opens in the two elements the page holds for it, on the
        // socket the page opened.
        let opens = Opens {
            app: "document.getElementById('app')",
            says: "document.getElementById('skelpy-says')",
            live: "window.skelpyLive",
        };
        // Each file is named by what it holds.
        let named = |what: &str, extension: &str, bytes: &[u8]| format!("{what}.{}.{extension}", digest(bytes));
        let built = skelpy_front::served(prog, opens, &named).ok()?;
        let front = format!("/{}", built.common.path);
        let mut files = HashMap::new();
        let mut hold = |file: &File| {
            let address = format!("/{}", file.path);
            files.insert(address.clone(), (Packed::of(file.text.as_bytes()), SCRIPT));
            address
        };
        hold(&built.common);
        let mut early = HashMap::new();
        if let Some(asking) = &built.asking {
            let (asks, engine) = (hold(&asking.asks), format!("/{}", asking.engine));
            for gives in &asking.gives {
                let file = hold(&gives.file);
                if gives.at_once {
                    early.insert(gives.screen.as_str(), ([asks.clone(), file], engine.clone()));
                }
            }
        }
        let screens = built
            .screens
            .iter()
            .map(|(name, module)| {
                let address = hold(module);
                let version = address.strip_suffix(".js").and_then(|path| path.rsplit_once('.'));
                let version = version.map_or_else(String::new, |(_, version)| version.to_string());
                (name.clone(), View { version, early: early.remove(name.as_str()) })
            })
            .collect();
        if let Some(asking) = &built.asking {
            files.insert(
                format!("/{}", asking.engine),
                (Packed::built(ENGINE_WASM.plain, ENGINE_WASM.brotli, ENGINE_WASM.gzip), WASM),
            );
        }
        let said: Vec<String> = LANGUAGES.iter().map(|language| skelpy_front::says(language)).collect();
        let says = format!("{SAYS}{}/", digest(said.join("\0")));
        Some(Compiled {
            front,
            files,
            screens,
            says: (says, said.iter().map(|sentences| Packed::of(sentences.as_bytes())).collect()),
        })
    }

    /// The version of the module of a screen, which a window is told with the screen: its module is at
    /// `/screens/<screen>.<version>.js`.
    pub(crate) fn view(&self, screen: &str) -> Option<&str> {
        self.screens.get(screen).map(|view| view.version.as_str())
    }

    /// What is at an address, its path with what a URL encodes read back, and what it is served as: a module, the
    /// engine, or the sentences of a language. None of an address that names none, as one of another version does.
    pub(crate) fn file(&self, path: &str) -> Option<(&Packed, &'static str)> {
        if let Some(language) = path.strip_prefix(&self.says.0).and_then(|rest| rest.strip_suffix(".json")) {
            // The language of a tag, and the first for one the sentences are not written in (`sentences::sentence`).
            let at = LANGUAGES.iter().position(|one| one.eq_ignore_ascii_case(language)).unwrap_or(0);
            return Some((self.says.1.get(at)?, JSON));
        }
        self.files.get(path).map(|(file, kind)| (file, *kind))
    }

    /// The page: what [`crate::page::page_html`] says of a page, with the module of the page in place of the window
    /// of today, and, when the address it is asked at names a screen, that screen's module asked for beside it, so
    /// it is there when the server says which screen the window is at, with the engine when the screen asks it as it is
    /// drawn. Its socket says `version`, the version of the page, in its address.
    pub(crate) fn html(&self, prog: &Program, sheets: &[Sheet], first: Option<&str>, version: &str) -> String {
        let first = first.and_then(|screen| Some((screen, self.screens.get(screen)?)));
        let preload = first.map_or_else(String::new, |(screen, view)| {
            let module = |address: &str| {
                let parts: Vec<String> = address.split('/').map(skelpy_core::url::encode_component).collect();
                format!("<link rel=\"modulepreload\" href=\"{}\">", parts.join("/"))
            };
            let mut links = module(&format!("{SCREENS}{screen}.{}.js", view.version));
            if let Some((modules, engine)) = &view.early {
                links.extend(modules.iter().map(|address| module(address)));
                let _ = write!(links, "<link rel=\"preload\" href=\"{engine}\" as=\"fetch\" crossorigin>");
            }
            links
        });
        crate::page::compiled_html(prog, sheets, &self.front, &self.says.0, &preload, version)
    }
}

/// Whether an address is one of the module of a compiled page, of this version or of another.
pub(crate) fn is_front(path: &str) -> bool {
    // An address is written as the server wrote it, in the case it wrote it in.
    path.strip_prefix(FRONT).is_some_and(|rest| rest.strip_suffix(".js").is_some())
}

/// What is at the address of the module of a page of another version, which a page names that a browser kept from
/// before this version and showed without asking, as it does of a page gone back to: it loads the page again, and
/// the browser then asks for the page. Once for an address, so a browser that is given the same page again stops.
pub(crate) const STALE_FRONT: &str = "try{if(sessionStorage.skelpyStale!==import.meta.url){sessionStorage.skelpyStale=import.meta.url;location.reload()}}catch{}\n";

/// Whether an address is one of a file of a compiled page, of this version or of another: what is not found there is
/// not the page, which is no script.
pub(crate) fn is_file(path: &str) -> bool {
    // An address is written as the server wrote it, in the case it wrote it in.
    let screen = path.strip_prefix(SCREENS).and_then(|rest| rest.strip_suffix(".js"));
    path.starts_with(FRONT) || path.starts_with(ENGINE) || path.starts_with(SAYS) || screen.is_some()
}
