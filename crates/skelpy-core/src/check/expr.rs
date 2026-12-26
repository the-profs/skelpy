//! What an expression may say wherever it stands: a text within its ceiling, an `Option` tested and not compared, a
//! tag that is declared, and a query of a database that is a literal of one statement.

use super::given::Said;
use super::library::{is_asked, made};
use super::program::Program;
use super::pure::pure_publishes;
use super::walk::children;
use crate::bounds::TEXT_BYTES_MOST;
use crate::errors::{CompileError, Replace, Result, Span, foreign};
use crate::eval::Stop;
use crate::syntax::ast::{Expr, ExprKind, Record, SType, Secret, Source};
use crate::syntax::show::{is_held, is_shape};
use crate::text::starts_upper;
use crate::value::json::JSON;

/// Whether a secret is a connection to a database: the memory stand-in, or a database a program reads and writes.
#[must_use]
pub fn is_database(source: Source) -> bool {
    matches!(source, Source::Connect | Source::Postgres | Source::Mysql | Source::Sqlite)
}

/// Whether a secret is another system the program sends to: a model, or a service over HTTP.
#[must_use]
pub fn is_outside(source: Source) -> bool {
    matches!(source, Source::Model | Source::Http)
}

/// Where a statement's text holds a `;` that is not inside quotes and not at its end: a second statement.
#[must_use]
pub fn second_statement(sql: &str) -> Option<usize> {
    let text = sql.trim_end_matches(super::super::syntax::parser::js_space);
    let text = text.strip_suffix(';').unwrap_or(text);
    let mut quote: Option<char> = None;
    for (at, c) in text.chars().enumerate() {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == ';' => return Some(at),
            _ => {}
        }
    }
    None
}

/// Whether a receiver is a connection to a database.
#[must_use]
pub fn is_connection(prog: &Program, recv: &Expr) -> bool {
    let ExprKind::Name(name) = &recv.kind else { return false };
    prog.secret(name).is_some_and(|secret| is_database(secret.source))
}

/// The secret a call goes outside through and waits for: a query of a database, or a call to a model or a service.
#[must_use]
pub fn waits_on<'a>(prog: &'a Program, e: &Expr) -> Option<&'a Secret> {
    let ExprKind::Method { recv, name, .. } = &e.kind else { return None };
    let ExprKind::Name(recv) = &recv.kind else { return None };
    let secret = prog.secret(recv)?;
    if is_database(secret.source) {
        return (name == "query" || name == "one").then_some(secret);
    }
    is_outside(secret.source).then_some(secret)
}

/// The secret an effect first asks through and waits for; none of one that asks nothing outside.
#[must_use]
pub fn asks_first<'a>(prog: &'a Program, effect: &str) -> Option<&'a Secret> {
    let mut first = None;
    super::walk::walk_stmts(&prog.effect(effect)?.body, &mut |e| {
        if first.is_none() {
            first = waits_on(prog, e);
        }
    });
    first
}

/// A tag that no enum has: the one that was probably meant, or else those there are, of the enum it is asked of or of the
/// only one of the program.
pub(super) fn unknown_tag(prog: &Program, at: &Span, name: &str, of: Option<&str>) -> CompileError {
    let of_json = format!("{JSON}.{name}");
    if prog.tags.contains(&of_json) {
        return CompileError::new(at.clone(), format!("unknown tag {name}"))
            .help(format!("{of_json}, as the tags of {JSON} are written with its name"));
    }
    if let Some(help) = made(name) {
        return CompileError::new(at.clone(), format!("{name} is a kind, and is not a value")).help(help);
    }
    let near = foreign::value(name)
        .map_or_else(|| prog.near(at, name, prog.tags.keys()), |ours| foreign::written(at, name, ours));
    let told = near.told(at, format!("unknown tag {name}"));
    let mut enums = prog.enums.keys().filter(|name| *name != JSON);
    let of = of.or_else(|| enums.next().filter(|_| enums.next().is_none()));
    match of.and_then(|of| prog.enum_of(of)) {
        Some(of) if told.help.is_none() => {
            let tags: Vec<&str> = of.tags.iter().map(|tag| tag.name.as_str()).collect();
            told.help(format!("{} has {}", of.name, tags.join(", ")))
        }
        _ => told,
    }
}

/// What an expression may say wherever it stands, and everything inside it.
///
/// # Errors
///
/// The first thing it may not.
#[allow(clippy::too_many_lines)]
pub fn check_value_expr(e: &Expr, prog: &Program) -> Result<()> {
    let fail = |reason: String| Err(CompileError::new(e.span.clone(), reason));
    match &e.kind {
        ExprKind::Text(s) if s.len() > TEXT_BYTES_MOST => return fail(Stop::too_long()),
        ExprKind::Call { name, args, .. } => {
            if prog.views.contains(name) {
                return fail(format!("{name} is a view, not a message"));
            }
            if prog.messages.contains(name) && args.len() != 1 {
                return fail(format!("message {name} takes the record"));
            }
            if prog.records.contains(name) {
                let first = prog.record(name).and_then(|record| record.fields.first()).map(|field| field.name.as_str());
                return Err(CompileError::new(
                    e.span.clone(),
                    format!("{name} is a record, and is made with its fields"),
                )
                .help(format!("{name} {{ {}: ... }}", first.unwrap_or("id"))));
            }
            if starts_upper(name) && !prog.messages.contains(name) && !prog.pures.contains(name) {
                return Err(unknown_tag(prog, &e.span, name, None));
            }
        }
        ExprKind::Name(n)
            if starts_upper(n) && !is_held(n) && !is_shape(n) && !is_asked(n) && !prog.tags.contains(n) =>
        {
            if let Some(record) = prog.record(n) {
                let first = record.fields.first().map_or("id", |field| &field.name);
                return Err(CompileError::new(e.span.clone(), format!("{n} is a record, and is not a value"))
                    .help(format!("{n} {{ {first}: ... }} makes one, and Json.read[{n}](text) reads one from JSON")));
            }
            return Err(unknown_tag(prog, &e.span, n, None));
        }
        ExprKind::Method { recv, name, args, kind, .. }
            if (name == "query" || name == "one") && is_connection(prog, recv) =>
        {
            let Some(Expr { kind: ExprKind::Text(sql), span, .. }) = args.first() else {
                return fail("a query is a literal and its parameters stay separate".into());
            };
            if second_statement(sql).is_some() {
                return Err(CompileError::new(span.clone(), "a query is one statement, and a ; starts another")
                    .help("run each statement on its own"));
            }
            let ExprKind::Name(conn) = &recv.kind else { unreachable!("a connection is named") };
            let secret = prog.secret(conn).expect("a declared secret");
            if kind.is_none() {
                return Err(kindless(prog, e, &secret.name, name, sql));
            }
            if !reads(sql) {
                return Err(CompileError::new(span.clone(), "a query reads: it is a select")
                    .help("a write to a database is a message, sent when the event is on disk"));
            }
            if let Some(kind) = kind
                && let Some(record) = prog.record(&kind.name)
                && let Some(columns) = selected(sql)
            {
                columns_of(record, kind, &columns, span)?;
            }
        }
        _ => {}
    }
    if let ExprKind::Method { recv, args, .. } = &e.kind
        && let ExprKind::Name(n) = &recv.kind
        && is_asked(n)
        && !prog.tags.contains(n)
    {
        for arg in args {
            check_value_expr(arg, prog)?;
        }
        return Ok(());
    }
    for child in children(e) {
        check_value_expr(child, prog)?;
    }
    Ok(())
}

/// Whether a statement reads: `^\s*(select|with)\b`, in any case. The compiler takes a query by it, and the stand-in of a
/// database in tests reads by the same.
#[must_use]
pub fn reads(sql: &str) -> bool {
    let text = sql.trim_start_matches(super::super::syntax::parser::js_space);
    ["select", "with"].iter().any(|word| {
        text.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word))
            && !text[word.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Whether an expression is `Id.new()`, an `Id` nothing had before.
#[must_use]
pub fn makes_id(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Method { recv, name, .. }
        if name == "new" && matches!(&recv.kind, ExprKind::Name(n) if n == "Id"))
}

/// `Id.new` is only available inside an effect.
///
/// # Errors
///
/// When the expression is one.
pub fn reject_id_new(e: &Expr) -> Result<()> {
    if makes_id(e) {
        return Err(CompileError::new(e.span.clone(), "Id.new is only available inside an effect"));
    }
    Ok(())
}

/// What only an effect does, wherever a value is worked out that no effect makes: a new `Id`, and what `declassify`
/// publishes, itself or in a pure, which is written down with the rows it counted.
///
/// # Errors
///
/// When the expression is one.
pub fn reject_of_an_effect(prog: &Program, e: &Expr) -> Result<()> {
    reject_id_new(e)?;
    match &e.kind {
        ExprKind::Declassify { .. } => {
            Err(CompileError::new(e.span.clone(), "declassify is only available inside an effect"))
        }
        ExprKind::Call { name, .. } if prog.pures.contains(name) && !pure_publishes(prog, name).is_empty() => {
            Err(CompileError::new(
                e.span.clone(),
                format!("{name} publishes a total with declassify, which is only available inside an effect"),
            )
            .help("let an effect write the total in the state, and read it there"))
        }
        _ => Ok(()),
    }
}

// A query that does not name the kind of its rows, which are checked against it. The record whose fields are the columns
// it selects, when one is and no other, is written in.
fn kindless(prog: &Program, e: &Expr, conn: &str, name: &str, sql: &str) -> CompileError {
    let reason = format!("a query of {conn} names the kind of its rows, which are checked against it");
    let fitting: Vec<&str> = selected(sql)
        .map(|columns| {
            prog.records
                .keys()
                .filter(|record| {
                    let fields = &prog.record(record).expect("a record").fields;
                    fields.len() == columns.len() && fields.iter().all(|field| columns.contains(&field.name))
                })
                .collect()
        })
        .unwrap_or_default();
    let err = CompileError::new(e.span.clone(), reason);
    match fitting.as_slice() {
        [record] => {
            let mut err = err.help(format!("{conn}.{name}[{record}](...), whose fields are the columns it selects"));
            err.replace = vec![Replace::Text {
                span: e.span.clone(),
                old: format!("{name}("),
                text: format!("{name}[{record}]("),
                short: None,
            }];
            err
        }
        _ => err.help(format!("{conn}.{name}[Row](\"select ...\"), with a record Row of a field for each column")),
    }
}

// A query's rows are read as the record it names, so the columns its select gives, when they are written out, are the
// fields of the record: none that is not one, and every one that is not an Option. A column is named as SQL names it,
// in any case.
fn columns_of(record: &Record, kind: &SType, columns: &[String], span: &crate::errors::Span) -> Result<()> {
    let used = Said::new(kind).used(&record.kinds);
    let field = |column: &str| record.fields.iter().any(|field| field.name.eq_ignore_ascii_case(column));
    if let Some(column) = columns.iter().find(|column| !field(column)) {
        let names = record.fields.iter().map(|field| field.name.as_str());
        let help = crate::errors::suggest::did_you_mean(column, names.clone())
            .unwrap_or_else(|| format!("the fields of {} are {}", record.name, names.collect::<Vec<_>>().join(", ")));
        return Err(CompileError::new(
            span.clone(),
            format!("{} has no field {column}, and the query selects it", record.name),
        )
        .help(help));
    }
    if let Some(missing) = record.fields.iter().find(|field| {
        used.place(&field.ty).ty.name != "Option"
            && !columns.iter().any(|column| column.eq_ignore_ascii_case(&field.name))
    }) {
        return Err(CompileError::new(
            span.clone(),
            format!("the query selects no column {}, which {} asks for", missing.name, record.name),
        )
        .help(format!("select {0}, or make {0} an Option in {1}", missing.name, record.name)));
    }
    Ok(())
}

// The names of the columns a `select` gives, each a column or `... as name`, up to the first `from` that is a word of
// its own; none for anything else, `*` among them.
fn selected(sql: &str) -> Option<Vec<String>> {
    let start = sql.trim_start_matches(super::super::syntax::parser::js_space);
    let list = start.get(.."select".len()).filter(|word| word.eq_ignore_ascii_case("select")).map(|_| &start[6..])?;
    if !list.starts_with(char::is_whitespace) {
        return None;
    }
    let bytes = list.as_bytes();
    let end = (1..list.len())
        .find(|&at| {
            list.get(at..at + 4).is_some_and(|word| word.eq_ignore_ascii_case("from"))
                && bytes[at - 1].is_ascii_whitespace()
                && bytes.get(at + 4).is_none_or(u8::is_ascii_whitespace)
        })
        .unwrap_or(list.len());
    let mut out = Vec::new();
    for part in list[..end].split(',') {
        let words: Vec<&str> = part.split_whitespace().collect();
        let name = match words.as_slice() {
            [one] => one.rsplit('.').next()?,
            [_, as_, name] if as_.eq_ignore_ascii_case("as") => name,
            _ => return None,
        };
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.is_empty() {
            return None;
        }
        out.push(name.to_string());
    }
    Some(out)
}
