//! The log as bytes and as what it says (docs/spec/log.md): its frames, the database of SQLite the first build kept
//! them in, read from its pages, so a log that build wrote opens here; its events, the rows, the items, and the entries they change, the jobs
//! and the messages they send, and the checkpoints; the names a declaration had, and the times of before they were a kind. Where the
//! bytes are kept, and how they are written, is the runtime's.

pub mod checkpoint;
pub mod earlier;
pub mod entries;
pub mod event;
pub mod frame;
pub mod items;
pub mod jobs;
pub mod kinds;
pub mod outbox;
pub mod rename;
pub mod rows;
pub mod sent;
pub mod sqlite;
pub mod why;
