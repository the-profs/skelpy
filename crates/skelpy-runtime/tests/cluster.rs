//! A test on a simulated cluster does what the first build does: each run of the record of `skelpy test --simulate
//! --nodes` (conformance/spec/cluster.jsonl), each test of the programs of the cases on two and on three nodes with the
//! first seeds, run here, is broken by the same reason or by none, after as many steps of the network, the same steps.
//! `SKELPY_CLUSTER=<part of a file>` runs only the programs it names, and prints the steps of the first run that
//! differs.

mod common;

use common::text;
use skelpy_core::hash::Sha256;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::{ItemKind, Source};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::hex;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::World;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

fn number(line: &Json, name: &str) -> Option<i64> {
    match common::field(line, name) {
        Some(Json::Int(n)) => Some(*n),
        _ => None,
    }
}

#[test]
fn a_test_on_a_simulated_cluster_does_what_the_first_build_does() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let record = std::fs::read_to_string(root.join("spec/cluster.jsonl")).expect("the record");
    let only = std::env::var("SKELPY_CLUSTER").ok();
    let mut programs: HashMap<String, Arc<skelpy_core::check::program::Program>> = HashMap::new();
    let (mut ran, mut waited) = (0, 0);
    let mut differs: Vec<String> = Vec::new();
    for line in record.lines().filter(|line| !line.is_empty()) {
        let line = parse_json(line).expect("a line of JSON");
        let file = text(&line, "file").expect("a file").to_string();
        if only.as_ref().is_some_and(|only| !file.contains(only.as_str())) {
            continue;
        }
        let prog = programs
            .entry(file.clone())
            .or_insert_with(|| {
                let path = root.join("cases").join(&file);
                let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
                let dir = path.parent().expect("a folder");
                let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
                let prog = resolve_program(&source, &DiskTree::new(dir), &entry, false)
                    .0
                    .unwrap_or_else(|err| panic!("{file} compiles in the first build and not here: {err:?}"));
                Arc::new(prog)
            })
            .clone();
        // A program that reaches a database, a model, or a service waits for step B7.
        if prog.secrets().any(|secret| !matches!(secret.source, Source::Env)) {
            waited += 1;
            continue;
        }
        let name = text(&line, "test").expect("a test");
        let test = prog
            .tests
            .iter()
            .filter(|at| matches!(prog.item(**at).kind, ItemKind::Test(_)))
            .position(|at| matches!(&prog.item(*at).kind, ItemKind::Test(test) if test.name == name))
            .expect("the test");
        let nodes = usize::try_from(number(&line, "nodes").expect("nodes")).expect("a count");
        let seed = u32::try_from(number(&line, "seed").expect("a seed")).expect("a seed");
        let run = World::simulate_cluster_test(&prog, test, seed, nodes).expect("it is placed");
        ran += 1;
        let mut hash = Sha256::new();
        hash.update(run.trace.join("\n"));
        let steps = hex(&hash.finish())[..24].to_string();
        let want = (
            text(&line, "broken").map(str::to_string),
            number(&line, "steps"),
            text(&line, "trace").map(str::to_string),
        );
        let got = (run.reason.clone(), i64::try_from(run.trace.len()).ok(), Some(steps));
        if want != got {
            if only.is_some() && differs.is_empty() {
                eprintln!("{file}, {name}, {nodes} nodes, seed {seed}: {}", run.reason.as_deref().unwrap_or("held"));
                for step in &run.trace {
                    eprintln!("  {step}");
                }
            }
            differs.push(format!("{file}, {name}, {nodes} nodes, seed {seed}: the record says {want:?}, here {got:?}"));
        }
    }
    assert!(ran > 0 || only.is_some(), "the record has runs");
    assert!(
        differs.is_empty(),
        "{} of {ran} runs differ ({waited} wait for B7):\n{}",
        differs.len(),
        differs.join("\n")
    );
}
