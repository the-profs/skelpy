//! The packages of a program: `skelpy package` makes one, `skelpy publish` writes what it exports, `skelpy add`
//! installs one from a folder, a URL, or the registry, with what it requires, and `skelpy install` puts back every one
//! the lock holds. Everything is decided before anything is written, and what is written is written whole: a package's
//! folder beside its place and then moved there, the manifest and the lock each replaced. See docs/design/packages.md.

use crate::End;
use crate::args::Parsed;
use crate::check::lines_of;
use regex::Regex;
use ring::rand::{SecureRandom as _, SystemRandom};
use skelpy_core::check::compile::compile_units;
use skelpy_core::check::modules::{Unit, link_modules};
use skelpy_core::errors::render::{COMMAND, render_errors};
use skelpy_core::errors::{CompileError, Span};
use skelpy_core::package::manifest::{
    Manifest, Require, check_lock, check_manifest, is_version, package_name_error, satisfies,
};
use skelpy_core::package::read::{
    Contents, File, Reading, canonical_manifest, first_hash, package_contents, package_hash, package_units,
};
use skelpy_core::package::{FILE_BYTES, Failure, MANIFEST_BYTES, Tree};
use skelpy_core::syntax::ast::{Item, ItemKind};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::syntax::parser::item_kind;
use skelpy_core::syntax::show::{show_param, show_type};
use skelpy_core::value::json::{Json, parse_json};
use skelpy_runtime::disk::{DiskTree, replace_file};
use skelpy_runtime::outside::http::get;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

type Out<T> = Result<T, Failure>;

fn said<T>(why: impl Into<String>) -> Out<T> {
    Err(Failure::Said(why.into()))
}

fn mistake<T>(span: &Span, reason: impl Into<String>) -> Out<T> {
    Err(Failure::Mistake(CompileError::new(span.clone(), reason)))
}

/// How long a file of a package is waited for.
const FETCH: Duration = Duration::from_mins(1);
/// How many redirects a fetch follows, each to an address a package may be fetched from.
const REDIRECTS: usize = 20;

const STUB: &str = "export pure hello() -> Text {\n  \"hello\"\n}\n";

// ---- paths, as the command line reads them

// A path with its `.` and `..` worked out, as a path resolved from a folder is: the links on the way are kept.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

// A path from a folder, absolute and worked out.
fn resolve(from: &Path, path: &str) -> PathBuf {
    normal(&from.join(path))
}

// The way from one folder to another, written with `/`, and `.` for the same folder.
fn relative(from: &Path, to: &Path) -> String {
    let a: Vec<Component<'_>> = from.components().collect();
    let b: Vec<Component<'_>> = to.components().collect();
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".to_string(); a.len() - same];
    parts.extend(b[same..].iter().map(|part| part.as_os_str().to_string_lossy().into_owned()));
    if parts.is_empty() { ".".to_string() } else { parts.join("/") }
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn here() -> Result<PathBuf, String> {
    std::env::current_dir().map_err(|err| err.to_string())
}

// The folder of the program `add` and `install` work on: the nearest one above that has a `sky.json` of a program, as
// git finds `.git`, or this one.
fn program_folder(start: &Path) -> PathBuf {
    let mut dir = start.to_path_buf();
    loop {
        let in_packages = dir.parent().and_then(Path::file_name).is_some_and(|name| name == "packages");
        if dir.join("sky.json").exists() && !in_packages {
            return dir;
        }
        if !dir.pop() {
            return start.to_path_buf();
        }
    }
}

// ---- JSON as the files hold it

fn json_of(text: &str, what: &str) -> Out<Json> {
    parse_json(text).map_or_else(|| said(format!("{what} is not JSON")), Ok)
}

fn read_json(path: &Path, what: &str) -> Out<Option<Json>> {
    match std::fs::read(path) {
        Ok(bytes) => json_of(&String::from_utf8_lossy(&bytes), what).map(Some),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => said(format!("{}: {err}", shown(path))),
    }
}

fn pretty(value: &Json) -> String {
    format!("{}\n", value.pretty())
}

// A field of an object set where it is, or added at its end.
fn set(fields: &mut Vec<(String, Json)>, key: &str, value: Json) {
    match fields.iter_mut().find(|(one, _)| one == key) {
        Some(slot) => slot.1 = value,
        None => fields.push((key.to_string(), value)),
    }
}

fn field<'a>(fields: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    fields.iter().rev().find(|(one, _)| one == key).map(|(_, value)| value)
}

fn disk(err: &std::io::Error, path: &Path) -> Failure {
    Failure::Said(format!("{}: {err}", shown(path)))
}

// ---- making a package

/// `skelpy package shop.round`: a package in a new folder, its manifest and a front that exports one pure.
fn create_package(parent: &Path, name: &str) -> Out<PathBuf> {
    if let Some(wrong) = package_name_error(Some(&Json::Text(name.to_string()))) {
        return said(wrong);
    }
    let dir = parent.join(name);
    if dir.exists() && (!dir.is_dir() || std::fs::read_dir(&dir).map_or(true, |mut entries| entries.next().is_some())) {
        return said(format!("{name} already exists here, and a new package is made in an empty folder"));
    }
    std::fs::create_dir_all(&dir).map_err(|err| disk(&err, &dir))?;
    let manifest = Json::Object(vec![
        ("name".into(), Json::Text(name.to_string())),
        ("version".into(), Json::Text("0.1.0".into())),
    ]);
    let at = dir.join("sky.json");
    std::fs::write(&at, pretty(&manifest)).map_err(|err| disk(&err, &at))?;
    let at = dir.join("lib.sky");
    std::fs::write(&at, STUB).map_err(|err| disk(&err, &at))?;
    Ok(dir)
}

// ---- fetching a package

// A package, and where it was read from: a folder, written with `/`, or a URL.
struct Fetched {
    contents: Contents,
    source: String,
}

fn is_url(text: &str) -> bool {
    static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^https?://").expect("a pattern"));
    URL.is_match(text)
}

// `skelpy add` takes a folder, a URL, or the name of a package in the registry. A folder is a path that starts with `.`,
// `/`, or a drive, or one that is there; a URL starts with its scheme; anything else is a name. A relative folder is
// read from `from`, the folder the command was run in, which may be below the program's.
fn fetch_package(spec: &str, registry: Option<&str>, from: &Path) -> Out<Fetched> {
    static DRIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z]:[\\/]").expect("a pattern"));
    if is_url(spec) {
        return fetch_url(spec);
    }
    let there = resolve(from, spec);
    // A path from the root, `/x`, is absolute on every system, and `\\x` on Windows, where it is the root of the drive.
    let rooted = spec.starts_with('/') || (cfg!(windows) && spec.starts_with('\\')) || Path::new(spec).is_absolute();
    if spec.starts_with('.') || rooted || DRIVE.is_match(spec) || there.is_dir() {
        return fetch_folder(&there);
    }
    if package_name_error(Some(&Json::Text(spec.to_string()))).is_some() {
        return said(format!("{spec} is not a folder, a URL, or a package name"));
    }
    let Some(registry) = registry else {
        return said(format!(
            "{spec} is not a folder here, and no registry is set: set SKELPY_REGISTRY, or give a folder or a URL"
        ));
    };
    if is_url(registry) {
        return fetch_url(&format!("{}/{spec}", registry.trim_end_matches('/')));
    }
    let cwd = here().map_err(Failure::Said)?;
    fetch_folder(&resolve(&resolve(&cwd, registry), spec))
}

fn fetch_folder(path: &Path) -> Out<Fetched> {
    if !path.join("sky.json").exists() {
        return said(format!("no sky.json in {}", shown(path)));
    }
    let label = shown(path);
    let contents = package_contents(&DiskTree::new(path), "", &label)?;
    Ok(Fetched { contents, source: label.replace('\\', "/") })
}

// A package is fetched over https. Plain http is for a registry on this machine, where nobody can change it on the way.
fn fetchable(address: &str) -> Out<url::Url> {
    let Ok(parsed) = url::Url::parse(address) else { return said(format!("{address} is not a URL")) };
    let loopback = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if parsed.scheme() != "https" && !(parsed.scheme() == "http" && loopback) {
        return said(format!("{address}: a package is fetched over https, and http only from this machine"));
    }
    Ok(parsed)
}

// A file from the network, refused past the limit, and read as UTF-8 without its byte order mark. Each address a
// redirect names is held to what the first is, before it is asked.
fn fetch_text(address: &str, most: usize) -> Out<String> {
    let mut at = fetchable(address)?;
    for _ in 0..=REDIRECTS {
        let got = get(at.as_str(), most as u64, FETCH).map_err(|why| Failure::Said(format!("{address}: {why}")))?;
        if (300..400).contains(&got.status)
            && let Some(location) = &got.location
        {
            let next = at.join(location).map_err(|_| Failure::Said(format!("{location} is not a URL")))?;
            at = fetchable(next.as_str())?;
            continue;
        }
        if !(200..300).contains(&got.status) {
            return said(format!("{address}: {}", got.status));
        }
        let Some(body) = got.body else { return said(format!("{address} is larger than {most} bytes")) };
        let text = String::from_utf8(body).map_err(|_| Failure::Said(format!("{address} is not UTF-8 text")))?;
        return Ok(text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text));
    }
    said(format!("{address}: more than {REDIRECTS} redirects"))
}

fn fetch_url(address: &str) -> Out<Fetched> {
    let root = address.trim_end_matches('/');
    fetchable(root)?;
    let manifest_at = format!("{root}/sky.json");
    let manifest = check_manifest(&json_of(&fetch_text(&manifest_at, MANIFEST_BYTES)?, &manifest_at)?, false)
        .map_err(Failure::Said)?;
    let mut names: Vec<String> = manifest.files.clone().unwrap_or_else(|| vec!["lib.sky".into()]);
    if let Some(style) = &manifest.style
        && !names.contains(style)
    {
        names.push(style.clone());
    }
    let mut files = Vec::new();
    for name in names {
        let text =
            fetch_text(&format!("{root}/{}", component(&name)), usize::try_from(FILE_BYTES).unwrap_or(usize::MAX))?;
        let text = if name.ends_with(".css") { text } else { read_source(&text) };
        files.push(File { name, text });
    }
    Ok(Fetched { contents: Contents { manifest, files }, source: root.to_string() })
}

// A name as one part of a URL, as `encodeURIComponent` writes it.
fn component(name: &str) -> String {
    let mut out = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

// ---- installing

/// What `skelpy add` installed: the package, its version and hash, and the version the program had before.
struct Added {
    name: String,
    version: String,
    hash: String,
    previous: Option<String>,
}

// A package and what it requires, each installed once, what it requires first. A requirement that the lock already keeps
// at a version that agrees is not fetched again; one it does not keep is fetched from the registry by name. What a
// package requires goes in the lock and not in the program's sky.json: the program uses what it asked for.
fn install_with_required(
    app: &Path,
    fetched: &Fetched,
    registry: Option<&str>,
    direct: bool,
    seen: &[String],
    reading: &mut Reading,
) -> Out<Added> {
    let manifest = &fetched.contents.manifest;
    let mut chain = seen.to_vec();
    chain.push(manifest.name.clone());
    if seen.contains(&manifest.name) {
        return said(format!("the packages require each other: {}", chain.join(" -> ")));
    }
    for (dep, wanted) in &manifest.require {
        let Require::Version(wanted) = wanted else { continue };
        let pinned = locked_version(app, dep)?;
        if let Some(pinned) = &pinned {
            if satisfies(pinned, wanted) {
                continue;
            }
            return said(format!(
                "{} requires {dep} {wanted}, and the program has {pinned}; a package of another major is another package",
                manifest.name
            ));
        }
        let Some(registry) = registry else {
            return said(format!("{} requires {dep} {wanted}: add {dep} first, or set SKELPY_REGISTRY", manifest.name));
        };
        let required = fetch_package(dep, Some(registry), app)?;
        if !satisfies(&required.contents.manifest.version, wanted) {
            return said(format!(
                "{} requires {dep} {wanted}, and the registry has {}",
                manifest.name, required.contents.manifest.version
            ));
        }
        install_with_required(app, &required, Some(registry), false, &chain, reading)?;
    }
    install_package(app, fetched, direct, reading)
}

fn locked_version(app: &Path, name: &str) -> Out<Option<String>> {
    let Some(lock) = read_json(&app.join("sky.lock.json"), "sky.lock.json")? else { return Ok(None) };
    Ok(check_lock(&lock).map_err(Failure::Said)?.pinned(name).map(|pinned| pinned.version.clone()))
}

// Whether a folder's `.sky` files export something, as a package's do.
fn exports_something(dir: &Path) -> bool {
    static EXPORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?mR)^export\s").expect("a pattern"));
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.extension().is_some_and(|ext| ext == "sky")
            && path.is_file()
            && std::fs::read(&path).is_ok_and(|bytes| EXPORT.is_match(&String::from_utf8_lossy(&bytes)))
    })
}

fn sky_json_span(folder: &str) -> Span {
    Span::at(1, 1, Some(&Arc::from(format!("{folder}/sky.json"))))
}

// Everything is decided before anything is written: the package is read as a program will use it, the lock and the
// manifest are made in memory, and only then the folder, the manifest, and the lock are written, each whole.
#[allow(clippy::too_many_lines, reason = "the install as the first build makes it, step by step")]
fn install_package(app: &Path, fetched: &Fetched, direct: bool, reading: &mut Reading) -> Out<Added> {
    let Contents { manifest, files } = &fetched.contents;
    let name = &manifest.name;
    // The package is linked as a program would link it, with what it requires as it is installed, so a mistake in it is
    // found before it is installed.
    let folder = format!("packages/{name}");
    let mut units = required_units(app, manifest, std::slice::from_ref(name), &mut Vec::new(), reading)?;
    let given = package_units(
        name,
        files,
        &sky_json_span(&folder),
        &folder,
        manifest.internal.as_deref().unwrap_or_default(),
        reading,
    )?;
    units.extend(uses_as_imports(given, manifest)?);
    link_modules(units).map_err(Failure::Mistake)?;
    let hash = package_hash(manifest, files);
    let manifest_path = app.join("sky.json");
    let lock_path = app.join("sky.lock.json");
    let app_json = read_json(&manifest_path, "sky.json")?;
    let app_manifest = match &app_json {
        Some(json) => Some(check_manifest(json, true).map_err(Failure::Said)?),
        None => None,
    };
    // A package's own folder is not a program: its manifest is a package's, requires nothing, and its files export.
    if let (Some(json), Some(_)) = (&app_json, &app_manifest) {
        let Json::Object(fields) = json else { return said("sky.json: it is not an object") };
        if field(fields, "require").is_none() && check_manifest(json, false).is_ok() && exports_something(app) {
            return said(format!(
                "{} is a package: a package says what it requires in its sky.json, and skelpy add is run in the folder of a program",
                shown(app)
            ));
        }
    }
    let lock_json = read_json(&lock_path, "sky.lock.json")?;
    let mut packages: Vec<(String, Json)> = match &lock_json {
        Some(json) => current_lock(app, json, name)?,
        None => Vec::new(),
    };
    let before = packages.iter().find(|(one, _)| one == name).map(|(_, entry)| entry.clone());
    let before_version = before.as_ref().and_then(|entry| match entry {
        Json::Object(fields) => match field(fields, "version") {
            Some(Json::Text(version)) => Some(version.clone()),
            _ => None,
        },
        _ => None,
    });
    let before_hash = before.as_ref().and_then(|entry| match entry {
        Json::Object(fields) => match field(fields, "hash") {
            Some(Json::Text(hash)) => Some(hash.clone()),
            _ => None,
        },
        _ => None,
    });
    if before_version.as_deref() == Some(manifest.version.as_str()) && before_hash.as_deref() != Some(hash.as_str()) {
        return said(format!(
            "{name} {} is in sky.lock.json with other files, and a published version does not change: give the new files a new version",
            manifest.version
        ));
    }
    // A package that another requires is in the lock, and in the program's sky.json only when the program asked for it.
    let mut next_manifest = match &app_json {
        Some(Json::Object(fields)) => fields.clone(),
        _ => vec![
            (
                "name".into(),
                Json::Text(app.file_name().map(|one| one.to_string_lossy().into_owned()).unwrap_or_default()),
            ),
            ("version".into(), Json::Text("0.1.0".into())),
        ],
    };
    if direct {
        let mut require = match field(&next_manifest, "require") {
            Some(Json::Object(fields)) => fields.clone(),
            _ => Vec::new(),
        };
        set(&mut require, name, Json::Text(manifest.version.clone()));
        set(&mut next_manifest, "require", Json::Object(require));
    }
    // A folder is kept by where it is from the program's folder, so the lock serves every checkout of the program, on any
    // machine; a URL is kept as it is.
    let from = if is_url(&fetched.source) { fetched.source.clone() } else { relative(app, Path::new(&fetched.source)) };
    set(
        &mut packages,
        name,
        Json::Object(vec![
            ("version".into(), Json::Text(manifest.version.clone())),
            ("hash".into(), Json::Text(hash.clone())),
            ("path".into(), Json::Text(from)),
        ]),
    );
    let next_lock = Json::Object(vec![("format".into(), Json::Int(2)), ("packages".into(), Json::Object(packages))]);

    let packages_dir = app.join("packages");
    std::fs::create_dir_all(&packages_dir).map_err(|err| disk(&err, &packages_dir))?;
    let kept: Vec<Option<Vec<u8>>> = [&manifest_path, &lock_path].iter().map(|path| std::fs::read(path).ok()).collect();
    let staged = stage(&packages_dir, &fetched.contents)?;
    let dest = packages_dir.join(name);
    let old = packages_dir.join(format!(".old-{}", random_hex()));
    let mut moved = false;
    let written = (|| -> std::io::Result<()> {
        if dest.exists() {
            std::fs::rename(&dest, &old)?;
            moved = true;
        }
        std::fs::rename(&staged, &dest)?;
        replace_file(&manifest_path, pretty(&Json::Object(next_manifest)).as_bytes())?;
        replace_file(&lock_path, pretty(&next_lock).as_bytes())
    })();
    if let Err(err) = written {
        // Put back what was there: the folder of the earlier version, the manifest, and the lock.
        if moved {
            let _ = std::fs::remove_dir_all(&dest);
            let _ = std::fs::rename(&old, &dest);
        }
        for (path, bytes) in [&manifest_path, &lock_path].into_iter().zip(&kept) {
            let _ = match bytes {
                Some(bytes) => replace_file(path, bytes),
                None => std::fs::remove_file(path).or(Ok(())),
            };
        }
        let _ = std::fs::remove_dir_all(&staged);
        return Err(Failure::Said(err.to_string()));
    }
    let _ = std::fs::remove_dir_all(&old);
    let required = app_manifest.as_ref().and_then(|app| match app.requires(name) {
        Some(Require::Version(version)) => Some(version.clone()),
        _ => None,
    });
    Ok(Added { name: name.clone(), version: manifest.version.clone(), hash, previous: before_version.or(required) })
}

fn random_hex() -> String {
    let mut bytes = [0u8; 6];
    SystemRandom::new().fill(&mut bytes).expect("the system's randomness");
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

// A package's files written in a folder beside its place, whose name starts with `.` and so is never a package's.
fn stage(packages_dir: &Path, contents: &Contents) -> Out<PathBuf> {
    let staging = packages_dir.join(format!(".staging-{}", random_hex()));
    let written = (|| -> std::io::Result<()> {
        std::fs::create_dir(&staging)?;
        for file in &contents.files {
            std::fs::write(staging.join(&file.name), &file.text)?;
        }
        std::fs::write(staging.join("sky.json"), pretty(&canonical_manifest(&contents.manifest)))
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(disk(&err, &staging));
    }
    Ok(staging)
}

// A package's folder under packages/, written beside it and then put in place, so a reader never sees half of one.
fn write_package_folder(app: &Path, contents: &Contents) -> Out<()> {
    let packages_dir = app.join("packages");
    std::fs::create_dir_all(&packages_dir).map_err(|err| disk(&err, &packages_dir))?;
    let staged = stage(&packages_dir, contents)?;
    let dest = packages_dir.join(&contents.manifest.name);
    let old = packages_dir.join(format!(".old-{}", random_hex()));
    let mut moved = false;
    let written = (|| -> std::io::Result<()> {
        if dest.exists() {
            std::fs::rename(&dest, &old)?;
            moved = true;
        }
        std::fs::rename(&staged, &dest)
    })();
    if let Err(err) = written {
        // What was there is put back.
        if moved && !dest.exists() {
            let _ = std::fs::rename(&old, &dest);
        }
        let _ = std::fs::remove_dir_all(&staged);
        return Err(disk(&err, &dest));
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

// The `use` of a package's files as imports of the modules of what it requires, for a check before it is installed.
fn uses_as_imports(mut units: Vec<Unit>, manifest: &Manifest) -> Out<Vec<Unit>> {
    for unit in &mut units {
        for item in &mut unit.items {
            let ItemKind::Use { package, names, as_ } = &item.kind else { continue };
            let pkg = if manifest.requires(package).is_some() {
                package.clone()
            } else {
                package.split('.').next().unwrap_or(package).to_string()
            };
            if manifest.requires(&pkg).is_none() {
                return mistake(
                    &item.span,
                    format!("{} uses {pkg}, which its sky.json does not require", manifest.name),
                );
            }
            item.kind =
                ItemKind::Import { module: package.clone(), as_: as_.clone(), names: names.clone(), from_use: true };
        }
    }
    Ok(units)
}

// What a package requires, as it is installed in the program, and what that requires, each before what uses it. Two
// packages that require the same one read it once.
fn required_units(
    app: &Path,
    manifest: &Manifest,
    seen: &[String],
    done: &mut Vec<String>,
    reading: &mut Reading,
) -> Out<Vec<Unit>> {
    let tree = DiskTree::new(app);
    let mut out = Vec::new();
    for (dep, _) in &manifest.require {
        if seen.contains(dep) {
            return said(format!("the packages require each other: {} -> {dep}", seen.join(" -> ")));
        }
        if done.contains(dep) {
            continue;
        }
        let folder = format!("packages/{dep}");
        let contents = package_contents(&tree, &folder, &folder)?;
        let mut chain = seen.to_vec();
        chain.push(dep.clone());
        out.extend(required_units(app, &contents.manifest, &chain, done, reading)?);
        let given = package_units(
            dep,
            &contents.files,
            &sky_json_span(&folder),
            &folder,
            contents.manifest.internal.as_deref().unwrap_or_default(),
            reading,
        )?;
        out.extend(uses_as_imports(given, &contents.manifest)?);
        done.push(dep.clone());
    }
    Ok(out)
}

// The packages of a lock, as it is written. One written before the hash covered the manifest is checked against the
// folders it describes, then given the new hashes. The package being installed keeps its promise when its folder still
// matches, and is installed as new when it does not, since a folder that does not match was never what the lock
// promised.
fn current_lock(app: &Path, json: &Json, installing: &str) -> Out<Vec<(String, Json)>> {
    let lock = check_lock(json).map_err(Failure::Said)?;
    let Json::Object(top) = json else { return said("sky.lock.json: it is not an object") };
    let Some(Json::Object(given)) = field(top, "packages") else {
        return said("sky.lock.json: packages is not an object");
    };
    if lock.format == 2 {
        return Ok(given.clone());
    }
    let tree = DiskTree::new(app);
    let mut packages = Vec::new();
    for (name, entry) in given {
        let Some(pinned) = lock.pinned(name) else { continue };
        let folder = format!("packages/{name}");
        let matches = first_hash(&tree, &folder)?.as_deref() == Some(pinned.hash.as_str());
        if name == installing && !matches {
            continue;
        }
        if !matches {
            return said(format!("{name} does not match sky.lock.json: run skelpy add {name} again first"));
        }
        let contents = package_contents(&tree, &folder, &folder)?;
        let Json::Object(fields) = entry else { continue };
        let mut fields = fields.clone();
        set(&mut fields, "hash", Json::Text(package_hash(&contents.manifest, &contents.files)));
        set(&mut packages, name, Json::Object(fields));
    }
    Ok(packages)
}

// `skelpy install`: the packages of sky.lock.json put back in packages/, each read from where the lock says it came
// from, or from the registry by its name when that place is gone, and each refused unless its hash is the lock's. A
// folder whose files already match is kept. Every package is read and checked before any folder is written, so a
// checkout either gets every package the lock promises or is left as it was.
fn install_locked(app: &Path, registry: Option<&str>) -> Out<Vec<(String, String, &'static str)>> {
    let lock_path = app.join("sky.lock.json");
    let Some(json) = read_json(&lock_path, "sky.lock.json")? else {
        return said(format!("no sky.lock.json in {}: skelpy add writes it", shown(app)));
    };
    let lock = check_lock(&json).map_err(Failure::Said)?;
    if lock.format != 2 {
        return said(
            "sky.lock.json was written before its hashes covered the manifest: run skelpy add for each package once",
        );
    }
    let tree = DiskTree::new(app);
    let mut out = Vec::new();
    let mut fetched: Vec<Contents> = Vec::new();
    let mut entries = lock.packages.clone();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, entry) in entries {
        let dir = format!("packages/{name}");
        if tree.read(&format!("{dir}/sky.json")).ok().flatten().is_some()
            && let Ok(present) = package_contents(&tree, &dir, &dir)
            && present.manifest.version == entry.version
            && package_hash(&present.manifest, &present.files) == entry.hash
        {
            out.push((name, entry.version, "kept"));
            continue;
        }
        let mut tried: Vec<String> = Vec::new();
        let mut contents: Option<Contents> = None;
        let sources: Vec<&str> = std::iter::once(entry.path.as_str()).chain(registry).collect();
        for source in sources {
            let own = source == entry.path;
            let got = if !own {
                fetch_package(&name, registry, app)
            } else if is_url(source) {
                fetch_url(source)
            } else {
                fetch_folder(&resolve(app, source))
            };
            match got {
                Ok(got) => {
                    contents = Some(got.contents);
                    break;
                }
                Err(err) => {
                    let why = match err {
                        Failure::Said(why) => why,
                        Failure::Mistake(err) => err.reason,
                    };
                    tried.push(format!("{}: {why}", if own { source } else { "the registry" }));
                }
            }
        }
        let Some(contents) = contents else {
            return said(format!("{name} {} could not be read:\n{}", entry.version, tried.join("\n")));
        };
        if contents.manifest.name != name || contents.manifest.version != entry.version {
            return said(format!(
                "{name}: what was read is {} {}, and sky.lock.json holds {}",
                contents.manifest.name, contents.manifest.version, entry.version
            ));
        }
        if package_hash(&contents.manifest, &contents.files) != entry.hash {
            return said(format!(
                "{name} {} does not match the hash in sky.lock.json: its files were changed where it is kept; nothing was installed",
                entry.version
            ));
        }
        fetched.push(contents);
        out.push((name, entry.version, "installed"));
    }
    for contents in &fetched {
        write_package_folder(app, contents)?;
    }
    Ok(out)
}

// ---- publishing

/// What a package exports, by its kind and its name, with its signature, the shape a program that uses it relies on.
struct Signature {
    kind: String,
    name: String,
    shape: String,
}

impl Signature {
    fn json(&self) -> Json {
        Json::Object(vec![
            ("kind".into(), Json::Text(self.kind.clone())),
            ("name".into(), Json::Text(self.name.clone())),
            ("signature".into(), Json::Text(self.shape.clone())),
        ])
    }
}

// The signature of every kind a package can export.
fn signature_of(item: &Item) -> Out<String> {
    let params =
        |params: &[skelpy_core::syntax::ast::Param]| params.iter().map(show_param).collect::<Vec<_>>().join(", ");
    Ok(match &item.kind {
        ItemKind::Pure(pure) => format!("pure {}({}) -> {}", pure.name, params(&pure.params), show_type(&pure.ret)),
        ItemKind::Effect(effect) => format!(
            "effect {}({}){}",
            effect.name,
            params(&effect.params),
            effect.ret.as_ref().map(|ret| format!(" -> {}", show_type(ret))).unwrap_or_default()
        ),
        ItemKind::Component(component) => format!("component {}({})", component.name, params(&component.params)),
        ItemKind::Record(record) => {
            let fields: Vec<String> = record
                .fields
                .iter()
                .map(|field| {
                    let name = match &field.personal {
                        Some(whose) => format!("personal {} of {whose}", field.name),
                        None => field.name.clone(),
                    };
                    format!("{name}: {}", show_type(&field.ty))
                })
                .collect();
            format!("record {} {{ {} }}", record.name, fields.join(", "))
        }
        ItemKind::Enum(found) => format!("enum {} {{ {} }}", found.name, found.tags.join(", ")),
        ItemKind::View(view) => format!("view {}({}) {{ {} }}", view.name, view.of, view.fields.join(", ")),
        ItemKind::Message(message) => {
            format!("message {}({}) {{ {} }}", message.name, message.of, message.fields.join(", "))
        }
        other => return said(format!("{} cannot be exported", item_kind(other))),
    })
}

fn signatures_of(items: &[Item]) -> Out<Vec<Signature>> {
    let mut out = Vec::new();
    for item in items.iter().filter(|item| item.exported) {
        let name = skelpy_core::check::names::declared_name(&item.kind).unwrap_or("").to_string();
        out.push(Signature { kind: item_kind(&item.kind).to_string(), name, shape: signature_of(item)? });
    }
    Ok(out)
}

#[derive(PartialEq, Eq)]
enum Diff {
    Same,
    Add,
    Break,
}

fn signature_diff(previous: &[Signature], next: &[Signature]) -> Diff {
    let key = |one: &Signature| format!("{} {}", one.kind, one.name);
    let find = |list: &[Signature], wanted: &str| {
        list.iter().rev().find(|one| key(one) == wanted).map(|one| one.shape.clone())
    };
    let mut prior: Vec<String> = Vec::new();
    for one in previous {
        if !prior.contains(&key(one)) {
            prior.push(key(one));
        }
    }
    for name in &prior {
        if find(next, name) != find(previous, name) {
            return Diff::Break;
        }
    }
    if next.iter().any(|one| !prior.contains(&key(one))) { Diff::Add } else { Diff::Same }
}

fn parts(version: &str) -> [u64; 3] {
    let mut out = [0; 3];
    for (slot, part) in out.iter_mut().zip(version.split('.')) {
        *slot = part.parse().unwrap_or(0);
    }
    out
}

#[derive(PartialEq, Eq)]
enum Step {
    Down,
    Same,
    Patch,
    Minor,
    Major,
}

fn version_step(previous: &str, next: &str) -> Step {
    let (a, b) = (parts(previous), parts(next));
    match b.cmp(&a) {
        std::cmp::Ordering::Less => Step::Down,
        std::cmp::Ordering::Equal => Step::Same,
        std::cmp::Ordering::Greater if a[0] != b[0] => Step::Major,
        std::cmp::Ordering::Greater if a[1] != b[1] => Step::Minor,
        std::cmp::Ordering::Greater => Step::Patch,
    }
}

// What a package published before, as `sky.published.json` holds it.
fn published(json: &Json) -> Out<(String, Vec<Signature>)> {
    let wrong = || Failure::Said("sky.published.json is not what skelpy publish writes".into());
    let Json::Object(top) = json else { return Err(wrong()) };
    let Some(Json::Text(version)) =
        field(top, "version").filter(|one| matches!(one, Json::Text(text) if is_version(text)))
    else {
        return Err(wrong());
    };
    let Some(Json::List(exports)) = field(top, "exports") else { return Err(wrong()) };
    let mut out = Vec::new();
    for one in exports {
        let Json::Object(fields) = one else { return Err(wrong()) };
        let text = |key: &str| match field(fields, key) {
            Some(Json::Text(text)) => Some(text.clone()),
            _ => None,
        };
        let (Some(kind), Some(name), Some(signature)) = (text("kind"), text("name"), text("signature")) else {
            return Err(wrong());
        };
        out.push(Signature { kind, name, shape: signature });
    }
    Ok((version.clone(), out))
}

// What a package exports, checked as a program would compile it, with the signature of each export.
fn publish_package(dir: &Path, reading: &mut Reading) -> Out<usize> {
    let label = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let Contents { manifest, files } = package_contents(&DiskTree::new(dir), "", &label)?;
    let units = package_units(
        &manifest.name,
        &files,
        &Span::at(1, 1, Some(&Arc::from("sky.json"))),
        &label,
        manifest.internal.as_deref().unwrap_or_default(),
        reading,
    )?;
    // What a program gets is what the front exports, and what each module it may `use` exports; an internal module is
    // the package's own, and is not promised. The signatures are read before the units are linked.
    let mut next: Vec<Signature> = Vec::new();
    for unit in units.iter().filter(|unit| !unit.internal) {
        // A component is named by its file, which is its name.
        let prefix = if unit.path == manifest.name || unit.view {
            String::new()
        } else {
            format!("{}.", &unit.path[manifest.name.len() + 1..])
        };
        for one in signatures_of(&unit.items)? {
            next.push(Signature { name: format!("{prefix}{}", one.name), ..one });
        }
    }
    compile_units(units).map_err(Failure::Mistake)?;
    let published_path = dir.join("sky.published.json");
    if let Some(json) = read_json(&published_path, "sky.published.json")? {
        let (version, exports) = published(&json)?;
        let step = version_step(&version, &manifest.version);
        let diff = signature_diff(&exports, &next);
        if step == Step::Down || step == Step::Same {
            return said(format!("version {} does not increase {version}", manifest.version));
        }
        if step == Step::Patch && diff != Diff::Same {
            return said("a patch cannot change exported signatures");
        }
        if step == Step::Minor && diff == Diff::Break {
            return said("a minor version can only add exports");
        }
    }
    let written = Json::Object(vec![
        ("version".into(), Json::Text(manifest.version.clone())),
        ("exports".into(), Json::List(next.iter().map(Signature::json).collect())),
    ]);
    std::fs::write(&published_path, pretty(&written)).map_err(|err| disk(&err, &published_path))?;
    Ok(next.len())
}

// ---- the commands

// How a command of packages ends: a mistake in a package is shown with its line, anything else said in one line.
fn ended(err: Failure, reading: &Reading) -> End {
    match err {
        Failure::Said(why) => End::Failed(why),
        Failure::Mistake(err) => {
            eprintln!("{}", render_errors(&err, "", &lines_of("", reading), &COMMAND));
            End::Code(1)
        }
    }
}

fn registry() -> Option<String> {
    std::env::var("SKELPY_REGISTRY").ok().filter(|one| !one.is_empty())
}

/// Runs `skelpy package`.
pub fn package(args: &Parsed) -> End {
    let made = here().map_err(Failure::Said).and_then(|cwd| create_package(&cwd, &args.pos[0]));
    match made {
        Ok(dir) => {
            println!("{}", shown(&dir));
            End::Code(0)
        }
        Err(err) => ended(err, &Reading::default()),
    }
}

/// Runs `skelpy install`.
pub fn install(_args: &Parsed) -> End {
    let done =
        here().map_err(Failure::Said).and_then(|cwd| install_locked(&program_folder(&cwd), registry().as_deref()));
    match done {
        Ok(done) => {
            for (name, version, how) in &done {
                println!("{name} {version} {how}");
            }
            if done.is_empty() {
                println!("sky.lock.json holds no package");
            }
            End::Code(0)
        }
        Err(err) => ended(err, &Reading::default()),
    }
}

/// Runs `skelpy add`.
pub fn add(args: &Parsed) -> End {
    let mut reading = Reading::default();
    let registry = registry();
    let added = here().map_err(Failure::Said).and_then(|cwd| {
        let app = program_folder(&cwd);
        let fetched = fetch_package(&args.pos[0], registry.as_deref(), &cwd)?;
        install_with_required(&app, &fetched, registry.as_deref(), true, &[], &mut reading)
    });
    match added {
        Ok(added) => {
            let was = match &added.previous {
                Some(previous) if *previous != added.version => {
                    let major = if parts(previous)[0] == parts(&added.version)[0] {
                        ""
                    } else {
                        ", a new major: read what changed"
                    };
                    format!(" (was {previous}{major})")
                }
                _ => String::new(),
            };
            println!("{} {}{was} {}", added.name, added.version, added.hash);
            End::Code(0)
        }
        Err(err) => ended(err, &reading),
    }
}

/// Runs `skelpy publish`.
pub fn publish(args: &Parsed) -> End {
    let mut reading = Reading::default();
    let dir = args.pos.first().map_or(".", String::as_str);
    let done = here().map_err(Failure::Said).and_then(|cwd| publish_package(&resolve(&cwd, dir), &mut reading));
    match done {
        Ok(count) => {
            println!("published {count} exports");
            End::Code(0)
        }
        Err(err) => ended(err, &reading),
    }
}

#[cfg(test)]
mod tests {
    use super::{Diff, Signature, Step, relative, signature_diff, version_step};
    use std::path::Path;

    fn sig(kind: &str, name: &str, signature: &str) -> Signature {
        Signature { kind: kind.into(), name: name.into(), shape: signature.into() }
    }

    #[test]
    fn a_folder_is_kept_by_its_way_from_the_program() {
        assert_eq!(relative(Path::new("/a/app"), Path::new("/a/shop.tax")), "../shop.tax");
        assert_eq!(relative(Path::new("/a/app"), Path::new("/a/app")), ".");
        assert_eq!(relative(Path::new("/a/app"), Path::new("/a/app/vendor/x")), "vendor/x");
    }

    #[test]
    fn a_version_steps_as_its_parts_say() {
        assert!(version_step("1.2.3", "1.2.3") == Step::Same);
        assert!(version_step("1.2.3", "1.2.2") == Step::Down);
        assert!(version_step("1.2.3", "1.2.10") == Step::Patch);
        assert!(version_step("1.2.3", "1.10.0") == Step::Minor);
        assert!(version_step("1.2.3", "2.0.0") == Step::Major);
    }

    #[test]
    fn what_a_version_changes_of_its_exports() {
        let a = [sig("pure", "tax", "pure tax(n: Int) -> Int")];
        let b = [sig("pure", "tax", "pure tax(n: Int) -> Int"), sig("pure", "vat", "pure vat() -> Int")];
        let c = [sig("pure", "tax", "pure tax(n: Dec) -> Dec")];
        assert!(signature_diff(&a, &a) == Diff::Same);
        assert!(signature_diff(&a, &b) == Diff::Add);
        assert!(signature_diff(&b, &a) == Diff::Break);
        assert!(signature_diff(&a, &c) == Diff::Break);
    }
}
