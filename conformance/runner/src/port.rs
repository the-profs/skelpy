//! A port for a server that is started later, for the runner, the tests of the servers, and what a release checks.

use std::sync::atomic::{AtomicU16, Ordering};

/// A port of this machine that nothing listens on now, another at each call. It is below the ports the systems hand out
/// to whoever asks for any (from 32768 on Linux, 49152 on Windows and macOS), so neither a server that asks for any nor
/// a client that connects is given it before its server is started. What runs at once in other processes looks from
/// another place.
///
/// # Panics
/// When none is free.
pub fn free_port() -> u16 {
    const FIRST: u16 = 20_000;
    const COUNT: u16 = 10_000;
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = u16::try_from(u64::from(std::process::id()) * 7919 % u64::from(COUNT)).expect("below the count");
    (0..COUNT)
        .map(|_| FIRST + (start + NEXT.fetch_add(1, Ordering::Relaxed) % COUNT) % COUNT)
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a port nothing listens on")
}
