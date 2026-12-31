//! A database of SQLite, a file on this machine, its engine compiled into the binary so a server needs nothing
//! installed. Most statements take a few microseconds, less than handing one to another thread costs, so a server runs
//! each inside the call first (`read_at_once`, `exec_at_once`), and one that another writer of the file holds back, or
//! that does not end in a moment, is stopped and run again off its thread, for as long as a statement may take. The
//! file is opened twice. The handle that reads is read-only, so a query that writes is
//! refused by SQLite itself; the handle that writes runs each write in a transaction with its key, and the writes a
//! server makes inside one turn in one transaction, which waits for the disk once.

use super::rows::{Cell, exact};
use super::{Fault, Written};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use skelpy_core::bounds::STATEMENT_MS;
use skelpy_core::text::own_name;
use skelpy_core::value::Value;
use skelpy_core::value::number::Number;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The table that holds the key of each write that was done, made the first time a program writes, if it is not there.
pub const DONE_TABLE: &str = "skelpy_done";

/// How long a statement may hold who asks for it: how long it waits for another writer of the file, and how long it
/// runs, after which SQLite stops it.
#[derive(Clone, Copy)]
struct Within {
    busy: Duration,
    run: Duration,
}

/// As long as a statement may take, as one of PostgreSQL may.
const WHOLE: Within = Within { busy: Duration::from_secs(5), run: Duration::from_millis(STATEMENT_MS) };

/// As long as a statement may hold a server's own thread, which every other call waits for.
const AT_ONCE: Within = Within { busy: Duration::ZERO, run: Duration::from_millis(2) };

/// The steps of SQLite's machine between two looks at the clock, a few microseconds of them.
const STEPS: i32 = 1000;

/// A connection to a file of SQLite.
pub struct Sqlite {
    path: PathBuf,
    reader: Option<Connection>,
    writer: Option<Connection>,
    table_made: bool,
    // A folder made for a test's database, removed with it.
    made: Option<PathBuf>,
}

/// A row as SQLite gives it: each column and what it holds.
pub type Row = Vec<(String, Cell)>;

// The names of SQLite's result codes, the extended ones with them, as `sqlite3.h` writes them.
const CODES: &[(i32, &str)] = &[
    (0, "SQLITE_OK"),
    (1, "SQLITE_ERROR"),
    (2, "SQLITE_INTERNAL"),
    (3, "SQLITE_PERM"),
    (4, "SQLITE_ABORT"),
    (5, "SQLITE_BUSY"),
    (6, "SQLITE_LOCKED"),
    (7, "SQLITE_NOMEM"),
    (8, "SQLITE_READONLY"),
    (9, "SQLITE_INTERRUPT"),
    (10, "SQLITE_IOERR"),
    (11, "SQLITE_CORRUPT"),
    (12, "SQLITE_NOTFOUND"),
    (13, "SQLITE_FULL"),
    (14, "SQLITE_CANTOPEN"),
    (15, "SQLITE_PROTOCOL"),
    (16, "SQLITE_EMPTY"),
    (17, "SQLITE_SCHEMA"),
    (18, "SQLITE_TOOBIG"),
    (19, "SQLITE_CONSTRAINT"),
    (20, "SQLITE_MISMATCH"),
    (21, "SQLITE_MISUSE"),
    (22, "SQLITE_NOLFS"),
    (23, "SQLITE_AUTH"),
    (24, "SQLITE_FORMAT"),
    (25, "SQLITE_RANGE"),
    (26, "SQLITE_NOTADB"),
    (27, "SQLITE_NOTICE"),
    (28, "SQLITE_WARNING"),
    (100, "SQLITE_ROW"),
    (101, "SQLITE_DONE"),
    (256, "SQLITE_OK_LOAD_PERMANENTLY"),
    (257, "SQLITE_ERROR_MISSING_COLLSEQ"),
    (261, "SQLITE_BUSY_RECOVERY"),
    (262, "SQLITE_LOCKED_SHAREDCACHE"),
    (264, "SQLITE_READONLY_RECOVERY"),
    (266, "SQLITE_IOERR_READ"),
    (267, "SQLITE_CORRUPT_VTAB"),
    (270, "SQLITE_CANTOPEN_NOTEMPDIR"),
    (275, "SQLITE_CONSTRAINT_CHECK"),
    (279, "SQLITE_AUTH_USER"),
    (283, "SQLITE_NOTICE_RECOVER_WAL"),
    (284, "SQLITE_WARNING_AUTOINDEX"),
    (512, "SQLITE_OK_SYMLINK"),
    (513, "SQLITE_ERROR_RETRY"),
    (516, "SQLITE_ABORT_ROLLBACK"),
    (517, "SQLITE_BUSY_SNAPSHOT"),
    (518, "SQLITE_LOCKED_VTAB"),
    (520, "SQLITE_READONLY_CANTLOCK"),
    (522, "SQLITE_IOERR_SHORT_READ"),
    (523, "SQLITE_CORRUPT_SEQUENCE"),
    (526, "SQLITE_CANTOPEN_ISDIR"),
    (531, "SQLITE_CONSTRAINT_COMMITHOOK"),
    (539, "SQLITE_NOTICE_RECOVER_ROLLBACK"),
    (769, "SQLITE_ERROR_SNAPSHOT"),
    (773, "SQLITE_BUSY_TIMEOUT"),
    (776, "SQLITE_READONLY_ROLLBACK"),
    (778, "SQLITE_IOERR_WRITE"),
    (779, "SQLITE_CORRUPT_INDEX"),
    (782, "SQLITE_CANTOPEN_FULLPATH"),
    (787, "SQLITE_CONSTRAINT_FOREIGNKEY"),
    (795, "SQLITE_NOTICE_RBU"),
    (1032, "SQLITE_READONLY_DBMOVED"),
    (1034, "SQLITE_IOERR_FSYNC"),
    (1038, "SQLITE_CANTOPEN_CONVPATH"),
    (1043, "SQLITE_CONSTRAINT_FUNCTION"),
    (1288, "SQLITE_READONLY_CANTINIT"),
    (1290, "SQLITE_IOERR_DIR_FSYNC"),
    (1294, "SQLITE_CANTOPEN_DIRTYWAL"),
    (1299, "SQLITE_CONSTRAINT_NOTNULL"),
    (1544, "SQLITE_READONLY_DIRECTORY"),
    (1546, "SQLITE_IOERR_TRUNCATE"),
    (1550, "SQLITE_CANTOPEN_SYMLINK"),
    (1555, "SQLITE_CONSTRAINT_PRIMARYKEY"),
    (1802, "SQLITE_IOERR_FSTAT"),
    (1811, "SQLITE_CONSTRAINT_TRIGGER"),
    (2058, "SQLITE_IOERR_UNLOCK"),
    (2067, "SQLITE_CONSTRAINT_UNIQUE"),
    (2314, "SQLITE_IOERR_RDLOCK"),
    (2323, "SQLITE_CONSTRAINT_VTAB"),
    (2570, "SQLITE_IOERR_DELETE"),
    (2579, "SQLITE_CONSTRAINT_ROWID"),
    (2826, "SQLITE_IOERR_BLOCKED"),
    (2835, "SQLITE_CONSTRAINT_PINNED"),
    (3082, "SQLITE_IOERR_NOMEM"),
    (3091, "SQLITE_CONSTRAINT_DATATYPE"),
    (3338, "SQLITE_IOERR_ACCESS"),
    (3594, "SQLITE_IOERR_CHECKRESERVEDLOCK"),
    (3850, "SQLITE_IOERR_LOCK"),
    (4106, "SQLITE_IOERR_CLOSE"),
    (4362, "SQLITE_IOERR_DIR_CLOSE"),
    (4618, "SQLITE_IOERR_SHMOPEN"),
    (4874, "SQLITE_IOERR_SHMSIZE"),
    (5130, "SQLITE_IOERR_SHMLOCK"),
    (5386, "SQLITE_IOERR_SHMMAP"),
    (5642, "SQLITE_IOERR_SEEK"),
    (5898, "SQLITE_IOERR_DELETE_NOENT"),
    (6154, "SQLITE_IOERR_MMAP"),
    (6410, "SQLITE_IOERR_GETTEMPPATH"),
    (6666, "SQLITE_IOERR_CONVPATH"),
    (6922, "SQLITE_IOERR_VNODE"),
    (7178, "SQLITE_IOERR_AUTH"),
    (7434, "SQLITE_IOERR_BEGIN_ATOMIC"),
    (7690, "SQLITE_IOERR_COMMIT_ATOMIC"),
    (7946, "SQLITE_IOERR_ROLLBACK_ATOMIC"),
    (8202, "SQLITE_IOERR_DATA"),
    (8458, "SQLITE_IOERR_CORRUPTFS"),
    (8714, "SQLITE_IOERR_IN_PAGE"),
];

// The name of a code, extended when SQLite says which.
fn code_name(code: i32) -> Option<&'static str> {
    CODES
        .iter()
        .find(|(held, _)| *held == code)
        .or_else(|| CODES.iter().find(|(held, _)| *held == code & 0xff))
        .map(|(_, name)| *name)
}

// What SQLite said of a statement, and the name of its code.
fn said(err: &rusqlite::Error) -> (String, Option<&'static str>) {
    match err {
        rusqlite::Error::SqliteFailure(failure, message) => {
            (message.clone().unwrap_or_else(|| failure.to_string()), code_name(failure.extended_code.get()))
        }
        // What SQLite said of a statement it could not read, without the statement and the place, as SQLite says it.
        rusqlite::Error::SqlInputError { error, msg, .. } => (msg.clone(), code_name(error.extended_code.get())),
        other => (other.to_string(), None),
    }
}

/// Why a statement did not run: what SQLite said, and the name of its code when it has one.
struct Refused {
    message: String,
    code: Option<&'static str>,
}

impl From<rusqlite::Error> for Refused {
    fn from(err: rusqlite::Error) -> Refused {
        let (message, code) = said(&err);
        if code == Some("SQLITE_INTERRUPT") {
            let seconds = WHOLE.run.as_secs();
            return Refused { message: format!("the statement ran for more than {seconds} s, and was stopped"), code };
        }
        Refused { message, code }
    }
}

impl Refused {
    fn is(&self, words: &[&str]) -> bool {
        let code = self.code.and_then(|code| code.strip_prefix("SQLITE_"));
        code.is_some_and(|code| words.iter().any(|word| code.starts_with(word)))
    }

    // Whether the same statement may run when it is given longer: another writer holds the file, or it was stopped.
    fn needs_longer(&self) -> bool {
        self.is(&["BUSY", "LOCKED", "INTERRUPT"])
    }

    // What the server's log says of a statement, and whether the same statement may succeed later: another writer holds the
    // file, the statement was stopped, the disk failed or is full, the file could not be opened, or it is read-only for
    // now. Any other error is the statement's own.
    fn fault(self) -> Fault {
        let again = self.needs_longer() || self.is(&["IOERR", "FULL", "CANTOPEN", "READONLY", "PROTOCOL"]);
        match self.code {
            Some(code) => Fault::of(format!("{} ({code})", self.message), again),
            None => Fault::of(self.message, again),
        }
    }
}

/// A parameter as SQLite takes it: a number, a text, a truth, cents, a time and a length of time as their
/// milliseconds, a day as its text, an `Id` as its 16 bytes, bytes, a tag by its name, or NULL.
///
/// # Errors
/// A value that is no parameter of a query, a list or a record.
pub fn param(value: &Value) -> Result<rusqlite::types::Value, String> {
    use rusqlite::types::Value as Sql;
    Ok(match value {
        Value::Int(n) | Value::Time(n) | Value::Duration(n) => Sql::Integer(*n),
        Value::Float(n) => Sql::Real(n.get()),
        // SQLite has whole numbers of 64 bits and doubles: an exact number it does not hold is its digits.
        Value::Fixed(n) => match Number::Int.convert(value) {
            Some(Value::Int(n)) => Sql::Integer(n),
            _ => Sql::Text(n.show()),
        },
        Value::Decimal(n) => Sql::Text(n.show()),
        Value::Text(text) => Sql::Text(text.to_string()),
        Value::Bool(truth) => Sql::Integer(i64::from(*truth)),
        Value::Money { amount, .. } => Sql::Integer(*amount),
        Value::Id(bytes) => Sql::Blob(bytes.to_vec()),
        Value::Bytes(bytes) => Sql::Blob(bytes.to_vec()),
        Value::Date(_) | Value::TimeOfDay(_) | Value::Zone(_) => Sql::Text(value.show()),
        Value::Tag(name) => Sql::Text(own_name(name).to_string()),
        Value::None => Sql::Null,
        Value::Some(inner) => param(inner)?,
        other => return Err(format!("a {} is not a parameter of a query", super::rows::value_kind(other))),
    })
}

fn params(values: &[Value]) -> Result<Vec<rusqlite::types::Value>, String> {
    values.iter().map(param).collect()
}

// The values given by their digits that a column of numbers would change: SQLite takes such a text for a number there,
// an integer where 64 bits hold it, and a float where they do not.
fn changed_by_a_float(values: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for value in values {
        let mut value = value;
        while let Value::Some(held) = value {
            value = held;
        }
        let digits = match value {
            Value::Fixed(n) => n.show(),
            Value::Decimal(n) => n.show(),
            _ => continue,
        };
        let kept = Number::Int.parse(&digits).is_some()
            || digits.parse().ok().and_then(exact).is_some_and(|shown| shown == digits);
        if !kept {
            out.push(digits);
        }
    }
    out
}

// What refuses a write that would keep one of these numbers as a float, which changes it: two triggers of this
// connection on each table with a column that makes one, which look at each row as it is written, by whatever statement
// or trigger wrote it. They are made in the transaction of the write and dropped in it, and only a write of such a
// number makes them.
fn guards(tx: &Connection, digits: &[String]) -> Result<Vec<String>, rusqlite::Error> {
    let named = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
    let columns: Vec<(String, String, Option<String>)> = tx
        .prepare_cached(
            "select t.name, c.name, c.type from pragma_table_list as t, pragma_table_xinfo(t.name) as c where t.schema = 'main' and t.type = 'table' and t.name not like 'sqlite\\_%' escape '\\' order by t.name, c.cid",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut made = Vec::new();
    for table in columns.chunk_by(|a, b| a.0 == b.0) {
        let mut body = String::new();
        for (table, column, type_) in table {
            if !matches!(affinity(&type_.as_deref().unwrap_or("").to_uppercase()), "bigint" | "numeric") {
                continue;
            }
            let held = format!("new.{}", named(column));
            for number in digits {
                let why = format!(
                    "{column} of {table} would keep {number} as a float, which changes it; keep it in a text column"
                )
                .replace('\'', "''");
                let _ = write!(
                    body,
                    "select raise(abort, '{why}') where typeof({held}) = 'real' and {held} = cast('{number}' as real); "
                );
            }
        }
        let [(name, _, _), ..] = table else { continue };
        if body.is_empty() {
            continue;
        }
        for event in ["insert", "update"] {
            let trigger = format!("temp.skelpy_exact_{}", made.len());
            tx.execute_batch(&format!(
                "create trigger {trigger} after {event} on main.{} begin {body}end",
                named(name)
            ))?;
            made.push(trigger);
        }
    }
    Ok(made)
}

// A statement without the `;` it may end with.
fn plain(sql: &str) -> &str {
    let text = sql.trim();
    text.strip_suffix(';').map_or(text, str::trim_end)
}

// What a column holds, as the program reads it.
fn cell(value: ValueRef<'_>) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(n) => Cell::Integer(n),
        ValueRef::Real(n) => Cell::Float(n),
        // A text of SQLite may be any bytes: those that write no text are bytes.
        ValueRef::Text(text) => {
            std::str::from_utf8(text).map_or_else(|_| Cell::Bytes(text.to_vec()), |text| Cell::Text(text.to_string()))
        }
        ValueRef::Blob(bytes) => Cell::Bytes(bytes.to_vec()),
    }
}

impl Sqlite {
    /// A connection to a file, opened when it is first asked.
    #[must_use]
    pub fn new(path: &Path) -> Sqlite {
        Sqlite { path: path.to_path_buf(), reader: None, writer: None, table_made: false, made: None }
    }

    /// A database of SQLite for one test: a file of its own in a new folder, made by the statements the test gives,
    /// and removed when the test ends. It is a file and not one in memory, since it is opened twice.
    ///
    /// # Errors
    /// A statement SQLite refuses, or a folder that could not be made.
    pub fn for_test(sql: &str) -> Result<Sqlite, String> {
        let dir = std::env::temp_dir().join(format!("skelpy-test-db-{}", crate::world::random_word()));
        std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
        let path = dir.join("test.db");
        let made = Connection::open(&path).and_then(|db| db.execute_batch(sql));
        if let Err(err) = made {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(said(&err).0);
        }
        let mut db = Sqlite::new(&path);
        db.made = Some(dir);
        Ok(db)
    }

    // A file that is not there is not made: a program connects to a database that is, and its tables are its owner's.
    fn open(&self, read_only: bool) -> Result<Connection, rusqlite::Error> {
        let flags = if read_only { OpenFlags::SQLITE_OPEN_READ_ONLY } else { OpenFlags::SQLITE_OPEN_READ_WRITE };
        Connection::open_with_flags(&self.path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)
    }

    /// The rows of a query, at most one more than `limit`, so a query that gives too many is known.
    ///
    /// # Errors
    /// What SQLite says of the query, or of a parameter it cannot take.
    pub fn read(&mut self, sql: &str, values: &[Value], limit: usize) -> Result<Vec<Row>, Fault> {
        self.read_within(WHOLE, sql, values, limit).map_err(Refused::fault)
    }

    /// The rows of a query, as `read` gives them, when it ends in a moment: none when it does not, or when another
    /// writer holds the file, and it is then asked with `read`, off the thread the calls run on.
    pub fn read_at_once(&mut self, sql: &str, values: &[Value], limit: usize) -> Option<Result<Vec<Row>, Fault>> {
        match self.read_within(AT_ONCE, sql, values, limit) {
            Err(refused) if refused.needs_longer() => None,
            ran => Some(ran.map_err(Refused::fault)),
        }
    }

    fn read_within(&mut self, within: Within, sql: &str, values: &[Value], limit: usize) -> Result<Vec<Row>, Refused> {
        let bound = params(values).map_err(|message| Refused { message, code: None })?;
        if self.reader.is_none() {
            self.reader = Some(self.open(true)?);
        }
        let (db, _) = held_within(self.reader.as_mut(), within)?;
        let text = format!("select * from ({}) limit {}", plain(sql), limit + 1);
        let run = || -> Result<Vec<Row>, rusqlite::Error> {
            let mut statement = db.prepare_cached(&text)?;
            let names: Vec<String> = statement.column_names().map(str::to_string).collect();
            let mut rows = statement.query(rusqlite::params_from_iter(bound.iter()))?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                let mut cells = Vec::with_capacity(names.len());
                for (at, name) in names.iter().enumerate() {
                    cells.push((name.clone(), cell(row.get_ref(at)?)));
                }
                out.push(cells);
            }
            Ok(out)
        };
        Ok(run()?)
    }

    /// A write, once by its key: the statement and the key go into one transaction of the database, so a key already
    /// there is not run again.
    ///
    /// # Errors
    /// Why the write failed, and whether trying it again may help.
    pub fn exec(&mut self, sql: &str, values: &[Value], key: &str, hash: &str) -> Result<Written, Fault> {
        let write = Write { sql, values, key, hash };
        let run = |(db, _): (&mut Connection, Moment)| -> Result<Written, Refused> {
            // `immediate` takes the lock of the file when it begins, so two writers never both find a key missing.
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let written = write.run(&tx, now())?;
            tx.commit()?;
            Ok(written)
        };
        self.writer_within(WHOLE).and_then(run).map_err(Refused::fault)
    }

    /// Writes made as `exec` makes one, when each ends in a moment: all in one transaction of the file, which is so
    /// made durable once for all of them, and each under a savepoint of its own, so one the database refuses takes
    /// nothing of the others with it. What each came to, in their order, for as many as were made: those that begin
    /// within the moment one may take, so the thread is held for two moments and one wait for the disk at most,
    /// however many they are; and they stop at the first that does not end in a moment, of which nothing is done. None
    /// is made when another writer holds the file, or when the file did not keep them. What was not made is made with
    /// `exec`, off the thread the calls run on.
    ///
    /// With them, how long the file would have held the thread for the longest of them alone, which is what the next
    /// one made here is expected to take: the transaction and its wait for the disk, without the other writes.
    pub fn exec_at_once(&mut self, writes: &[Write<'_>]) -> (Vec<Result<Written, Fault>>, Duration) {
        let mut writes = writes;
        while !writes.is_empty() {
            match self.writer_within(AT_ONCE).and_then(|held| together(held, writes)) {
                Ok(Together::Made(made, alone)) => return (made, alone),
                // Those before the write the transaction went with are made again without it: each ended in a moment
                // once.
                Ok(Together::Undone(before)) => writes = &writes[..before],
                Err(_) => break,
            }
        }
        (Vec::new(), Duration::ZERO)
    }

    // The handle that writes, opened when it is first asked, whose next statements hold who asks no longer than they
    // may. The table of keys is made by the first write that gets the file; one that found it busy leaves it to the next.
    fn writer_within(&mut self, within: Within) -> Result<(&mut Connection, Moment), Refused> {
        if self.writer.is_none() {
            self.writer = Some(self.open(false)?);
        }
        let made = self.table_made;
        let (db, moment) = held_within(self.writer.as_mut(), within)?;
        if !made {
            db.execute_batch(&format!(
                "create table if not exists {DONE_TABLE} (key text primary key, hash text not null, done_at integer not null)"
            ))?;
            self.table_made = true;
        }
        Ok((db, moment))
    }
}

// What a transaction of several writes came to.
enum Together {
    // What each of those made came to, and how long the transaction took without all of them but the longest: all of
    // them, or those that began within a moment and came before the first that did not end in one.
    Made(Vec<Result<Written, Fault>>, Duration),
    // None: SQLite undid the whole transaction with the write at this place, which it does with one it stops while it
    // writes, and with one the disk fails.
    Undone(usize),
}

// The writes in one transaction of the handle that writes, each under a savepoint of its own.
fn together((db, moment): (&mut Connection, Moment), writes: &[Write<'_>]) -> Result<Together, Refused> {
    let began = Instant::now();
    let mut tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (mut made, now) = (Vec::with_capacity(writes.len()), now());
    let (mut all, mut longest) = (Duration::ZERO, Duration::ZERO);
    for write in writes {
        // The first is made whatever came before it, and another only while the moment one may take has not passed.
        let from = began.elapsed();
        if !made.is_empty() && from >= AT_ONCE.run {
            break;
        }
        // Each has its own moment to run in.
        moment.store(true, Ordering::Relaxed);
        let point = tx.savepoint()?;
        match write.run(&point, now) {
            Ok(written) => {
                point.commit()?;
                made.push(Ok(written));
            }
            Err(_) if point.is_autocommit() => return Ok(Together::Undone(made.len())),
            // One stopped while it only read is stopped alone.
            Err(refused) if refused.needs_longer() => break,
            // What the write did goes with its savepoint.
            Err(refused) => made.push(Err(refused.fault())),
        }
        let took = began.elapsed().saturating_sub(from);
        all += took;
        longest = longest.max(took);
    }
    tx.commit()?;
    Ok(Together::Made(made, began.elapsed().saturating_sub(all) + longest))
}

/// A write: its statement and its values, and the key it is done once by, with the hash of what it writes.
pub struct Write<'w> {
    /// The statement.
    pub sql: &'w str,
    /// Its values.
    pub values: &'w [Value],
    /// The key it is done once by.
    pub key: &'w str,
    /// What says whether a write under the key is the same one.
    pub hash: &'w str,
}

impl Write<'_> {
    // The write made in a transaction that is open: its key goes in with it, and one whose key is there is not run again.
    fn run(&self, db: &Connection, now: i64) -> Result<Written, Refused> {
        let bound = params(self.values).map_err(|message| Refused { message, code: None })?;
        let wide = changed_by_a_float(self.values);
        let inserted = db
            .prepare_cached(&format!(
                "insert into {DONE_TABLE} (key, hash, done_at) values (?1, ?2, ?3) on conflict (key) do nothing"
            ))?
            .execute(rusqlite::params![self.key, self.hash, now])?;
        if inserted == 0 {
            let known: Option<String> = db
                .prepare_cached(&format!("select hash from {DONE_TABLE} where key = ?1"))?
                .query_row(rusqlite::params![self.key], |row| row.get(0))
                .ok();
            return Ok(if known.as_deref() == Some(self.hash) { Written::Done } else { Written::Conflict });
        }
        let guards = if wide.is_empty() { Vec::new() } else { guards(db, &wide)? };
        db.prepare_cached(plain(self.sql))?.execute(rusqlite::params_from_iter(bound.iter()))?;
        for guard in guards {
            db.execute_batch(&format!("drop trigger {guard}"))?;
        }
        Ok(Written::Done)
    }
}

// The time a write is done at, in milliseconds.
fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

// What says that the time the statements of a connection may run begins again, with the next of them.
type Moment = Arc<AtomicBool>;

// A connection whose next statements hold who asks no longer than they may, from now, or from when its moment is said
// to begin again.
fn held_within(slot: Option<&mut Connection>, within: Within) -> Result<(&mut Connection, Moment), Refused> {
    let db = slot.ok_or_else(|| Refused { message: "the database is not open".into(), code: None })?;
    db.busy_timeout(within.busy)?;
    // The clock starts at the first look at it, once the statement runs: what it waited for the file is not of its time.
    let mut began: Option<Instant> = None;
    let moment = Moment::default();
    let again = moment.clone();
    let over = move || {
        if again.swap(false, Ordering::Relaxed) {
            began = None;
        }
        began.get_or_insert_with(Instant::now).elapsed() >= within.run
    };
    db.progress_handler(STEPS, Some(over))?;
    Ok((db, moment))
}

impl Drop for Sqlite {
    fn drop(&mut self) {
        self.reader = None;
        self.writer = None;
        if let Some(dir) = &self.made {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

// The kinds of SQLite, said with the names `skelpy check --db` knows. A column declared with no type, or computed, has
// none, and is left to the row check. A day, a time, and bytes have names of theirs, though SQLite gives a column of
// such a name the affinity of a number.
fn kind_of(declared: Option<&str>) -> String {
    let type_ = declared.unwrap_or("").to_uppercase();
    let kind = if type_.contains("INT") {
        "bigint"
    } else if type_.contains("BOOL") {
        "boolean"
    } else if type_.contains("UUID") {
        "uuid"
    } else if type_.contains("BINARY") {
        "bytea"
    } else if type_.contains("TIMESTAMP") || type_.contains("DATETIME") {
        "timestamp"
    } else if type_.contains("DATE") {
        "date"
    } else if type_ == "TIME" {
        "time"
    } else {
        affinity(&type_)
    };
    kind.to_string()
}

// What SQLite makes of a value in a column declared with a type, in capitals, by the rules of its affinities, said with
// the same names.
fn affinity(type_: &str) -> &'static str {
    if type_.is_empty() {
        ""
    } else if type_.contains("INT") {
        "bigint"
    } else if type_.contains("CHAR") || type_.contains("CLOB") || type_.contains("TEXT") {
        "text"
    } else if type_.contains("BLOB") {
        "bytea"
    } else if type_.contains("REAL") || type_.contains("FLOA") || type_.contains("DOUB") {
        "double precision"
    } else {
        "numeric"
    }
}

impl Sqlite {
    /// A statement analyzed and not run, for `skelpy check --db`: preparing it analyzes it and runs nothing, and a
    /// query is prepared as it is read, inside its limit.
    ///
    /// # Errors
    /// What SQLite says of a statement it cannot analyze, with its code.
    pub fn describe(&mut self, sql: &str, write: bool) -> Result<super::check::Description, String> {
        if self.reader.is_none() {
            self.reader = Some(self.open(true).map_err(|err| said(&err).0)?);
        }
        let db = self.reader.as_ref().ok_or_else(|| "the database is not open".to_string())?;
        let text = if write { plain(sql).to_string() } else { format!("select * from ({}) limit 1", plain(sql)) };
        let statement = db.prepare(&text).map_err(|err| {
            let (message, _) = said(&err);
            match &err {
                rusqlite::Error::SqliteFailure(failure, _) | rusqlite::Error::SqlInputError { error: failure, .. } => {
                    format!("{message} ({})", failure.extended_code)
                }
                _ => message,
            }
        })?;
        let columns = if write {
            Vec::new()
        } else {
            statement
                .columns()
                .map(|column| super::check::Column {
                    name: column.name().to_string(),
                    type_: kind_of(column.decl_type()),
                    nullable: None,
                    labels: None,
                })
                .collect()
        };
        Ok(super::check::Description {
            params: vec![String::new(); statement.parameter_count()],
            columns,
            enums: Vec::new(),
            dialect: super::check::Dialect::Sqlite,
        })
    }
}
