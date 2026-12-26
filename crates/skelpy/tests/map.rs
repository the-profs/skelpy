//! What `skelpy map` says of the bounds of a program, and what `--diff` says of them when it changes. A review reads
//! `--diff` to see what a change changed of the rules: a bound that did not change is not said to, and one that did is.

use std::path::{Path, PathBuf};
use std::process::Command;

fn folder(name: &str, app: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("map-bounds-{name}"));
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
  total <- declassify(customers.sum(|c| c.spent), 10)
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
    let after = folder("twenty", &TOTALS.replace("c.spent), 10)", "c.spent), 20)"));
    let (ok, said) = skelpy(&after, &["map", "app.sky", "--diff", before.join("app.sky").to_str().unwrap()]);
    assert!(ok, "{said}");
    assert!(said.contains("20 rows"), "{said}");
}

// What a pure publishes is said of the effect that calls it, however far down: it is the effect that lets it out.
#[test]
fn a_declassify_of_a_pure_is_said_of_the_effect_that_calls_it() {
    let total = "declassify(customers.sum(|c| c.spent), 10)";
    let pures = format!("pure all_spent() -> Int {{ {total} }}\npure twice() -> Int {{ all_spent() * 2 }}\n");
    let by_a_pure = folder("pure", &(pures.clone() + &TOTALS.replace(total, "twice()")));
    let (ok, said) = skelpy(&by_a_pure, &["map", "app.sky"]);
    assert!(ok, "{said}");
    assert!(
        said.contains("  bounds: the declassify in all_spent counts 10 rows at least\n  declassifies a value\n"),
        "{said}"
    );
    let fewer =
        folder("pure-fewer", &(pures.replace("c.spent), 10)", "c.spent), 5)") + &TOTALS.replace(total, "twice()")));
    let (ok, said) = skelpy(&fewer, &["map", "app.sky", "--diff", by_a_pure.join("app.sky").to_str().unwrap()]);
    assert!(ok, "{said}");
    assert!(said.contains("the declassify in all_spent counts 5 rows at least"), "{said}");
}

// A flow that says no limit, and the same that says `limit 100`, hold the same rows: no change. And one whose effect
// says `commits 64.kib`, what it commits when it says nothing, commits the same.
#[test]
fn a_bound_said_as_its_default_is_no_change() {
    let app = "shared note = \"\"\neffect seed(text: Text) {\n  allow anyone\n  note <- text\n}\n";
    let before = folder("default", app);
    let after =
        folder("said", &app.replace("seed(text: Text)", "seed(text: Text) commits 64.kib waits 1.s steps 10_000_000"));
    let (ok, said) = skelpy(&after, &["map", "app.sky", "--diff", before.join("app.sky").to_str().unwrap()]);
    assert!(ok, "{said}");
    assert_eq!(said.trim(), "no change to the rules", "the effect says its defaults, which are what it had:\n{said}");
}

// The steps a call takes are a bound of its effect: a program that lets a call compute for longer changed its rules, and
// its security report says for how long.
#[test]
fn the_steps_an_effect_says_are_in_its_map_and_in_the_security_report() {
    let app = "shared note = \"\"\neffect seed(text: Text) {\n  allow anyone\n  note <- text\n}\n";
    let before = folder("steps-default", app);
    let after = folder("steps-said", &app.replace("seed(text: Text)", "seed(text: Text) steps 50_000_000"));
    let (_, said) = skelpy(&after, &["map", "app.sky", "--diff", before.join("app.sky").to_str().unwrap()]);
    assert!(said.contains("steps 50_000_000"), "{said}");
    let (ok, said) = skelpy(&after, &["security", "app.sky"]);
    assert!(ok, "{said}");
    let report = std::fs::read_to_string(after.join("security/security.md")).expect("the report");
    assert!(report.contains("computes for 50_000_000 steps at most"), "{report}");
    assert!(report.contains("what a window reads is computed within 10_000_000 steps"), "{report}");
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
    // A key is no system that the program reaches.
    assert!(gates.contains("The program reaches no other system."), "{gates}");
    let waits = report("waits");
    assert!(waits.contains("what shop answers count_products is kept in the log, in the event of its call"), "{waits}");
    assert!(!waits.contains("answers ask_help is kept"), "an answer to a person's question is not kept:\n{waits}");
    assert!(waits.contains("for support: it keeps nothing of it, as the program says"), "{waits}");
}

// A pure that asks something of a kind is one for each kind it is used with, and is written once: the map says once what
// it publishes, and the record of processing names it once, as it is written.
#[test]
fn a_pure_for_many_kinds_is_said_once() {
    let app = "purpose support \"Answering a person's questions\"
record Note { id: Id, owner: Id, personal pay of owner: Int for support }
record Topic { id: Id, votes: Int }
interface Counted { pure times(self) -> Int }
implement Counted for Int { pure times(self) -> Int { self } }
implement Counted for Text { pure times(self) -> Int { self.length() } }
shared notes: List[Note] = []
pure paid[T: Counted](by: T) -> Int for support { by.times() * declassify(notes.sum(|one| one.pay), 10) }
effect add(personal pay of caller: Int) for support {
  allow anyone
  notes[caller] <- Note { id: caller, owner: caller, pay: pay }
}
effect totals() -> Int locks notes for support {
  allow anyone
  paid(2) + paid(\"two\")
}
";
    let dir = folder("kinds", app);
    let (ok, said) = skelpy(&dir, &["map", "app.sky"]);
    assert!(ok, "{said}");
    assert_eq!(said.matches("the declassify in paid counts 10 rows at least").count(), 1, "{said}");
    let (ok, said) = skelpy(&dir, &["processing", "app.sky"]);
    assert!(ok, "{said}");
    assert_eq!(said.matches("pure paid").count(), 1, "{said}");
    assert!(!said.contains("paid["), "{said}");
}

// What an effect says when it refuses goes to whoever calls it, so what its texts and its `err` are made of is said to
// reach them, through a name, a pure, and the effects it calls, and what only decides whether it refuses is not.
#[test]
fn what_a_refusal_is_made_of_is_said_to_reach_whoever_calls() {
    let app = "enum Why { Gone, Full(Int), Locked(Text) }
record Box { id: Id, name: Text, code: Text, weight: Int, seal: Text }
shared boxes: List[Box] = []
shared limit = 5
shared hidden = 3
pure fits(box: Box, more: Int) -> Result[Int, Why] {
  if box.weight + more > 100 { return err(Full(100 - box.weight)) }
  ok(more)
}
effect fill(id: Id, more: Int) -> Result[Int, Why] {
  allow anyone
  let box = boxes[id].or_err(Gone)?
  let left = fits(box, more)?
  if left > limit { reject \"at most {limit}\" }
  if box.seal != \"\" { err(Locked(box.name)) } else { ok(left) }
}
effect top(id: Id) -> Result[Int, Why] {
  allow id == caller
  fill(id, 1)
}
effect tidy() {
  allow caller == clock
  if hidden > 2 { reject \"{hidden}\" }
  hidden <- 1
}
";
    let (ok, said) = skelpy(&folder("refusals", app), &["map", "app.sky"]);
    assert!(ok, "{said}");
    let said: Vec<&str> = said.lines().collect();
    for line in [
        "  refuses: err(Gone), when boxes[id] is none; the err of fits(box, more); \"at most {limit}\", when left > limit; err(Locked(box.name)), when box.seal != \"\"",
        "  refuses: the err of fill(id, 1)",
        "- Box.name reaches anyone, through why fill refuses; whoever id == caller lets in, through why top refuses, and no one else",
        "- Box.weight reaches anyone, through why fill refuses; whoever id == caller lets in, through why top refuses, and no one else",
        "- Box.code reaches no window and no other effect",
        "- Box.seal reaches no window and no other effect",
        "- limit reaches anyone, through why fill refuses; whoever id == caller lets in, through why top refuses, and no one else",
        "- hidden reaches no window",
    ] {
        assert!(said.contains(&line), "{line}\n{}", said.join("\n"));
    }
}
