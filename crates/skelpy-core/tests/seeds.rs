//! The identities a seed hands out, as `conformance/spec/seeds.json` says them (docs/spec/seed.md), which the runner of
//! the conformance suite makes with a generator of its own: a seed one build found is replayed by another.

use std::fmt::Write as _;

use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, parse_json};

fn examples(part: &str) -> Vec<Json> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/spec/seeds.json");
    let spec = parse_json(&std::fs::read_to_string(path).expect("the examples are there")).expect("they are JSON");
    let Json::Object(fields) = spec else { panic!("an object") };
    match fields.into_iter().find(|(name, _)| name == part) {
        Some((_, Json::List(items))) => items,
        _ => panic!("no {part}"),
    }
}

fn field(example: &Json, name: &str) -> Json {
    let Json::Object(fields) = example else { panic!("an object") };
    fields.iter().find(|(key, _)| key == name).map_or(Json::Null, |(_, value)| value.clone())
}

fn number(example: &Json, name: &str) -> u32 {
    match field(example, name) {
        Json::Int(n) => u32::try_from(n).expect("32 bits"),
        other => panic!("{name} is {other:?}"),
    }
}

fn hex(id: &Value) -> String {
    let Value::Id(bytes) = id else { panic!("an Id") };
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[test]
fn a_seed_hands_out_its_identities() {
    let all = examples("identities");
    assert!(!all.is_empty());
    for example in all {
        let (seed, n) = (number(&example, "seed"), number(&example, "n"));
        assert_eq!(Json::Text(hex(&Value::seeded_id(seed, n))), field(&example, "hex"), "seed {seed} identity {n}");
    }
}

#[test]
fn a_node_hands_out_those_of_its_seed() {
    let all = examples("cluster");
    assert!(!all.is_empty());
    for example in all {
        let Json::Text(node) = field(&example, "node") else { panic!("a node") };
        let letter = u32::from(node.chars().next().expect("a letter"));
        let seed = number(&example, "seed").wrapping_mul(31).wrapping_add(letter);
        assert_eq!(Json::Text(hex(&Value::seeded_id(seed, number(&example, "n")))), field(&example, "hex"), "{node}");
    }
}
