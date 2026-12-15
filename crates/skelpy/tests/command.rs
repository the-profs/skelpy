//! The command as a person runs it.

use std::process::Command;

#[test]
fn says_its_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_skelpy")).arg("--version").output().expect("the command runs");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("skelpy {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn says_what_it_cannot_do_yet() {
    let out = Command::new(env!("CARGO_BIN_EXE_skelpy")).arg("check").output().expect("the command runs");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not complete yet"));
}
