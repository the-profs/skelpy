//! The virtual machine held to the record of what an evaluator gives (conformance/spec/eval.jsonl), which the first
//! build wrote and this one writes now: of each program of the conformance suite that compiles, the value each shared
//! starts with, and each pure called, as a server calls it, on arguments made at random from the kinds of its
//! parameters with a seed, each value as its bytes, a long one as the hash of them, and what a call that stops says.

use skelpy_core::check::program::Program;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoNames, Stop};
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::Json;
use skelpy_core::value::{Value, codec, hex};
use skelpy_runtime::disk::DiskTree;
use std::collections::HashMap;

mod common;

// What the record's evaluator was given: the versions of the records.
struct Server<'p>(&'p Program);

impl Hooks for Server<'_> {
    fn version(&self, record: &str) -> i64 {
        self.0.version_of(record)
    }
}

/// The most bytes of a value that the record writes whole.
const WHOLE: usize = 4096;

// What a run gives, as the record writes it.
fn written(result: Result<Value, Stop>) -> String {
    match result {
        // A function, which a pure may give, is the one value here with no bytes.
        Ok(value) => {
            let said = |bytes: Vec<u8>| format!("value {}", common::in_record(&bytes, WHOLE));
            codec::encode(&value).map_or("error a function".to_string(), said)
        }
        Err(Stop::Said(text)) => format!("error {text}"),
        Err(Stop::Halt { failure, .. }) => format!("error {failure}"),
        Err(Stop::Wait) => "error waiting".to_string(),
        Err(Stop::Gave(value)) => format!("gave {}", value.show()),
        Err(Stop::Spent(at)) => format!("error {}", Stop::spent(&at)),
    }
}

// A line of the record: its fields, in the order the first build wrote them.
fn line(fields: Vec<(&str, Json)>) -> String {
    Json::Object(fields.into_iter().map(|(key, value)| (key.to_string(), value)).collect()).line()
}

// What a run gives, as a field of a line: its value as its bytes, or what it says when it stops.
fn outcome(result: Result<Value, Stop>) -> (&'static str, Json) {
    let said = written(result);
    match said.split_once(' ') {
        Some(("value", bytes)) => ("value", Json::Text(bytes.to_string())),
        Some((_, error)) => ("error", Json::Text(error.to_string())),
        None => unreachable!("a run gives a value or stops"),
    }
}

/// How many times each pure is called, each on arguments of its own.
const CALLS: usize = 10;

/// The record: of each program of the cases that compiles, the value each shared starts with, and each pure called, as
/// a server calls it, on arguments made at random from the kinds of its parameters with a seed of the program's file.
fn eval_record() -> String {
    let cases = common::records::conformance().join("cases");
    let ids = common::records::ids();
    let mut machine = Machine::new();
    let mut out = String::new();
    for file in common::records::programs() {
        let path = cases.join(&file);
        let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
        let dir = path.parent().expect("a folder");
        let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
        let Ok(prog) = resolve_program(&source, &DiskTree::new(dir), &entry, false).0 else { continue };
        let mut code = Code::new(&prog);
        let mut shared: HashMap<String, Value> = HashMap::new();
        for name in prog.shared.keys() {
            let init = &prog.shared_of(name).expect("a shared").init;
            let func = code.add(init, &[]);
            let result = machine.run(&code, func, Vec::new(), &mut Server(&prog), &NoNames);
            // A start that stops leaves its name out of what the pures see.
            if let Ok(value) = &result {
                shared.insert(name.to_string(), value.clone());
            }
            let (kind, said) = outcome(result);
            out.push_str(&line(vec![
                ("file", Json::Text(file.clone())),
                ("shared", Json::Text(name.to_string())),
                (kind, said),
            ]));
            out.push('\n');
        }
        let seed = common::records::seed_of(&file);
        for (name, at) in prog.pures.iter() {
            let pure = prog.pure(name).expect("a pure");
            let mut draw = common::records::random(seed ^ prog.span(*at).line);
            for n in 0..CALLS {
                // The first call is given the first of each kind's values, zero and the empty ones, and the second the
                // last, the ends of 64 bits and the longest text, so the edges are reached whatever the seed draws.
                let mut first = |_: u32| 0;
                let mut last = |below: u32| below - 1;
                let pick: &mut dyn FnMut(u32) -> u32 = match n {
                    0 => &mut first,
                    1 => &mut last,
                    _ => &mut draw,
                };
                // Each parameter is drawn, those after one of a kind not made too, as the first build drew them.
                let args: Vec<Option<Value>> = pure
                    .params
                    .iter()
                    .map(|param| common::records::value_of(&prog, &param.ty, pick, 0, &ids))
                    .collect();
                let args: Option<Vec<Value>> = args.into_iter().collect();
                let Some(args) = args else { break };
                let bytes = args.iter().map(|arg| Json::Text(hex(&codec::encode(arg).expect("a value")))).collect();
                let func = code.pure(name).expect("a pure");
                let (kind, said) = outcome(machine.run(&code, func, args, &mut Server(&prog), &shared));
                out.push_str(&line(vec![
                    ("file", Json::Text(file.clone())),
                    ("pure", Json::Text(name.to_string())),
                    ("args", Json::List(bytes)),
                    (kind, said),
                ]));
                out.push('\n');
            }
        }
    }
    out
}

#[test]
fn the_machine_gives_what_the_record_says() {
    common::records::hold("eval.jsonl", &eval_record());
}
