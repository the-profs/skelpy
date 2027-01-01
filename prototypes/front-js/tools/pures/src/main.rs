//! The pures of the programs of the conformance suite as a window is sent the pures of its screen (what
//! `skelpy_core::wire::expr_value` writes of each body), so that the prototype of the compiler is held to the record
//! of what an evaluator gives (conformance/spec/eval.jsonl) on the same expressions the engine of a window runs.
//!
//!   pures <conformance/cases> <file to write> < the files of the programs, a line each
//!
//! It writes one value: a list of `{file, pures}`, each pure `{name, params, body}`.
//!
//!   pures record <folder> <file of a program in it> < the calls, a line each: a pure, then each argument, with tabs
//!
//! It writes to the output a record of the program as conformance/spec/eval.jsonl is one
//! (crates/skelpy-runtime/tests/eval.rs): the value each shared starts with, and what the evaluator gives of each
//! call, as a server calls it. The calls are the prototype's own (tools/edges.mjs), on the edges of what a compiled
//! screen computes.

use skelpy_core::check::program::Program;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoNames, Stop};
use skelpy_core::package::Tree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::Json;
use skelpy_core::value::{Rec, Value, codec, hex, unhex};
use skelpy_core::wire::expr_value;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

// The files of a folder on the disk, as the command's tree reads them (crates/skelpy-runtime/src/disk.rs).
struct Disk(PathBuf);

impl Disk {
    fn full(&self, path: &str) -> PathBuf {
        path.split('/').filter(|part| !part.is_empty()).fold(self.0.clone(), |out, part| out.join(part))
    }
}

fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match (part, out.components().next_back()) {
            (Component::CurDir, _) | (Component::ParentDir, Some(Component::RootDir | Component::Prefix(_))) => {}
            (Component::ParentDir, Some(Component::Normal(_))) => {
                out.pop();
            }
            (part, _) => out.push(part),
        }
    }
    out
}

impl Tree for Disk {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        let full = self.full(path);
        if !full.is_file() {
            return Ok(None);
        }
        Ok(std::fs::read(full).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn list(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.full(dir)) else { return Vec::new() };
        let mut names: Vec<String> =
            entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        names.sort();
        names
    }

    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let full = self.full(path);
        if !full.is_file() {
            return Ok(None);
        }
        Ok(std::fs::read(full).ok())
    }

    fn at(&self, relative: &str) -> Option<Box<dyn Tree>> {
        Some(Box::new(Disk(normal(&self.full(relative)))))
    }
}

fn record(fields: Vec<(&str, Value)>) -> Value {
    Value::Rec(Rec::sorted(fields.into_iter().map(|(name, value)| (Arc::from(name), value)).collect()))
}

// What the evaluator is given of the program, as the record's is: the versions of its records.
struct Server<'p>(&'p Program);

impl Hooks for Server<'_> {
    fn version(&self, record: &str) -> i64 {
        self.0.version_of(record)
    }
}

// What a run gives, as a field of a line of the record: its value as its bytes, or what it says when it stops.
fn outcome(result: Result<Value, Stop>) -> (&'static str, Json) {
    match result {
        Ok(value) => match codec::encode(&value) {
            Ok(bytes) => ("value", Json::Text(hex(&bytes))),
            Err(_) => ("error", Json::Text("a function".to_string())),
        },
        Err(Stop::Said(text)) => ("error", Json::Text(text.to_string())),
        Err(Stop::Halt { failure, .. }) => ("error", Json::Text(failure.to_string())),
        Err(Stop::Wait) => ("error", Json::Text("waiting".to_string())),
        Err(Stop::Gave(value)) => ("error", Json::Text(format!("gave {}", value.show()))),
        Err(Stop::Spent(at)) => ("error", Json::Text(Stop::spent(&at).to_string())),
    }
}

fn line(fields: Vec<(&str, Json)>) -> String {
    Json::Object(fields.into_iter().map(|(key, value)| (key.to_string(), value)).collect()).line()
}

// A record of one program, of the calls read.
fn record_of(folder: &Path, entry: &str) {
    let source = read_source(&std::fs::read_to_string(folder.join(entry)).expect("the program"));
    let prog = match resolve_program(&source, &Disk(folder.to_path_buf()), entry, false).0 {
        Ok(prog) => prog,
        Err(said) => panic!("the program does not compile: {said:?}"),
    };
    let mut machine = Machine::new();
    let mut code = Code::new(&prog);
    let mut shared: HashMap<String, Value> = HashMap::new();
    let mut out = std::io::stdout().lock();
    for name in prog.shared.keys() {
        let init = &prog.shared_of(name).expect("a shared").init;
        let func = code.add(init, &[]);
        let result = machine.run(&code, func, Vec::new(), &mut Server(&prog), &NoNames);
        if let Ok(value) = &result {
            shared.insert(name.to_string(), value.clone());
        }
        let (kind, said) = outcome(result);
        let fields = vec![("file", Json::Text(entry.to_string())), ("shared", Json::Text(name.to_string())), (kind, said)];
        writeln!(out, "{}", line(fields)).expect("the output");
    }
    for call in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut parts = call.split('\t');
        let name = parts.next().expect("a pure");
        let bytes: Vec<&str> = parts.collect();
        let args: Vec<Value> =
            bytes.iter().map(|arg| codec::decode(&unhex(arg).expect("hex")).expect("a value")).collect();
        let func = code.pure(name).expect("a pure of the program");
        let (kind, said) = outcome(machine.run(&code, func, args, &mut Server(&prog), &shared));
        let fields = vec![
            ("file", Json::Text(entry.to_string())),
            ("pure", Json::Text(name.to_string())),
            ("args", Json::List(bytes.iter().map(|arg| Json::Text((*arg).to_string())).collect())),
            (kind, said),
        ];
        writeln!(out, "{}", line(fields)).expect("the output");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "record" {
        return record_of(Path::new(&args[2]), &args[3]);
    }
    let (cases, out) = (Path::new(&args[1]), &args[2]);
    let mut programs = Vec::new();
    for file in std::io::stdin().lock().lines().map_while(Result::ok) {
        let path = cases.join(&file);
        let source = read_source(&std::fs::read_to_string(&path).expect("the program"));
        let dir = path.parent().expect("a folder");
        let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
        let Ok(prog) = resolve_program(&source, &Disk(dir.to_path_buf()), &entry, false).0 else { continue };
        let mut pures = Vec::new();
        for name in prog.pures.keys() {
            let Some(pure) = prog.pure(name) else { continue };
            pures.push(record(vec![
                ("name", Value::text(name)),
                ("params", Value::List(pure.params.iter().map(|param| Value::text(param.name.as_str())).collect())),
                ("body", expr_value(&pure.body)),
            ]));
        }
        programs.push(record(vec![("file", Value::text(file.as_str())), ("pures", Value::List(pures.into()))]));
    }
    let bytes = codec::encode(&Value::List(programs.into())).expect("values");
    std::fs::write(out, bytes).expect("the file");
}
