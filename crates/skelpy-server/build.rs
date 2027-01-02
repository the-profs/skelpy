//! The browser's runtime a server serves (docs/foundation-roadmap.md, step B9): the window, `skelpy-web` compiled to
//! WebAssembly, and the JavaScript of the page, `crates/skelpy-web/js/runtime.js`, which loads it. Each is at an
//! address with the hash of its bytes, so a browser keeps it as long as they are the same, and the script, which names
//! the module, changes its address when the module does. Each is compressed here once, with Brotli and with gzip, so a
//! server sends it as small as a browser reads it and spends nothing on it as it serves. The time zones, which a window
//! has only when its program reads one, are served beside them in the same way, and so is the engine, which the page of
//! compiled screens fetches when one asks it an expression: `skelpy-front` builds it (`crates/skelpy-front/build.rs`).
//!
//! The window is built by a cargo of its own, for `wasm32-unknown-unknown`, optimized whatever this build is, in a
//! folder of the target of its own, so it never waits for the lock of the build that runs this. It is optimized for
//! its size, since what a person waits for is its download (docs/compare.md, "The screens side by side").

use sha2::Digest as _;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo says where the crate is"));
    let root = manifest.join("../..");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo says where to write"));
    for watched in
        ["crates/skelpy-web", "crates/skelpy-client", "crates/skelpy-core", "Cargo.lock", "rust-toolchain.toml"]
    {
        println!("cargo::rerun-if-changed={}", root.join(watched).display());
    }
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from).join("web");
    let wasm = build_window(&root, &target);
    let module = std::fs::read(&wasm).unwrap_or_else(|err| panic!("{}: {err}", wasm.display()));
    let zones = std::fs::read(root.join("crates/skelpy-core/data/offsets.txt")).expect("the offsets of the time zones");
    let hash = |bytes: &[u8]| hex(&sha2::Sha256::digest(bytes)[..6]);
    let address = format!("/runtime.{}.wasm", hash(&module));
    let engine =
        PathBuf::from(std::env::var("DEP_SKELPY_ENGINE_MODULE").expect("skelpy-front says where the engine is"));
    println!("cargo::rerun-if-changed={}", engine.display());
    let engine = std::fs::read(&engine).unwrap_or_else(|err| panic!("{}: {err}", engine.display()));
    println!("cargo::rustc-env=SKELPY_RUNTIME_ZONES=/zones.{}.txt", hash(&zones));
    let js = std::fs::read_to_string(root.join("crates/skelpy-web/js/runtime.js")).expect("the runtime's JavaScript");
    assert!(js.contains("__SKELPY_MODULE__"), "runtime.js says where its module is with __SKELPY_MODULE__");
    let js = js.replace("__SKELPY_MODULE__", &address);
    println!("cargo::rustc-env=SKELPY_RUNTIME_SCRIPT=/runtime.{}.js", hash(js.as_bytes()));
    write_all(&out.join("runtime.wasm"), &module);
    write_all(&out.join("runtime.js"), js.as_bytes());
    write_all(&out.join("zones.txt"), &zones);
    for (name, bytes) in [
        ("runtime.wasm", module.as_slice()),
        ("runtime.js", js.as_bytes()),
        ("zones.txt", zones.as_slice()),
        ("engine.wasm", engine.as_slice()),
    ] {
        write_all(&out.join(format!("{name}.br")), &brotli(bytes));
        write_all(&out.join(format!("{name}.gz")), &gzip(bytes));
    }
    println!("cargo::rustc-env=SKELPY_RUNTIME_MODULE={address}");
}

// The window compiled, and where its module is.
fn build_window(root: &Path, target: &Path) -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        .args(["build", "--release", "-p", "skelpy-web", "--target", "wasm32-unknown-unknown", "--target-dir"])
        .arg(target)
        // What this build was given for the machine it builds for is not for WebAssembly, and its wrapper, as clippy's,
        // is not asked of the window, which the workspace's own checks look at.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR")
        // The names of its functions are of no use to a browser.
        .env("CARGO_PROFILE_RELEASE_STRIP", "symbols")
        // As small as the compiler makes it, a fifth less to download than made for speed, 107 KB with Brotli, which
        // a first visit on a phone's network sees as half a second, 2.4 s where it would be 2.9. Made for speed, a
        // change would cost a page 75 to 86 µs less of script, a seventh, which no one sees. Both were measured with
        // the screens beside others (docs/compare.md), and are again when a window is made otherwise.
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z");
    let status = command.status().unwrap_or_else(|err| panic!("cargo did not start: {err}"));
    assert!(
        status.success(),
        "the window did not build for WebAssembly: `rustup target add wasm32-unknown-unknown` adds what it needs"
    );
    target.join("wasm32-unknown-unknown/release/skelpy_web.wasm")
}

fn write_all(path: &Path, bytes: &[u8]) {
    // Written only when it changed, so what includes it is not built again for nothing.
    if std::fs::read(path).is_ok_and(|held| held == bytes) {
        return;
    }
    std::fs::write(path, bytes).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

fn brotli(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(&mut out, 1 << 16, 11, 22);
        writer.write_all(bytes).expect("compressed");
    }
    out
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    writer.write_all(bytes).expect("compressed");
    writer.finish().expect("compressed")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}
