//! The versions of the records: each `migrate` steps a record from one version to the next, from 1.

use super::program::Program;
use super::types::{Named, Ty, TyKind, fits, is_kind, show};
use super::walk::free_names;
use crate::errors::{Result, Span, fail};
use crate::syntax::ast::{ExprKind, ItemKind, KindParam, Migrate, Param, SType, Stmt, StmtKind, TAKEN, TUPLE};
use crate::syntax::parser::parse_kind;
use crate::syntax::show::{before_again, show_type};
use crate::value::json::Json;
use crate::value::number::Number;
use std::collections::BTreeSet;
use std::iter;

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

/// What a log holds of a record: its name, its version, the hash of the migrations that made it, the names of the kinds
/// it takes, and its fields at that version, each as `personal name: Type` says it, which a log written before fields
/// were kept does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordHeader {
    /// The record.
    pub name: String,
    /// Its version.
    pub version: i64,
    /// The hash of its migrations.
    pub hash: String,
    /// The names of the kinds it takes, in order.
    pub kinds: Vec<String>,
    /// Its fields.
    pub fields: Option<Vec<String>>,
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
                    format!("{personal}{}: {}", field.name, show_type(&field.ty))
                })
                .collect();
            Some(RecordHeader {
                name: name.to_string(),
                version: prog.version.get(name).copied().unwrap_or(1),
                hash: migrate_hash::<std::hash::RandomState>(prog, name, None),
                kinds: record.kinds.iter().map(|kind| kind.name.clone()).collect(),
                fields: Some(fields),
            })
        })
        .collect()
}

// The steps of a record's migrations, in the order of the versions they step from.
pub(super) fn steps_of<'p>(prog: &'p Program, name: &str) -> Vec<&'p crate::syntax::ast::Migrate> {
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
        if let Some(file) = s.file() {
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
        // As the logs of before a length of time was a kind of its own hold it: its milliseconds.
        ExprKind::Number(crate::value::Value::Duration(ms)) => node("int", vec![("n", Json::Text(ms.to_string()))]),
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
        ExprKind::Name(n) => node("name", vec![("n", text(before_again(n)))]),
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
        // Whether what it is read of may be missing is what the checker found, and no step says it.
        ExprKind::Field { a, name, at: place, rec, blank, base: _ } => {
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
            maybe(&mut fields, "kind", kind.as_deref().map(type_json));
            maybe(&mut fields, "as", as_.as_deref().map(text));
            maybe(&mut fields, "in", in_.as_deref().map(sub));
            maybe(&mut fields, "purpose", purpose.as_ref().map(|p| Json::Object(vec![("name".into(), text(&p.name))])));
            node("method", fields)
        }
        ExprKind::List(xs) => node("list", vec![("xs", all(xs))]),
        ExprKind::Tuple(xs) => node("tuple", vec![("xs", all(xs))]),
        ExprKind::Entries(entries) => node(
            "entries",
            vec![(
                "xs",
                Json::List(entries.iter().map(|(key, value)| Json::List(vec![sub(key), sub(value)])).collect()),
            )],
        ),
        ExprKind::None => node("none", Vec::new()),
        // A `some` the program does not write is not a part of what its step says.
        ExprKind::Some(value) if e.lifted().is_some() => sub(value),
        ExprKind::Some(value) => node("some", vec![("value", sub(value))]),
        ExprKind::Ok(value) => node("ok", vec![("value", sub(value))]),
        ExprKind::Err(value) => node("err", vec![("value", sub(value))]),
        ExprKind::Tag { name, args } => node("tag", vec![("name", text(name)), ("args", all(args))]),
        ExprKind::Try(value) => node("try", vec![("value", sub(value))]),
        // As the conditions it is run as, which say its cases and hold them in their order.
        ExprKind::Match(it) => {
            let mut fields = vec![("of", sub(&it.of))];
            maybe(&mut fields, "held", it.held.as_deref().map(|held| text(before_again(held))));
            fields.push(("body", sub(&it.body)));
            node("match", fields)
        }
        ExprKind::Unmatched => node("unmatched", Vec::new()),
        ExprKind::Is { a, pattern } => {
            let (kind, name) = match pattern {
                Pattern::None => ("none", None),
                Pattern::Some(name) => ("some", Some(name)),
                Pattern::Tag(name, _) => ("tag", Some(name)),
                Pattern::Ok(name) => ("ok", Some(name)),
                Pattern::Err(name) => ("err", Some(name)),
                Pattern::Held(name) => ("held", Some(name)),
            };
            let mut said = vec![("k".to_string(), text(kind))];
            said.extend(name.map(|name| ("name".to_string(), text(before_again(name)))));
            if let Pattern::Tag(_, names) = pattern
                && !names.is_empty()
            {
                let names = names.iter().map(|name| text(before_again(name))).collect();
                said.push(("names".to_string(), Json::List(names)));
            }
            node("is", vec![("a", sub(a)), ("pattern", Json::Object(said))])
        }
        ExprKind::Fold { list, init, acc, item, body } => node(
            "fold",
            vec![
                ("list", sub(list)),
                ("init", sub(init)),
                ("acc", text(before_again(acc))),
                ("item", text(before_again(item))),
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
            let mut fields = vec![("list", sub(list)), ("item", text(before_again(item))), ("body", sub(body))];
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
        ExprKind::Block(lines) => node("block", vec![("lines", lines_json(lines, at, before))]),
        ExprKind::Lambda(it) => {
            let params = it.params.iter().map(|param| {
                let mut said = vec![("name".to_string(), text(before_again(&param.name)))];
                said.extend(param.ty.as_ref().map(|ty| ("type".to_string(), type_json(ty))));
                Json::Object(said)
            });
            node("function", vec![("params", Json::List(params.collect())), ("body", sub(&it.body))])
        }
        ExprKind::Apply { of, args } => node("apply", vec![("of", sub(of)), ("args", all(args))]),
        ExprKind::Range { from, to } => node("range", vec![("from", sub(from)), ("to", sub(to))]),
    }
}

// The lines of a block that gives a value, as `expr_json` writes an expression: a `match` as the conditions it is.
fn lines_json<S: std::hash::BuildHasher>(
    lines: &[Stmt],
    at: bool,
    before: Option<&std::collections::HashMap<String, String, S>>,
) -> Json {
    let sub = |e: &crate::syntax::ast::Expr| expr_json(e, at, before);
    let inner = |lines: &[Stmt]| lines_json(lines, at, before);
    let node = |k: &str, rest: Vec<(&str, Json)>| {
        let fields = iter::once(("k", Json::Text(k.to_string()))).chain(rest);
        Some(Json::Object(fields.map(|(key, value)| (key.to_string(), value)).collect()))
    };
    let named = |name: &str| ("name", Json::Text(before_again(name).to_string()));
    let line = |line: &Stmt| match &line.kind {
        StmtKind::Let { name, ty, expr } | StmtKind::Var { name, ty, expr } => {
            let mut fields = vec![named(name), ("value", sub(expr))];
            fields.extend(ty.as_ref().map(|ty| ("type", type_json(ty))));
            node(if matches!(line.kind, StmtKind::Let { .. }) { "let" } else { "var" }, fields)
        }
        StmtKind::Assign { name, expr } => node("set", vec![named(name), ("value", sub(expr))]),
        StmtKind::If { cond, then, els } => {
            node("if", vec![("cond", sub(cond)), ("then", inner(then)), ("else", inner(els))])
        }
        StmtKind::Each { item, list, body } => {
            node("for", vec![("item", named(item).1), ("list", sub(list)), ("lines", inner(body))])
        }
        StmtKind::While { cond, body } => node("while", vec![("cond", sub(cond)), ("lines", inner(body))]),
        StmtKind::Result(value) => node("value", vec![("value", sub(value))]),
        StmtKind::Return(value) => node("return", vec![("value", sub(value))]),
        StmtKind::Break => node("break", Vec::new()),
        StmtKind::Continue => node("continue", Vec::new()),
        StmtKind::Unmatched => node("unmatched", Vec::new()),
        _ => None,
    };
    Json::List(lines.iter().filter_map(line).collect())
}

// A type as the first build wrote it as JSON, without where it is.
fn type_json(ty: &crate::syntax::ast::SType) -> Json {
    let mut fields = vec![("name".to_string(), Json::Text(ty.name.clone()))];
    for arg in &ty.args {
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
        let was_takes: Takes = (&record.kinds, &current.kinds);
        let same = |was: &str, now: &str| same_field(prog, was_takes, was, (&current.kinds, &current.kinds), now);
        if current.version < record.version {
            problems.push(format!(
                "schema header does not match: missing {} version {}: the program has {} at version {}",
                record.name, record.version, record.name, current.version
            ));
        } else if current.version == record.version && !same_migrations(prog, &current.name, &record.hash) {
            problems.push(format!("schema header does not match: {}", record.name));
        } else if current.version == record.version
            && let (Some(was), Some(now)) = (&record.fields, &current.fields)
            && (was.len() != now.len() || was.iter().zip(now).any(|(was, now)| !same(was, now)))
        {
            let said = fields_changed(was, now, same);
            // The step reads the fields as the log holds them, which it says with their kinds, and whose each was.
            let reads: Vec<String> = was.iter().map(|field| as_read(prog, was_takes, &current.name, field)).collect();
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
                let field = was.iter().find(|field| {
                    let field = field.strip_prefix("personal ").unwrap_or(field);
                    field.split_once(':').is_some_and(|(held, _)| held.trim() == name)
                });
                // A person's value stays one: the step says it is, and what it makes of it is then held to that person.
                let theirs = match &wants {
                    Reads::Said(param) => param.personal.is_some(),
                    Reads::Made(kind) => kind.as_ref().is_some_and(|kind| kind.marks.personal.is_some()),
                };
                if let Some(field) = field.filter(|field| field.starts_with("personal ") && !theirs) {
                    problems.push(format!(
                        "migrate {} {} -> {} reads {name} as no one's, and the log holds it as a person's: the first step says whose it is, {}",
                        record.name, step.from, step.to, as_read(prog, was_takes, &current.name, field)
                    ));
                }
                let held = field.map(|field| field.strip_prefix("personal ").unwrap_or(field));
                let said = match &wants {
                    Reads::Said(param) => format!("{name}: {}", show_type(&param.ty)),
                    Reads::Made(Some(kind)) if !kind.is_any() => format!("{name}: {}", show(kind)),
                    Reads::Made(_) => name.clone(),
                };
                let wrong = match held {
                    None => format!("its rows have no {name}"),
                    Some(held) => {
                        let kind = held.split_once(':').map_or("", |(_, kind)| kind.trim());
                        let same = match &wants {
                            Reads::Said(said) => parse_kind(kind).is_some_and(|kind| {
                                same_kind(&resolved(prog, was_takes, &kind), &resolved(prog, (&[], &[]), &said.ty))
                            }),
                            Reads::Made(Some(made)) => {
                                let kind = header_kind(prog, was_takes, kind);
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

// What changed of the fields of a record, as a header writes them: `adds size: Int and removes n: Int`.
fn fields_changed(was: &[String], now: &[String], same: impl Fn(&str, &str) -> bool) -> String {
    let added: Vec<&str> = now.iter().filter(|now| !was.iter().any(|was| same(was, now))).map(String::as_str).collect();
    let removed: Vec<&str> =
        was.iter().filter(|was| !now.iter().any(|now| same(was, now))).map(String::as_str).collect();
    let said: Vec<String> = [("adds", added), ("removes", removed)]
        .into_iter()
        .filter(|(_, fields)| !fields.is_empty())
        .map(|(verb, fields)| format!("{verb} {}", fields.join(", ")))
        .collect();
    if said.is_empty() { "changes its fields".into() } else { said.join(" and ") }
}

// A field a header writes, as the first step of a migration reads it: `personal note: Text` with the field that says
// whose it is, which a header does not write, as the record says it now, or `...` when it no longer does.
fn as_read(prog: &Program, takes: Takes, record: &str, field: &str) -> String {
    let (theirs, name, kind) = parts_of_field(field);
    let kind = parse_kind(kind).map_or_else(|| kind.to_string(), |kind| show_type(&resolved(prog, takes, &kind)));
    if !theirs {
        return format!("{name}: {kind}");
    }
    let now = prog.record(record).and_then(|record| record.fields.iter().find(|one| one.name == name));
    let of = now.and_then(|field| field.personal.as_deref()).unwrap_or("...");
    format!("personal {name} of {of}: {kind}")
}

// A field a header writes, `personal name: Kind`: whether it is a person's, its name, and its kind.
fn parts_of_field(field: &str) -> (bool, &str, &str) {
    let (theirs, field) = field.strip_prefix("personal ").map_or((false, field), |rest| (true, rest));
    let (name, kind) = field.split_once(':').unwrap_or((field, ""));
    (theirs, name.trim(), kind.trim())
}

// The fields of a row a step reads, each with the kind it reads it as when that is known: those the first step says,
// or, for a later one, the names it reads among the fields the step before it made, of the kind that step made each.
fn step_reads<'p>(prog: &'p Program, record: &str, step: &'p Migrate) -> Vec<(String, Reads<'p>)> {
    if let Some(reads) = &step.reads {
        return reads.iter().map(|param| (param.name.clone(), Reads::Said(param))).collect();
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
    Said(&'p Param),
    Made(Option<Ty>),
}

// The names of the kinds a record takes, as a header writes them and as they are now: one is the same in the same place.
type Takes<'a> = (&'a [String], &'a [String]);

// A kind as a header writes it, `Map[Text, Order]`, as the program names it now: a kind that the record takes by its
// name now, `...` when it takes none in its place, and a record or an enum the program renamed with `was` by its own. A
// name the program no longer knows stays as it is, and so does a kind of the language, though a record had its name
// before it was one: a log that old is given the record's name now where it is read.
fn resolved(prog: &Program, takes: Takes, kind: &SType) -> SType {
    let name = if let Some(at) = takes.0.iter().position(|name| *name == kind.name) {
        format!("{TAKEN}{}", takes.1.get(at).map_or("...", String::as_str))
    } else {
        prog.renames.get(&kind.name).filter(|_| !is_kind(&kind.name)).unwrap_or(&kind.name).clone()
    };
    let args = kind.args.iter().map(|arg| resolved(prog, takes, arg)).collect();
    SType { name, args, span: Span::default() }
}

/// Whether two kinds as a program writes them are one, a currency in capitals or not.
pub(super) fn same_kind(a: &SType, b: &SType) -> bool {
    let one = if a.name == "Money" { |a: &SType, b: &SType| a.name.eq_ignore_ascii_case(&b.name) } else { same_kind };
    a.name == b.name && a.args.len() == b.args.len() && a.args.iter().zip(&b.args).all(|(a, b)| one(a, b))
}

// The kind a header writes, read as the program reads a kind now; what the program does not know is any kind.
fn header_kind(prog: &Program, takes: Takes, text: &str) -> Ty {
    parse_kind(text).map_or_else(Ty::any, |kind| kind_said(prog, &resolved(prog, takes, &kind)))
}

fn kind_said(prog: &Program, kind: &SType) -> Ty {
    if let Some(number) = Number::of(&kind.name) {
        return Ty::of(TyKind::Number(number));
    }
    if let Some(name) = kind.taken() {
        return Ty::taken(&KindParam::named(name));
    }
    let arg = |at: usize| kind.args.get(at).map_or_else(Ty::any, |arg| kind_said(prog, arg));
    match kind.name.as_str() {
        "Text" => Ty::of(TyKind::Text),
        "Bool" => Ty::of(TyKind::Bool),
        "Id" => Ty::of(TyKind::Id),
        "Time" => Ty::of(TyKind::Time),
        "Duration" => Ty::of(TyKind::Duration),
        "Date" => Ty::of(TyKind::Date),
        "Zoned" => Ty::of(TyKind::Zoned),
        "Bytes" => Ty::of(TyKind::Bytes),
        "Money" => Ty::of(TyKind::Money(kind.args.first().map(|cur| cur.name.to_uppercase()))),
        "List" => Ty::list(arg(0)),
        "Option" => Ty::opt(arg(0)),
        "Result" => Ty::result(arg(0), arg(1)),
        "Set" => Ty::set(arg(0)),
        "Map" => Ty::map(arg(0), arg(1)),
        TUPLE => Ty::of(TyKind::Tuple((0..kind.args.len()).map(arg).collect())),
        "Personal" | "Replica" => arg(0),
        name => {
            let named = || Named { name: name.to_string(), args: (0..prog.kinds_of(name).len()).map(arg).collect() };
            if prog.enums.contains(name) {
                Ty::of(TyKind::Tag(Some(named())))
            } else if prog.records.contains(name) || prog.messages.contains(name) {
                Ty::of(TyKind::Rec(named()))
            } else {
                Ty::any()
            }
        }
    }
}

// Whether two fields as a header writes them, `personal name: Kind`, are one: the same name, personal or not alike, and
// the same kind as the program reads it, each with the kinds that its record takes.
fn same_field(prog: &Program, a_takes: Takes, a: &str, b_takes: Takes, b: &str) -> bool {
    let ((a_theirs, a_name, a), (b_theirs, b_name, b)) = (parts_of_field(a), parts_of_field(b));
    let same = match (parse_kind(a), parse_kind(b)) {
        (Some(a), Some(b)) => same_kind(&resolved(prog, a_takes, &a), &resolved(prog, b_takes, &b)),
        // A kind a header writes that does not read as one is itself.
        _ => a == b,
    };
    a_theirs == b_theirs && a_name == b_name && same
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
