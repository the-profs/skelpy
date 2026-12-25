//! The packages of a program: `skelpy package` makes one, `skelpy publish` writes what it exports, `skelpy add`
//! installs one from a folder, a URL, or the registry, with what it requires, and `skelpy install` puts back every one
//! the lock holds. Everything is decided before anything is written, and what is written is written whole: a package's
//! folder beside its place and then moved there, the manifest and the lock each replaced. See docs/reference.md#files.

use crate::End;
use crate::args::Parsed;
use crate::check::lines_of;
use crate::paths::{relative, resolve};
use crate::promise::{Signature, promised};
use regex::Regex;
use ring::rand::{SecureRandom as _, SystemRandom};
use skelpy_core::check::compile::compile_units;
use skelpy_core::check::modules::{Unit, link_modules};
use skelpy_core::check::program::Program;
use skelpy_core::check::schema::{RecordHeader, schema_header, schema_problems};
use skelpy_core::errors::Span;
use skelpy_core::errors::render::{COMMAND, render_errors};
use skelpy_core::package::manifest::{
    FRONT, Manifest, Require, check_lock, check_manifest, is_version, package_name_error, satisfies,
};
use skelpy_core::package::read::{
    Contents, File, Reading, canonical_manifest, first_hash, json_in, package_contents, package_hash, package_units,
    uses_as_imports,
};
use skelpy_core::package::{FILE_BYTES, Failure, MANIFEST_BYTES, Tree};
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::text::counted;
use skelpy_core::value::json::Json;
use skelpy_runtime::disk::{DiskTree, replace_file};
use skelpy_runtime::outside::http::get;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

type Out<T> = Result<T, Failure>;

fn said<T>(why: impl Into<String>) -> Out<T> {
    Err(Failure::Said(why.into()))
}

/// How long a file of a package is waited for.
const FETCH: Duration = Duration::from_mins(1);
/// How many redirects a fetch follows, each to an address a package may be fetched from.
const REDIRECTS: usize = 20;

const STUB: &str = "export pure hello() -> Text {\n  \"hello\"\n}\n";

// ---- paths, as the command line reads them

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

fn read_json(path: &Path, what: &str) -> Out<Option<Json>> {
    match std::fs::read(path) {
        Ok(bytes) => json_in(&String::from_utf8_lossy(&bytes), what).map(Some),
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
    let at = dir.join(FRONT);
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

// Which version of a package is read from the registry.
#[derive(Clone, Copy)]
enum Wanted<'v> {
    Newest,
    /// The newest that keeps the promise of this one.
    Keeping(&'v str),
    Exactly(&'v str),
}

// Which versions of a package a registry has, `shop/versions.json`. It keeps each in a folder of its own, `shop/1.2.0`,
// so that a lock that holds one finds it after the next is published; and a registry is a folder of files, or the same
// folder served at a URL.
const VERSIONS: &str = "versions.json";

// The version to read of those a registry has.
fn choose(name: &str, has: &[String], wanted: Wanted) -> Out<String> {
    let fits = |version: &&String| match wanted {
        Wanted::Newest => true,
        Wanted::Keeping(least) => satisfies(version, least),
        Wanted::Exactly(one) => *version == one,
    };
    if let Some(found) = has.iter().filter(fits).max_by_key(|version| parts(version)) {
        return Ok(found.clone());
    }
    let what = match wanted {
        Wanted::Newest => name.to_string(),
        Wanted::Keeping(version) | Wanted::Exactly(version) => format!("{name} {version}"),
    };
    said(if has.is_empty() {
        format!("the registry has no {name}")
    } else {
        format!("the registry has no {what}: it has {}", has.join(", "))
    })
}

fn from_registry(name: &str, registry: &str, wanted: Wanted) -> Out<Fetched> {
    if is_url(registry) {
        let root = format!("{}/{name}", registry.trim_end_matches('/'));
        let listed = format!("{root}/{VERSIONS}");
        // A package that a registry keeps by itself, in one version, is in the folder of its name.
        let Some(text) = fetch_text(&listed, MANIFEST_BYTES)? else { return fetch_url(&root) };
        let version = choose(name, &versions_of(&json_in(&text, &listed)?, &listed)?, wanted)?;
        return fetch_url(&format!("{root}/{version}"));
    }
    let cwd = here().map_err(Failure::Said)?;
    let root = resolve(&resolve(&cwd, registry), name);
    let has = versions_in(&root);
    if has.is_empty() && root.join("sky.json").exists() {
        return fetch_folder(&root);
    }
    fetch_folder(&root.join(choose(name, &has, wanted)?))
}

fn versions_of(json: &Json, what: &str) -> Out<Vec<String>> {
    let version = |one: &Json| match one {
        Json::Text(version) if is_version(version) => Some(version.clone()),
        _ => None,
    };
    let listed = if let Json::List(listed) = json { listed.iter().map(version).collect() } else { None };
    listed.ok_or_else(|| Failure::Said(format!("{what} is not a list of versions")))
}

// The versions of a package that a registry of this machine keeps, the oldest first.
fn versions_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let named = entries.filter_map(|entry| entry.file_name().into_string().ok());
    let mut out: Vec<String> =
        named.filter(|name| is_version(name) && folder.join(name).join("sky.json").is_file()).collect();
    out.sort_by_key(|version| parts(version));
    out
}

// `skelpy add` takes a folder, a URL, or the name of a package in the registry, `shop` or `shop@1.2.0`. A folder is a
// path that starts with `.`, `/`, or a drive, or one that is there; a URL starts with its scheme; anything else is a
// name. A relative folder is read from `from`, the folder the command was run in, which may be below the program's.
fn fetch_package(spec: &str, registry: Option<&str>, from: &Path, wanted: Wanted) -> Out<Fetched> {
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
    let (name, wanted) = match spec.split_once('@') {
        Some((name, version)) if is_version(version) => (name, Wanted::Exactly(version)),
        Some((name, version)) if package_name_error(Some(&Json::Text(name.to_string()))).is_none() => {
            return said(format!("{version} is no version of {name}: a version is three numbers, {name}@1.2.0"));
        }
        _ => (spec, wanted),
    };
    if package_name_error(Some(&Json::Text(name.to_string()))).is_some() {
        return said(format!("{spec} is not a folder, a URL, or a package name"));
    }
    let Some(registry) = registry else {
        return said(format!(
            "{spec} is not a folder here, and no registry is set: set SKELPY_REGISTRY, or give a folder or a URL"
        ));
    };
    from_registry(name, registry, wanted)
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

// A file from the network, refused past the limit, and read as UTF-8 without its byte order mark; none when there is no
// file at the address. Each address a
// redirect names is held to what the first is, before it is asked.
fn fetch_text(address: &str, most: usize) -> Out<Option<String>> {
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
        if got.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&got.status) {
            return said(format!("{address}: {}", got.status));
        }
        let Some(body) = got.body else { return said(format!("{address} is larger than {most} bytes")) };
        let text = String::from_utf8(body).map_err(|_| Failure::Said(format!("{address} is not UTF-8 text")))?;
        return Ok(Some(text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text)));
    }
    said(format!("{address}: more than {REDIRECTS} redirects"))
}

fn fetch_url(address: &str) -> Out<Fetched> {
    let root = address.trim_end_matches('/');
    fetchable(root)?;
    let there = |address: &str, most: usize| -> Out<String> {
        fetch_text(address, most)?.map_or_else(|| said(format!("{address}: 404")), Ok)
    };
    let manifest_at = format!("{root}/sky.json");
    let manifest =
        check_manifest(&json_in(&there(&manifest_at, MANIFEST_BYTES)?, &manifest_at)?, false).map_err(Failure::Said)?;
    let mut names: Vec<String> = manifest.files.clone().unwrap_or_else(|| vec![FRONT.into()]);
    if let Some(style) = &manifest.style
        && !names.contains(style)
    {
        names.push(style.clone());
    }
    let mut files = Vec::new();
    for name in names {
        let text = there(&format!("{root}/{}", component(&name)), usize::try_from(FILE_BYTES).unwrap_or(usize::MAX))?;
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

/// What `skelpy add` installed: the package, its version and hash, the version the program had before, what a new major
/// changed of what that one promised, and what it requires that was not there, each with its version.
struct Added {
    name: String,
    version: String,
    hash: String,
    previous: Option<String>,
    changed: Vec<String>,
    with: Vec<String>,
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
    let mut with = Vec::new();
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
        let required = fetch_package(dep, Some(registry), app, Wanted::Keeping(wanted))?;
        if !satisfies(&required.contents.manifest.version, wanted) {
            return said(format!(
                "{} requires {dep} {wanted}, and the registry has {}",
                manifest.name, required.contents.manifest.version
            ));
        }
        let added = install_with_required(app, &required, Some(registry), false, &chain, reading)?;
        with.extend(added.with);
        with.push(format!("{} {}", added.name, added.version));
    }
    Ok(Added { with, ..install_package(app, fetched, direct, reading)? })
}

fn locked_version(app: &Path, name: &str) -> Out<Option<String>> {
    let Some(lock) = read_json(&app.join("sky.lock.json"), "sky.lock.json")? else { return Ok(None) };
    Ok(check_lock(&lock).map_err(Failure::Said)?.pinned(name).map(|pinned| pinned.version.clone()))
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
    // The package is compiled as a program would compile it, with what it requires as it is installed, so a mistake in
    // it is found before it is installed.
    let folder = format!("packages/{name}");
    let (promise, _) = promise_of(app, &fetched.contents, &folder, reading)?;
    let hash = package_hash(manifest, files);
    let manifest_path = app.join("sky.json");
    let lock_path = app.join("sky.lock.json");
    let app_json = read_json(&manifest_path, "sky.json")?;
    let app_manifest = match &app_json {
        Some(json) => Some(check_manifest(json, true).map_err(Failure::Said)?),
        None => None,
    };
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
    let from = if is_url(&fetched.source) {
        fetched.source.clone()
    } else {
        let way = relative(app, Path::new(&fetched.source)).replace('\\', "/");
        if way.is_empty() { ".".to_string() } else { way }
    };
    set(
        &mut packages,
        name,
        Json::Object(vec![
            ("version".into(), Json::Text(manifest.version.clone())),
            ("hash".into(), Json::Text(hash.clone())),
            ("path".into(), Json::Text(from)),
        ]),
    );
    // What a new major changed is said while the one before it is still installed.
    let changed = match &before_version {
        Some(before) if parts(before)[0] != parts(&manifest.version)[0] => {
            let installed = package_contents(&DiskTree::new(app), &folder, &folder);
            let installed = installed.and_then(|contents| promise_of(app, &contents, &folder, &mut Reading::default()));
            installed.map_or_else(
                |_| Vec::new(),
                |(installed, _)| {
                    let before = Published { format: FORMAT, version: before.clone(), promise: installed };
                    let Changes { broken, added } = changes(&before, &promise.exports);
                    broken.into_iter().chain(added).collect()
                },
            )
        }
        _ => Vec::new(),
    };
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
    Ok(Added {
        name: name.clone(),
        version: manifest.version.clone(),
        hash,
        previous: before_version.or(required),
        changed,
        with: Vec::new(),
    })
}

// What a package promises: what its files give, and what the log of a program that uses it holds of its records.
struct Promise {
    exports: Vec<Signature>,
    records: Vec<RecordHeader>,
}

// What a package promises, compiled as a program would compile it, with what it requires as `app` has it installed.
fn promise_of(app: &Path, contents: &Contents, label: &str, reading: &mut Reading) -> Out<(Promise, Program)> {
    let Contents { manifest, files } = contents;
    let mut units = Vec::new();
    required_units(app, manifest, std::slice::from_ref(&manifest.name), &mut units, reading)?;
    let internal = manifest.internal.as_deref().unwrap_or_default();
    let given = package_units(&manifest.name, files, &sky_json_span(label), label, internal, reading)?;
    units.extend(uses_as_imports(given, manifest, &units)?);
    let program = compile_units(units.clone()).map_err(Failure::Mistake)?;
    let linked = link_modules(units.clone()).map_err(Failure::Mistake)?;
    let (exports, kept) = promised(&manifest.name, &units, &linked.items);
    let records = schema_header(&program).into_iter().filter(|record| kept.contains(&record.name)).collect();
    Ok((Promise { exports, records }, program))
}

fn random_hex() -> String {
    let mut bytes = [0u8; 6];
    SystemRandom::new().fill(&mut bytes).expect("the system's randomness");
    skelpy_core::value::hex(&bytes)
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

// What a package requires, as it is installed in the program, and what that requires, each before what uses it. Two
// packages that require the same one read it once.
fn required_units(
    app: &Path,
    manifest: &Manifest,
    chain: &[String],
    out: &mut Vec<Unit>,
    reading: &mut Reading,
) -> Out<()> {
    let tree = DiskTree::new(app);
    for (dep, _) in &manifest.require {
        if chain.contains(dep) {
            return said(format!("the packages require each other: {} -> {dep}", chain.join(" -> ")));
        }
        if out.iter().any(|unit| unit.pkg.as_deref() == Some(dep)) {
            continue;
        }
        let folder = format!("packages/{dep}");
        let contents = package_contents(&tree, &folder, &folder)?;
        required_units(app, &contents.manifest, &[chain, std::slice::from_ref(dep)].concat(), out, reading)?;
        let given = package_units(
            dep,
            &contents.files,
            &sky_json_span(&folder),
            &folder,
            contents.manifest.internal.as_deref().unwrap_or_default(),
            reading,
        )?;
        let given = uses_as_imports(given, &contents.manifest, out)?;
        out.extend(given);
    }
    Ok(())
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
                fetch_package(&name, registry, app, Wanted::Exactly(&entry.version))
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

fn record_json(one: &RecordHeader) -> Json {
    let texts = |all: &[String]| Json::List(all.iter().cloned().map(Json::Text).collect());
    let mut said = vec![
        ("name".into(), Json::Text(one.name.clone())),
        ("version".into(), Json::Int(one.version)),
        ("steps".into(), Json::Text(one.hash.clone())),
        ("fields".into(), texts(one.fields.as_deref().unwrap_or_default())),
    ];
    if !one.kinds.is_empty() {
        said.push(("kinds".into(), texts(&one.kinds)));
    }
    Json::Object(said)
}

// A record as `record_json` writes it.
fn record_of(json: &Json) -> Option<RecordHeader> {
    let Json::Object(fields) = json else { return None };
    let text = |json: &Json| match json {
        Json::Text(text) => Some(text.clone()),
        _ => None,
    };
    let texts = |key: &str| match field(fields, key) {
        Some(Json::List(all)) => all.iter().map(text).collect::<Option<Vec<String>>>(),
        _ => None,
    };
    let Some(Json::Int(version)) = field(fields, "version") else { return None };
    Some(RecordHeader {
        name: text(field(fields, "name")?)?,
        version: *version,
        hash: text(field(fields, "steps")?)?,
        kinds: texts("kinds").unwrap_or_default(),
        fields: Some(texts("fields")?),
    })
}

fn signature_json(one: &Signature) -> Json {
    Json::Object(vec![
        ("kind".into(), Json::Text(one.kind.clone())),
        ("name".into(), Json::Text(one.name.clone())),
        ("signature".into(), Json::Text(one.shape.clone())),
    ])
}

// What a version changes of what the one before it promised, a line for each.
#[derive(Default)]
struct Changes {
    broken: Vec<String>,
    added: Vec<String>,
}

// Up to 0.6.0 a kind was written with the name its file had for it, and what is promised without being exported was not
// written, so neither is a change from one of those.
fn changes(previous: &Published, next: &[Signature]) -> Changes {
    static MODULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:\w+\.)+").expect("a pattern"));
    let first = previous.format < FORMAT;
    let shape = |one: &Signature| if first { MODULE.replace_all(&one.shape, "").into() } else { one.shape.clone() };
    let find = |list: &'_ [Signature], one: &Signature| {
        list.iter().position(|other| other.kind == one.kind && other.name == one.name)
    };
    let mut out = Changes::default();
    for was in &previous.promise.exports {
        match find(next, was).map(|at| &next[at]) {
            None => out.broken.push(format!("{}, which is gone", was.shape)),
            Some(is) if shape(is) != shape(was) => out.broken.push(format!("{}, now {}", was.shape, is.shape)),
            Some(_) => {}
        }
    }
    for is in next.iter().filter(|is| (!first || is.exported) && find(&previous.promise.exports, is).is_none()) {
        out.added.push(format!("{}, which is new", is.shape));
    }
    out
}

// Why a version may not be the next one, if it may not: a patch changes nothing of what is promised, a minor version
// only adds to it.
fn refused(previous: &Published, version: &str, next: &[Signature]) -> Option<String> {
    let before = &previous.version;
    let step = version_step(before, version);
    let Changes { broken, added } = changes(previous, next);
    let [major, minor, _] = parts(before);
    let (rule, lines, least) = match step {
        Step::Down | Step::Same => return Some(format!("version {version} does not increase {before}")),
        Step::Patch | Step::Minor if !broken.is_empty() => {
            ("only a major version changes what a package promised", broken, format!("{}.0.0", major + 1))
        }
        Step::Patch if !added.is_empty() => {
            ("a patch adds nothing to what a package promises", added, format!("{major}.{}.0", minor + 1))
        }
        _ => return None,
    };
    Some(format!("{rule}, and {version} does, so it is {least} at least:\n  {}", lines.join("\n  ")))
}

// What keeps a program that uses the version before from bringing the rows it keeps of the package's records to this
// one: its log is held to the steps of `migrate`, which only the package writes.
fn rows_lost(previous: &Published, next: &Program) -> Vec<String> {
    let still: Vec<RecordHeader> =
        previous.promise.records.iter().filter(|record| next.records.contains(&record.name)).cloned().collect();
    schema_problems(next, &still, &format!("a program that uses {}", previous.version))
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

// The form of `sky.published.json`. The first has no number.
const FORMAT: i64 = 2;

// What a package published before, as `sky.published.json` holds it.
struct Published {
    format: i64,
    version: String,
    promise: Promise,
}

fn published(json: &Json) -> Out<Published> {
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
        out.push(Signature { kind, name, shape: signature, exported: true });
    }
    let format = match field(top, "format") {
        None => 1,
        Some(Json::Int(FORMAT)) => FORMAT,
        Some(_) => return said("sky.published.json was written by a later skelpy"),
    };
    // One of before a version said its records says nothing of them.
    let records = match field(top, "records") {
        None => Vec::new(),
        Some(Json::List(all)) => all.iter().map(record_of).collect::<Option<_>>().ok_or_else(wrong)?,
        Some(_) => return Err(wrong()),
    };
    Ok(Published { format, version: version.clone(), promise: Promise { exports: out, records } })
}

// A package checked as a program would compile it, with the signature of each export written beside it, and the version
// put in the registry, when that is a folder: how many exports it has, and where it was put.
fn publish_package(dir: &Path, registry: Option<&Path>, reading: &mut Reading) -> Out<(usize, Option<PathBuf>)> {
    let label = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let contents = package_contents(&DiskTree::new(dir), "", &label)?;
    let manifest = &contents.manifest;
    // What it requires is read as `skelpy add` installed it in the package's own folder.
    for (dep, _) in &manifest.require {
        if !dir.join("packages").join(dep).join("sky.json").exists() {
            return said(format!("{} requires {dep}: run skelpy add {dep} in {} first", manifest.name, shown(dir)));
        }
    }
    let (next, program) = promise_of(dir, &contents, &label, reading)?;
    let shelf = registry.map(|registry| registry.join(&manifest.name));
    let there = shelf.as_ref().map(|shelf| shelf.join(&manifest.version));
    let published_path = dir.join("sky.published.json");
    if let Some(json) = read_json(&published_path, "sky.published.json")? {
        let before = published(&json)?;
        // A version that was published before there was a registry is put in it, when it is still what it was.
        let Changes { broken, added } = changes(&before, &next.exports);
        let lost = rows_lost(&before, &program);
        let again = before.version == manifest.version
            && broken.is_empty()
            && added.is_empty()
            && lost.is_empty()
            && there.as_ref().is_some_and(|there| !there.exists());
        let why: Vec<String> = refused(&before, &manifest.version, &next.exports).into_iter().chain(lost).collect();
        if !again && !why.is_empty() {
            return said(why.join("\n"));
        }
    }
    if let (Some(shelf), Some(there)) = (&shelf, &there) {
        if there.exists() {
            return said(format!("{} is there already, and a published version does not change", shown(there)));
        }
        std::fs::create_dir_all(shelf).map_err(|err| disk(&err, shelf))?;
        let staged = stage(shelf, &contents)?;
        let listed = shelf.join(VERSIONS);
        let written = std::fs::rename(&staged, there).and_then(|()| {
            let has = versions_in(shelf).into_iter().map(Json::Text).collect();
            replace_file(&listed, pretty(&Json::List(has)).as_bytes())
        });
        if let Err(err) = written {
            let _ = std::fs::remove_dir_all(&staged);
            let _ = std::fs::remove_dir_all(there);
            return Err(disk(&err, there));
        }
    }
    let written = Json::Object(vec![
        ("format".into(), Json::Int(FORMAT)),
        ("version".into(), Json::Text(manifest.version.clone())),
        ("exports".into(), Json::List(next.exports.iter().map(signature_json).collect())),
        ("records".into(), Json::List(next.records.iter().map(record_json).collect())),
    ]);
    std::fs::write(&published_path, pretty(&written)).map_err(|err| disk(&err, &published_path))?;
    Ok((next.exports.iter().filter(|one| one.exported).count(), there))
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
        let fetched = fetch_package(&args.pos[0], registry.as_deref(), &cwd, Wanted::Newest)?;
        install_with_required(&app, &fetched, registry.as_deref(), true, &[], &mut reading)
    });
    match added {
        Ok(added) => {
            let was = match &added.previous {
                Some(previous) if *previous != added.version => {
                    let major = if parts(previous)[0] == parts(&added.version)[0] { "" } else { ", another major" };
                    format!(" (was {previous}{major})")
                }
                _ => String::new(),
            };
            println!("{} {}{was} {}", added.name, added.version, added.hash);
            for line in &added.changed {
                println!("  {line}");
            }
            for required in &added.with {
                println!("  with {required}, which it requires");
            }
            End::Code(0)
        }
        Err(err) => ended(err, &reading),
    }
}

/// Runs `skelpy publish`.
pub fn publish(args: &Parsed) -> End {
    let mut reading = Reading::default();
    let dir = args.pos.first().map_or(".", String::as_str);
    let registry = registry();
    let done = here().map_err(Failure::Said).and_then(|cwd| {
        let folder = registry.as_ref().filter(|one| !is_url(one)).map(|one| resolve(&cwd, one));
        publish_package(&resolve(&cwd, dir), folder.as_deref(), &mut reading)
    });
    match done {
        Ok((count, there)) => {
            println!("published {}", counted(count, "export"));
            match (there, registry) {
                (Some(there), _) => println!("put in {}", shown(&there)),
                (None, Some(url)) => {
                    println!(
                        "{url} is a URL: put it there from the folder it serves, with SKELPY_REGISTRY set to that folder"
                    );
                }
                (None, None) => println!("set SKELPY_REGISTRY to a folder and publish puts it there for others to add"),
            }
            End::Code(0)
        }
        Err(err) => ended(err, &reading),
    }
}

#[cfg(test)]
mod tests {
    use super::{FORMAT, Promise, Published, Signature, Step, changes, refused, version_step};

    fn sig(kind: &str, name: &str, signature: &str) -> Signature {
        Signature { kind: kind.into(), name: name.into(), shape: signature.into(), exported: true }
    }

    fn before(format: i64, exports: Vec<Signature>) -> Published {
        Published { format, version: "1.4.2".into(), promise: Promise { exports, records: Vec::new() } }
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
        let tax = || sig("pure", "tax", "pure tax(n: Int) -> Int");
        let vat = || sig("pure", "vat", "pure vat() -> Int");
        let other = || sig("pure", "tax", "pure tax(n: Dec) -> Dec");
        let why = |was: Vec<Signature>, version: &str, is: &[Signature]| refused(&before(FORMAT, was), version, is);
        assert_eq!(why(vec![tax()], "1.4.3", &[tax()]), None);
        assert_eq!(why(vec![tax()], "1.5.0", &[tax(), vat()]), None);
        assert_eq!(why(vec![tax(), vat()], "2.0.0", &[other()]), None);
        assert_eq!(why(vec![tax()], "1.4.2", &[tax()]).unwrap(), "version 1.4.2 does not increase 1.4.2");
        assert_eq!(
            why(vec![tax()], "1.4.3", &[tax(), vat()]).unwrap(),
            "a patch adds nothing to what a package promises, and 1.4.3 does, so it is 1.5.0 at least:\n  \
             pure vat() -> Int, which is new"
        );
        for version in ["1.4.3", "1.5.0"] {
            assert_eq!(
                why(vec![tax(), vat()], version, &[other()]).unwrap(),
                format!(
                    "only a major version changes what a package promised, and {version} does, so it is 2.0.0 at \
                     least:\n  pure tax(n: Int) -> Int, now pure tax(n: Dec) -> Dec\n  pure vat() -> Int, which is gone"
                )
            );
        }
    }

    // Up to 0.6.0 a kind was written as its file named it, and what no file exports was not written.
    #[test]
    fn what_the_first_form_said_otherwise_is_no_change() {
        let was = || vec![sig("pure", "made", "pure made(at: s.Place) -> Circle")];
        let circle = Signature { exported: false, ..sig("record", "shapes.Circle", "record Circle { r: Int }") };
        let is = [sig("pure", "made", "pure made(at: shapes.Place) -> shapes.Circle"), circle];
        let many = |format: i64, is: &[Signature]| {
            let changes = changes(&before(format, was()), is);
            (changes.broken.len(), changes.added.len())
        };
        assert_eq!(many(1, &is), (0, 0));
        assert_eq!(many(FORMAT, &is), (1, 1));
        assert_eq!(many(1, &[sig("pure", "made", "pure made(at: shapes.Place) -> Int")]), (1, 0));
    }
}
