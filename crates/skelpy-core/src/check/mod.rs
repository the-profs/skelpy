//! The checker: what a program is before it runs, and every mistake it holds, found before it starts.

// The checker looks its declarations up by the names its own index holds, and says so with `expect`, which never fails
// unless the checker is wrong: a panic there is a bug of the checker, and a program is never the cause.
#![allow(clippy::missing_panics_doc)]

mod cases;
pub mod compile;
mod control;
mod copies;
pub mod decided;
mod declassify;
pub mod domain;
pub mod draws;
pub mod each;
pub mod effects;
mod endless;
pub mod expand;
pub mod expr;
pub mod fresh;
mod functions;
pub mod given;
mod growing;
pub mod interfaces;
pub mod json;
mod library;
pub(crate) mod lines;
pub mod markup;
pub mod modules;
pub mod names;
mod once;
pub mod payload;
pub mod personal;
mod personal_effect;
pub mod place;
pub mod plain;
pub mod program;
pub mod pure;
pub mod purpose;
mod refusals;
pub mod relation;
pub mod replica;
pub mod schema;
pub mod screen;
mod sent;
pub mod shapes;
mod steps;
pub mod tenant;
mod through;
pub mod told;
pub mod typecheck;
pub mod types;
pub mod value_kind;
mod versions;
pub mod walk;
pub(crate) mod whose;
