//! What a call holds while it runs (docs/design/foundation.md, "The queue"): a scalar, a collection, or a row of one,
//! alone or beside the calls that hold other rows of it, taken in one order so two calls never wait on each other;
//! and the quotas of a caller, each a bucket that fills again over an hour.

use super::serve::wall_clock;
use skelpy_core::check::program::{Mode, QueueNeed};
use skelpy_core::value::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// The time a bucket takes to fill again.
const QUOTA_WINDOW_MS: f64 = 3_600_000.0;

/// How long a call waits behind another before it is told the queue is busy.
const WAIT_MS: i64 = 1000;

/// What holds a key: calls alone, calls beside others, and pins, since when, by the world's time and the wall's.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Slot {
    exclusive: u32,
    intents: u32,
    pin: u32,
    since: i64,
    wall: i64,
}

/// The keys held.
pub(crate) type Slots = HashMap<String, Slot>;

/// What taking the needs of a call gave: them held; a wait behind another call; or nothing, the queue being full.
pub(crate) enum Taken {
    Held,
    Wait,
    Busy,
}

/// The needs of a call of an effect, each row's by the value of the parameter that names it, in the order they are
/// taken. Needs that name no row are the effect's own, taken in their order, which the effect keeps sorted.
pub(crate) fn resolve_needs<'n>(
    needs: &'n [QueueNeed],
    params: &[&str],
    args: &[Value],
    caller: &Value,
) -> Cow<'n, [QueueNeed]> {
    if needs.iter().all(|need| need.param.is_none() || !matches!(need.level, 1 | 3)) {
        return Cow::Borrowed(needs);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for need in needs {
        let subject = |param: &str| -> Value {
            if param == "caller" {
                return caller.clone();
            }
            params.iter().position(|name| *name == param).and_then(|at| args.get(at)).cloned().unwrap_or(Value::None)
        };
        let mut next = need.clone();
        if let Some(param) = &need.param {
            if need.level == 1 {
                next.key = format!("1:{}", subject(param).key());
            }
            if need.level == 3 {
                next.key = format!("3:{}:{}", need.name, subject(param).key());
            }
        }
        if seen.insert(next.key.clone()) {
            out.push(next);
        }
    }
    sort_needs(&mut out);
    Cow::Owned(out)
}

/// Needs in the order they are taken: by their level, and then by their keys.
pub(crate) fn sort_needs(needs: &mut [QueueNeed]) {
    needs.sort_by(|a, b| a.level.cmp(&b.level).then_with(|| skelpy_core::text::order(&a.key, &b.key)));
}

/// The needs taken, given in the order they are taken, when none is held against them.
pub(crate) fn acquire(
    slots: &mut Slots,
    ordered: &[QueueNeed],
    cap: u32,
    depth: usize,
    time: i64,
    forced: &HashSet<String>,
) -> Taken {
    let now = wall_clock();
    for need in ordered {
        if forced.contains(&need.name) {
            return Taken::Busy;
        }
        let slot = slots.get(&need.key).copied().unwrap_or_default();
        if slot.exclusive + slot.intents + slot.pin >= cap {
            return Taken::Busy;
        }
        let reentered = depth > 1 && (slot.exclusive > 0 || slot.intents > 0);
        let blocked = !reentered
            && match need.mode {
                Mode::Exclusive => slot.exclusive > 0 || slot.intents > 0 || slot.pin > 0,
                Mode::Intent => slot.exclusive > 0 || slot.pin > 0,
            };
        if !blocked {
            continue;
        }
        let waited = time - if slot.since == 0 { time } else { slot.since };
        let walled = if slot.wall == 0 { 0 } else { now - slot.wall };
        if depth > 1 || waited > WAIT_MS || walled > WAIT_MS {
            return Taken::Busy;
        }
        return Taken::Wait;
    }
    for need in ordered {
        let slot = match slots.get_mut(need.key.as_str()) {
            Some(slot) => slot,
            None => slots.entry(need.key.clone()).or_default(),
        };
        if slot.exclusive == 0 && slot.intents == 0 && slot.pin == 0 {
            slot.since = time;
            slot.wall = now;
        }
        match need.mode {
            Mode::Exclusive => slot.exclusive += 1,
            Mode::Intent => slot.intents += 1,
        }
    }
    Taken::Held
}

/// The keys a call holds are held anew from now, as a window's call that keeps them until its answer is sent.
pub(crate) fn touch(slots: &mut Slots, needs: &[QueueNeed], time: i64) {
    let now = wall_clock();
    for need in needs {
        if let Some(slot) = slots.get_mut(&need.key) {
            slot.since = time;
            slot.wall = now;
        }
    }
}

/// When a call that began to wait at this time of the wall has waited too long, on the wall's clock.
pub(crate) fn wait_ends(walled: i64) -> i64 {
    walled + WAIT_MS + 1
}

/// Whether a call that waits has waited too long, a second by the world's time or the wall's.
pub(crate) fn wait_expired(at: i64, walled: i64, time: i64) -> bool {
    time - at > WAIT_MS || wall_clock() - walled > WAIT_MS
}

/// The needs let go of.
pub(crate) fn release(slots: &mut Slots, needs: &[QueueNeed]) {
    for need in needs {
        let Some(slot) = slots.get_mut(&need.key) else { continue };
        match need.mode {
            Mode::Exclusive => slot.exclusive = slot.exclusive.saturating_sub(1),
            Mode::Intent => slot.intents = slot.intents.saturating_sub(1),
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
