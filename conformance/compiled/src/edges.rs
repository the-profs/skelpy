//! The values a compiled pure is called with beside those of the suite's record: the ones where JavaScript and the
//! evaluator part unless compiled code takes care. Whole numbers around 2^53, past which a number of JavaScript is not
//! exact, and around its square root, whose product passes it; a division of each sign, and by zero; texts whose order
//! by their bytes is not their order by their units of UTF-16, and ones long enough to count steps; names an object
//! of JavaScript holds of its own. And, whatever the kind of the parameter, the values a program is given in its
//! place as it runs, or that nothing should give it: one that was forgotten, one that is sealed, a person's, none, and
//! one of another kind.

use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::{Enum, Record, SType, TUPLE};
use skelpy_core::value::key::{Key, map_of, set_of};
use skelpy_core::value::{Currency, Held, Personal, Rec, Value};
use std::sync::Arc;

/// A generator of 32 bits from a seed (mulberry32), so the calls are the same each time they are made.
pub(crate) struct Draw(u32);

impl Draw {
    pub(crate) fn new(seed: u32) -> Draw {
        Draw(seed)
    }

    /// A number below the one asked.
    pub(crate) fn below(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 0x3d));
        (t ^ (t >> 14)) as usize % below
    }
}

/// The seed of a name, as the suite's record makes one of a file's.
pub(crate) fn seed_of(name: &str) -> u32 {
    name.encode_utf16().fold(0u32, |seed, unit| seed.wrapping_mul(31).wrapping_add(u32::from(unit)))
}

// The largest whole number JavaScript holds exactly.
const SAFE: i64 = (1 << 53) - 1;
// The whole number whose square is the first past it.
const ROOT: i64 = 94_906_266;

const INTS: [i64; 36] = [
    0,
    1,
    -1,
    2,
    -2,
    3,
    5,
    7,
    -7,
    10,
    16,
    40,
    64,
    100,
    -100,
    255,
    65_536,
    1_000_000,
    (1 << 31) - 1,
    1 << 31,
    -(1 << 31),
    1 << 32,
    ROOT - 1,
    ROOT,
    -ROOT,
    SAFE / 2,
    SAFE - 1,
    SAFE,
    SAFE + 1,
    SAFE + 2,
    -SAFE,
    -SAFE - 1,
    -SAFE - 2,
    i64::MAX,
    i64::MIN,
    i64::MIN + 1,
];

fn texts() -> Vec<String> {
    let mut texts: Vec<String> = [
        "",
        "a",
        "b",
        "A",
        "ab",
        "abc",
        " ",
        "0",
        "-7",
        "true",
        "é",
        "e\u{301}",
        "ß",
        // One unit of UTF-16 that sorts after the two of the next, whose bytes sort before.
        "\u{e000}",
        "\u{ffff}",
        "\u{10000}",
        "😀",
        "a😀",
        "a\u{ffff}",
        "__proto__",
        "constructor",
        "line\nnext",
        "\u{0}",
        "</script>",
    ]
    .map(String::from)
    .to_vec();
    // Around what a step is counted for, in bytes and in units.
    for n in [15, 16, 17, 63, 64, 65, 300] {
        texts.push("a".repeat(n));
    }
    texts.push(format!("{}b", "a".repeat(64)));
    texts.push("é".repeat(40));
    texts.push("😀".repeat(33));
    texts.push("字".repeat(70));
    // Long enough that what reads them counts more steps than a small function is charged as it is entered.
    texts.push("a".repeat(4000));
    texts.push(format!("{}b", "a".repeat(3999)));
    texts
}

fn ids() -> Vec<Value> {
    [1u8, 2, 0xff]
        .iter()
        .map(|n| {
            let mut bytes = [0u8; 16];
            bytes[0] = 0x5e;
            bytes[15] = *n;
            Value::Id(bytes)
        })
        .collect()
}

// A few of many values, the first and the last among them.
fn few(all: &[Value], most: usize) -> Vec<Value> {
    if all.len() <= most {
        return all.to_vec();
    }
    (0..most).map(|at| all[at * (all.len() - 1) / (most - 1)].clone()).collect()
}

// Some of many values, as those a list, a set, or a map holds: none, one, a few, and many, from different places among
// them. None of no values.
fn several<T: Clone>(all: &[T]) -> Vec<Vec<T>> {
    if all.is_empty() {
        return Vec::new();
    }
    let cycle = |n: usize, from: usize| (0..n).map(|at| all[(from + at * 7) % all.len()].clone()).collect();
    vec![cycle(0, 0), cycle(1, 0), cycle(1, all.len() - 1), cycle(2, 1), cycle(3, 2), cycle(17, 3), cycle(70, 0)]
}

/// The values of a kind a pure is called with, none for a kind that is not made here.
pub(crate) fn values(prog: &Program, ty: &SType, depth: usize) -> Vec<Value> {
    if depth > 3 {
        return Vec::new();
    }
    let of = |at: usize| ty.args.get(at).map(|arg| values(prog, arg, depth + 1)).unwrap_or_default();
    match ty.name.as_str() {
        "Int" => return INTS.iter().map(|n| Value::Int(*n)).collect(),
        "Text" => return texts().iter().map(|text| Value::text(text.as_str())).collect(),
        "Bool" => return vec![Value::Bool(true), Value::Bool(false)],
        "Id" => return ids(),
        "Money" => {
            let Some(currency) = ty.args.first().and_then(|arg| Currency::of(&arg.name.to_uppercase())) else {
                return Vec::new();
            };
            return [0, 1, -1, 99, 150, -250, 100_000, SAFE, SAFE + 1, i64::MAX, i64::MIN]
                .iter()
                .map(|amount| Value::Money { amount: *amount, currency })
                .collect();
        }
        "Option" => {
            let held = of(0);
            if held.is_empty() {
                return Vec::new();
            }
            let mut made = vec![Value::None];
            made.extend(few(&held, 12).into_iter().map(|value| Value::Some(Arc::new(value))));
            return made;
        }
        // And, among the values of one, what a program is given in the place of any: what is done with each value of
        // a list is done with these.
        "List" => {
            let held = of(0);
            let mut lists = several(&held);
            if let (Some(first), Some(last)) = (held.first(), held.last()) {
                lists.push(vec![first.clone(), Value::Forgotten, last.clone()]);
                lists.push(vec![personal(first.clone()), Value::None, Value::Sealed, first.clone()]);
            }
            return lists.into_iter().map(|items| Value::List(items.into())).collect();
        }
        // Some of the values of the kind of its keys are in each, and the others are not.
        "Set" => {
            let keys: Vec<Key> = of(0).into_iter().filter_map(Key::of).collect();
            return several(&keys).into_iter().map(|keys| Value::Set(set_of(keys))).collect();
        }
        "Map" => {
            let (keys, held): (Vec<Key>, _) = (of(0).into_iter().filter_map(Key::of).collect(), of(1));
            if held.is_empty() {
                return Vec::new();
            }
            let entries = |keys: Vec<Key>| {
                keys.into_iter().enumerate().map(|(at, key)| (key, held[at * 5 % held.len()].clone())).collect()
            };
            return several(&keys).into_iter().map(|keys| Value::Map(map_of(entries(keys)))).collect();
        }
        TUPLE => {
            let held: Vec<Vec<Value>> = (0..ty.args.len()).map(of).collect();
            if held.iter().any(Vec::is_empty) {
                return Vec::new();
            }
            let most = held.iter().map(Vec::len).max().unwrap_or(0).min(12);
            return (0..most)
                .map(|at| {
                    Value::Tuple(
                        held.iter().enumerate().map(|(n, all)| all[(at * (n + 1) + n) % all.len()].clone()).collect(),
                    )
                })
                .collect();
        }
        _ => {}
    }
    if let Some(record) = prog.record(&ty.name) {
        return if record.kinds.is_empty() { records(prog, record, depth) } else { Vec::new() };
    }
    if let Some(kind) = prog.enum_of(&ty.name) {
        return if kind.kinds.is_empty() { tags(prog, kind, depth) } else { Vec::new() };
    }
    Vec::new()
}

// Six records of a kind, each field of each one of the values of its kind.
fn records(prog: &Program, record: &Record, depth: usize) -> Vec<Value> {
    let held: Vec<Vec<Value>> = record.fields.iter().map(|field| values(prog, &field.ty, depth + 1)).collect();
    if held.iter().any(Vec::is_empty) {
        return Vec::new();
    }
    let version = prog.version_of(&record.name);
    (0..6)
        .map(|at| {
            let fields = record
                .fields
                .iter()
                .zip(&held)
                .enumerate()
                .map(|(n, (field, all))| {
                    let value = all[(at * (n + 3) + n) % all.len()].clone();
                    // A person's value, and in the last two records what is left of one once the person is
                    // forgotten.
                    let value = match (field.personal.is_some(), at) {
                        (false, _) => value,
                        (true, 4) => Value::Forgotten,
                        (true, 5) => personal(Value::Forgotten),
                        (true, _) => personal(value),
                    };
                    (Arc::from(field.name.as_str()), value)
                })
                .collect();
            Value::Rec(Rec::sorted_as(fields, Some((Arc::from(record.name.as_str()), version))))
        })
        .collect()
}

// Each tag of a kind, and of one that holds values three of them.
fn tags(prog: &Program, kind: &Enum, depth: usize) -> Vec<Value> {
    let mut made = Vec::new();
    for tag in &kind.tags {
        let name: Arc<str> = tag.name.as_str().into();
        if tag.holds.is_empty() {
            made.push(Value::Tag(name));
            continue;
        }
        let held: Vec<Vec<Value>> = tag.holds.iter().map(|held| values(prog, held, depth + 1)).collect();
        if held.iter().any(Vec::is_empty) {
            return Vec::new();
        }
        for at in 0..3 {
            let values = held.iter().enumerate().map(|(n, all)| all[(at * (n + 2) + n) % all.len()].clone());
            made.push(Value::Held(Held::new(name.clone(), values)));
        }
    }
    made
}

fn personal(value: Value) -> Value {
    Value::Personal(Arc::new(Personal { subject: ids()[0].clone(), value, until: None, readers: Vec::new() }))
}

// What a parameter is given whatever its kind.
fn whatever(ty: &SType, of_kind: &[Value]) -> Vec<Value> {
    let last = of_kind[of_kind.len() - 1].clone();
    let mut made =
        vec![Value::Forgotten, Value::Sealed, personal(of_kind[0].clone()), personal(last), personal(Value::Forgotten)];
    if ty.name != "Option" {
        made.push(Value::None);
    }
    made.push(if ty.name == "Int" { Value::text("7") } else { Value::Int(7) });
    made
}

/// The arguments of the calls of a pure by the kinds of its parameters, at most so many: each combination of their
/// values when those are few, and otherwise each value of each parameter beside values of the others drawn with the
/// seed, then all drawn. None when a parameter is of a kind that is not made here.
pub(crate) fn calls(prog: &Program, params: &[&SType], most: usize, seed: u32) -> Vec<Vec<Value>> {
    let mut all: Vec<Vec<Value>> = Vec::new();
    for ty in params {
        let mut of_kind = values(prog, ty, 0);
        if of_kind.is_empty() {
            return Vec::new();
        }
        let more = whatever(ty, &of_kind);
        of_kind.extend(more);
        all.push(of_kind);
    }
    if all.is_empty() {
        return vec![Vec::new()];
    }
    let whole =
        all.iter().try_fold(1usize, |whole, of_kind| whole.checked_mul(of_kind.len()).filter(|whole| *whole <= most));
    if let Some(whole) = whole {
        return (0..whole)
            .map(|mut at| {
                all.iter()
                    .map(|of_kind| {
                        let value = of_kind[at % of_kind.len()].clone();
                        at /= of_kind.len();
                        value
                    })
                    .collect()
            })
            .collect();
    }
    let mut draw = Draw::new(seed);
    let mut made = Vec::new();
    'each: for (param, of_kind) in all.iter().enumerate() {
        for value in of_kind {
            if made.len() >= most * 2 / 3 {
                break 'each;
            }
            made.push(
                all.iter()
                    .enumerate()
                    .map(
                        |(other, others)| {
                            if other == param { value.clone() } else { others[draw.below(others.len())].clone() }
                        },
                    )
                    .collect(),
            );
        }
    }
    while made.len() < most {
        made.push(all.iter().map(|of_kind| of_kind[draw.below(of_kind.len())].clone()).collect());
    }
    made
}
