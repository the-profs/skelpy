//! A MySQL database, spoken to in its own protocol, so the binary needs nothing installed. MySQL marks a value with
//! `?` and not `$1`, so a statement is written as for PostgreSQL and turned into MySQL's form here, its values in the
//! order they are used. A read runs inside `select * from (...)`, where MySQL takes no statement that writes, and with
//! a time after which MySQL stops it. A write runs in a transaction with its key. Statements are prepared, so a value
//! is sent apart from the statement, and rows come back in MySQL's binary form, each column read by its type.

use super::rows::Cell;
use super::tls::{Mode, NOT_OFFERED, Stream, Tls, seal};
use super::wire::{Address, Reader, dial};
use super::{Fault, Written};
use skelpy_core::text::own_name;
use skelpy_core::value::Value;
use skelpy_core::value::number::Number;
use skelpy_core::value::time::{Date, TimeOfDay};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Read, Write};

/// The table that holds the key of each write that was done.
const DONE_TABLE: &str = super::sqlite::DONE_TABLE;

/// How long a read runs before MySQL stops it, in milliseconds.
use skelpy_core::bounds::STATEMENT_MS;

/// A row as MySQL gives it: each column and what it holds.
pub type Row = Vec<(String, Cell)>;

/// Why a statement did not run: the server refused it, with its message and its number, or the connection failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The server's error.
    Server {
        /// What it said.
        message: String,
        /// Its number.
        code: u16,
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

    // Whether the server closed the connection, or closes it with what it said, as one that stops does (1053) or one
    // that lets an idle connection go (4031): a new one may answer at once.
    fn gone(&self) -> bool {
        match self {
            Failure::Server { code, .. } => [1053, 4031].contains(code),
            Failure::Link(_) => true,
            Failure::Late(_) => false,
        }
    }

    // Whether nothing more is asked on the connection.
    fn ends_the_connection(&self) -> bool {
        self.gone() || matches!(self, Failure::Late(_))
    }

    // A statement that failed: said with its number, and whether the same statement may succeed later. A lock waited for too
    // long (1205), a deadlock (1213), too many connections (1040), a server that is read-only for now (1290, 1836), one
    // that is stopping (1053), and a statement stopped (1317). An error that is not of the server is the connection's.
    pub(super) fn fault(&self) -> Fault {
        match self {
            Failure::Server { message, code } => Fault::of(
                format!("{message} ({code})"),
                [1205, 1213, 1040, 1290, 1836, 1053, 1317, 4031].contains(code),
            ),
            Failure::Link(message) | Failure::Late(message) => Fault::for_now(message.clone()),
        }
    }

    /// What `check --db` says of it.
    #[must_use]
    pub fn said(&self) -> String {
        match self {
            Failure::Server { message, code } => format!("{message} ({code})"),
            Failure::Link(message) | Failure::Late(message) => message.clone(),
        }
    }
}

fn link(err: &std::io::Error) -> Failure {
    let late = matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut);
    if late { Failure::Late(err.to_string()) } else { Failure::Link(err.to_string()) }
}

/// A statement with `$1`, `$2`, as the language writes it, in MySQL's form: each `$n` outside quotes becomes `?`, and
/// `order` says which value goes at each `?`, from 0. A `$n` used twice is given twice.
#[must_use]
pub fn mysql_form(sql: &str) -> (String, Vec<usize>) {
    let mut text = String::with_capacity(sql.len());
    let mut order = Vec::new();
    let mut quote: Option<char> = None;
    let mut chars = sql.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if let Some(open) = quote {
            text.push(c);
            if c == '\\' {
                if let Some((_, next)) = chars.next() {
                    text.push(next);
                }
            } else if c == open {
                quote = None;
            }
            continue;
        }
        if c == '\'' || c == '"' || c == '`' {
            quote = Some(c);
            text.push(c);
            continue;
        }
        if c == '$' {
            let digits: String = sql[at + 1..].chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() {
                order.push(digits.parse::<usize>().unwrap_or(1).saturating_sub(1));
                text.push('?');
                for _ in 0..digits.len() {
                    chars.next();
                }
                continue;
            }
        }
        text.push(c);
    }
    (text, order)
}

// A statement without the `;` it may end with.
fn plain(sql: &str) -> &str {
    let text = sql.trim();
    text.strip_suffix(';').map_or(text, str::trim_end)
}

/// A value as MySQL is sent it: a whole number, a text, a truth as 0 or 1, cents, a time and a length of time as their
/// milliseconds, a day, an `Id` as its 16 bytes, bytes, a tag by its name, or NULL.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// NULL.
    Null,
    /// A whole number.
    Int(i64),
    /// A whole number past those, of 64 bits without a sign.
    Unsigned(u64),
    /// A text.
    Text(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A double.
    Double(f64),
    /// An exact number, by its digits.
    Decimal(String),
    /// A day.
    Date(Date),
    /// A time of day.
    TimeOfDay(TimeOfDay),
}

/// A parameter as MySQL takes it.
///
/// # Errors
/// A value that is no parameter of a query, a list or a record.
pub fn param(value: &Value) -> Result<Param, String> {
    Ok(match value {
        Value::Int(n) | Value::Time(n) | Value::Duration(n) => Param::Int(*n),
        Value::Float(n) => Param::Double(n.get()),
        // A whole number is an integer where 64 bits hold it, with a sign or without, and a decimal past them.
        Value::Fixed(n) => match (Number::Int.convert(value), n.whole()) {
            (Some(Value::Int(n)), _) => Param::Int(n),
            (_, whole) => match u64::try_from(whole.size) {
                Ok(size) if !whole.minus => Param::Unsigned(size),
                _ => Param::Decimal(n.show()),
            },
        },
        Value::Decimal(n) => Param::Decimal(n.show()),
        Value::Text(text) => Param::Text(text.to_string()),
        Value::Bool(truth) => Param::Int(i64::from(*truth)),
        Value::Money { amount, .. } => Param::Int(*amount),
        Value::Id(bytes) => Param::Bytes(bytes.to_vec()),
        Value::Bytes(bytes) => Param::Bytes(bytes.to_vec()),
        Value::Date(day) => Param::Date(*day),
        Value::TimeOfDay(time) => Param::TimeOfDay(*time),
        Value::Zone(_) => Param::Text(value.show()),
        Value::Tag(name) => Param::Text(own_name(name).to_string()),
        Value::None => Param::Null,
        Value::Some(inner) => param(inner)?,
        other => return Err(format!("a {} is not a parameter of a query", super::rows::value_kind(other))),
    })
}

fn params_in(order: &[usize], values: &[Value]) -> Result<Vec<Param>, String> {
    order.iter().map(|at| values.get(*at).map_or(Ok(Param::Null), param)).collect()
}

/// A connection to MySQL, opened when it is first asked, and again after it failed.
pub struct Mysql {
    address: Address,
    tls: Tls,
    reader: Option<Conn>,
    writer: Option<Conn>,
    table_made: bool,
}

impl Mysql {
    /// The database at an address, `mysql://user:password@host:3306/name`.
    ///
    /// # Errors
    /// An address that does not read, or whose mode of TLS is none of the six.
    pub fn new(url: &str) -> Result<Mysql, String> {
        let address = Address::parse(url, &["mysql"], 3306)?;
        let tls = Tls::of(&address)?;
        Ok(Mysql { address, tls, reader: None, writer: None, table_made: false })
    }

    /// The rows of a query, at most one more than `limit`, so a query that gives too many is known.
    ///
    /// # Errors
    /// What the server said of the query, or why it could not be reached.
    pub fn read(&mut self, sql: &str, values: &[Value], limit: usize) -> Result<Vec<Row>, Failure> {
        let (text, order) = mysql_form(plain(sql));
        let params = params_in(&order, values).map_err(Failure::Link)?;
        let statement = format!(
            "select /*+ MAX_EXECUTION_TIME({STATEMENT_MS}) */ * from ({text}) as skelpy_rows limit {}",
            limit + 1
        );
        // A connection the server closed while it was idle, as one that restarted did, says so when it is next used:
        // the read is asked once more, on a new one.
        let idle = self.reader.is_some();
        match self.read_once(&statement, &params) {
            Err(failure) if idle && failure.gone() => self.read_once(&statement, &params),
            ran => ran,
        }
    }

    fn read_once(&mut self, statement: &str, params: &[Param]) -> Result<Vec<Row>, Failure> {
        let conn = connected(&mut self.reader, &self.address, &self.tls)?;
        let ran = conn.execute(statement, params).map(|(_, rows, _)| rows);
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
        let (text, order) = mysql_form(plain(sql));
        let params = params_in(&order, values).map_err(Fault::for_good)?;
        // As a read is, on a connection that was idle: the key holds the write to once, had the first one done it.
        let idle = self.writer.is_some();
        match self.exec_once(&text, &params, key, hash) {
            Err(failure) if idle && failure.gone() => self.exec_once(&text, &params, key, hash),
            ran => ran,
        }
        .map_err(|failure| failure.fault())
    }

    fn exec_once(&mut self, text: &str, params: &[Param], key: &str, hash: &str) -> Result<Written, Failure> {
        let made = self.table_made;
        let conn = connected(&mut self.writer, &self.address, &self.tls)?;
        let ran = (|| -> Result<Written, Failure> {
            if !made {
                conn.query(&format!(
                    "create table if not exists {DONE_TABLE} (`key` varchar(760) primary key, hash char(64) not null, done_at datetime(3) not null)"
                ))?;
            }
            conn.query("start transaction")?;
            let written = (|| -> Result<Written, Failure> {
                // A key that is there already changes nothing, and says so: no row is affected.
                let (_, _, affected) = conn.execute(
                    &format!(
                        "insert into {DONE_TABLE} (`key`, hash, done_at) values (?, ?, now(3)) on duplicate key update `key` = `key`"
                    ),
                    &[Param::Text(key.to_string()), Param::Text(hash.to_string())],
                )?;
                if affected == 0 {
                    let (_, rows, _) = conn.execute(
                        &format!("select hash from {DONE_TABLE} where `key` = ?"),
                        &[Param::Text(key.to_string())],
                    )?;
                    let held = rows.first().and_then(|row| row.first()).map(|(_, cell)| cell);
                    return Ok(if matches!(held, Some(Cell::Text(text)) if text == hash) {
                        Written::Done
                    } else {
                        Written::Conflict
                    });
                }
                conn.execute(text, params)?;
                Ok(Written::Done)
            })();
            match written {
                Ok(written) => {
                    conn.query("commit")?;
                    Ok(written)
                }
                Err(failure) => {
                    let _ = conn.query("rollback");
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

    /// A statement analyzed and not run, for `skelpy check --db`. PREPARE analyzes the statement without running it;
    /// it is given through a variable, so it is not quoted. A query is also run with limit 0 and its values NULL,
    /// which reads nothing and says the name, the type, and whether it may be NULL of each column.
    ///
    /// # Errors
    /// What the server said of the statement, with its number, or why it could not be reached.
    pub fn describe(&mut self, sql: &str, write: bool) -> Result<super::check::Description, String> {
        let (text, order) = mysql_form(plain(sql));
        let (address, tls) = (self.address.clone(), self.tls.clone());
        let conn = connected(&mut self.reader, &address, &tls).map_err(|failure| failure.said())?;
        let described = (|| -> Result<super::check::Description, Failure> {
            conn.query("start transaction")?;
            conn.execute("set @skelpy_check = ?", &[Param::Text(text.clone())])?;
            conn.query("prepare skelpy_check from @skelpy_check")?;
            conn.query("deallocate prepare skelpy_check")?;
            let count = order.iter().map(|at| at + 1).max().unwrap_or(0);
            let mut description = super::check::Description {
                params: vec![String::new(); count],
                columns: Vec::new(),
                enums: Vec::new(),
                dialect: super::check::Dialect::Mysql,
            };
            if write {
                return Ok(description);
            }
            let nulls = vec![Param::Null; order.len()];
            let (columns, _, _) = conn.execute(&format!("select * from ({text}) as skelpy_rows limit 0"), &nulls)?;
            description.columns = columns
                .iter()
                .map(|column| super::check::Column {
                    name: column.name.clone(),
                    type_: kind_of(column),
                    nullable: Some(column.flags & 1 == 0),
                    labels: None,
                })
                .collect();
            Ok(description)
        })();
        let _ = conn.query("rollback");
        described.map_err(|failure| failure.said())
    }
}

fn connected<'c>(slot: &'c mut Option<Conn>, address: &Address, tls: &Tls) -> Result<&'c mut Conn, Failure> {
    if slot.is_none() {
        *slot = Some(Conn::open(address, tls)?);
    }
    slot.as_mut().ok_or_else(|| Failure::Link("the connection is not open".into()))
}

// A column MySQL described: its name, its type, its flags, its length, and its character set.
#[derive(Clone, Debug, Default)]
struct Column {
    name: String,
    kind: u8,
    flags: u16,
    length: u32,
    charset: u16,
}

// The kinds of MySQL's columns, said with the names `skelpy check --db` knows, from the type and the flags MySQL
// sends with each column.
fn kind_of(column: &Column) -> String {
    match column.kind {
        1 => {
            if column.length == 1 {
                "boolean"
            } else {
                "smallint"
            }
        }
        // A year is a number of four digits.
        2 | 13 => "smallint",
        3 | 9 => "integer",
        8 => "bigint",
        0 | 246 => "numeric",
        4 | 5 => "double precision",
        7 => "timestamp with time zone",
        12 => "timestamp without time zone",
        10 => "date",
        11 => "time",
        16 => "bit",
        245 => "json",
        255 => "geometry",
        15 | 252..=254 => {
            if column.charset == BINARY {
                "bytea"
            } else {
                "text"
            }
        }
        _ => "",
    }
    .to_string()
}

// The character set of a column of bytes, which no text has. The flag that says a column is binary is on a text too, when
// it is compared by its bytes.
const BINARY: u16 = 63;

// The capabilities this client asks for: long passwords and flags, a database named when connecting, the protocol of
// 4.1, transactions, the secure exchange of passwords, many results, the ways of proving who connects by their names
// with data of any length, and an OK in place of the EOF that ended a list.
const CAPABILITIES: u32 = 0x1 | 0x4 | 0x8 | 0x200 | 0x2000 | 0x8000 | 0x2_0000 | 0x8_0000 | 0x20_0000 | 0x100_0000;
// The capability of a client that asks for TLS, and of a server that speaks it.
const CLIENT_SSL: u32 = 0x800;

// A connection, the number of its next packet, and its statements prepared, by their text.
struct Conn {
    stream: Stream,
    seq: u8,
    prepared: HashMap<String, (u32, u16)>,
}

// A whole number of the protocol's length-encoded form.
fn lenenc(reader: &mut Reader<'_>) -> Result<Option<u64>, Failure> {
    let first = reader.byte().map_err(Failure::Link)?;
    let take = |reader: &mut Reader<'_>, n: usize| -> Result<u64, Failure> {
        let bytes = reader.take(n).map_err(Failure::Link)?;
        let mut out = [0u8; 8];
        out[..n].copy_from_slice(bytes);
        Ok(u64::from_le_bytes(out))
    };
    Ok(match first {
        0xfb => None,
        0xfc => Some(take(reader, 2)?),
        0xfd => Some(take(reader, 3)?),
        0xfe => Some(take(reader, 8)?),
        n => Some(u64::from(n)),
    })
}

fn lenenc_bytes<'b>(reader: &mut Reader<'b>) -> Result<Option<&'b [u8]>, Failure> {
    match lenenc(reader)? {
        None => Ok(None),
        Some(n) => Ok(Some(reader.take(usize::try_from(n).map_err(|_| short())?).map_err(Failure::Link)?)),
    }
}

fn put_lenenc(out: &mut Vec<u8>, n: usize) {
    match n {
        0..=250 => out.push(u8::try_from(n).unwrap_or(0)),
        251..=0xffff => {
            out.push(0xfc);
            out.extend_from_slice(&u16::try_from(n).unwrap_or(0).to_le_bytes());
        }
        0x1_0000..=0xff_ffff => {
            out.push(0xfd);
            out.extend_from_slice(&u32::try_from(n).unwrap_or(0).to_le_bytes()[..3]);
        }
        _ => {
            out.push(0xfe);
            out.extend_from_slice(&(n as u64).to_le_bytes());
        }
    }
}

fn short() -> Failure {
    Failure::Link("the server sent a packet shorter than it says".into())
}

fn server_error(body: &[u8]) -> Failure {
    let code = u16::from_le_bytes([body.get(1).copied().unwrap_or(0), body.get(2).copied().unwrap_or(0)]);
    let rest = body.get(3..).unwrap_or_default();
    // `#` and the SQLSTATE, then the message.
    let message = if rest.first() == Some(&b'#') { rest.get(6..).unwrap_or_default() } else { rest };
    Failure::Server { message: String::from_utf8_lossy(message).into_owned(), code }
}

fn sha(algorithm: &'static ring::digest::Algorithm, parts: &[&[u8]]) -> Vec<u8> {
    let mut context = ring::digest::Context::new(algorithm);
    for part in parts {
        context.update(part);
    }
    context.finish().as_ref().to_vec()
}

fn xor(a: &[u8], b: &[u8]) -> Vec<u8> {
    a.iter().zip(b).map(|(x, y)| x ^ y).collect()
}

// What proves the password for a way of proving who connects, from the server's nonce, without sending it.
fn scramble(plugin: &str, password: &str, nonce: &[u8]) -> Vec<u8> {
    if password.is_empty() {
        return Vec::new();
    }
    if plugin == "mysql_native_password" {
        let once = sha(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &[password.as_bytes()]);
        let twice = sha(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &[&once]);
        return xor(&once, &sha(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &[nonce, &twice]));
    }
    let once = sha(&ring::digest::SHA256, &[password.as_bytes()]);
    let twice = sha(&ring::digest::SHA256, &[&once]);
    xor(&once, &sha(&ring::digest::SHA256, &[&twice, nonce]))
}

impl Conn {
    fn open(address: &Address, tls: &Tls) -> Result<Conn, Failure> {
        let stream = dial(address).map_err(Failure::Link)?;
        let mut conn = Conn { stream: Stream::Plain(stream), seq: 0, prepared: HashMap::new() };
        let greeting = conn.receive()?;
        if greeting.first() == Some(&0xff) {
            return Err(server_error(&greeting));
        }
        let mut reader = Reader::new(&greeting);
        reader.byte().map_err(Failure::Link)?;
        reader.until_zero().map_err(Failure::Link)?;
        reader.take(4).map_err(Failure::Link)?;
        let mut nonce = reader.take(8).map_err(Failure::Link)?.to_vec();
        reader.take(1).map_err(Failure::Link)?;
        let low = reader.take(2).map_err(Failure::Link)?;
        let low = u32::from(u16::from_le_bytes([low[0], low[1]]));
        reader.take(1 + 2).map_err(Failure::Link)?;
        let high = reader.take(2).map_err(Failure::Link)?;
        let offered = (low | u32::from(u16::from_le_bytes([high[0], high[1]])) << 16) & CLIENT_SSL != 0;
        let data_len = usize::from(reader.byte().map_err(Failure::Link)?);
        reader.take(10).map_err(Failure::Link)?;
        let rest = data_len.saturating_sub(8).max(13);
        let tail = reader.take(rest).map_err(Failure::Link)?;
        nonce.extend_from_slice(tail.strip_suffix(&[0]).unwrap_or(tail));
        let plugin = String::from_utf8_lossy(reader.until_zero().unwrap_or_default()).into_owned();
        // TLS is asked for after the server's greeting, which says whether it speaks it, and before who connects is
        // said: the request is the head of the answer, which then goes whole in TLS.
        let sealed = match tls.mode {
            Mode::Disable => false,
            Mode::Prefer if !offered => false,
            _ if !offered => return Err(Failure::Link(NOT_OFFERED.into())),
            _ => true,
        };
        let capabilities = if sealed { CAPABILITIES | CLIENT_SSL } else { CAPABILITIES };
        let mut answer = Vec::new();
        answer.extend_from_slice(&capabilities.to_le_bytes());
        answer.extend_from_slice(&(16_u32 * 1024 * 1024).to_le_bytes());
        // utf8mb4, as every text of the language is.
        answer.push(255);
        answer.extend_from_slice(&[0u8; 23]);
        if sealed {
            conn.send(&answer)?;
            // The same socket, sealed; the handle in clear that is let go of does not close it.
            let Stream::Plain(stream) = &conn.stream else {
                return Err(Failure::Link("the connection is sealed".into()));
            };
            let stream = stream.try_clone().map_err(|err| link(&err))?;
            conn.stream = seal(stream, &address.host, tls).map_err(Failure::Link)?;
        }
        answer.extend_from_slice(address.user.as_bytes());
        answer.push(0);
        let proof = scramble(&plugin, &address.password, &nonce);
        put_lenenc(&mut answer, proof.len());
        answer.extend_from_slice(&proof);
        answer.extend_from_slice(address.database.as_bytes());
        answer.push(0);
        answer.extend_from_slice(plugin.as_bytes());
        answer.push(0);
        conn.send(&answer)?;
        conn.authenticate(address, plugin, nonce)?;
        // Times are read and written in UTC, whatever the server's zone.
        conn.query("set time_zone = '+00:00'")?;
        Ok(conn)
    }

    // The rest of the exchange that proves who connects: a switch to another way, and the full exchange of
    // `caching_sha2_password` when the server does not hold the password's hash yet, with the password sealed with
    // the server's key.
    fn authenticate(&mut self, address: &Address, mut plugin: String, mut nonce: Vec<u8>) -> Result<(), Failure> {
        loop {
            let packet = self.receive()?;
            match packet.first() {
                Some(0x00) => return Ok(()),
                Some(0xff) => return Err(server_error(&packet)),
                Some(0xfe) => {
                    let mut reader = Reader::new(&packet[1..]);
                    plugin = String::from_utf8_lossy(reader.until_zero().map_err(Failure::Link)?).into_owned();
                    let data = reader.rest();
                    nonce = data.strip_suffix(&[0]).unwrap_or(data).to_vec();
                    let proof = scramble(&plugin, &address.password, &nonce);
                    self.send(&proof)?;
                }
                Some(0x01) if plugin == "caching_sha2_password" => match packet.get(1) {
                    Some(3) => {}
                    // In TLS the password goes as it is, sealed by the connection.
                    Some(4) if self.stream.sealed() => {
                        let mut secret = address.password.as_bytes().to_vec();
                        secret.push(0);
                        self.send(&secret)?;
                    }
                    Some(4) => self.send(&[2])?,
                    _ => {
                        let pem = String::from_utf8_lossy(&packet[1..]).into_owned();
                        let mut secret = address.password.as_bytes().to_vec();
                        secret.push(0);
                        let mixed: Vec<u8> =
                            secret.iter().enumerate().map(|(at, byte)| byte ^ nonce[at % nonce.len().max(1)]).collect();
                        let sealed = rsa::seal(&pem, &mixed).map_err(Failure::Link)?;
                        self.send(&sealed)?;
                    }
                },
                _ => {
                    return Err(Failure::Link(
                        "the server asks for a way of proving who connects that this build does not have".into(),
                    ));
                }
            }
        }
    }

    fn send(&mut self, body: &[u8]) -> Result<(), Failure> {
        let mut packet = Vec::with_capacity(body.len() + 4);
        packet.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes()[..3]);
        packet.push(self.seq);
        self.seq = self.seq.wrapping_add(1);
        packet.extend_from_slice(body);
        self.stream.write_all(&packet).map_err(|err| link(&err))
    }

    fn receive(&mut self) -> Result<Vec<u8>, Failure> {
        let mut body = Vec::new();
        loop {
            let mut head = [0u8; 4];
            self.stream.read_exact(&mut head).map_err(|err| link(&err))?;
            let length = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
            self.seq = head[3].wrapping_add(1);
            let start = body.len();
            body.resize(start + length, 0);
            self.stream.read_exact(&mut body[start..]).map_err(|err| link(&err))?;
            // A packet of the most bytes one holds goes on in the next.
            if length < 0xff_ffff {
                return Ok(body);
            }
        }
    }

    // A command: its packets numbered from the first.
    fn command(&mut self, body: &[u8]) -> Result<(), Failure> {
        self.seq = 0;
        self.send(body)
    }

    // A statement of no values, as `commit`.
    fn query(&mut self, sql: &str) -> Result<(), Failure> {
        let mut body = vec![0x03];
        body.extend_from_slice(sql.as_bytes());
        self.command(&body)?;
        let packet = self.receive()?;
        match packet.first() {
            Some(0xff) => Err(server_error(&packet)),
            Some(0x00) => Ok(()),
            // A statement that gives rows: they are read and left.
            _ => {
                self.read_text_rows()?;
                Ok(())
            }
        }
    }

    fn read_text_rows(&mut self) -> Result<(), Failure> {
        loop {
            let packet = self.receive()?;
            match packet.first() {
                Some(0xff) => return Err(server_error(&packet)),
                Some(0xfe) if packet.len() < 0xff_ffff => return Ok(()),
                _ => {}
            }
        }
    }

    // The column definitions that follow a statement prepared or a result's count.
    fn columns(&mut self, count: usize) -> Result<Vec<Column>, Failure> {
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let packet = self.receive()?;
            let mut reader = Reader::new(&packet);
            for _ in 0..4 {
                lenenc_bytes(&mut reader)?;
            }
            let name = String::from_utf8_lossy(lenenc_bytes(&mut reader)?.unwrap_or_default()).into_owned();
            lenenc_bytes(&mut reader)?;
            lenenc(&mut reader)?;
            let fixed = reader.take(10).map_err(Failure::Link)?;
            out.push(Column {
                name,
                charset: u16::from_le_bytes([fixed[0], fixed[1]]),
                length: u32::from_le_bytes([fixed[2], fixed[3], fixed[4], fixed[5]]),
                kind: fixed[6],
                flags: u16::from_le_bytes([fixed[7], fixed[8]]),
            });
        }
        Ok(out)
    }

    // A statement prepared, once for each text: its number and how many values it takes.
    fn prepare(&mut self, sql: &str) -> Result<(u32, u16), Failure> {
        if let Some(found) = self.prepared.get(sql) {
            return Ok(*found);
        }
        let mut body = vec![0x16];
        body.extend_from_slice(sql.as_bytes());
        self.command(&body)?;
        let packet = self.receive()?;
        if packet.first() == Some(&0xff) {
            return Err(server_error(&packet));
        }
        let mut reader = Reader::new(&packet[1..]);
        let id_bytes = reader.take(4).map_err(Failure::Link)?;
        let id = u32::from_le_bytes([id_bytes[0], id_bytes[1], id_bytes[2], id_bytes[3]]);
        let columns_bytes = reader.take(2).map_err(Failure::Link)?;
        let columns = u16::from_le_bytes([columns_bytes[0], columns_bytes[1]]);
        let params_bytes = reader.take(2).map_err(Failure::Link)?;
        let params = u16::from_le_bytes([params_bytes[0], params_bytes[1]]);
        self.columns(usize::from(params))?;
        self.columns(usize::from(columns))?;
        self.prepared.insert(sql.to_string(), (id, params));
        Ok((id, params))
    }

    // A statement with its values: the columns of what it gives, its rows, and how many rows it changed.
    fn execute(&mut self, sql: &str, params: &[Param]) -> Result<(Vec<Column>, Vec<Row>, u64), Failure> {
        let (id, count) = self.prepare(sql)?;
        if usize::from(count) != params.len() {
            return Err(Failure::Link(format!("the statement asks for {count} values, and is given {}", params.len())));
        }
        let mut body = vec![0x17];
        body.extend_from_slice(&id.to_le_bytes());
        body.push(0);
        body.extend_from_slice(&1u32.to_le_bytes());
        if !params.is_empty() {
            let mut nulls = vec![0u8; params.len().div_ceil(8)];
            for (at, one) in params.iter().enumerate() {
                if *one == Param::Null {
                    nulls[at / 8] |= 1 << (at % 8);
                }
            }
            body.extend_from_slice(&nulls);
            body.push(1);
            for one in params {
                let kind: [u8; 2] = match one {
                    Param::Null => [6, 0],
                    Param::Int(_) => [8, 0],
                    // The second byte says it has no sign.
                    Param::Unsigned(_) => [8, 0x80],
                    Param::Text(_) => [253, 0],
                    Param::Double(_) => [5, 0],
                    Param::Decimal(_) => [246, 0],
                    Param::Bytes(_) => [252, 0],
                    Param::Date(_) => [10, 0],
                    Param::TimeOfDay(_) => [11, 0],
                };
                body.extend_from_slice(&kind);
            }
            for one in params {
                match one {
                    Param::Null => {}
                    Param::Int(n) => body.extend_from_slice(&n.to_le_bytes()),
                    Param::Unsigned(n) => body.extend_from_slice(&n.to_le_bytes()),
                    Param::Double(n) => body.extend_from_slice(&n.to_le_bytes()),
                    // How many bytes follow, the year in two of them, the month, and the day of the month.
                    Param::Date(day) => {
                        let (year, month, date) = day.parts();
                        let year = u16::try_from(year).unwrap_or(0).to_le_bytes();
                        let [month, date] = [month, date].map(|part| u8::try_from(part).unwrap_or(0));
                        body.extend_from_slice(&[4, year[0], year[1], month, date]);
                    }
                    // How many bytes follow, a sign, the days of a length of time in four of them, the hour, the minute,
                    // the second, and the millionths of one in four.
                    Param::TimeOfDay(time) => {
                        let shown = [time.hour(), time.minute(), time.second()];
                        let [hour, minute, second] = shown.map(|part| u8::try_from(part).unwrap_or(0));
                        body.extend_from_slice(&[12, 0, 0, 0, 0, 0, hour, minute, second]);
                        let micros = u32::try_from(time.ms() % 1000 * 1000).unwrap_or(0);
                        body.extend_from_slice(&micros.to_le_bytes());
                    }
                    Param::Text(text) | Param::Decimal(text) => {
                        put_lenenc(&mut body, text.len());
                        body.extend_from_slice(text.as_bytes());
                    }
                    Param::Bytes(bytes) => {
                        put_lenenc(&mut body, bytes.len());
                        body.extend_from_slice(bytes);
                    }
                }
            }
        }
        self.command(&body)?;
        let packet = self.receive()?;
        match packet.first() {
            Some(0xff) => return Err(server_error(&packet)),
            Some(0x00) => {
                let mut reader = Reader::new(&packet[1..]);
                let affected = lenenc(&mut reader)?.unwrap_or(0);
                return Ok((Vec::new(), Vec::new(), affected));
            }
            _ => {}
        }
        let count = lenenc(&mut Reader::new(&packet))?.unwrap_or(0);
        let columns = self.columns(usize::try_from(count).map_err(|_| short())?)?;
        let mut rows = Vec::new();
        loop {
            let packet = self.receive()?;
            match packet.first() {
                Some(0xff) => return Err(server_error(&packet)),
                Some(0xfe) if packet.len() < 0xff_ffff => return Ok((columns, rows, 0)),
                _ => rows.push(binary_row(&packet, &columns)?),
            }
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        let _ = self.command(&[0x01]);
    }
}

// A row of the binary form: a bitmap of the columns that are NULL, then each other column by its type.
fn binary_row(packet: &[u8], columns: &[Column]) -> Result<Row, Failure> {
    let mut reader = Reader::new(packet);
    reader.byte().map_err(Failure::Link)?;
    let nulls = reader.take((columns.len() + 9) / 8).map_err(Failure::Link)?.to_vec();
    let mut row: Row = Vec::with_capacity(columns.len());
    for (at, column) in columns.iter().enumerate() {
        let bit = at + 2;
        let value = if nulls[bit / 8] & (1 << (bit % 8)) != 0 { Cell::Null } else { binary_cell(&mut reader, column)? };
        match row.iter_mut().find(|(held, _)| *held == column.name) {
            Some(slot) => slot.1 = value,
            None => row.push((column.name.clone(), value)),
        }
    }
    Ok(row)
}

// The parts of a day, a time, or a length of time, after how many bytes of them there are: those at the end that are
// zero are left out.
fn padded<const N: usize>(reader: &mut Reader<'_>) -> Result<[u8; N], Failure> {
    let length = usize::from(reader.byte().map_err(Failure::Link)?);
    let bytes = reader.take(length).map_err(Failure::Link)?;
    let mut out = [0u8; N];
    out.get_mut(..length).ok_or_else(short)?.copy_from_slice(bytes);
    Ok(out)
}

fn fixed<const N: usize>(reader: &mut Reader<'_>) -> Result<[u8; N], Failure> {
    let bytes = reader.take(N).map_err(Failure::Link)?;
    let mut out = [0u8; N];
    out.copy_from_slice(bytes);
    Ok(out)
}

// A column of a row, as the program reads it: a whole number, a float, a DECIMAL and a text as text, a binary column as
// bytes, a day, a time as its milliseconds, and a TIME as a time of day.
fn binary_cell(reader: &mut Reader<'_>, column: &Column) -> Result<Cell, Failure> {
    let unsigned = column.flags & 32 != 0;
    Ok(match column.kind {
        1 => {
            let [byte] = fixed::<1>(reader)?;
            Cell::Integer(if unsigned { i64::from(byte) } else { i64::from(byte.cast_signed()) })
        }
        2 | 13 => {
            let bytes = fixed::<2>(reader)?;
            Cell::Integer(if unsigned {
                i64::from(u16::from_le_bytes(bytes))
            } else {
                i64::from(i16::from_le_bytes(bytes))
            })
        }
        3 | 9 => {
            let bytes = fixed::<4>(reader)?;
            Cell::Integer(if unsigned {
                i64::from(u32::from_le_bytes(bytes))
            } else {
                i64::from(i32::from_le_bytes(bytes))
            })
        }
        8 => {
            let bytes = fixed::<8>(reader)?;
            if unsigned {
                let n = u64::from_le_bytes(bytes);
                i64::try_from(n).map_or_else(|_| Cell::Text(n.to_string()), Cell::Integer)
            } else {
                Cell::Integer(i64::from_le_bytes(bytes))
            }
        }
        4 => Cell::Float(f64::from(f32::from_le_bytes(fixed::<4>(reader)?))),
        5 => Cell::Float(f64::from_le_bytes(fixed::<8>(reader)?)),
        7 | 10 | 12 => {
            let parts: [u8; 11] = padded(reader)?;
            let [low, high, month, date, hour, minute, second, micros @ ..] = parts;
            let year = u16::from_le_bytes([low, high]);
            let text = format!("{year:04}-{month:02}-{date:02}");
            // The parts MySQL leaves out are zero, and a day whose month or date is zero is one MySQL keeps and the
            // calendar does not have.
            let day = Date::of(i64::from(year), i64::from(month), i64::from(date));
            match (column.kind, day) {
                (10, day) => day.map_or_else(|| Cell::no_day(&text), Cell::Date),
                (12, _) => Cell::no_zone(&format!("{text} {hour:02}:{minute:02}:{second:02}")),
                (_, Some(day)) => {
                    let clock = (i64::from(hour) * 60 + i64::from(minute)) * 60 + i64::from(second);
                    let millis = i64::from(u32::from_le_bytes(micros) / 1000);
                    Cell::Time((day.days() * 86_400 + clock) * 1000 + millis)
                }
                (_, None) => Cell::no_instant(&format!("{text} {hour:02}:{minute:02}:{second:02}")),
            }
        }
        11 => {
            let parts: [u8; 12] = padded(reader)?;
            let [minus, d0, d1, d2, d3, hour, minute, second, micros @ ..] = parts;
            let sign = if minus == 0 { "" } else { "-" };
            let hours = u64::from(u32::from_le_bytes([d0, d1, d2, d3])) * 24 + u64::from(hour);
            let mut text = format!("{sign}{hours:02}:{minute:02}:{second:02}");
            if let micros @ 1.. = u32::from_le_bytes(micros) {
                let _ = write!(text, ".{micros:06}");
            }
            Cell::time_of_day(&text)
        }
        _ => {
            let bytes = lenenc_bytes(reader)?.unwrap_or_default();
            if column.charset == BINARY && !matches!(column.kind, 0 | 246 | 245) {
                Cell::Bytes(bytes.to_vec())
            } else {
                Cell::Text(String::from_utf8_lossy(bytes).into_owned())
            }
        }
    })
}

// RSA with OAEP (RFC 8017), to seal a password with the public key a server sends, as `caching_sha2_password` asks
// when there is no TLS between the two. Only sealing, with a key that is public: nothing here holds a secret key.
mod rsa {
    use skelpy_core::value::unbase64;

    /// A message sealed with the key of a PEM, `-----BEGIN PUBLIC KEY-----`, with OAEP of SHA-1.
    pub fn seal(pem: &str, message: &[u8]) -> Result<Vec<u8>, String> {
        let body: String = pem.lines().filter(|line| !line.starts_with("-----")).collect();
        let der = unbase64(body.trim()).ok_or_else(|| "the server's key does not read".to_string())?;
        let (modulus, exponent) = key_of(&der).ok_or_else(|| "the server's key does not read".to_string())?;
        let size = modulus.len();
        let hash = 20;
        if message.len() + 2 * hash + 2 > size {
            return Err("the password is too long for the server's key".into());
        }
        let label = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, b"");
        let mut block = label.as_ref().to_vec();
        block.resize(size - hash - 1 - message.len() - 1, 0);
        block.push(1);
        block.extend_from_slice(message);
        let mut seed = vec![0u8; hash];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut seed)
            .map_err(|_| "the system's randomness is not there".to_string())?;
        let block_mask = mgf1(&seed, block.len());
        let masked: Vec<u8> = block.iter().zip(&block_mask).map(|(a, b)| a ^ b).collect();
        let seed_mask = mgf1(&masked, hash);
        let mut padded = vec![0u8];
        padded.extend(seed.iter().zip(&seed_mask).map(|(a, b)| a ^ b));
        padded.extend_from_slice(&masked);
        let sealed = power(&padded, &exponent, &modulus);
        let mut out = vec![0u8; size.saturating_sub(sealed.len())];
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    fn mgf1(seed: &[u8], length: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(length + 20);
        let mut counter: u32 = 0;
        while out.len() < length {
            let mut context = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
            context.update(seed);
            context.update(&counter.to_be_bytes());
            out.extend_from_slice(context.finish().as_ref());
            counter += 1;
        }
        out.truncate(length);
        out
    }

    // The modulus and the exponent of a SubjectPublicKeyInfo, or of an RSAPublicKey alone.
    fn key_of(der: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        let (outer, _) = element(der, 0x30)?;
        let (first, rest) = element(outer, 0x30).or_else(|| element(outer, 0x02).map(|_| (&[][..], outer)))?;
        let key = if first.is_empty() {
            rest
        } else {
            let (bits, _) = element(rest, 0x03)?;
            let (inner, _) = element(bits.get(1..)?, 0x30)?;
            inner
        };
        let (modulus, after) = element(key, 0x02)?;
        let (exponent, _) = element(after, 0x02)?;
        let trim = |bytes: &[u8]| bytes.iter().skip_while(|byte| **byte == 0).copied().collect::<Vec<u8>>();
        Some((trim(modulus), trim(exponent)))
    }

    // An element of DER with its tag: what it holds, and what follows it.
    fn element(der: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
        if *der.first()? != tag {
            return None;
        }
        let first = *der.get(1)?;
        let (length, start) = if first < 0x80 {
            (usize::from(first), 2)
        } else {
            let count = usize::from(first & 0x7f);
            let mut length = 0usize;
            for byte in der.get(2..2 + count)? {
                length = (length << 8) | usize::from(*byte);
            }
            (length, 2 + count)
        };
        Some((der.get(start..start + length)?, der.get(start + length..)?))
    }

    // Whole numbers of any size, as little-endian words of 32 bits.
    fn words(bytes: &[u8]) -> Vec<u32> {
        let mut out: Vec<u32> = bytes
            .rchunks(4)
            .map(|chunk| {
                let mut word = [0u8; 4];
                word[4 - chunk.len()..].copy_from_slice(chunk);
                u32::from_be_bytes(word)
            })
            .collect();
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    fn bytes_of(words: &[u32]) -> Vec<u8> {
        let mut out: Vec<u8> = words.iter().rev().flat_map(|word| word.to_be_bytes()).collect();
        let lead = out.iter().take_while(|byte| **byte == 0).count();
        out.drain(..lead);
        out
    }

    fn multiply(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = vec![0u32; a.len() + b.len()];
        for (i, x) in a.iter().enumerate() {
            let mut carry = 0u64;
            for (j, y) in b.iter().enumerate() {
                let total = u64::from(out[i + j]) + u64::from(*x) * u64::from(*y) + carry;
                out[i + j] = low(total);
                carry = total >> 32;
            }
            out[i + b.len()] = low(carry);
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    fn bits(words: &[u32]) -> usize {
        words.last().map_or(0, |top| (words.len() - 1) * 32 + (32 - top.leading_zeros() as usize))
    }

    fn bit(words: &[u32], at: usize) -> bool {
        words.get(at / 32).is_some_and(|word| word >> (at % 32) & 1 == 1)
    }

    fn at_least(a: &[u32], b: &[u32]) -> bool {
        if a.len() != b.len() {
            return a.len() > b.len();
        }
        for (x, y) in a.iter().rev().zip(b.iter().rev()) {
            if x != y {
                return x > y;
            }
        }
        true
    }

    // The low 32 bits of a word of 64.
    fn low(word: u64) -> u32 {
        u32::try_from(word & 0xffff_ffff).unwrap_or(0)
    }

    fn subtract(a: &mut Vec<u32>, b: &[u32]) {
        let mut borrow = 0u64;
        for (at, word) in a.iter_mut().enumerate() {
            let take = u64::from(b.get(at).copied().unwrap_or(0)) + borrow;
            let held = u64::from(*word);
            borrow = u64::from(held < take);
            *word = low(held + (borrow << 32) - take);
        }
        while a.last() == Some(&0) {
            a.pop();
        }
    }

    // `a` mod `m`, bit by bit.
    fn modulo(a: &[u32], m: &[u32]) -> Vec<u32> {
        let mut rest: Vec<u32> = Vec::new();
        for at in (0..bits(a)).rev() {
            // rest = rest * 2 + bit
            let mut carry = u32::from(bit(a, at));
            for word in &mut rest {
                let next = *word >> 31;
                *word = (*word << 1) | carry;
                carry = next;
            }
            if carry != 0 {
                rest.push(carry);
            }
            if at_least(&rest, m) {
                subtract(&mut rest, m);
            }
        }
        rest
    }

    // `base` to the power `exponent`, mod `modulus`, all big-endian bytes.
    pub fn power(base: &[u8], exponent: &[u8], modulus: &[u8]) -> Vec<u8> {
        let m = words(modulus);
        let e = words(exponent);
        let mut result = vec![1u32];
        let b = modulo(&words(base), &m);
        for at in (0..bits(&e)).rev() {
            result = modulo(&multiply(&result, &result), &m);
            if bit(&e, at) {
                result = modulo(&multiply(&result, &b), &m);
            }
        }
        bytes_of(&result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statement_is_put_in_mysqls_form_with_the_order_of_its_values() {
        assert_eq!(
            mysql_form("select * from t where a = $2 and b = $1 and c = '$3' and d = $2"),
            ("select * from t where a = ? and b = ? and c = '$3' and d = ?".to_string(), vec![1, 0, 1])
        );
    }

    #[test]
    fn a_power_mod_a_number_is_right() {
        assert_eq!(rsa::power(&[4], &[13], &[1, 241]), vec![1, 189]);
        assert_eq!(rsa::power(&[2], &[10], &[1, 0, 1]), vec![4, 0]);
    }
}
