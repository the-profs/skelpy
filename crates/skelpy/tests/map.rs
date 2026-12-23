//! What `skelpy map` says of the bounds of a program, and what `--diff` says of them when it changes. A review reads
//! `--diff` to see what a change changed of the rules: a bound that did not change is not said to, and one that did is.

use std::path::{Path, PathBuf};
use std::process::Command;

fn folder(name: &str, app: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("skelpy-map-bounds-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    std::fs::write(dir.join("app.sky"), app).unwrap();
    dir
}

fn skelpy(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_skelpy")).args(args).current_dir(dir).output().expect("it runs");
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), said)
}

const TOTALS: &str = "record Customer {
  id: Id
  personal spent of id: Int
}
shared customers: List[Customer] = []
shared total = 0
effect add(personal spent of caller: Int) {
  allow anyone
  customers[caller] <- Customer { id: caller, spent: spent }
}
effect publish() locks customers {
  allow anyone
  total <- declassify(sum(customers, 0) { c in c.spent }, 10)
}
";

// A comment put above the effect moves its declassify down a line, and changes no rule: a declassify is named by what
// it is written to, not by its line.
#[test]
fn a_declassify_that_moved_a_line_is_no_change_of_the_bounds() {
    let before = folder("before", TOTALS);
    let after = folder("after", &TOTALS.replace("effect publish()", "// Publishes the total.\neffect publish()"));
    let (ok, said) = skelpy(&after, &["map", "app.sky", "--diff", before.join("app.sky").to_str().unwrap()]);
    assert!(ok, "{said}");
    assert_eq!(said.trim(), "no change to the rules", "a comment moved the declassify a line down:\n{said}");
}

// The number a declassify counts at least changed is a change of the bounds, which `--diff` says.
#[test]
fn a_declassify_that_counts_another_number_is_said_by_the_diff() {
    let before = folder("ten", TOTALS);
    let after = folder("twenty", &TOTALS.replace("}, 10)", "}, 20)"));
    let (ok, said) = skelpy(&after, &["map", "app.sky", "--diff", before.join("app.sky").to_str().unwrap()]);
    assert!(ok, "{said}");
    assert!(said.contains("20 rows"), "{said}");
}

// A flow that says no limit, and the same that says `limit 100`, hold the same rows: no change. And one whose effect
// says `commits 64.kib`, what it commits when it says nothing, commits the same.
#[test]
fn a_bound_said_as_its_default_is_no_change() {
    let app = "shared note = \"\"\neffect seed(text: Text) {\n  allow anyone\n  note <- text\n}\n";
    let before = folder("default", app);
    let after = folder("said", &app.replace("seed(text: Text)", "seed(text: Text) commits 64.kib waits 1.s"));
    let (ok, said) = skelpy(&after, &["map", "app.sky", "--diff", before.join("app.sky").to_str().unwrap()]);
    assert!(ok, "{said}");
    assert_eq!(said.trim(), "no change to the rules", "the effect says its defaults, which are what it had:\n{said}");
}

// Each rule a program makes flexible is said by the security report too: how long a gate keeps the keys it took, that
// what another system answers is kept in the log, and what a system does with a person's data it is sent.
#[test]
fn the_security_report_says_what_the_program_declares() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases/flows/command");
    let report = |name: &str| {
        let app = std::fs::read_to_string(cases.join(name).join("app.sky")).expect("the case's program");
        let dir = folder(&format!("security-{name}"), &app);
        let (ok, said) = skelpy(&dir, &["security", "app.sky"]);
        assert!(ok, "{said}");
        std::fs::read_to_string(dir.join("security/security.md")).expect("the report")
    };
    let gates = report("gate-keys");
    assert!(gates.contains("once for each key, kept for 30.days, signed with the secret stripe_key"), "{gates}");
    assert!(gates.contains("once for each key, kept for 90.days, signed with the secret bank_key"), "{gates}");
    let waits = report("waits");
    assert!(waits.contains("what shop answers count_products is kept in the log, in the event of its call"), "{waits}");
    assert!(!waits.contains("answers ask_help is kept"), "an answer to a person's question is not kept:\n{waits}");
    assert!(waits.contains("for support: it keeps nothing of it, as the program says"), "{waits}");
}
