//! A checkpoint (docs/spec/log.md, "A checkpoint"): what a server works out from the events, at one event, so that
//! opening a log reads the last one and the events after it. A map is kept as a list of pairs, each a list of its key,
//! a text, and its value, so any key, a token or a hash, is kept as it is.

use super::event::{Crossing, Delivery, PendingJob, crossing_of, crossing_value, list_of, record};
use crate::ordered::Ordered;
use crate::value::Value;
use crate::value::list::List;
use crate::value::personal::Forgotten;

/// What a checkpoint holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckpointData {
    /// The format of the log it was written in; 0 for one written before format 6, which did not say it.
    pub format: i64,
    /// The last event's number.
    pub seq: i64,
    /// Its time.
    pub time: i64,
    /// The next identity to hand out.
    pub next_id: i64,
    /// How many events come before it.
    pub events: i64,
    /// The version of each record its values are at, in one of a format before 6: a row says its own.
    pub schema: Ordered<i64>,
    /// The value of each name of the state an event wrote; one no event did is as the program starts it. A checkpoint
    /// of a format before 6 holds those too.
    pub shared: Ordered<Value>,
    /// The people of the devices, by the hash of each token.
    pub accounts: Ordered<Value>,
    /// Each gate's identity.
    pub gate_ids: Ordered<Value>,
    /// The keys a checkpoint of a log of format 3 kept, which go to the keys of the log and are not written again.
    pub legacy_keys: Ordered<String>,
    /// Whom the log forgot.
    pub forgotten: Forgotten,
    /// The jobs of `after` without a key that wait.
    pub pending: Vec<PendingJob>,
    /// The messages not yet settled.
    pub outbox: Vec<Crossing>,
    /// The messages sent and taken, by the name each key starts with, as `Sent::entries` says them.
    pub sent: Ordered<Vec<u8>>,
    /// Of a checkpoint of a format before 6, the hash of the arguments of each key of a message.
    pub cross_hash: Ordered<String>,
    /// The keys of the gates' calls already run, by gate and by the hour each was taken in.
    pub gate_hours: Vec<GateHour>,
    /// Of a checkpoint of a format before 6, the keys of the crossings settled, `cross\0...`, by their texts; and, of one
    /// written before the keys of gates were kept by the hour, those too, which a reader takes as taken at the
    /// checkpoint's time.
    pub gate_keys: Vec<String>,
    /// What each delivery let go of.
    pub released: Ordered<Vec<Vec<String>>>,
    /// Each message this log took from another.
    pub deliveries: Vec<Delivery>,
    /// Where each person's values are in the events before it, by the hex of the person.
    pub marks: Ordered<Vec<String>>,
    /// The event that answered each call, by its key.
    pub answered: Ordered<i64>,
    /// Of each hour a call was answered in, when it starts and the first event that answered one, so the time each was
    /// answered survives a restart to within the hour.
    pub answered_hours: Vec<(i64, i64)>,
    /// When each job of `every` last ran.
    pub every_last: Ordered<i64>,
}

/// The keys one gate took in one hour: when the hour starts, a multiple of `GATE_HOUR_MS` since the epoch, and the hash
/// of each key (`gate_key_hash`), so the time each was taken survives a restart to within the hour.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GateHour {
    /// The gate's name.
    pub gate: String,
    /// When the hour starts, in milliseconds since the epoch.
    pub start: i64,
    /// The hash of each key taken in it.
    pub keys: Vec<u128>,
}

/// The time the keys of a gate are kept by: an hour. A key is let go of with its hour, once the whole hour is older
/// than its gate keeps its keys: never before that time, at most an hour after.
pub const GATE_HOUR_MS: i64 = 3_600_000;

/// The hash a gate's key is kept by: the first 16 bytes of the SHA-256 of what its sender keyed it with, `evt_1` of
/// `stripe\0evt_1`, so two keys are one only as two texts are, and a gate renamed keeps its keys.
#[must_use]
pub fn gate_key_hash(key: &str) -> u128 {
    let mut hash = crate::hash::Sha256::new();
    hash.update(key.as_bytes());
    let digest = hash.finish();
    let mut first = [0u8; 16];
    first.copy_from_slice(&digest[..16]);
    u128::from_be_bytes(first)
}

fn hour_value(hour: &GateHour) -> Value {
    record(vec![
        ("gate", Value::text(hour.gate.as_str())),
        ("start", Value::Int(hour.start)),
        ("keys", Value::List(hour.keys.iter().map(|key| Value::Id(key.to_be_bytes())).collect())),
    ])
}

fn hour_of(value: &Value) -> GateHour {
    GateHour {
        gate: text(value.field("gate")),
        start: int(value.field("start")),
        keys: value
            .field("keys")
            .map_or(List::empty(), Value::items)
            .iter()
            .filter_map(|key| if let Value::Id(bytes) = key { Some(u128::from_be_bytes(*bytes)) } else { None })
            .collect(),
    }
}

fn texts(items: &[String]) -> Value {
    Value::List(items.iter().map(|item| Value::text(item.as_str())).collect())
}

fn texts_of(value: Option<&Value>) -> Vec<String> {
    value
        .map_or(List::empty(), Value::items)
        .iter()
        .filter_map(|item| if let Value::Text(text) = item { Some(text.to_string()) } else { None })
        .collect()
}

fn int(value: Option<&Value>) -> i64 {
    if let Some(Value::Int(n)) = value { *n } else { 0 }
}

fn text(value: Option<&Value>) -> String {
    if let Some(Value::Text(text)) = value { text.to_string() } else { String::new() }
}

fn pairs<T>(map: &Ordered<T>, value: impl Fn(&T) -> Value) -> Value {
    Value::List(map.iter().map(|(key, item)| Value::List(vec![Value::text(key), value(item)].into())).collect())
}

fn unpair<T>(value: Option<&Value>, read: impl Fn(&Value) -> T) -> Ordered<T> {
    let mut out = Ordered::default();
    for pair in value.map_or(List::empty(), Value::items) {
        let items = pair.items();
        if let (Some(Value::Text(key)), Some(item)) = (items.get(0), items.get(1)) {
            out.insert(key.to_string(), read(item));
        }
    }
    out
}

fn job(job: &PendingJob) -> Value {
    let mut fields = vec![
        ("name", Value::text(job.name.as_str())),
        ("args", Value::List(job.args.clone().into())),
        ("at", Value::Int(job.at)),
        ("owner", job.owner.as_deref().map_or(Value::None, Value::text)),
    ];
    if let Some(tenant) = &job.tenant {
        fields.push(("tenant", tenant.clone()));
    }
    if let Some((seq, ord)) = job.sent {
        fields.push(("seq", Value::Int(seq)));
        fields.push(("ord", Value::Int(ord)));
    }
    record(fields)
}

fn job_of(value: &Value) -> PendingJob {
    PendingJob {
        name: text(value.field("name")),
        args: list_of(value.field("args")),
        at: int(value.field("at")),
        owner: match value.field("owner") {
            Some(Value::Text(owner)) => Some(owner.to_string()),
            _ => None,
        },
        tenant: value.field("tenant").cloned(),
        sent: match (value.field("seq"), value.field("ord")) {
            (Some(Value::Int(seq)), Some(Value::Int(ord))) => Some((*seq, *ord)),
            _ => None,
        },
    }
}

/// The value a checkpoint is written as.
#[must_use]
pub fn checkpoint_value(data: &CheckpointData) -> Value {
    let deliveries = data
        .deliveries
        .iter()
        .map(|delivery| {
            record(vec![("key", Value::text(delivery.key.as_str())), ("subjects", texts(&delivery.subjects))])
        })
        .collect();
    record(vec![
        ("k", Value::text("checkpoint")),
        ("format", Value::Int(data.format)),
        ("seq", Value::Int(data.seq)),
        ("time", Value::Int(data.time)),
        ("next", Value::Int(data.next_id)),
        ("events", Value::Int(data.events)),
        ("shared", pairs(&data.shared, Clone::clone)),
        ("accounts", pairs(&data.accounts, Clone::clone)),
        ("gates", pairs(&data.gate_ids, Clone::clone)),
        ("forgotten", data.forgotten.value(false)),
        ("returned", data.forgotten.value(true)),
        ("pending", Value::List(data.pending.iter().map(job).collect())),
        ("outbox", Value::List(data.outbox.iter().map(crossing_value).collect())),
        ("sent", pairs(&data.sent, |keys| Value::Bytes(keys.as_slice().into()))),
        ("crossHash", pairs(&data.cross_hash, |hash| Value::text(hash.as_str()))),
        ("gateHours", Value::List(data.gate_hours.iter().map(hour_value).collect())),
        ("gateKeys", texts(&data.gate_keys)),
        ("released", pairs(&data.released, |sets| Value::List(sets.iter().map(|set| texts(set)).collect()))),
        ("deliveries", Value::List(deliveries)),
        ("marks", pairs(&data.marks, |marks| texts(marks))),
        ("answered", pairs(&data.answered, |n| Value::Int(*n))),
        (
            "answeredHours",
            Value::List(
                data.answered_hours
                    .iter()
                    .map(|(start, seq)| Value::List(vec![Value::Int(*start), Value::Int(*seq)].into()))
                    .collect(),
            ),
        ),
        ("everyLast", pairs(&data.every_last, |n| Value::Int(*n))),
    ])
}

/// What a checkpoint holds, read back from its value; none of a value that is not a checkpoint.
#[must_use]
pub fn checkpoint_of(value: &Value) -> Option<CheckpointData> {
    if text(value.field("k")) != "checkpoint" {
        return None;
    }
    let field = |name: &str| value.field(name);
    Some(CheckpointData {
        format: int(field("format")),
        seq: int(field("seq")),
        time: int(field("time")),
        next_id: int(field("next")),
        events: int(field("events")),
        schema: unpair(field("schema"), |n| int(Some(n))),
        shared: unpair(field("shared"), Clone::clone),
        accounts: unpair(field("accounts"), Clone::clone),
        gate_ids: unpair(field("gates"), Clone::clone),
        legacy_keys: unpair(field("keys"), |key| text(Some(key))),
        forgotten: {
            let mut forgotten = Forgotten::default();
            forgotten.said_in(value, int(field("seq")));
            forgotten
        },
        pending: field("pending").map_or(List::empty(), Value::items).iter().map(job_of).collect(),
        outbox: field("outbox").map_or(List::empty(), Value::items).iter().map(crossing_of).collect(),
        sent: unpair(field("sent"), |keys| if let Value::Bytes(keys) = keys { keys.to_vec() } else { Vec::new() }),
        cross_hash: unpair(field("crossHash"), |hash| text(Some(hash))),
        gate_hours: field("gateHours").map_or(List::empty(), Value::items).iter().map(hour_of).collect(),
        gate_keys: texts_of(field("gateKeys")),
        released: unpair(field("released"), |sets| sets.items().iter().map(|set| texts_of(Some(set))).collect()),
        deliveries: field("deliveries")
            .map_or(List::empty(), Value::items)
            .iter()
            .map(|item| Delivery { key: text(item.field("key")), subjects: texts_of(item.field("subjects")) })
            .collect(),
        marks: unpair(field("marks"), |marks| texts_of(Some(marks))),
        answered: unpair(field("answered"), |n| int(Some(n))),
        answered_hours: field("answeredHours")
            .map_or(List::empty(), Value::items)
            .iter()
            .map(|pair| (int(pair.items().get(0)), int(pair.items().get(1))))
            .collect(),
        every_last: unpair(field("everyLast"), |n| int(Some(n))),
    })
}

#[cfg(test)]
mod tests {
    use super::{CheckpointData, GateHour, checkpoint_of, checkpoint_value, gate_key_hash};
    use crate::value::Value;

    #[test]
    fn the_keys_of_the_gates_are_read_back_by_the_hour_with_their_hashes() {
        let data = CheckpointData {
            time: 7,
            gate_hours: vec![GateHour {
                gate: "stripe".into(),
                start: 3_600_000,
                keys: vec![gate_key_hash("evt_1"), 1],
            }],
            gate_keys: vec!["cross\0place|n\0k".into()],
            ..CheckpointData::default()
        };
        assert_eq!(checkpoint_of(&checkpoint_value(&data)), Some(data));
        assert_ne!(gate_key_hash("evt_1"), gate_key_hash("evt_2"));
    }

    #[test]
    fn a_checkpoint_written_before_the_hours_keeps_its_keys_by_their_texts() {
        let earlier = crate::log::event::record(vec![
            ("k", Value::text("checkpoint")),
            ("time", Value::Int(20)),
            ("gateKeys", Value::List(vec![Value::text("stripe\0evt_1"), Value::text("cross\0a")].into())),
        ]);
        let read = checkpoint_of(&earlier).expect("a checkpoint");
        assert!(read.gate_hours.is_empty());
        assert_eq!(read.gate_keys, vec!["stripe\0evt_1".to_string(), "cross\0a".to_string()]);
    }
}
