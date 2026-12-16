//! What runs a Skelpy program (docs/design/foundation.md, "The parts"): the state, the effects, the log with its
//! checkpoints and the keys of the people, the domains, the messages, and the systems a program reaches. Time,
//! randomness, and every answer from outside come in through it, so a simulation chooses them.

pub mod cluster;
pub mod disk;
pub mod log;
pub mod outside;
pub mod world;
