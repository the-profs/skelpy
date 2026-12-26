//! What a call holds while it runs (docs/design/foundation.md, "The queue"): a scalar, a collection, or a row of one,
//! alone or beside the calls that hold other rows of it, taken all at once or not at all, so two calls never wait on
//! each other; and the quotas of a caller, each a bucket that fills again over an hour.

use super::serve::wall_clock;
use skelpy_core::check::program::{Mode, QueueNeed};
use skelpy_core::value::Value;
use skelpy_core::value::list::RowKey;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// The time a bucket takes to fill again.
const QUOTA_WINDOW_MS: f64 = 3_600_000.0;

/// The calls that hold a key: alone, or beside others. A key no call holds is not kept, so the keys held are those
/// of the calls running, and not every row a call ever held.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Slot {
    exclusive: u32,
    intents: u32,
}

/// The keys held, each by the hash of what it holds: a name, or a row of a collection or a domain by the key it
/// answers to. Two keys that share a hash are held as one, which makes a call wait that need not, and never lets two
/// calls hold one key at once; with 64 bits and only the keys held kept, it does not happen in practice.
pub(crate) type Slots = HashMap<u64, Slot>;

/// A need of a call as the queue holds it: the hash of its key, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Need {
    key: u64,
    mode: Mode,
}

/// What taking the needs of a call gave: them held; a wait behind another call; or nothing, the queue being full or
/// the call having waited as long as its effect lets it.
pub(crate) enum Taken {
    Held,
    Wait,
    Busy,
}

// FNV-1a, the same on every run: the keys are this server's own, in memory, and never written.
struct Fnv(u64);

impl Fnv {
    fn new(level: u8) -> Fnv {
        let mut fnv = Fnv(0xcbf2_9ce4_8422_2325);
        fnv.write_u8(level);
        fnv
    }
}

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

// The key of a row: the key the row answers to, or, for a value that is no key, how it is written.
fn row_into(fnv: &mut Fnv, subject: &Value) {
    if let Some(key) = RowKey::of(subject.reveal()) {
        key.hash(fnv);
    } else {
        fnv.write_u8(0xff);
        fnv.write(subject.key().as_bytes());
    }
}

/// The needs of a call of an effect, each row's by the value that names it: a domain's by its root,
/// a row's by its collection and the row. Each is held once.
pub(crate) fn resolve_needs(needs: &[QueueNeed], params: &[&str], args: &[Value], caller: &Value) -> Vec<Need> {
    let mut out: Vec<Need> = Vec::with_capacity(needs.len());
    for need in needs {
        let mut fnv = Fnv::new(need.level);
        match (&need.row, need.level) {
            (Some(row), 1 | 3) => {
                let given = if row.param == "caller" {
                    caller
                } else {
                    params
                        .iter()
                        .position(|name| *name == row.param)
                        .and_then(|at| args.get(at))
                        .unwrap_or(&Value::None)
                };
                // A call whose Option is none touches no row by it.
                let Some(subject) = row.within(given) else { continue };
                if need.level == 3 {
                    fnv.write(need.name.as_bytes());
                    fnv.write_u8(0);
                }
                row_into(&mut fnv, subject);
            }
            _ => fnv.write(need.key.as_bytes()),
        }
        let next = Need { key: fnv.finish(), mode: need.mode };
        // A row named twice is held once, alone when either holds it alone.
        match out.iter_mut().find(|held| held.key == next.key) {
            Some(held) if next.mode == Mode::Exclusive => held.mode = Mode::Exclusive,
            Some(_) => {}
            None => out.push(next),
        }
    }
    out
}

/// Needs in the order they are taken: by their level, and then by their keys.
pub(crate) fn sort_needs(needs: &mut [QueueNeed]) {
    needs.sort_by(|a, b| a.level.cmp(&b.level).then_with(|| skelpy_core::text::order(&a.key, &b.key)));
}

/// When a call began to wait behind another, by the world's time and the wall's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Began {
    pub(crate) at: i64,
    pub(crate) wall: i64,
}

impl Began {
    /// Now.
    pub(crate) fn now(time: i64) -> Began {
        Began { at: time, wall: wall_clock() }
    }

    /// Whether a call that began to wait then has waited longer than its effect lets it, by the world's time or the
    /// wall's.
    pub(crate) fn expired(self, time: i64, wait: i64) -> bool {
        time - self.at > wait || wall_clock() - self.wall > wait
    }

    /// When it has waited as long as its effect lets it, on the wall's clock.
    pub(crate) fn ends(self, wait: i64) -> i64 {
        self.wall + wait + 1
    }
}

/// The needs taken, all of them or none, when none is held against them. A call that finds one held waits, unless it
/// runs inside another, or it began to wait before and has waited as long as its effect lets it: a call is refused
/// `wait` after it began to wait, whatever else runs meanwhile, and not by how long another has held what it needs.
pub(crate) fn acquire(
    slots: &mut Slots,
    needs: &[Need],
    cap: u32,
    depth: usize,
    time: i64,
    wait: i64,
    began: Option<Began>,
) -> Taken {
    for need in needs {
        let slot = slots.get(&need.key).copied().unwrap_or_default();
        if slot.exclusive + slot.intents >= cap {
            return Taken::Busy;
        }
        let reentered = depth > 1 && (slot.exclusive > 0 || slot.intents > 0);
        let blocked = !reentered
            && match need.mode {
                Mode::Exclusive => slot.exclusive > 0 || slot.intents > 0,
                Mode::Intent => slot.exclusive > 0,
            };
        if !blocked {
            continue;
        }
        if depth > 1 || began.is_some_and(|began| began.expired(time, wait)) {
            return Taken::Busy;
        }
        return Taken::Wait;
    }
    for need in needs {
        let slot = slots.entry(need.key).or_default();
        match need.mode {
            Mode::Exclusive => slot.exclusive += 1,
            Mode::Intent => slot.intents += 1,
        }
    }
    Taken::Held
}

/// The needs let go of; a key no call holds any more is forgotten.
pub(crate) fn release(slots: &mut Slots, needs: &[Need]) {
    for need in needs {
        let Some(slot) = slots.get_mut(&need.key) else { continue };
        match need.mode {
            Mode::Exclusive => slot.exclusive = slot.exclusive.saturating_sub(1),
            Mode::Intent => slot.intents = slot.intents.saturating_sub(1),
        }
        if slot.exclusive == 0 && slot.intents == 0 {
            slots.remove(&need.key);
        }
    }
}

/// A quota: a bucket that holds its capacity and fills again at that many an hour.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bucket {
    tokens: f64,
    at: i64,
}

/// The buckets of the quotas, by what each is counted for.
pub(crate) type Buckets = skelpy_core::map::Map<Quota, Bucket>;

/// What a quota is counted for: calls or bytes, and the caller, by their identity.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Quota {
    bytes: bool,
    who: Who,
}

/// A caller as a quota knows them: by the bytes of their identity, or by how any other value is written.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Who {
    Id([u8; 16]),
    Other(String),
}

impl Quota {
    /// The calls of a caller, and the bytes they send, the caller read once for both.
    pub(crate) fn of(caller: &Value) -> (Quota, Quota) {
        let who = Who::of(caller);
        (Quota { bytes: false, who: who.clone() }, Quota { bytes: true, who })
    }

    /// The new people an address brings.
    pub(crate) fn address(address: &str) -> Quota {
        Quota { bytes: false, who: Who::Other(format!("a:{address}")) }
    }
}

impl Who {
    fn of(caller: &Value) -> Who {
        match caller {
            Value::Id(bytes) => Who::Id(*bytes),
            other => Who::Other(other.key()),
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn filled(buckets: &Buckets, key: &Quota, capacity: f64, now: i64) -> f64 {
    let Some(bucket) = buckets.get(key) else { return capacity };
    capacity.min(bucket.tokens + ((now - bucket.at).max(0) as f64) * capacity / QUOTA_WINDOW_MS)
}

/// Whether a bucket holds what a use costs.
pub(crate) fn has_room(buckets: &Buckets, key: &Quota, cost: f64, capacity: f64, now: i64) -> bool {
    filled(buckets, key, capacity, now) >= cost
}

/// What a use costs taken from its bucket, when it holds that much.
pub(crate) fn take(buckets: &mut Buckets, key: &Quota, cost: f64, capacity: f64, now: i64) -> bool {
    let tokens = filled(buckets, key, capacity, now);
    if tokens < cost {
        return false;
    }
    let left = tokens - cost;
    // A bucket that is full again says nothing, so it is not kept.
    if left >= capacity {
        buckets.remove(key);
    } else {
        buckets.insert(key.clone(), Bucket { tokens: left, at: now });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use skelpy_core::check::program::RowOf;

    fn need(level: u8, key: &str, name: &str, mode: Mode, param: Option<&str>) -> QueueNeed {
        QueueNeed { level, key: key.into(), name: name.into(), mode, row: param.map(RowOf::whole) }
    }

    // A key no call holds is not kept: the queue holds the keys of the calls running, and not one for each row a call
    // ever held.
    #[test]
    fn a_row_given_back_by_every_call_that_held_it_is_not_kept() {
        let needs =
            [need(2, "2:orders", "orders", Mode::Intent, None), need(3, "", "orders", Mode::Exclusive, Some("id"))];
        let mut slots = Slots::new();
        for n in 0..1000 {
            let held = resolve_needs(&needs, &["id"], &[Value::Int(n)], &Value::None);
            assert!(matches!(acquire(&mut slots, &held, 64, 1, 0, 1000, None), Taken::Held));
            assert_eq!(slots.len(), 2);
            release(&mut slots, &held);
            assert!(slots.is_empty(), "row {n} kept after it was given back");
        }
    }

    // Two rows of a collection are held beside each other, and one row alone.
    #[test]
    fn two_rows_are_held_at_once_and_one_row_by_one_call() {
        let needs =
            [need(2, "2:orders", "orders", Mode::Intent, None), need(3, "", "orders", Mode::Exclusive, Some("id"))];
        let mut slots = Slots::new();
        let one = resolve_needs(&needs, &["id"], &[Value::Int(1)], &Value::None);
        let two = resolve_needs(&needs, &["id"], &[Value::Int(2)], &Value::None);
        assert!(matches!(acquire(&mut slots, &one, 64, 1, 0, 1000, None), Taken::Held));
        assert!(matches!(acquire(&mut slots, &two, 64, 1, 0, 1000, None), Taken::Held));
        assert!(matches!(acquire(&mut slots, &one, 64, 1, 0, 1000, None), Taken::Wait));
        // A call that began to wait a second and more ago is refused, whoever holds the row and since when.
        let began = Some(Began { at: -1001, wall: wall_clock() });
        assert!(matches!(acquire(&mut slots, &one, 64, 1, 0, 1000, began), Taken::Busy));
        release(&mut slots, &one);
        release(&mut slots, &two);
        assert!(slots.is_empty());
    }
}
