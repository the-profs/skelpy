//! The bounds of a program (docs/design-limits.md, rules 8 and 18): each number with the default it has when the program
//! says none, and the line no program crosses. A program writes a bound where it applies, on its flow, its effect, its
//! `declassify`, its secret, its gate, or its log; what is bounded stays bounded whatever it writes. A floor keeps a
//! person safe, and a ceiling keeps the machine for every caller. The bounds no program sets, the quotas of a caller
//! and what a server reads of a window, a gate, a database, or another system, are here too, each in step with the
//! ones a program sets: every bound of Skelpy is a number of this file.

/// The rows a window holds of a flow that says no `limit`.
pub const FLOW_ROWS: i64 = 100;
/// The most rows a window holds of a flow, whatever its `limit`: a window never holds a whole table.
pub const FLOW_ROWS_MOST: i64 = 1000;
/// The most rows a window holds of a flow drawn inside the rows of another, of all those rows together.
pub const NESTED_ROWS_MOST: i64 = 10_000;

/// The most items a `for` in an effect walks: each may send a message, and a caller has at most 100 waiting.
pub const FOR_ITEMS_MOST: i64 = 100;

/// The bytes an effect's commit writes, and keeps of what other systems answered it, when it says no `commits`.
pub const COMMIT_BYTES: i64 = 64 << 10;
/// The fewest an effect may say: a size is written in whole KiB.
pub const COMMIT_BYTES_LEAST: i64 = 1 << 10;
/// The most an effect may say: one commit is one event, sent to every window it reaches.
pub const COMMIT_BYTES_MOST: i64 = 1 << 20;
/// The most bytes of one value a call works out and gives back, sends in a message, gives another effect or another
/// system, or tells a window: sixteen of the largest commit, as much as a caller sends in an hour. A list doubled in a
/// loop is soon more than any of them could read.
pub const GIVEN_BYTES_MOST: usize = 16 << 20;
/// The most bytes of one text, or of one value of `Bytes`, that a program works out, on the way too: as many as it may
/// give, as a longer one could go nowhere.
pub const TEXT_BYTES_MOST: usize = GIVEN_BYTES_MOST;

/// The steps the pures and the expressions of one call of an effect take, when it says no `steps`: a turn of a loop, a
/// call of a pure or of a function, an operation that takes as long as sixteen additions, or an item or 64 bytes that
/// one reads or makes is one. A server runs one call at a time, so a loop that does not end, or one over what a caller
/// sent, would hold every other. They take from a tenth of a second to about one.
pub const STEPS: i64 = 10_000_000;
/// The fewest an effect may say.
pub const STEPS_LEAST: i64 = 1_000;
/// The most an effect may say: from one second to some thirty, in which no other call runs.
pub const STEPS_MOST: i64 = 100_000_000;
/// The steps of an evaluation that no effect makes, and so no header bounds: a flow, a view, an invariant, a shared's
/// start, and what a window draws at one time.
#[allow(clippy::cast_sign_loss)]
pub const READ_STEPS: u64 = STEPS as u64;
/// How many calls of pures and functions may be inside one another.
pub const CALLS_DEEP: usize = 100_000;
/// How many values the pures and functions being run may hold in all, their arguments, their names, and what they work
/// out on the way: about 24 MiB.
pub const VALUES_HELD: usize = 1 << 20;

/// How many values a pure, or a line of an effect, may hold at one time as it is written: its names, and the items of a
/// tuple, of a call, or of a text it is working out. A frame counts its places in 16 bits, and what a function holds of
/// the names around it is there twice.
pub const HELD_AT_ONCE: usize = 30_000;

/// How long a call waits behind another for what its effect holds, in milliseconds, when the effect says no `waits`.
pub const WAIT_MS: i64 = 1000;
/// The longest an effect may say: a call that waits holds its caller's window.
pub const WAIT_MS_MOST: i64 = 10_000;

/// The most answers of other systems one call is run again with: a call that asks for one more fails `busy`.
pub const CALL_ASKS_MOST: usize = 32;
/// The most asks of one call that are with other systems at once: what it asks beside them goes as each is answered.
pub const ASKS_AT_ONCE: usize = 8;
/// As many asks of all the calls together as are with other systems at once while a call may still have more than one
/// there: past it each call that waits has one, so with as many calls as may wait every ask has a thread of its own.
pub const ASKS_AT_ONCE_MOST: usize = 128;
/// The most calls of one caller that wait for other systems at once: one more fails `busy`, so a caller's slow calls
/// do not hold the threads that ask for every other caller.
pub const WAITING_CALLS_PER_CALLER: usize = 8;
/// The most calls of all callers that wait for other systems at once, each asking on a thread of its own.
pub const WAITING_CALLS_MOST: usize = 256;
/// How many of the clock's calls, the jobs of `after`, the messages, and the runs of `every`, wait at once for one model
/// or service: the others begin as each ends, in the order they are due.
pub const JOBS_ASKING_A_SERVICE: usize = 32;
/// The same for a database, which has fewer connections to give, and gives some of them to the calls of windows.
pub const JOBS_ASKING_A_DATABASE: usize = 8;
/// How many of the clock's calls wait for other systems at once: the others that may wait are left to the windows.
pub const JOBS_ASKING_MOST: usize = 128;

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
/// The most a `declassify` may say: a million rows, more than a collection a call folds over holds, so a number past
/// it is a mistake that would never let a total out, and not a threshold.
pub const DECLASSIFY_ROWS_MOST: i64 = 1_000_000;
/// How long after the last release of a collection the next one may be, so a total is not published at each row that
/// comes and read back to it by time. A program does not set it.
pub const DECLASSIFY_EVERY_MS: i64 = 60_000;

/// How many times a model or a service is asked for one answer, the first included, when it was busy or could not be
/// reached: a read changes nothing there. A post is asked once, since it could be done twice.
pub const ASK_ATTEMPTS: u32 = 3;
/// How long before a model or a service is asked again, twice as long before each next time.
pub const ASK_AGAIN_MS: i64 = 500;
/// How long a database over the network is waited for to connect, and for each answer it sends: a statement runs for
/// `STATEMENT_MS` at most there, so the answer is a guard against a server that stopped, not the time a query takes.
pub const DATABASE_CONNECT_MS: i64 = 5_000;
/// How long a database is waited for each answer it sends.
pub const DATABASE_ANSWER_MS: i64 = 60_000;
/// How long a statement runs in PostgreSQL or MySQL before the database stops it.
pub const STATEMENT_MS: u64 = 5_000;
/// The most rows a query of a database gives, and the most items a list of an answer holds: as many as a flow shows.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const QUERY_ROWS: usize = FLOW_ROWS_MOST as usize;
/// The most an answer of a model or a service holds, in bytes: the most an event keeps of what other systems answered
/// a call, which is what its effect `commits`. An answer longer than any event could keep is not read further.
#[allow(clippy::cast_sign_loss)]
pub const ANSWER_BYTES: u64 = COMMIT_BYTES_MOST as u64;

/// The longest one ask of a model or a service takes when it is waited for `wait_ms` each time: every attempt, and the
/// pauses between them.
#[must_use]
pub fn ask_ms(wait_ms: i64) -> i64 {
    let attempts = i64::from(ASK_ATTEMPTS);
    let pauses = ASK_AGAIN_MS * ((1_i64 << (ASK_ATTEMPTS - 1)) - 1);
    attempts.saturating_mul(wait_ms).saturating_add(pauses)
}

/// The longest one ask of a database over the network takes: its connection, and its answer.
pub const DATABASE_ASK_MS: i64 = DATABASE_CONNECT_MS + DATABASE_ANSWER_MS;

/// The longest a call of an effect takes from when it is made to its answer, when it waits behind another for
/// `queue_wait_ms` at most and each system it may ask takes `ask_ms` at most: it waits behind another, then for each
/// answer it may ask, `CALL_ASKS_MOST` of them, and behind another again when it is run with it. A node of a cluster
/// waits this long for the call it sent to the node of its domain.
#[must_use]
pub fn call_ms(queue_wait_ms: i64, ask_ms: Option<i64>) -> i64 {
    let asks = i64::try_from(CALL_ASKS_MOST).unwrap_or(i64::MAX);
    let each = ask_ms.map_or(0, |ask| asks.saturating_mul(ask.saturating_add(queue_wait_ms)));
    queue_wait_ms.saturating_add(each)
}

/// The jobs of `after` a caller may have waiting: as many as a `for` sends.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const AFTER_QUOTA: usize = FOR_ITEMS_MOST as usize;
/// The calls a caller may make in an hour.
pub const CALL_QUOTA: i64 = 10_000;
/// The bytes of arguments a caller may send in an hour: sixteen of the largest commit, so a call that writes all an
/// effect may commit, `commits 1.mib`, is one a caller can make.
pub const BYTE_QUOTA: i64 = 16 * COMMIT_BYTES_MOST;
/// The most a window sends in one frame, and a gate is sent in one message with its key, in bytes: the largest commit,
/// and as much again for the JSON it is written in and the call around it, so a call that writes all an effect may
/// commit is one a window or another system can send. A frame larger is not from a window of this program, and closes
/// it before it is read.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const MESSAGE_BYTES: usize = 2 * COMMIT_BYTES_MOST as usize;
/// The most bytes of a value a window sets, which the server keeps for as long as the window is open.
pub const WINDOW_VALUE_MOST: usize = 64 << 10;
/// So long an address at most, as a window says it: what a server or a proxy on the way to one reads of a request.
/// A window does not go where the address is longer.
pub const ADDRESS_MOST: usize = 8 << 10;

/// How long the id of a call that committed is kept, so the call is answered again and not run again when its window
/// sends it once more: thirty days, longer than a window stays away with a call it did not hear the answer of. Past it,
/// the id is let go of, so the memory and the checkpoints of a server that runs long do not hold every call it ever
/// answered. It is let go of sooner, and nearly always is, once the window says it heard the answer.
pub const CALL_IDS_KEPT_MS: i64 = 30 * 86_400_000;
/// How many answers a window says it heard in one message, and a server reads of one: the others are said in the next.
pub const HEARD_AT_ONCE: usize = 64;
/// How many calls a server sent to other nodes it remembers for one window until the window says it heard their answers,
/// to tell those nodes: the id of one more is kept there its thirty days.
pub const HEARD_AWAY_MOST: usize = 1024;
/// The most cores a server alone runs its domains on, `SKELPY_CORES`.
pub const CORES_MOST: usize = 64;

/// How long a gate keeps the keys of the messages it took, when it says no `keep`: as long as the ids of calls.
pub const GATE_KEEP_MS: i64 = CALL_IDS_KEPT_MS;
/// The shortest a gate may say: another system sends a message again for hours or days.
pub const GATE_KEEP_MS_LEAST: i64 = 86_400_000;
/// The longest a gate may say: a year. A server holds each key its gates took for as long as they keep them, so the
/// keep bounds its memory and its checkpoints by what came in that time; a year is past any schedule by which a system
/// sends a message again, a retry that waits days or a reconciliation at the end of a month, a quarter, or a year, and
/// a message sent again after a year is one its sender has had a year to know the answer of.
pub const GATE_KEEP_MS_MOST: i64 = 365 * 86_400_000;

/// How long a log remembers the key of a message it sent, `after 0.ms charge(id) key id`, from when it was last sent or
/// taken: as long as the longest a gate may say. In that time the same key is the same message, and is not sent again;
/// after it, it is a new one. It bounds what a server holds of its messages by those of a year.
pub const MESSAGE_KEEP_MS: i64 = GATE_KEEP_MS_MOST;

/// The shortest a program may keep its log's events that hold nothing of a person's: as long as the ids of calls are
/// kept, so a call sent again finds its answer in the log. The keys of gates are not read from the events a log lets
/// go of: a checkpoint keeps them, with the hour each was taken in, whatever the log keeps.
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

/// A count as a program writes it, its digits in threes: `50_000_000`.
#[must_use]
pub fn written_count(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let first = (digits.len() - 1) % 3 + 1;
    let threes = digits.as_bytes()[first..].chunks(3).map(|three| String::from_utf8_lossy(three));
    let sign = if n < 0 { "-" } else { "" };
    std::iter::once(std::borrow::Cow::Owned(format!("{sign}{}", &digits[..first])))
        .chain(threes)
        .collect::<Vec<_>>()
        .join("_")
}

// The bounds no program sets are in step with those it sets, held when the core compiles: a call that writes all its
// effect may commit is within a caller's quota of bytes, and a window and a gate can send it; an answer is no larger
// than what an event keeps.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
const _: () = {
    assert!(BYTE_QUOTA % COMMIT_BYTES_MOST == 0 && BYTE_QUOTA >= 2 * COMMIT_BYTES_MOST);
    assert!(MESSAGE_BYTES > COMMIT_BYTES_MOST as usize);
    assert!(ANSWER_BYTES == COMMIT_BYTES_MOST as u64);
};
