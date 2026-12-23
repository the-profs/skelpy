//! `skelpy build`: `dist/` with the screens, the browser's runtime, and a server of the program for each system. A
//! built server is the `skelpy` command of its system with the program it serves after it: it needs no source tree and
//! nothing beside it but its log, since what it serves was checked when it was built.
//!
//! After the command come the program's files, then a trailer: the length of the files, the hash of them, and a word
//! that says a program is there. The command reads its own end when it starts, and serves what it finds.

use crate::End;
use crate::args::{Command, Flag, Kind, Parsed, Usage, parse_args, usage_of};
use crate::check::{entry_of, lines_of};
use crate::dev::{Started, launch, port_of};
use skelpy_core::errors::render::{COMMAND, render_errors};
use skelpy_core::hash::Sha256;
use skelpy_core::package::manifest::{Require, check_manifest};
use skelpy_core::package::read::{Reading, read_units, resolve_program};
use skelpy_core::package::{Failure, MapTree, Tree};
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Rec, Value, base64, codec, unbase64};
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::serve::new_token;
use skelpy_runtime::world::{Ids, World};
use skelpy_server::{Files, Options, page};
use std::collections::BTreeMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAGIC: &[u8] = b"skelpy program 1";
const TRAILER: usize = 8 + 32 + MAGIC.len();

/// The program's own file, among the files a built server carries. A module's name starts with a letter, so no module
/// is carried under this name.
pub const ENTRY: &str = "_program.sky";

/// The systems a server is built for, besides this one.
const TARGETS: [&str; 5] = ["linux-x64", "linux-arm64", "windows-x64", "darwin-x64", "darwin-arm64"];

/// What a built server carries: the program's name, the version of skelpy that built it, the program's files, and the
/// files its views import, as they are. The browser's runtime is the server's own.
pub struct Carried {
    pub name: String,
    pub version: String,
    pub files: BTreeMap<String, String>,
    pub blobs: BTreeMap<String, Vec<u8>>,
}

fn record_of(fields: impl Iterator<Item = (String, Value)>) -> Value {
    Value::Rec(Rec::sorted(fields.map(|(name, value)| (Arc::from(name.as_str()), value)).collect()))
}

/// What comes after the command in a built server: the program's files, and the trailer that says they are there.
///
/// # Errors
/// A program too large to carry.
pub fn payload(carried: &Carried) -> Result<Vec<u8>, String> {
    let files = record_of(carried.files.iter().map(|(path, text)| (path.clone(), Value::text(text.as_str()))));
    let blobs =
        record_of(carried.blobs.iter().map(|(path, bytes)| (path.clone(), Value::text(base64(bytes).as_str()))));
    let body = codec::encode(&record_of(
        [
            ("name".to_string(), Value::text(carried.name.as_str())),
            ("version".to_string(), Value::text(carried.version.as_str())),
            ("files".to_string(), files),
            ("blobs".to_string(), blobs),
        ]
        .into_iter(),
    ))
    .map_err(|_| "the program is too large to carry".to_string())?;
    let mut hash = Sha256::new();
    hash.update(&body);
    let mut out = body.clone();
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&hash.finish());
    out.extend_from_slice(MAGIC);
    Ok(out)
}

/// The program a binary carries, or none for one that carries none, as the `skelpy` command itself.
///
/// # Errors
/// A binary that says it carries a program, and does not carry it whole.
pub fn carried_by(path: &Path) -> Result<Option<Carried>, String> {
    let Ok(mut file) = std::fs::File::open(path) else { return Ok(None) };
    let shown = path.display();
    let size = file.metadata().map_err(|err| err.to_string())?.len();
    let trailer = TRAILER as u64;
    if size < trailer {
        return Ok(None);
    }
    let mut tail = [0u8; TRAILER];
    file.seek(SeekFrom::Start(size - trailer))
        .and_then(|_| file.read_exact(&mut tail))
        .map_err(|err| err.to_string())?;
    if &tail[40..] != MAGIC {
        return Ok(None);
    }
    let mut eight = [0u8; 8];
    eight.copy_from_slice(&tail[..8]);
    let length = u64::from_le_bytes(eight);
    if length > size - trailer {
        return Err(format!("{shown} says it carries a program, and is too short for it"));
    }
    let mut body = vec![0u8; usize::try_from(length).map_err(|err| err.to_string())?];
    file.seek(SeekFrom::Start(size - trailer - length))
        .and_then(|_| file.read_exact(&mut body))
        .map_err(|err| err.to_string())?;
    let mut hash = Sha256::new();
    hash.update(&body);
    if hash.finish()[..] != tail[8..40] {
        return Err(format!("the program that {shown} carries is damaged"));
    }
    let value = codec::decode(&body).map_err(|_| format!("the program that {shown} carries is damaged"))?;
    let text = |name: &str| match value.field(name) {
        Some(Value::Text(text)) => text.to_string(),
        _ => String::new(),
    };
    let fields = |name: &str| -> Vec<(String, String)> {
        match value.field(name) {
            Some(Value::Rec(rec)) => rec
                .iter()
                .filter_map(|(path, text)| match text {
                    Value::Text(text) => Some((path.to_string(), text.to_string())),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let blobs =
        fields("blobs").into_iter().filter_map(|(path, text)| unbase64(&text).map(|bytes| (path, bytes))).collect();
    Ok(Some(Carried {
        name: text("name"),
        version: text("version"),
        files: fields("files").into_iter().collect(),
        blobs,
    }))
}

// The packages a program requires by their path, from its manifest.
fn required_paths(tree: &dyn Tree) -> Result<Vec<(String, String)>, Failure> {
    let Some(text) = tree.read("sky.json").map_err(Failure::Said)? else { return Ok(Vec::new()) };
    let json = parse_json(&text).ok_or_else(|| Failure::Said("sky.json is not JSON".into()))?;
    let manifest = check_manifest(&json, true).map_err(Failure::Said)?;
    Ok(manifest
        .require
        .into_iter()
        .filter_map(|(name, wanted)| match wanted {
            Require::Path(path) => Some((name, path)),
            Require::Version(_) => None,
        })
        .collect())
}

/// What a program is made of, from its folder: its source, the files of its modules and views, its `app.css`,
/// `sky.json`, and `sky.lock.json` when it has them, and the files of each package it uses; and the files its views
/// import, as they are. It is read from these alone before it is carried, so a package that does not match its lock is
/// found by `build` and not by the server.
///
/// # Errors
/// A mistake in the program, or a file that cannot be read.
pub fn collect_program(file: &str, source: &str, reading: &mut Reading) -> Result<MapTree, Failure> {
    let at = Path::new(file);
    let dir = at.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let entry = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let tree = DiskTree::new(dir);
    let (units, read) = read_units(source, &tree, &entry, false);
    *reading = read;
    let units = units?;
    let mut carried = MapTree::default();
    carried.files.insert(ENTRY.to_string(), source.to_string());
    for (_, path) in &reading.assets {
        if let Some(bytes) = tree.bytes(path).map_err(Failure::Said)? {
            carried.blobs.insert(path.clone(), bytes);
        }
    }
    for path in &reading.own {
        if let Some(text) = reading.source(path) {
            carried.files.insert(path.clone(), text.to_string());
        }
    }
    for extra in ["app.css", "sky.lock.json", "sky.json"] {
        if let Some(text) = tree.read(extra).map_err(Failure::Said)? {
            carried.files.insert(extra.to_string(), text);
        }
    }
    let paths = required_paths(&tree)?;
    let path_of = |pkg: &str| paths.iter().find(|(name, _)| name == pkg).map(|(_, path)| path.clone());
    for item in units.iter().flat_map(|unit| unit.items.iter()) {
        let ItemKind::Use { package, .. } = &item.kind else { continue };
        // `use shop.rounding` is the module `rounding` of `shop`, when `shop.rounding` is no package of its own.
        let whole = tree.read(&format!("packages/{package}/sky.json")).map_err(Failure::Said)?.is_some()
            || path_of(package).is_some()
            || !package.contains('.');
        let pkg = if whole { package.as_str() } else { &package[..package.rfind('.').unwrap_or(package.len())] };
        let folder = format!("packages/{pkg}");
        // A package required by its path is carried under packages/, where the built server reads it.
        let there = path_of(pkg).and_then(|path| tree.at(&path));
        let (from, at): (&dyn Tree, &str) = match &there {
            Some(there) => (there.as_ref(), ""),
            None => (&tree, folder.as_str()),
        };
        for name in from.list(at) {
            let path = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
            if let Ok(Some(text)) = from.read(&path) {
                carried.files.insert(format!("{folder}/{name}"), text);
            }
        }
    }
    let (checked, read) = resolve_program(source, &carried, ENTRY, false);
    if let Err(err) = checked {
        *reading = read;
        return Err(err);
    }
    Ok(carried)
}

// The system this command runs on, as a server is named for it.
fn host_target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "windows-x64",
        ("macos", "aarch64") => "darwin-arm64",
        ("macos", _) => "darwin-x64",
        (_, "aarch64") => "linux-arm64",
        _ => "linux-x64",
    }
}

// The command of the system a server is built for, which it carries its program after: this one, for this system, or
// one in the folder given by `--runtime`, as a release publishes them.
fn runtime_for(target: &str, folder: Option<&str>) -> Result<PathBuf, String> {
    let exe = if target.starts_with("windows") { ".exe" } else { "" };
    let name = format!("skelpy-{target}{exe}");
    if let Some(folder) = folder {
        let path = Path::new(folder).join(&name);
        return if path.exists() { Ok(path) } else { Err(format!("no {name} in {folder}")) };
    }
    if target == host_target() {
        return std::env::current_exe().map_err(|err| err.to_string());
    }
    Err(format!("give --runtime <folder> with {name} to build for it"))
}

fn written(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|err| format!("{}: {err}", path.display()))
}

/// Runs `skelpy build`.
#[allow(clippy::too_many_lines, reason = "the build as the first build makes it, step by step")]
pub fn run(args: &Parsed) -> End {
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let Ok(bytes) = std::fs::read(&file) else { return End::Failed(format!("no file {file}")) };
    let source = read_source(&String::from_utf8_lossy(&bytes));
    let mut reading = Reading::default();
    let carried = match collect_program(&file, &source, &mut reading) {
        Ok(carried) => carried,
        Err(Failure::Said(why)) => return End::Failed(why),
        Err(Failure::Mistake(err)) => {
            eprintln!("{}", render_errors(&err, &file, &lines_of(&source, &reading), &COMMAND));
            return End::Code(1);
        }
    };
    let prog = match crate::check::compiled(&file, false) {
        Ok(prog) => Arc::new(prog),
        Err(end) => return end,
    };
    let world = World::new(prog.clone(), Ids::Random);
    let dist = Path::new("dist");
    if let Err(err) = std::fs::create_dir_all(dist.join("screens")) {
        return End::Failed(format!("dist/screens: {err}"));
    }
    for name in prog.screens.keys() {
        let Ok(bytes) = codec::encode(&world.screen_payload(name)) else {
            return End::Failed(format!("the screen {name} is too large"));
        };
        if let Err(why) = written(&dist.join("screens").join(format!("{name}.bin")), &bytes) {
            return End::Failed(why);
        }
    }
    let html = page::page_html(&[], &prog.sheets, &prog.fonts, prog.window_zones());
    // The browser's runtime, its module at the name of its address.
    let module = page::MODULE.trim_start_matches('/');
    let mut files = vec![
        ("runtime.js", page::RUNTIME_JS.plain),
        (module, page::RUNTIME_WASM.plain),
        ("index.html", html.as_bytes()),
        ("app.sky", source.as_bytes()),
    ];
    if prog.window_zones() {
        files.push((page::ZONES_AT.trim_start_matches('/'), page::ZONES.plain));
    }
    for (name, bytes) in files {
        if let Err(why) = written(&dist.join(name), bytes) {
            return End::Failed(why);
        }
    }
    let name = Path::new(&file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let name = name.strip_suffix(".sky").unwrap_or(&name).to_string();
    let carried = Carried {
        name: name.clone(),
        version: skelpy_core::VERSION.to_string(),
        files: carried.files,
        blobs: carried.blobs,
    };
    let carried = match payload(&carried) {
        Ok(carried) => carried,
        Err(why) => return End::Failed(why),
    };
    let mut targets: Vec<&str> = vec![host_target()];
    if !args.has("--host") {
        targets.extend(TARGETS.iter().filter(|target| **target != host_target()));
    }
    let dist_absolute = std::path::absolute(dist).unwrap_or_else(|_| dist.to_path_buf());
    let mut results: Vec<Json> = Vec::new();
    let mut built: Vec<String> = Vec::new();
    for target in targets {
        let exe = if target.starts_with("windows") { ".exe" } else { "" };
        let outfile = dist_absolute.join(format!("{name}-{target}{exe}"));
        let shown = outfile.to_string_lossy().into_owned();
        let mut said = vec![("target".to_string(), Json::Text(target.into()))];
        let made = runtime_for(target, args.value("--runtime")).and_then(|runtime| {
            let mut bytes = std::fs::read(&runtime).map_err(|_| format!("no {}", runtime.display()))?;
            bytes.extend_from_slice(&carried);
            written(&outfile, &bytes)?;
            #[cfg(unix)]
            if !target.starts_with("windows") {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&outfile, std::fs::Permissions::from_mode(0o755))
                    .map_err(|err| format!("{shown}: {err}"))?;
            }
            Ok(())
        });
        said.push(("ok".into(), Json::Bool(made.is_ok())));
        said.push(("outfile".into(), Json::Text(shown.clone())));
        match made {
            Ok(()) => built.push(format!("{name}-{target}{exe}")),
            Err(why) => {
                eprintln!("{target}: {why}");
                said.push(("why".into(), Json::Text(why)));
            }
        }
        results.push(Json::Object(said));
    }
    if let Err(why) = written(&dist.join("targets.json"), format!("{}\n", Json::List(results).pretty()).as_bytes()) {
        return End::Failed(why);
    }
    if built.is_empty() {
        return End::Failed("built nothing".into());
    }
    let screens = prog.screens.len();
    println!("built {} ({screens} screen{})", built.join(", "), if screens == 1 { "" } else { "s" });
    End::Code(0)
}

// The flags of a built server.
const SERVER_FLAGS: &[Flag] = &[
    Flag {
        name: "--data",
        kind: Kind::Text,
        value: Some("<folder>"),
        help: "where the log is; SKELPY_DATA, or beside the server",
    },
    Flag { name: "--port", kind: Kind::Port, value: Some("<port>"), help: "the port to listen on; PORT, or 4173" },
    Flag {
        name: "--host",
        kind: Kind::Text,
        value: Some("<address>"),
        help: "the address to listen on; every one when not given",
    },
    Flag {
        name: "--take-over",
        kind: Kind::Switch,
        value: None,
        help: "take the place of the server that holds the log, once this version is checked against it",
    },
    Flag { name: "--version", kind: Kind::Switch, value: None, help: "say the program and the version of skelpy" },
    Flag { name: "--help", kind: Kind::Switch, value: None, help: "say this" },
];

/// A built server: this command with a program after it. It serves that program, and is not a command.
pub fn serve_carried(program: Carried, words: &[String]) -> End {
    // The name is the program's, for as long as the process lives.
    let name: &'static str = Box::leak(program.name.clone().into_boxed_str());
    let command =
        Command { name, args: "", min: 0, max: 0, help: "serve the program this server carries", flags: SERVER_FLAGS };
    // A mistake in how it was started is said with its own usage.
    let usage = usage_of(&command).replace(&format!("skelpy {name}"), name);
    let wrong = |Usage(why): Usage| {
        eprintln!("skelpy: {why}");
        eprintln!("\n{usage}");
        End::Code(2)
    };
    let args = match parse_args(&command, words) {
        Ok(args) => args,
        Err(usage) => return wrong(usage),
    };
    if args.has("--help") {
        println!("{usage}");
        return End::Code(0);
    }
    if args.has("--version") {
        println!("{name} on skelpy {}", program.version);
        return End::Code(0);
    }
    let port = match port_of(&args) {
        Ok(port) => port,
        Err(usage) => return wrong(usage),
    };
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let data: PathBuf = match args.value("--data").map(str::to_string).or_else(|| std::env::var("SKELPY_DATA").ok()) {
        Some(data) => data.into(),
        None => beside.unwrap_or_else(|| ".".into()),
    };
    if let Err(err) = std::fs::create_dir_all(&data) {
        return End::Failed(format!("{}: {err}", data.display()));
    }
    let tree = MapTree { files: program.files, blobs: program.blobs };
    let source = tree.files.get(ENTRY).cloned().unwrap_or_default();
    let prog = match resolve_program(&source, &tree, ENTRY, false) {
        (Ok(prog), _) => Arc::new(prog),
        (Err(Failure::Said(why)), _) => return End::Failed(why),
        (Err(Failure::Mistake(err)), reading) => {
            eprintln!("{}", render_errors(&err, ENTRY, &lines_of(&source, &reading), &COMMAND));
            return End::Code(1);
        }
    };
    let log = data.join(format!("{name}.sky.log"));
    let opts = Options {
        files: Files(Arc::new(tree)),
        log: Some(log),
        port,
        hostname: args.value("--host").map(str::to_string),
        embedded: true,
        operator_token: new_token(),
        ..Options::default()
    };
    // A path of the program's data, an SQLite file, is read beside its log, and so are the operator's keys.
    let started = Started { keys: data.join("sky.operator.json"), data, take_over: args.has("--take-over") };
    launch(&prog, opts, &started)
}

#[cfg(test)]
mod tests {
    use super::{Carried, carried_by, payload};
    use std::collections::BTreeMap;

    #[test]
    fn the_program_after_a_binary_is_read_back_whole_and_a_binary_without_one_carries_nothing() {
        let dir = std::env::temp_dir().join(format!("skelpy-carry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let runtime = [0x7f, 0x45, 0x4c, 0x46, 1, 2, 3];
        let carried = payload(&Carried {
            name: "app".into(),
            version: "0.3.0".into(),
            files: BTreeMap::from([("app.css".to_string(), "body { color: red }\n".to_string())]),
            blobs: BTreeMap::from([("logo.png".to_string(), vec![0, 159, 146, 150])]),
        })
        .expect("a payload");
        let binary = dir.join("server");
        std::fs::write(&binary, [&runtime[..], &carried].concat()).expect("written");
        let back = carried_by(&binary).expect("read").expect("carried");
        assert_eq!(back.name, "app");
        assert_eq!(back.files.get("app.css").map(String::as_str), Some("body { color: red }\n"));
        assert_eq!(back.blobs.get("logo.png"), Some(&vec![0, 159, 146, 150]));
        std::fs::write(dir.join("plain"), runtime).expect("written");
        assert!(carried_by(&dir.join("plain")).expect("read").is_none());
        let mut damaged = [&runtime[..], &carried].concat();
        damaged[runtime.len() + 3] ^= 0xff;
        std::fs::write(&binary, damaged).expect("written");
        assert!(carried_by(&binary).err().is_some_and(|why| why.ends_with("carries is damaged")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
