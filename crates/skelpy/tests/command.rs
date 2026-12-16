//! The command as a person runs it.

use std::process::Command;

fn skelpy(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).output().expect("the command runs")
}

#[test]
fn says_its_version() {
    let out = skelpy(&["--version"]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("skelpy {} (source)\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn says_its_usage_when_called_wrong() {
    let out = skelpy(&["check"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .starts_with("skelpy: skelpy check takes <file.sky | folder>\n\nusage: skelpy check")
    );
}

#[test]
fn says_what_it_cannot_do_yet() {
    let out = skelpy(&["graph", "app.sky"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("graph is not in the build in Rust yet"));
}
