//! What holds compiled code to the evaluator (docs/design/compiled.md, "The rule of the same result"), and the
//! screens of a program as the sources draw them.
//!
//!   skelpy-compiled <folder> [conformance]
//!   skelpy-compiled screens <file.sky> <folder> <runtime>
//!   skelpy-compiled sessions <folder> [repository [seed]]
//!
//! It writes into the folder the pures of each program of the conformance suite's record of the evaluator
//! (`conformance/spec/eval.jsonl`) as a module of JavaScript, what they compute with, and `calls.json`: each call of
//! the record of a pure that is compiled, with its arguments as the bytes of their values, what the evaluator gives of
//! it now, a value or a stop, and the steps it counts. `same.js`, beside this, makes the calls in JavaScript, in Node
//! and in a browser, and says each that gives another value, that gives one where the evaluator stops, or that counts
//! fewer steps than it.
//!
//! Beside them it writes the engine, the evaluator as a page asks it, and `asked.json`: each pure of the same
//! programs, compiled or not, asked of the engine as a screen asks an expression (`asked.rs`). `asked.js` asks each,
//! and says each the engine answers otherwise than the evaluator does.

use serde_json::{Value as Json, json};
mod asked;
mod edges;
mod random;
mod sessions;

use skelpy_core::check::program::Program;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoNames};
use skelpy_core::package::MapTree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::SType;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::{Value, codec, hex, unhex};
use skelpy_runtime::disk::DiskTree;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

// What the evaluator of the record is given: the versions of the records, and a count of the steps it takes.
struct Server<'p> {
    prog: &'p Program,
    spent: u64,
}

impl Hooks for Server<'_> {
    fn version(&self, record: &str) -> i64 {
        self.prog.version_of(record)
    }

    fn spent(&mut self, steps: u64) {
        self.spent += steps;
    }

    // What only a page knows is the same of every window the engine is asked with (`asked.js`): a call of `save`
    // given 1 is on its way and was refused as full, the window lost its server, and 2 was forgotten.
    fn pending(&self, name: &str, first: &[Value]) -> bool {
        name == "save" && first == [Value::Int(1)]
    }

    fn refusal(&self, name: &str, first: &[Value]) -> Value {
        if self.pending(name, first) { Value::Some(Value::text("full").into()) } else { Value::None }
    }

    fn offline(&self) -> bool {
        true
    }

    fn forgotten(&self, who: &Value) -> bool {
        *who == Value::Int(2)
    }
}

// A call of the record: the pure, and its arguments as their bytes.
type Call = (String, Vec<String>);

// The calls of the record, by the file of their program, in its order.
fn record(conformance: &Path) -> Result<Vec<(String, Vec<Call>)>, String> {
    let path = conformance.join("spec/eval.jsonl");
    let text = std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let mut files: Vec<(String, Vec<Call>)> = Vec::new();
    for line in text.lines() {
        let line: Json = serde_json::from_str(line).map_err(|err| format!("{}: {err}", path.display()))?;
        let file = line["file"].as_str().ok_or("a line with no file")?;
        if files.last().is_none_or(|(last, _)| last != file) {
            files.push((file.to_string(), Vec::new()));
        }
        let Some(pure) = line["pure"].as_str() else { continue };
        let args = line["args"].as_array().ok_or("a call with no arguments")?;
        let args = args.iter().filter_map(|arg| arg.as_str().map(str::to_string)).collect();
        files.last_mut().expect("a file").1.push((pure.to_string(), args));
    }
    Ok(files)
}

// The values the calls of a program are made of, each said once, by its bytes.
#[derive(Default)]
struct Values {
    bytes: Vec<String>,
    at: HashMap<String, usize>,
}

impl Values {
    fn of(&mut self, bytes: String) -> usize {
        if let Some(at) = self.at.get(&bytes) {
            return *at;
        }
        self.bytes.push(bytes.clone());
        self.at.insert(bytes, self.bytes.len() - 1);
        self.bytes.len() - 1
    }
}

// What is counted as the programs are gone through.
#[derive(Default)]
struct Counted {
    compiled: usize,
    calls: usize,
    engine: BTreeMap<String, usize>,
}

// A program: its pures compiled to a module, and each call of one that is compiled, those recorded and those made of
// the edges of its parameters' kinds, at most `most` of a pure, with what the evaluator gives of it. None when no pure
// of it is compiled.
fn program(
    (file, module): (&str, &str),
    prog: &Program,
    recorded: &[Call],
    most: usize,
    counted: &mut Counted,
) -> Result<Option<(String, Json)>, String> {
    let pures = skelpy_front::pures(prog, "./runtime");
    for (_, why) in &pures.engine {
        *counted.engine.entry(why.clone()).or_default() += 1;
    }
    counted.compiled += pures.compiled.len();
    if pures.compiled.is_empty() {
        return Ok(None);
    }
    let mut machine = Machine::new();
    let mut code = Code::new(prog);
    let shared = shared(prog, &mut code, &mut machine);
    let names: BTreeMap<&String, String> =
        shared.iter().filter_map(|(name, value)| Some((name, hex(&codec::encode(value).ok()?)))).collect();
    let mut values = Values::default();
    let mut calls = Vec::new();
    for (at, pure) in pures.compiled.iter().enumerate() {
        let func = code.pure(&pure.name).ok_or_else(|| format!("{file}: no pure {}", pure.name))?;
        let mut all: Vec<Vec<Value>> = Vec::new();
        for (_, args) in recorded.iter().filter(|(name, _)| *name == pure.name) {
            let args: Option<Vec<Value>> =
                args.iter().map(|arg| unhex(arg).and_then(|bytes| codec::decode(&bytes).ok())).collect();
            all.push(args.ok_or_else(|| format!("{file}: an argument of {} is no value", pure.name))?);
        }
        let params: Vec<&SType> = prog.pure(&pure.name).expect("a pure").params.iter().map(|param| &param.ty).collect();
        all.extend(edges::calls(prog, &params, most, edges::seed_of(file) ^ edges::seed_of(&pure.name)));
        for args in all {
            let said: Option<Vec<usize>> =
                args.iter().map(|arg| codec::encode(arg).ok().map(|bytes| values.of(hex(&bytes)))).collect();
            let Some(said) = said else { continue };
            let mut server = Server { prog, spent: 0 };
            let result = machine.run(&code, func, args, &mut server, &shared);
            let gives = match result.ok().and_then(|value| codec::encode(&value).ok()) {
                Some(bytes) => json!(values.of(hex(&bytes))),
                None => json!(-1),
            };
            calls.push(json!([at, said, gives, server.spent]));
            counted.calls += 1;
        }
    }
    let called: Vec<&String> = pures.compiled.iter().map(|pure| &pure.name).collect();
    let values = values.bytes;
    let said =
        json!({ "file": file, "module": module, "names": names, "pures": called, "values": values, "calls": calls });
    Ok(Some((pures.module, said)))
}

// What each shared of a program starts as, which its pures read: one whose start stops is left out, as in the record.
fn shared(prog: &Program, code: &mut Code, machine: &mut Machine) -> HashMap<String, Value> {
    let mut shared: HashMap<String, Value> = HashMap::new();
    for name in prog.shared.keys() {
        let init = &prog.shared_of(name).expect("a shared").init;
        let func = code.add(init, &[]);
        let mut server = Server { prog, spent: 0 };
        if let Ok(value) = machine.run(code, func, Vec::new(), &mut server, &NoNames) {
            shared.insert(name.to_string(), value);
        }
    }
    shared
}

// How many calls of a pure are made of the edges of its parameters' kinds: of one of the suite's programs, of one of
// `edges.sky`, where two parameters are given every two of their values, and of one made at random.
const OF_THE_SUITE: usize = 48;
const OF_THE_EDGES: usize = 1800;
const OF_ONE_AT_RANDOM: usize = 40;
// The pures of a program made at random, and the seed of the first of the programs when none is given.
const AT_RANDOM: usize = 250;
const SEED: u32 = 0x5ce1_b7a3;

fn run(out: &Path, conformance: &Path, seeds: &[u32]) -> Result<(), String> {
    let written = |name: &str, bytes: &[u8]| {
        let path = out.join(name);
        std::fs::create_dir_all(path.parent().expect("a folder"))
            .map_err(|err| format!("{}: {err}", path.display()))?;
        std::fs::write(&path, bytes).map_err(|err| format!("{}: {err}", path.display()))
    };
    let write = |name: &str, text: &str| written(name, text.as_bytes());
    write("runtime/kinds.js", skelpy_front::KINDS)?;
    write("runtime/values.js", skelpy_front::VALUES)?;
    write("runtime/codec.js", skelpy_front::CODEC)?;
    write("runtime/engine.js", skelpy_front::ENGINE_JS)?;
    written("runtime/engine.wasm", skelpy_front::ENGINE)?;
    write("same.js", include_str!("../same.js"))?;
    write("asked.js", include_str!("../asked.js"))?;
    let mut counted = Counted::default();
    let mut programs = Vec::new();
    let mut keep = |made: Option<(String, Json)>, module: &str| -> Result<(), String> {
        if let Some((text, said)) = made {
            write(module, &text)?;
            programs.push(said);
        }
        Ok(())
    };
    // What the engine is asked, of the same programs, and how many calls that is.
    let mut of_engine = Vec::new();
    let mut asked = 0;
    let (said, calls) = asked::page()?;
    of_engine.push(said);
    asked += calls;
    let mut ask = |file: &str, prog: &Program, called: &[Call], most: usize| -> Result<(), String> {
        if let Some((said, calls)) = asked::program(file, prog, called, most)? {
            of_engine.push(said);
            asked += calls;
        }
        Ok(())
    };

    let edges = resolve_program(&read_source(include_str!("../edges.sky")), &MapTree::default(), "edges.sky", false).0;
    let Ok(edges) = edges else { return Err("edges.sky does not compile".to_string()) };
    keep(program(("edges.sky", "edges.js"), &edges, &[], OF_THE_EDGES, &mut counted)?, "edges.js")?;
    ask("edges.sky", &edges, &[], OF_THE_EDGES)?;
    let of_edges = (counted.compiled, counted.calls);
    counted.engine.clear();
    // Each of its pures is compiled, but those named for the evaluator, of which none is.
    let compiled = skelpy_front::pures(&edges, "./runtime");
    let named = |name: &str| name.starts_with("engine_");
    if let Some(one) = compiled.compiled.iter().find(|pure| named(&pure.name)) {
        return Err(format!("edges.sky: {} is compiled, and is the evaluator's", one.name));
    }
    if let Some((name, why)) = compiled.engine.iter().find(|(name, _)| !named(name)) {
        return Err(format!("edges.sky: {name} is not compiled: {why}"));
    }

    // The programs made at random, each kept beside its module, so that a call that is apart can be read.
    for seed in seeds {
        let (file, module) = (format!("random-{seed:08x}.sky"), format!("random-{seed:08x}.js"));
        let source = random::source(*seed, AT_RANDOM);
        write(&file, &source)?;
        let Ok(prog) = resolve_program(&read_source(&source), &MapTree::default(), &file, false).0 else {
            return Err(format!("{file}, made at random, does not compile: {}", out.join(&file).display()));
        };
        keep(program((&file, &module), &prog, &[], OF_ONE_AT_RANDOM, &mut counted)?, &module)?;
        ask(&file, &prog, &[], OF_ONE_AT_RANDOM)?;
    }
    let at_random = (counted.compiled - of_edges.0, counted.calls - of_edges.1);
    if !counted.engine.is_empty() {
        return Err(format!("a program made at random holds what is not compiled: {:?}", counted.engine));
    }

    let cases = conformance.join("cases");
    for (at, (file, called)) in record(conformance)?.into_iter().enumerate() {
        let path = cases.join(&file);
        let source = std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let dir = path.parent().expect("a folder");
        let entry = path.file_name().expect("a name").to_string_lossy().into_owned();
        let Ok(prog) = resolve_program(&read_source(&source), &DiskTree::new(dir), &entry, false).0 else {
            return Err(format!("{file} is in the record and does not compile"));
        };
        let module = format!("m{at}.js");
        keep(program((&file, &module), &prog, &called, OF_THE_SUITE, &mut counted)?, &module)?;
        ask(&file, &prog, &called, OF_THE_SUITE)?;
    }
    write("calls.json", &serde_json::to_string(&programs).map_err(|err| err.to_string())?)?;
    write("asked.json", &serde_json::to_string(&of_engine).map_err(|err| err.to_string())?)?;
    println!("{} pures compiled, {} calls of them", counted.compiled, counted.calls);
    println!("  edges.sky: {} pures, {} calls", of_edges.0, of_edges.1);
    println!("  {} programs made at random: {} pures, {} calls", seeds.len(), at_random.0, at_random.1);
    println!("{asked} calls asked of the engine, of {} programs", of_engine.len());
    let mut reasons: Vec<(String, usize)> = counted.engine.into_iter().collect();
    reasons.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    println!("{} pures of the suite are the evaluator's:", reasons.iter().map(|(_, n)| n).sum::<usize>());
    for (why, n) in reasons {
        println!("  {n:5}  {why}");
    }
    Ok(())
}

// The screens of a program, each that is compiled written to the folder as a module of its own, which reads what it
// is drawn with from `runtime`, the sources as they are written and not the one module `skelpy build` joins them to.
// So a mistake made on purpose in a source is a text put in the place of another (`scripts/screens.ts`).
fn screens(file: &Path, out: &Path, runtime: &str) -> Result<(), String> {
    let source = std::fs::read_to_string(file).map_err(|err| format!("{}: {err}", file.display()))?;
    let dir = file.parent().expect("a folder");
    let entry = file.file_name().expect("a name").to_string_lossy().into_owned();
    let Ok(prog) = resolve_program(&read_source(&source), &DiskTree::new(dir), &entry, false).0 else {
        return Err(format!("{} does not compile", file.display()));
    };
    std::fs::create_dir_all(out).map_err(|err| format!("{}: {err}", out.display()))?;
    for name in prog.screens.keys() {
        let Ok(screen) = skelpy_front::screen(&prog, name, runtime) else { continue };
        let files = [(format!("{name}.js"), Some(screen.module)), (format!("{name}.e.js"), screen.reserve)];
        for (file, text) in files {
            let (path, Some(text)) = (out.join(file), text) else { continue };
            std::fs::write(&path, text).map_err(|err| format!("{}: {err}", path.display()))?;
        }
    }
    Ok(())
}

// The windows of the programs of a repository and what the client's session did of each, written to the folder with
// the session of a compiled page and what does them again with it (`sessions.js`).
fn sessions(out: &Path, root: &Path, seed: u32) -> Result<(), String> {
    let write = |name: &str, text: &str| {
        let path = out.join(name);
        std::fs::create_dir_all(path.parent().expect("a folder"))
            .map_err(|err| format!("{}: {err}", path.display()))?;
        std::fs::write(&path, text).map_err(|err| format!("{}: {err}", path.display()))
    };
    write("runtime/kinds.js", skelpy_front::KINDS)?;
    write("runtime/codec.js", skelpy_front::CODEC)?;
    write("runtime/session.js", skelpy_front::SESSION)?;
    write("sessions.js", include_str!("../sessions.js"))?;
    let scratch = out.join("servers");
    let (said, windows, steps) = sessions::sessions(root, &scratch, seed)?;
    // The logs of the servers are not what is read: what their windows were sent is.
    let _ = std::fs::remove_dir_all(&scratch);
    write("sessions.json", &serde_json::to_string(&said).map_err(|err| err.to_string())?)?;
    println!("{windows} windows, {steps} steps of them");
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let usage = "usage: skelpy-compiled <folder> [conformance [seed...]]\n       skelpy-compiled screens <file.sky> <folder> <runtime>\n       skelpy-compiled sessions <folder> [repository [seed]]";
    let Some(out) = args.next() else {
        eprintln!("{usage}");
        return ExitCode::from(2);
    };
    if out == "screens" {
        let (Some(file), Some(out), Some(runtime), None) = (args.next(), args.next(), args.next(), args.next()) else {
            eprintln!("{usage}");
            return ExitCode::from(2);
        };
        return match screens(Path::new(&file), Path::new(&out), &runtime) {
            Ok(()) => ExitCode::SUCCESS,
            Err(said) => {
                eprintln!("{said}");
                ExitCode::FAILURE
            }
        };
    }
    if out == "sessions" {
        let Some(out) = args.next() else {
            eprintln!("{usage}");
            return ExitCode::from(2);
        };
        let root = args.next().map_or_else(|| PathBuf::from("."), PathBuf::from);
        let Ok(seed) = args.next().map_or(Ok(SEED), |seed| u32::from_str_radix(&seed, 16)) else {
            eprintln!("a seed is a number of 32 bits in hexadecimal");
            return ExitCode::from(2);
        };
        return match sessions(Path::new(&out), &root, seed) {
            Ok(()) => ExitCode::SUCCESS,
            Err(said) => {
                eprintln!("{said}");
                ExitCode::FAILURE
            }
        };
    }
    let conformance = args.next().map_or_else(|| PathBuf::from("conformance"), PathBuf::from);
    // The seeds of the programs made at random, in hexadecimal: the one every run makes, or those asked for.
    let seeds: Result<Vec<u32>, _> = args.map(|seed| u32::from_str_radix(&seed, 16)).collect();
    let Ok(mut seeds) = seeds else {
        eprintln!("a seed is a number of 32 bits in hexadecimal");
        return ExitCode::from(2);
    };
    if seeds.is_empty() {
        seeds.push(SEED);
    }
    match run(Path::new(&out), &conformance, &seeds) {
        Ok(()) => ExitCode::SUCCESS,
        Err(said) => {
            eprintln!("{said}");
            ExitCode::FAILURE
        }
    }
}
