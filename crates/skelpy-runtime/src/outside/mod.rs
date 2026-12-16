//! The systems a program reaches (docs/design/databases.md, docs/design/outside.md): its databases, and the models and
//! services it sends to. What a test reaches is a stand-in in memory, `connect("memory://shop")` for a database and
//! `model("memory://...")` or `http("memory://...")` for a model or a service, which answers at once.

pub mod check;
pub mod http;
pub mod memory;
pub mod mysql;
pub mod postgres;
pub mod rows;
pub mod sqlite;
pub mod tls;
pub mod wire;

use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// What a call asks of a model or a service: a model a prompt, a path of a service read, sent a value as JSON, or a
/// person deleted.
#[derive(Clone, Debug)]
pub enum Asked {
    /// A model asked a prompt.
    Ask(String),
    /// A path read.
    Get(String),
    /// A path sent a value.
    Post(String, Json),
    /// What a path holds of a person deleted, as `forget` asks a service.
    Delete(String),
}

impl Asked {
    /// The request as JSON, as the first build writes it to know it again.
    #[must_use]
    pub fn json(&self) -> Json {
        let text = |text: &str| Json::Text(text.to_string());
        let fields = match self {
            Asked::Ask(prompt) => vec![("method", text("ask")), ("prompt", text(prompt))],
            Asked::Get(path) => vec![("method", text("get")), ("path", text(path))],
            Asked::Post(path, body) => vec![("method", text("post")), ("path", text(path)), ("body", body.clone())],
            Asked::Delete(path) => vec![("method", text("delete")), ("path", text(path))],
        };
        Json::Object(fields.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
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
    pub fn read(
        &mut self,
        sql: &str,
        params: &[Value],
        limit: usize,
    ) -> Result<Vec<Vec<(String, rows::Cell)>>, String> {
        match self {
            Link::Sqlite(db) => db.read(sql, params, limit),
            Link::Postgres(db) => db.read(sql, params, limit).map_err(|failure| failure.message().to_string()),
            Link::Mysql(db) => db.read(sql, params, limit).map_err(|failure| failure.message().to_string()),
        }
    }

    /// A write, once by its key.
    ///
    /// # Errors
    /// Why the write failed, and whether trying it again may help.
    pub fn exec(&mut self, sql: &str, params: &[Value], key: &str, hash: &str) -> Result<Written, (String, bool)> {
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
            if address.is_empty() {
                return Err(format!("{} is not set, so the database is not reached", secret.env));
            }
            self.links.insert(name.to_string(), Link::open(secret, address, data_dir)?);
        }
        self.links.get_mut(name).ok_or_else(|| "the database is not open".to_string())
    }

    /// A statement run on a database of the stand-in.
    ///
    /// # Errors
    /// What the stand-in says of a statement it does not run.
    pub fn query(&mut self, db: &str, sql: &str, params: &[Value]) -> Result<Value, String> {
        memory::run_query(self.tables.entry(db.to_string()).or_default(), sql, params)
    }

    /// A write of the stand-in, as a database writes: once by its key, with the key in the same step as the statement.
    ///
    /// # Errors
    /// What the stand-in says of a statement it does not run.
    pub fn write(&mut self, db: &str, sql: &str, params: &[Value], key: &str, hash: &str) -> Result<Written, String> {
        if let Some(known) = self.done.get(db).and_then(|done| done.get(key)) {
            return Ok(if known == hash { Written::Done } else { Written::Conflict });
        }
        self.query(db, sql, params)?;
        self.done.entry(db.to_string()).or_default().insert(key.to_string(), hash.to_string());
        Ok(Written::Done)
    }
}

/// What a world reaches outside: the databases, shared with the worlds that reach the same; the models and services,
/// each by its client, made when it is first asked; and the stand-ins of its services, each of which keeps what is
/// posted to a path and gives it back to a read of that path.
pub struct Outside {
    /// The databases.
    pub databases: Arc<Mutex<Databases>>,
    services: HashMap<String, HashMap<String, String>>,
    clients: HashMap<String, http::Client>,
    /// The folder a relative path of the program's data is read from: the folder of its log, or where the command runs.
    pub data_dir: std::path::PathBuf,
}

impl Default for Outside {
    fn default() -> Outside {
        Outside {
            databases: Arc::default(),
            services: HashMap::new(),
            clients: HashMap::new(),
            data_dir: std::path::PathBuf::from("."),
        }
    }
}

impl Outside {
    /// What reaches the same databases as another, with stand-ins of services of its own.
    #[must_use]
    pub fn sharing(&self) -> Outside {
        Outside {
            databases: self.databases.clone(),
            services: HashMap::new(),
            clients: HashMap::new(),
            data_dir: self.data_dir.clone(),
        }
    }

    /// The databases, to read or write.
    pub fn databases(&self) -> std::sync::MutexGuard<'_, Databases> {
        self.databases.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What a model or a service answers: its client's answer, with the key the secret's variable of the environment
    /// holds, or its stand-in's, at `memory://`, where a model answers the prompt it was asked and a service what was
    /// posted to a path.
    ///
    /// # Errors
    /// Why it did not answer: a key that is not set, a model asked by `get` or `post`, a service asked a prompt, a path
    /// read that was never posted to, or what the client says.
    pub fn answer(
        &mut self,
        secret: &skelpy_core::syntax::ast::Secret,
        key: &str,
        asked: &Asked,
    ) -> Result<String, http::Failed> {
        let model = secret.source == skelpy_core::syntax::ast::Source::Model;
        if secret.address.as_deref().is_some_and(|address| address.starts_with("memory://")) {
            return self.stand_in(&secret.name, model, asked);
        }
        let client = match self.clients.entry(secret.name.clone()) {
            std::collections::hash_map::Entry::Occupied(held) => held.into_mut(),
            std::collections::hash_map::Entry::Vacant(free) => free.insert(http::Client::new(secret, key)?),
        };
        client.answer(asked)
    }

    fn stand_in(&mut self, name: &str, model: bool, asked: &Asked) -> Result<String, http::Failed> {
        let fault = |message: &str| http::Failed { message: message.into(), answered: false, retry: true };
        if model {
            return match asked {
                Asked::Ask(prompt) => Ok(prompt.clone()),
                _ => Err(fault("a model is asked")),
            };
        }
        let kept = self.services.entry(name.to_string()).or_default();
        match asked {
            Asked::Ask(_) => Err(fault("a service is asked by get or post")),
            Asked::Post(path, body) => {
                let text = body.line();
                kept.insert(path.clone(), text.clone());
                Ok(text)
            }
            Asked::Get(path) => kept.get(path).cloned().ok_or_else(|| http::Failed {
                message: "the service answered 404".into(),
                answered: true,
                retry: false,
            }),
            Asked::Delete(path) => {
                let within = format!("{path}/");
                kept.retain(|held, _| held != path && !held.starts_with(&within));
                Ok(String::new())
            }
        }
    }
}
