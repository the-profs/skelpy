//! A test on a simulated cluster does what the record of `skelpy test --simulate --nodes` says
//! (conformance/spec/cluster.jsonl), which the first build wrote and this one writes now: each test of the programs of
//! the cases on two and on three nodes with the first seeds is broken by the same reason or by none, after as many
//! steps of the network, the same steps. `SKELPY_CLUSTER=<part of a file>` prints the steps of each run of the
//! programs it names.

mod common;

use skelpy_core::hash::Sha256;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::hex;
use skelpy_core::value::json::Json;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::Tests;
use std::sync::Arc;

/// The record: each test of each program of the cases that compiles and is placed, on two and on three nodes with the
/// first seeds, each line one run: why it broke, or null, how many steps the network took, and the start of the SHA-256
/// of the steps.
fn cluster_record() -> String {
    let cases = common::records::conformance().join("cases");
    let mut out = String::new();
    for file in common::records::programs() {
        let path = cases.join(&file);
        let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
        let dir = path.parent().expect("a folder");
        let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
        let Ok(prog) = resolve_program(&source, &DiskTree::new(dir), &entry, false).0 else { continue };
        let prog = Arc::new(prog);
        let names: Vec<String> = prog
            .tests
            .iter()
            .filter_map(|at| match &prog.item(*at).kind {
                ItemKind::Test(test) => Some(test.name.clone()),
                _ => None,
            })
            .collect();
        let tests = Tests::of(&prog);
        for (test, name) in names.iter().enumerate() {
            for nodes in [2usize, 3] {
                // A program that is not placed on a cluster has no run.
                let Ok(placed) = tests.nodes(nodes) else { continue };
                for seed in [1u32, 2, 3] {
                    let run = tests.on_nodes(test, seed, &placed);
                    if std::env::var("SKELPY_CLUSTER").is_ok_and(|only| file.contains(only.as_str())) {
                        eprintln!(
                            "{file}, {name}, {nodes} nodes, seed {seed}: {}",
                            run.stopped.as_ref().map_or("held", |stopped| stopped.why.as_str())
                        );
                        for step in &run.trace {
                            eprintln!("  {step}");
                        }
                    }
                    let mut hash = Sha256::new();
                    hash.update(run.trace.join("\n"));
                    let line = Json::Object(vec![
                        ("file".to_string(), Json::Text(file.clone())),
                        ("test".to_string(), Json::Text(name.clone())),
                        ("nodes".to_string(), Json::Int(i64::try_from(nodes).expect("a few"))),
                        ("seed".to_string(), Json::Int(i64::from(seed))),
                        ("broken".to_string(), run.stopped.map_or(Json::Null, |stopped| Json::Text(stopped.why))),
                        ("steps".to_string(), Json::Int(i64::try_from(run.trace.len()).expect("a count"))),
                        ("trace".to_string(), Json::Text(hex(&hash.finish())[..24].to_string())),
                    ]);
                    out.push_str(&line.line());
                    out.push('\n');
                }
            }
        }
    }
    out
}

#[test]
fn every_run_of_the_record_is_what_this_build_makes() {
    common::records::hold("cluster.jsonl", &cluster_record());
}
