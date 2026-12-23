//! The versions of the records: each `migrate` steps a record from one version to the next, from 1.

use super::program::Program;
use super::types::{Ty, TyKind, fits, show};
use super::walk::free_names;
use crate::errors::{Result, fail};
use crate::syntax::ast::{ExprKind, ItemKind, Migrate};
use crate::value::json::Json;
use crate::value::number::Number;
use std::collections::BTreeSet;

/// Checks the migrations of each record, and keeps the version each record is at.
///
/// # Errors
///
/// A migration of a record that is not one, or one that does not step from the version before it to the next.
pub fn check_migrates(prog: &mut Program) -> Result<()> {
    let mut by_record: Vec<(String, Vec<usize>)> = Vec::new();
    for &at in &prog.migrates {
        let ItemKind::Migrate(step) = &prog.items[at].kind else { continue };
        match by_record.iter_mut().find(|(name, _)| *name == step.record) {
            Some((_, steps)) => steps.push(at),
            None => by_record.push((step.record.clone(), vec![at])),
        }
    }
    let names: Vec<String> = prog.records.keys().map(str::to_string).collect();
    for name in names {
        prog.version.insert(name, 1);
    }
    for (name, mut steps) in by_record {
        if !prog.records.contains(&name) {
            return fail(prog.span(steps[0]), format!("unknown record {name}"));
        }
        let step_of = |at: usize| match &prog.items[at].kind {
            ItemKind::Migrate(step) => (step.from, step.to),
            _ => unreachable!(),
        };
        steps.sort_by_key(|at| step_of(*at).0);
        let mut expect = 1;
        for at in steps {
            let (from, to) = step_of(at);
            if from != expect || to != from + 1 {
                return fail(prog.span(at), format!("migrate {name} must step from {expect} to {}", expect + 1));
            }
            expect = to;
        }
        prog.version.insert(name, expect);
    }
    Ok(())
}

/// What a log holds of a record: its name, its version, the hash of the migrations that made it, and its fields at
/// that version, each as `personal name: Type` says it, which a log written before fields were kept does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordHeader {
    /// The record.
    pub name: String,
    /// Its version.
    pub version: i64,
    /// The hash of its migrations.
    pub hash: String,
    /// Its fields.
    pub fields: Option<Vec<String>>,
}

// A type as the header says it: `List[Order]`.
fn type_text(ty: &crate::syntax::ast::SType) -> String {
    match &ty.arg {
        Some(arg) => format!("{}[{}]", ty.name, type_text(arg)),
        None => ty.name.clone(),
    }
}

/// What a log holds of each record of the program, in the order of their names.
#[must_use]
pub fn schema_header(prog: &Program) -> Vec<RecordHeader> {
    let mut names: Vec<&str> = prog.records.keys().collect();
    names.sort_by(|a, b| crate::text::order(a, b));
    names
        .into_iter()
        .filter_map(|name| {
            let record = prog.record(name)?;
            let fields = record
                .fields
                .iter()
                .map(|field| {
                    let personal = if field.personal.is_some() { "personal " } else { "" };
                    format!("{personal}{}: {}", field.name, type_text(&field.ty))
                })
                .collect();
            Some(RecordHeader {
                name: name.to_string(),
                version: prog.version.get(name).copied().unwrap_or(1),
                hash: migrate_hash::<std::hash::RandomState>(prog, name, None),
                fields: Some(fields),
            })
        })
        .collect()
}

// The steps of a record's migrations, in the order of the versions they step from.
fn steps_of<'p>(prog: &'p Program, name: &str) -> Vec<&'p crate::syntax::ast::Migrate> {
    let mut steps: Vec<&crate::syntax::ast::Migrate> = prog
        .migrates
        .iter()
        .filter_map(|at| match &prog.item(*at).kind {
            ItemKind::Migrate(step) if step.record == name => Some(step),
            _ => None,
        })
        .collect();
    steps.sort_by_key(|step| step.from);
    steps
}

/// The hash of a record's migrations, so a log is not opened by a program whose migrations of it say something else.
/// It covers what the steps say and not where they are written: the hash of the text of each step as the first build
/// wrote its expressions, one after another. `before` maps a name of the program to the one the log knew, so a
/// migration that names a renamed record hashes as it did when the log was written.
#[must_use]
pub fn migrate_hash<S: std::hash::BuildHasher>(
    prog: &Program,
    name: &str,
    before: Option<&std::collections::HashMap<String, String, S>>,
) -> String {
    let steps = steps_of(prog, name);
    if steps.is_empty() {
        return String::new();
    }
    let texts: Vec<String> = steps.iter().map(|step| expr_json(&step.body, false, before).line()).collect();
    format!("2:{}", hash_text(&texts.join("\n")))
}

/// The hash that logs written before 0.4 hold: it also covered where the fields of a record in a step are written.
#[must_use]
pub fn legacy_hash(prog: &Program, name: &str) -> String {
    let steps = steps_of(prog, name);
    if steps.is_empty() {
        return String::new();
    }
    let texts: Vec<String> =
        steps.iter().map(|step| expr_json::<std::hash::RandomState>(&step.body, true, None).line()).collect();
    hash_text(&texts.join("\n"))
}

// The djb2 hash of a text's UTF-16 code units, in hex, as the first build hashed it.
fn hash_text(text: &str) -> String {
    let mut hash: u32 = 5381;
    for unit in text.encode_utf16() {
        hash = (hash << 5).wrapping_add(hash).wrapping_add(u32::from(unit));
    }
    format!("{hash:x}")
}

/// An expression as the first build wrote it as JSON: each node its kind first and then what it holds, in the order
/// that build made them, without where it is; with `at`, the places of the fields of a record, as a log before 0.4
/// hashed them. A name `before` knows is written as the name the log knew.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn expr_json<S: std::hash::BuildHasher>(
    e: &crate::syntax::ast::Expr,
    at: bool,
    before: Option<&std::collections::HashMap<String, String, S>>,
) -> Json {
    use crate::syntax::ast::{ExprKind, Part, Pattern, Unop};
    let text = |s: &str| Json::Text(before.and_then(|map| map.get(s)).map_or_else(|| s.to_string(), Clone::clone));
    let node = |k: &str, rest: Vec<(&str, Json)>| {
        let mut fields = vec![("k".to_string(), text(k))];
        fields.extend(rest.into_iter().map(|(key, value)| (key.to_string(), value)));
        Json::Object(fields)
    };
    let sub = |e: &crate::syntax::ast::Expr| expr_json(e, at, before);
    let all = |es: &[crate::syntax::ast::Expr]| Json::List(es.iter().map(|e| expr_json(e, at, before)).collect());
    let span = |s: &crate::errors::Span| {
        let mut fields =
            vec![("line".to_string(), Json::Int(i64::from(s.line))), ("col".to_string(), Json::Int(i64::from(s.col)))];
        if let Some(file) = &s.file {
            fields.push(("file".to_string(), Json::Text(file.to_string())));
        }
        Json::Object(fields)
    };
    let maybe = |fields: &mut Vec<(&str, Json)>, key: &'static str, value: Option<Json>| {
        if let Some(value) = value {
            fields.push((key, value));
        }
    };
    match &e.kind {
        ExprKind::Int(n) => node("int", vec![("n", Json::Text(n.to_string()))]),
        ExprKind::Literal(n) => node("number", vec![("n", text(&n.text))]),
        ExprKind::Number(n) => node("number", vec![("kind", text(&n.kind_name())), ("n", text(&n.show()))]),
        ExprKind::Text(s) => node("text", vec![("s", text(s))]),
        ExprKind::Interp(parts) => node(
            "interp",
            vec![(
                "parts",
                Json::List(
                    parts
                        .iter()
                        .map(|part| match part {
                            Part::Lit(s) => Json::Object(vec![("k".into(), text("lit")), ("s".into(), text(s))]),
                            Part::Expr(e) => Json::Object(vec![("k".into(), text("expr")), ("e".into(), sub(e))]),
                        })
                        .collect(),
                ),
            )],
        ),
        ExprKind::Bool(v) => node("bool", vec![("v", Json::Bool(*v))]),
        ExprKind::Money { cents, cur } => {
            node("money", vec![("cents", Json::Text(cents.to_string())), ("cur", text(cur))])
        }
        ExprKind::Name(n) => node("name", vec![("n", text(n))]),
        ExprKind::Unop { op, a } => {
            let op = match op {
                Unop::Not => "not",
                Unop::Neg => "neg",
                Unop::Bits => "bits",
            };
            node("unop", vec![("op", text(op)), ("a", sub(a))])
        }
        ExprKind::Binop { op, a, b } => node("binop", vec![("op", text(op)), ("a", sub(a)), ("b", sub(b))]),
        ExprKind::Call { name, args, as_, in_ } => {
            let mut fields = vec![("name", text(name)), ("args", all(args))];
            maybe(&mut fields, "as", as_.as_deref().map(text));
            maybe(&mut fields, "in", in_.as_deref().map(sub));
            node("call", fields)
        }
        ExprKind::Field { a, name, at: place, rec, blank } => {
            let mut fields = vec![("a", sub(a)), ("name", text(name))];
            maybe(&mut fields, "at", place.as_ref().filter(|_| at).map(span));
            maybe(&mut fields, "rec", rec.as_deref().map(text));
            maybe(&mut fields, "blank", blank.as_deref().map(sub));
            node("field", fields)
        }
        ExprKind::Index { a, i } => node("index", vec![("a", sub(a)), ("i", sub(i))]),
        ExprKind::Preview { name, args } => node("preview", vec![("name", text(name)), ("args", all(args))]),
        ExprKind::Method { recv, name, args, kind, as_, in_, purpose } => {
            let mut fields = vec![("recv", sub(recv)), ("name", text(name)), ("args", all(args))];
            maybe(&mut fields, "kind", kind.as_ref().map(type_json));
            maybe(&mut fields, "as", as_.as_deref().map(text));
            maybe(&mut fields, "in", in_.as_deref().map(sub));
            maybe(&mut fields, "purpose", purpose.as_ref().map(|p| Json::Object(vec![("name".into(), text(&p.name))])));
            node("method", fields)
        }
        ExprKind::List(xs) => node("list", vec![("xs", all(xs))]),
        ExprKind::None => node("none", Vec::new()),
        ExprKind::Some(value) => node("some", vec![("value", sub(value))]),
        ExprKind::Is { a, pattern } => {
            let pattern = match pattern {
                Pattern::None => Json::Object(vec![("k".into(), text("none"))]),
                Pattern::Some(name) => Json::Object(vec![("k".into(), text("some")), ("name".into(), text(name))]),
                Pattern::Tag(name) => Json::Object(vec![("k".into(), text("tag")), ("name".into(), text(name))]),
            };
            node("is", vec![("a", sub(a)), ("pattern", pattern)])
        }
        ExprKind::Fold { list, init, acc, item, body } => node(
            "fold",
            vec![
                ("list", sub(list)),
                ("init", sub(init)),
                ("acc", text(acc)),
                ("item", text(item)),
                ("body", sub(body)),
            ],
        ),
        ExprKind::If { cond, then, els } => {
            node("if", vec![("cond", sub(cond)), ("then", sub(then)), ("else", sub(els))])
        }
        ExprKind::Declassify { expr, rows: None } => node("declassify", vec![("expr", sub(expr))]),
        ExprKind::Declassify { expr, rows: Some(rows) } => {
            node("declassify", vec![("expr", sub(expr)), ("rows", Json::Int(*rows))])
        }
        ExprKind::Pending(name) => node("pending", vec![("name", text(name))]),
        ExprKind::Refusal(name) => node("refusal", vec![("name", text(name))]),
        ExprKind::Phrase { set, key, args } => {
            node("phrase", vec![("set", text(set)), ("key", text(key)), ("args", all(args))])
        }
        ExprKind::Offline => node("offline", Vec::new()),
        ExprKind::Forgotten(subject) => node("forgotten", vec![("subject", sub(subject))]),
        ExprKind::Related { who, row, relation, roles, rows, by } => {
            let mut fields = vec![("who", sub(who)), ("row", sub(row)), ("relation", text(relation))];
            maybe(
                &mut fields,
                "roles",
                roles.as_ref().map(|roles| Json::List(roles.iter().map(|r| text(r)).collect())),
            );
            maybe(&mut fields, "rows", rows.as_deref().map(sub));
            maybe(&mut fields, "by", by.as_deref().map(text));
            node("related", fields)
        }
        ExprKind::Map { list, item, body, agg, init, by, where_ } => {
            let mut fields = vec![("list", sub(list)), ("item", text(item)), ("body", sub(body))];
            maybe(&mut fields, "agg", agg.map(|agg| text(agg.name())));
            maybe(&mut fields, "init", init.as_deref().map(sub));
            maybe(&mut fields, "by", by.as_deref().map(text));
            maybe(&mut fields, "where", where_.as_deref().map(sub));
            node("map", fields)
        }
        ExprKind::Record { name, fields } => {
            let fields = fields
                .iter()
                .map(|field| {
                    let mut out =
                        vec![("name".to_string(), text(&field.name)), ("value".to_string(), sub(&field.value))];
                    if at && let Some(place) = &field.at {
                        out.push(("at".to_string(), span(place)));
                    }
                    Json::Object(out)
                })
                .collect();
            node("record", vec![("name", text(name)), ("fields", Json::List(fields))])
        }
        ExprKind::Currency { a, cur } => node("currency", vec![("a", sub(a)), ("cur", text(cur))]),
    }
}

// A type as the first build wrote it as JSON, without where it is.
fn type_json(ty: &crate::syntax::ast::SType) -> Json {
    let mut fields = vec![("name".to_string(), Json::Text(ty.name.clone()))];
    if let Some(arg) = &ty.arg {
        fields.push(("arg".to_string(), type_json(arg)));
    }
    Json::Object(fields)
}

/// Each record of a log that the program cannot read as it was written, one line each: one it no longer has, at its
/// version or later, unless it retired it; or one whose migrations or fields changed at the same version.
#[must_use]
pub fn schema_problems(prog: &Program, prior: &[RecordHeader]) -> Vec<String> {
    let header = schema_header(prog);
    let mut problems = Vec::new();
    for record in prior {
        if prog.retired.contains(&record.name) {
            continue;
        }
        let Some(current) = header.iter().find(|item| item.name == record.name) else {
            problems.push(format!(
                "schema header does not match: missing {} version {}: the log holds record {}, which the program no longer has; declare it, name it with was, or give it up with retired {}",
                record.name, record.version, record.name, record.name
            ));
            continue;
        };
        if current.version < record.version {
            problems.push(format!(
                "schema header does not match: missing {} version {}: the program has {} at version {}",
                record.name, record.version, record.name, current.version
            ));
        } else if current.version == record.version && !same_migrations(prog, &current.name, &record.hash) {
            problems.push(format!("schema header does not match: {}", record.name));
        } else if current.version == record.version
            && let (Some(was), Some(now)) = (&record.fields, &current.fields)
            && (was.len() != now.len() || was.iter().zip(now).any(|(was, now)| !same_field(prog, was, now)))
        {
            let has = |fields: &[String], one: &str| fields.iter().any(|field| same_field(prog, field, one));
            let added: Vec<&str> = now.iter().filter(|field| !has(was, field)).map(String::as_str).collect();
            let removed: Vec<&str> = was.iter().filter(|field| !has(now, field)).map(String::as_str).collect();
            let mut said = Vec::new();
            if !added.is_empty() {
                said.push(format!("adds {}", added.join(", ")));
            }
            if !removed.is_empty() {
                said.push(format!("removes {}", removed.join(", ")));
            }
            let said = if said.is_empty() { "changes its fields".to_string() } else { said.join(" and ") };
            // The step reads the fields as the log holds them, which it says with their kinds.
            let reads: Vec<&str> = was.iter().map(|field| field.strip_prefix("personal ").unwrap_or(field)).collect();
            problems.push(format!(
                "record {} {said} without a migration, and the log holds rows of it as they were: write migrate {} {} -> {} ({}) {{ {} {{ ... }} }}",
                record.name,
                record.name,
                record.version,
                record.version + 1,
                reads.join(", "),
                record.name
            ));
        } else if current.version > record.version
            && let Some(was) = &record.fields
            && let Some(step) = steps_of(prog, &record.name).into_iter().find(|step| step.from == record.version)
        {
            // The first step the log needs reads its rows as the log holds them, which the header says.
            for (name, wants) in step_reads(prog, &record.name, step) {
                let held = was
                    .iter()
                    .map(|field| field.strip_prefix("personal ").unwrap_or(field))
                    .find(|field| field.split_once(':').is_some_and(|(held, _)| held.trim() == name));
                let said = match &wants {
                    Reads::Said(kind) => format!("{name}: {}", type_text(kind)),
                    Reads::Made(Some(kind)) if !kind.is_any() => format!("{name}: {}", show(kind)),
                    Reads::Made(_) => name.clone(),
                };
                let wrong = match held {
                    None => format!("its rows have no {name}"),
                    Some(held) => {
                        let kind = held.split_once(':').map_or("", |(_, kind)| kind.trim());
                        let same = match &wants {
                            Reads::Said(said) => resolved(prog, kind) == resolved(prog, &type_text(said)),
                            Reads::Made(Some(made)) => {
                                let kind = header_kind(prog, kind);
                                fits(&kind, made) && fits(made, &kind)
                            }
                            Reads::Made(None) => true,
                        };
                        if same {
                            continue;
                        }
                        format!("its rows hold {held}")
                    }
                };
                problems.push(format!(
                    "migrate {} {} -> {} reads {said}, and the log holds {} at version {}, where {wrong}",
                    record.name, step.from, step.to, record.name, record.version
                ));
            }
        }
    }
    problems
}

// The fields of a row a step reads, each with the kind it reads it as when that is known: those the first step says,
// or, for a later one, the names it reads among the fields the step before it made, of the kind that step made each.
fn step_reads<'p>(prog: &'p Program, record: &str, step: &'p Migrate) -> Vec<(String, Reads<'p>)> {
    if let Some(reads) = &step.reads {
        return reads.iter().map(|param| (param.name.clone(), Reads::Said(&param.ty))).collect();
    }
    let before = steps_of(prog, record).into_iter().find(|before| before.to == step.from);
    let Some(ExprKind::Record { fields, .. }) = before.map(|before| &before.body.kind) else { return Vec::new() };
    let mut out: Vec<(String, Reads)> = Vec::new();
    for name in free_names(&step.body, &BTreeSet::new()) {
        if out.iter().any(|(one, _)| *one == name) {
            continue;
        }
        if let Some(made) = fields.iter().find(|field| field.name == name) {
            out.push((name, Reads::Made(prog.types.get(&made.value.id).cloned())));
        }
    }
    out
}

// What a step reads a field as: the kind the first step says, or the kind the step before it made, when that is known.
enum Reads<'p> {
    Said(&'p crate::syntax::ast::SType),
    Made(Option<Ty>),
}

// A kind as a header writes it, as the program names it now: a currency in capitals, and a record or an enum the program
// renamed with `was` by its name now. A name the program no longer knows stays as it is.
fn resolved(prog: &Program, text: &str) -> String {
    let text = text.trim();
    let (name, arg) = match text.split_once('[') {
        Some((name, rest)) => (name.trim(), rest.strip_suffix(']').map(str::trim)),
        None => (text, None),
    };
    let name = prog.renames.get(name).map_or(name, String::as_str);
    match arg {
        Some(arg) if name == "Money" => format!("Money[{}]", arg.to_uppercase()),
        Some(arg) => format!("{name}[{}]", resolved(prog, arg)),
        None => name.to_string(),
    }
}

// A kind as a header writes it, `Money[eur]` or `List[Order]`, read as the program reads a kind now: a currency in any
// case, and a record or an enum the program renamed with `was` by its name now. What the program does not know is any
// kind.
fn header_kind(prog: &Program, text: &str) -> Ty {
    let text = text.trim();
    let (name, arg) = match text.split_once('[') {
        Some((name, rest)) => (name.trim(), rest.strip_suffix(']').map(str::trim)),
        None => (text, None),
    };
    if let Some(number) = Number::of(name) {
        return Ty::of(TyKind::Number(number));
    }
    let inner = |arg: Option<&str>| arg.map_or_else(Ty::any, |arg| header_kind(prog, arg));
    match name {
        "Text" => Ty::of(TyKind::Text),
        "Bool" => Ty::of(TyKind::Bool),
        "Id" => Ty::of(TyKind::Id),
        "Time" => Ty::of(TyKind::Time),
        "Money" => Ty::of(TyKind::Money(arg.map(str::to_uppercase))),
        "List" => Ty::list(inner(arg)),
        "Option" => Ty::opt(inner(arg)),
        "Personal" | "Replica" => inner(arg),
        _ => {
            let now = prog.renames.get(name).map_or(name, String::as_str);
            if prog.enums.contains(now) {
                Ty::of(TyKind::Tag(Some(now.to_string())))
            } else if prog.records.contains(now) || prog.messages.contains(now) {
                Ty::of(TyKind::Rec(now.to_string()))
            } else {
                Ty::any()
            }
        }
    }
}

// Whether two fields as a header writes them, `personal name: Kind`, are one: the same name, personal or not alike, and
// the same kind as the program reads it.
fn same_field(prog: &Program, a: &str, b: &str) -> bool {
    let read = |field: &str| {
        let (personal, field) = field.strip_prefix("personal ").map_or((false, field), |rest| (true, rest));
        let (name, kind) = field.split_once(':').unwrap_or((field, ""));
        (personal, name.trim().to_string(), resolved(prog, kind))
    };
    read(a) == read(b)
}

// Whether the migrations of a record are the ones the log was written with.
fn same_migrations(prog: &Program, name: &str, hash: &str) -> bool {
    let mut before: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for (old, now) in prog.renames.iter() {
        before.entry(now.clone()).or_insert_with(|| old.to_string());
    }
    if hash.is_empty() || hash.starts_with("2:") {
        return migrate_hash::<std::hash::RandomState>(prog, name, None) == hash
            || (!before.is_empty() && migrate_hash(prog, name, Some(&before)) == hash);
    }
    if legacy_hash(prog, name) == hash {
        return true;
    }
    prog.renames.values().any(|now| now == name)
}
