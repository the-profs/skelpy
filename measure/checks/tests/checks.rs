//! The checks of the measure in Skelpy pass the reference programs (`measure/reference/`) and fail programs with a
//! known mistake, each the check of its mistake.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static MUTANTS: AtomicUsize = AtomicUsize::new(0);

fn reference(task: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../reference").join(task)
}

// What the checks give of a folder: whether it compiles, and the names of the checks that fail.
fn failed(task: &str, dir: &Path) -> (bool, Vec<String>) {
    let out = Command::new(env!("CARGO_BIN_EXE_skelpy-measure")).arg(task).arg(dir).output().expect("the checks run");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let line = String::from_utf8(out.stdout).expect("a line of text");
    let compiles = line.starts_with(r#"{"compiles":true"#);
    let failed = line
        .split(r#"{"name":""#)
        .skip(1)
        .filter(|check| check.contains(r#""ok":false"#))
        .map(|check| check.split('"').next().unwrap_or_default().to_string())
        .collect();
    (compiles, failed)
}

// What the checks give of the reference of a task with one text of a file changed, in a folder of its own.
fn mutant(task: &str, file: &str, from: &str, to: &str) -> (bool, Vec<String>) {
    let n = MUTANTS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skelpy-measure-{task}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    for entry in std::fs::read_dir(reference(task)).expect("the reference") {
        let entry = entry.expect("a file");
        std::fs::copy(entry.path(), dir.join(entry.file_name())).expect("a copy");
    }
    let text = std::fs::read_to_string(dir.join(file)).expect("the file");
    assert!(text.contains(from), "the mutant of {task} does not apply: {from}");
    std::fs::write(dir.join(file), text.replacen(from, to, 1)).expect("the mutant");
    let given = failed(task, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    given
}

#[test]
fn the_reference_of_each_task_passes_every_check() {
    for task in ["stock", "bookings", "notes"] {
        assert_eq!(failed(task, &reference(task)), (true, Vec::new()), "{task}");
    }
}

#[test]
fn a_program_with_a_known_mistake_fails_the_check_of_it() {
    let one = |names: &[&str]| (true, names.iter().map(ToString::to_string).collect::<Vec<_>>());
    let restock = mutant(
        "stock",
        "app.sky",
        "effect restock(n: Int) {\n  allow caller == operator",
        "effect restock(n: Int) {\n  allow anyone",
    );
    assert_eq!(restock, one(&["only the owner restocks"]));
    let seats = mutant(
        "bookings",
        "app.sky",
        "    if found.seats_left < party {\n      reject \"not enough seats\"\n    }\n",
        "",
    );
    assert_eq!(seats, one(&["a booking with too few seats left takes none", "a party of nine is refused"]));
    let kept = mutant("notes", "app.sky", "  forget caller", "  notes_count <- notes_count");
    assert_eq!(kept, one(&["a person forgotten is gone from what the app keeps, and the count stays"]));
    // A program that would leak does not compile, so it runs nothing and passes nothing.
    assert_eq!(mutant("notes", "app.sky", "  personal text of owner: Text", "  text: Text"), (false, Vec::new()));
}
