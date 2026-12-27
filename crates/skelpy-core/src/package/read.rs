//! Reading a program's files, as `skelpy check` and every command that loads a program reads them.

use super::manifest::{
    CODE, FILES_MAX, FRONT, Lock, Manifest, Pinned, Require, check_lock, check_manifest, is_device, is_language,
    package_file_error, package_name_error, satisfies,
};
use super::{ASSET_BYTES, Failure, MANIFEST_BYTES, Tree};
use crate::check::compile::compile_as_written;
use crate::check::modules::Unit;
use crate::check::program::Program;
use crate::check::walk::each_stmt_mut;
use crate::errors::{CompileError, Found, Span};
use crate::hash::{Sha256, sha256_hex};
use crate::plural;
use crate::syntax::ast::{Item, ItemKind, SheetRole, StmtKind, TextForms, TextPart, TextsRead, WasName};
use crate::syntax::lexer::read_source;
use crate::syntax::parser::{EXPORTABLE, item_kind, parse_on};
use crate::syntax::view::{parse_icon, parse_view};
use crate::text::order;
use crate::value::json::{Json, parse_json};
use std::collections::HashMap;
use std::sync::Arc;

/// What reading a program gives, or why it could not be read.
pub type Out<T> = Result<T, Failure>;

fn fail<T>(span: &Span, reason: impl Into<String>) -> Out<T> {
    Err(Failure::Mistake(CompileError::new(span.clone(), reason)))
}

fn fail_help<T>(span: &Span, reason: impl Into<String>, help: impl Into<String>) -> Out<T> {
    Err(Failure::Mistake(CompileError::new(span.clone(), reason).help(help)))
}

fn said<T>(why: impl Into<String>) -> Out<T> {
    Err(Failure::Said(why.into()))
}

/// What a file of a program or of a package holds as JSON, `what` being the file as it is said.
///
/// # Errors
/// One that is not JSON, with where.
pub fn json_in(text: &str, what: &str) -> Out<Json> {
    parse_json(text).or_else(|why| said(format!("{what} is {why}")))
}

fn label(file: &str) -> Arc<str> {
    Arc::from(file)
}

/// What reading a program found beside the program: the text of each file read, by the name its places carry, which a
/// mistake in it is shown with; the address of each file the views import, and its path; and the style of each package
/// the program uses.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// The text of each file read, by its name.
    pub sources: Vec<(String, String)>,
    /// Each file a view imports, by its address, and its path in the program's folder.
    pub assets: Vec<(String, String)>,
    /// The style of each package the program uses.
    pub styles: Vec<(String, String)>,
    /// The files of the program itself, which are its own to change, and not a package's.
    pub own: Vec<String>,
}

impl Reading {
    fn remember(&mut self, file: &str, text: &str) {
        match self.sources.iter_mut().find(|(one, _)| one == file) {
            Some(slot) => slot.1 = text.to_string(),
            None => self.sources.push((file.to_string(), text.to_string())),
        }
    }

    // A file of the program itself, remembered.
    fn remember_own(&mut self, file: &str, text: &str) {
        self.remember(file, text);
        if !self.own.iter().any(|one| one == file) {
            self.own.push(file.to_string());
        }
    }

    /// The text of a file read, by the name its places carry.
    #[must_use]
    pub fn source(&self, file: &str) -> Option<&str> {
        self.sources.iter().find(|(one, _)| one == file).map(|(_, text)| text.as_str())
    }
}

/// A program that is right, and its imports that nothing uses, when it has any.
pub type AsWritten = (Program, Option<CompileError>);

/// The files of the program whose entry holds `source`, each a module or a view, read from its folder, before the
/// packages it uses are read and before it is checked; with `tests`, the test file beside each module too.
pub fn read_units(source: &str, tree: &dyn Tree, entry: &str, tests: bool) -> (Out<Vec<Unit>>, Reading) {
    let mut reading = Reading::default();
    let result = program_units(source, tree, entry, tests, &mut reading);
    (result, reading)
}

/// The same files, and those of the packages they use before them, each `use` an import of a module.
///
/// # Errors
/// A file that does not read, or a package that is not there as `sky.json` and the lock say.
pub fn read_all_units(source: &str, tree: &dyn Tree, entry: &str, tests: bool) -> Out<Vec<Unit>> {
    all_units(source, tree, entry, tests, &mut Reading::default())
}

/// The program whose entry holds `source`, read from its folder: each module it imports, its views, and the packages
/// it uses, linked and checked. `entry` is the name of the entry file, so that no module imports it; with `tests`, the
/// test file beside each module is read as part of it.
pub fn resolve_program(source: &str, tree: &dyn Tree, entry: &str, tests: bool) -> (Out<Program>, Reading) {
    let (result, reading) = resolve_as_written(source, tree, entry, tests);
    let refused = |(prog, unused): AsWritten| match unused {
        Some(unused) => Err(Failure::Mistake(unused)),
        None => Ok(prog),
    };
    (result.and_then(refused), reading)
}

/// The program as `resolve_program` reads it, while it is written: its imports that nothing uses are given beside it.
pub fn resolve_as_written(source: &str, tree: &dyn Tree, entry: &str, tests: bool) -> (Out<AsWritten>, Reading) {
    let mut reading = Reading::default();
    let result = resolve(source, tree, entry, tests, &mut reading);
    (result, reading)
}

/// The `sky.json` of the program or the package in a folder, if it has one.
///
/// # Errors
///
/// One that is no manifest, saying why.
pub fn manifest_in(tree: &dyn Tree) -> Out<Option<Manifest>> {
    let Some(text) = tree.read("sky.json").map_err(Failure::Said)? else { return Ok(None) };
    check_manifest(&json_in(&text, "sky.json")?, true).map(Some).map_err(Failure::Said)
}

fn all_units(source: &str, tree: &dyn Tree, entry: &str, tests: bool, reading: &mut Reading) -> Out<Vec<Unit>> {
    let mut units = program_units(source, tree, entry, tests, reading)?;
    read_test_databases(&mut units, tree, entry)?;
    // Each package a file uses is read once, as modules of the program, and each `use` is an import of one of them.
    let uses: Vec<Item> = units
        .iter()
        .flat_map(|unit| unit.items.iter())
        .filter(|item| matches!(item.kind, ItemKind::Use { .. }))
        .cloned()
        .collect();
    let mut packages: Vec<Unit> = Vec::new();
    if !uses.is_empty() {
        let required = manifest_in(tree)?.map(|manifest| manifest.require).unwrap_or_default();
        let lock_text = tree.read("sky.lock.json").map_err(Failure::Said)?;
        let lock = match &lock_text {
            Some(text) => check_lock(&json_in(text, "sky.lock.json")?).map_err(Failure::Said)?,
            None => Lock { format: 2, packages: Vec::new() },
        };
        let mut packer = Packer {
            tree,
            required,
            lock,
            has_lock: lock_text.is_some(),
            read: HashMap::new(),
            program_paths: units.iter().map(|unit| unit.path.clone()).collect(),
            packages: Vec::new(),
            uses: &uses,
            reading,
        };
        for unit in &mut units {
            let items = std::mem::take(&mut unit.items);
            unit.items = packer.resolve_uses(items, None)?;
        }
        packages = packer.packages;
    }
    packages.extend(units);
    Ok(packages)
}

fn resolve(source: &str, tree: &dyn Tree, entry: &str, tests: bool, reading: &mut Reading) -> Out<AsWritten> {
    check_skelpy_version(tree)?;
    let all = all_units(source, tree, entry, tests, reading)?;
    let (mut prog, unused) = compile_as_written(all).map_err(Failure::Mistake)?;
    // The styles of the packages the program uses, as they were when their hash was checked.
    for (name, style) in &reading.styles {
        prog.styles.insert(name.clone(), style.clone());
    }
    if let Some(manifest) = manifest_in(tree)? {
        (prog.name, prog.language) = (manifest.name, manifest.language);
    }
    Ok((prog, unused))
}

// The package that a `use` names, and the file of it, if it names one: `use shop.rounding` is the file `rounding` of the
// package `shop`, unless `shop.rounding` is a package itself.
fn used(name: &str, is_package: impl Fn(&str) -> bool) -> (&str, Option<&str>) {
    match name.rsplit_once('.') {
        Some((package, file)) if !is_package(name) => (package, Some(file)),
        _ => (name, None),
    }
}

// What a package uses is what its own manifest requires, whatever else is installed where it is.
fn used_by<'n>(
    package: &str,
    require: &[(String, Require)],
    name: &'n str,
    span: &Span,
) -> Out<(&'n str, Option<&'n str>)> {
    let requires = |name: &str| require.iter().any(|(one, _)| one == name);
    let (pkg, file) = used(name, requires);
    if requires(pkg) {
        return Ok((pkg, file));
    }
    let reason = format!("{package} uses {name}, which its sky.json does not require");
    fail_help(span, reason, format!("in the folder of {package}, run {}", to_add(name)))
}

// The command that adds what a `use` names: nothing says whether the last part is a file until its package is there.
fn to_add(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((package, file)) => {
            format!("skelpy add {name}, or skelpy add {package} if {file} is a file of {package}")
        }
        None => format!("skelpy add {name}"),
    }
}

// A `use` as an import of a file of the package, `units` being the files of the packages that are read.
fn as_import(item: &Item, pkg: &str, file: Option<&str>, units: &[Unit]) -> Out<Item> {
    let ItemKind::Use { package, names, as_ } = &item.kind else { return Ok(item.clone()) };
    if let Some(file) = file {
        match units.iter().find(|one| one.path == *package) {
            None => return fail(&item.span, format!("{pkg} has no file {file}.sky")),
            Some(unit) if unit.internal => {
                return fail_help(
                    &item.span,
                    format!("{package} is internal to the package {pkg}"),
                    format!("use what {pkg} gives: use {pkg}"),
                );
            }
            Some(_) => {}
        }
    }
    let kind = ItemKind::Import { module: package.clone(), as_: as_.clone(), names: names.clone(), from_use: true };
    Ok(Item { span: item.span.clone(), kind, exported: false, lines: item.lines })
}

/// The files of a package with each `use` as an import, `required` being the files of what it requires.
///
/// # Errors
/// A `use` of what its manifest does not require, or of a file that its package does not give.
pub fn uses_as_imports(mut units: Vec<Unit>, manifest: &Manifest, required: &[Unit]) -> Out<Vec<Unit>> {
    for unit in &mut units {
        for item in &mut unit.items {
            if let ItemKind::Use { package, .. } = &item.kind {
                let (pkg, file) = used_by(&manifest.name, &manifest.require, package, &item.span)?;
                *item = as_import(item, pkg, file, required)?;
            }
        }
    }
    Ok(units)
}

// Whose `use` it is: the program, whose sky.json says what it requires, or a package, whose manifest does.
struct Owner {
    name: String,
    require: Vec<(String, Require)>,
}

struct Packer<'a> {
    tree: &'a dyn Tree,
    required: Vec<(String, Require)>,
    lock: Lock,
    has_lock: bool,
    // The packages read, each once: `true` while its own uses are read, so a cycle among packages is found.
    read: HashMap<String, bool>,
    program_paths: Vec<String>,
    packages: Vec<Unit>,
    uses: &'a [Item],
    reading: &'a mut Reading,
}

impl Packer<'_> {
    fn local(&self, pkg: &str) -> Option<String> {
        match self.required.iter().find(|(one, _)| one == pkg) {
            Some((_, Require::Path(path))) => Some(path.clone()),
            _ => None,
        }
    }

    // A package in the lock that another package requires, which the program did not add itself.
    fn required_by_another(&self, pkg: &str) -> bool {
        self.lock.packages.iter().any(|(other, _)| {
            if other == pkg {
                return false;
            }
            let Ok(Some(text)) = self.tree.read(&format!("packages/{other}/sky.json")) else { return false };
            parse_json(&text)
                .ok()
                .and_then(|json| check_manifest(&json, false).ok())
                .is_some_and(|manifest| manifest.requires(pkg).is_some())
        })
    }

    // A package that a file uses, and that nobody added.
    fn missing<T>(&self, name: &str, span: &Span, help: String) -> Out<T> {
        if self.has_lock {
            fail_help(span, format!("{name} is not in sky.lock.json"), help)
        } else {
            fail_help(span, "the program uses a package and has no sky.lock.json", help)
        }
    }

    // Each `use` of a file becomes an import of a module of the package.
    fn resolve_uses(&mut self, items: Vec<Item>, owner: Option<&Owner>) -> Out<Vec<Item>> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let ItemKind::Use { package, .. } = &item.kind else {
                out.push(item);
                continue;
            };
            let span = &item.span;
            let (pkg, file) = match owner {
                Some(owner) => used_by(&owner.name, &owner.require, package, span)?,
                None => used(package, |name| {
                    self.lock.pinned(name).is_some() || self.required.iter().any(|(one, _)| one == name)
                }),
            };
            let pkg = &pkg.to_string();
            // The program uses what its sky.json requires; what a package requires is that package's, in the lock only.
            if owner.is_none() && !self.required.iter().any(|(one, _)| one == pkg) && self.required_by_another(pkg) {
                return fail_help(
                    span,
                    format!("{pkg} is not required by sky.json"),
                    format!("it is there because another package requires it; run skelpy add {pkg} to use it"),
                );
            }
            if let Some(owner) = owner {
                // A package uses what its own manifest requires, at a version the program's lock keeps.
                let Some((_, Require::Version(wanted))) = owner.require.iter().find(|(one, _)| one == pkg) else {
                    return fail(span, format!("{} requires {pkg} by its path, as only a program does", owner.name));
                };
                let Some(pinned) = self.lock.pinned(pkg) else {
                    return fail_help(
                        span,
                        format!("{} requires {pkg} {wanted}, which sky.lock.json does not hold", owner.name),
                        format!("run skelpy add {} again", owner.name),
                    );
                };
                if !satisfies(&pinned.version, wanted) {
                    return fail_help(
                        span,
                        format!("{} requires {pkg} {wanted}, and the program has {}", owner.name, pinned.version),
                        "a package of another major is another package; ask for one that agrees",
                    );
                }
            }
            if self.read.get(pkg) == Some(&true) {
                let who = owner.map_or("the program", |owner| owner.name.as_str());
                return fail(span, format!("the packages use each other: {who} and {pkg}"));
            }
            if file.is_some() && self.lock.pinned(pkg).is_none() && self.local(pkg).is_none() {
                return self.missing(package, span, format!("run {}", to_add(package)));
            }
            if !self.read.contains_key(pkg) {
                self.load_package(pkg, span)?;
            }
            out.push(as_import(&item, pkg, file, &self.packages)?);
        }
        Ok(out)
    }

    fn load_package(&mut self, pkg: &str, span: &Span) -> Out<()> {
        self.read.insert(pkg.to_string(), true);
        // A package required by its path is read where it is, and is the program's code as much as its files are: it
        // has no version to keep and no hash to check. A built server carries it under packages/.
        let path = self.local(pkg);
        let mut folder = format!("packages/{pkg}");
        let contents = if let Some(path) = &path {
            match self.tree.at(path) {
                Some(there) => {
                    folder.clone_from(path);
                    package_contents(there.as_ref(), "", path)?
                }
                None => package_contents(self.tree, &folder, &folder)?,
            }
        } else {
            if let Some(wrong) = package_name_error(Some(&Json::Text(pkg.to_string()))) {
                return fail(span, wrong);
            }
            let Some(pinned) = self.lock.pinned(pkg) else {
                return self.missing(pkg, span, format!("run {}", to_add(pkg)));
            };
            locked_package(self.tree, &self.lock, pinned, pkg, span)?
        };
        if contents.manifest.name != pkg {
            return fail(span, format!("{folder} holds {}, and sky.json requires it as {pkg}", contents.manifest.name));
        }
        let given = package_units(
            pkg,
            &contents.files,
            span,
            &folder,
            contents.manifest.internal.as_deref().unwrap_or_default(),
            self.reading,
        )?;
        for one in &given {
            if self.program_paths.contains(&one.path) {
                return fail_help(
                    span,
                    format!("{} is a module of the program and of the package {pkg}", one.path),
                    "rename the program's folder or file",
                );
            }
        }
        // What the package uses is read before it, so its modules come first, as a module comes after what it imports.
        let owner = Owner { name: pkg.to_string(), require: contents.manifest.require.clone() };
        let mut done = Vec::with_capacity(given.len());
        for mut one in given {
            let items = std::mem::take(&mut one.items);
            one.items = self.resolve_uses(items, Some(&owner))?;
            done.push(one);
        }
        // What a program took from a package before 0.4 was named in its log by the name it took it under.
        if let Some(front) = done.iter_mut().find(|one| one.path == pkg) {
            implied_was(front, self.uses);
        }
        self.packages.extend(done);
        if let Some(style) =
            contents.manifest.style.as_ref().and_then(|style| contents.files.iter().find(|file| file.name == *style))
        {
            self.reading.styles.push((pkg.to_string(), style.text.clone()));
        }
        self.read.insert(pkg.to_string(), false);
        Ok(())
    }
}

// A program of 0.3 took `base` from `shop` as `base`, or `as unit`, and its log names it so. A stored declaration of
// the package's front is now `shop.base`, and reads what the log holds under the old name.
fn implied_was(front: &mut Unit, uses: &[Item]) {
    for used in uses {
        let ItemKind::Use { package, names: Some(names), .. } = &used.kind else { continue };
        if *package != front.path {
            continue;
        }
        for wanted in names {
            let was = front.items.iter_mut().find_map(|one| match &mut one.kind {
                ItemKind::Effect(effect) if effect.name == wanted.name => Some(&mut effect.was),
                ItemKind::Record(record) if record.name == wanted.name => Some(&mut record.was),
                _ => None,
            });
            if let Some(was) = was {
                was.get_or_insert_with(Vec::new).push(WasName {
                    name: wanted.as_.clone(),
                    span: used.span.clone(),
                    implied: true,
                });
            }
        }
    }
}

/// A file of a package: its name, and its text as the compiler reads it.
#[derive(Clone, Debug)]
pub struct File {
    /// Its name, beside the manifest.
    pub name: String,
    /// Its text.
    pub text: String,
}

/// A package: its manifest and its files.
#[derive(Clone, Debug)]
pub struct Contents {
    /// The manifest.
    pub manifest: Manifest,
    /// The files, its style among them.
    pub files: Vec<File>,
}

// The names of the files of a package: those its manifest lists, or each one beside it.
fn package_files(tree: &dyn Tree, dir: &str, manifest: &Manifest) -> Vec<String> {
    if let Some(files) = &manifest.files {
        return files.clone();
    }
    let of_code = |name: &String| package_file_error(&Json::Text(name.clone()), &CODE).is_none();
    let mut names: Vec<String> = tree.list(dir).into_iter().filter(of_code).collect();
    names.sort_by(|a, b| order(a, b));
    names
}

// The front of a package among its files, the module that is named as the package: `lib.sky`, or its one `.sky` file.
fn front_of<'f>(files: impl IntoIterator<Item = &'f str>) -> Option<&'f str> {
    let code: Vec<&str> = files.into_iter().filter(|name| name.ends_with(".sky")).collect();
    match code[..] {
        [one] => Some(one),
        _ => code.into_iter().find(|name| *name == FRONT),
    }
}

/// The front of the package that a folder holds, by its manifest.
pub fn front_in(tree: &dyn Tree, package: &Manifest) -> Option<String> {
    front_of(package_files(tree, "", package).iter().map(String::as_str)).map(str::to_string)
}

/// The package that a file of a folder is the front of: the one of its `sky.json`, which names no `main`.
///
/// # Errors
/// A manifest that is not one.
pub fn package_fronted(tree: &dyn Tree, entry: &str) -> Out<Option<Manifest>> {
    let package = manifest_in(tree)?.filter(|manifest| manifest.main.is_none());
    Ok(package.filter(|package| front_in(tree, package).as_deref() == Some(entry)))
}

/// A package as its folder holds it: the manifest, the `.sky` files it lists or every one beside it, and its style.
/// The `.sky` files are read as the compiler reads them, so the hash is the same on every system.
///
/// # Errors
/// A package that is not whole, said.
pub fn package_contents(tree: &dyn Tree, dir: &str, label: &str) -> Out<Contents> {
    let at = |name: &str| if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") };
    let Some(text) = tree.read(&at("sky.json")).map_err(Failure::Said)? else {
        return said(format!("{label} has no sky.json"));
    };
    if text.encode_utf16().count() > MANIFEST_BYTES {
        return said(format!("{label}/sky.json is larger than {MANIFEST_BYTES} bytes"));
    }
    let manifest = check_manifest(&json_in(&text, &format!("{label}/sky.json"))?, false).map_err(Failure::Said)?;
    let names = package_files(tree, dir, &manifest);
    if names.is_empty() {
        return said(format!("{label} has no .sky or .skyview file"));
    }
    if names.len() > FILES_MAX {
        return said(format!("{label} has more than {FILES_MAX} files"));
    }
    let mut lower: Vec<String> = Vec::new();
    for name in &names {
        if lower.contains(&name.to_lowercase()) {
            return said(format!(
                "{label} has two files named {name} in different case, which are one file on macOS and Windows"
            ));
        }
        lower.push(name.to_lowercase());
    }
    let mut files = Vec::new();
    for name in names.iter().chain(&manifest.style) {
        let Some(body) = tree.read(&at(name)).map_err(Failure::Said)? else {
            return said(format!("{label}/{name} is missing"));
        };
        let text = if name.ends_with(".css") { body } else { read_source(&body) };
        files.push(File { name: name.clone(), text });
    }
    Ok(Contents { manifest, files })
}

/// The hash of a package covers its manifest, in one form whatever the order of its keys, and its files.
#[must_use]
pub fn package_hash(manifest: &Manifest, files: &[File]) -> String {
    let mut hash = Sha256::new();
    hash.update("skelpy package 2\0");
    hash.update(canonical_manifest(manifest).line());
    hash.update("\0");
    let mut sorted: Vec<&File> = files.iter().collect();
    sorted.sort_by(|a, b| order(&a.name, &b.name));
    for file in sorted {
        hash.update(&file.name);
        hash.update("\0");
        hash.update(&file.text);
        hash.update("\0");
    }
    hash.hex()
}

/// A manifest in the one form its hash covers and a package's folder holds, whatever the order of its keys.
#[must_use]
pub fn canonical_manifest(manifest: &Manifest) -> Json {
    let raw = |key: &str| manifest.json.iter().find(|(one, _)| one == key).map(|(_, value)| value.clone());
    let mut fields = vec![
        ("name".to_string(), Json::Text(manifest.name.clone())),
        ("version".to_string(), Json::Text(manifest.version.clone())),
    ];
    if let Some(files) = raw("files") {
        fields.push(("files".into(), files));
    }
    if let Some(style) = raw("style") {
        fields.push(("style".into(), style));
    }
    if let Some(require) = raw("require").filter(|given| matches!(given, Json::Object(fields) if !fields.is_empty())) {
        fields.push(("require".into(), require));
    }
    // Written only when it is there, so the hash of a package that has none is what it was.
    if let Some(internal) = raw("internal").filter(|given| matches!(given, Json::List(items) if !items.is_empty())) {
        fields.push(("internal".into(), internal));
    }
    Json::Object(fields)
}

/// The hash a lock without a `format` holds: every `.sky` file of the folder and the style, as they are on disk.
///
/// # Errors
/// A folder that cannot be read, or a manifest that is wrong.
pub fn first_hash(tree: &dyn Tree, dir: &str) -> Out<Option<String>> {
    let Some(manifest) = tree.read(&format!("{dir}/sky.json")).map_err(Failure::Said)? else { return Ok(None) };
    let mut files = Vec::new();
    for name in tree.list(dir).into_iter().filter(|name| name.ends_with(".sky")) {
        let text = tree.read(&format!("{dir}/{name}")).map_err(Failure::Said)?.unwrap_or_default();
        files.push(File { name, text });
    }
    if let Some(style) =
        check_manifest(&json_in(&manifest, &format!("{dir}/sky.json"))?, false).map_err(Failure::Said)?.style
    {
        let text = tree.read(&format!("{dir}/{style}")).map_err(Failure::Said)?.unwrap_or_default();
        files.push(File { name: style, text });
    }
    files.sort_by(|a, b| order(&a.name, &b.name));
    let mut hash = Sha256::new();
    for file in &files {
        hash.update(&file.name);
        hash.update("\0");
        hash.update(&file.text);
        hash.update("\0");
    }
    Ok(Some(hash.hex()))
}

/// Whether a file of a program is of a package that `skelpy add` installed, which the program does not write.
#[must_use]
pub fn is_installed(file: &str) -> bool {
    file.starts_with("packages/")
}

// The package a program uses, read from its folder and held to its lock.
fn locked_package(tree: &dyn Tree, lock: &Lock, pinned: &Pinned, name: &str, span: &Span) -> Out<Contents> {
    let dir = format!("packages/{name}");
    if tree.read(&format!("{dir}/sky.json")).map_err(Failure::Said)?.is_none() {
        return fail_help(
            span,
            format!("{dir} is missing"),
            "run skelpy install, which puts what sky.lock.json holds in packages/",
        );
    }
    let contents = package_contents(tree, &dir, &dir)?;
    if contents.manifest.name != name {
        return fail_help(span, format!("{dir} holds {}", contents.manifest.name), format!("run skelpy add {name}"));
    }
    if contents.manifest.version != pinned.version {
        return fail_help(
            span,
            format!("{dir} is {} and sky.lock.json says {}", contents.manifest.version, pinned.version),
            format!("run skelpy add {name}"),
        );
    }
    let hash = if lock.format == 2 {
        Some(package_hash(&contents.manifest, &contents.files))
    } else {
        first_hash(tree, &dir)?
    };
    if hash.as_deref() != Some(pinned.hash.as_str()) {
        return fail_help(
            span,
            format!("{name} does not match the hash in sky.lock.json"),
            format!("a file of {dir} was changed; run skelpy add {name} to install it again"),
        );
    }
    Ok(contents)
}

// The files of a package in the order of what they import: each after what it imports, and a cycle among them refused.
struct Files<'a> {
    stems: Vec<(String, String, Vec<Item>)>,
    // `true` while a file's imports are read, so a file met again while it is open is a cycle.
    state: HashMap<String, bool>,
    order: Vec<String>,
    name: &'a str,
    front: Option<&'a str>,
    path_of: &'a dyn Fn(&str) -> String,
}

impl Files<'_> {
    fn visit(&mut self, stem: &str, chain: &[String]) -> Out<()> {
        let name = self.name;
        self.state.insert(stem.to_string(), true);
        let at = self.stems.iter().position(|(one, _, _)| one == stem).expect("a stem");
        for index in 0..self.stems[at].2.len() {
            let ItemKind::Import { module, .. } = &self.stems[at].2[index].kind else { continue };
            let target = module.clone();
            let span = self.stems[at].2[index].span.clone();
            if !self.stems.iter().any(|(one, _, _)| *one == target) {
                return fail_help(
                    &span,
                    format!("{target}.sky is not a file of {name}"),
                    "a package imports the files beside its sky.json, by their names",
                );
            }
            if Some(target.as_str()) == self.front {
                return fail(
                    &span,
                    format!("{target}.sky is the front of {name}, and its other files do not import it"),
                );
            }
            if self.state.get(&target) == Some(&true) {
                let from = chain.iter().position(|one| *one == target).unwrap_or(0);
                let mut cycle: Vec<&str> = chain[from..].iter().map(String::as_str).collect();
                cycle.push(&target);
                return fail(&span, format!("the files of {name} import each other: {}", cycle.join(" -> ")));
            }
            if let ItemKind::Import { module, .. } = &mut self.stems[at].2[index].kind {
                *module = (self.path_of)(&target);
            }
            if self.state.get(&target) != Some(&false) {
                let mut inner = chain.to_vec();
                inner.push(target.clone());
                self.visit(&target, &inner)?;
            }
        }
        self.state.insert(stem.to_string(), false);
        self.order.push(stem.to_string());
        Ok(())
    }
}

// A package declares what it gives a program. State, screens, secrets, flows, gates, and schedules are the program's.
fn check_package(items: &[Item], found: &mut Found) {
    for item in items {
        let kind = item_kind(&item.kind);
        if matches!(
            item.kind,
            ItemKind::Shared(_)
                | ItemKind::Screen(_)
                | ItemKind::Secret(_)
                | ItemKind::Flow(_)
                | ItemKind::Gate(_)
                | ItemKind::Every(_)
                | ItemKind::LogKeep(_)
        ) {
            found.err(&item.span, format!("a package cannot declare {kind}"), None);
            continue;
        }
        let old = match &item.kind {
            ItemKind::OldScreen(screen) => Some(("screen", &screen.name)),
            ItemKind::OldComponent { name, .. } => Some(("component", name)),
            _ => None,
        };
        if let Some((word, name)) = old {
            found.err(
                &item.span,
                format!(
                    "{word} {name} is written with the nodes of Skelpy, and a component of a package is a .skyview file beside its sky.json"
                ),
                Some(format!("write it as {name}.skyview, and give its look in the package's style")),
            );
            continue;
        }
        // What a file gives again is declared by another file of the package.
        let again = matches!(item.kind, ItemKind::Import { .. });
        if item.exported && !again && !EXPORTABLE.contains(&kind) {
            found.err(&item.span, format!("{kind} cannot be exported"), None);
        }
    }
}

/// The files of a package, as modules of the program that uses it. Its front is `lib.sky`, or its one file, and is the
/// module named as the package, `shop`; each other file is a module of it, `shop.rounding` for `rounding.sky`, which the
/// package's own files import as `import rounding`. They come in an order where each is after what it imports. Each
/// `.skyview` is a component the package gives, `PriceTag.skyview` used as `use shop.PriceTag`, after the modules.
///
/// # Errors
/// A mistake in the package's files, with its place.
///
/// # Panics
/// Never: each file it orders is one it read.
#[allow(clippy::too_many_lines)]
pub fn package_units(
    name: &str,
    files: &[File],
    span: &Span,
    folder: &str,
    internal: &[String],
    reading: &mut Reading,
) -> Out<Vec<Unit>> {
    let mut stems: Vec<(String, String, Vec<Item>)> = Vec::new();
    let mut found = Found::default();
    for file in files.iter().filter(|file| file.name.ends_with(".sky")) {
        let file_label = format!("{folder}/{}", file.name);
        reading.remember(&file_label, &file.text);
        let items = parse_on(&file.text, Some(&label(&file_label)), &mut found);
        check_package(&items, &mut found);
        let stem = file.name[..file.name.len() - 4].to_string();
        match stems.iter_mut().find(|(one, _, _)| *one == stem) {
            Some(slot) => *slot = (stem, file_label, items),
            None => stems.push((stem, file_label, items)),
        }
    }
    let mut views: Vec<(&File, String, Vec<Item>)> = Vec::new();
    for file in files.iter().filter(|file| file.name.ends_with(".skyview")) {
        let file_label = format!("{folder}/{}", file.name);
        reading.remember(&file_label, &file.text);
        match parse_view(&file.text, &label(&file_label)) {
            Ok(items) => views.push((file, file_label, items)),
            Err(err) => found.push(err),
        }
    }
    found.settle()?;
    let has = |stems: &[(String, String, Vec<Item>)], stem: &str| stems.iter().any(|(one, _, _)| one == stem);
    let front = front_of(files.iter().map(|file| &*file.name)).map(|front| front[..front.len() - 4].to_string());
    if front.is_none() && !stems.is_empty() {
        return fail(span, format!("{name} has several files and no lib.sky, which is the front of a package"));
    }
    let path_of = |stem: &str| if Some(stem) == front.as_deref() { name.to_string() } else { format!("{name}.{stem}") };
    for file in internal {
        let stem = &file[..file.len() - 4];
        if !has(&stems, stem) {
            return fail(span, format!("{name} says {file} is internal, and has no such file"));
        }
        if Some(stem) == front.as_deref() {
            return fail(span, format!("{file} is the front of {name}, and a program uses it, so it is not internal"));
        }
    }
    let mut walk =
        Files { stems, state: HashMap::new(), order: Vec::new(), name, front: front.as_deref(), path_of: &path_of };
    let mut sorted: Vec<String> = walk.stems.iter().map(|(stem, _, _)| stem.clone()).collect();
    sorted.sort_by(|a, b| order(a, b));
    for stem in sorted {
        if !walk.state.contains_key(&stem) {
            walk.visit(&stem, std::slice::from_ref(&stem))?;
        }
    }
    let Files { mut stems, order, .. } = walk;
    let mut units: Vec<Unit> = Vec::new();
    for stem in &order {
        let at = stems.iter().position(|(one, _, _)| one == stem).expect("a stem");
        let (_, file, items) = std::mem::take(&mut stems[at]);
        units.push(Unit {
            path: path_of(stem),
            items,
            file: Some(file),
            internal: internal.contains(&format!("{stem}.sky")),
            view: false,
            pkg: Some(name.to_string()),
        });
    }
    let stem_names: Vec<String> = order.clone();
    for (file, file_label, mut items) in views {
        for item in &mut items {
            if let ItemKind::Screen(screen) = &item.kind {
                return fail_help(
                    &item.span,
                    format!("{} is a screen, and a package gives components: a screen is a program's", screen.name),
                    "<skelpy setup> without screen",
                );
            }
            if matches!(
                item.kind,
                ItemKind::Asset { .. } | ItemKind::Sheet { .. } | ItemKind::Texts { .. } | ItemKind::Widget(_)
            ) {
                return fail_help(
                    &item.span,
                    "a view of a package takes its look from the package's style, which its sky.json names",
                    "remove it, and put its CSS in the package's style",
                );
            }
            if matches!(item.kind, ItemKind::Component(_)) {
                item.exported = true;
            }
            let span = item.span.clone();
            let ItemKind::Import { module, .. } = &mut item.kind else { continue };
            // A view of a package imports the package's files by their names, as its modules do, and its other views
            // too.
            if stem_names.contains(module) {
                *module = path_of(module);
            } else if files.iter().any(|one| one.name == format!("{module}.skyview")) {
                *module = format!("{name}.{module}");
            } else {
                return fail_help(
                    &span,
                    format!("{module} is not a file of {name}"),
                    "a package imports the files beside its sky.json, by their names",
                );
            }
        }
        let stem = &file.name[..file.name.len() - ".skyview".len()];
        units.push(Unit {
            path: format!("{name}.{stem}"),
            items,
            file: Some(file_label),
            internal: false,
            view: true,
            pkg: Some(name.to_string()),
        });
    }
    Ok(units)
}

// The files of a program: its entry, then each module it imports, read from the program's folder. `entry` is the name
// of the entry file, so that no module imports it. With `tests`, the test file beside each module, `orders.test.sky`
// beside `orders.sky`, is read as part of that module, so its tests see the module's private names.
#[allow(clippy::too_many_lines)]
fn program_units(source: &str, tree: &dyn Tree, entry: &str, tests: bool, reading: &mut Reading) -> Out<Vec<Unit>> {
    let entry_module = entry.strip_suffix(".sky").unwrap_or("").to_string();
    let mut modules = Modules {
        tree,
        tests,
        entry_module: entry_module.clone(),
        parsed: Vec::new(),
        order: Vec::new(),
        state: HashMap::new(),
        reading,
        found: Found::default(),
    };
    let items = parse_on(source, None, &mut modules.found);
    let items = modules.with_tests("", items)?;
    modules.parsed.push((String::new(), items));
    modules.visit("", &[String::new()])?;
    // Any file of a package may be used, one that its front does not import too: read by itself, it is all of them.
    if let Some(package) = package_fronted(tree, entry)? {
        for file in package_files(tree, "", &package) {
            let Some(module) = file.strip_suffix(".sky").filter(|_| file != entry) else { continue };
            if modules.state.contains_key(module) {
                continue;
            }
            if tree.read(&file).map_err(Failure::Said)?.is_none() {
                return said(format!("sky.json lists {file}, which is not there"));
            }
            modules.read(module, &Span::NONE)?;
            modules.visit(module, &[module.to_string()])?;
        }
    }
    let views = view_files(tree)?;
    // The views of the program, after the modules they import, which never import them. Views find each other by
    // owner, so a screen and the one it goes back to may each import the other.
    let mut view_units: Vec<Unit> = Vec::new();
    // The entry is named as its sky.json names it, which a built server, carrying it under another name, keeps.
    let main = if views.is_empty() { None } else { manifest_in(tree)?.and_then(|manifest| manifest.main) };
    let mut shown = Shown {
        entry: main.map_or(entry_module, |main| main[..main.len() - ".sky".len()].replace('/', ".")),
        paths: views.iter().map(|file| file[..file.len() - ".skyview".len()].replace('/', ".")).collect(),
        icons: Vec::new(),
    };
    for file in &views {
        let body = read_source(&tree.read(file).map_err(Failure::Said)?.unwrap_or_default());
        modules.reading.remember_own(file, &body);
        let read = parse_view(&body, &label(file)).map_err(Failure::Mistake);
        let Some(mut items) = modules.kept(read)? else { continue };
        for item in &mut items {
            let brought = modules.bring(item, &mut shown);
            modules.kept(brought)?;
        }
        view_units.push(Unit {
            path: file[..file.len() - ".skyview".len()].replace('/', "."),
            items,
            file: Some(file.clone()),
            internal: false,
            view: true,
            pkg: None,
        });
    }
    modules.found.settle()?;
    let mut units: Vec<Unit> = Vec::new();
    for path in &modules.order {
        let at = modules.parsed.iter().position(|(one, _)| one == path).expect("a module read");
        let items = std::mem::take(&mut modules.parsed[at].1);
        units.push(Unit { path: path.clone(), items, ..Unit::default() });
    }
    units.extend(shown.icons);
    units.extend(view_units);
    Ok(units)
}

// What the views of a program bring: the entry's name, as they import it, the views and the icons there are, and the
// icons read.
struct Shown {
    entry: String,
    paths: Vec<String>,
    icons: Vec<Unit>,
}

struct Modules<'a> {
    tree: &'a dyn Tree,
    tests: bool,
    entry_module: String,
    parsed: Vec<(String, Vec<Item>)>,
    order: Vec<String>,
    // `true` while a module's imports are read, so a module met again while it is open is a cycle.
    state: HashMap<String, bool>,
    reading: &'a mut Reading,
    // The mistakes of every file, which are told together.
    found: Found,
}

impl Modules<'_> {
    // What was read, or nothing when a mistake of the program stopped it, which is told with the others. A failure that
    // is no mistake ends the reading.
    fn kept<T>(&mut self, read: Out<T>) -> Out<Option<T>> {
        match read {
            Ok(read) => Ok(Some(read)),
            Err(Failure::Mistake(err)) => {
                self.found.push(err);
                Ok(None)
            }
            Err(failure) => Err(failure),
        }
    }

    // What an item of a view's setup brings from the program's folder: texts, a file, an icon, or a module, read with
    // what it imports.
    fn bring(&mut self, item: &mut Item, shown: &mut Shown) -> Out<()> {
        let tree = self.tree;
        let span = item.span.clone();
        let mut asset = |path: &str, role: &str| -> Out<Option<String>> {
            let found = asset_address(tree, path, &span, role)?;
            self.reading.assets.push((found.clone(), path.to_string()));
            Ok(Some(found))
        };
        let (module, as_, names) = match &mut item.kind {
            ItemKind::Texts { paths, read } => {
                *read = Some(read_texts(tree, paths, &span, self.reading)?);
                return Ok(());
            }
            ItemKind::Asset { path, address, .. } => {
                *address = asset(path, "file")?;
                return Ok(());
            }
            ItemKind::Sheet { role, path, address } => {
                *address = asset(path, if *role == SheetRole::Style { "style" } else { "font" })?;
                return Ok(());
            }
            ItemKind::Widget(widget) => {
                widget.address = asset(&widget.path, "file")?;
                return Ok(());
            }
            ItemKind::Import { module, as_, names, .. } => (module, as_, names),
            _ => return Ok(()),
        };
        // A view imports the program's entry as it imports any module, by its name, which is the module "".
        if *module == shown.entry && !shown.entry.is_empty() {
            if names.is_none() && as_.is_none() {
                *as_ = Some(shown.entry.rsplit('.').next().unwrap_or(&shown.entry).to_string());
            }
            module.clear();
        }
        if shown.paths.contains(module) || self.state.get(module.as_str()) == Some(&false) {
            return Ok(());
        }
        // An icon is an `.svg` of the program, imported by its file as a view is.
        let svg = format!("{}.svg", module.replace('.', "/"));
        let (dir, name) = svg.rsplit_once('/').unwrap_or(("", &svg));
        let last = module.rsplit('.').next().unwrap_or(module);
        if last.starts_with(|c: char| c.is_ascii_uppercase()) && tree.list(dir).iter().any(|one| one == name) {
            let text = tree.read(&svg).map_err(Failure::Said)?.unwrap_or_default();
            self.reading.remember_own(&svg, &read_source(&text));
            shown.paths.push(module.clone());
            shown.icons.push(Unit {
                path: module.clone(),
                items: vec![parse_icon(&text, &label(&svg))?],
                file: Some(svg),
                internal: false,
                view: true,
                pkg: None,
            });
            return Ok(());
        }
        self.read(module, &span)?;
        self.visit(module, std::slice::from_ref(module))
    }

    fn with_tests(&mut self, path: &str, items: Vec<Item>) -> Out<Vec<Item>> {
        let base = if path.is_empty() { self.entry_module.clone() } else { path.replace('.', "/") };
        if !self.tests || base.is_empty() {
            return Ok(items);
        }
        let file = format!("{base}.test.sky");
        let Some(text) = self.tree.read(&file).map_err(Failure::Said)? else { return Ok(items) };
        let body = read_source(&text);
        self.reading.remember_own(&file, &body);
        let added = parse_on(&body, Some(&label(&file)), &mut self.found);
        for item in &added {
            if !matches!(item.kind, ItemKind::Test(_) | ItemKind::Pure(_)) && !item.kind.brings() {
                let kind = item_kind(&item.kind);
                let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
                self.found.err(
                    &item.span,
                    format!(
                        "a test file holds tests, benches, the pures they use, and imports, and not {article} {kind}"
                    ),
                    Some(format!("declare it in {base}.sky")),
                );
            }
        }
        // A test file reads on its own, so it may bring what its module brings: the same import, or the same use, is one.
        let brought: Vec<ItemKind> =
            items.iter().filter(|item| item.kind.brings()).map(|item| item.kind.clone()).collect();
        let mut out = items;
        out.extend(added.into_iter().filter(|item| !item.kind.brings() || !brought.contains(&item.kind)));
        Ok(out)
    }

    fn read(&mut self, path: &str, span: &Span) -> Out<()> {
        if self.parsed.iter().any(|(one, _)| one == path) {
            return Ok(());
        }
        let segments: Vec<&str> = path.split('.').collect();
        let file = format!("{}.sky", segments.join("/"));
        if path == self.entry_module {
            return fail(span, format!("{file} is the program's entry, and a module does not import it"));
        }
        for segment in &segments {
            if is_device(segment) {
                return fail(span, format!("{segment} is a device on Windows, and not a module name"));
            }
        }
        // The name must be the file's name exactly, so a program reads the same files on every system.
        let folder = segments[..segments.len() - 1].join("/");
        let present = self.tree.list(&folder);
        let last = segments[segments.len() - 1];
        let text = if present.iter().any(|one| *one == format!("{last}.sky")) {
            self.tree.read(&file).map_err(Failure::Said)?
        } else {
            None
        };
        let Some(text) = text else {
            if present.iter().any(|one| *one == format!("{last}.skyview")) {
                return fail_help(
                    span,
                    format!(
                        "{}.skyview is a view, and a module does not import one: the data does not depend on how it is shown",
                        segments.join("/")
                    ),
                    "import the module from the view",
                );
            }
            let near = present.iter().find(|one| one.to_lowercase() == format!("{last}.sky"));
            return match near {
                Some(near) => {
                    let at = if folder.is_empty() { String::new() } else { format!("{folder}/") };
                    fail_help(
                        span,
                        format!("{file} is written {at}{near} in the folder"),
                        "a module's file is named in lower case, as its import",
                    )
                }
                None => fail(span, format!("{file} is not in the program's folder")),
            };
        };
        let body = read_source(&text);
        self.reading.remember_own(&file, &body);
        let items = parse_on(&body, Some(&label(&file)), &mut self.found);
        let items = self.with_tests(path, items)?;
        self.parsed.push((path.to_string(), items));
        Ok(())
    }

    // Depth first, so each module comes after what it imports, and a module met again while it is open is a cycle.
    fn visit(&mut self, path: &str, chain: &[String]) -> Out<()> {
        self.state.insert(path.to_string(), true);
        let at = self.parsed.iter().position(|(one, _)| one == path).expect("a module read");
        let imports: Vec<(String, Span)> = self.parsed[at]
            .1
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Import { module, .. } => Some((module.clone(), item.span.clone())),
                _ => None,
            })
            .collect();
        for (module, span) in imports {
            let imported = self.import(path, &module, &span, chain);
            self.kept(imported)?;
        }
        self.state.insert(path.to_string(), false);
        self.order.push(path.to_string());
        Ok(())
    }

    // A module that the module at `path` imports, read with what it imports.
    fn import(&mut self, path: &str, module: &str, span: &Span, chain: &[String]) -> Out<()> {
        let own = if path.is_empty() { self.entry_module.as_str() } else { path };
        if module == own {
            let tests = span.file().is_some_and(|file| file.ends_with(".test.sky"));
            let of = if tests { format!("part of {module}") } else { format!("{module} itself") };
            let reason = format!("this file is {of}, and has its names without an import");
            return fail_help(span, reason, "remove the import");
        }
        let parts: Vec<&str> = module.split('.').collect();
        if let Some(internal) = parts.iter().position(|part| *part == "internal") {
            let owner = parts[..internal].join(".");
            let inside = owner.is_empty() || path == owner || path.starts_with(&format!("{owner}."));
            if !inside {
                return fail_help(
                    span,
                    format!("{module} is internal to {}", owner.replace('.', "/")),
                    "a module under internal/ is imported only from its folder",
                );
            }
        }
        match self.state.get(module) {
            Some(true) => {
                let from = chain.iter().position(|one| one == module).unwrap_or(0);
                let cycle: Vec<&str> = chain[from..]
                    .iter()
                    .map(String::as_str)
                    .chain([module])
                    .map(|name| if name.is_empty() { "the program" } else { name })
                    .collect();
                return fail_help(
                    span,
                    format!("the modules import each other: {}", cycle.join(" -> ")),
                    "move what they share into a module that both import, or join them",
                );
            }
            Some(false) => return Ok(()),
            None => {}
        }
        self.read(module, span)?;
        let mut inner = chain.to_vec();
        inner.push(module.to_string());
        self.visit(module, &inner)
    }
}

// Whether a path names something outside the program's folder: an address, a path from the top of a disk, a path with
// `\`, or one with an empty part, `.`, or `..`.
fn outside_path(path: &str) -> bool {
    let scheme = path.find(':').is_some_and(|at| {
        let head = &path[..at];
        head.starts_with(|c: char| c.is_ascii_alphabetic())
            && head.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    scheme
        || path.starts_with('/')
        || path.contains('\\')
        || path.split('/').any(|part| part.is_empty() || part == "." || part == "..")
}

// The texts of each language a view reads: each file a map of keys to texts, named by its language, `it.json`, with
// every key in every file, and each key with the same holes in every language. The first file is the language of a
// window whose own is none of them, and says the order of a key's holes, which `t.key(...)` gives in that order.
#[allow(clippy::too_many_lines)]
fn read_texts(tree: &dyn Tree, paths: &[String], span: &Span, reading: &mut Reading) -> Out<TextsRead> {
    let mut languages: Vec<Language> = Vec::new();
    for path in paths {
        if outside_path(path) {
            return fail_help(
                span,
                format!("{path} is not a path in the program's folder"),
                "a path from the program's folder, written with /: i18n/en.json",
            );
        }
        let language =
            path.rsplit('/').next().and_then(|name| name.strip_suffix(".json")).filter(|name| !name.is_empty());
        let Some(language) = language.filter(|language| is_language(language)) else {
            return fail_help(span, format!("{path} is not named by its language"), "it.json, en.json, pt-BR.json");
        };
        if languages.iter().any(|one| one.name == language.to_lowercase()) {
            return fail(span, format!("{language} is given twice"));
        }
        let text = match tree.read(path) {
            Err(why) => return fail(span, why),
            Ok(None) => return fail(span, format!("{path} is not in the program's folder")),
            Ok(Some(text)) => text,
        };
        reading.remember_own(path, &text);
        let data = match parse_json(&text) {
            Ok(data) => data,
            Err(why) => return fail(span, format!("{path} is {why}")),
        };
        let Json::Object(entries) = data else {
            return fail_help(
                span,
                format!("{path} is not a map of keys to texts"),
                "{ \"tables_booked\": \"{count} tables booked\" }",
            );
        };
        let mut texts = Vec::new();
        for (key, value) in entries {
            if !is_key(&key) {
                return fail_help(
                    span,
                    format!("{key} in {path} is not a key a view reads as t.{key}"),
                    "a key is written in lower case, with _: tables_booked",
                );
            }
            let written = match value {
                Json::Text(text) => Written { by: None, forms: vec![("other".into(), text)] },
                Json::Object(forms) => counted(forms, &key, language, path, span)?,
                _ => return fail(span, format!("{key} in {path} is not a text")),
            };
            texts.push((key, written));
        }
        languages.push(Language { name: language.to_lowercase(), path: path.clone(), texts });
    }
    let Language { path: first_path, texts: first_texts, .. } = &languages[0];
    let mut holes: Vec<(String, Vec<String>)> = Vec::new();
    for (key, text) in first_texts {
        holes.push((key.clone(), text.holes(key, first_path, span)?));
    }
    for Language { path: other_path, texts: other_texts, .. } in &languages[1..] {
        let has = |texts: &[(String, Written)], key: &str| texts.iter().any(|(one, _)| one == key);
        for (key, _) in first_texts {
            if !has(other_texts, key) {
                return fail(span, format!("{key} is in {first_path} and not in {other_path}"));
            }
        }
        for (key, _) in other_texts {
            if !has(first_texts, key) {
                return fail(span, format!("{key} is in {other_path} and not in {first_path}"));
            }
        }
        for (key, text) in other_texts {
            let mine = text.holes(key, other_path, span)?;
            let theirs = &holes.iter().find(|(one, _)| one == key).expect("a key of the first").1;
            let missing = theirs
                .iter()
                .find(|hole| !mine.contains(hole))
                .or_else(|| mine.iter().find(|hole| !theirs.contains(hole)));
            if let Some(missing) = missing {
                let (has_it, lacks) =
                    if theirs.contains(missing) { (first_path, other_path) } else { (other_path, first_path) };
                return fail(span, format!("{key} has the hole {{{missing}}} in {has_it} and not in {lacks}"));
            }
        }
    }
    let mut table = Vec::new();
    for Language { name: language, texts, .. } in &languages {
        let mut parts = Vec::new();
        for (key, text) in texts {
            let order = &holes.iter().find(|(one, _)| one == key).expect("a key").1;
            let place = |hole: &str| order.iter().position(|one| one == hole);
            let pieces = |text: &str| {
                split_holes(text)
                    .into_iter()
                    .filter(|(piece, _)| !piece.is_empty())
                    .map(|(piece, hole)| {
                        if hole {
                            TextPart::Arg(place(&piece[1..piece.len() - 1]).unwrap_or(usize::MAX))
                        } else {
                            TextPart::Lit(piece.to_string())
                        }
                    })
                    .collect()
            };
            let forms = text.forms.iter().map(|(form, text)| (form.clone(), pieces(text))).collect();
            parts.push((key.clone(), TextForms { by: text.by.as_deref().and_then(place), forms }));
        }
        table.push((language.clone(), parts));
    }
    Ok(TextsRead { set: paths.join("+"), holes, table })
}

// The texts of one language: its name, the file that holds them, and each key's text in the order the file gives them.
struct Language {
    name: String,
    path: String,
    texts: Vec<(String, Written)>,
}

// A text as a file writes it: one, or one for each form a number is counted in, with the hole whose number chooses.
struct Written {
    by: Option<String>,
    forms: Vec<(String, String)>,
}

impl Written {
    // The holes of every form, each once, in the order `other` writes them and then the rest do; the one that chooses is
    // one of them, also when no form shows it.
    fn holes(&self, key: &str, path: &str, span: &Span) -> Out<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        let (last, rest): (Vec<_>, Vec<_>) = self.forms.iter().partition(|(form, _)| form == "other");
        for (_, text) in last.into_iter().chain(rest) {
            for hole in holes_of(text, key, path, span)? {
                if !out.contains(&hole) {
                    out.push(hole);
                }
            }
        }
        out.extend(self.by.iter().filter(|by| !out.contains(by)).cloned().collect::<Vec<_>>());
        Ok(out)
    }
}

// A text written for each form a number is counted in, `{ "by": "count", "one": "{count} table", "other": "{count}
// tables" }`: the forms of its language, each that its whole numbers are counted in, and no other.
fn counted(given: Vec<(String, Json)>, key: &str, language: &str, path: &str, span: &Span) -> Out<Written> {
    let (needed, allowed) = plural::forms(language);
    let example = || {
        let forms: Vec<String> = needed.iter().map(|form| format!("\"{form}\": \"...\"")).collect();
        format!("{{ \"by\": \"count\", {} }}", forms.join(", "))
    };
    let (mut by, mut forms) = (None, Vec::new());
    for (name, value) in given {
        let Json::Text(text) = value else {
            return fail_help(span, format!("{name} of {key} in {path} is not a text"), example());
        };
        if name == "by" {
            by = Some(text);
        } else if allowed.contains(&name.as_str()) {
            forms.push((name, text));
        } else {
            return fail_help(span, format!("{name} of {key} in {path} is no form {language} counts in"), example());
        }
    }
    if let Some(missing) = needed.iter().find(|form| !forms.iter().any(|(one, _)| one == **form)) {
        return fail_help(span, format!("{key} in {path} has no {missing}, a form {language} counts in"), example());
    }
    if by.as_deref().is_none_or(|by| !is_key(by)) {
        return fail_help(span, format!("{key} in {path} does not say by which hole it is counted"), example());
    }
    Ok(Written { by, forms })
}

// A key of the texts, as a view reads it: `[a-z_][a-z0-9_]*`.
fn is_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

// A text cut at its holes, `{name}`: each piece, and whether it is a hole, text between them included when it is empty.
fn split_holes(text: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while let Some(open) = text[at..].find('{').map(|found| at + found) {
        let hole =
            text[open + 1..].find('}').map(|close| open + 1 + close).filter(|close| is_key(&text[open + 1..*close]));
        match hole {
            Some(close) => {
                out.push((&text[start..open], false));
                out.push((&text[open..=close], true));
                start = close + 1;
                at = start;
            }
            None => at = open + 1,
        }
    }
    out.push((&text[start..], false));
    out
}

// The holes of a text of a language, each once, in the order it writes them. A brace is a hole's, and nothing else.
fn holes_of(text: &str, key: &str, path: &str, span: &Span) -> Out<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for (piece, hole) in split_holes(text) {
        if hole {
            let name = piece[1..piece.len() - 1].to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        } else if piece.contains(['{', '}']) {
            return fail_help(
                span,
                format!("{key} in {path} has a brace that is not a hole"),
                "a hole is {name}, in lower case",
            );
        }
    }
    Ok(out)
}

// The address a file a view imports is served at: its name, a hash of its bytes, and its extension,
// `/assets/logo.3f2a9c0b1d4e.svg`, so a browser keeps it until it changes. The path is the program's own, and the file
// is of the kind its import says.
fn asset_address(tree: &dyn Tree, path: &str, span: &Span, role: &str) -> Out<String> {
    if outside_path(path) {
        return fail_help(
            span,
            format!("{path} is not a path in the program's folder"),
            "a path from the program's folder, written with /: img/logo.svg",
        );
    }
    let ext = path
        .rfind('.')
        .map(|at| &path[at..])
        .filter(|ext| ext.len() > 1 && ext[1..].bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("");
    let lower = ext.to_lowercase();
    if role == "style" && lower != ".css" {
        return fail(span, format!("style takes a .css file, and {path} is not one"));
    }
    if role == "font" && ![".woff2", ".woff", ".ttf", ".otf"].contains(&lower.as_str()) {
        return fail(span, format!("font takes a .woff2, .woff, .ttf, or .otf file, and {path} is not one"));
    }
    if role == "file" && [".sky", ".skyview"].contains(&lower.as_str()) {
        return fail(span, format!("{path} is the program's code, and not a file a page shows"));
    }
    let bytes = match tree.bytes(path) {
        Err(why) => return fail(span, why),
        Ok(None) => return fail(span, format!("{path} is not in the program's folder")),
        Ok(Some(bytes)) => bytes,
    };
    if bytes.len() as u64 > ASSET_BYTES {
        return fail(span, format!("{path} is larger than {ASSET_BYTES} bytes"));
    }
    let name = &path[path.rfind('/').map_or(0, |at| at + 1)..path.len() - ext.len()];
    let mut stem = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            stem.push(c);
        } else {
            // JavaScript reads a letter beyond the first plane as two units, each of which becomes a `-`.
            stem.extend(std::iter::repeat_n('-', c.len_utf16()));
        }
    }
    if stem.is_empty() {
        stem = "file".into();
    }
    Ok(format!("/assets/{stem}.{}{lower}", &sha256_hex(&bytes)[..12]))
}

/// The files of a program's folder whose names end with `ending`, in the order of their paths: every one under it but in
/// a folder of packages, of what a build wrote, of another program (one with a `sky.json` of its own), or one whose name
/// starts with a dot.
#[must_use]
pub fn files_of(tree: &dyn Tree, ending: &str) -> Vec<String> {
    fn walk(tree: &dyn Tree, dir: &str, ending: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut names = tree.list(dir);
        names.sort_by(|a, b| order(a, b));
        for name in names {
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            if name.ends_with(ending) {
                out.push(path);
            } else if !name.contains('.')
                && (!dir.is_empty() || !["packages", "dist", "node_modules"].contains(&name.as_str()))
            {
                // A name without a dot that lists something is a folder; a name that starts with a dot has one.
                let inner = tree.list(&path);
                if !inner.is_empty() && !inner.iter().any(|one| one == "sky.json") {
                    out.extend(walk(tree, &path, ending));
                }
            }
        }
        out
    }
    walk(tree, "", ending)
}

// The views of a program. A program with views is a folder with a `sky.json`. A folder of programs of one file each, as
// `examples/` is, has none, since a view there would be every program's.
fn view_files(tree: &dyn Tree) -> Out<Vec<String>> {
    let top = tree.list("");
    if !top.iter().any(|name| name == "sky.json") {
        if let Some(loose) = top.iter().find(|name| name.ends_with(".skyview")) {
            return fail_help(
                &Span::at(1, 1, Some(&label(loose))),
                format!("{loose} is a view of no program: a program with views is a folder with a sky.json"),
                "a sky.json beside it, with \"name\", \"version\", and \"main\": \"app.sky\"",
            );
        }
        return Ok(Vec::new());
    }
    Ok(files_of(tree, ".skyview"))
}

/// The oldest skelpy a program says it needs, against this one. A program that needs a newer one stops here, before
/// anything of it is read as this version would read it.
fn check_skelpy_version(tree: &dyn Tree) -> Out<()> {
    let Some(needed) = manifest_in(tree)?.and_then(|manifest| manifest.skelpy) else { return Ok(()) };
    let needed = needed.strip_prefix(">=").unwrap_or(&needed).to_string();
    let running = env!("CARGO_PKG_VERSION");
    let parts = |text: &str| -> Vec<u64> { text.split('.').map(|part| part.parse().unwrap_or(0)).collect() };
    let (a, b) = (parts(&needed), parts(running));
    for i in 0..3 {
        if a[i] > b[i] {
            return said(format!("this program needs skelpy {needed} or later (sky.json), and this is {running}"));
        }
        if a[i] < b[i] {
            return Ok(());
        }
    }
    Ok(())
}

// A test's `database shop from "shop.sql"` reads its file beside the test's own file, once, when the program loads, so
// the statements a test runs are those of the files the program was checked with.
fn read_test_databases(units: &mut [Unit], tree: &dyn Tree, entry: &str) -> Out<()> {
    for unit in units {
        let unit_file = unit.file.clone();
        for item in &mut unit.items {
            let ItemKind::Test(test) = &mut item.kind else { continue };
            let own =
                item.span.file().map(str::to_string).or_else(|| unit_file.clone()).unwrap_or_else(|| entry.to_string());
            let mut found = Ok(());
            each_stmt_mut(&mut test.body, &mut |stmt| {
                if found.is_err() {
                    return;
                }
                let span = stmt.span.clone();
                let StmtKind::Database { file: Some(file), sql, .. } = &mut stmt.kind else { return };
                let path = match own.rfind('/') {
                    Some(cut) => format!("{}/{file}", &own[..cut]),
                    None => file.clone(),
                };
                if file.starts_with('/') || file.split('/').any(|part| part == "..") {
                    found = fail(&span, format!("{file} is a path of the program's folder, beside the test's file"));
                    return;
                }
                match tree.read(&path) {
                    Err(why) => found = said(why),
                    Ok(None) => {
                        found = fail_help(
                            &span,
                            format!("{path} is not there"),
                            format!("write the statements that make the database in {path}"),
                        );
                    }
                    Ok(Some(statements)) => *sql = Some(statements),
                }
            });
            found?;
        }
    }
    Ok(())
}
