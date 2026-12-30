//! The systems a program reaches (docs/design/databases.md, docs/design/outside.md): its databases, and the models and
//! services it sends to. A test reaches none of them: a database of SQL is the one it gives, and a model or a service
//! answers what it says (`stand_in`); and `connect("memory://shop")`, `model("memory://...")`, and
//! `http("memory://...")` are stand-ins wherever the program runs, which answer at once.

pub mod check;
pub mod http;
pub mod memory;
pub mod mysql;
pub mod postgres;
pub mod rows;
pub mod sqlite;
pub mod stand_in;
pub mod tls;
pub mod wire;
pub mod words;

use skelpy_core::eval::Stop;
use skelpy_core::value::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What asking another system the same again later would do, when it did not do what it was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    /// It may be done then, and nothing twice.
    Helps,
    /// It would fail as it did.
    Fails,
    /// It may do twice what it was asked: what was posted may have been done.
    Repeats,
}

/// Why another system did not do what it was asked: what the server's log says of it, and whether it may be asked the
/// same later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// What the server's log says.
    pub why: String,
    /// What asking the same later would do.
    pub again: Again,
}

impl Fault {
    /// One that lasts for now when `helps`, and else for good.
    pub fn of(why: impl Into<String>, helps: bool) -> Fault {
        Fault { why: why.into(), again: if helps { Again::Helps } else { Again::Fails } }
    }

    /// One that lasts for now: the same may be asked later.
    pub fn for_now(why: impl Into<String>) -> Fault {
        Fault { why: why.into(), again: Again::Helps }
    }

    /// One that lasts: the same asked later gives the same.
    pub fn for_good(why: impl Into<String>) -> Fault {
        Fault { why: why.into(), again: Again::Fails }
    }
}

/// What a call asks of a model or a service: a model a prompt, a path of a service read, sent a value as JSON, or a
/// person deleted.
#[derive(Clone, Debug)]
pub enum Asked {
    /// A model asked a prompt.
    Ask(String),
    /// A path read.
    Get(String),
    /// A path sent a value, as its line of JSON, with the key the service knows it by when it comes again, empty when its
    /// secret names none.
    Post(String, String, String),
    /// What a path holds of a person deleted, as `forget` asks a service.
    Delete(String),
}

impl Asked {
    /// What a call run again knows the answer by, of one system: what it asks of it, and how.
    #[must_use]
    pub fn known_by(&self) -> String {
        match self {
            Asked::Ask(prompt) => format!("ask {prompt}"),
            Asked::Get(path) => format!("get {path}"),
            Asked::Post(path, body, _) => format!("post {path}\0{body}"),
            Asked::Delete(path) => format!("delete {path}"),
        }
    }
}

/// The databases of the stand-in and the writes each took, by their keys: what is outside the program and not in a
/// log, which a world started again, or another node of a test on many nodes, reaches as the one before did.
#[derive(Default)]
pub struct Databases {
    tables: HashMap<String, memory::Database>,
    done: HashMap<String, HashMap<String, String>>,
    /// The connection of each database that is not the stand-in, by the name of its secret, made when it is first
    /// asked, or given by a test.
    pub links: HashMap<String, Link>,
    /// Whether they are a test's, which reaches those it gives and no other.
    pub(crate) of_a_test: bool,
}

/// A connection to a database that is not the stand-in: a file of SQLite, or a server of PostgreSQL.
pub enum Link {
    /// A file of SQLite.
    Sqlite(sqlite::Sqlite),
    /// A server of PostgreSQL.
    Postgres(postgres::Postgres),
    /// A server of MySQL.
    Mysql(mysql::Mysql),
}

impl Link {
    /// The connection to the database of a secret at an address, a file of SQLite in a folder.
    ///
    /// # Errors
    /// An address that does not read, or of a database this build does not reach yet.
    pub fn open(
        secret: &skelpy_core::syntax::ast::Secret,
        address: &str,
        folder: &std::path::Path,
    ) -> Result<Link, String> {
        use skelpy_core::syntax::ast::Source;
        match secret.source {
            Source::Sqlite => Ok(Link::Sqlite(sqlite::Sqlite::new(&folder.join(address)))),
            Source::Postgres => Ok(Link::Postgres(postgres::Postgres::new(address)?)),
            Source::Mysql => Ok(Link::Mysql(mysql::Mysql::new(address)?)),
            _ => Err(format!("{} is not a connection of this program", secret.name)),
        }
    }

    /// A statement analyzed and not run, for `skelpy check --db`.
    ///
    /// # Errors
    /// What the database said of the statement, or why it could not be reached.
    pub fn describe(&mut self, sql: &str, write: bool) -> Result<check::Description, String> {
        match self {
            Link::Sqlite(db) => db.describe(sql, write),
            Link::Postgres(db) => db.describe(sql, write),
            Link::Mysql(db) => db.describe(sql, write),
        }
    }

    /// The rows of a query, at most one more than `limit`.
    ///
    /// # Errors
    /// What the database said of the query, or why it could not be reached.
    pub fn read(&mut self, sql: &str, params: &[Value], limit: usize) -> Result<Vec<Vec<(String, rows::Cell)>>, Fault> {
        match self {
            Link::Sqlite(db) => db.read(sql, params, limit),
            Link::Postgres(db) => db.read(sql, params, limit).map_err(|failure| failure.fault()),
            Link::Mysql(db) => db.read(sql, params, limit).map_err(|failure| failure.fault()),
        }
    }

    /// A write, once by its key.
    ///
    /// # Errors
    /// Why the write failed, and whether trying it again may help.
    pub fn exec(&mut self, sql: &str, params: &[Value], key: &str, hash: &str) -> Result<Written, Fault> {
        match self {
            Link::Sqlite(db) => db.exec(sql, params, key, hash),
            Link::Postgres(db) => db.exec(sql, params, key, hash),
            Link::Mysql(db) => db.exec(sql, params, key, hash),
        }
    }

    /// How the database's columns are told apart where it has fewer kinds than the language.
    #[must_use]
    pub fn cells(&self) -> rows::Cells {
        rows::Cells { bool_from_int: matches!(self, Link::Sqlite(_) | Link::Mysql(_)) }
    }
}

/// What a write to a database came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// It ran now, or ran before with the same statement and values.
    Done,
    /// Its key ran before with another statement or other values.
    Conflict,
}

impl Databases {
    /// The connection of a database that is not the stand-in: one a test gave, or the program's own, made when it is
    /// first asked, from the address its secret's material gives, a file of SQLite beside the program's data.
    ///
    /// # Errors
    /// An address that is not set, that does not read, or of a database this build does not reach yet.
    pub fn link(
        &mut self,
        name: &str,
        secret: &skelpy_core::syntax::ast::Secret,
        address: &str,
        data_dir: &std::path::Path,
    ) -> Result<&mut Link, String> {
        if !self.links.contains_key(name) {
            if self.of_a_test {
                return Err(format!("the test gives it no database: database {name} \"create table ...\""));
            }
            if address.is_empty() {
                return Err(format!("{} is not set, so the database is not reached", secret.env));
            }
            self.links.insert(name.to_string(), Link::open(secret, address, data_dir)?);
        }
        self.links.get_mut(name).ok_or_else(|| "the database is not open".to_string())
    }

    /// A query of a database of the stand-in, which reads.
    ///
    /// # Errors
    /// What the stand-in says of a statement it does not run.
    pub fn query(&mut self, db: &str, sql: &str, params: &[Value]) -> Result<Value, String> {
        memory::run_query(self.tables.entry(db.to_string()).or_default(), sql, params, false)
    }

    /// A write of the stand-in, as a database writes: once by its key, with the key in the same step as the statement.
    ///
    /// # Errors
    /// What the stand-in says of a statement it does not run.
    pub fn write(&mut self, db: &str, sql: &str, params: &[Value], key: &str, hash: &str) -> Result<Written, String> {
        if let Some(known) = self.done.get(db).and_then(|done| done.get(key)) {
            return Ok(if known == hash { Written::Done } else { Written::Conflict });
        }
        memory::run_query(self.tables.entry(db.to_string()).or_default(), sql, params, true)?;
        self.done.entry(db.to_string()).or_default().insert(key.to_string(), hash.to_string());
        Ok(Written::Done)
    }
}

/// As many connections to one database as a server holds at once, for the reads and the writes it does off the world.
pub const POOL: usize = 10;

/// The writes a server sent off the world, by their tickets and by their keys, so a write in flight is known as one at
/// once, and its message is left in the outbox untouched until it is answered; and how many each database has.
#[derive(Default)]
pub(crate) struct Flying {
    by_ticket: HashMap<u64, (String, String)>,
    keys: std::collections::HashSet<String>,
    to: HashMap<String, usize>,
}

impl Flying {
    /// A write sent to a database, by its ticket and its key.
    pub(crate) fn send(&mut self, ticket: u64, db: &str, key: &str) {
        self.by_ticket.insert(ticket, (db.to_string(), key.to_string()));
        self.keys.insert(key.to_string());
        *self.to.entry(db.to_string()).or_default() += 1;
    }

    /// The key of a write answered, which is in flight no more.
    pub(crate) fn answered(&mut self, ticket: u64) -> Option<String> {
        let (db, key) = self.by_ticket.remove(&ticket)?;
        self.keys.remove(&key);
        if let Some(count) = self.to.get_mut(&db) {
            *count -= 1;
        }
        Some(key)
    }

    /// The database and the key of a write in flight, by its ticket.
    pub(crate) fn of(&self, ticket: u64) -> Option<(&str, &str)> {
        self.by_ticket.get(&ticket).map(|(db, key)| (db.as_str(), key.as_str()))
    }

    /// Whether the write of a key is in flight.
    pub(crate) fn holds(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    /// How many writes are in flight to a database.
    pub(crate) fn to(&self, db: &str) -> usize {
        self.to.get(db).copied().unwrap_or(0)
    }
}

/// The longest a write of a file of SQLite may have taken last for the next to be made inside the turn: past it the
/// disk is slow, or the writes are heavy, and each is made off the world until one is quick again.
const QUICK_WRITE: Duration = Duration::from_millis(3);

/// The connections a server holds to each database for what it does off the world: each taken by one read or write at a
/// time, made when none is free and fewer than `POOL` are open, and waited for when as many are; one that failed is
/// closed, and the next is made anew.
#[derive(Default)]
pub struct Pools {
    held: Mutex<HashMap<String, Pool>>,
    freed: std::sync::Condvar,
    // How long the last write of each file of SQLite took, wherever it was made.
    wrote: Mutex<HashMap<String, Duration>>,
}

#[derive(Default)]
struct Pool {
    idle: Vec<Link>,
    open: usize,
}

impl Pools {
    /// Whether the next write of a file of SQLite is made inside the turn.
    pub(crate) fn quick(&self, name: &str) -> bool {
        let wrote = self.wrote.lock().unwrap_or_else(PoisonError::into_inner);
        wrote.get(name).is_none_or(|took| *took <= QUICK_WRITE)
    }

    /// How long a write of a file of SQLite took.
    pub(crate) fn wrote(&self, name: &str, took: Duration) {
        self.wrote.lock().unwrap_or_else(PoisonError::into_inner).insert(name.to_string(), took);
    }

    /// A connection to a database, free or made, as long as it takes one to be free when as many as `POOL` are taken.
    ///
    /// # Errors
    /// An address that is not set, or that does not read.
    pub fn take(
        &self,
        secret: &skelpy_core::syntax::ast::Secret,
        address: &str,
        data_dir: &std::path::Path,
    ) -> Result<Link, String> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let pool = held.entry(secret.name.clone()).or_default();
            if let Some(link) = pool.idle.pop() {
                return Ok(link);
            }
            if pool.open < POOL {
                pool.open += 1;
                drop(held);
                if address.is_empty() {
                    self.close(&secret.name);
                    return Err(format!("{} is not set, so the database is not reached", secret.env));
                }
                return Link::open(secret, address, data_dir).inspect_err(|_| self.close(&secret.name));
            }
            held = self.freed.wait(held).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// A connection given back once its read or write is done: kept for the next when it did its work, and closed when
    /// it failed, as a connection that broke would fail the next too.
    pub fn give(&self, name: &str, link: Link, worked: bool) {
        if !worked {
            drop(link);
            self.close(name);
            return;
        }
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.entry(name.to_string()).or_default().idle.push(link);
        drop(held);
        self.freed.notify_one();
    }

    fn close(&self, name: &str) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pool) = held.get_mut(name) {
            pool.open = pool.open.saturating_sub(1);
        }
        drop(held);
        self.freed.notify_one();
    }
}

/// The way to a database that is not the stand-in: one of the connections a server holds to it, or the database a test
/// gives.
pub enum Way {
    /// A connection of the server, taken for one read or write.
    Pool {
        /// The connections of the server.
        pools: Arc<Pools>,
        /// The address of the database.
        address: String,
        /// The folder a relative path is read from.
        data_dir: std::path::PathBuf,
    },
    /// The database a test gives.
    Given(Arc<Mutex<Databases>>),
}

impl Way {
    // What is done with a connection to the database of a secret, which goes back to the server's when it `worked`.
    fn linked<T>(
        &self,
        secret: &skelpy_core::syntax::ast::Secret,
        work: impl FnOnce(&mut Link) -> Result<T, Fault>,
        worked: impl Fn(&Result<T, Fault>) -> bool,
    ) -> Result<T, Fault> {
        match self {
            Way::Pool { pools, address, data_dir } => {
                // An address that is not set is a server that is not ready yet, which an operator mends.
                let mut link = pools.take(secret, address, data_dir).map_err(Fault::for_now)?;
                let done = work(&mut link);
                pools.give(&secret.name, link, worked(&done));
                done
            }
            Way::Given(databases) => {
                let mut databases = databases.lock().unwrap_or_else(PoisonError::into_inner);
                work(databases.link(&secret.name, secret, "", std::path::Path::new(".")).map_err(Fault::for_now)?)
            }
        }
    }

    // The rows of a query, at most one more than a query reads, and how the database's columns read.
    fn read(&self, secret: &skelpy_core::syntax::ast::Secret, sql: &str, params: &[Value]) -> Result<Answer, Fault> {
        let read = |link: &mut Link| {
            let rows = link.read(sql, params, skelpy_core::bounds::QUERY_ROWS)?;
            Ok(Answer::Rows(rows, link.cells()))
        };
        self.linked(secret, read, Result::is_ok)
    }

    // A write, once by its key.
    fn write(
        &self,
        secret: &skelpy_core::syntax::ast::Secret,
        sql: &str,
        params: &[Value],
        key: &str,
        hash: &str,
    ) -> Result<Written, Fault> {
        let mut took = None;
        let write = |link: &mut Link| {
            let began = Instant::now();
            let written = link.exec(sql, params, key, hash)?;
            took = Some(began.elapsed());
            Ok(written)
        };
        // A write the database refused leaves the connection as it was; one that may be done again did not reach it.
        let worked = |written: &Result<Written, Fault>| !matches!(written, Err(Fault { again: Again::Helps, .. }));
        let written = self.linked(secret, write, worked);
        if let (Way::Pool { pools, .. }, Some(took)) = (self, took) {
            pools.wrote(&secret.name, took);
        }
        written
    }
}

/// Who answers what a model or a service is asked: its client, or what stands in for it, at `memory://` and in a test.
pub enum Answers {
    /// Its client.
    Client(http::Client),
    /// Its stand-in.
    StandIn(Arc<Mutex<stand_in::StandIns>>, Box<skelpy_core::syntax::ast::Secret>),
}

impl Answers {
    /// What it answers.
    ///
    /// # Errors
    /// Why it did not answer, as the client or the stand-in says.
    pub fn answer(&self, asked: &Asked) -> Result<String, Fault> {
        match self {
            Answers::Client(client) => client.answer(asked),
            Answers::StandIn(stand_ins, secret) => {
                stand_ins.lock().unwrap_or_else(PoisonError::into_inner).answer(secret, asked)
            }
        }
    }
}

/// What a call asks of another system off the world, while the call waits: a read of a database, or a model or a service
/// asked. It holds what it is done with, and is done on any thread.
pub enum Ask {
    /// The rows of a query of a database that is not the stand-in.
    Read {
        /// The way to the database.
        way: Way,
        /// The secret that names the database.
        secret: skelpy_core::syntax::ast::Secret,
        /// The query.
        sql: String,
        /// The values of its parameters.
        params: Vec<Value>,
    },
    /// What a model or a service answers.
    Answer {
        /// Who answers.
        by: Answers,
        /// What it is asked.
        asked: Asked,
    },
    /// A write sent through the outbox to a database, once by its key.
    Write {
        /// The way to the database.
        way: Way,
        /// The secret that names the database.
        secret: skelpy_core::syntax::ast::Secret,
        /// The statement.
        sql: String,
        /// The values of its parameters.
        params: Vec<Value>,
        /// The key it is written once by, and the hash of what it writes.
        key: String,
        /// The hash of its statement and values.
        hash: String,
    },
    /// What a service holds of a person deleted, as `forget` asks it.
    Delete {
        /// Who answers.
        by: Answers,
        /// The path.
        path: String,
    },
}

/// What another system answered a call that waited for it: the rows of a read, with how the database's columns read, or
/// the text of a model or a service.
#[derive(Clone, Debug)]
pub enum Answer {
    /// The rows, at most one more than a query reads.
    Rows(Vec<Vec<(String, rows::Cell)>>, rows::Cells),
    /// The text.
    Text(String),
    /// What a write came to, or why it was not done and whether it may be done later.
    Written(Result<Written, Fault>),
    /// An answer as the call read it, as the kind `how` names, kept with the answer: a call run again with its
    /// answers reads each once, and not every earlier one again each time it is run.
    Read {
        /// The answer as it came.
        answer: Box<Answer>,
        /// The kind it was read as.
        how: String,
        /// What it was read as.
        value: skelpy_core::value::Value,
    },
}

impl Ask {
    /// The ask done: what the system answered, or why it did not.
    ///
    /// # Errors
    /// What the system said, or why it was not reached.
    pub fn perform(self) -> Result<Answer, Fault> {
        match self {
            Ask::Read { way, secret, sql, params } => way.read(&secret, &sql, &params),
            Ask::Answer { by, asked } => by.answer(&asked).map(Answer::Text),
            Ask::Write { way, secret, sql, params, key, hash } => {
                Ok(Answer::Written(way.write(&secret, &sql, &params, &key, &hash)))
            }
            Ask::Delete { by, path } => Ok(Answer::Written(by.answer(&Asked::Delete(path)).map(|_| Written::Done))),
        }
    }
}

/// What an ask sends the system it asks, which says when it may go (docs/design/outside.md, "Asks that go together").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sends {
    /// Nothing the system keeps and nothing of a person's: a read, which goes as soon as the run meets it.
    Nothing,
    /// A person's data: it goes once every line before its own has its answers, so none leaves for a call that
    /// stopped before.
    Theirs,
    /// What changes the system, a post: it goes once every ask before it is answered, and nothing is asked after it
    /// until it is, since what follows may read what it did.
    Post,
}

/// What the call now running, or the one that ran last, asks of other systems.
#[derive(Default)]
pub(crate) struct Asking {
    /// What makes the call, by which a service knows what it posts when it is run again; none for one that is not.
    pub(crate) run: Option<String>,
    /// What this run asked, each by its key: the call waits for them with what was on its way.
    pub(crate) asked: Vec<(String, Ask)>,
    /// What the runs before asked that is not answered yet, by its key.
    pub(crate) flying: HashSet<String>,
    /// How many asks this run met that have no answer yet. While there is one the run goes on only to find what else
    /// the call asks, and whatever it comes to is not what the call gives.
    pub(crate) awaited: usize,
    /// As many as there were when the line now running began.
    pub(crate) before_line: usize,
    /// Whether a post this run met is not answered: nothing more is asked until it is.
    closed: bool,
    /// How many asks of the call may be with other systems at once.
    pub(crate) at_once: usize,
    /// The names of the effect whose values are answers still to come, by their places in its frame.
    pub(crate) names: Vec<u16>,
    /// Whether it posted something, or may have, that would be done twice were it run again from its start.
    pub(crate) posted: bool,
    /// Whether a system that did not answer it for now stopped it.
    pub(crate) unanswered: bool,
    // How many values it posted to each path of each system so far.
    posts: HashMap<String, u32>,
}

impl Asking {
    /// An ask the run met that has no answer: it is asked now when it may be, and the run goes on without what it
    /// gives. `answered` is how many answers the call has. One more than a call may ask in all fails it, once every
    /// answer before is there, as it does asked one after another.
    pub(crate) fn meet(&mut self, key: String, sends: Sends, answered: usize, ask: Ask) -> Stop {
        let (before, line) = (self.awaited, self.before_line);
        let on_its_way = self.flying.contains(&key) || self.asked.iter().any(|(asked, _)| *asked == key);
        let with = self.flying.len() + self.asked.len();
        let full = answered + with >= skelpy_core::bounds::CALL_ASKS_MOST;
        if !on_its_way && full && before == 0 && with == 0 {
            return Stop::Halt { failure: "busy".into(), detail: None };
        }
        self.awaited += 1;
        let closed = self.closed;
        self.closed |= sends == Sends::Post;
        if on_its_way || full {
            return Stop::Wait;
        }
        let goes = match sends {
            Sends::Nothing => true,
            Sends::Theirs => line == 0,
            Sends::Post => before == 0,
        };
        if goes && !closed && with < self.at_once.max(1) {
            self.asked.push((key, ask));
        }
        Stop::Wait
    }

    /// Whether a name of the effect, by its place, is an answer still to come.
    pub(crate) fn waits_for(&self, slot: u16) -> bool {
        self.names.contains(&slot)
    }

    /// Where a post to a path of a system is among those of the call: the first to that path, or a later one.
    pub(crate) fn place_of_post(&mut self, system: &str, path: &str) -> u32 {
        let place = self.posts.entry(format!("{system}\0{path}")).or_default();
        *place += 1;
        *place
    }

    /// The key a service that knows one is sent a post by: the same when the call is run again, whatever it posts then,
    /// and of no other post.
    pub(crate) fn post_key(&mut self, system: &str, path: &str, place: u32) -> String {
        let run = self.run.get_or_insert_with(crate::world::random_word);
        let of = format!("{run}\0{system}\0{path}\0{place}");
        skelpy_core::hash::sha256_hex(of.as_bytes())[..32].to_string()
    }
}

/// What a world reaches outside: the databases, shared with the worlds that reach the same; the models and services,
/// each by its client, made when it is first asked; and the stand-ins of its services, each of which keeps what is
/// posted to a path and gives it back to a read of that path.
pub struct Outside {
    /// The databases.
    pub databases: Arc<Mutex<Databases>>,
    /// The connections a server holds to each database for what it does off the world.
    pub pools: Arc<Pools>,
    /// What stands in for its models and services: those at `memory://`, and all of them in a test.
    pub stand_ins: Arc<Mutex<stand_in::StandIns>>,
    clients: HashMap<String, http::Client>,
    /// The folder a relative path of the program's data is read from: the folder of its log, or where the command runs.
    pub data_dir: std::path::PathBuf,
    /// Whether a call now running waits off the world for a database, a model, or a service, as a server's call does, a
    /// file of SQLite only when it does not answer in a moment; else it is asked at once, as a test's and a command's are.
    pub(crate) waits: bool,
    /// What the systems answered the call now running, by what it asked, as it is run again with the answers.
    pub(crate) answers: HashMap<String, Result<Answer, Fault>>,
    /// What the call now running asks and posts.
    pub(crate) asking: Asking,
    /// Whether a server does off the world what is asked of other systems over the network: a write through the outbox
    /// goes, and the world delivers what it came to when it is answered.
    pub(crate) off_world: bool,
    /// Whether the world prepares to let go of its log, when a call that asked nothing yet asks nothing.
    pub(crate) leaving: bool,
    /// The writes a server sent so and that are not answered yet.
    pub(crate) writing: Flying,
}

impl Default for Outside {
    fn default() -> Outside {
        Outside {
            databases: Arc::default(),
            pools: Arc::default(),
            stand_ins: Arc::default(),
            clients: HashMap::new(),
            data_dir: std::path::PathBuf::from("."),
            waits: false,
            answers: HashMap::new(),
            asking: Asking::default(),
            off_world: false,
            leaving: false,
            writing: Flying::default(),
        }
    }
}

impl Outside {
    /// What reaches the same systems as another, with nothing asked yet.
    #[must_use]
    pub fn sharing(&self) -> Outside {
        Outside {
            databases: self.databases.clone(),
            pools: self.pools.clone(),
            stand_ins: self.stand_ins.clone(),
            clients: HashMap::new(),
            data_dir: self.data_dir.clone(),
            waits: false,
            answers: HashMap::new(),
            asking: Asking::default(),
            off_world: false,
            leaving: false,
            writing: Flying::default(),
        }
    }

    /// Reaches no system of the program from now on, as a test's world does: a database is one the test gives, and a
    /// model or a service answers what it says.
    pub(crate) fn of_a_test(&self) {
        self.databases().of_a_test = true;
        self.stand_ins().of_a_test();
    }

    /// Whether the world is a test's, which reaches no system of the program and reads no environment.
    pub(crate) fn is_of_a_test(&self) -> bool {
        self.databases().of_a_test
    }

    /// The stand-ins, to say or read what they answer.
    pub fn stand_ins(&self) -> std::sync::MutexGuard<'_, stand_in::StandIns> {
        self.stand_ins.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a model or a service is asked off the world: one that is not a stand-in.
    #[must_use]
    pub fn reached(secret: &skelpy_core::syntax::ast::Secret) -> bool {
        !secret.address.as_deref().is_some_and(|address| address.starts_with("memory://"))
    }

    /// Who answers for a model or a service: its stand-in, or its client, made when it is first asked, with the key the
    /// secret's variable holds.
    ///
    /// # Errors
    /// A key that is not set, or an address that does not read.
    pub fn answers(&mut self, secret: &skelpy_core::syntax::ast::Secret, key: &str) -> Result<Answers, Fault> {
        if !Outside::reached(secret) || self.is_of_a_test() {
            return Ok(Answers::StandIn(self.stand_ins.clone(), Box::new(secret.clone())));
        }
        Ok(Answers::Client(match self.clients.entry(secret.name.clone()) {
            std::collections::hash_map::Entry::Occupied(held) => held.get().clone(),
            std::collections::hash_map::Entry::Vacant(free) => free.insert(http::Client::new(secret, key)?).clone(),
        }))
    }

    /// The way to a database at an address: to the one the test gives, in a test.
    pub(crate) fn way(&self, address: String) -> Way {
        if self.is_of_a_test() {
            return Way::Given(self.databases.clone());
        }
        Way::Pool { pools: self.pools.clone(), address, data_dir: self.data_dir.clone() }
    }

    /// The databases, to read or write.
    pub fn databases(&self) -> std::sync::MutexGuard<'_, Databases> {
        self.databases.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
