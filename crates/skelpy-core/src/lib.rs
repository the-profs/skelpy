//! The core of Skelpy (docs/design/foundation.md, "The parts"): the syntax, the checker, the kinds and the values
//! with their bytes, the virtual machine, and the standard library. It does no I/O, so it builds for every target,
//! WebAssembly included, and the same code runs a pure on the server, in a window, and in a test.

pub mod bounds;
pub mod check;
pub mod errors;
pub mod eval;
pub mod hash;
pub mod log;
pub mod map;
pub mod ordered;
pub mod package;
pub mod pattern;
pub mod plural;
pub mod rounds;
pub mod sentences;
pub mod signature;
pub mod syntax;
pub mod text;
pub mod url;
pub mod value;
pub mod wire;
pub mod zones;

/// The version of Skelpy this core is.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
