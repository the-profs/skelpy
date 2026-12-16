//! `skelpy check --db`: each statement of a program, asked of the database it names before the program runs. The
//! database analyzes each one without running it, and says the kinds of its values and of its columns, which are held
//! against the record the query names and the values the program gives. What the row check would find at run time, a
//! missing column, a column of another kind, a column that may be NULL, is found here first.

use skelpy_core::check::program::Program;
use skelpy_core::check::types::TyKind;
use skelpy_core::check::walk::{inner_blocks, walk_stmts};
use skelpy_core::errors::Span;
use skelpy_core::syntax::ast::{ExprKind, ItemKind, SType, Source, Stmt, StmtKind};

/// A statement of the program: the connection, the text, for a query the record its rows are read as, whether it
/// writes, the kinds of the values it is given, and where it is written.
#[derive(Clone, Debug)]
pub struct Statement {
    /// The connection's secret.
    pub db: String,
    /// The text.
    pub sql: String,
    /// The record a query's rows are read as.
    pub kind: Option<String>,
    /// Whether it writes.
    pub write: bool,
    /// The kinds of its values.
    pub params: Vec<TyKind>,
    /// Where it is written.
    pub at: Span,
}

/// What a database says of a column a query gives: its name, its type, whether it may be NULL when the database can
/// tell, and the values of an enum.
#[derive(Clone, Debug, Default)]
pub struct Column {
    /// Its name.
    pub name: String,
    /// Its type, as the database names it; empty when it says none.
    pub type_: String,
    /// Whether it may be NULL: none when the database cannot tell, as for a column it computes.
    pub nullable: Option<bool>,
    /// The values of an enum.
    pub labels: Option<Vec<String>>,
}

/// What a database says of a statement it analyzed: the type of each value, and of each column a query gives.
#[derive(Clone, Debug, Default)]
pub struct Description {
    /// The type of each value; empty when the database does not say.
    pub params: Vec<String>,
    /// Each column a query gives.
    pub columns: Vec<Column>,
    /// The types among the values that are enums of the database, which take a text.
    pub enums: Vec<String>,
    /// Whether the database keeps a `Bool` as 0 or 1.
    pub bool_from_int: bool,
    /// Whether what a hint suggests is written as MySQL writes it.
    pub mysql: bool,
}

/// The statements of a program: each query and each write of its effects, in the order of the effects.
#[must_use]
pub fn statements_of(prog: &Program) -> Vec<Statement> {
    let mut out = Vec::new();
    let connection =
        |name: &str| prog.secret(name).filter(|secret| secret.source != Source::Env).map(|secret| secret.name.clone());
    let kind_of = |e: &skelpy_core::syntax::ast::Expr| prog.type_of(e).map_or(TyKind::Any, |ty| ty.kind.clone());
    for at in prog.effects.values() {
        let ItemKind::Effect(effect) = &prog.item(*at).kind else { continue };
        walk_stmts(&effect.body, &mut |e| {
            let ExprKind::Method { recv, name, args, kind, .. } = &e.kind else { return };
            if name != "query" && name != "one" {
                return;
            }
            let ExprKind::Name(conn) = &recv.kind else { return };
            let Some(db) = connection(conn) else { return };
            let Some(ExprKind::Text(sql)) = args.first().map(|arg| &arg.kind) else { return };
            out.push(Statement {
                db,
                sql: sql.clone(),
                kind: kind.as_ref().map(|kind| kind.name.clone()),
                write: false,
                params: args.iter().skip(1).map(kind_of).collect(),
                at: e.span.clone(),
            });
        });
        visit_writes(&effect.body, &connection, &kind_of, &mut out);
    }
    out
}

fn visit_writes(
    body: &[Stmt],
    connection: &impl Fn(&str) -> Option<String>,
    kind_of: &impl Fn(&skelpy_core::syntax::ast::Expr) -> TyKind,
    out: &mut Vec<Statement>,
) {
    for stmt in body {
        if let StmtKind::After(after) = &stmt.kind
            && let Some(conn) = &after.exec
            && let Some(db) = connection(conn)
            && let Some(ExprKind::Text(sql)) = after.args.first().map(|arg| &arg.kind)
        {
            out.push(Statement {
                db,
                sql: sql.clone(),
                kind: None,
                write: true,
                params: after.args.iter().skip(1).map(kind_of).collect(),
                at: stmt.span.clone(),
            });
        }
        for block in inner_blocks(stmt) {
            visit_writes(block, connection, kind_of, out);
        }
    }
}

const INTEGER: [&str; 3] = ["smallint", "integer", "bigint"];

fn is_text(type_: &str) -> bool {
    type_ == "text" || type_ == "name" || type_ == "citext" || type_.starts_with("character")
}

// The kinds of the database that a field of a record is read from, and what to write instead when it is not one.
fn reads_as(prog: &Program, type_: &SType, column: &Column, bool_from_int: bool, mysql: bool) -> Option<String> {
    let name = if type_.name == "Option" {
        type_.arg.as_ref().map_or("", |arg| arg.name.as_str())
    } else {
        type_.name.as_str()
    };
    let t = column.type_.as_str();
    let c = column.name.as_str();
    if t.is_empty() {
        return None;
    }
    match name {
        "Int" => {
            if INTEGER.contains(&t) {
                return None;
            }
            Some(if t == "numeric" || t.starts_with("numeric(") {
                format!(
                    "a numeric may hold a fraction; read it as a whole number, {}",
                    if mysql { format!("cast({c} as signed)") } else { "::bigint".to_string() }
                )
            } else {
                format!("an Int is read from an integer, and {c} is {t}")
            })
        }
        "Money" => {
            if INTEGER.contains(&t) {
                return None;
            }
            Some(if t.starts_with("numeric") || t == "money" || t == "double precision" || t == "real" {
                format!(
                    "an amount is read as whole cents; read {c} as {}, or keep cents in the table",
                    if mysql {
                        format!("cast(round({c} * 100) as signed)")
                    } else {
                        format!("round({c} * 100)::bigint")
                    }
                )
            } else {
                format!("an amount is read from whole cents, and {c} is {t}")
            })
        }
        "Text" => (!is_text(t) && column.labels.is_none())
            .then(|| format!("a Text is read from text, and {c} is {t}; read it as {c}::text")),
        "Bool" => (t != "boolean" && !(bool_from_int && INTEGER.contains(&t)))
            .then(|| format!("a Bool is read from a boolean, and {c} is {t}")),
        // A uuid, or its text, or its 16 bytes, as SQLite keeps it.
        "Id" => {
            (t != "uuid" && t != "bytea" && !is_text(t)).then(|| format!("an Id is read from a uuid, and {c} is {t}"))
        }
        "Time" => {
            if t == "timestamp with time zone" || t == "bigint" {
                return None;
            }
            Some(if t == "timestamp without time zone" {
                if mysql {
                    format!("{c} is a DATETIME, which has no zone and is no instant; keep a TIMESTAMP, or milliseconds")
                } else {
                    format!(
                        "{c} is a time without a zone, which is no instant; read it as {c} at time zone 'UTC', or keep a timestamptz"
                    )
                }
            } else {
                format!("a Time is read from a timestamptz or from milliseconds, and {c} is {t}")
            })
        }
        other => {
            let found = prog.enum_of(other)?;
            let tags: Vec<&str> = found.tags.iter().map(|tag| tag.rsplit('.').next().unwrap_or(tag)).collect();
            if let Some(labels) = &column.labels {
                let strange: Vec<&String> = labels.iter().filter(|label| !tags.contains(&label.as_str())).collect();
                if strange.is_empty() {
                    return None;
                }
                let listed: Vec<String> = strange.iter().map(|label| format!("'{label}'")).collect();
                let verb = if strange.len() == 1 { "is not a tag" } else { "are not tags" };
                return Some(format!("{c} may hold {}, which {verb} of {other}", listed.join(", ")));
            }
            (!is_text(t)).then(|| format!("a tag is read from text or an enum, and {c} is {t}"))
        }
    }
}

// What the first build calls a kind of value.
fn kind_word(kind: &TyKind) -> &'static str {
    match kind {
        TyKind::Any => "any",
        TyKind::Int => "int",
        TyKind::Text => "text",
        TyKind::Bool => "bool",
        TyKind::Id => "id",
        TyKind::Time => "time",
        TyKind::Money(_) => "money",
        TyKind::Tag(_) => "tag",
        TyKind::Rec(_) => "rec",
        TyKind::List(_) => "list",
        TyKind::Opt(_) => "opt",
        TyKind::Secret => "secret",
    }
}

// The kinds of the database that a value of the program is given as, by what the client sends for it.
fn given_as(kind: &TyKind, type_: &str, labels: bool, n: usize) -> Option<String> {
    match kind {
        TyKind::Any => None,
        TyKind::Opt(of) => given_as(&of.kind, type_, labels, n),
        TyKind::Int | TyKind::Money(_) => (!INTEGER.contains(&type_) && !type_.starts_with("numeric"))
            .then(|| format!("a whole number is given where {type_} is asked for")),
        TyKind::Text => (!is_text(type_) && !labels).then(|| format!("a Text is given where {type_} is asked for")),
        TyKind::Tag(_) => {
            (!is_text(type_) && !labels).then(|| format!("a tag is given as its name, where {type_} is asked for"))
        }
        TyKind::Bool => (type_ != "boolean").then(|| format!("a Bool is given where {type_} is asked for")),
        TyKind::Id => (type_ != "uuid" && !is_text(type_))
            .then(|| format!("an Id is given as a uuid, where {type_} is asked for")),
        TyKind::Time => {
            if type_ == "bigint" {
                return None;
            }
            Some(if type_.starts_with("timestamp") {
                format!("a Time is given as milliseconds; write to_timestamp(${n} / 1000.0)")
            } else {
                format!("a Time is given as milliseconds, where {type_} is asked for")
            })
        }
        other => Some(format!("a {} is not given to a database", kind_word(other))),
    }
}

/// What is wrong with a statement, by what the database said of it: one line for each mistake, none when it is right.
#[must_use]
pub fn problems_of(prog: &Program, statement: &Statement, description: &Description) -> Vec<String> {
    let mut problems = Vec::new();
    for (i, kind) in statement.params.iter().enumerate() {
        let Some(type_) = description.params.get(i).filter(|type_| !type_.is_empty()) else { continue };
        if let Some(wrong) = given_as(kind, type_, description.enums.contains(type_), i + 1) {
            problems.push(format!("${}: {wrong}", i + 1));
        }
    }
    if description.params.len() > statement.params.len() {
        problems.push(format!(
            "the statement asks for {} values, and is given {}",
            description.params.len(),
            statement.params.len()
        ));
    }
    if statement.write {
        return problems;
    }
    let Some(record) = statement.kind.as_deref().and_then(|kind| prog.record(kind)) else { return problems };
    for field in &record.fields {
        let Some(column) = description.columns.iter().rev().find(|column| column.name == field.name) else {
            if field.ty.name != "Option" {
                problems.push(format!("no column {}, which {} asks for", field.name, record.name));
            }
            continue;
        };
        if let Some(wrong) = reads_as(prog, &field.ty, column, description.bool_from_int, description.mysql) {
            problems.push(wrong);
        }
        if field.ty.name != "Option" && column.nullable == Some(true) {
            problems.push(format!(
                "{} may be NULL, and is not an Option of {}; make the field an Option, or the column not null",
                field.name, record.name
            ));
        }
    }
    for column in &description.columns {
        if !record.fields.iter().any(|field| field.name == column.name) {
            problems.push(format!("a column {}, which is not a field of {}", column.name, record.name));
        }
    }
    problems
}
