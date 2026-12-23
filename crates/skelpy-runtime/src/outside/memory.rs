//! The database of tests, `connect("memory://shop")` (docs/design/databases.md): tables of rows kept in memory, read
//! and written by a few forms of SQL, each value of a column compared with a parameter `$n`, so a query never builds a
//! command out of what it is given.

use skelpy_core::value::{Rec, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// A row: each column and its value, in the order they were written.
pub type Row = Vec<(String, Value)>;

/// The tables of a database, by their names.
pub type Database = HashMap<String, Vec<Row>>;

/// What a statement gives, each row a record of its columns, or why it is not run. A query reads, as the connections of
/// a database are read-only; a write is a statement sent by `exec`.
///
/// # Errors
/// A statement of a form the stand-in does not read, a column or a parameter that is not there, one that would build a
/// command from a text, or a query that writes.
pub fn run_query(db: &mut Database, sql: &str, params: &[Value], write: bool) -> Result<Value, String> {
    if sql.contains(['\'', '"', '`', '+']) || sql.contains("||") {
        return Err("a query cannot build a command".into());
    }
    let text = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    let head: String = text.chars().take(6).collect::<String>().to_lowercase();
    // A query is what the compiler takes as one, a select or a with; the stand-in reads a select.
    if !write && !skelpy_core::check::expr::reads(&text) {
        return Err("a query reads, and a write is sent by exec".into());
    }
    if !write && head != "select" {
        return Err(
            "the stand-in of a database reads a select, and not a with; test this query on a database of SQLite".into(),
        );
    }
    let rows = match head.as_str() {
        "select" => select(db, &text, params)?,
        "insert" => insert(db, &text, params)?,
        "update" => update(db, &text, params)?,
        "delete" => remove(db, &text, params)?,
        _ => return Err("unsupported query".into()),
    };
    Ok(Value::List(rows.into_iter().map(record).collect::<Vec<_>>().into()))
}

fn record(row: Row) -> Value {
    Value::Rec(Rec::sorted(row.into_iter().map(|(name, value)| (Arc::from(name.as_str()), value)).collect()))
}

fn unsupported() -> String {
    "unsupported query".into()
}

// A name of a table or a column: a letter or `_`, then letters, digits, and `_`.
fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// Whether a text starts with a word, as a statement's words are read, in any case.
fn strip_word<'t>(text: &'t str, word: &str) -> Option<&'t str> {
    let head = text.get(..word.len())?;
    head.eq_ignore_ascii_case(word).then(|| &text[word.len()..])
}

// A table and what follows it, ` where ...` or nothing.
fn table_and_where(rest: &str) -> Option<(&str, Option<&str>)> {
    let (name, tail) = rest.split_once(' ').map_or((rest, None), |(name, tail)| (name, Some(tail)));
    if !is_name(name) {
        return None;
    }
    match tail {
        None => Some((name, None)),
        Some(tail) => {
            let condition = strip_word(tail, "where ")?;
            (!condition.is_empty()).then_some((name, Some(condition)))
        }
    }
}

fn select(db: &mut Database, sql: &str, params: &[Value]) -> Result<Vec<Row>, String> {
    let rest = strip_word(sql, "select ").ok_or_else(unsupported)?;
    // The columns are as long as they can be: the last ` from ` after which a table follows is the one.
    let lower = rest.to_ascii_lowercase();
    let mut found = None;
    for (at, _) in lower.match_indices(" from ").collect::<Vec<_>>().into_iter().rev() {
        if at == 0 {
            continue;
        }
        if let Some(table) = table_and_where(&rest[at + 6..]) {
            found = Some((&rest[..at], table));
            break;
        }
    }
    let (columns, (name, condition)) = found.ok_or_else(unsupported)?;
    let columns: Option<Vec<&str>> =
        if columns.trim() == "*" { None } else { Some(columns.split(',').map(str::trim).collect()) };
    let mut rows = Vec::new();
    for row in table(db, name).iter() {
        if matches(row, condition, params)? {
            rows.push(row.clone());
        }
    }
    let Some(columns) = columns else { return Ok(rows) };
    rows.into_iter()
        .map(|row| {
            columns
                .iter()
                .map(|column| {
                    row.iter()
                        .find(|(name, _)| name == column)
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .ok_or_else(|| format!("missing column {column}"))
                })
                .collect()
        })
        .collect()
}

// `(a, b)`: what is between the parentheses, which holds no `)`, and what follows.
fn parenthesized(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix('(')?;
    let end = inner.find(')')?;
    let held = &inner[..end];
    (!held.is_empty()).then_some((held, &inner[end + 1..]))
}

fn insert(db: &mut Database, sql: &str, params: &[Value]) -> Result<Vec<Row>, String> {
    let rest = strip_word(sql, "insert into ").ok_or_else(unsupported)?;
    let (name, rest) = rest.split_once(' ').ok_or_else(unsupported)?;
    if !is_name(name) {
        return Err(unsupported());
    }
    let (names, rest) = parenthesized(rest).ok_or_else(unsupported)?;
    let rest = strip_word(rest, " values ").ok_or_else(unsupported)?;
    let (values, rest) = parenthesized(rest).ok_or_else(unsupported)?;
    if !rest.is_empty() {
        return Err(unsupported());
    }
    let names: Vec<&str> = names.split(',').map(str::trim).collect();
    let values: Vec<Value> = values.split(',').map(|token| bind(token.trim(), params)).collect::<Result<_, _>>()?;
    if names.len() != values.len() {
        return Err("insert columns do not match values".into());
    }
    let mut row: Row = Vec::new();
    for (name, value) in names.into_iter().zip(values) {
        match row.iter_mut().find(|(held, _)| held == name) {
            Some(slot) => slot.1 = value,
            None => row.push((name.to_string(), value)),
        }
    }
    table(db, name).push(row.clone());
    Ok(vec![row])
}

fn update(db: &mut Database, sql: &str, params: &[Value]) -> Result<Vec<Row>, String> {
    let rest = strip_word(sql, "update ").ok_or_else(unsupported)?;
    let (name, rest) = rest.split_once(' ').ok_or_else(unsupported)?;
    let rest = strip_word(rest, "set ").ok_or_else(unsupported)?;
    let (column, rest) = rest.split_once(" = ").ok_or_else(unsupported)?;
    let (token, condition) = match rest.split_once(' ') {
        None => (rest, None),
        Some((token, tail)) => {
            let condition = strip_word(tail, "where ").filter(|condition| !condition.is_empty());
            (token, Some(condition.ok_or_else(unsupported)?))
        }
    };
    if !is_name(name) || !is_name(column) || !is_parameter(token) {
        return Err(unsupported());
    }
    let value = bind(token, params)?;
    let mut changed = Vec::new();
    for row in table(db, name).iter_mut() {
        if matches(row, condition, params)? {
            match row.iter_mut().find(|(held, _)| held == column) {
                Some(slot) => slot.1 = value.clone(),
                None => row.push((column.to_string(), value.clone())),
            }
            changed.push(row.clone());
        }
    }
    Ok(changed)
}

fn remove(db: &mut Database, sql: &str, params: &[Value]) -> Result<Vec<Row>, String> {
    let rest = strip_word(sql, "delete from ").ok_or_else(unsupported)?;
    let (name, condition) = table_and_where(rest).ok_or_else(unsupported)?;
    let rows = std::mem::take(table(db, name));
    let (mut gone, mut kept) = (Vec::new(), Vec::new());
    let mut failed = None;
    for row in rows {
        match matches(&row, condition, params) {
            Ok(true) => gone.push(row),
            Ok(false) => kept.push(row),
            Err(why) => {
                failed.get_or_insert(why);
                kept.push(row);
            }
        }
    }
    *table(db, name) = kept;
    match failed {
        Some(why) => Err(why),
        None => Ok(gone),
    }
}

fn table<'d>(db: &'d mut Database, name: &str) -> &'d mut Vec<Row> {
    db.entry(name.to_string()).or_default()
}

// Whether a row holds what each part of a condition, `name = $n`, joined by `and`, asks.
fn matches(row: &Row, condition: Option<&str>, params: &[Value]) -> Result<bool, String> {
    let Some(condition) = condition else { return Ok(true) };
    let lower = condition.to_ascii_lowercase();
    let mut parts = Vec::new();
    let mut from = 0;
    for (at, _) in lower.match_indices(" and ") {
        parts.push(&condition[from..at]);
        from = at + 5;
    }
    parts.push(&condition[from..]);
    for part in parts {
        let part = part.trim();
        let wrong = || "a query condition must be a column compared with $n".to_string();
        let (column, token) = part.split_once(" = ").ok_or_else(wrong)?;
        if !is_name(column) || !is_parameter(token) {
            return Err(wrong());
        }
        let value = bind(token, params)?;
        let held = row.iter().find(|(name, _)| name == column).map_or(&Value::None, |(_, value)| value);
        if *held != value {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_parameter(token: &str) -> bool {
    token.strip_prefix('$').is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

// The parameter `$n` names, from the first, as a database keeps it: one that may be missing is NULL or what it holds,
// and a time and a length of time are their milliseconds, which a number is found by and may be read from.
fn bind(token: &str, params: &[Value]) -> Result<Value, String> {
    if !is_parameter(token) {
        return Err("a query parameter must be $n".into());
    }
    let n: usize = token[1..].parse().unwrap_or(0);
    let mut value = n.checked_sub(1).and_then(|at| params.get(at)).ok_or("missing query parameter")?;
    while let Value::Some(held) = value {
        value = held;
    }
    Ok(match value {
        Value::Time(ms) | Value::Duration(ms) => Value::Int(*ms),
        other => other.clone(),
    })
}
