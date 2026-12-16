//! The virtual machine held to what the evaluator of the TypeScript build gives (conformance/spec/eval.jsonl): of each
//! program of the conformance suite that compiles, the value each shared starts with, and each pure called, as a
//! server calls it, on the arguments the record gives, each value as its bytes, and what a call that stops says.

use skelpy_core::check::program::Program;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoNames, Stop};
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Value, codec, hex};
use skelpy_runtime::disk::DiskTree;
use std::collections::HashMap;
use std::path::Path;

// What the record's evaluator was given: the versions of the records, and pures that call each other 32 deep.
struct Server<'p>(&'p Program);

impl Hooks for Server<'_> {
    fn version(&self, record: &str) -> Option<i64> {
        self.0.version.get(record).copied()
    }

    fn pure_depth(&self) -> Option<usize> {
        Some(32)
    }
}

fn field<'j>(line: &'j Json, name: &str) -> Option<&'j Json> {
    let Json::Object(fields) = line else { return None };
    fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

fn text<'j>(line: &'j Json, name: &str) -> Option<&'j str> {
    match field(line, name) {
        Some(Json::Text(text)) => Some(text),
        _ => None,
    }
}

fn value_of(hex_text: &str) -> Value {
    let bytes: Vec<u8> =
        (0..hex_text.len()).step_by(2).map(|at| u8::from_str_radix(&hex_text[at..at + 2], 16).expect("hex")).collect();
    codec::decode(&bytes).expect("a value")
}

// What a run gives, as the record writes it.
fn written(result: Result<Value, Stop>) -> String {
    match result {
        Ok(value) => format!("value {}", hex(&codec::encode(&value).expect("a value that is written"))),
        Err(Stop::Said(text)) => format!("error {text}"),
        Err(Stop::Halt { failure, .. }) => format!("error {failure}"),
        Err(Stop::Wait) => "error waiting".to_string(),
    }
}

fn expected(line: &Json) -> String {
    match (text(line, "value"), text(line, "error")) {
        (Some(value), _) => format!("value {value}"),
        (_, Some(error)) => format!("error {error}"),
        _ => panic!("a line of the record says a value or an error"),
    }
}

// A program and its code, with the shared state it starts with.
struct Compiled {
    prog: Program,
    code: Code,
    shared: HashMap<String, Value>,
}

#[test]
fn the_machine_gives_what_the_record_says() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let record = std::fs::read_to_string(root.join("spec/eval.jsonl")).expect("the record");
    let mut programs: HashMap<String, Compiled> = HashMap::new();
    let mut machine = Machine::new();
    let mut wrong: Vec<String> = Vec::new();
    let mut lines = 0;
    for line in record.lines().filter(|line| !line.is_empty()) {
        let line = parse_json(line).expect("a line of JSON");
        let file = text(&line, "file").expect("a file");
        let compiled = programs.entry(file.to_string()).or_insert_with(|| {
            let path = root.join("cases").join(file);
            let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
            let dir = path.parent().expect("a folder");
            let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
            let prog = resolve_program(&source, &DiskTree::new(dir), &entry, false)
                .0
                .unwrap_or_else(|err| panic!("{file} compiles in the first build and not here: {err:?}"));
            let code = Code::new(&prog);
            Compiled { prog, code, shared: HashMap::new() }
        });
        lines += 1;
        let got = if let Some(name) = text(&line, "shared") {
            let init = &compiled.prog.shared_of(name).expect("a shared").init;
            let func = compiled.code.add(init, &[]);
            let result = machine.run(&compiled.code, func, Vec::new(), &mut Server(&compiled.prog), &NoNames);
            // A start that stops leaves its name out of what the pures see.
            if let Ok(value) = &result {
                compiled.shared.insert(name.to_string(), value.clone());
            }
            written(result)
        } else {
            let name = text(&line, "pure").expect("a shared or a pure");
            let Some(Json::List(args)) = field(&line, "args") else { panic!("the arguments") };
            let args: Vec<Value> = args
                .iter()
                .map(|arg| match arg {
                    Json::Text(bytes) => value_of(bytes),
                    _ => panic!("an argument as its bytes"),
                })
                .collect();
            let func = compiled.code.pure(name).expect("a pure");
            written(machine.run(&compiled.code, func, args, &mut Server(&compiled.prog), &compiled.shared))
        };
        let want = expected(&line);
        if got != want {
            let what = text(&line, "shared").or_else(|| text(&line, "pure")).unwrap_or_default();
            wrong.push(format!("{file} {what}:\n  want {}\n  got  {}", clip(&want), clip(&got)));
        }
    }
    assert!(lines > 0, "the record has lines");
    assert!(
        wrong.is_empty(),
        "{} of {lines} differ:\n{}",
        wrong.len(),
        wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}

fn clip(text: &str) -> String {
    if text.len() > 200 { format!("{}...", &text[..200]) } else { text.to_string() }
}
