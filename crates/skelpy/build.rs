//! What the command says of how it was built: the version of Rust that compiled it, which the software bill of
//! materials of `skelpy security` names as the platform a program runs on.

fn main() {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let said = std::process::Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .unwrap_or_default();
    let version = said.split_whitespace().nth(1).unwrap_or("unknown").to_string();
    println!("cargo:rustc-env=SKELPY_RUSTC={version}");
    println!("cargo:rerun-if-env-changed=RUSTC");
}
