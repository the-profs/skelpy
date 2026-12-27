//! A bench of a program, `bench "..." for each (cards in [5, 52]) { ... measure { ... } ... }` (docs/design/tests.md):
//! what a turn of the lines it measures takes, with each of the values it names. The lines before them are run once, and
//! each turn starts from the state they left, whatever the turn before wrote; those after them say what is so once they
//! have run.

use super::compile::{Sk, St, TestCode};
use super::scope::Mode;
use super::test::{Stopped, Tests};
use super::{Ids, World};
use crate::THREAD_STACK;
use skelpy_core::errors::Span;
use skelpy_core::log::event::event_value;
use skelpy_core::log::rows::rows_known;
use skelpy_core::value::{Value, codec};
use std::time::{Duration, Instant};

/// What a bench came to with some of its values.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    /// Its name.
    pub bench: String,
    /// Each value it was measured with, by its name, as a program writes it.
    pub with: Vec<(String, String)>,
    /// What a turn of its lines costs, or why it stopped.
    pub came_to: Result<Cost, Stopped>,
}

/// What a turn of the lines that a bench measures costs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cost {
    /// The time that half of the turns take no more than, in nanoseconds.
    pub median: f64,
    /// The lowest of the medians of its rounds, and the highest: how far another measure of the same lines may come out
    /// from this one.
    pub range: (f64, f64),
    /// How many steps it computes, the same on every machine.
    pub steps: u64,
    /// How many bytes of events it adds to the log.
    pub logged: usize,
    /// How many turns were measured.
    pub turns: u64,
}

/// How many times the benches of a program take turns: a machine that is slow for a while is slow with every one of them
/// for a round, and not with one of them for all of its time.
const ROUNDS: u32 = 5;

/// How many times as long as its turns a round may take, with what each of them starts from.
const BESIDE: u32 = 4;

/// The least time that is taken of lines too quick for the clock to tell one turn from another: more turns are taken as
/// one until they are as long.
const LEAST: Duration = Duration::from_micros(50);

/// A bench set up with some of its values: the world its lines before the measure left, and the names they gave.
struct SetUp<'a> {
    code: &'a TestCode,
    lines: &'a [St],
    world: World,
    frame: Vec<Value>,
    // The machine that ran the last turn, which the next one goes on with, as each call of a server does.
    used: World,
    // How many turns are taken as one, of lines that change nothing.
    batch: Option<u64>,
    steps: u64,
    logged: usize,
    turns: u64,
    // The time of a turn, of each that was taken, by its round.
    rounds: Vec<Vec<f64>>,
}

impl Tests {
    /// How many times a bench is measured, once with each of its values.
    #[must_use]
    pub fn measures(&self) -> usize {
        self.c.benches.iter().map(|bench| bench.frames(self).map_or(1, |frames| frames.len())).sum()
    }

    /// The benches of the program measured, in their order and each with every one of its values, for so long each,
    /// which is what its turns take: what it sets up, and what each turn starts from, come beside it.
    #[must_use]
    pub fn measure(&self, time: Duration) -> Vec<Measured> {
        // A thread as deep as a server's, and one alone: two at once would slow each other.
        std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().stack_size(THREAD_STACK);
            match thread.spawn_scoped(scope, || self.measured(time)) {
                Ok(ran) => ran.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                Err(_) => self.measured(time),
            }
        })
    }

    // The benches measured, which take turns.
    fn measured(&self, time: Duration) -> Vec<Measured> {
        let mut all: Vec<(&TestCode, Vec<Value>, Result<SetUp<'_>, Stopped>)> = Vec::new();
        for code in &self.c.benches {
            match code.frames(self) {
                Ok(frames) => {
                    all.extend(frames.into_iter().map(|frame| (code, frame.clone(), self.set_up(code, frame))));
                }
                Err(stopped) => all.push((code, Vec::new(), Err(stopped))),
            }
        }
        for _ in 0..ROUNDS {
            for (_, _, one) in &mut all {
                if let Ok(set_up) = one
                    && let Err(stopped) = set_up.round(time / ROUNDS)
                {
                    *one = Err(stopped);
                }
            }
        }
        all.into_iter()
            .map(|(code, frame, one)| {
                let with = code.with.as_ref().filter(|_| !frame.is_empty());
                Measured {
                    bench: code.name.clone(),
                    with: with.map(|with| with.named(&self.prog, &frame)).unwrap_or_default(),
                    came_to: one.map(SetUp::cost).map_err(|stopped| match with {
                        Some(with) => with.told(&self.prog, stopped, &frame),
                        None => stopped,
                    }),
                }
            })
            .collect()
    }

    // The lines before the measure, run, once all of its lines have run as those of a test do.
    fn set_up<'a>(&self, code: &'a TestCode, mut frame: Vec<Value>) -> Result<SetUp<'a>, Stopped> {
        let is_measure = |line: &St| matches!(line.kind, Sk::Measure(_));
        let at = code.body.iter().position(is_measure).unwrap_or(code.body.len());
        let (before, rest) = code.body.split_at(at);
        let Some(St { kind: Sk::Measure(lines), .. }) = rest.first() else {
            unreachable!("a bench with no measure, which the checker refuses")
        };
        let mut world = self.world(Ids::Seeded(1));
        world.run_lines(before, &mut frame)?;
        world.standing().ends_well(rest, frame.clone())?;
        world.test.measured = true;
        // The first event that changes a name says the value it had, once in a log: a bench is of every one after it.
        world.st.written.fill(true);
        let batch = if lines.iter().any(St::acts) { None } else { Some(1) };
        let used = world.standing();
        let (steps, logged) = (0, 0);
        let rounds = Vec::new();
        let mut set_up = SetUp { code, lines, world, frame, used, batch, steps, logged, turns: 0, rounds };
        // What a turn computes and writes is the same each time.
        let events = set_up.world.st.log.len();
        set_up.turn()?;
        let ran = &set_up.used;
        set_up.steps = ran.machine.taken + ran.spare.taken;
        let events = ran.st.log.get(events..).unwrap_or_default();
        set_up.logged = events.iter().filter_map(|event| codec::size(&event_value(event)).ok()).sum();
        // What a server works out once of a collection, the first time it writes one of its rows, it knows from then on.
        let first = set_up.world.st.keyed.iter_mut().zip(&ran.st.keyed).zip(&set_up.world.st.shared);
        for ((known, _), rows) in first.filter(|((known, written), _)| known.is_none() && written.is_some()) {
            *known = Some(rows_known(rows.items()));
        }
        Ok(set_up)
    }
}

impl SetUp<'_> {
    // Turns that take so long, at least one.
    fn round(&mut self, time: Duration) -> Result<(), Stopped> {
        // The first turns find what they read far from the processor, or not made yet, as an index of a list.
        if self.rounds.is_empty() {
            while self.turn()? < LEAST
                && let Some(turns) = &mut self.batch
            {
                *turns *= 2;
            }
            for _ in 0..3 {
                self.turn()?;
            }
        }
        let (mut left, mut times) = (time, Vec::new());
        let until = Instant::now() + time * BESIDE;
        loop {
            let took = self.turn()?;
            let turns = self.batch.unwrap_or(1);
            self.turns += turns;
            #[allow(clippy::cast_precision_loss)]
            times.push(took.as_nanos() as f64 / turns as f64);
            left = left.saturating_sub(took);
            if left.is_zero() || Instant::now() >= until {
                self.rounds.push(times);
                return Ok(());
            }
        }
    }

    // The time of one turn, or of as many as are taken as one. One that may change the state starts from what the bench
    // is set up with, by the machine of the turn before.
    fn turn(&mut self) -> Result<Duration, Stopped> {
        if self.batch.is_none() {
            let mut world = self.world.standing();
            std::mem::swap(&mut world.machine, &mut self.used.machine);
            std::mem::swap(&mut world.spare, &mut self.used.spare);
            self.used = world;
        }
        let mut frame = self.frame.clone();
        let (world, lines) = (&mut self.used, self.lines);
        let turns = self.batch.unwrap_or(1);
        let start = Instant::now();
        let ran = (0..turns).try_for_each(|_| {
            lines.iter().try_for_each(|line| world.run_stmt(line, &mut frame, "test", &Value::None, Mode::Test))
        });
        let took = start.elapsed();
        ran.map_err(|thrown| world.why_stopped(&self.code.body[0].span, thrown))?;
        Ok(took)
    }

    fn cost(mut self) -> Cost {
        let rounds: Vec<f64> = self.rounds.iter_mut().map(|times| median(times)).collect();
        let range = (rounds.iter().copied().fold(f64::MAX, f64::min), rounds.iter().copied().fold(0.0, f64::max));
        let median = median(&mut self.rounds.concat());
        Cost { median, range, steps: self.steps, logged: self.logged, turns: self.turns }
    }
}

// The time that half of some take no more than.
fn median(times: &mut [f64]) -> f64 {
    let half = (times.len() - 1) / 2;
    *times.select_nth_unstable_by(half, f64::total_cmp).1
}

impl St {
    // Whether a line may change the state, or move the clock: one that calls an effect does.
    fn acts(&self) -> bool {
        match &self.kind {
            Sk::Call(_) | Sk::LetCall { .. } | Sk::GateCall { .. } | Sk::At { .. } | Sk::AtOnce(_) => true,
            Sk::If { then, els, .. } => then.iter().chain(els).any(St::acts),
            Sk::Each { body, .. } => body.iter().any(St::acts),
            _ => false,
        }
    }
}

impl World {
    // Lines of a bench, each held as a line of a test is.
    fn run_lines(&mut self, lines: &[St], frame: &mut Vec<Value>) -> Result<(), Stopped> {
        let ran = self.run_stmts(lines, frame, "test", &Value::None, Mode::Test);
        let end = lines.last().map_or_else(Span::default, |line| line.span.clone());
        ran.map_err(|thrown| self.why_stopped(&end, thrown))
    }

    // The measure and the lines after it, as those of a test, whose every call is done or said not to be.
    fn ends_well(&mut self, lines: &[St], mut frame: Vec<Value>) -> Result<(), Stopped> {
        self.run_lines(lines, &mut frame)?;
        let end = lines.last().map_or_else(Span::default, |line| line.span.clone());
        self.all_said().map_err(|unsaid| self.why_stopped(&end, unsaid))
    }
}
