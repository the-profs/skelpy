//! The world held to what the runtime of the TypeScript build does (conformance/spec/world.jsonl): of each program of
//! the conformance suite that compiles, a world of its seed with two windows, asked what a server asks of it when its
//! windows send their frames, in the record's order, and held to what each step answered, to what each window was sent
//! after it, and at the end to the state and the events of the log; `bun scripts/world.ts --show <file>` shows what the
//! first build gave, whole.

mod common;

use skelpy_runtime::world::{Ids, World};

#[test]
fn the_world_does_what_the_record_says() {
    let mut wrong: Vec<String> = Vec::new();
    let mut waiting = 0;
    let programs = common::recorded();
    for recorded in &programs {
        if recorded.waits {
            waiting += 1;
            continue;
        }
        let mut world = World::new(recorded.prog.clone(), Ids::Seeded(recorded.seed));
        world.logs.echo = false;
        world.dev.causes = recorded.seed % 2 == 1;
        wrong.extend(common::replay(&mut world, recorded));
    }
    assert!(!programs.is_empty(), "the record has programs");
    eprintln!(
        "{} programs, {waiting} of them set aside: they reach a server of PostgreSQL or MySQL, which the first build waits for, and this one asks at once until B8",
        programs.len()
    );
    assert!(
        wrong.is_empty(),
        "{} of {} programs differ:\n{}",
        wrong.len(),
        programs.len(),
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}
