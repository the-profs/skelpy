//! `skelpy check --db`: each statement of a program, asked of the database it names before the program runs. The
//! database analyzes each one without running it, and says the kinds of its values and of its columns, which are held
//! against the record the query names and the values the program gives. What the row check would find at run time, a
//! missing column, a column of another kind, a column that may be NULL, is found here first.

use skelpy_core::check::given::Said;
use skelpy_core::check::program::Program;
use skelpy_core::check::types::TyKind;
use skelpy_core::check::walk::{inner_blocks, walk_stmts};
use skelpy_core::errors::Span;
use skelpy_core::syntax::ast::{ExprKind, ItemKind, SType, Source, Stmt, StmtKind};
use skelpy_core::text::own_name;
use skelpy_core::value::Currency;
use skelpy_core::value::number::{Number, Width, an};

/// A statement of the program: the connection, the text, for a query the record its rows are read as, whether it
/// writes, the kinds of the values it is given, and where it is written.
#[derive(Clone, Debug)]
pub struct Statement {
    /// The connection's secret.
    pub db: String,
    /// The text.
    pub sql: String,
    /// The record a query's rows are read as, with the kinds it is given.
    pub kind: Option<SType>,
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
    /// The database, whose words a hint is written in.
    pub dialect: Dialect,
}

/// The databases, which differ in the columns they have and in how a statement casts one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dialect {
    /// PostgreSQL.
    #[default]
    Postgres,
    /// MySQL.
    Mysql,
    /// SQLite.
    Sqlite,
}

impl Dialect {
    // A value cast to a whole number, a text, and a double, as a statement of the database writes it.
    fn whole(self, value: &str) -> String {
        match self {
            Dialect::Postgres => format!("cast({value} as bigint)"),
            Dialect::Mysql => format!("cast({value} as signed)"),
            Dialect::Sqlite => format!("cast({value} as integer)"),
        }
    }

    fn text(self, value: &str) -> String {
        format!("cast({value} as {})", if self == Dialect::Mysql { "char" } else { "text" })
    }

    fn double(self, value: &str) -> String {
        match self {
            Dialect::Postgres => format!("cast({value} as double precision)"),
            Dialect::Mysql => format!("cast({value} as double)"),
            Dialect::Sqlite => format!("cast({value} as real)"),
        }
    }

    // The columns that hold bytes, as each database names them.
    fn bytes(self) -> &'static str {
        match self {
            Dialect::Postgres => "a bytea",
            Dialect::Mysql => "a BLOB or a VARBINARY",
            Dialect::Sqlite => "a BLOB",
        }
    }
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
                kind: kind.as_deref().cloned(),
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

// A time of a day without its zone, as PostgreSQL calls it, and as MySQL and SQLite do.
fn is_time_of_day(type_: &str) -> bool {
    type_ == "time without time zone" || type_ == "time"
}

fn is_text(type_: &str) -> bool {
    type_ == "text" || type_ == "name" || type_ == "citext" || type_.starts_with("character")
}

// What to write instead of a column that may hold a fraction, where a whole number is read.
fn fraction(column: &str, dialect: Dialect) -> String {
    format!("a numeric may hold a fraction; read it as a whole number, {}", dialect.whole(column))
}

// The kinds of the database that a number is read from, and what to write instead when it is not one.
fn number_reads_as(kind: Number, column: &Column, dialect: Dialect) -> Option<String> {
    let (t, c) = (column.type_.as_str(), column.name.as_str());
    let sqlite = dialect == Dialect::Sqlite;
    let (integer, numeric) = (INTEGER.contains(&t), t.starts_with("numeric"));
    match kind {
        Number::Int => (!integer).then(|| {
            if numeric { fraction(c, dialect) } else { format!("an Int is read from an integer, and {c} is {t}") }
        }),
        Number::Fixed(width) => {
            // One past the 64 bits with a sign of SQLite's integers is kept there by its digits, as a Decimal is.
            let digits = sqlite && matches!(width, Width::U64 | Width::I128 | Width::U128) && is_text(t);
            (!integer && !numeric && !digits).then(|| format!("{} is read from an integer, and {c} is {t}", an(kind)))
        }
        Number::Float => {
            // A Float holds every whole number of 32 bits, and what a NUMERIC of SQLite holds is a float.
            if matches!(t, "double precision" | "real" | "smallint" | "integer") || (sqlite && numeric) {
                return None;
            }
            Some(if numeric || integer {
                format!(
                    "{c} is {t}, which a Float holds only nearly; read it as a Decimal, or as {}",
                    dialect.double(c)
                )
            } else {
                format!("a Float is read from a double precision, and {c} is {t}")
            })
        }
        Number::Decimal => {
            // SQLite has no exact decimals: it keeps the text of one, and makes a double of it in a NUMERIC column.
            if integer || if sqlite { is_text(t) } else { numeric } {
                return None;
            }
            Some(if sqlite && numeric {
                format!("SQLite keeps {c}, a NUMERIC, as a float; keep a Decimal in a text column")
            } else if t == "double precision" || t == "real" {
                format!("{c} is {t}, which is not exact; read it as a Float")
            } else {
                format!("a Decimal is read from a numeric, and {c} is {t}")
            })
        }
    }
}

// The kinds of the database that a kind of time is read from, and what to write instead when it is not one.
fn time_reads_as(name: &str, column: &Column, dialect: Dialect) -> Option<String> {
    let t = column.type_.as_str();
    let c = column.name.as_str();
    match name {
        "Duration" => {
            if INTEGER.contains(&t) {
                return None;
            }
            Some(match (t, dialect) {
                ("interval", _) => format!(
                    "{c} is an interval; read it as cast(extract(epoch from {c}) * 1000 as bigint), its milliseconds, or keep them"
                ),
                ("time", Dialect::Mysql) => format!(
                    "{c} is a TIME; read it as timestampdiff(microsecond, time '00:00', {c}) div 1000, its milliseconds, or keep them"
                ),
                _ if t.starts_with("numeric") => fraction(c, dialect),
                _ => format!("a Duration is read from a whole number of milliseconds, and {c} is {t}"),
            })
        }
        "Date" => {
            // SQLite has no kind for a day: it keeps the text of one.
            if t == "date" || (dialect == Dialect::Sqlite && is_text(t)) {
                return None;
            }
            Some(if dialect == Dialect::Sqlite {
                format!("a Date is read from its text, 2026-12-25, and {c} is {t}")
            } else if t.starts_with("timestamp") {
                format!("{c} is a time, and a Date is a day; read it as cast({c} as date), its day in UTC")
            } else {
                format!("a Date is read from a date, and {c} is {t}")
            })
        }
        "TimeOfDay" => {
            // SQLite has no kind for one: it keeps its text.
            if is_time_of_day(t) || (dialect == Dialect::Sqlite && is_text(t)) {
                return None;
            }
            Some(if dialect == Dialect::Sqlite {
                format!("a TimeOfDay is read from its text, 09:30, and {c} is {t}")
            } else {
                format!("a TimeOfDay is read from a time, and {c} is {t}")
            })
        }
        _ => {
            // SQLite has no kind for an instant: it keeps the milliseconds or the text of one, as the row check finds.
            if t == "timestamp with time zone"
                || t == "bigint"
                || (dialect == Dialect::Sqlite && (t == "timestamp" || is_text(t)))
            {
                return None;
            }
            Some(if t == "timestamp without time zone" {
                if dialect == Dialect::Mysql {
                    format!("{c} is a DATETIME, which has no zone and is no instant; keep a TIMESTAMP, or milliseconds")
                } else {
                    format!(
                        "{c} is a time without a zone, which is no instant; read it as {c} at time zone 'UTC', or keep a timestamptz"
                    )
                }
            } else if t.starts_with("numeric") {
                fraction(c, dialect)
            } else if dialect == Dialect::Sqlite {
                format!("a Time is read from milliseconds or from its text with its zone, and {c} is {t}")
            } else {
                let kept = if dialect == Dialect::Mysql { "TIMESTAMP" } else { "timestamptz" };
                format!("a Time is read from a {kept} or from milliseconds, and {c} is {t}")
            })
        }
    }
}

// The kinds of the database that a field of a record is read from, and what to write instead when it is not one.
fn reads_as(prog: &Program, said: Said, column: &Column, dialect: Dialect) -> Option<String> {
    let held = if said.ty.name == "Option" { said.args().next()?.ty } else { said.ty };
    let name = held.name.as_str();
    let t = column.type_.as_str();
    let c = column.name.as_str();
    if t.is_empty() {
        return None;
    }
    match name {
        "Money" => {
            if INTEGER.contains(&t) {
                return None;
            }
            // The smallest units of a currency are its cents, but for one that has none, or thousandths.
            let digits =
                held.args.first().and_then(|arg| Currency::of(&arg.name.to_uppercase())).map_or(2, Currency::digits);
            let units = if digits == 2 { "cents" } else { "smallest units" };
            let whole = if digits == 0 { format!("round({c})") } else { format!("round({c} * {})", 10u32.pow(digits)) };
            Some(if t.starts_with("numeric") || t == "money" || t == "double precision" || t == "real" {
                format!(
                    "an amount is read as whole {units}; read {c} as {}, or keep {units} in the table",
                    dialect.whole(&whole)
                )
            } else {
                format!("an amount is read from whole {units}, and {c} is {t}")
            })
        }
        name if let Some(kind) = Number::of(name) => number_reads_as(kind, column, dialect),
        "Text" => (!is_text(t) && column.labels.is_none())
            .then(|| format!("a Text is read from text, and {c} is {t}; read it as {}", dialect.text(c))),
        "Bool" => (t != "boolean" && !(dialect != Dialect::Postgres && INTEGER.contains(&t)))
            .then(|| format!("a Bool is read from a boolean, and {c} is {t}")),
        // A uuid, or its text, or its 16 bytes, as SQLite keeps it.
        "Id" => {
            (t != "uuid" && t != "bytea" && !is_text(t)).then(|| format!("an Id is read from a uuid, and {c} is {t}"))
        }
        "Time" | "Duration" | "Date" | "TimeOfDay" => time_reads_as(name, column, dialect),
        "Zone" => (!is_text(t)).then(|| format!("a Zone is read from its name, a text, and {c} is {t}")),
        "Bytes" => (t != "bytea").then(|| format!("Bytes are read from {}, and {c} is {t}", dialect.bytes())),
        other => {
            let found = prog.enum_of(other)?;
            let tags: Vec<&str> = found.names().map(own_name).collect();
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
        TyKind::Any | TyKind::Taken(_) => "any",
        TyKind::Number(Number::Int) => "int",
        TyKind::Number(number) => number.name(),
        TyKind::Text => "text",
        TyKind::Bool => "bool",
        TyKind::Id => "id",
        TyKind::Time => "time",
        TyKind::Duration => "duration",
        TyKind::Date => "date",
        TyKind::TimeOfDay => "time of day",
        TyKind::Zoned => "zoned",
        TyKind::Zone => "zone",
        TyKind::Bytes => "bytes",
        TyKind::Tuple(_) => "tuple",
        TyKind::Map(..) => "map",
        TyKind::Set(_) => "set",
        TyKind::Money(_) => "money",
        TyKind::Tag(_) => "tag",
        TyKind::Rec(_) => "rec",
        TyKind::List(_) => "list",
        TyKind::Opt(_) => "opt",
        TyKind::Func(..) => "a function",
        TyKind::Result(..) => "result",
        TyKind::Secret => "secret",
    }
}

// The kinds of the database that a value of the program is given as, by what the client sends for it.
fn given_as(kind: &TyKind, type_: &str, labels: bool, n: usize) -> Option<String> {
    let whole = INTEGER.contains(&type_) || type_.starts_with("numeric");
    match kind {
        TyKind::Any => None,
        TyKind::Opt(of) => given_as(&of.kind, type_, labels, n),
        TyKind::Number(Number::Float) => (!matches!(type_, "double precision" | "real"))
            .then(|| format!("a Float is given where {type_} is asked for")),
        TyKind::Number(Number::Decimal) => {
            (!type_.starts_with("numeric")).then(|| format!("a Decimal is given where {type_} is asked for"))
        }
        TyKind::Number(_) | TyKind::Money(_) => {
            (!whole).then(|| format!("a whole number is given where {type_} is asked for"))
        }
        TyKind::Text => (!is_text(type_) && !labels).then(|| format!("a Text is given where {type_} is asked for")),
        TyKind::Tag(_) => {
            (!is_text(type_) && !labels).then(|| format!("a tag is given as its name, where {type_} is asked for"))
        }
        TyKind::Bool => (type_ != "boolean").then(|| format!("a Bool is given where {type_} is asked for")),
        TyKind::Id => (type_ != "uuid" && !is_text(type_))
            .then(|| format!("an Id is given as a uuid, where {type_} is asked for")),
        TyKind::Duration => (!whole).then(|| {
            if type_ == "interval" {
                format!("a Duration is given as milliseconds; write make_interval(secs => ${n} / 1000.0)")
            } else {
                format!("a Duration is given as milliseconds, where {type_} is asked for")
            }
        }),
        TyKind::Date => (type_ != "date" && !is_text(type_)).then(|| {
            if type_.starts_with("timestamp") {
                format!("a Date is given where {type_} is asked for; write cast(${n} as date)")
            } else {
                format!("a Date is given where {type_} is asked for")
            }
        }),
        TyKind::TimeOfDay => (!is_time_of_day(type_) && !is_text(type_))
            .then(|| format!("a TimeOfDay is given where {type_} is asked for")),
        TyKind::Zone => (!is_text(type_)).then(|| format!("a Zone is given as its name, where {type_} is asked for")),
        TyKind::Bytes => (type_ != "bytea").then(|| format!("Bytes are given where {type_} is asked for")),
        // The milliseconds of a time are past what an integer of 32 bits holds.
        TyKind::Time => {
            if type_ == "bigint" || type_.starts_with("numeric") {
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
    let Some(kind) = &statement.kind else { return problems };
    let Some(record) = prog.record(&kind.name) else { return problems };
    let used = Said::new(kind).used(&record.kinds);
    for field in &record.fields {
        let said = used.place(&field.ty);
        let is_option = said.ty.name == "Option";
        let Some(column) = description.columns.iter().rev().find(|column| column.name == field.name) else {
            if !is_option {
                problems.push(format!("no column {}, which {} asks for", field.name, record.name));
            }
            continue;
        };
        if let Some(wrong) = reads_as(prog, said, column, description.dialect) {
            problems.push(wrong);
        }
        if !is_option && column.nullable == Some(true) {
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
