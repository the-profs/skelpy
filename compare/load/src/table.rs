//! The tables of docs/compare.md: what the loads measured, one table for each program, a row for each stack and each
//! number of visitors at once, each number the middle one of the runs.

use skelpy_core::value::json::{Json, parse_json};
use std::fmt::Write as _;

const STACKS: [&str; 4] = ["skelpy", "node", "phoenix", "axum"];

fn number(of: Option<&Json>) -> Option<f64> {
    match of? {
        #[allow(clippy::cast_precision_loss)]
        Json::Int(n) => Some(*n as f64),
        Json::Number(n) => Some(*n),
        _ => None,
    }
}

fn text<'j>(of: &'j Json, name: &str) -> &'j str {
    match of.get(name) {
        Some(Json::Text(text)) => text,
        _ => "",
    }
}

// The middle one of some numbers, the lower of the two in the middle of an even count: a number that was measured.
fn middle(mut of: Vec<f64>) -> Option<f64> {
    of.sort_by(f64::total_cmp);
    of.get(of.len().checked_sub(1)? / 2).copied()
}

// A number as the table writes it: whole from a hundred, with one digit after the point from ten, and with two below.
fn written(n: Option<f64>) -> String {
    match n {
        None => String::new(),
        Some(n) if n >= 100.0 => format!("{n:.0}"),
        Some(n) if n >= 10.0 => format!("{n:.1}"),
        Some(n) => format!("{n:.2}"),
    }
}

/// The tables of the runs the lines of some files hold, each line what `load` printed.
///
/// # Errors
/// A file that is not read, a line that is no run, and a run that failed: a table is of loads that every stack bore.
pub fn tables(files: &[String]) -> Result<String, String> {
    let mut runs = Vec::new();
    for file in files {
        let read = std::fs::read_to_string(file).map_err(|err| format!("{file}: {err}"))?;
        for line in read.lines().filter(|line| !line.trim().is_empty()) {
            let run = parse_json(line).map_err(|_| format!("{file}: a line is no run"))?;
            let failed =
                number(run.get("failed")).unwrap_or(0.0) > 0.0 || run.get("wrong").is_some_and(|w| *w != Json::Null);
            if failed || run.get("kept") == Some(&Json::Bool(false)) {
                return Err(format!("{file}: a run of {} on {} failed", text(&run, "project"), text(&run, "stack")));
            }
            runs.push(run);
        }
    }
    let mut programs: Vec<&str> = Vec::new();
    for run in &runs {
        if !programs.contains(&text(run, "project")) {
            programs.push(text(run, "project"));
        }
    }
    let mut out = String::new();
    for program in programs {
        let of: Vec<&Json> = runs.iter().filter(|run| text(run, "project") == program).collect();
        let mut steps: Vec<&str> = Vec::new();
        let mut at_once: Vec<f64> = Vec::new();
        for run in &of {
            if let Some(Json::Object(timed)) = run.get("steps") {
                for (step, _) in timed {
                    if !steps.contains(&step.as_str()) {
                        steps.push(step);
                    }
                }
            }
            let visitors = number(run.get("visitors")).unwrap_or(0.0);
            if !at_once.contains(&visitors) {
                at_once.push(visitors);
            }
        }
        at_once.sort_by(f64::total_cmp);
        let _ = write!(out, "### {program}\n\n| At once | Stack | Visits a second |");
        for step in &steps {
            let _ = write!(out, " {step}, ms |");
        }
        let _ = write!(out, " CPU, ms a visit | Memory, MB | The load's own CPU, ms a visit | Runs |\n|---:|---|---:|");
        let _ = writeln!(out, "{}", "---:|".repeat(steps.len() + 4));
        for visitors in &at_once {
            for stack in STACKS {
                let same: Vec<&&Json> = of
                    .iter()
                    .filter(|run| text(run, "stack") == stack && number(run.get("visitors")) == Some(*visitors))
                    .collect();
                if same.is_empty() {
                    continue;
                }
                let mid = |name: &str| written(middle(same.iter().filter_map(|run| number(run.get(name))).collect()));
                let _ = write!(out, "| {visitors:.0} | {stack} | {} |", mid("visits_a_second"));
                for step in &steps {
                    let part = |name: &str| {
                        let of = same.iter().filter_map(|run| number(run.get("steps")?.get(step)?.get(name)));
                        written(middle(of.collect()))
                    };
                    let (half, most) = (part("p50_ms"), part("p99_ms"));
                    let _ =
                        write!(out, " {} |", if half.is_empty() { String::new() } else { format!("{half} / {most}") });
                }
                // What the tool that loads took of the same processors, for a visit.
                let own = same.iter().filter_map(|run| {
                    Some(
                        number(run.get("load_cpu_seconds"))? * 1000.0
                            / number(run.get("visits")).filter(|n| *n > 0.0)?,
                    )
                });
                let own = written(middle(own.collect()));
                let _ = writeln!(out, " {} | {} | {own} | {} |", mid("cpu_ms_a_visit"), mid("memory_mb"), same.len());
            }
        }
        out.push('\n');
    }
    Ok(out)
}
