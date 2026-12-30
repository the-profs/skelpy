//! The bytes of the values of the conformance suite (docs/foundation-roadmap.md, step B1): each example of the
//! specification, read and written again to the same bytes, and every frame of the logs of the cases kept in the file
//! form, which the releases of the TypeScript build wrote.

use skelpy_core::value::codec::{decode, decode_all, encode, int_field};
use skelpy_core::value::key::{Key, map_of};
use skelpy_core::value::{Held, Personal, Rec, Value};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex")).collect()
}

// A value as the specification writes it in words, as the runner of the suite shows a frame (docs/spec/values.md,
// "Its text"), to say that each example is read as the value it is, and not only to the same bytes.
fn text(value: &Value) -> String {
    let quoted = |text: &str| serde_json::to_string(text).expect("a text");
    let list = |items: &mut dyn Iterator<Item = String>| items.collect::<Vec<_>>().join(", ");
    match value {
        Value::None => "none".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Fixed(n) => format!("{}({})", n.width().name(), n.show()),
        Value::Decimal(n) => format!("decimal({})", n.show()),
        Value::Float(n) => format!("float({})", n.show()),
        Value::Time(at) => format!("time({at})"),
        Value::Duration(ms) => format!("duration({ms})"),
        Value::Date(day) => format!("date({})", day.show()),
        Value::Zoned(at) => format!("zoned({}, {})", at.at, quoted(&at.zone.name())),
        Value::TimeOfDay(time) => format!("time_of_day({})", time.show()),
        Value::Zone(zone) => format!("zone({})", quoted(&zone.name())),
        Value::Bytes(_) => format!("bytes({})", value.show()),
        Value::Tuple(items) => format!("tuple({})", list(&mut items.iter().map(text))),
        Value::Map(map) => {
            format!(
                "map({})",
                list(&mut map.iter().map(|(key, item)| format!("{}: {}", text(key.value()), text(item))))
            )
        }
        Value::Set(set) => format!("set({})", list(&mut set.iter().map(|(key, ())| text(key.value())))),
        Value::Text(s) => quoted(s),
        Value::Id(_) => format!("#{}", value.key()),
        Value::Money { amount, currency } => format!("money({amount}, {})", quoted(currency.as_str())),
        Value::List(items) => format!("[{}]", list(&mut items.iter().map(text))),
        Value::Rec(rec) => {
            let fields = list(&mut rec.iter().map(|(name, item)| format!("{name}: {}", text(item))));
            match &rec.ty() {
                Some((name, version)) => format!("{name}@{version}{{{fields}}}"),
                None => format!("{{{fields}}}"),
            }
        }
        Value::Tag(name) => format!(".{name}"),
        Value::Held(held) => format!(".{}({})", held.tag(), list(&mut held.values().iter().map(text))),
        Value::Some(inner) => format!("some({})", text(inner)),
        Value::Ok(inner) => format!("ok({})", text(inner)),
        Value::Err(inner) => format!("err({})", text(inner)),
        Value::Personal(personal) => {
            let day = personal.until.map(|day| format!(", until {day}")).unwrap_or_default();
            format!("personal({}, {}{day})", text(&personal.subject), text(&personal.value))
        }
        Value::Func(_) => unreachable!("no bytes are a function"),
        Value::Forgotten => "forgotten".into(),
        Value::Sealed => "sealed".into(),
        Value::Locked(locked) => {
            let day = locked.until.map(|day| format!(", until {day}")).unwrap_or_default();
            format!("locked({}, {} bytes{day})", text(&locked.subject), locked.sealed.len())
        }
    }
}

#[test]
fn every_example_of_the_specification_is_read_as_its_value_and_written_to_its_bytes() {
    let path = root().join("conformance/spec/values.json");
    let spec: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("the examples")).expect("JSON");
    let values = spec["values"].as_array().expect("values");
    assert!(values.len() > 20);
    for example in values {
        let hex = example["hex"].as_str().expect("hex");
        let value = decode(&bytes(hex)).unwrap_or_else(|why| panic!("{hex}: {why:?}"));
        assert_eq!(text(&value), example["text"].as_str().expect("text"), "{hex}");
        assert_eq!(encode(&value).expect("bytes"), bytes(hex), "{hex}");
    }
    // Each example is passed over whole, and what is not a value is refused when it is passed over too.
    for example in values {
        let value = bytes(example["hex"].as_str().expect("hex"));
        assert_eq!(int_field(&value, "seq"), Ok(None), "{example}");
    }
    // A record of one field, `seq: 5`; cut short, or with bytes after it, it is not a value.
    let record = [&[7u8, 1, 0, 0, 0, 3, 0, 0, 0][..], b"seq", &[2], &5i64.to_le_bytes()].concat();
    assert_eq!(int_field(&record, "seq"), Ok(Some(5)));
    assert_eq!(int_field(&record, "time"), Ok(None));
    assert!(int_field(&record[..record.len() - 1], "seq").is_err());
    assert!(int_field(&[&record[..], &[0]].concat(), "seq").is_err());
    // A bool written with a byte that is not 1 reads as false.
    assert_eq!(decode(&[1, 2]), Ok(Value::Bool(false)));
    for refused in spec["refused"].as_array().expect("refused") {
        let hex = refused["hex"].as_str().expect("hex");
        assert!(decode(&bytes(hex)).is_err(), "{}", refused["why"]);
    }
}

// The frames of a log in the file form: the magic `SKL3`, the count, and each frame, its length, its value, and its
// sum. What the frames say, and their sums, are the log's (step B5).
fn frames(log: &[u8]) -> Vec<&[u8]> {
    assert_eq!(&log[..4], b"SKL3");
    let mut out = Vec::new();
    let mut at = 8;
    while at < log.len() {
        let length = u32::from_le_bytes(log[at..at + 4].try_into().expect("four bytes")) as usize;
        out.push(&log[at + 4..at + 4 + length]);
        at += 8 + length;
    }
    assert_eq!(at, log.len());
    out
}

#[test]
fn every_frame_of_the_logs_of_the_cases_is_a_value_written_to_the_same_bytes() {
    let logs = root().join("conformance/cases/flows/logs");
    let (mut read, mut files) = (0, 0);
    for entry in std::fs::read_dir(&logs).expect("the logs") {
        // A case whose log the command writes itself holds none of the first build.
        let Ok(log) = std::fs::read(entry.expect("a log").path().join("app.sky.log")) else { continue };
        // A log in SQLite is read with the log (step B5).
        if log.starts_with(b"SQLite format 3\0") {
            continue;
        }
        files += 1;
        for frame in frames(&log) {
            let value = decode(frame).unwrap_or_else(|why| panic!("{why:?}"));
            assert!(matches!(value, Value::Rec(_)));
            assert_eq!(encode(&value).expect("bytes"), frame);
            // A field read without making the record, each value before it passed over, is the record's.
            let seq = match value.field("seq") {
                Some(Value::Int(seq)) => Some(*seq),
                _ => None,
            };
            assert_eq!(int_field(frame, "seq"), Ok(seq));
            read += 1;
        }
    }
    // The file of this version, and those of 0.1.0, 0.2.0, the format 2, and 0.3.0, each a root and its events, and the
    // log of 0.1.0 that later versions of its program migrate.
    assert_eq!(files, 6);
    assert!(read >= files * 7, "{read} frames");
}

#[test]
fn values_one_after_another_are_read_up_to_the_first_that_is_not_one() {
    let mut joined = encode(&Value::Int(1)).expect("bytes");
    joined.extend(encode(&Value::text("x")).expect("bytes"));
    let whole = joined.len();
    joined.extend([3, 9, 0, 0, 0]);
    assert_eq!(decode_all(&joined), (vec![Value::Int(1), Value::text("x")], whole));
}

// Bytes of values one inside the other, `levels` deep, each begun by the bytes `open`, the innermost `none`.
fn nested_in(open: &[u8], levels: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(levels * open.len() + 1);
    for _ in 1..levels {
        bytes.extend_from_slice(open);
    }
    bytes.push(0);
    bytes
}

// Bytes of lists one inside the other, `levels` deep, the innermost holding `none`.
fn nested(levels: usize) -> Vec<u8> {
    nested_in(&[6, 1, 0, 0, 0], levels)
}

#[test]
fn bytes_nested_deeper_than_a_reader_walks_are_not_a_value_and_run_no_reader_out_of_its_stack() {
    use skelpy_core::value::codec::{MAX_DEPTH, size};
    // As deep as a value may be: read, written again, and counted, in a build that is optimised on an eighth of the
    // stack a server's threads have, 2 MiB; a build for debugging takes many times the stack for each level.
    let stack = if cfg!(debug_assertions) { 64 << 20 } else { 256 << 10 };
    let deepest = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(|| {
            let bytes = nested(MAX_DEPTH);
            let value = decode(&bytes).expect("as deep as a value may be");
            assert_eq!(encode(&value).expect("its bytes"), bytes);
            assert_eq!(size(&value), Ok(bytes.len()));
            assert_eq!(value.depth(), MAX_DEPTH);
            assert_eq!(int_field(&bytes, "seq"), Ok(None));
            // One deeper is refused, read or written, and so are the bytes a window could send to crash a reader.
            assert!(decode(&nested(MAX_DEPTH + 1)).is_err());
            assert!(int_field(&nested(MAX_DEPTH + 1), "seq").is_err());
            assert!(decode(&nested(1_000_000)).is_err());
            assert_eq!(decode_all(&nested(1_000_000)).0, Vec::<Value>::new());
            let deeper = Value::List(vec![value].into());
            assert!(encode(&deeper).is_err() && size(&deeper).is_err());
            // Bytes that are no value, which a reader walks as deep before it finds so: a set and a map whose key is
            // a set or a map, and a person's value, as it is or sealed, whose subject is one.
            for open in [&[27, 1, 0, 0, 0][..], &[26, 1, 0, 0, 0], &[10], &[14]] {
                for levels in [MAX_DEPTH, MAX_DEPTH + 1, 1_000_000] {
                    let bytes = nested_in(open, levels);
                    assert!(decode(&bytes).is_err());
                    assert!(!matches!(int_field(&bytes, "seq"), Ok(Some(_))));
                }
            }
            // And so is each other value that holds values, as deep: records, one in two of a type, each read into
            // the shape of the one read before it at its depth, tuples, maps, tags, `some`, and a person's values.
            let holds: [fn(usize, Value) -> Value; 6] = [
                |level, held| {
                    Value::Rec(Rec::new(vec![("in".into(), held)], (level % 2 == 0).then(|| ("Box".into(), 1))))
                },
                |_, held| Value::Tuple(vec![Value::Int(0), held].into()),
                |_, held| Value::Map(map_of(vec![(Key::of(Value::Int(0)).expect("a key"), held)])),
                |_, held| Value::Held(Held::new("Box".into(), vec![held].into_iter())),
                |_, held| Value::Some(held.into()),
                |_, value| {
                    Value::Personal(
                        Personal { subject: Value::Id([7; 16]), value, until: None, readers: vec![] }.into(),
                    )
                },
            ];
            for hold in holds {
                let value = (1..MAX_DEPTH).fold(Value::Int(1), |held, level| hold(level, held));
                let bytes = encode(&value).expect("its bytes");
                assert_eq!(size(&value), Ok(bytes.len()));
                assert_eq!(value.depth(), MAX_DEPTH);
                // Twice: the second time each record is read by the shape the first left at its depth.
                for _ in 0..2 {
                    assert_eq!(decode(&bytes).as_ref(), Ok(&value));
                }
                let deeper = hold(0, value);
                assert!(encode(&deeper).is_err() && size(&deeper).is_err());
            }
        })
        .expect("a thread")
        .join();
    assert!(deepest.is_ok());
}
