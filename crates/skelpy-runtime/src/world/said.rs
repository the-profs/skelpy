//! The server's log: what a server says of what it could not do, was refused, or did on its own, a line each on its
//! standard error and kept for its operator to read. A server's line begins with its time, and one it says again within
//! a minute is counted and not said, so a system that is down, or a flood of requests, does not hide the rest.

use super::World;
use skelpy_core::text::counted;
use skelpy_core::zones::iso_instant;
use std::collections::{HashMap, HashSet, VecDeque};

// The most lines a world keeps.
const KEPT: usize = 1000;
// How long a line said again is counted for.
const MINUTE: i64 = 60_000;
// The most lines counted at once: past them, one said again is said.
const COUNTED: usize = 1000;

/// The lines of the server's log, the last thousand, each also said on standard error when `echo` is on.
pub struct ServerLog {
    /// The lines.
    pub lines: Vec<String>,
    /// Whether each goes to standard error.
    pub echo: bool,
    /// What a server's lines say their times by; those of a command and of a test say none.
    pub clock: Option<fn() -> i64>,
    // The lines said in the last minute, by what they are of, in the order they were said, and how many more there were.
    recent: VecDeque<(i64, String)>,
    more: HashMap<String, More>,
    // Why each effect, or each write to a database, last did not run.
    why: HashMap<String, String>,
}

// How many more there were of a line, and of whom, when it is of callers.
#[derive(Default)]
struct More {
    count: usize,
    callers: HashSet<String>,
}

impl Default for ServerLog {
    fn default() -> ServerLog {
        ServerLog {
            lines: Vec::new(),
            echo: true,
            clock: None,
            recent: VecDeque::new(),
            more: HashMap::new(),
            why: HashMap::new(),
        }
    }
}

impl ServerLog {
    // A line said, with its time when a clock is given.
    fn put(&mut self, line: &str) {
        let line = match self.clock {
            Some(clock) => format!("{} {line}", iso_instant(clock())),
            None => line.to_string(),
        };
        if self.echo {
            crate::said::err(format_args!("{line}\n"));
        }
        self.lines.push(line);
        if self.lines.len() > KEPT {
            let cut = self.lines.len() - KEPT;
            self.lines.drain(..cut);
        }
    }

    // What was counted of the lines said more than a minute ago.
    fn past(&mut self, now: i64) {
        while self.recent.front().is_some_and(|(since, _)| now - since >= MINUTE) {
            let Some((_, of)) = self.recent.pop_front() else { break };
            let Some(More { count, callers }) = self.more.remove(&of).filter(|more| more.count > 0) else { continue };
            let by =
                if callers.is_empty() { String::new() } else { format!(", by {}", counted(callers.len(), "caller")) };
            self.put(&format!("{of}, {} in the minute after{by}", counted(count, "more time")));
        }
    }

    // A line said once a minute for what it is of, those between counted, with who made each when it is of a caller; or
    // each time, by a world without a clock.
    fn say(&mut self, now: Option<i64>, of: String, caller: Option<String>, line: impl FnOnce() -> String) {
        if let Some(now) = now {
            self.past(now);
            if let Some(more) = self.more.get_mut(&of) {
                more.count += 1;
                more.callers.extend(caller);
                return;
            }
            if self.recent.len() < COUNTED {
                self.more.insert(of.clone(), More::default());
                self.recent.push_back((now, of));
            }
        }
        self.put(&line());
    }

    /// What a server kept of the log of the world that ran before, in the same process, with what this one said as it
    /// opened after it.
    pub(crate) fn go_on(&mut self, before: &mut ServerLog) {
        let own = std::mem::take(&mut self.lines);
        *self = std::mem::take(before);
        self.lines.extend(own);
    }

    /// Why what waits to run again did not, as the log last said.
    pub(crate) fn why(&self, name: &str) -> Option<&str> {
        self.why.get(name).map(String::as_str)
    }
}

impl World {
    /// A line of the server's log.
    pub fn server_log(&mut self, line: impl Into<String>) {
        let line = line.into();
        self.logs.say(self.wall(), line.clone(), None, || line);
    }

    /// Why an effect, or a write to a database, did not run, said of what it is `of` and kept as why it waits when it
    /// does.
    pub(crate) fn say_why(&mut self, name: &str, of: &str, why: String) {
        // One that says what it is of itself does not say it twice.
        let named = why.strip_prefix(of).is_some_and(|rest| rest.starts_with(' '));
        self.server_log(if named { why.clone() } else { format!("{of}: {why}") });
        self.logs.why.insert(name.to_string(), why);
    }

    /// A call its `allow` refused: a world with a clock says so once a minute for each effect, with how many more there
    /// were, and of how many callers; a test expects it.
    pub(crate) fn say_refused(&mut self, effect: &str, caller: &str, who: &str) {
        let now = self.wall();
        if now.is_none() {
            return;
        }
        let of = format!("refused {effect}");
        self.logs
            .say(now, of, Some(caller.to_string()), || format!("refused {effect}: its allow does not hold for {who}"));
    }
}
