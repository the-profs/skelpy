//! `skelpy test`: run the tests of a program, or of every program under a folder, each test on a world of its own, and
//! say what failed.

use crate::End;
use crate::args::{Parsed, Usage};
use crate::programs::{Compiled, Part, Programs};
use crate::reader::Reader;
use skelpy_core::check::program::Program;
use skelpy_core::value::json::Json;
use skelpy_runtime::world::{Broken, Ids, Simulated, Tests};
use std::sync::Arc;

/// Runs `skelpy test`.
pub fn run(args: &Parsed) -> End {
    let count = |flag: &str| args.value(flag).and_then(|count| count.parse().ok());
    let how = match How::of(args.has("--simulate"), count("--runs"), count("--seed"), count("--nodes")) {
        Ok(how) => how,
        Err(why) => return End::Usage(Usage(why)),
    };
    let target = args.program.as_deref().unwrap_or(".");
    let mut programs = Programs::new(Part::Tests, Reader::of(args), args.value("--only"));
    let done = test(&mut programs, target, &how);
    if programs.reader.is_json() {
        println!("{}", programs.json(None).line());
    } else if let Err(why) = done {
        return End::Failed(why);
    }
    End::Code(u8::from(!programs.is_ok()))
}

/// How the tests of a program are run.
pub enum How {
    /// As they are written: once, and one for all the values of its kinds with so many of them, when that is said.
    Written(Option<u32>),
    /// Under `--simulate`.
    Simulated(Simulate),
}

/// How `--simulate` runs each test: so many times from the first seed, or once with one seed, saying its steps, on so
/// many nodes.
pub struct Simulate {
    nodes: usize,
    runs: u32,
    seed: Option<u32>,
}

impl How {
    /// How the tests are run, `simulated` when that is asked: a thousand times each, on one node, unless it is said.
    ///
    /// # Errors
    /// A number of a simulation given when none is asked, or one that is out of its bounds.
    pub fn of(simulated: bool, runs: Option<u32>, seed: Option<u32>, nodes: Option<u32>) -> Result<How, String> {
        if !simulated {
            let none = seed.or(nodes).is_none();
            return if none { Ok(How::Written(runs)) } else { Err("--seed and --nodes are for --simulate".into()) };
        }
        let (runs, nodes) = (runs.unwrap_or(1000), nodes.unwrap_or(1));
        if !(1..=26).contains(&nodes) {
            return Err("--nodes is from 1 to 26".into());
        }
        Ok(How::Simulated(Simulate { nodes: nodes as usize, runs, seed }))
    }
}

impl Simulate {
    // What the runs of each test of a program found.
    fn found(&self, prog: &Arc<Program>) -> Result<Vec<Simulated>, String> {
        let (runs, from) = self.seed.map_or((self.runs, 1), |seed| (1, seed));
        let tests = Tests::of(prog);
        if self.nodes > 1 { tests.simulate_cluster(runs, from, self.nodes) } else { Ok(tests.simulate(runs, from)) }
    }
}

/// Runs the tests of the programs that a file or a folder names, and says what they came to.
///
/// # Errors
/// No program there, which is kept too.
pub fn test(programs: &mut Programs, target: &str, how: &How) -> Result<(), String> {
    programs.each(target, |programs, of| {
        let runs = match how {
            How::Written(runs) => *runs,
            How::Simulated(simulated) => return simulate(programs, of, simulated),
        };
        let ran = Tests::of(&of.prog).run(Ids::Random, runs);
        for failed in &ran.failed {
            programs.failure(of, &failed.test, "", &failed.stopped, Vec::new());
        }
        if ran.failed.is_empty() {
            programs.reader.say(&format!("{}: ok", of.file));
        }
        ran.narrow.iter().for_each(|narrow| programs.narrow(of, narrow));
    })
}

fn simulate(programs: &mut Programs, of: &Compiled, simulated: &Simulate) {
    let results = match simulated.found(&of.prog) {
        Ok(results) => results,
        Err(why) => return programs.not_run(&why),
    };
    for result in results {
        match (&result.broken, simulated.seed) {
            (Some(broken), _) => broke(programs, of, &result.test, broken, simulated),
            (None, Some(seed)) => {
                programs.reader.say(&format!("{}: \"{}\" holds with seed {seed}", of.file, result.test));
            }
            (None, None) => {
                programs.reader.say(&format!("{}: \"{}\" holds in {} runs", of.file, result.test, result.runs));
                result.narrow.iter().for_each(|narrow| programs.narrow(of, narrow));
            }
        }
    }
}

// A test that did not hold with a seed, and the steps that led there.
fn broke(programs: &mut Programs, of: &Compiled, test: &str, broken: &Broken, simulated: &Simulate) {
    let more = vec![
        ("seed".to_string(), Json::Int(i64::from(broken.seed))),
        ("steps".into(), Json::List(broken.trace.iter().cloned().map(Json::Text).collect())),
    ];
    programs.failure(of, test, &format!(", with seed {}", broken.seed), &broken.stopped, more);
    // The seed that was asked for says all its steps, and one that was found the last, and how to see the others.
    let all = simulated.seed.is_some();
    let from = if all { 0 } else { broken.trace.len().saturating_sub(12) };
    let steps: Vec<String> = broken.trace[from..].iter().map(|step| format!("    {step}")).collect();
    let which = if all { "the steps" } else { "the last steps" };
    programs.reader.warn(&format!("  {which}:\n{}", steps.join("\n")));
    if !all {
        let on = if simulated.nodes > 1 { format!(" --nodes {}", simulated.nodes) } else { String::new() };
        let again = format!("skelpy test {} --simulate{on} --seed {}", of.file, broken.seed);
        programs.reader.warn(&format!("  replay it: {again}"));
    }
}
