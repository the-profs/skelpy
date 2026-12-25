//! A step of a migration that says only what changed, `migrate Job 1 -> 2 { urgent: false }`: it is the step that says
//! every field, to a program and to a log, and what is said of each mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::check::schema::{RecordHeader, schema_header, schema_problems, written_hash};
use skelpy_core::errors::CompileError;
use skelpy_core::errors::kinds::kind_of;
use skelpy_core::log::rename::Renames;
use skelpy_core::syntax::parser::parse;

const JOB: &str = "record Job { id: Id, owner: Id, personal title of owner: Text, length: Duration, urgent: Bool }
shared jobs: List[Job] = []
pure noon() -> Int { 12 }
";

fn program(text: &str) -> Result<Program, CompileError> {
    parse(text, None).and_then(compile)
}

// What a log holds of each record of a program with these steps.
fn header(record: &str, steps: &str) -> Vec<RecordHeader> {
    schema_header(&program(&format!("{record}{steps}")).unwrap_or_else(|why| panic!("{why}\n{steps}")))
}

#[test]
fn a_step_that_says_what_changed_is_the_one_that_says_every_field() {
    const REST: &str = "id: id, owner: owner, title: title";
    let read = "id: Id, owner: Id, personal title of owner: Text";
    for (short, long) in [
        // A field more, one of another kind, one less.
        (
            "migrate Job 1 -> 2 { urgent: false }",
            format!(
                "migrate Job 1 -> 2 ({read}, length: Duration) {{ Job {{ {REST}, length: length, urgent: false }} }}"
            ),
        ),
        (
            "migrate Job 1 -> 2 (length: Int) { length: length * 1.min }",
            format!(
                "migrate Job 1 -> 2 (length: Int, {read}, urgent: Bool) {{ Job {{ {REST}, length: length * 1.min, urgent: urgent }} }}"
            ),
        ),
        (
            "migrate Job 1 -> 2 { }",
            format!(
                "migrate Job 1 -> 2 ({read}, length: Duration, urgent: Bool) {{ Job {{ {REST}, length: length, urgent: urgent }} }}"
            ),
        ),
        // What the program says is called as it is, and is no field of the rows.
        (
            "migrate Job 1 -> 2 { length: noon() * 1.hour, urgent: noon() > 3 }",
            format!("migrate Job 1 -> 2 ({read}) {{ Job {{ {REST}, length: noon() * 1.hour, urgent: noon() > 3 }} }}"),
        ),
        // Each step from the one before, in whatever order they are written.
        (
            "migrate Job 2 -> 3 { length: hours * 1.hour }
             migrate Job 1 -> 2 (hours: Int) { urgent: false }",
            format!(
                "migrate Job 1 -> 2 (hours: Int, {read}) {{ Job {{ {REST}, urgent: false, hours: hours }} }}
                 migrate Job 2 -> 3 {{ Job {{ {REST}, length: hours * 1.hour, urgent: urgent }} }}"
            ),
        ),
        // One that says every field after one that says what changed, and before.
        (
            "migrate Job 1 -> 2 { urgent: false }
             migrate Job 2 -> 3 { Job { id: id, owner: owner, title: title, length: length, urgent: not urgent } }",
            format!(
                "migrate Job 1 -> 2 ({read}, length: Duration) {{ Job {{ {REST}, length: length, urgent: false }} }}
                 migrate Job 2 -> 3 {{ Job {{ {REST}, length: length, urgent: not urgent }} }}"
            ),
        ),
        (
            "migrate Job 1 -> 2 (id: Id, title: Text) { Job { id: id, owner: id, shown: title, length: 1.hour } }
             migrate Job 2 -> 3 { title: \"\", urgent: false }",
            "migrate Job 1 -> 2 (id: Id, title: Text) { Job { id: id, owner: id, shown: title, length: 1.hour } }
             migrate Job 2 -> 3 { Job { id: id, owner: owner, title: \"\", length: length, urgent: false } }"
                .to_string(),
        ),
    ] {
        assert_eq!(header(JOB, short), header(JOB, &long), "{short}");
    }
    // A record that takes kinds.
    let page = "record Page[T] { id: Id, rows: List[T], size: Int }\nshared pages: List[Page[Text]] = []\n";
    assert_eq!(
        header(page, "migrate Page 1 -> 2 { size: rows.length() }"),
        header(
            page,
            "migrate Page 1 -> 2 (id: Id, rows: List[T]) { Page { id: id, rows: rows, size: rows.length() } }"
        )
    );
}

#[test]
fn the_steps_that_made_the_rows_of_a_log_stay_as_they_were() {
    let of = |fields: &str, steps: &str| {
        let text = format!("record Job {{ id: Id, {fields} }}\nshared jobs: List[Job] = []\n{steps}");
        program(&text).unwrap_or_else(|why| panic!("{why}\n{text}"))
    };
    let problems = |was: &Program, now: &Program| schema_problems(now, &schema_header(was), "the log");
    let two = of("hours: Int, urgent: Bool", "migrate Job 1 -> 2 { urgent: false }");
    let other = "migrate Job 1 -> 2 is not the one that made the rows of the log; put it back as it was, and say what else changes in migrate Job 3 -> 4";
    // A step after it may take away what it left, or what it made.
    for (fields, steps) in [
        (
            "hours: Int, urgent: Bool, note: Text",
            "migrate Job 1 -> 2 { urgent: false }\nmigrate Job 2 -> 3 { note: \"\" }",
        ),
        ("urgent: Bool", "migrate Job 1 -> 2 { urgent: false }\nmigrate Job 2 -> 3 { }"),
        ("hours: Int", "migrate Job 1 -> 2 { urgent: false }\nmigrate Job 2 -> 3 { }"),
        // The record has its fields in another order.
        ("urgent: Bool, hours: Int", "migrate Job 1 -> 2 { urgent: false }\nmigrate Job 2 -> 3 { }"),
    ] {
        assert_eq!(problems(&two, &of(fields, steps)), [""; 0], "{steps}");
        assert_eq!(problems(&two, &of(fields, &steps.replace("urgent: false", "urgent: true"))), [other], "{steps}");
    }
    // A step whose body is not a record is written as one when another comes after it.
    let whole = "migrate Job 1 -> 2 (id: Id, hours: Int) {
          if hours > 9 { Job { id: id, hours: hours, urgent: true } } else { Job { id: id, hours: 1, urgent: false } } }";
    let fields = "migrate Job 1 -> 2 (hours: Int) { hours: if hours > 9 { hours } else { 1 }, urgent: hours > 9 }";
    let was = of("hours: Int, urgent: Bool", whole);
    let next = of("hours: Int, urgent: Bool, note: Text", &format!("{fields}\nmigrate Job 2 -> 3 {{ note: \"\" }}"));
    assert_eq!(problems(&was, &next), [""; 0]);
    assert_eq!(problems(&was, &was), [""; 0]);
    assert_eq!(problems(&was, &of("hours: Int, urgent: Bool", fields)).len(), 1);
    // A log of 0.6 holds one hash of every step, with the fields as they are written.
    let read = "id: Id, hours: Int";
    let long =
        |fields: &str| of("hours: Int, urgent: Bool", &format!("migrate Job 1 -> 2 ({read}) {{ Job {{ {fields} }} }}"));
    let made = long("id: id, hours: hours, urgent: false");
    let mut held = schema_header(&made);
    held[0].hash = written_hash(&made, "Job", &Renames::default());
    assert!(held[0].hash.starts_with("2:"));
    for now in [&made, &two] {
        assert_eq!(schema_problems(now, &held, "the log"), [""; 0]);
    }
    assert_eq!(
        schema_problems(&long("id: id, hours: hours, urgent: true"), &held, "the log"),
        [
            "the steps of migrate Job are not those that made the rows of the log; put them back as they were, and say what else changes in migrate Job 2 -> 3"
        ]
    );
    // Its hash is of the version it is at, so a step after that one is held to what the rows have.
    let renamed = of(
        "hours: Int",
        &format!(
            "migrate Job 1 -> 2 ({read}) {{ Job {{ id: id, days: hours }} }}\nmigrate Job 2 -> 3 {{ hours: days }}"
        ),
    );
    assert_eq!(
        schema_problems(&renamed, &held, "the log"),
        [
            "migrate Job 2 -> 3 reads days: Int, and the log holds Job at version 2, where its rows have no days; say what it starts as, { days: ... }"
        ]
    );
}

#[test]
fn a_record_changed_without_a_step_is_told_the_step_with_only_what_changed() {
    let was = header("record Job { id: Id, name: Text, hours: Int }\nshared jobs: List[Job] = []\n", "");
    let problems = |record: &str, steps: &str| {
        schema_problems(
            &program(&format!("{record}\nshared jobs: List[Job] = []\n{steps}")).expect("it compiles"),
            &was,
            "the log",
        )
    };
    for (record, write) in [
        (
            "record Job { id: Id, name: Text, hours: Int, urgent: Bool }",
            "adds urgent: Bool: migrate Job 1 -> 2 { urgent: ... }",
        ),
        ("record Job { id: Id, name: Text }", "removes hours: Int: migrate Job 1 -> 2 { }"),
        (
            "record Job { id: Id, name: Text, length: Duration }",
            "adds length: Duration and removes hours: Int: migrate Job 1 -> 2 (hours: Int) { length: ... }",
        ),
        (
            "record Job { id: Id, name: Text, hours: Float }",
            "adds hours: Float and removes hours: Int: migrate Job 1 -> 2 (hours: Int) { hours: ... }",
        ),
    ] {
        let (said, step) = write.split_once(": migrate").expect("a step");
        let [why] = &problems(record, "")[..] else { panic!("one problem of {record}") };
        assert_eq!(
            why,
            &format!(
                "record Job {said} without a migration, and the log holds rows of it as they were: write migrate{step}"
            )
        );
        // What it says to write is a step, once its values are.
        let value = match record {
            _ if record.contains("Bool") => "false",
            _ if record.contains("Float") => "0.0",
            _ => "hours * 1.hour",
        };
        assert_eq!(problems(record, &format!("migrate{}", step.replace("...", value))), [""; 0], "{record}");
    }
}

#[test]
fn a_mistake_of_a_step_says_what_to_write() {
    for (steps, kind, reason, help) in [
        (
            "migrate Job 1 -> 2 { urgent: false }\nmigrate Job 2 -> 3 { length: hours * 1.hour }",
            "migrate-reads",
            "the first step of a migration of Job says the fields it reads, with their kinds: hours",
            "migrate Job 1 -> 2 (hours: ...) {",
        ),
        (
            "migrate Job 1 -> 2 (id: Id, title: Text) { Job { id: id, title: title } }\nmigrate Job 2 -> 3 { urgent: true, owner: id }",
            "migrate-reads",
            "migrate Job 2 -> 3 leaves length as it was, and the step before it makes no length",
            "say what it starts as, migrate Job 2 -> 3 { length: ... }",
        ),
        (
            "migrate Job 1 -> 2 { ..job, urgent: false }",
            "migrate-reads",
            "a step says only what changed, and the other fields are as they were",
            "migrate Job 1 -> 2 { urgent: false }",
        ),
        ("migrate Job 1 -> 2 { urgnt: false }", "no-field", "Job has no field urgnt", "did you mean `urgent`?"),
        ("migrate Job 1 -> 2 { urgent: true, urgent: false }", "arguments", "urgent is given twice", ""),
        ("migrate Job 1 -> 2 { urgent: 3 }", "wrong-kind", "urgent of Job is Bool, found Int", ""),
        (
            "migrate Job 1 -> 2 (hours: Int, hours: Int) { length: hours * 1.hour }",
            "migrate-reads",
            "the first step of a migration of Job says the fields it reads, each once, and hours is said twice",
            "migrate Job 1 -> 2 (hours: Int) {",
        ),
    ] {
        let why = program(&format!("{JOB}{steps}")).err().unwrap_or_else(|| panic!("no mistake in {steps}"));
        assert_eq!((why.reason.as_str(), why.help.as_deref().unwrap_or("")), (reason, help), "{steps}");
        assert_eq!(kind_of(&why.reason), Some(kind), "{reason}");
    }
}
