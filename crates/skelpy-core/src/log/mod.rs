//! The log as bytes (docs/spec/log.md): its frames, and the database of SQLite the first build kept them in, read from
//! its pages, so a log that build wrote opens here. Where the bytes are kept, and how they are written, is the
//! runtime's.

pub mod frame;
pub mod sqlite;
