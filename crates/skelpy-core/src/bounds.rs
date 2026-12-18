//! The bounds of a program (docs/design-limits.md, rules 8 and 18): each number with the default it has when the program
//! says none, and the line no program crosses. A program writes a bound where it applies, on its flow, its effect, its
//! `declassify`, its secret, its gate, or its log; what is bounded stays bounded whatever it writes. A floor keeps a
//! person safe, and a ceiling keeps the machine for every caller.

/// The rows a window holds of a flow that says no `limit`.
pub const FLOW_ROWS: i64 = 100;
/// The most rows a window holds of a flow, whatever its `limit`: a window never holds a whole table.
pub const FLOW_ROWS_MOST: i64 = 1000;

/// The most items a `for` in an effect walks: each may send a message, and a caller has at most 100 waiting.
pub const FOR_ITEMS_MOST: i64 = 100;

/// The bytes an effect's commit writes, and keeps of what other systems answered it, when it says no `commits`.
pub const COMMIT_BYTES: i64 = 64 << 10;
/// The fewest an effect may say: a size is written in whole KiB.
pub const COMMIT_BYTES_LEAST: i64 = 1 << 10;
/// The most an effect may say: one commit is one event, sent to every window it reaches.
pub const COMMIT_BYTES_MOST: i64 = 1 << 20;

/// How long a call waits behind another for what its effect holds, in milliseconds, when the effect says no `waits`.
pub const WAIT_MS: i64 = 1000;
/// The longest an effect may say: a call that waits holds its caller's window.
pub const WAIT_MS_MOST: i64 = 10_000;

/// How long a model is waited for, when its secret says no `waits`.
pub const MODEL_WAIT_MS: i64 = 60_000;
/// The longest a model's secret may say.
pub const MODEL_WAIT_MS_MOST: i64 = 300_000;
/// How long a service over HTTP is waited for, when its secret says no `waits`.
pub const SERVICE_WAIT_MS: i64 = 10_000;
/// The longest a service's secret may say.
pub const SERVICE_WAIT_MS_MOST: i64 = 60_000;

/// The rows a `declassify` counts at least, and by which a new release differs from each before it, when it says no
/// number.
pub const DECLASSIFY_ROWS: i64 = 5;
/// The fewest a `declassify` may say: fewer can be read back to one of them.
pub const DECLASSIFY_ROWS_LEAST: i64 = 3;

/// How long the id of a call that committed is kept, so the call is answered again and not run again when its window
/// sends it once more: thirty days, longer than a window stays away with a call it did not hear the answer of. Past it,
/// the id is let go of, so the memory and the checkpoints of a server that runs long do not hold every call it ever
/// answered.
pub const CALL_IDS_KEPT_MS: i64 = 30 * 86_400_000;

/// How long a gate keeps the keys of the messages it took, when it says no `keep`: as long as the ids of calls.
pub const GATE_KEEP_MS: i64 = CALL_IDS_KEPT_MS;
/// The shortest a gate may say: another system sends a message again for hours or days.
pub const GATE_KEEP_MS_LEAST: i64 = 86_400_000;

/// The shortest a program may keep its log's events that hold nothing of a person's: as long as the ids of calls and
/// the keys of gates are kept, so a call sent again finds its answer in the log.
pub const LOG_KEEP_MS_LEAST: i64 = CALL_IDS_KEPT_MS;

/// A duration the parser read, in milliseconds, as a whole number: every duration is written in whole units.
#[must_use]
pub fn whole_ms(duration: f64) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    let ms = duration.round() as i64;
    ms
}

/// A size as a program writes it: `64.kib`, `1.mib`, or its bytes when it is not a whole KiB.
#[must_use]
pub fn written_size(bytes: i64) -> String {
    if bytes != 0 && bytes % (1 << 20) == 0 {
        format!("{}.mib", bytes >> 20)
    } else if bytes != 0 && bytes % (1 << 10) == 0 {
        format!("{}.kib", bytes >> 10)
    } else {
        format!("{bytes} bytes")
    }
}

/// A duration as a program writes it, in the largest unit it is a whole number of: `10.s`, `5.min`, `30.days`.
#[must_use]
pub fn written_duration(ms: i64) -> String {
    const UNITS: [(i64, &str); 4] = [(86_400_000, "days"), (60_000, "min"), (1000, "s"), (1, "ms")];
    let (size, unit) = UNITS.into_iter().find(|(size, _)| ms != 0 && ms % size == 0).unwrap_or((1, "ms"));
    let n = ms / size;
    if unit == "days" && n == 1 { "1.day".to_string() } else { format!("{n}.{unit}") }
}
