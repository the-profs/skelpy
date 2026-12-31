//! The tables of what the runs measured: of each number, the middle one of the runs that measured it.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

const SYSTEMS: [(&str, &str); 4] =
    [("skelpy", "Skelpy"), ("sqlite", "SQLite"), ("postgres", "PostgreSQL"), ("kurrent", "KurrentDB")];

// The middle of the numbers a field has in the lines that are of a system and a measure and hold what `of` asks.
fn middle(lines: &[Value], system: &str, measure: &str, of: (&str, u64), field: &str) -> Option<f64> {
    let mut found: Vec<f64> = lines
        .iter()
        .filter(|line| line["system"] == system && line["measure"] == measure)
        .filter(|line| of.0.is_empty() || line[of.0].as_u64() == Some(of.1))
        .filter_map(|line| line[field].as_f64())
        .collect();
    found.sort_by(f64::total_cmp);
    found.get(found.len() / 2).copied().filter(|_| !found.is_empty())
}

// A number as a table says it: whole when it is large, with the digits that tell when it is small.
fn said(number: Option<f64>) -> String {
    match number {
        None => "not run".to_string(),
        Some(n) if n >= 100.0 => {
            let whole = format!("{n:.0}");
            let mut out = String::new();
            for (at, digit) in whole.chars().enumerate() {
                if at > 0 && (whole.len() - at) % 3 == 0 {
                    out.push(',');
                }
                out.push(digit);
            }
            out
        }
        Some(n) if n >= 10.0 => format!("{n:.1}"),
        Some(n) if n >= 1.0 => format!("{n:.2}"),
        Some(n) => format!("{n:.3}"),
    }
}

fn row(name: &str, cells: impl Iterator<Item = String>) {
    println!("| {name} | {} |", cells.collect::<Vec<_>>().join(" | "));
}

fn head(first: &str) {
    println!("| {first} | {} |", SYSTEMS.map(|(_, name)| name).join(" | "));
    println!("| --- | {} |", SYSTEMS.map(|_| "---:").join(" | "));
}

pub fn print(file: &Path) -> ExitCode {
    let Ok(text) = std::fs::read_to_string(file) else {
        eprintln!("{} is not there: compare/run.sh stores writes it", file.display());
        return ExitCode::from(1);
    };
    let lines: Vec<Value> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    let runs: BTreeMap<String, usize> = lines.iter().fold(BTreeMap::new(), |mut runs, line| {
        if line["measure"] == "read" {
            *runs.entry(line["system"].as_str().unwrap_or("").to_string()).or_default() += 1;
        }
        runs
    });
    println!("Runs of each: {runs:?}\n");
    println!("Commits made durable in a second:\n");
    head("Writers");
    for (label, at_once) in [("One, which waits for each", 1), ("Sixteen at once", 16)] {
        row(
            label,
            SYSTEMS
                .iter()
                .map(|(system, _)| said(middle(&lines, system, "commits", ("at_once", at_once), "per_second"))),
        );
    }
    println!("\nOne event read by its number, in a log of a million:\n");
    head("");
    for (label, field) in [
        ("Half of the reads, in microseconds", "p50_us"),
        ("99 in 100, in microseconds", "p99_us"),
        ("Reads a second, one reader", "per_second"),
        ("Megabytes on the disk", "bytes"),
    ] {
        let scale = if field == "bytes" { 1e-6 } else { 1.0 };
        row(
            label,
            SYSTEMS.iter().map(|(system, _)| said(middle(&lines, system, "read", ("", 0), field).map(|n| n * scale))),
        );
    }
    if let Some(events) = middle(&lines, "skelpy", "read", ("", 0), "bytes_events") {
        println!(
            "\nOf Skelpy's megabytes, {} are its events; the rest is what finds them and two checkpoints of the state.",
            said(Some(events * 1e-6))
        );
    }
    let mut histories: Vec<u64> =
        lines.iter().filter(|line| line["measure"] == "erase").filter_map(|line| line["history"].as_u64()).collect();
    histories.sort_unstable();
    histories.dedup();
    for (title, field) in [
        ("A person erased, in milliseconds, by how many notes they wrote", "erase_ms"),
        ("And then what takes the bytes away, in milliseconds", "purge_ms"),
        ("Files that hold a note of the person before", "files_before"),
        ("Files that hold one after the erasure", "files_after"),
        ("Files that hold one after what takes the bytes away", "files_after_purge"),
    ] {
        println!("\n{title}:\n");
        head("Notes");
        for &history in &histories {
            row(
                &said(Some(history as f64)),
                SYSTEMS.iter().map(|(system, _)| match middle(&lines, system, "erase", ("history", history), field) {
                    Some(n) if field.starts_with("files") => format!("{n:.0}"),
                    None if field == "purge_ms" && *system == "skelpy" => "nothing to take".to_string(),
                    None if field.starts_with("files")
                        && lines.iter().any(|line| line["system"] == *system && line["measure"] == "erase") =>
                    {
                        "not read".to_string()
                    }
                    other => said(other),
                }),
            );
        }
    }
    ExitCode::SUCCESS
}
