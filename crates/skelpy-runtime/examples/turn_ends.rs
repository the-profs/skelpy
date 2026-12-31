//! How long the end of a server's turn takes, at its worst, on a log that grew (docs/design/disk.md): `cargo run
//! --release -p skelpy-runtime --example turn_ends -- <folder> <crates> <turns> [owners]`. A depot is given that many
//! crates, each left by one of `owners` people (500 unless said) with a label that is theirs; then that many turns of
//! 25 crates each are run as a server runs them, the slow work of the log off the world's thread, and the end of each
//! turn, where what it committed is written, is timed. The folder is made empty first, and is to be on the disk the
//! measure is of: in memory no commit waits.
//!
//! A machine that is shared takes its cores away now and then, and a turn that ends meanwhile is slow whatever the
//! program does. So a thread that only sleeps, a millisecond at a time, says when it woke late, and each of the
//! slowest turns is said with how long the machine was away while it ended.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEPOT: &str = "record Crate {
  id: Id
  owner: Id
  weight: Int
  personal label of owner: Text
}

shared crates: List[Crate] = []
export shared total = 0

effect leave(weight: Int, personal label of caller: Text) {
  allow anyone
  let id = Id.new()
  crates[id] <- Crate { id: id, owner: caller, weight: weight, label: label }
  total <- total + weight
}
";

fn program(dir: &Path) -> Arc<Program> {
    std::fs::create_dir_all(dir).expect("a folder");
    let manifest = r#"{ "name": "depot", "version": "0.1.0", "main": "app.sky" }"#;
    std::fs::write(dir.join("sky.json"), manifest).expect("a manifest");
    std::fs::write(dir.join("app.sky"), DEPOT).expect("a program");
    let source = skelpy_core::syntax::lexer::read_source(DEPOT);
    let tree = skelpy_runtime::disk::DiskTree::new(dir);
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

// The end of a server's turn: what it committed is on disk, and the commits of the next are held again.
fn turn(world: &mut World) {
    world.write_held().expect("the turn is written");
    world.hold_commits();
}

/// Of a turn: how long its end took and when it began, in milliseconds, and which turn it is.
type End = (f64, f64, u32);

/// The times a thread that sleeps a millisecond woke over five late: when it should have woken and how late it was,
/// in milliseconds since `began`. It does nothing else, so it is late only when no core was given to it.
type Away = Arc<Mutex<Vec<(f64, f64)>>>;

fn watch(began: Instant) -> Away {
    let away = Away::default();
    let seen = Arc::clone(&away);
    std::thread::spawn(move || {
        loop {
            let slept = Instant::now();
            std::thread::sleep(Duration::from_millis(1));
            let late = slept.elapsed().as_secs_f64() * 1e3 - 1.0;
            if late > 5.0 {
                let due = (slept - began).as_secs_f64() * 1e3 + 1.0;
                seen.lock().expect("the times").push((due, late));
            }
        }
    });
    away
}

// How long of the time from `from` to `to` the machine was away.
fn away_in(away: &[(f64, f64)], from: f64, to: f64) -> f64 {
    away.iter().fold(0.0, |all, (due, late)| all + ((due + late).min(to) - due.max(from)).max(0.0))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, unless: u32| args.get(at).map_or(unless, |said| said.parse().expect("a number"));
    let dir = Path::new(args.first().expect("a folder"));
    let (crates, turns, owners) = (number(1, 200_000), number(2, 10_000), number(3, 500).max(1));
    let _ = std::fs::remove_dir_all(dir);
    let prog = program(dir);
    let mut world = World::open(&prog, &dir.join("depot.sky.log"), Ids::Seeded(1)).expect("a log");
    world.logs.echo = false;
    world.hold_commits();
    world.log_off_world();
    let mut left = 0u32;
    let mut leave = |world: &mut World| {
        left += 1;
        let label = Value::text(format!("crate {left}, left by the door"));
        let outcome = world.call("leave", &format!("owner-{}", left % owners), vec![Value::Int(7), label], None);
        assert!(outcome.ok(), "{outcome:?}");
    };
    for at in 1..=crates {
        leave(&mut world);
        if at % 200 == 0 {
            turn(&mut world);
        }
    }
    turn(&mut world);
    let began = Instant::now();
    let away = watch(began);
    let mut ends: Vec<End> = Vec::new();
    for at in 0..turns {
        for _ in 0..25 {
            leave(&mut world);
        }
        let end = Instant::now();
        turn(&mut world);
        ends.push((end.elapsed().as_secs_f64() * 1e3, (end - began).as_secs_f64() * 1e3, at));
    }
    let away = away.lock().expect("the times").clone();
    // The ends the program is answerable for: those the machine was not away for a half of.
    ends.sort_by(|one, other| other.0.total_cmp(&one.0));
    let (own, machine): (Vec<&End>, Vec<&End>) =
        ends.iter().partition(|(took, from, _)| away_in(&away, *from, from + took) * 2.0 < *took);
    let over = |ms: f64| own.iter().take_while(|(took, ..)| *took > ms).count();
    println!(
        "{turns} turns after {crates} crates of {owners} owners: an end takes {:.2} ms at the median and {:.1} at the \
         worst; {} end in more than 5 ms, {} in more than 20 ms",
        own.get(own.len() / 2).map_or(0.0, |(took, ..)| *took),
        own.first().map_or(0.0, |(took, ..)| *took),
        over(5.0),
        over(20.0),
    );
    let said = |ends: &[&End]| -> Vec<String> {
        let one = |(took, from, at): &&End| {
            format!("turn {at}: {took:.1} ms, the machine away {:.1}", away_in(&away, *from, from + took))
        };
        ends.iter().take(8).map(one).collect()
    };
    println!("the slowest: {}", said(&own).join("; "));
    println!(
        "left out, {} that ended while the machine was away, which it was {} times, {:.0} ms in all: {}",
        machine.len(),
        away.len(),
        away.iter().fold(0.0, |all, (_, late)| all + late),
        said(&machine).join("; "),
    );
}
