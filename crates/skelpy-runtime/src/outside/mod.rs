//! The systems a program reaches (docs/design/databases.md, docs/design/outside.md): its databases, and the models and
//! services it sends to. What a test reaches is a stand-in in memory, `connect("memory://shop")` for a database and
//! `model("memory://...")` or `http("memory://...")` for a model or a service, which answers at once.

pub mod memory;
pub mod rows;
pub mod sqlite;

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
    /// The connection of each database that is a file of SQLite, by the name of its secret, made when it is first
    /// asked, or given by a test.
    pub files: HashMap<String, sqlite::Sqlite>,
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

/// What a world reaches outside: the databases, shared with the worlds that reach the same, and the stand-ins of its
/// services, each of which keeps what is posted to a path and gives it back to a read of that path.
pub struct Outside {
    /// The databases.
    pub databases: Arc<Mutex<Databases>>,
    services: HashMap<String, HashMap<String, String>>,
    /// The folder a relative path of the program's data is read from: the folder of its log, or where the command runs.
    pub data_dir: std::path::PathBuf,
}

impl Default for Outside {
    fn default() -> Outside {
        Outside { databases: Arc::default(), services: HashMap::new(), data_dir: std::path::PathBuf::from(".") }
    }
}

impl Outside {
    /// What reaches the same databases as another, with stand-ins of services of its own.
    #[must_use]
    pub fn sharing(&self) -> Outside {
        Outside { databases: self.databases.clone(), services: HashMap::new(), data_dir: self.data_dir.clone() }
    }

    /// The databases, to read or write.
    pub fn databases(&self) -> std::sync::MutexGuard<'_, Databases> {
        self.databases.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the stand-in of a model or a service answers: a model the prompt it was asked, a service what was posted to
    /// a path.
    ///
    /// # Errors
    /// A model asked by `get` or `post`, a service asked a prompt, or a path read that was never posted to.
    pub fn answer(&mut self, name: &str, model: bool, asked: &Asked) -> Result<String, String> {
        if model {
            return match asked {
                Asked::Ask(prompt) => Ok(prompt.clone()),
                _ => Err("a model is asked".into()),
            };
        }
        let kept = self.services.entry(name.to_string()).or_default();
        match asked {
            Asked::Ask(_) => Err("a service is asked by get or post".into()),
            Asked::Post(path, body) => {
                let text = body.line();
                kept.insert(path.clone(), text.clone());
                Ok(text)
            }
            Asked::Get(path) => kept.get(path).cloned().ok_or_else(|| "the service answered 404".to_string()),
            Asked::Delete(path) => {
                let within = format!("{path}/");
                kept.retain(|held, _| held != path && !held.starts_with(&within));
                Ok(String::new())
            }
        }
    }
}
