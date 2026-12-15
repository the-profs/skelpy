//! The reader of the logs the first build wrote held to what that build reads of them (conformance/spec/logs.jsonl):
//! of each log of the conformance suite, and of the logs of `conformance/spec/logs/`, its bytes as the journal reads
//! them, its frames, each person's value opened with the keys beside it, its checkpoints, and its keys.

use skelpy_core::hash::{Sha256, sha256_hex};
use skelpy_core::log::frame::{Scanned, frame_kind, framed, legacy_frames, scan_frames};
use skelpy_core::value::Value;
use skelpy_core::value::codec::encode;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::log::keys::open_value;
use skelpy_runtime::log::old::{Form, read_old};
use std::path::Path;

fn line_of(path: &str, root: &Path) -> Json {
    let old = match read_old(&root.join(path)) {
        Ok(old) => old,
        Err(why) => return Json::Object(vec![("unread".into(), Json::Text(why))]),
    };
    let mut fields: Vec<(String, Json)> = Vec::new();
    let form = if old.form == Form::Sqlite { "sqlite" } else { "file" };
    fields.push(("form".into(), Json::Text(form.into())));
    fields.push(("bytes".into(), Json::Text(sha256_hex(&old.bytes))));
    fields.push(("length".into(), Json::Int(i64::try_from(old.bytes.len()).expect("a length"))));
    let scanned = if framed(&old.bytes) { scan_frames(&old.bytes) } else { Ok(legacy_frames(&old.bytes)) };
    let Scanned { values, end, lost } = match scanned {
        Ok(scanned) => scanned,
        Err(damage) => {
            fields.push(("damage".into(), Json::Text(damage.0)));
            return Json::Object(fields);
        }
    };
    let subjects: Vec<Json> = old.keys.subjects().into_iter().map(|subject| Json::Text(subject.into())).collect();
    let mut keys = old.keys;
    if let Some(Value::Rec(held)) = values.first().and_then(|root| root.field("keys")) {
        for (subject, key) in &held.fields {
            if let Value::Text(key) = key {
                keys.adopt(subject, key);
            }
        }
    }
    for value in &values {
        if frame_kind(value) == "key"
            && let (Some(Value::Text(subject)), Some(Value::Text(key))) = (value.field("subject"), value.field("key"))
        {
            keys.adopt(subject, key);
        }
    }
    let mut opened = Sha256::new();
    for value in &values {
        let bytes = encode(&open_value(value, &keys).expect("a value that opens")).expect("bytes");
        opened.update(u32::try_from(bytes.len()).expect("a length").to_le_bytes());
        opened.update(&bytes);
    }
    let count = |n: usize| Json::Int(i64::try_from(n).expect("a count"));
    fields.push(("frames".into(), count(values.len())));
    fields.push(("end".into(), count(end)));
    fields.push(("lost".into(), count(lost)));
    fields.push(("opened".into(), Json::Text(opened.hex())));
    let checkpoints = old
        .checkpoints
        .iter()
        .map(|checkpoint| {
            Json::Object(vec![
                ("n".into(), Json::Int(checkpoint.n)),
                ("seq".into(), Json::Int(checkpoint.seq)),
                ("frame".into(), Json::Text(sha256_hex(&checkpoint.frame))),
            ])
        })
        .collect();
    fields.push(("checkpoints".into(), Json::List(checkpoints)));
    fields.push(("keys".into(), Json::List(subjects)));
    Json::Object(fields)
}

#[test]
fn every_log_reads_as_the_first_build_reads_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let record = std::fs::read_to_string(root.join("conformance/spec/logs.jsonl")).expect("the record");
    let mut lines = 0;
    for line in record.lines().filter(|line| !line.is_empty()) {
        let want = parse_json(line).expect("a line of JSON");
        let Json::Object(mut fields) = want.clone() else { panic!("a record") };
        let (_, Json::Text(path)) = fields.remove(0) else { panic!("the log first") };
        let got = line_of(&path, &root);
        assert_eq!(got.line(), Json::Object(fields).line(), "{path}");
        lines += 1;
    }
    assert!(lines >= 9, "the record has its logs");
}
