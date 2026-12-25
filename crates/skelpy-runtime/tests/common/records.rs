//! What the tests that write the records of `conformance/spec/` share: the programs of the cases, the arguments made
//! at random from the kinds of a program's parameters with a seed, and a record held to what this build makes of it,
//! or written again with `SKELPY_WRITE=1`.

#![allow(dead_code)]

use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::SType;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Currency, Held, Personal, Rec, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The folder of the conformance suite.
#[must_use]
pub fn conformance() -> PathBuf {
    normal(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance"))
}

/// A record as this build makes it: written with `SKELPY_WRITE=1`, and otherwise held to the file, with the first line
/// that differs said.
///
/// # Panics
///
/// When the record is not what this build makes.
pub fn hold(name: &str, made: &str) {
    let path = conformance().join("spec").join(name);
    if std::env::var_os("SKELPY_WRITE").is_some() {
        std::fs::write(&path, made).expect("the record is written");
        return;
    }
    let held = std::fs::read_to_string(&path).unwrap_or_default();
    if held == made {
        return;
    }
    let (held_lines, made_lines): (Vec<&str>, Vec<&str>) = (held.lines().collect(), made.lines().collect());
    let at =
        held_lines.iter().zip(&made_lines).position(|(a, b)| a != b).unwrap_or(held_lines.len().min(made_lines.len()));
    let clip = |line: Option<&&str>| line.map_or("(none)".to_string(), |line| line.chars().take(300).collect());
    panic!(
        "conformance/spec/{name} is not what this build makes, from line {} ({} lines held, {} made); \
         `SKELPY_WRITE=1 cargo test` writes it:\n  held {}\n  made {}",
        at + 1,
        held_lines.len(),
        made_lines.len(),
        clip(held_lines.get(at)),
        clip(made_lines.get(at)),
    );
}

fn case_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            case_files(&path, out);
        } else if path.file_name().is_some_and(|name| name == "case.toml") {
            out.push(path);
        }
    }
}

// A path with its `.` and `..` worked out, as a join of the first build gave it.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

// The program of a folder, as its sky.json names it.
fn entry_of(folder: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(folder.join("sky.json")).ok()?;
    let manifest = parse_json(&text).ok()?;
    let Json::Object(fields) = manifest else { return None };
    match fields.iter().find(|(key, _)| key == "main") {
        Some((_, Json::Text(main))) => Some(folder.join(main)),
        Some(_) => None,
        None => Some(folder.join("app.sky")),
    }
}

/// Each program a step of a case runs, by its file from the folder of the cases: a file a command is given, or the
/// program of a folder a command is given or a server is started in.
#[must_use]
pub fn programs() -> Vec<String> {
    let cases = conformance().join("cases");
    let mut tomls = Vec::new();
    case_files(&cases, &mut tomls);
    let mut found = std::collections::BTreeSet::new();
    for toml in tomls {
        let dir = toml.parent().expect("a folder");
        let text = std::fs::read_to_string(&toml).expect("a case");
        for line in text.lines() {
            let Some(words) = line.strip_prefix("run = ").or_else(|| line.strip_prefix("serve = ")) else { continue };
            if !words.starts_with('[') || !words.ends_with(']') {
                continue;
            }
            let Ok(Json::List(words)) = parse_json(words) else { continue };
            for word in words {
                let Json::Text(word) = word else { continue };
                let at = normal(&dir.join(&word));
                let entry = if Path::new(&word).extension().is_some_and(|ext| ext == "sky") {
                    Some(at)
                } else if !word.starts_with('-') && at.join("sky.json").exists() {
                    entry_of(&at)
                } else if !word.starts_with('-') && at.is_dir() {
                    Some(at.join("app.sky"))
                } else {
                    None
                };
                if let Some(entry) = entry.filter(|entry| entry.is_file())
                    && let Ok(relative) = entry.strip_prefix(&cases)
                {
                    found.insert(slashed(relative));
                }
            }
        }
    }
    // In the order of their UTF-16, as the first build sorted them.
    let mut found: Vec<String> = found.into_iter().collect();
    found.sort_by(|a, b| skelpy_core::text::order(a, b));
    found
}

/// The seed of a file, from its name: each UTF-16 unit, as the first build worked it out.
#[must_use]
pub fn seed_of(file: &str) -> u32 {
    file.encode_utf16().fold(0u32, |seed, unit| seed.wrapping_mul(31).wrapping_add(u32::from(unit)))
}

/// A generator of 32 bits from a seed (mulberry32), so a record is the same each time it is written: a number below
/// the one asked.
pub fn random(seed: u32) -> impl FnMut(u32) -> u32 {
    let mut state = seed;
    move |below| {
        state = state.wrapping_add(0x6d2b_79f5);
        let mut t = state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 0x3d));
        (t ^ (t >> 14)) % below
    }
}

/// The numbers drawn from: small ones, and the ends of what 64 bits hold.
pub const INTS: [i64; 13] = [0, 1, -1, 2, 3, 7, 10, 42, 100, -100, 1_000_000, i64::MAX, i64::MIN];
/// The amounts drawn from.
pub const CENTS: [i64; 7] = [0, 1, 99, 150, -250, 100_000, i64::MAX];

/// The texts drawn from.
#[must_use]
pub fn texts() -> Vec<String> {
    let mut texts: Vec<String> =
        ["", "a", "abc", "  padded  ", "Ünïcödé", "ß", "😀 smile", "42", "-7", "Mixed Case"].map(String::from).to_vec();
    texts.push("a".repeat(2100));
    texts
}

/// Four identities, so that a key a call is given is often a row's.
#[must_use]
pub fn ids() -> Vec<Value> {
    (1..=4u8)
        .map(|n| {
            let mut bytes = [0u8; 16];
            bytes[0] = 0x5e;
            bytes[15] = n;
            Value::Id(bytes)
        })
        .collect()
}

/// A value of a kind, drawn, or none for a kind a record does not make; an identity is one of `ids`.
pub fn value_of(
    prog: &Program,
    ty: &SType,
    draw: &mut dyn FnMut(u32) -> u32,
    depth: usize,
    ids: &[Value],
) -> Option<Value> {
    if depth > 4 {
        return None;
    }
    let count = |n: usize| u32::try_from(n).expect("a few");
    let at = |n: u32| n as usize;
    match ty.name.as_str() {
        "Int" => return Some(Value::Int(INTS[at(draw(count(INTS.len())))])),
        "Text" => {
            let texts = texts();
            return Some(Value::text(texts[at(draw(count(texts.len())))].as_str()));
        }
        "Bool" => return Some(Value::Bool(draw(2) == 0)),
        "Id" => return Some(ids[at(draw(count(ids.len())))].clone()),
        "Money" => {
            let arg = ty.args.first()?;
            let amount = CENTS[at(draw(count(CENTS.len())))];
            return Some(Value::Money { amount, currency: Currency::of(&arg.name.to_uppercase())? });
        }
        "Option" => {
            let arg = ty.args.first()?;
            if draw(3) == 0 {
                return Some(Value::None);
            }
            return value_of(prog, arg, draw, depth + 1, ids).map(|inner| Value::Some(Arc::new(inner)));
        }
        "List" => {
            let arg = ty.args.first()?;
            let mut items = Vec::new();
            for _ in 0..draw(5) {
                items.push(value_of(prog, arg, draw, depth + 1, ids)?);
            }
            return Some(Value::List(items.into()));
        }
        _ => {}
    }
    if let Some(record) = prog.record(&ty.name) {
        let mut fields = Vec::new();
        for field in &record.fields {
            let value = value_of(prog, &field.ty, draw, depth + 1, ids)?;
            let value = if field.personal.is_some() {
                let subject = ids[at(draw(count(ids.len())))].clone();
                Value::Personal(Arc::new(Personal { subject, value, until: None, readers: Vec::new() }))
            } else {
                value
            };
            fields.push((Arc::from(field.name.as_str()), value));
        }
        let version = prog.version.get(&ty.name).copied().unwrap_or(1);
        return Some(Value::Rec(Rec::sorted_as(fields, Some((Arc::from(ty.name.as_str()), version)))));
    }
    if let Some(kind) = prog.enum_of(&ty.name)
        && !kind.tags.is_empty()
    {
        let tag = &kind.tags[at(draw(count(kind.tags.len())))];
        let held: Option<Vec<Value>> =
            tag.holds.iter().map(|held| value_of(prog, held, draw, depth + 1, ids)).collect();
        let name: Arc<str> = tag.name.as_str().into();
        return held.map(|held| {
            if held.is_empty() { Value::Tag(name) } else { Value::Held(Held::new(name, held.into_iter())) }
        });
    }
    None
}
