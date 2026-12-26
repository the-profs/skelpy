//! What a program or a package says of itself, `sky.json`, and what a program's lock says of each package it uses,
//! `sky.lock.json`, each checked whole before any of it is used: what they say is read as names of files and folders.

use crate::value::json::Json;

/// A package is named in lower case, in segments joined by dots: `shop.price`. Lower case, because `Shop` and `shop` are
/// one folder on macOS and Windows; and the first segment is not a name that Windows keeps for a device.
fn package_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|segment| {
            let mut chars = segment.chars();
            chars.next().is_some_and(|c| c.is_ascii_lowercase())
                && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

/// The file of a package that a program uses by the name of the package alone.
pub const FRONT: &str = "lib.sky";

/// Whether a name is one Windows keeps for a device: `con`, `prn`, `aux`, `nul`, `com0` to `com9`, `lpt0` to `lpt9`.
#[must_use]
pub fn is_device(name: &str) -> bool {
    matches!(name, "con" | "prn" | "aux" | "nul")
        || ((name.starts_with("com") || name.starts_with("lpt"))
            && name.len() == 4
            && name.as_bytes()[3].is_ascii_digit())
}

/// A version, `major.minor.patch`, each of one to six digits.
#[must_use]
pub fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| (1..=6).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a text is the tag of a language, `it`, `pt-BR`.
#[must_use]
pub fn is_language(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let first = parts.next().unwrap_or("");
    (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|part| (2..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The most files a package holds.
pub const FILES_MAX: usize = 64;

fn field<'a>(object: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    object.iter().find(|(one, _)| one == key).map(|(_, value)| value)
}

/// What is wrong with a package's name, when something is.
#[must_use]
pub fn package_name_error(name: Option<&Json>) -> Option<String> {
    let text = match name {
        Some(Json::Text(text)) if text.encode_utf16().count() <= 64 && package_name(text) => text,
        Some(other) => {
            return Some(format!(
                "{} is not a package name: lower-case letters, digits and _ in segments joined by dots, as in shop.price",
                other.line()
            ));
        }
        None => return Some("it has no name".into()),
    };
    let first = text.split('.').next().unwrap_or(text);
    is_device(first).then(|| format!("{text} is not a package name: {first} is a device on Windows"))
}

/// What is wrong with the name of a file of a package, when something is: a `.sky` or a `.skyview` file beside its
/// manifest, or its one `.css` file. It is not a path, not a name that Windows keeps for a device, and not the tests of
/// another, which are run where the package is written and which no program that uses it reads.
#[must_use]
pub fn package_file_error(name: &Json, ends: &[&str]) -> Option<String> {
    let text = match name {
        Json::Text(text)
            if !text.is_empty()
                && text.encode_utf16().count() <= 128
                && !text.contains('/')
                && !text.contains('\\')
                && !text.starts_with('.')
                && ends.iter().any(|end| text.ends_with(end))
                && !text.contains('\0') =>
        {
            text
        }
        _ => {
            return Some(format!(
                "{} is not a file of a package: a name that ends in {} and is not a path",
                name.line(),
                ends.join(" or ")
            ));
        }
    };
    if text.ends_with(".test.sky") {
        return Some(format!("{text} is not a file of a package: it holds tests, which no program that uses it runs"));
    }
    let first = text.split('.').next().unwrap_or(text);
    is_device(&first.to_lowercase())
        .then(|| format!("{text} is not a file of a package: {first} is a device on Windows"))
}

/// The files of a package that hold code: its modules and its components.
pub const CODE: [&str; 2] = [".sky", ".skyview"];

/// What a program or a package requires of a package: a version, or a folder it is read from in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Require {
    /// A version, as `skelpy add` writes it.
    Version(String),
    /// `{ "path": "../common" }`: a folder from the program's, written with `/`.
    Path(String),
}

/// A manifest, `sky.json`, as it was checked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// What it requires, in the order it says it.
    pub require: Vec<(String, Require)>,
    /// The files of a package, when it lists them.
    pub files: Option<Vec<String>>,
    /// The style of a package.
    pub style: Option<String>,
    /// The package's own modules, which its files import and a program does not `use`.
    pub internal: Option<Vec<String>>,
    /// A program's entry file.
    pub main: Option<String>,
    /// The language a program's views are written in, `it`.
    pub language: Option<String>,
    /// The oldest skelpy that runs a program, `>=0.4.0`.
    pub skelpy: Option<String>,
    /// The manifest as it is written, for its hash.
    pub json: Vec<(String, Json)>,
}

impl Manifest {
    /// What it requires of a package, when it requires it.
    #[must_use]
    pub fn requires(&self, name: &str) -> Option<&Require> {
        self.require.iter().find(|(one, _)| one == name).map(|(_, wanted)| wanted)
    }
}

/// A manifest, from a folder or from the network, checked whole before any of it is used. A program's manifest lists
/// the packages it requires, by version or by path; a package's lists the packages it uses, by version only.
///
/// # Errors
///
/// What is wrong with it, as `sky.json: ...`.
#[allow(clippy::too_many_lines)]
pub fn check_manifest(value: &Json, app: bool) -> Result<Manifest, String> {
    let bad = |why: String| Err(format!("sky.json: {why}"));
    let Json::Object(m) = value else { return bad("it is not an object".into()) };
    // A program is named by its folder, which may be any name. A package is named so that it can be used.
    if app {
        match field(m, "name") {
            Some(Json::Text(_)) => {}
            Some(_) => return bad("name is not text".into()),
            None => return bad("it has no name".into()),
        }
    } else {
        if let Some(wrong) = package_name_error(field(m, "name")) {
            return bad(wrong);
        }
        for (key, _) in m {
            if !["name", "version", "require", "files", "style", "internal"].contains(&key.as_str()) {
                return bad(format!("{key} is not a field of a package manifest"));
            }
        }
    }
    let version = match field(m, "version") {
        Some(Json::Text(version)) if is_version(version) => version.clone(),
        Some(other) => return bad(format!("version {} is not major.minor.patch", other.line())),
        None => return bad("it has no version, such as \"version\": \"0.1.0\"".into()),
    };
    let mut require = Vec::new();
    if let Some(given) = field(m, "require") {
        let Json::Object(given) = given else { return bad("require is not an object".into()) };
        for (dependency, wanted) in given {
            if let Some(wrong) = package_name_error(Some(&Json::Text(dependency.clone()))) {
                return bad(wrong);
            }
            if app && let Json::Object(fields) = wanted {
                let path = match fields.as_slice() {
                    [(key, Json::Text(path))] if key == "path" => Some(path),
                    _ => None,
                };
                let Some(path) = path
                    .filter(|path| !path.is_empty() && !is_absolute(path) && !has_drive(path) && !path.contains('\\'))
                else {
                    return bad(format!(
                        "{dependency} is required as {}, which is not {{ \"path\": \"../folder\" }}, a folder from the program's, written with /",
                        wanted.line()
                    ));
                };
                require.push((dependency.clone(), Require::Path(path.clone())));
                continue;
            }
            match wanted {
                Json::Text(version) if is_version(version) => {
                    require.push((dependency.clone(), Require::Version(version.clone())));
                }
                other => {
                    // A package beside the program is required by its folder.
                    let folder = if app { ", nor { \"path\": \"../folder\" }" } else { "" };
                    return bad(format!(
                        "{dependency} is required at {}, which is not major.minor.patch{folder}",
                        other.line()
                    ));
                }
            }
        }
    }
    let mut files = None;
    if let Some(given) = field(m, "files") {
        let list = match given {
            Json::List(list) if !list.is_empty() && list.len() <= FILES_MAX => list,
            _ => return bad(format!("files is not a list of 1 to {FILES_MAX} names")),
        };
        let mut seen: Vec<String> = Vec::new();
        let mut names = Vec::new();
        for file in list {
            if let Some(wrong) = package_file_error(file, &CODE) {
                return bad(wrong);
            }
            let Json::Text(name) = file else { unreachable!() };
            // Two names that differ only in case are one file on macOS and Windows.
            if seen.contains(&name.to_lowercase()) {
                return bad(format!("{name} is listed twice, in some case"));
            }
            seen.push(name.to_lowercase());
            names.push(name.clone());
        }
        files = Some(names);
    }
    let mut style = None;
    if let Some(given) = field(m, "style") {
        if let Some(wrong) = package_file_error(given, &[".css"]) {
            return bad(wrong);
        }
        let Json::Text(name) = given else { unreachable!() };
        style = Some(name.clone());
    }
    let mut internal = None;
    if let Some(given) = field(m, "internal") {
        let list = match given {
            Json::List(list) if list.len() <= FILES_MAX => list,
            _ => return bad(format!("internal is not a list of at most {FILES_MAX} names")),
        };
        let mut names = Vec::new();
        for file in list {
            if let Some(wrong) = package_file_error(file, &[".sky"]) {
                return bad(wrong);
            }
            let Json::Text(name) = file else { unreachable!() };
            if name == FRONT {
                return bad("lib.sky is the front of the package, and a program uses it, so it is not internal".into());
            }
            if let Some(Json::List(listed)) = field(m, "files")
                && !listed.contains(file)
            {
                return bad(format!("{name} is internal and not one of the files"));
            }
            names.push(name.clone());
        }
        internal = Some(names);
    }
    let mut main = None;
    if app && let Some(given) = field(m, "main") {
        match given {
            Json::Text(path)
                if path.ends_with(".sky")
                    && !path.contains('\\')
                    && !path.split('/').any(|part| part.is_empty() || part == "." || part == "..")
                    && !is_absolute(path) =>
            {
                main = Some(path.clone());
            }
            other => {
                return bad(format!(
                    "main {} is not the path of a .sky file inside the program's folder",
                    other.line()
                ));
            }
        }
    }
    let mut language = None;
    if app && let Some(given) = field(m, "language") {
        match given {
            Json::Text(tag) if is_language(tag) => language = Some(tag.clone()),
            other => return bad(format!("language {} is not the tag of a language, as it or pt-BR", other.line())),
        }
    }
    let mut skelpy = None;
    if app && let Some(given) = field(m, "skelpy") {
        match given {
            Json::Text(text) if is_version(text.strip_prefix(">=").unwrap_or(text)) => skelpy = Some(text.clone()),
            other => return bad(format!("skelpy {} is not a version, as >=0.4.0", other.line())),
        }
    }
    if app && let Some(given) = field(m, "security") {
        check_security(given).map_err(|why| format!("sky.json: {why}"))?;
    }
    let name = match field(m, "name") {
        Some(Json::Text(name)) => name.clone(),
        _ => unreachable!(),
    };
    Ok(Manifest { name, version, require, files, style, internal, main, language, skelpy, json: m.clone() })
}

// What a program's manufacturer says of it for its security report: each a text the report copies, and the standards
// applied.
fn check_security(given: &Json) -> Result<(), String> {
    const TEXTS: [&str; 5] = ["manufacturer", "purpose", "contact", "disclosure", "support"];
    let Json::Object(fields) = given else { return Err("security is not an object".into()) };
    for (key, value) in fields {
        if key == "standards" {
            let fine = matches!(value, Json::List(list) if list.iter().all(|one| matches!(one, Json::Text(text) if !text.is_empty())));
            if !fine {
                return Err("security.standards is not a list of texts".into());
            }
        } else if !TEXTS.contains(&key.as_str()) {
            return Err(format!("security.{key} is not one of {}, standards", TEXTS.join(", ")));
        } else if !matches!(value, Json::Text(text) if !text.is_empty()) {
            return Err(format!("security.{key} is not a text"));
        }
    }
    if let Some(support @ Json::Text(day)) = field(fields, "support") {
        let b = day.as_bytes();
        let fine = b.len() == 10
            && b[4] == b'-'
            && b[7] == b'-'
            && b.iter().enumerate().all(|(at, c)| at == 4 || at == 7 || c.is_ascii_digit());
        if !fine {
            return Err(format!("security.support {} is not a day, as 2031-12-31", support.line()));
        }
    }
    Ok(())
}

// A path that starts at the top of a disk: `/`, or, on Windows, `\`, or a drive and either.
fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
        || (cfg!(windows) && (path.starts_with('\\') || (has_drive(path) && path[2..].starts_with(['/', '\\']))))
}

// A path that names a drive of Windows, `C:`.
fn has_drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// What a program's lock says of a package: the version it was installed at, the hash of what was installed, and where
/// it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    /// The version.
    pub version: String,
    /// The hash.
    pub hash: String,
    /// Where it came from.
    pub path: String,
}

/// A lock, `sky.lock.json`: its format, 1 for one written before the hash covered the manifest, and its packages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lock {
    /// The format.
    pub format: u8,
    /// Each package, in the order the lock gives them.
    pub packages: Vec<(String, Pinned)>,
}

impl Lock {
    /// What the lock says of a package.
    #[must_use]
    pub fn pinned(&self, name: &str) -> Option<&Pinned> {
        self.packages.iter().find(|(one, _)| one == name).map(|(_, pinned)| pinned)
    }
}

/// A lock, read as strictly as a manifest.
///
/// # Errors
///
/// What is wrong with it, as `sky.lock.json: ...`.
pub fn check_lock(value: &Json) -> Result<Lock, String> {
    let bad = |why: String| Err(format!("sky.lock.json: {why}"));
    let Json::Object(l) = value else { return bad("it is not an object".into()) };
    let format = match field(l, "format") {
        None => 1,
        Some(Json::Int(2)) => 2,
        Some(other) => return bad(format!("format {} is not one this version reads", other.line())),
    };
    let Some(Json::Object(given)) = field(l, "packages") else { return bad("packages is not an object".into()) };
    let mut packages = Vec::new();
    for (name, entry) in given {
        if let Some(wrong) = package_name_error(Some(&Json::Text(name.clone()))) {
            return bad(wrong);
        }
        let Json::Object(e) = entry else { return bad(format!("{name} is not an object")) };
        let Some(Json::Text(version)) =
            field(e, "version").filter(|one| matches!(one, Json::Text(text) if is_version(text)))
        else {
            return bad(format!("{name} has no major.minor.patch version"));
        };
        let hashed =
            |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        let Some(Json::Text(hash)) = field(e, "hash").filter(|one| matches!(one, Json::Text(text) if hashed(text)))
        else {
            return bad(format!("{name} has no hash"));
        };
        let Some(Json::Text(path)) =
            field(e, "path").filter(|one| matches!(one, Json::Text(text) if text.encode_utf16().count() <= 2048))
        else {
            return bad(format!("{name} has no path"));
        };
        packages.push((name.clone(), Pinned { version: version.clone(), hash: hash.clone(), path: path.clone() }));
    }
    Ok(Lock { format, packages })
}

/// Whether a version keeps the promise of a requirement: the same major, and not older. A major of 0 promises nothing
/// between minors, so there the minor must be the same too.
#[must_use]
pub fn satisfies(version: &str, wanted: &str) -> bool {
    let parts = |text: &str| -> Vec<u64> { text.split('.').map(|part| part.parse().unwrap_or(0)).collect() };
    let (have, want) = (parts(version), parts(wanted));
    if have.len() < 3 || want.len() < 3 || have[0] != want[0] || (have[0] == 0 && have[1] != want[1]) {
        return false;
    }
    have[1] > want[1] || (have[1] == want[1] && have[2] >= want[2])
}
