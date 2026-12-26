//! What a simulated server asks of other systems (docs/design/tests.md): as on a server, a call that asks a model, a
//! service, or a database waits off the world and is run again with the answer, and a write to a database is on its way
//! until it is answered. The seed chooses when each answer comes, and so what commits before it; whether the system
//! did what it was asked long before; and what a server that stops meanwhile never hears.

use super::simulate::Random;
use super::{Outcome, Thrown, World};
use crate::outside::{Answer, Ask, Fault};

/// What a server asked and was not answered yet.
#[derive(Default)]
pub(super) struct Awaited {
    asked: Vec<Asked>,
    // Where the server's log was before the last step that may have ended a call of a line.
    logged: usize,
    // The steps since they were last said.
    said: Vec<String>,
}

struct Asked {
    ticket: u64,
    // The system, and what asked it: the effect of a call, or a write to a database.
    system: String,
    by: String,
    // When its answer comes at the latest, since a server waits for it no longer.
    until: i64,
    done: Done,
}

// Whether the system did what it was asked, and its answer is on the way back.
enum Done {
    Not(Box<Ask>),
    Did(Result<Answer, Fault>),
}

impl Awaited {
    /// Whether nothing is on its way.
    pub(super) fn is_empty(&self) -> bool {
        self.asked.is_empty()
    }

    /// The steps taken since this was last asked, in order.
    pub(super) fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.said)
    }

    /// What the world asked since the last step is on its way. Every other is done as it is sent, and the world hears of
    /// it later.
    pub(super) fn take(&mut self, world: &mut World, roll: &mut Random) {
        for (ticket, ask) in world.take_asks() {
            let (system, by) = world.asked_of(ticket).unwrap_or_default();
            let longest = world.prog.secret(&system).and_then(skelpy_core::syntax::ast::Secret::ask_ms).unwrap_or(0);
            self.said.push(format!("{by} asks {system}"));
            let done = if roll.below(2) == 0 { Done::Did(ask.perform()) } else { Done::Not(Box::new(ask)) };
            self.asked.push(Asked { ticket, system, by, until: world.st.time + longest, done });
        }
    }

    // An answer comes, and what waited for it goes on.
    fn give(&mut self, world: &mut World, roll: &mut Random, at: usize) -> Result<(), Thrown> {
        let Asked { ticket, system, by, done, .. } = self.asked.remove(at);
        self.logged = world.logs.lines.len();
        let answer = match done {
            Done::Not(ask) => ask.perform(),
            Done::Did(answer) => answer,
        };
        self.said.push(match &answer {
            Ok(_) => format!("{system} answers {by}"),
            Err(fault) => format!("{system} fails {by}: {}", fault.why),
        });
        world.answered(ticket, answer);
        // A job of the clock that waited for as many as ask at once begins as one of them ends.
        world.run_due()?;
        self.take(world, roll);
        Ok(())
    }

    /// One answer comes, which the seed picks.
    ///
    /// # Errors
    /// When what falls due then stops with a mistake the program cannot answer.
    pub(super) fn answer(&mut self, world: &mut World, roll: &mut Random) -> Result<(), Thrown> {
        let at = roll.below(self.asked.len());
        self.give(world, roll, at)
    }

    /// The clock moves on, and what falls due runs, each at its time. What asks another system then waits for it while
    /// the clock goes on, and is answered at any time until it is waited for no longer.
    ///
    /// # Errors
    /// When what falls due stops with a mistake the program cannot answer.
    pub(super) fn move_on(&mut self, world: &mut World, roll: &mut Random, ms: i64) -> Result<(), Thrown> {
        let end = world.st.time + ms;
        loop {
            let until = self.asked.iter().map(|asked| asked.until).min().map_or(end, |until| until.min(end));
            world.advance_to(until, true)?;
            self.take(world, roll);
            while !self.asked.is_empty() {
                let late = self.asked.iter().position(|asked| asked.until <= world.st.time);
                if late.is_none() && roll.below(2) == 0 {
                    break;
                }
                let at = late.unwrap_or_else(|| roll.below(self.asked.len()));
                self.give(world, roll, at)?;
            }
            if world.st.time >= end {
                return Ok(());
            }
        }
    }

    /// The server stops, and starts again from its log. What was on its way is not heard of again, done or not; what was
    /// due when it stopped runs; and the call of a line that waited is sent again by who made it.
    ///
    /// # Errors
    /// When what falls due then stops with a mistake the program cannot answer.
    pub(super) fn restart(&mut self, world: &mut World, roll: &mut Random) -> Result<(), Thrown> {
        for Asked { system, by, done, .. } in std::mem::take(&mut self.asked) {
            self.said.push(match done {
                Done::Did(_) => format!("{system} did what {by} asked, and is not heard"),
                Done::Not(_) => format!("what {by} asks does not reach {system}"),
            });
        }
        let waits = world.sent_by_line();
        *world = world.restarted();
        world.ask_off_world();
        self.logged = world.logs.lines.len();
        world.run_due()?;
        if let Some(sent) = waits {
            self.said.push(format!("{} is called again", sent.effect()));
            world.send_again(sent);
        }
        self.take(world, roll);
        Ok(())
    }

    /// How the call of a line ended, by the line's number, once it has: with what the server's log said then.
    pub(super) fn ended(&self, world: &mut World, line: u64) -> Option<(Outcome, Vec<String>)> {
        let ended = world.take_woken().into_iter().find(|woken| woken.replies.contains(&line))?;
        let from = self.logged.min(world.logs.lines.len());
        Some((ended.outcome, world.logs.lines.split_off(from)))
    }
}
