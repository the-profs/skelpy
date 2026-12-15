//! What a call holds while it runs (docs/design/foundation.md, "The queue"): a scalar, a collection, or a row of one,
//! alone or beside the calls that hold other rows of it, taken in one order so two calls never wait on each other;
//! and the quotas of a caller, each a bucket that fills again over an hour.

use skelpy_core::check::program::{Mode, QueueNeed};
use skelpy_core::value::Value;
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

/// What taking the needs of a call gave: them, held; a wait behind another call; or nothing, the queue being full.
pub(crate) enum Taken {
    Held(Vec<QueueNeed>),
    Wait,
    Busy,
}

/// The wall's time, in milliseconds since 1970.
pub(crate) fn wall() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// The needs of a call of an effect, each row's by the value of the parameter that names it.
pub(crate) fn resolve_needs(needs: &[QueueNeed], params: &[&str], args: &[Value], caller: &Value) -> Vec<QueueNeed> {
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
    out
}

/// The needs taken, in their order, when none is held against them.
pub(crate) fn acquire(
    slots: &mut Slots,
    needs: &[QueueNeed],
    cap: u32,
    depth: usize,
    time: i64,
    forced: &HashSet<String>,
) -> Taken {
    let mut ordered = needs.to_vec();
    ordered.sort_by(|a, b| a.level.cmp(&b.level).then_with(|| skelpy_core::text::order(&a.key, &b.key)));
    let now = wall();
    for need in &ordered {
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
    for need in &ordered {
        let slot = slots.entry(need.key.clone()).or_default();
        if slot.exclusive == 0 && slot.intents == 0 && slot.pin == 0 {
            slot.since = time;
            slot.wall = now;
        }
        match need.mode {
            Mode::Exclusive => slot.exclusive += 1,
            Mode::Intent => slot.intents += 1,
        }
    }
    Taken::Held(ordered)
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

#[allow(clippy::cast_precision_loss)]
fn filled(buckets: &HashMap<String, Bucket>, key: &str, capacity: f64, now: i64) -> f64 {
    let Some(bucket) = buckets.get(key) else { return capacity };
    capacity.min(bucket.tokens + ((now - bucket.at).max(0) as f64) * capacity / QUOTA_WINDOW_MS)
}

/// Whether a bucket holds what a use costs.
pub(crate) fn has_room(buckets: &HashMap<String, Bucket>, key: &str, cost: f64, capacity: f64, now: i64) -> bool {
    filled(buckets, key, capacity, now) >= cost
}

/// What a use costs taken from its bucket, when it holds that much.
pub(crate) fn take(buckets: &mut HashMap<String, Bucket>, key: &str, cost: f64, capacity: f64, now: i64) -> bool {
    let tokens = filled(buckets, key, capacity, now);
    if tokens < cost {
        return false;
    }
    let left = tokens - cost;
    // A bucket that is full again says nothing, so it is not kept.
    if left >= capacity {
        buckets.remove(key);
    } else {
        buckets.insert(key.to_string(), Bucket { tokens: left, at: now });
    }
    true
}
