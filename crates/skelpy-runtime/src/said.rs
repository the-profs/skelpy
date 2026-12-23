//! What a command or a server says to who started it, on its standard output and its standard error. Whoever reads may
//! have gone, as `skelpy person ... | head` closes its end once it has its lines: a command that no one reads any more
//! ends there and says nothing of it, as a program of Unix does, and a server goes on, since it serves more than who
//! started it.

use std::fmt::Arguments;
use std::io::{ErrorKind, Write as _};

/// What the process ends with when no one reads its output any more: what a shell says of a program the system ended for
/// it, 128 and the number of the signal.
const UNREAD: i32 = 128 + 13;

/// A line on the standard output, or what a command prints: once its reader has gone, the process ends.
pub fn out(line: Arguments<'_>) {
    if let Err(err) = std::io::stdout().write_fmt(line)
        && err.kind() == ErrorKind::BrokenPipe
    {
        std::process::exit(UNREAD);
    }
}

/// A line on the standard error, or in a server's log: one that no one reads is not said, and what says it goes on.
pub fn err(line: Arguments<'_>) {
    let _ = std::io::stderr().write_fmt(line);
}
