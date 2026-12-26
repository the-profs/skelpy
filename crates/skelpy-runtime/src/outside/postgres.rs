//! A PostgreSQL database, spoken to in its own protocol (version 3), so the binary needs nothing installed. Reads and
//! writes go through two connections. The one that reads is read-only, so a query that writes is refused by the
//! database itself. The one that writes is opened by the first write and runs each one in a transaction with its key.
//! In both, a statement that runs longer than its time is stopped by the database. Each value is sent as text, of the
//! kind the database finds for its place, and each column comes back as text, read by its kind.

use super::rows::Cell;
use super::tls::{Mode, NOT_OFFERED, Stream, Tls, seal};
use super::wire::{Address, Reader, dial};
use super::{Fault, Written};
use skelpy_core::text::own_name;
use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use skelpy_core::value::time::Date;
use skelpy_core::value::{base64, hex, unbase64, unhex};
use skelpy_core::zones::days_of;
use std::io::{Read, Write};

/// The table that holds the key of each write that was done.
const DONE_TABLE: &str = super::sqlite::DONE_TABLE;

/// The lock of the database under which that table is made: the letters of `skelpy`, a number of no one else's.
const DONE_LOCK: i64 = 0x736b_656c_7079;

/// How long a statement runs before the database stops it, in milliseconds.
use skelpy_core::bounds::STATEMENT_MS;

/// A row as PostgreSQL gives it: each column and what it holds.
pub type Row = Vec<(String, Cell)>;

/// Why a statement did not run: the server refused it, with its message and its SQLSTATE, or the connection failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The server's error.
    Server {
        /// What it said.
        message: String,
        /// Its SQLSTATE.
        code: String,
    },
    /// The connection's.
    Link(String),
    /// The server did not answer in time, so nothing more is read of the connection.
    Late(String),
}

impl Failure {
    /// What the server's log says of it.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Failure::Server { message, .. } | Failure::Link(message) | Failure::Late(message) => message,
        }
    }

    // Whether the server closed the connection, or closes it with what it said, as one that stops does (57P01 to
    // 57P03), or lost it (08): a new one may answer at once.
    fn gone(&self) -> bool {
        match self {
            Failure::Server { code, .. } => code.starts_with("57P0") || code.starts_with("08"),
            Failure::Link(_) => true,
            Failure::Late(_) => false,
        }
    }

    // Whether nothing more is asked on the connection.
    fn ends_the_connection(&self) -> bool {
        self.gone() || matches!(self, Failure::Late(_))
    }

    // A statement that failed: said with its SQLSTATE, and whether the same statement may succeed later. The connection (08), a
    // transaction that lost a race or a deadlock (40), resources (53), the server stopping or a statement stopped for
    // its time (57), the system (58), and a server that reads only, as a replica is until it is promoted (25006).
    pub(super) fn fault(&self) -> Fault {
        match self {
            Failure::Server { message, code } => {
                let retry =
                    ["08", "40", "53", "57", "58"].iter().any(|class| code.starts_with(class)) || code == "25006";
                Fault::of(format!("{message} ({code})"), retry)
            }
            Failure::Link(message) | Failure::Late(message) => Fault::for_now(message.clone()),
        }
    }
}

fn link(err: &std::io::Error) -> Failure {
    let late = matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut);
    if late { Failure::Late(err.to_string()) } else { Failure::Link(err.to_string()) }
}

/// A connection to PostgreSQL, opened when it is first asked, and again after it failed.
pub struct Postgres {
    address: Address,
    tls: Tls,
    reader: Option<Conn>,
    writer: Option<Conn>,
    table_made: bool,
}

impl Postgres {
    /// The database at an address, `postgres://user:password@host:5432/name`.
    ///
    /// # Errors
    /// An address that does not read, or whose mode of TLS is none of the six.
    pub fn new(url: &str) -> Result<Postgres, String> {
        let address = Address::parse(url, &["postgres", "postgresql"], 5432)?;
        let tls = Tls::of(&address)?;
        Ok(Postgres { address, tls, reader: None, writer: None, table_made: false })
    }

    /// The rows of a query, at most one more than `limit`, so a query that gives too many is known.
    ///
    /// # Errors
    /// What the server said of the query, or why it could not be reached.
    pub fn read(&mut self, sql: &str, values: &[Value], limit: usize) -> Result<Vec<Row>, Failure> {
        let text = format!("select * from ({}) as skelpy_rows limit {}", plain(sql), limit + 1);
        let params = params(values).map_err(Failure::Link)?;
        // A connection the server closed while it was idle, as one that restarted did, says so when it is next used:
        // the read is asked once more, on a new one.
        let idle = self.reader.is_some();
        match self.read_once(&text, &params) {
            Err(failure) if idle && failure.gone() => self.read_once(&text, &params),
            ran => ran,
        }
    }

    fn read_once(&mut self, text: &str, params: &[Option<String>]) -> Result<Vec<Row>, Failure> {
        let ran = connected(&mut self.reader, &self.address, &self.tls, true)?.extended(text, params);
        if ran.as_ref().is_err_and(Failure::ends_the_connection) {
            self.reader = None;
        }
        ran
    }

    /// A write, once by its key: the statement and the key go into one transaction of the database, so a key already
    /// there is not run again.
    ///
    /// # Errors
    /// Why the write failed, and whether trying it again may help.
    pub fn exec(&mut self, sql: &str, values: &[Value], key: &str, hash: &str) -> Result<Written, Fault> {
        let params = params(values).map_err(Fault::for_good)?;
        // As a read is, on a connection that was idle: the key holds the write to once, had the first one done it.
        let idle = self.writer.is_some();
        match self.exec_once(sql, &params, key, hash) {
            Err(failure) if idle && failure.gone() => self.exec_once(sql, &params, key, hash),
            ran => ran,
        }
        .map_err(|failure| failure.fault())
    }

    fn exec_once(&mut self, sql: &str, params: &[Option<String>], key: &str, hash: &str) -> Result<Written, Failure> {
        let made = self.table_made;
        let conn = connected(&mut self.writer, &self.address, &self.tls, false)?;
        let ran = (|| -> Result<Written, Failure> {
            // A table that could not be made is tried again by the next write.
            if !made {
                // Servers that make it at once would each find it is not there, and PostgreSQL refuses all but one, with
                // a mistake that says where each was; so one makes it at a time, and the next finds it.
                conn.simple(&format!(
                    "select pg_advisory_xact_lock({DONE_LOCK}); create table if not exists {DONE_TABLE} (key text primary key, hash text not null, done_at timestamptz not null default now())"
                ))?;
            }
            conn.simple("begin")?;
            let written = (|| -> Result<Written, Failure> {
                // The key goes in with the statement. One that is there already was done, by this server before it
                // stopped or by another: the statement is not run again.
                let fresh = conn.extended(
                    &format!("insert into {DONE_TABLE} (key, hash) values ($1, $2) on conflict (key) do nothing returning key"),
                    &[Some(key.to_string()), Some(hash.to_string())],
                )?;
                if fresh.is_empty() {
                    let known = conn
                        .extended(&format!("select hash from {DONE_TABLE} where key = $1"), &[Some(key.to_string())])?;
                    let held = known.first().and_then(|row| row.first()).map(|(_, cell)| cell);
                    return Ok(if matches!(held, Some(Cell::Text(text)) if text == hash) {
                        Written::Done
                    } else {
                        Written::Conflict
                    });
                }
                conn.extended(plain(sql), params)?;
                Ok(Written::Done)
            })();
            match written {
                Ok(written) => {
                    conn.simple("commit")?;
                    Ok(written)
                }
                Err(failure) => {
                    let _ = conn.simple("rollback");
                    Err(failure)
                }
            }
        })();
        self.table_made |= ran.is_ok();
        if ran.as_ref().is_err_and(Failure::ends_the_connection) {
            self.writer = None;
        }
        ran
    }
}

impl Postgres {
    /// A statement analyzed and not run, for `skelpy check --db`. In a transaction that reads only and is rolled back:
    /// PREPARE analyzes the statement without running it, and the database says the type of each value. A query is
    /// also run with limit 0 and its values NULL, which reads nothing and says the name and type of each column, and
    /// the table column it comes from.
    ///
    /// # Errors
    /// What the server said of the statement, with its SQLSTATE, or why it could not be reached.
    pub fn describe(&mut self, sql: &str, write: bool) -> Result<super::check::Description, String> {
        let (address, tls) = (self.address.clone(), self.tls.clone());
        let conn =
            connected(&mut self.reader, &address, &tls, true).map_err(|failure| failure.message().to_string())?;
        let said = |failure: Failure| match failure {
            Failure::Server { message, code } => format!("{message} ({code})"),
            Failure::Link(message) | Failure::Late(message) => message,
        };
        conn.simple("begin").map_err(said)?;
        let described = describe_in(conn, plain(sql), write);
        let _ = conn.simple("rollback");
        described.map_err(said)
    }
}

// The text of each cell of a column of rows.
fn texts(rows: &[Row], at: usize) -> Vec<String> {
    rows.iter()
        .map(|row| match row.get(at).map(|(_, cell)| cell) {
            Some(Cell::Text(text)) => text.clone(),
            Some(Cell::Integer(n) | Cell::Number(Json::Int(n))) => n.to_string(),
            _ => String::new(),
        })
        .collect()
}

// The types of PostgreSQL that are enums, of those named, each with its name and its values.
fn enums_of(conn: &mut Conn, oids: &[String]) -> Result<Vec<(String, String, Vec<String>)>, Failure> {
    let rows = conn.extended(
        "select e.enumtypid::text, format_type(e.enumtypid, null), e.enumlabel::text from pg_enum e where e.enumtypid = any($1::oid[]) order by e.enumtypid, e.enumsortorder",
        &[Some(format!("{{{}}}", oids.join(",")))],
    )?;
    let (ids, names, labels) = (texts(&rows, 0), texts(&rows, 1), texts(&rows, 2));
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
    for ((id, name), label) in ids.into_iter().zip(names).zip(labels) {
        match out.iter_mut().find(|(held, _, _)| *held == id) {
            Some((_, _, all)) => all.push(label),
            None => out.push((id, name, vec![label])),
        }
    }
    Ok(out)
}

fn describe_in(conn: &mut Conn, statement: &str, write: bool) -> Result<super::check::Description, Failure> {
    use super::check::{Column, Description};
    conn.simple(&format!("prepare skelpy_check as {statement}"))?;
    let prepared = conn.extended(
        "select format_type(u.t, null), u.t::oid::text from pg_prepared_statements, unnest(parameter_types) with ordinality as u(t, n) where name = 'skelpy_check' order by u.n",
        &[],
    )?;
    conn.simple("deallocate skelpy_check")?;
    let params = texts(&prepared, 0);
    let enums = enums_of(conn, &texts(&prepared, 1))?;
    let mut description = Description {
        params: params.clone(),
        columns: Vec::new(),
        enums: enums.into_iter().map(|(_, name, _)| name).collect(),
        dialect: super::check::Dialect::Postgres,
    };
    if write {
        return Ok(description);
    }
    let nulls = vec![None; params.len()];
    let (columns, _) = conn.run(&format!("select * from ({statement}) as skelpy_rows limit 0"), &nulls)?;
    let kinds: Vec<String> = columns.iter().map(|column| column.kind.to_string()).collect();
    let type_rows = conn.extended(
        "select oid::text, format_type(oid, null) from pg_type where oid = any($1::oid[])",
        &[Some(format!("{{{}}}", kinds.join(",")))],
    )?;
    let type_names: Vec<(String, String)> = texts(&type_rows, 0).into_iter().zip(texts(&type_rows, 1)).collect();
    let column_enums = enums_of(conn, &kinds)?;
    let from_table: Vec<&Described> = columns.iter().filter(|column| column.table > 0 && column.number > 0).collect();
    let mut not_null: Vec<(String, String)> = Vec::new();
    if !from_table.is_empty() {
        let tables: Vec<String> = from_table.iter().map(|column| column.table.to_string()).collect();
        let numbers: Vec<String> = from_table.iter().map(|column| column.number.to_string()).collect();
        let found = conn.extended(
            "select attrelid::text, attnum::text from pg_attribute where attnotnull and (attrelid, attnum) in (select unnest($1::oid[]), unnest($2::int2[]))",
            &[Some(format!("{{{}}}", tables.join(","))), Some(format!("{{{}}}", numbers.join(",")))],
        )?;
        not_null = texts(&found, 0).into_iter().zip(texts(&found, 1)).collect();
    }
    description.columns = columns
        .iter()
        .map(|column| {
            let kind = column.kind.to_string();
            let named_as =
                type_names.iter().find(|(oid, _)| *oid == kind).map_or_else(|| kind.clone(), |(_, name)| name.clone());
            // A column read straight from a table may be NULL unless the table says not null; one the query computes
            // may be anything, and is left to the row check.
            let nullable = (column.table > 0 && column.number > 0)
                .then(|| !not_null.contains(&(column.table.to_string(), column.number.to_string())));
            let labels = column_enums.iter().find(|(oid, _, _)| *oid == kind).map(|(_, _, labels)| labels.clone());
            Column { name: column.name.clone(), type_: named_as, nullable, labels }
        })
        .collect();
    Ok(description)
}

// The connection of a slot, opened when there is none.
fn connected<'c>(
    slot: &'c mut Option<Conn>,
    address: &Address,
    tls: &Tls,
    read_only: bool,
) -> Result<&'c mut Conn, Failure> {
    if slot.is_none() {
        *slot = Some(Conn::open(address, tls, read_only)?);
    }
    slot.as_mut().ok_or_else(|| Failure::Link("the connection is not open".into()))
}

// A statement without the `;` it may end with.
fn plain(sql: &str) -> &str {
    let text = sql.trim();
    text.strip_suffix(';').map_or(text, str::trim_end)
}

/// A parameter as PostgreSQL takes it, as text: a number, a text, a truth, cents, a time and a length of time as their
/// milliseconds, a day, a time of day, a zone by its name, an `Id` as a uuid, bytes in hex, a tag by its name, or NULL.
///
/// # Errors
/// A value that is no parameter of a query, a list or a record.
pub fn param(value: &Value) -> Result<Option<String>, String> {
    Ok(match value {
        Value::Int(_)
        | Value::Fixed(_)
        | Value::Decimal(_)
        | Value::Float(_)
        | Value::Date(_)
        | Value::TimeOfDay(_)
        | Value::Zone(_) => Some(value.show()),
        Value::Time(ms) | Value::Duration(ms) => Some(ms.to_string()),
        Value::Bytes(bytes) => Some(format!("\\x{}", hex(bytes))),
        Value::Text(text) => Some(text.to_string()),
        Value::Bool(truth) => Some(truth.to_string()),
        Value::Money { amount, .. } => Some(amount.to_string()),
        Value::Id(bytes) => {
            let h = hex(bytes);
            Some(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
        }
        Value::Tag(name) => Some(own_name(name).to_string()),
        Value::None => None,
        Value::Some(inner) => param(inner)?,
        other => return Err(format!("a {} is not a parameter of a query", super::rows::value_kind(other))),
    })
}

fn params(values: &[Value]) -> Result<Vec<Option<String>>, String> {
    values.iter().map(param).collect()
}

// The kinds of PostgreSQL by their numbers, as a column's text is read.
mod oid {
    pub const BOOL: u32 = 16;
    pub const BYTEA: u32 = 17;
    pub const INT8: u32 = 20;
    pub const INT2: u32 = 21;
    pub const INT4: u32 = 23;
    pub const OID: u32 = 26;
    pub const JSON: u32 = 114;
    pub const FLOAT4: u32 = 700;
    pub const FLOAT8: u32 = 701;
    pub const DATE: u32 = 1082;
    pub const TIME: u32 = 1083;
    pub const TIMESTAMP: u32 = 1114;
    pub const TIMESTAMPTZ: u32 = 1184;
    pub const JSONB: u32 = 3802;
}

// What a column's text holds, as the program reads it: a whole number of 64 bits as one, a smaller one as a number, a
// float, a truth, bytes, a day, a time of day, a time as its milliseconds, and anything else, a numeric, a uuid, a text, an enum, as
// text. A day or a time no kind holds, `infinity` or one before the year 1, is said and not read.
fn cell(kind: u32, text: &[u8]) -> Cell {
    let text = String::from_utf8_lossy(text).into_owned();
    match kind {
        oid::BOOL => Cell::Bool(text == "t"),
        oid::INT8 => text.parse().map_or(Cell::Text(text), Cell::Integer),
        oid::INT2 | oid::INT4 | oid::OID => text.parse().map_or(Cell::Text(text), |n| Cell::Number(Json::Int(n))),
        // A real is the 32-bit number its text is nearest to, which a double holds whole.
        oid::FLOAT4 => text.parse::<f32>().map_or(Cell::Text(text), |n| Cell::Float(f64::from(n))),
        oid::FLOAT8 => text.parse::<f64>().map_or(Cell::Text(text), Cell::Float),
        oid::BYTEA => text
            .strip_prefix("\\x")
            .and_then(unhex)
            .map_or_else(|| Cell::Strange("a bytea that is not in hex".into()), Cell::Bytes),
        oid::DATE => Date::parse(&text).map_or_else(|| Cell::no_day(&text), Cell::Date),
        oid::TIME => Cell::time_of_day(&text),
        oid::TIMESTAMP => Cell::no_zone(&text),
        oid::TIMESTAMPTZ => time_of(&text).map_or_else(|| Cell::no_instant(&text), Cell::Time),
        oid::JSON | oid::JSONB => Cell::Strange("a JSON value".into()),
        _ => Cell::Text(text),
    }
}

/// The milliseconds since 1970 of a time as PostgreSQL writes it in ISO with the zone of UTC, `2026-12-06 11:00:00+00`,
/// `2026-12-06 11:00:00.25+00`, or `0044-03-15 12:00:00+00 BC`; none of `infinity`.
#[must_use]
pub fn time_of(text: &str) -> Option<i64> {
    // The year before the year 1 is 1 BC, which the calendar counts as 0.
    let (text, before) = text.strip_suffix(" BC").map_or((text, false), |text| (text, true));
    let (day, rest) = text.split_once(' ')?;
    let mut parts = day.splitn(3, '-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let date: i64 = parts.next()?.parse().ok()?;
    // The zone after the time: `+00`, `-05:30`.
    let cut = rest.find(['+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(cut);
    let offset = if zone.is_empty() {
        0
    } else {
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let mut pieces = zone[1..].split(':');
        let hours: i64 = pieces.next()?.parse().ok()?;
        let minutes: i64 = pieces.next().map_or(Some(0), |m| m.parse().ok())?;
        sign * (hours * 60 + minutes) * 60_000
    };
    let mut pieces = clock.split(':');
    let hours: i64 = pieces.next()?.parse().ok()?;
    let minutes: i64 = pieces.next()?.parse().ok()?;
    let seconds_text = pieces.next().unwrap_or("0");
    let (whole, fraction) = seconds_text.split_once('.').unwrap_or((seconds_text, ""));
    let seconds: i64 = whole.parse().ok()?;
    let millis: i64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    let days = days_of(if before { 1 - year } else { year }, month, date);
    Some(((days * 24 + hours) * 60 + minutes) * 60_000 + seconds * 1000 + millis - offset)
}

// A connection, with the bytes it read and has not used.
struct Conn {
    stream: Stream,
}

impl Conn {
    fn open(address: &Address, tls: &Tls, read_only: bool) -> Result<Conn, Failure> {
        let mut stream = dial(address).map_err(Failure::Link)?;
        // TLS is asked for before anything else is sent, and the server says with one byte whether it speaks it.
        let stream = if tls.mode == Mode::Disable {
            Stream::Plain(stream)
        } else {
            let mut request = 8_u32.to_be_bytes().to_vec();
            request.extend_from_slice(&80_877_103_u32.to_be_bytes());
            stream.write_all(&request).map_err(|err| link(&err))?;
            let mut offered = [0u8; 1];
            stream.read_exact(&mut offered).map_err(|err| link(&err))?;
            match offered[0] {
                b'S' => seal(stream, &address.host, tls).map_err(Failure::Link)?,
                b'N' if tls.mode == Mode::Prefer => Stream::Plain(stream),
                _ => return Err(Failure::Link(NOT_OFFERED.into())),
            }
        };
        let mut conn = Conn { stream };
        let statement = STATEMENT_MS.to_string();
        let mut startup: Vec<(&str, &str)> = vec![
            ("user", address.user.as_str()),
            ("database", if address.database.is_empty() { address.user.as_str() } else { address.database.as_str() }),
            ("application_name", "skelpy"),
            ("client_encoding", "UTF8"),
            ("DateStyle", "ISO"),
            ("TimeZone", "UTC"),
            ("statement_timeout", statement.as_str()),
            // Every digit of a float, which a server or its database may be set to round.
            ("extra_float_digits", "3"),
            // Bytes in hex, which either may be set to write another way.
            ("bytea_output", "hex"),
        ];
        if read_only {
            startup.push(("default_transaction_read_only", "on"));
        }
        let mut body = Vec::new();
        body.extend_from_slice(&196_608_u32.to_be_bytes());
        for (name, value) in startup {
            body.extend_from_slice(name.as_bytes());
            body.push(0);
            body.extend_from_slice(value.as_bytes());
            body.push(0);
        }
        body.push(0);
        let mut packet = u32_len(body.len() + 4).to_vec();
        packet.extend_from_slice(&body);
        conn.stream.write_all(&packet).map_err(|err| link(&err))?;
        conn.authenticate(address)?;
        Ok(conn)
    }

    // The exchange that proves who connects, then the server's settings, up to its first readiness.
    fn authenticate(&mut self, address: &Address) -> Result<(), Failure> {
        let mut scram: Option<Scram> = None;
        loop {
            let (kind, body) = self.receive()?;
            match kind {
                b'R' => {
                    let mut reader = Reader::new(&body);
                    let code = u32::from_be_bytes(take4(&mut reader)?);
                    match code {
                        0 => {}
                        3 => self.send(b'p', &zeroed(address.password.as_bytes()))?,
                        5 => {
                            let salt = reader.take(4).map_err(Failure::Link)?;
                            let inner = md5_hex(&[address.password.as_bytes(), address.user.as_bytes()].concat());
                            let outer = md5_hex(&[inner.as_bytes(), salt].concat());
                            self.send(b'p', &zeroed(format!("md5{outer}").as_bytes()))?;
                        }
                        10 => {
                            let offered = String::from_utf8_lossy(reader.rest()).into_owned();
                            if !offered.split('\0').any(|name| name == "SCRAM-SHA-256") {
                                return Err(Failure::Link(
                                    "the server asks for a way of proving who connects that this build does not have"
                                        .into(),
                                ));
                            }
                            let started = Scram::start();
                            let first = started.first();
                            let mut message = b"SCRAM-SHA-256\0".to_vec();
                            message.extend_from_slice(&u32_len(first.len()));
                            message.extend_from_slice(first.as_bytes());
                            self.send(b'p', &message)?;
                            scram = Some(started);
                        }
                        11 => {
                            let said = String::from_utf8_lossy(reader.rest()).into_owned();
                            let state = scram
                                .as_mut()
                                .ok_or_else(|| Failure::Link("the server went on with no exchange".into()))?;
                            let last = state.last(&said, &address.password)?;
                            self.send(b'p', last.as_bytes())?;
                        }
                        12 => {
                            let said = String::from_utf8_lossy(reader.rest()).into_owned();
                            let state =
                                scram.as_ref().ok_or_else(|| Failure::Link("the server ended no exchange".into()))?;
                            state.check(&said)?;
                        }
                        other => {
                            return Err(Failure::Link(format!(
                                "the server asks for a way of proving who connects that this build does not have ({other})"
                            )));
                        }
                    }
                }
                b'E' => return Err(server_error(&body)),
                b'Z' => return Ok(()),
                _ => {}
            }
        }
    }

    fn send(&mut self, kind: u8, body: &[u8]) -> Result<(), Failure> {
        let mut packet = Vec::with_capacity(body.len() + 5);
        packet.push(kind);
        packet.extend_from_slice(&u32_len(body.len() + 4));
        packet.extend_from_slice(body);
        self.stream.write_all(&packet).map_err(|err| link(&err))
    }

    fn receive(&mut self) -> Result<(u8, Vec<u8>), Failure> {
        let mut head = [0u8; 5];
        self.stream.read_exact(&mut head).map_err(|err| link(&err))?;
        let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let mut body = vec![0u8; length.saturating_sub(4)];
        self.stream.read_exact(&mut body).map_err(|err| link(&err))?;
        Ok((head[0], body))
    }

    // A statement of no values, as `begin` and `commit`, up to the server's readiness.
    fn simple(&mut self, sql: &str) -> Result<(), Failure> {
        self.send(b'Q', &zeroed(sql.as_bytes()))?;
        let mut failed = None;
        loop {
            let (kind, body) = self.receive()?;
            match kind {
                b'E' => failed = Some(server_error(&body)),
                b'Z' => return failed.map_or(Ok(()), Err),
                _ => {}
            }
        }
    }

    // A statement with its values, each sent as text of the kind the server finds for its place, and its rows, each
    // column as text, up to the server's readiness.
    fn extended(&mut self, sql: &str, params: &[Option<String>]) -> Result<Vec<Row>, Failure> {
        self.run(sql, params).map(|(_, rows)| rows)
    }

    // A statement with its values, and the columns the server described with its rows.
    fn run(&mut self, sql: &str, params: &[Option<String>]) -> Result<(Vec<Described>, Vec<Row>), Failure> {
        let count = u16::try_from(params.len()).map_err(|_| Failure::Link("a statement of too many values".into()))?;
        let mut parse = vec![0u8];
        parse.extend_from_slice(sql.as_bytes());
        parse.push(0);
        parse.extend_from_slice(&0u16.to_be_bytes());
        let mut bind = vec![0u8, 0u8];
        bind.extend_from_slice(&0u16.to_be_bytes());
        bind.extend_from_slice(&count.to_be_bytes());
        for param in params {
            match param {
                Some(text) => {
                    let length = i32::try_from(text.len()).map_err(|_| Failure::Link("a value too long".into()))?;
                    bind.extend_from_slice(&length.to_be_bytes());
                    bind.extend_from_slice(text.as_bytes());
                }
                None => bind.extend_from_slice(&(-1i32).to_be_bytes()),
            }
        }
        bind.extend_from_slice(&0u16.to_be_bytes());
        self.send(b'P', &parse)?;
        self.send(b'B', &bind)?;
        self.send(b'D', b"P\0")?;
        self.send(b'E', &[0, 0, 0, 0, 0])?;
        self.send(b'S', &[])?;
        let mut columns: Vec<Described> = Vec::new();
        let mut rows = Vec::new();
        let mut failed = None;
        loop {
            let (kind, body) = self.receive()?;
            match kind {
                b'T' => columns = row_description(&body)?,
                b'D' => rows.push(data_row(&body, &columns)?),
                b'E' => failed = Some(server_error(&body)),
                b'Z' => return failed.map_or(Ok((columns, rows)), Err),
                _ => {}
            }
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        let _ = self.stream.write_all(&[b'X', 0, 0, 0, 4]);
    }
}

fn take4(reader: &mut Reader<'_>) -> Result<[u8; 4], Failure> {
    let bytes = reader.take(4).map_err(Failure::Link)?;
    Ok([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn u32_len(n: usize) -> [u8; 4] {
    u32::try_from(n).unwrap_or(u32::MAX).to_be_bytes()
}

fn zeroed(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out.push(0);
    out
}

// A column the server described: its name, its kind, and the table and the place in it it is read from, none when it
// is computed.
#[derive(Clone, Debug, Default)]
struct Described {
    name: String,
    kind: u32,
    table: u32,
    number: i16,
}

// The name and the kind of each column of the rows that follow.
fn row_description(body: &[u8]) -> Result<Vec<Described>, Failure> {
    let mut reader = Reader::new(body);
    let count = u16::from_be_bytes([reader.byte().map_err(Failure::Link)?, reader.byte().map_err(Failure::Link)?]);
    let mut columns = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let name = String::from_utf8_lossy(reader.until_zero().map_err(Failure::Link)?).into_owned();
        let table = u32::from_be_bytes(take4(&mut reader)?);
        let place = reader.take(2).map_err(Failure::Link)?;
        let number = i16::from_be_bytes([place[0], place[1]]);
        let kind = u32::from_be_bytes(take4(&mut reader)?);
        reader.take(8).map_err(Failure::Link)?;
        columns.push(Described { name, kind, table, number });
    }
    Ok(columns)
}

fn data_row(body: &[u8], columns: &[Described]) -> Result<Row, Failure> {
    let mut reader = Reader::new(body);
    let count = u16::from_be_bytes([reader.byte().map_err(Failure::Link)?, reader.byte().map_err(Failure::Link)?]);
    let mut row = Vec::with_capacity(usize::from(count));
    for at in 0..usize::from(count) {
        let length = i32::from_be_bytes(take4(&mut reader)?);
        let Described { name, kind, .. } = columns.get(at).cloned().unwrap_or_default();
        let value = match usize::try_from(length) {
            Ok(length) => cell(kind, reader.take(length).map_err(Failure::Link)?),
            Err(_) => Cell::Null,
        };
        match row.iter_mut().find(|(held, _): &&mut (String, Cell)| *held == name) {
            Some(slot) => slot.1 = value,
            None => row.push((name, value)),
        }
    }
    Ok(row)
}

// What the server said of an error: its message and its SQLSTATE.
fn server_error(body: &[u8]) -> Failure {
    let (mut message, mut code) = (String::new(), String::new());
    for field in body.split(|byte| *byte == 0) {
        let Some((&kind, text)) = field.split_first() else { continue };
        match kind {
            b'M' => message = String::from_utf8_lossy(text).into_owned(),
            b'C' => code = String::from_utf8_lossy(text).into_owned(),
            _ => {}
        }
    }
    Failure::Server { message, code }
}

// SCRAM-SHA-256 (RFC 5802, 7677): the password is never sent, and the server proves it knows it too.
struct Scram {
    nonce: String,
    bare: String,
    auth: String,
    server_key: Vec<u8>,
}

impl Scram {
    fn start() -> Scram {
        let mut bytes = [0u8; 18];
        let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes);
        let nonce = base64(&bytes);
        Scram { bare: format!("n=,r={nonce}"), nonce, auth: String::new(), server_key: Vec::new() }
    }

    fn first(&self) -> String {
        format!("n,,{}", self.bare)
    }

    fn last(&mut self, said: &str, password: &str) -> Result<String, Failure> {
        let wrong = || Failure::Link("the server's exchange does not read".into());
        let field = |name: &str| said.split(',').find_map(|part| part.strip_prefix(name)).map(str::to_string);
        let nonce = field("r=").ok_or_else(wrong)?;
        if !nonce.starts_with(&self.nonce) {
            return Err(wrong());
        }
        let salt = field("s=").and_then(|salt| unbase64(&salt)).ok_or_else(wrong)?;
        let rounds: u32 = field("i=").and_then(|rounds| rounds.parse().ok()).ok_or_else(wrong)?;
        let mut salted = [0u8; 32];
        ring::pbkdf2::derive(
            ring::pbkdf2::PBKDF2_HMAC_SHA256,
            std::num::NonZeroU32::new(rounds).ok_or_else(wrong)?,
            &salt,
            password.as_bytes(),
            &mut salted,
        );
        let hmac = |key: &[u8], data: &[u8]| {
            ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key), data).as_ref().to_vec()
        };
        let client_key = hmac(&salted, b"Client Key");
        let stored = ring::digest::digest(&ring::digest::SHA256, &client_key);
        let without_proof = format!("c=biws,r={nonce}");
        self.auth = format!("{},{said},{without_proof}", self.bare);
        let signature = hmac(stored.as_ref(), self.auth.as_bytes());
        let proof: Vec<u8> = client_key.iter().zip(&signature).map(|(a, b)| a ^ b).collect();
        self.server_key = hmac(&salted, b"Server Key");
        Ok(format!("{without_proof},p={}", base64(&proof)))
    }

    fn check(&self, said: &str) -> Result<(), Failure> {
        let signature =
            ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &self.server_key), self.auth.as_bytes());
        let given = said.split(',').find_map(|part| part.strip_prefix("v=")).and_then(unbase64);
        if given.as_deref() == Some(signature.as_ref()) {
            Ok(())
        } else {
            Err(Failure::Link("the server did not prove it knows the password".into()))
        }
    }
}

/// The MD5 of bytes, in hex, as PostgreSQL's older way of proving a password asks (RFC 1321).
#[must_use]
pub fn md5_hex(bytes: &[u8]) -> String {
    const SHIFT: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14,
        20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6,
        10, 15, 21,
    ];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let table: Vec<u32> = (0..64).map(|i| (f64::from(i + 1).sin().abs() * 4_294_967_296.0) as u32).collect();
    let mut message = bytes.to_vec();
    let bits = (bytes.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_le_bytes());
    let mut state = [0x6745_2301_u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in message.chunks(64) {
        let words: Vec<u32> =
            block.chunks(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])).collect();
        let [mut first, mut second, mut third, mut fourth] = state;
        for round in 0..64 {
            let (mixed, word) = match round / 16 {
                0 => ((second & third) | (!second & fourth), round),
                1 => ((fourth & second) | (!fourth & third), (5 * round + 1) % 16),
                2 => (second ^ third ^ fourth, (3 * round + 5) % 16),
                _ => (third ^ (second | !fourth), (7 * round) % 16),
            };
            let turned = first
                .wrapping_add(mixed)
                .wrapping_add(table[round])
                .wrapping_add(words[word])
                .rotate_left(SHIFT[round]);
            first = fourth;
            fourth = third;
            third = second;
            second = second.wrapping_add(turned);
        }
        state = [
            state[0].wrapping_add(first),
            state[1].wrapping_add(second),
            state[2].wrapping_add(third),
            state[3].wrapping_add(fourth),
        ];
    }
    hex(&state.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_is_rfc_1321s() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"The quick brown fox jumps over the lazy dog"), "9e107d9d372bb6826bd81d3542a419d6");
    }

    #[test]
    fn a_time_of_postgresql_is_read_as_its_milliseconds() {
        assert_eq!(time_of("2026-12-06 11:00:00+00"), Some(1_796_554_800_000));
        assert_eq!(time_of("2026-12-06 11:00:00.25+01"), Some(1_796_551_200_250));
        assert_eq!(time_of("1970-01-01 00:00:00"), Some(0));
        assert_eq!(time_of("0001-01-01 00:00:00+00 BC"), Some(-62_167_219_200_000));
        assert_eq!(time_of("10000-01-01 00:00:00+00"), Some(253_402_300_800_000));
        for none in ["infinity", "-infinity", "2026-12-06"] {
            assert_eq!(time_of(none), None, "{none}");
        }
    }

    #[test]
    fn a_column_no_kind_is_read_from_is_said() {
        let said = |kind: u32, text: &str| match cell(kind, text.as_bytes()) {
            Cell::Strange(what) => what,
            other => panic!("{text}: {other:?}"),
        };
        for day in ["infinity", "-infinity", "0044-03-15 BC", "10000-01-01"] {
            assert_eq!(said(oid::DATE, day), format!("the day {day}, which is no day of the years 1 to 9999"));
        }
        assert_eq!(said(oid::TIMESTAMPTZ, "infinity"), "the time infinity, which is no instant");
        assert_eq!(said(oid::JSONB, "{}"), "a JSON value");
        assert_eq!(said(oid::BYTEA, "caf\\351"), "a bytea that is not in hex");
        assert!(matches!(cell(oid::BYTEA, b"\\x00ff"), Cell::Bytes(bytes) if bytes == [0, 0xff]));
        assert!(matches!(cell(oid::DATE, b"2026-12-25"), Cell::Date(day) if day.parts() == (2026, 12, 25)));
    }
}
