//! The schema of each program held to the record of what a log holds of it (conformance/spec/schema.jsonl), which the
//! first build wrote and this one writes now:
//! of each record its version, the hash of its migrations as a log writes it, those that a log of 0.4 to 0.6 and one
//! before 0.4 hold, those under the names the program's renames had, and its fields, so a log the first build wrote opens
//! here when it opened there, and not when it did not.

use skelpy_core::check::schema::{legacy_hash, migrate_hash, schema_header, written_hash};
use skelpy_core::log::rename::Renames;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::Json;
use skelpy_runtime::disk::DiskTree;

mod common;

/// The record: of each program of the cases that compiles and has records, each record's version, the hash of its
/// migrations, those that a log of 0.4 to 0.6 and one before 0.4 hold, those under the names the program's renames had,
/// and its fields as the header of a log says them.
fn schema_record() -> String {
    let cases = common::records::conformance().join("cases");
    let mut out = String::new();
    for file in common::records::programs() {
        let path = cases.join(&file);
        let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
        let dir = path.parent().expect("a folder");
        let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
        let Ok(prog) = resolve_program(&source, &DiskTree::new(dir), &entry, false).0 else { continue };
        if prog.records.is_empty() {
            continue;
        }
        let before = prog.renames.back();
        let records = schema_header(&prog)
            .iter()
            .map(|record| {
                let mut fields = vec![
                    ("name".to_string(), Json::Text(record.name.clone())),
                    ("version".to_string(), Json::Int(record.version)),
                    ("hash".to_string(), Json::Text(record.hash.clone())),
                ];
                if let Some(said) = &record.fields {
                    fields.push(("fields".to_string(), Json::List(said.iter().cloned().map(Json::Text).collect())));
                }
                let written = |before: &Renames| Json::Text(written_hash(&prog, &record.name, before));
                fields.push(("written".to_string(), written(&Renames::default())));
                fields.push(("legacy".to_string(), Json::Text(legacy_hash(&prog, &record.name))));
                if !before.is_empty() {
                    fields.push(("renamed".to_string(), Json::Text(migrate_hash(&prog, &record.name, &before))));
                    fields.push(("written-renamed".to_string(), written(&before)));
                }
                Json::Object(fields)
            })
            .collect();
        let line =
            Json::Object(vec![("file".to_string(), Json::Text(file)), ("records".to_string(), Json::List(records))]);
        out.push_str(&line.line());
        out.push('\n');
    }
    out
}

#[test]
fn the_schema_of_each_program_is_the_one_the_record_says() {
    common::records::hold("schema.jsonl", &schema_record());
}
