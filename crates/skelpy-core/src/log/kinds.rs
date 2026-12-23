//! The kind of each name a program shares, said short: a hash of the kind and of every record and enum it reaches, kept
//! in the root of a log ([the root](../../../../docs/spec/log.md#the-root)). A log opened by a program that takes a name
//! for what the log was written with is not read to learn that its values are of the name's kind; one whose program
//! changed the kind, or a tag of an enum in it, is.

use crate::check::program::Program;
use crate::hash::sha256_hex;
use crate::syntax::ast::SType;
use crate::syntax::show::show_type;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Each shared name whose kind is known, in the order of the names, with the hash of its kind.
#[must_use]
pub fn kind_hashes(prog: &Program) -> Vec<(String, String)> {
    let mut names: Vec<(&String, &SType)> = prog.kept.iter().filter(|(name, _)| prog.shared.contains(name)).collect();
    names.sort_unstable_by_key(|(name, _)| *name);
    names
        .into_iter()
        .map(|(name, kind)| {
            let mut reached = BTreeMap::new();
            reach(prog, kind, &mut reached);
            let mut text = show_type(kind);
            for (name, said) in reached {
                let _ = write!(text, "\n{name}: {said}");
            }
            (name.clone(), sha256_hex(text.as_bytes())[..32].to_string())
        })
        .collect()
}

// Each record and enum a kind reaches, with its version and its fields, or its tags, as the program says them.
fn reach<'p>(prog: &'p Program, kind: &'p SType, reached: &mut BTreeMap<&'p str, String>) {
    for arg in &kind.args {
        reach(prog, arg, reached);
    }
    if reached.contains_key(kind.name.as_str()) {
        return;
    }
    if let Some(held) = prog.enum_of(&kind.name) {
        reached.insert(&kind.name, held.tags.join(" | "));
    } else if let Some(record) = prog.record(&kind.name) {
        let version = prog.version.get(&kind.name).copied().unwrap_or(1);
        let fields: Vec<String> =
            record.fields.iter().map(|field| format!("{} {}", field.name, show_type(&field.ty))).collect();
        reached.insert(&kind.name, format!("{version} {}", fields.join(", ")));
        for field in &record.fields {
            reach(prog, &field.ty, reached);
        }
    }
}
