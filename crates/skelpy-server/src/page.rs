//! The pages a server sends, the headers of each, and the cookie of a device (docs/spec/protocols.md, "The routes", "A
//! window", "The person of a device"): the same bytes as the first build sends.

use skelpy_core::check::program::Program;
use skelpy_core::hash::sha256_hex;
use skelpy_runtime::world::serve::is_token;
use std::fmt::Write as _;

/// A window's socket.
pub const LIVE: &str = "/live";
/// The operator's route.
pub const OPERATOR: &str = "/operator";
/// The page of the person of a device, and its posts.
pub const ACCOUNT: &str = "/account";
/// What a screen is, as a window draws it.
pub const SCREENS: &str = "/screens";
/// The stylesheet of a package.
pub const STYLES: &str = "/styles";
/// The script of a page, which loads the window: at an address with the hash of its bytes, as [`MODULE`] is, kept
/// by a browser as long as it is the same. The page, which no cache keeps, is what says where it is.
pub const RUNTIME: &str = env!("SKELPY_RUNTIME_SCRIPT");
/// The program's stylesheet.
pub const SHEET: &str = "/app.css";
/// A file a view imports.
pub const ASSETS: &str = "/assets";
/// A message of another system.
pub const GATES: &str = "/gates";

/// A window sends calls, values it keeps, and where it is: a frame holds the largest call a window may make, and a
/// frame larger is not from a window of this program, and closes it before it is read.
/// The most the operator's route takes: a call, with its arguments.
pub const OPERATOR_BYTES: usize = 1 << 20;
/// The most a post of `/account` takes: a code, or a device.
pub const ACCOUNT_BYTES: usize = 4 << 10;
/// The most a request between nodes may hold: a node's copy of its whole state, to a node that holds none.
pub const CLUSTER_BYTES: usize = 256 << 20;

/// A file of the browser's runtime, as it is and compressed with Brotli and with gzip (`build.rs`).
pub struct Runtime {
    /// Its bytes.
    pub plain: &'static [u8],
    /// Compressed with Brotli.
    pub brotli: &'static [u8],
    /// Compressed with gzip.
    pub gzip: &'static [u8],
}

/// The JavaScript of the page (`crates/skelpy-web/js/runtime.js`), which loads the window from [`MODULE`].
pub const RUNTIME_JS: Runtime = Runtime {
    plain: include_bytes!(concat!(env!("OUT_DIR"), "/runtime.js")),
    brotli: include_bytes!(concat!(env!("OUT_DIR"), "/runtime.js.br")),
    gzip: include_bytes!(concat!(env!("OUT_DIR"), "/runtime.js.gz")),
};

/// The window, `skelpy-web` compiled to WebAssembly.
pub const RUNTIME_WASM: Runtime = Runtime {
    plain: include_bytes!(concat!(env!("OUT_DIR"), "/runtime.wasm")),
    brotli: include_bytes!(concat!(env!("OUT_DIR"), "/runtime.wasm.br")),
    gzip: include_bytes!(concat!(env!("OUT_DIR"), "/runtime.wasm.gz")),
};

/// The engine, `skelpy-engine` compiled to WebAssembly, which the page of compiled screens fetches when one of them asks
/// it an expression.
pub const ENGINE_WASM: Runtime = Runtime {
    plain: skelpy_front::ENGINE,
    brotli: include_bytes!(concat!(env!("OUT_DIR"), "/engine.wasm.br")),
    gzip: include_bytes!(concat!(env!("OUT_DIR"), "/engine.wasm.gz")),
};

/// The address of the window, with the hash of its bytes, kept by a browser as long as it is the same.
pub const MODULE: &str = env!("SKELPY_RUNTIME_MODULE");

/// The time zones, their names and their offsets, which a page asks for when its program's window reads one.
pub const ZONES: Runtime = Runtime {
    plain: include_bytes!(concat!(env!("OUT_DIR"), "/zones.txt")),
    brotli: include_bytes!(concat!(env!("OUT_DIR"), "/zones.txt.br")),
    gzip: include_bytes!(concat!(env!("OUT_DIR"), "/zones.txt.gz")),
};

/// The address of the zones, with the hash of their bytes.
pub const ZONES_AT: &str = env!("SKELPY_RUNTIME_ZONES");

/// Whether an `Accept-Encoding` takes an encoding: named, or `*`, and not with a weight of zero.
#[must_use]
pub fn takes(accepted: &str, encoding: &str) -> bool {
    let weight = |name: &str| {
        accepted.split(',').find_map(|item| {
            let mut parts = item.split(';');
            let token = parts.next()?.trim();
            if !token.eq_ignore_ascii_case(name) {
                return None;
            }
            let q = parts
                .filter_map(|param| param.trim().strip_prefix("q=").or_else(|| param.trim().strip_prefix("Q=")))
                .find_map(|q| q.trim().parse::<f64>().ok())
                .unwrap_or(1.0);
            Some(q)
        })
    };
    weight(encoding).or_else(|| weight("*")).is_some_and(|q| q > 0.0)
}

// The headers of a page of the server: never drawn inside another site's frame, where a click meant for that site
// could press a button of this one, never read as another kind, and kept as `kept` says.
const fn page_headers(kept: &'static str) -> [(&'static str, &'static str); 6] {
    [
        ("content-type", "text/html; charset=utf-8"),
        ("cache-control", kept),
        ("content-security-policy", "frame-ancestors 'none'"),
        ("x-frame-options", "DENY"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "same-origin"),
    ]
}

/// The headers of a page of the server that no cache keeps: `/account`, and the page of the window that interprets
/// its screens, which does not say which version it is until it was told.
pub const PAGE_HEADERS: [(&str, &str); 6] = page_headers("no-store");

/// How the page of compiled screens is kept: by the browser it was sent to and by no cache between, as the answer to
/// a new device carries its cookie; and asked about before each use, so a visit is never of a page of another
/// version.
pub const KEPT_ASKED: &str = "private,no-cache";

/// The headers of the page of compiled screens, which is the same bytes for every device and says its version with
/// its socket: a browser keeps it, and asks at each visit whether it changed.
pub const KEPT_PAGE_HEADERS: [(&str, &str); 6] = page_headers(KEPT_ASKED);

/// What each kind of file a view imports is served as.
#[must_use]
pub fn asset_type(path: &str) -> Option<&'static str> {
    let ext = path.rfind('.').map_or("", |at| &path[at..]).to_ascii_lowercase();
    Some(match ext.as_str() {
        ".css" => "text/css; charset=utf-8",
        ".svg" => "image/svg+xml",
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".webp" => "image/webp",
        ".avif" => "image/avif",
        ".ico" => "image/x-icon",
        ".pdf" => "application/pdf",
        ".woff2" => "font/woff2",
        ".woff" => "font/woff",
        ".ttf" => "font/ttf",
        ".otf" => "font/otf",
        ".txt" => "text/plain; charset=utf-8",
        ".json" => "application/json",
        ".mp4" => "video/mp4",
        ".webm" => "video/webm",
        ".mp3" => "audio/mpeg",
        _ => return None,
    })
}

/// Whether a file a view imports is smaller compressed: a text, and a font that is not packed as it is written. A
/// picture, a film, and a font of WOFF are compressed already.
#[must_use]
pub fn asset_packs(path: &str) -> bool {
    let ext = path.rfind('.').map_or("", |at| &path[at..]).to_ascii_lowercase();
    matches!(ext.as_str(), ".css" | ".svg" | ".txt" | ".json" | ".ttf" | ".otf")
}

/// The headers of a file a view imports: kept by the browser as long as its address, which changes with its bytes, and
/// opened on its own, as a picture of SVG may be, it runs nothing.
#[must_use]
pub fn asset_headers(path: &str) -> [(&'static str, &'static str); 4] {
    [
        ("content-type", asset_type(path).unwrap_or("application/octet-stream")),
        ("cache-control", "public, max-age=31536000, immutable"),
        ("x-content-type-options", "nosniff"),
        ("content-security-policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    ]
}

/// A stylesheet the page loads: where, and what it holds.
#[derive(Clone, Debug)]
pub struct Sheet {
    /// Its address.
    pub href: String,
    /// Its text.
    pub text: String,
}

// What a page says first of a program: its language, the one the program says it is written in; its title, the
// program's name until a view gives it one; the fonts its views name, loaded before the text so it does not change its
// face as the page opens; and its stylesheets, the program's own and its packages' and then its views', in that order.
fn head(prog: &Program, sheets: &[Sheet]) -> (String, String, String, String) {
    let title = if prog.name.is_empty() { "skelpy" } else { &prog.name };
    let title = title.replace('&', "&amp;").replace('<', "&lt;");
    let lang = prog.language.as_ref().map(|language| format!("<html lang=\"{language}\">")).unwrap_or_default();
    let mut fonts = String::new();
    for href in &prog.fonts {
        let kind = asset_type(href).unwrap_or("font/woff2");
        let _ = write!(fonts, "<link rel=\"preload\" href=\"{href}\" as=\"font\" type=\"{kind}\" crossorigin>");
    }
    let mut links = String::new();
    for href in sheets.iter().map(|sheet| sheet.href.as_str()).chain(prog.sheets.iter().map(String::as_str)) {
        let _ = write!(links, "<link rel=\"stylesheet\" href=\"{href}\">");
    }
    (lang, title, fonts, links)
}

// How what the window says over its page looks, in a layer of its own that any style of the program is over.
const SAYS_STYLE: &str = "  #skelpy-says { position: fixed; inset: auto 1rem 1rem; z-index: 2147483646; box-sizing: border-box; width: fit-content; max-width: 40rem; margin: 0 auto; padding: 0.75rem 1.25rem; border-radius: 0.5rem; background: #2b1111; color: #ffe9e4; font: 1rem/1.4 system-ui, sans-serif; cursor: pointer; }\n  #skelpy-says:empty { display: none; }";

/// The page every window opens: what is said first of its program, the window of today, asked for as the page is
/// read, beside the script that loads it and not after it, so the script finds it on its way, or there, and, for a
/// program whose window reads one, where the time zones are.
#[must_use]
pub fn page_html(prog: &Program, sheets: &[Sheet]) -> String {
    let (lang, title, fonts, links) = head(prog, sheets);
    let zones = if prog.window_zones() { format!(" data-zones=\"{ZONES_AT}\"") } else { String::new() };
    format!(
        "<!doctype html>{lang}<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title}</title><link rel=\"preload\" href=\"{MODULE}\" as=\"fetch\" type=\"application/wasm\" crossorigin>{fonts}\n<style>\n@layer skelpy {{\n  #skelpy-note {{ color: #666; }}\n  body:not(.slow) #skelpy-note {{ display: none; }}\n{SAYS_STYLE}\n}}\n</style>\n{links}\n<div id=\"app\"></div><p id=\"skelpy-note\"></p><p id=\"skelpy-says\" role=\"alert\"></p>\n<script src=\"{RUNTIME}\"{zones}></script>"
    )
}

/// The page of a program whose screens are compiled (`crate::compiled`): what is said first of its program, and the
/// module of the page, at `front`, which opens the window in `app` and says over the page in `skelpy-says`, where the
/// sentences Skelpy says of its own are, `says`. `preload` is what the page asks for beside its module.
///
/// The page opens the socket of its window as it is read, before anything else it asks for and before its module is
/// there: the socket keeps what it is told meanwhile for the module (crates/skelpy-front/js/connect.js), so the
/// first screen waits for the module alone, and not for a connection made after the module came. It is the one
/// script written in the page: a policy that lists the scripts a page may run says it by its hash.
///
/// The address of the socket says `version`, the version of the page, after a `?`, and the socket opened again is
/// opened at the same address: a browser keeps the page, and shows one it kept from before a new version without
/// asking when a person goes back to it, so the server is told which page it is before anything else is said.
#[must_use]
pub fn compiled_html(
    prog: &Program,
    sheets: &[Sheet],
    front: &str,
    says: &str,
    preload: &str,
    version: &str,
) -> String {
    let (lang, title, fonts, links) = head(prog, sheets);
    format!(
        "<!doctype html>{lang}<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title}</title><script>(skelpyLive=new WebSocket(location.origin.replace(\"http\",\"ws\")+\"{LIVE}?{version}\")).binaryType=\"arraybuffer\";skelpyLive.onopen=skelpyLive.onmessage=skelpyLive.onclose=e=>(skelpyLive.came??=[]).push(e)</script>{preload}{fonts}<style>@layer skelpy {{\n{SAYS_STYLE}\n}}</style>{links}<div id=\"app\"></div><p id=\"skelpy-says\" role=\"alert\" data-from=\"{says}\"></p><script type=\"module\" src=\"{front}\"></script>"
    )
}

/// What `/account` shows, for the person who is on this device: a code that makes another device the same person, a
/// place to type such a code, and the person's devices, each signed out on its own or all the others at once. It is
/// the server's, not the program's.
pub const ACCOUNT_PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>This device</title>
<style>
  body { font: 16px/1.5 system-ui, sans-serif; margin: 2rem auto; max-width: 32rem; padding: 0 1rem; color: CanvasText; background: Canvas; }
  h1 { font-size: 1.3rem; } h2 { font-size: 1rem; margin-top: 2rem; }
  button, input { font: inherit; padding: 0.4rem 0.7rem; }
  input { text-transform: uppercase; letter-spacing: 0.1em; width: 14ch; }
  #code { font: 1.6rem/1.2 ui-monospace, monospace; letter-spacing: 0.15em; margin: 0.6rem 0; }
  [role=\"status\"] { min-height: 1.5em; }
</style>
<h1>This device</h1>
<p>You are the same person on every device that has the same code. A code works once, for five minutes.</p>
<h2>Use this person on another device</h2>
<button id=\"link\">Show a code</button>
<p id=\"code\" aria-live=\"polite\"></p>
<h2>Be a person you already are</h2>
<form id=\"join\"><label for=\"typed\">Code from the other device</label><br><input id=\"typed\" autocomplete=\"off\" autocapitalize=\"characters\" spellcheck=\"false\" maxlength=\"14\"> <button>Use it</button></form>
<h2>Your devices</h2>
<p>Each device that is you, with when this server last saw it. Sign out one you do not know, or lost.</p>
<ul id=\"devices\"></ul>
<button id=\"others\">Sign out the other devices</button>
<p role=\"status\" id=\"note\"></p>
<p><a href=\"/\">Back</a></p>
<script>
const note = (text) => (document.getElementById(\"note\").textContent = text);
const post = (path, body) => fetch(path, { method: \"POST\", headers: { \"content-type\": \"application/json\" }, body: JSON.stringify(body ?? {}) });
document.getElementById(\"link\").onclick = async () => {
  const res = await post(\"/account/link\");
  if (res.status === 409) return note(\"Open the app on this device first, then come back.\");
  const { code, minutes } = await res.json();
  document.getElementById(\"code\").textContent = code;
  note(\"Type it on the other device within \" + minutes + \" minutes.\");
};
document.getElementById(\"join\").onsubmit = async (ev) => {
  ev.preventDefault();
  const res = await post(\"/account/join\", { code: document.getElementById(\"typed\").value });
  if (res.status === 429) return note(\"Too many tries. Wait a few minutes.\");
  if (!res.ok) return note(\"That code is not valid. It may have been used, or it ran out.\");
  location.href = \"/\";
};
const when = (ms) => (ms === null ? \"not seen since the server started\" : \"seen \" + new Date(ms).toLocaleString());
const later = (waiting) => (waiting ? \" A server that does not answer now signs out those it holds once it does.\" : \"\");
const list = async () => {
  const { devices } = await (await post(\"/account/devices\")).json();
  const ul = document.getElementById(\"devices\");
  ul.replaceChildren(...devices.map((d) => {
    const li = document.createElement(\"li\");
    li.append((d.current ? \"This device\" : \"Device \" + d.device.slice(0, 4).toUpperCase() + \"-\" + d.device.slice(4, 8).toUpperCase()) + \", \" + when(d.seen) + \" \");
    if (!d.current) {
      const out = document.createElement(\"button\");
      out.textContent = \"Sign out\";
      out.onclick = async () => {
        const { gone, waiting } = await (await post(\"/account/others\", { device: d.device })).json();
        note((gone === 1 ? \"That device was signed out.\" : \"That device was signed out already.\") + later(waiting));
        list();
      };
      li.append(out);
    }
    return li;
  }));
};
list();
document.getElementById(\"others\").onclick = async () => {
  const { gone, waiting } = await (await post(\"/account/others\")).json();
  note((gone === 0 ? \"There were no other devices.\" : gone === 1 ? \"One other device was signed out.\" : gone + \" other devices were signed out.\") + later(waiting));
  list();
};
</script>";

/// The cookie of a device: its token, kept from scripts, sent with what the page's own site asks, and only over an
/// encrypted connection, but on this machine, where WebKit does not take a `Secure` cookie from `http://localhost`.
#[must_use]
pub fn session_cookie(token: &str, secure: bool) -> String {
    format!("skelpy={token}; HttpOnly;{} SameSite=Lax; Path=/", if secure { " Secure;" } else { "" })
}

/// Whether a request names the server's own origin, so a page of another site cannot ask for it: the host of the
/// origin, read as a URL reads it, in small letters and without the port its scheme has by default, is the host the
/// request was sent to. An origin that is not a URL is another origin.
#[must_use]
pub fn same_origin(origin: Option<&str>, host: Option<&str>) -> bool {
    let (Some(origin), Some(host)) = (origin, host) else { return false };
    let Some((scheme, rest)) = origin.split_once("://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, after)| after).to_ascii_lowercase();
    let default = match scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => ":80",
        "https" | "wss" => ":443",
        _ => "",
    };
    let named =
        if default.is_empty() { authority.as_str() } else { authority.strip_suffix(default).unwrap_or(&authority) };
    !named.is_empty() && named == host
}

// The name or the address of a host, without its port.
fn host_name(host: Option<&str>) -> &str {
    let host = host.unwrap_or("");
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    name.trim_start_matches('[').trim_end_matches(']')
}

/// Whether a host is this machine.
#[must_use]
pub fn loopback(host: Option<&str>) -> bool {
    let name = host_name(host);
    name == "localhost" || name == "127.0.0.1" || name == "::1" || name.ends_with(".localhost")
}

/// Whether a host is a name that any site may have given this machine's address, so that its page asks a server here
/// as if it were its own: a name of the internet's, with a dot in it. An address is none, nor is a name of this machine
/// or of its own network, nor the one the server was told to listen on, `known`.
#[must_use]
pub fn rebound(host: Option<&str>, known: Option<&str>) -> bool {
    let name = host_name(host).trim_end_matches('.').to_ascii_lowercase();
    name.contains('.')
        && name.parse::<std::net::IpAddr>().is_err()
        && ![".localhost", ".local"].iter().any(|own| name.ends_with(own))
        && known.is_none_or(|known| !known.eq_ignore_ascii_case(&name))
}

/// The token of a request's cookie: none when it holds nothing a server gives a device.
#[must_use]
pub fn cookie_token(cookie: Option<&str>) -> Option<&str> {
    cookie?.split(';').filter_map(|part| part.trim().strip_prefix("skelpy=")).find(|token| is_token(token))
}

/// How much is kept of what the address of a socket says the version of its page is: more than a version is long, so
/// what is longer is still another.
pub const PAGE_SAID: usize = 32;

/// The first 16 hex digits of the SHA-256 of a text, or of bytes: a version a window says it was drawn with.
#[must_use]
pub fn digest(of: impl AsRef<[u8]>) -> String {
    sha256_hex(of)[..16].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cookie_holds_a_token_as_a_server_makes_one_and_nothing_else() {
        let token = "0123456789abcdef0123456789abcdef";
        assert_eq!(session_cookie("ab12", false), "skelpy=ab12; HttpOnly; SameSite=Lax; Path=/");
        assert_eq!(session_cookie("ab12", true), "skelpy=ab12; HttpOnly; Secure; SameSite=Lax; Path=/");
        assert_eq!(cookie_token(Some(&format!("x=1; skelpy={token}"))), Some(token));
        assert_eq!(cookie_token(Some(&format!("skelpy=x; skelpy={token}"))), Some(token), "the one that is a token");
        let long = format!("{token}0");
        for other in ["", "../../x", "%30", &token.to_uppercase(), &token[1..], &long, &token.replace('0', "g")] {
            assert_eq!(cookie_token(Some(&format!("skelpy={other}"))), None, "{other}");
        }
    }

    #[test]
    fn an_origin_is_the_server_own_or_another() {
        assert!(same_origin(Some("http://localhost:4173"), Some("localhost:4173")));
        assert!(!same_origin(Some("http://evil.example"), Some("localhost:4173")));
        assert!(!same_origin(None, Some("localhost:4173")));
        assert!(same_origin(Some("http://LocalHost:80"), Some("localhost")));
        assert!(!same_origin(Some("localhost:4173"), Some("localhost:4173")));
        for own in ["localhost:4173", "127.0.0.1:4173", "[::1]:4173", "app.localhost", "mac.local:4173", "desk:4173"] {
            assert!(!rebound(Some(own), None), "{own}");
        }
        assert!(rebound(Some("evil.example:4173"), Some("127.0.0.1")) && rebound(Some("evil.example."), None));
        assert!(!rebound(Some("dev.example:4173"), Some("dev.example")));
        assert!(loopback(Some("localhost:4173")) && loopback(Some("[::1]:80")) && !loopback(Some("example.com")));
    }
}
