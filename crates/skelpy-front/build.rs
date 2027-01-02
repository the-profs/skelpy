//! The engine a compiled page keeps as a reserve (docs/design/compiled.md, "The engine as a reserve"): `skelpy-engine`
//! compiled to WebAssembly, which `skelpy build` writes beside the screens and a server serves, and which a page
//! fetches only when one of its screens asks it an expression.
//!
//! It is built by a cargo of its own, for `wasm32-unknown-unknown`, optimized whatever this build is, in the folder
//! of the target the window of a browser is built in (crates/skelpy-server/build.rs), so what the two share is
//! compiled once. It is optimized for its size, since what a person waits for is its download. The server is told
//! where it is (`DEP_SKELPY_ENGINE_MODULE`), for it holds what it sends compressed.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo says where the crate is"));
    let root = manifest.join("../..");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo says where to write"));
    for watched in ["crates/skelpy-engine", "crates/skelpy-core", "Cargo.lock", "rust-toolchain.toml"] {
        println!("cargo::rerun-if-changed={}", root.join(watched).display());
    }
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from).join("web");
    let wasm = build_engine(&root, &target);
    let module = std::fs::read(&wasm).unwrap_or_else(|err| panic!("{}: {err}", wasm.display()));
    // Written only when it changed, so what includes it is not built again for nothing.
    let held = out.join("engine.wasm");
    println!("cargo::metadata=module={}", held.display());
    if std::fs::read(&held).is_ok_and(|known| known == module) {
        return;
    }
    std::fs::write(&held, module).unwrap_or_else(|err| panic!("{}: {err}", held.display()));
}

// The engine compiled, and where its module is.
fn build_engine(root: &Path, target: &Path) -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        .args(["build", "--release", "-p", "skelpy-engine", "--target", "wasm32-unknown-unknown", "--target-dir"])
        .arg(target)
        // What this build was given for the machine it builds for is not for WebAssembly, and its wrapper, as clippy's,
        // is not asked of the engine, which the workspace's own checks look at.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR")
        // The names of its functions are of no use to a browser.
        .env("CARGO_PROFILE_RELEASE_STRIP", "symbols")
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z");
    let status = command.status().unwrap_or_else(|err| panic!("cargo did not start: {err}"));
    assert!(
        status.success(),
        "the engine did not build for WebAssembly: `rustup target add wasm32-unknown-unknown` adds what it needs"
    );
    target.join("wasm32-unknown-unknown/release/skelpy_engine.wasm")
}
