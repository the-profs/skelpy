//! The browser's runtime as a server serves it: the page's JavaScript, which names the window's module by the hash of
//! its bytes, and the module, kept by a browser as long as it is the same; each compressed as the browser takes it,
//! and the same bytes whichever way it is sent.

use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Options, page, serve};
use std::io::{Read as _, Write as _};

mod common;

// What the server answers to a GET of `path` with an `Accept-Encoding`: its headers, in lower case, and its body.
fn get(port: u16, path: &str, accepted: &str) -> (String, Vec<u8>) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connected");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept-Encoding: {accepted}\r\nConnection: close\r\n\r\n"
    )
    .expect("asked");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("answered");
    let end = answer.windows(4).position(|four| four == b"\r\n\r\n").expect("headers") + 4;
    let head = String::from_utf8_lossy(&answer[..end]).to_ascii_lowercase();
    let mut body = answer[end..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        body = unchunked(&body);
    }
    (head, body)
}

fn unchunked(mut bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let line = bytes.windows(2).position(|two| two == b"\r\n").expect("a size");
        let size = usize::from_str_radix(std::str::from_utf8(&bytes[..line]).expect("hex").trim(), 16).expect("a size");
        if size == 0 {
            return out;
        }
        out.extend_from_slice(&bytes[line + 2..line + 2 + size]);
        bytes = &bytes[line + 2 + size + 2..];
    }
}

#[test]
fn the_runtime_is_sent_compressed_as_the_browser_takes_it() {
    let dir = common::folder("runtime");
    let prog = common::program(&dir, "export shared count = 0\n");
    let mut world = World::new(prog, Ids::Seeded(1));
    world.logs.echo = false;
    let options =
        Options { port: 0, hostname: Some("127.0.0.1".into()), operator_token: "t".into(), ..Options::default() };
    let server = serve(vec![world], options, None).expect("it listens");
    let port = server.port;

    // The page names the script and asks for the module beside it, each at an address with the hash of its bytes.
    let (_, html) = get(port, "/", "identity");
    let html = String::from_utf8(html).expect("text");
    assert!(html.contains(&format!("<script src=\"{}\"></script>", page::RUNTIME)), "{html}");
    assert!(html.contains(&format!("<link rel=\"preload\" href=\"{}\" as=\"fetch\"", page::MODULE)), "{html}");
    let hashed = |address: &str, kind: &str| {
        let hash = address.strip_prefix("/runtime.").and_then(|rest| rest.strip_suffix(kind)).unwrap_or("");
        hash.len() == 12 && hash.bytes().all(|b| b.is_ascii_hexdigit())
    };
    assert!(hashed(page::RUNTIME, ".js"), "{}", page::RUNTIME);
    assert!(hashed(page::MODULE, ".wasm"), "{}", page::MODULE);

    let (head, script) = get(port, page::RUNTIME, "identity");
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert!(head.contains("content-type: text/javascript"), "{head}");
    assert!(head.contains("cache-control: public, max-age=31536000, immutable"), "{head}");
    assert!(!head.contains("content-encoding"), "{head}");
    let script = String::from_utf8(script).expect("text");
    assert!(script.contains(page::MODULE), "the script loads the module at its address");
    // The runtime of another build is not there, and is not answered with the page, which is no script.
    let (head, _) = get(port, "/runtime.000000000000.js", "identity");
    assert!(head.starts_with("http/1.1 404"), "{head}");
    let (head, _) = get(port, "/runtime.js", "identity");
    assert!(head.starts_with("http/1.1 404"), "{head}");

    let (head, module) = get(port, page::MODULE, "");
    assert!(head.contains("content-type: application/wasm"), "{head}");
    assert!(head.contains("cache-control: public, max-age=31536000, immutable"), "{head}");
    assert_eq!(&module[..4], b"\0asm", "a module of WebAssembly");
    assert_eq!(module, page::RUNTIME_WASM.plain);

    // Brotli where the browser takes it, gzip where it takes only that, and neither where it refuses both.
    let (head, packed) = get(port, page::MODULE, "gzip, deflate, br");
    assert!(head.contains("content-encoding: br"), "{head}");
    assert!(head.contains("vary: accept-encoding"), "{head}");
    let mut unpacked = Vec::new();
    brotli::Decompressor::new(packed.as_slice(), 1 << 16).read_to_end(&mut unpacked).expect("Brotli");
    assert_eq!(unpacked, module);
    assert!(packed.len() * 3 < module.len() * 2, "Brotli takes a third off at least");

    let (head, packed) = get(port, page::RUNTIME, "gzip;q=1, br;q=0");
    assert!(head.contains("content-encoding: gzip"), "{head}");
    let mut unpacked = String::new();
    flate2::read::GzDecoder::new(packed.as_slice()).read_to_string(&mut unpacked).expect("gzip");
    assert_eq!(unpacked, script);

    let (head, _) = get(port, page::RUNTIME, "*;q=0");
    assert!(!head.contains("content-encoding"), "{head}");
    let _ = std::fs::remove_dir_all(&dir);
}

// What a first visit downloads of the runtime, as a browser takes it: a bound a little over what each is. Code that
// makes one larger fails this, and is then weighed against what it gives: a value written in the message of what
// cannot happen brought the window the code that writes every kind of value, 14 KB of it.
#[test]
fn the_runtime_is_no_larger_than_it_was_made() {
    const WINDOW_MOST: usize = 385_000;
    const SCRIPT_MOST: usize = 13_500;
    let (window, script) = (page::RUNTIME_WASM.brotli.len(), page::RUNTIME_JS.brotli.len());
    assert!(window <= WINDOW_MOST, "the window is {window} bytes with Brotli, and {WINDOW_MOST} at most");
    assert!(script <= SCRIPT_MOST, "the script is {script} bytes with Brotli, and {SCRIPT_MOST} at most");
}

#[test]
fn an_accepted_encoding_is_read_with_its_weight() {
    use skelpy_server::page::takes;
    assert!(takes("gzip, deflate, br", "br"));
    assert!(takes("gzip, deflate, br, zstd", "gzip"));
    assert!(!takes("gzip, deflate", "br"));
    assert!(!takes("br;q=0, gzip", "br"));
    assert!(takes("br;q=0.5", "br"));
    assert!(takes("*", "br"));
    assert!(!takes("*;q=0", "gzip"));
    assert!(!takes("", "gzip"));
    assert!(takes("GZIP", "gzip"));
}
