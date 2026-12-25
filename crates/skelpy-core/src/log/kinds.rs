//! The kind of each name a program shares, said short: a hash of the kind and of every record and enum it reaches, kept
//! in the root of a log ([the root](../../../../docs/spec/log.md#the-root)). A log opened by a program that takes a name
//! for what the log was written with is not read to learn that its values are of the name's kind; one whose program
//! changed the kind, or a tag of an enum in it, is.

use crate::check::program::Program;
use crate::hash::sha256_hex;
use crate::syntax::ast::SType;
use crate::syntax::show::{show_kinds, show_tag, show_type};
use std::fmt::Write as _;

/// Each shared name whose kind is known, in the order of the names, with the hash of its kind.
#[must_use]
pub fn kind_hashes(prog: &Program) -> Vec<(String, String)> {
    let mut names: Vec<(&String, &SType)> = prog.kept.iter().filter(|(name, _)| prog.shared.contains(name)).collect();
    names.sort_unstable_by_key(|(name, _)| *name);
    names
        .into_iter()
        .map(|(name, kind)| {
            let mut reached = prog.reached([kind]);
            reached.sort_unstable();
            let mut text = show_type(kind);
            for name in reached {
                if let Some(said) = said(prog, name) {
                    let _ = write!(text, "\n{name}: {said}");
                }
            }
            (name.clone(), sha256_hex(text.as_bytes())[..32].to_string())
        })
        .collect()
}

// A record as the program declares it, or a message of one, its version and its fields, or an enum, its tags, each after
// the kinds it takes; none for a kind of the language.
fn said(prog: &Program, name: &str) -> Option<String> {
    let kinds = show_kinds(prog.kinds_of(name));
    let kinds = if kinds.is_empty() { kinds } else { format!("{kinds} ") };
    if let Some(one) = prog.enum_of(name) {
        return Some(format!("{kinds}{}", one.tags.iter().map(show_tag).collect::<Vec<_>>().join(" | ")));
    }
    let record = &prog.record_behind(name)?.name;
    let version = prog.version.get(record).copied().unwrap_or(1);
    let fields: Vec<String> =
        prog.fields_of(name).map(|field| format!("{} {}", field.name, show_type(&field.ty))).collect();
    Some(format!("{kinds}{version} {}", fields.join(", ")))
}
