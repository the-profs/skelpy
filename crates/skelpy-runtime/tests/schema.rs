//! The schema of each program held to what the TypeScript build says a log holds of it (conformance/spec/schema.jsonl):
//! of each record its version, the hash of its migrations as a log writes it, the hash a log written before 0.4 holds,
//! the hash under the names the program's renames had, and its fields, so a log the first build wrote opens here when
//! it opened there, and not when it did not.

use skelpy_core::check::schema::{legacy_hash, migrate_hash, schema_header};
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::disk::DiskTree;
use std::collections::HashMap;
use std::path::Path;

fn field<'j>(json: &'j Json, name: &str) -> Option<&'j Json> {
    let Json::Object(fields) = json else { return None };
    fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

// A field as the record writes it: a text as it is, anything else as JSON.
fn said(json: &Json, name: &str) -> String {
    match field(json, name) {
        Some(Json::Text(text)) => text.clone(),
        Some(Json::List(items)) => items.iter().map(said_item).collect::<Vec<_>>().join(", "),
        Some(other) => other.line(),
        None => String::new(),
    }
}

fn said_item(json: &Json) -> String {
    match json {
        Json::Text(text) => text.clone(),
        other => other.line(),
    }
}

#[test]
fn the_schema_of_each_program_is_the_one_the_record_says() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let record = std::fs::read_to_string(root.join("spec/schema.jsonl")).expect("the record");
    let mut wrong: Vec<String> = Vec::new();
    let mut lines = 0;
    for line in record.lines().filter(|line| !line.is_empty()) {
        lines += 1;
        let line = parse_json(line).expect("a line of JSON");
        let file = said(&line, "file");
        let path = root.join("cases").join(&file);
        let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
        let dir = path.parent().expect("a folder");
        let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
        let prog = resolve_program(&source, &DiskTree::new(dir), &entry, false).0.expect("it compiles");
        let mut before: HashMap<String, String> = HashMap::new();
        for (old, now) in prog.renames.iter() {
            before.entry(now.clone()).or_insert_with(|| old.to_string());
        }
        let header = schema_header(&prog);
        let Some(Json::List(want)) = field(&line, "records") else { panic!("the records of {file}") };
        if header.len() != want.len() {
            wrong.push(format!("{file}: {} records, and the record says {}", header.len(), want.len()));
            continue;
        }
        for (got, want) in header.iter().zip(want) {
            let renamed = (!before.is_empty()).then(|| migrate_hash(&prog, &got.name, Some(&before)));
            let checks = [
                ("name", got.name.clone(), said(want, "name")),
                ("version", got.version.to_string(), said(want, "version")),
                ("hash", got.hash.clone(), said(want, "hash")),
                ("legacy", legacy_hash(&prog, &got.name), said(want, "legacy")),
                ("fields", got.fields.clone().unwrap_or_default().join(", "), said(want, "fields")),
                ("renamed", renamed.unwrap_or_default(), said(want, "renamed")),
            ];
            for (what, mine, theirs) in checks {
                if mine != theirs {
                    wrong.push(format!("{file} {}: {what} {mine}, and the record says {theirs}", got.name));
                }
            }
        }
    }
    assert!(lines > 0, "the record has lines");
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}
