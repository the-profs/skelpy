//! The map of what runs, by keys a server is sent, the names of windows among them: hashed with foldhash, an order of
//! magnitude cheaper than the standard library's hash, and seeded at random in each process with the hash of most
//! quality it has, so a client cannot choose names that fall together.

/// A map hashed with foldhash.
pub type Map<K, V> = std::collections::HashMap<K, V, foldhash::quality::RandomState>;

/// A set hashed with foldhash.
pub type Set<K> = std::collections::HashSet<K, foldhash::quality::RandomState>;
