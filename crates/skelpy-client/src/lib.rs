//! What reaches a Skelpy program from outside (docs/design/foundation.md, "Clients beyond the browser"): the
//! connection, the protocol, the calls and their ids, and the core to preview a pure. The browser's window
//! (skelpy-web) is one client of it; a terminal, a device, and another service are others, so the rules of a client are
//! written once.

pub mod calls;
pub mod holes;
pub mod session;
pub mod watch;
