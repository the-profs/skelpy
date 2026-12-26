//! What runs a Skelpy program (docs/design/foundation.md, "The parts"): the state, the effects, the log with its
//! checkpoints and the keys of the people, the domains, the messages, and the systems a program reaches. Time,
//! randomness, and every answer from outside come in through it, so a simulation chooses them.

/// The allocator of everything that runs a program, its benches and tests too, so what they measure is what runs.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod cluster;
pub mod disk;
pub mod log;
pub mod outside;
pub mod said;
pub mod signature;
pub mod world;

/// The stack of a thread that runs a world, or reads what comes from outside: a value may nest `MAX_DEPTH` deep
/// (`skelpy_core::value::codec`), and what walks one, reading it, sealing it, comparing it, or sending it, takes a frame
/// for each level, several times larger in a build that is not optimised. It is reserved, and taken only as it is
/// used; an optimised build takes about a tenth of it for a value as deep as a value may be.
pub const THREAD_STACK: usize = 64 << 20;
