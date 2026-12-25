//! The reader of the logs the first build wrote held to the record of what they read as (conformance/spec/logs.jsonl),
//! which the first build wrote and this one writes now:
//! of each log of the conformance suite, and of the logs of `conformance/spec/logs/`, its bytes as the journal reads
//! them, its frames, each person's value opened with the keys beside it, its checkpoints, and its keys.

use skelpy_core::hash::{Sha256, sha256_hex};
use skelpy_core::log::checkpoint::{checkpoint_of, checkpoint_value};
use skelpy_core::log::event::{Event, crossing_value, event_from, event_value, record};
use skelpy_core::log::frame::{Scanned, frame_kind, framed, legacy_frames, scan_frames};
use skelpy_core::log::jobs::Jobs;
use skelpy_core::log::outbox::{Outbox, fold_crossings};
use skelpy_core::log::rename::{Renames, rename_event};
use skelpy_core::log::rows::{RowFold, is_row_patch, row_patch};
use skelpy_core::log::sent::Sent;
use skelpy_core::value::Value;
use skelpy_core::value::codec::decode;
use skelpy_core::value::codec::encode;
use skelpy_core::value::json::Json;
use skelpy_runtime::log::keys::open_value;
use skelpy_runtime::log::old::{Form, read_old};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

mod common;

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
        for (subject, key) in &held.fields() {
            if let Value::Text(key) = key {
                keys.adopt(subject, key, 0);
            }
        }
    }
    for value in &values {
        if frame_kind(value) == "key"
            && let (Some(Value::Text(subject)), Some(Value::Text(key))) = (value.field("subject"), value.field("key"))
        {
            keys.adopt(subject, key, 0);
        }
    }
    let mut opened = Sha256::new();
    for value in &values {
        let bytes = encode(&open_value(value, &keys, 0).expect("a value that opens")).expect("bytes");
        opened.update(u32::try_from(bytes.len()).expect("a length").to_le_bytes());
        opened.update(&bytes);
    }
    let events: Vec<Event> = values
        .iter()
        .filter(|value| frame_kind(value).is_empty())
        .map(|value| event_from(&open_value(value, &keys, 0).expect("it opens")))
        .collect();
    let count = |n: usize| Json::Int(i64::try_from(n).expect("a count"));
    fields.push(("frames".into(), count(values.len())));
    fields.push(("end".into(), count(end)));
    fields.push(("lost".into(), count(lost)));
    fields.push(("opened".into(), Json::Text(opened.hex())));
    fields.extend(said(&events));
    let checkpoints = old
        .checkpoints
        .iter()
        .map(|checkpoint| {
            Json::Object(vec![
                ("n".into(), Json::Int(checkpoint.n)),
                ("seq".into(), Json::Int(checkpoint.seq)),
                ("frame".into(), Json::Text(sha256_hex(&checkpoint.frame))),
                ("again".into(), Json::Text(again(&checkpoint.frame))),
            ])
        })
        .collect();
    fields.push(("checkpoints".into(), Json::List(checkpoints)));
    fields.push(("keys".into(), Json::List(subjects)));
    Json::Object(fields)
}

// The SHA-256 of values, each after the length of its bytes.
fn sha_of(values: &[Value]) -> String {
    let mut hash = Sha256::new();
    for value in values {
        let bytes = encode(value).expect("bytes");
        hash.update(u32::try_from(bytes.len()).expect("a length").to_le_bytes());
        hash.update(&bytes);
    }
    hash.hex()
}

// A checkpoint read and written back, by the SHA-256 of its bytes.
fn again(frame: &[u8]) -> String {
    let value = decode(&frame[4..frame.len() - 4]).expect("a checkpoint");
    let data = checkpoint_of(&value).expect("a checkpoint");
    sha256_hex(encode(&checkpoint_value(&data)).expect("bytes"))
}

// What the events of a log say, as the record writes it: each written back, each read under other names, what they
// wrote of each name, the messages that wait after them, and the jobs. Each patch of rows is, besides, the one the rows
// before and after it make.
fn said(events: &[Event]) -> Vec<(String, Json)> {
    let mut renames = Renames::default();
    for (old, new) in [
        ("bump", "lift"),
        ("write", "jot"),
        ("Note", "Memo"),
        ("notes", "memos"),
        ("count", "total"),
        ("ship", "send"),
        ("orders", "stock"),
        ("notify", "tell"),
    ] {
        renames.names.insert(old, new.to_string());
    }
    let mut written: BTreeMap<String, Value> = BTreeMap::new();
    let mut folds: HashMap<String, RowFold> = HashMap::new();
    for event in events {
        let Value::Rec(writes) = &event.writes else { continue };
        for (name, value) in &writes.fields() {
            let name = name.to_string();
            if is_row_patch(value) {
                let before = match folds.remove(&name) {
                    Some(fold) => fold.finish(),
                    None => written.get(&name).cloned().unwrap_or(Value::None),
                };
                let mut fold = RowFold::new(Some(&before));
                fold.apply(value);
                let after = fold.finish();
                assert_eq!(row_patch(&before, &after).as_ref(), Some(value), "the patch of {name} at {}", event.seq);
                folds.insert(name, RowFold::new(Some(&after)));
            } else {
                folds.remove(&name);
                written.insert(name, value.field("after").cloned().unwrap_or_else(|| value.clone()));
            }
        }
    }
    for (name, fold) in folds {
        written.insert(name, fold.finish());
    }
    let box_ = fold_crossings(events, Outbox::default(), &mut Sent::default(), false);
    let outbox: Vec<Value> = box_.iter().map(|(_, job)| crossing_value(job)).collect();
    let mut jobs = Jobs::default();
    for event in events {
        jobs.replay(event);
    }
    let pending: Vec<Value> = jobs
        .iter()
        .map(|(_, job)| {
            let mut fields = vec![
                ("name", Value::text(job.name.as_str())),
                ("args", Value::List(job.args.clone().into())),
                ("at", Value::Int(job.at)),
                ("owner", job.owner.as_deref().map_or(Value::None, Value::text)),
            ];
            if let Some(tenant) = &job.tenant {
                fields.push(("tenant", tenant.clone()));
            }
            record(fields)
        })
        .collect();
    let written = written.into_iter().map(|(name, value)| (name, Json::Text(sha_of(&[value])))).collect();
    vec![
        ("events".into(), Json::Text(sha_of(&events.iter().map(event_value).collect::<Vec<_>>()))),
        (
            "renamed".into(),
            Json::Text(sha_of(
                &events.iter().map(|event| event_value(&rename_event(&renames, event))).collect::<Vec<_>>(),
            )),
        ),
        ("written".into(), Json::Object(written)),
        ("outbox".into(), Json::Text(sha_of(&outbox))),
        ("pending".into(), Json::Text(sha_of(&pending))),
    ]
}

// The logs read: those of the cases, and those of `conformance/spec/logs/`, kept as the first build made them.
fn logs(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            logs(&path, root, out);
        } else if path.extension().is_some_and(|ext| ext == "log") {
            out.push(path.strip_prefix(root).expect("in the repository").to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The record: of each log, the form it is kept in, its bytes, its frames, each person's value opened with the keys
/// beside it, what its events say, its checkpoints, and the subjects of its keys.
fn logs_record() -> String {
    let root = common::records::conformance().parent().expect("the repository").to_path_buf();
    let mut found = Vec::new();
    logs(&root.join("conformance/cases"), &root, &mut found);
    logs(&root.join("conformance/spec/logs"), &root, &mut found);
    found.sort_by(|a, b| skelpy_core::text::order(a, b));
    let mut out = String::new();
    for path in found {
        let Json::Object(fields) = line_of(&path, &root) else { unreachable!("a line is an object") };
        let mut line = vec![("log".to_string(), Json::Text(path))];
        line.extend(fields);
        out.push_str(&Json::Object(line).line());
        out.push('\n');
    }
    out
}

#[test]
fn every_log_reads_as_the_record_says() {
    common::records::hold("logs.jsonl", &logs_record());
}
