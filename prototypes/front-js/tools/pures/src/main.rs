//! The pures of the programs of the conformance suite as a window is sent the pures of its screen (what
//! `skelpy_core::wire::expr_value` writes of each body), so that the prototype of the compiler is held to the record
//! of what an evaluator gives (conformance/spec/eval.jsonl) on the same expressions the engine of a window runs.
//!
//!   pures <conformance/cases> <file to write> < the files of the programs, a line each
//!
//! It writes one value: a list of `{file, pures}`, each pure `{name, params, body}`.

use skelpy_core::package::Tree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::{Rec, Value, codec};
use skelpy_core::wire::expr_value;
use std::io::BufRead;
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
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
