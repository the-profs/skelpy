//! `skelpy processing`: the record of processing that article 30 of the GDPR asks of whoever holds personal data, worked
//! out from the program alone (docs/design/personal.md). For each purpose: what it is for, the personal fields kept for
//! it and whose, who receives them, the declarations that use them, the databases they write to, the other systems
//! they are sent to, and how long each is kept. The personal fields kept for no stated purpose are said apart, and where
//! all of it is kept at the end.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use crate::map::{program_map, system_text};
use crate::reaches::Ways;
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::{self, ItemKind, Source};
use skelpy_core::syntax::show::{show_duration, written_name};
use skelpy_core::value::json::Json;
use std::collections::HashSet;

/// A personal field as the record says it: whose it is, how long it is kept, and who receives it.
#[derive(Clone, Debug)]
pub struct Kept {
    pub field: String,
    pub whose: String,
    /// How long it is kept.
    pub term: String,
    pub received_by: Vec<String>,
}

/// Another system a purpose sends a person's data to, by the effect that sends it, and what it keeps of it.
#[derive(Clone, Debug)]
pub struct Sent {
    pub system: String,
    pub kind: &'static str,
    pub address: String,
    pub by: String,
    pub keeps: String,
}

/// What the record says of one purpose.
#[derive(Clone, Debug)]
pub struct PurposeRecord {
    pub purpose: String,
    pub text: String,
    pub data: Vec<Kept>,
    pub used_by: Vec<String>,
    pub writes: Vec<String>,
    pub sent_to: Vec<Sent>,
}

/// The record of processing.
#[derive(Clone, Debug)]
pub struct Processing {
    pub purposes: Vec<PurposeRecord>,
    pub unstated: Vec<Kept>,
    pub where_: String,
    pub rights: String,
}

fn texts(items: &[String]) -> Json {
    Json::List(items.iter().cloned().map(Json::Text).collect())
}

impl Kept {
    fn json(&self) -> Json {
        Json::Object(vec![
            ("field".into(), Json::Text(self.field.clone())),
            ("whose".into(), Json::Text(self.whose.clone())),
            ("kept".into(), Json::Text(self.term.clone())),
            ("receivedBy".into(), texts(&self.received_by)),
        ])
    }
}

impl Processing {
    /// As JSON.
    #[must_use]
    pub fn json(&self) -> Json {
        let purposes = self
            .purposes
            .iter()
            .map(|purpose| {
                let sent = purpose
                    .sent_to
                    .iter()
                    .map(|sent| {
                        Json::Object(vec![
                            ("system".into(), Json::Text(sent.system.clone())),
                            ("kind".into(), Json::Text(sent.kind.into())),
                            ("address".into(), Json::Text(sent.address.clone())),
                            ("by".into(), Json::Text(sent.by.clone())),
                            ("keeps".into(), Json::Text(sent.keeps.clone())),
                        ])
                    })
                    .collect();
                Json::Object(vec![
                    ("purpose".into(), Json::Text(purpose.purpose.clone())),
                    ("text".into(), Json::Text(purpose.text.clone())),
                    ("data".into(), Json::List(purpose.data.iter().map(Kept::json).collect())),
                    ("usedBy".into(), texts(&purpose.used_by)),
                    ("writes".into(), texts(&purpose.writes)),
                    ("sentTo".into(), Json::List(sent)),
                ])
            })
            .collect();
        Json::Object(vec![
            ("purposes".into(), Json::List(purposes)),
            ("unstated".into(), Json::List(self.unstated.iter().map(Kept::json).collect())),
            ("where".into(), Json::Text(self.where_.clone())),
            ("rights".into(), Json::Text(self.rights.clone())),
        ])
    }
}

/// The record of processing of a program.
#[must_use]
pub fn processing_of(prog: &Program) -> Processing {
    let (map, ways) = (program_map(prog), Ways::of(prog));
    let kept = |record: &ast::Record, field: &ast::Field| Kept {
        field: format!("{}.{}", record.name, field.name),
        whose: format!("the person {} names", field.personal.as_deref().unwrap_or_default()),
        term: field.keep.map_or_else(
            || "until forget".to_string(),
            |keep| format!("{} after it is written, or until forget", show_duration(keep)),
        ),
        received_by: ways.readers(&record.name, &field.name),
    };
    let personal: Vec<(&ast::Record, &ast::Field)> = prog
        .records
        .values()
        .filter_map(|at| if let ItemKind::Record(record) = &prog.items[*at].kind { Some(record) } else { None })
        .flat_map(|record| {
            record.fields.iter().filter(|field| field.personal.is_some()).map(move |field| (record, field))
        })
        .collect();
    // What uses a purpose: an effect, a pure, a view, or a message, each kind in turn.
    let mut users: Vec<(&str, &str, &Vec<String>)> = Vec::new();
    for kind in ["effect", "pure", "view", "message"] {
        for item in &prog.items {
            let (is, name, purposes) = match &item.kind {
                ItemKind::Effect(item) => ("effect", &item.name, &item.purposes),
                // A pure that asks something of a kind is there as it is written too, whatever uses it.
                ItemKind::Pure(item) | ItemKind::Versioned(item) => ("pure", &item.name, &item.purposes),
                ItemKind::View(item) => ("view", &item.name, &item.purposes),
                ItemKind::Message(item) => ("message", &item.name, &item.purposes),
                _ => continue,
            };
            if let Some(purposes) = purposes.as_ref().filter(|_| is == kind) {
                users.push((kind, written_name(name), purposes));
            }
        }
    }
    let purposes = prog
        .purposes
        .values()
        .filter_map(|at| if let ItemKind::Purpose(purpose) = &prog.items[*at].kind { Some(purpose) } else { None })
        .map(|purpose| {
            // A pure is one for each kind it is used with, or one of each kind that has an interface, and is said once.
            let mut using: Vec<(&str, &str)> = Vec::new();
            for (kind, name, _) in users.iter().filter(|(_, _, purposes)| purposes.contains(&purpose.name)) {
                if !using.contains(&(kind, name)) {
                    using.push((kind, name));
                }
            }
            PurposeRecord {
                purpose: purpose.name.clone(),
                text: purpose.text.clone(),
                data: personal
                    .iter()
                    .filter(|(_, field)| field.purposes.as_ref().is_some_and(|list| list.contains(&purpose.name)))
                    .map(|(record, field)| kept(record, field))
                    .collect(),
                used_by: using.iter().map(|(kind, name)| format!("{kind} {name}")).collect(),
                writes: using
                    .iter()
                    .filter(|(kind, _)| *kind == "effect")
                    .flat_map(|(_, name)| {
                        map.effects
                            .iter()
                            .find(|effect| effect.name == *name)
                            .map(|effect| effect.writes.clone())
                            .unwrap_or_default()
                    })
                    .collect(),
                sent_to: sent_for(prog, &purpose.name),
            }
        })
        .collect();
    Processing {
        purposes,
        unstated: personal.iter().filter(|(_, field)| field.purposes.is_none()).map(|(record, field)| kept(record, field)).collect(),
        where_: "the program's log, on its server, each personal value sealed with a key of its person kept apart from the log, so a copy or a backup of the log cannot open it once the key is deleted".into(),
        rights: "skelpy person <id> exports what is held about a person; skelpy forget <id>, or forget in the program, deletes their key and clears their values".into(),
    }
}

/// The record as a person reads it.
#[must_use]
pub fn processing_text(record: &Processing) -> String {
    let mut out = vec!["Record of processing (GDPR article 30), from the program".to_string()];
    let data = |items: &[Kept]| -> Vec<String> {
        items
            .iter()
            .flat_map(|item| {
                let by = if item.received_by.is_empty() {
                    "no one: no window receives it".to_string()
                } else {
                    item.received_by.join("; ")
                };
                [format!("  - {}, of {}, kept {}", item.field, item.whose, item.term), format!("    received by: {by}")]
            })
            .collect()
    };
    for purpose in &record.purposes {
        out.extend([String::new(), format!("Purpose {}: {}", purpose.purpose, purpose.text), "  data:".into()]);
        out.extend(data(&purpose.data));
        let used = if purpose.used_by.is_empty() { "nothing yet".to_string() } else { purpose.used_by.join(", ") };
        out.push(format!("  used by: {used}"));
        if !purpose.writes.is_empty() {
            out.push(format!("  written to databases: {}", purpose.writes.join("; ")));
        }
        for sent in &purpose.sent_to {
            out.push(format!(
                "  sent to {}, a {} at {}, by {}, which {}",
                sent.system, sent.kind, sent.address, sent.by, sent.keeps
            ));
        }
    }
    if !record.unstated.is_empty() {
        out.extend([String::new(), "Kept for no stated purpose".into()]);
        out.extend(data(&record.unstated));
    }
    if record.purposes.is_empty() && record.unstated.is_empty() {
        out.extend([String::new(), "The program keeps no personal data.".into()]);
    }
    out.extend([
        String::new(),
        format!("Where it is kept: {}.", record.where_),
        format!("A person's rights: {}.", record.rights),
    ]);
    out.join("\n")
}

// The other systems a purpose sends to, once each for an effect.
fn sent_for(prog: &Program, purpose: &str) -> Vec<Sent> {
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut out = Vec::new();
    for send in prog.sends.iter().filter(|send| send.purpose == purpose) {
        let Some(secret) = prog.secret(&send.system) else { continue };
        if !seen.insert((send.system.clone(), send.effect.clone())) {
            continue;
        }
        let kind = match secret.source {
            Source::Model => "model",
            Source::Http => "service",
            _ => "database",
        };
        let address = secret.address.clone().unwrap_or_else(|| {
            let said = system_text(prog, &secret.name);
            said.rfind(" at ").map_or(said.clone(), |at| said[at + 4..].to_string())
        });
        let keeps = if kind == "database" {
            "reads it and keeps nothing of it".to_string()
        } else if let Some(path) = &secret.forget_path {
            format!("deletes a person's data when forget asks it, at {path}")
        } else {
            "keeps nothing of it, as the program says".to_string()
        };
        out.push(Sent { system: send.system.clone(), kind, address, by: send.effect.clone(), keeps });
    }
    out
}

/// Runs `skelpy processing`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let prog = match compiled(&file, false) {
        Ok(prog) => prog,
        Err(end) => return end,
    };
    let record = processing_of(&prog);
    println!("{}", if args.has("--json") { record.json().pretty() } else { processing_text(&record) });
    End::Code(0)
}
