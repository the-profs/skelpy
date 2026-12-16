import { createHash, randomBytes } from "crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from "fs";
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from "path";
import { compile } from "../check/compile.ts";
import { linkModules, type Unit } from "../check/modules.ts";
import type { Program } from "../check/program.ts";
import { eachStmt } from "../check/walk.ts";
import { fail, type Span } from "../errors/errors.ts";
import { rememberSource } from "../errors/render.ts";
import { replaceFile } from "../log/disk.ts";
import { parseIcon, parseView } from "../syntax/view.ts";
import { showParam, showType } from "../syntax/show.ts";
import { EXPORTABLE, parse, type Item, type Stmt } from "../syntax/parser.ts";
import { readSource } from "../syntax/source.ts";
import skelpyManifest from "../../package.json";

const runningVersion: string = skelpyManifest.version;

export type Manifest = {
  name: string;
  version: string;
  // A version, as `skelpy add` writes it, or `{ "path": "../common" }`: a package read in place from a folder.
  require?: Record<string, string | { path: string }>;
  files?: string[];
  style?: string;
  // The package's own modules, which its files import and a program does not `use`. A package's files are beside its
  // manifest and never in a folder, so what a program keeps under `internal/` a package names here.
  internal?: string[];
  // A program's: its entry file, and the oldest skelpy that runs it, `>=0.4.0`.
  main?: string;
  skelpy?: string;
  // A program's: what its manufacturer says of it for its security report, which the program cannot know
  // (docs/design/security.md).
  security?: Security;
};

// Each a text the report copies, and none checked against the world: who makes the program, what it is for, where a
// vulnerability is reported, the policy for disclosing one, the last day security updates are given, and the
// standards applied.
export type Security = { manufacturer?: string; purpose?: string; contact?: string; disclosure?: string; support?: string; standards?: string[] };
const SECURITY_TEXTS = ["manufacturer", "purpose", "contact", "disclosure", "support"] as const;

// The lock says, for each package a program uses, the version it was installed at and the hash of what was
// installed. A version that is in the lock is a promise: the same version with other files is refused.
export type Lock = {
  format: 2;
  packages: Record<string, { version: string; hash: string; path: string }>;
};

// What a package says about itself is read as a name of a file or a folder, so it is checked before it is used as one.
// A package is named in lower case, in segments joined by dots: `shop.price`. Lower case, because `Shop` and
// `shop` are one folder on macOS and Windows; and the first segment is not a name that Windows keeps for a device.
const PACKAGE = /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$/;
const DEVICE = /^(con|prn|aux|nul|com[0-9]|lpt[0-9])$/;
const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}$/;
const HASH = /^[0-9a-f]{64}$/;
// The most a package may hold, from a folder or from the network.
const FILES_MAX = 64;
const FILE_BYTES = 1 << 20;
// The files of a package that hold code: its modules and its components.
const CODE = [".sky", ".skyview"];

// The largest file a view imports: a picture, a font, or a stylesheet.
export const ASSET_BYTES = 8 << 20;
const MANIFEST_BYTES = 64 << 10;
const MANIFEST_KEYS = new Set(["name", "version", "require", "files", "style", "internal"]);

// The version a requirement names; one required by its path has none.
function versionOf(entry: string | { path: string } | undefined): string | null {
  return typeof entry === "string" ? entry : null;
}

export function packageNameError(name: unknown): string | null {
  if (typeof name !== "string" || name.length > 64 || !PACKAGE.test(name)) {
    return `${JSON.stringify(name)} is not a package name: lower-case letters, digits and _ in segments joined by dots, as in shop.price`;
  }
  if (DEVICE.test(name.split(".")[0]!)) return `${name} is not a package name: ${name.split(".")[0]} is a device on Windows`;
  return null;
}

function exportsSomething(dir: string): boolean {
  return readdirSync(dir).some((name) => name.endsWith(".sky") && statSync(join(dir, name)).isFile() && /^export\s/m.test(readFileSync(join(dir, name), "utf8")));
}

function isPackageManifest(manifest: Manifest): boolean {
  try {
    checkManifest(manifest, false);
    return true;
  } catch {
    return false;
  }
}

// A file of a package is a `.sky` or a `.skyview` file beside its manifest, or its one `.css` file. It is not a path,
// and not a name that Windows keeps for a device, such as `con.sky`.
export function packageFileError(name: unknown, ends: string | string[]): string | null {
  const endings = typeof ends === "string" ? [ends] : ends;
  if (typeof name !== "string" || name === "" || name.length > 128 || name !== basename(name) || name.includes("\\") || name.startsWith(".") || !endings.some((end) => name.endsWith(end)) || name.includes("\0")) {
    return `${JSON.stringify(name)} is not a file of a package: a name that ends in ${endings.join(" or ")} and is not a path`;
  }
  if (DEVICE.test(name.split(".")[0]!.toLowerCase())) return `${name} is not a file of a package: ${name.split(".")[0]} is a device on Windows`;
  return null;
}

// A manifest, from a folder or from the network, is checked whole before any of it is used. A program's
// manifest lists the packages it requires, which `skelpy add` writes, by version or by path; a package's lists the
// packages it uses, by version only, which the program's lock holds beside its own.
export function checkManifest(value: unknown, app = false): Manifest {
  const bad = (why: string): never => {
    throw new Error(`sky.json: ${why}`);
  };
  if (typeof value !== "object" || value === null || Array.isArray(value)) return bad("it is not an object");
  const m = value as Record<string, unknown>;
  // A program is named by its folder, which may be any name. A package is named so that it can be used.
  if (app) {
    if (typeof m.name !== "string") bad("name is not text");
  } else {
    const name = packageNameError(m.name);
    if (name) bad(name);
    for (const key of Object.keys(m)) if (!MANIFEST_KEYS.has(key)) bad(`${key} is not a field of a package manifest`);
  }
  if (typeof m.version !== "string" || !VERSION.test(m.version)) bad(`version ${JSON.stringify(m.version)} is not major.minor.patch`);
  if (m.require !== undefined) {
    if (typeof m.require !== "object" || m.require === null || Array.isArray(m.require)) bad("require is not an object");
    for (const [dependency, version] of Object.entries(m.require as Record<string, unknown>)) {
      const wrong = packageNameError(dependency);
      if (wrong) bad(wrong);
      if (app && typeof version === "object" && version !== null && !Array.isArray(version)) {
        const path = (version as Record<string, unknown>).path;
        const keys = Object.keys(version);
        if (keys.length !== 1 || typeof path !== "string" || path === "" || isAbsolute(path) || /^[A-Za-z]:/.test(path) || path.includes("\\")) {
          bad(`${dependency} is required as ${JSON.stringify(version)}, which is not { "path": "../folder" }, a folder from the program's, written with /`);
        }
        continue;
      }
      if (typeof version !== "string" || !VERSION.test(version)) bad(`${dependency} is required at ${JSON.stringify(version)}, which is not major.minor.patch`);
    }
  }
  if (m.files !== undefined) {
    if (!Array.isArray(m.files) || m.files.length === 0 || m.files.length > FILES_MAX) bad(`files is not a list of 1 to ${FILES_MAX} names`);
    const seen = new Set<string>();
    for (const file of m.files as unknown[]) {
      const wrong = packageFileError(file, CODE);
      if (wrong) bad(wrong);
      // Two names that differ only in case are one file on macOS and Windows.
      if (seen.has((file as string).toLowerCase())) bad(`${file} is listed twice, in some case`);
      seen.add((file as string).toLowerCase());
    }
  }
  if (m.style !== undefined) {
    const wrong = packageFileError(m.style, ".css");
    if (wrong) bad(wrong);
  }
  if (m.internal !== undefined) {
    if (!Array.isArray(m.internal) || m.internal.length > FILES_MAX) bad(`internal is not a list of at most ${FILES_MAX} names`);
    for (const file of m.internal as unknown[]) {
      const wrong = packageFileError(file, ".sky");
      if (wrong) bad(wrong);
      if (file === "lib.sky") bad("lib.sky is the front of the package, and a program uses it, so it is not internal");
      if (Array.isArray(m.files) && !(m.files as unknown[]).includes(file)) bad(`${file} is internal and not one of the files`);
    }
  }
  if (app && m.main !== undefined) {
    const main = m.main;
    if (typeof main !== "string" || !main.endsWith(".sky") || main.includes("\\") || main.split("/").some((part) => part === "" || part === "." || part === "..") || isAbsolute(main)) {
      bad(`main ${JSON.stringify(main)} is not the path of a .sky file inside the program's folder`);
    }
  }
  if (app && m.skelpy !== undefined && (typeof m.skelpy !== "string" || !/^(>=)?\d{1,6}\.\d{1,6}\.\d{1,6}$/.test(m.skelpy))) {
    bad(`skelpy ${JSON.stringify(m.skelpy)} is not a version, as >=0.4.0`);
  }
  if (app && m.security !== undefined) {
    const said = m.security;
    if (typeof said !== "object" || said === null || Array.isArray(said)) bad("security is not an object");
    const fields = said as Record<string, unknown>;
    for (const key of Object.keys(fields)) {
      if (key === "standards") {
        if (!Array.isArray(fields.standards) || fields.standards.some((one) => typeof one !== "string" || one === "")) bad("security.standards is not a list of texts");
      } else if (!(SECURITY_TEXTS as readonly string[]).includes(key)) bad(`security.${key} is not one of ${[...SECURITY_TEXTS, "standards"].join(", ")}`);
      else if (typeof fields[key] !== "string" || fields[key] === "") bad(`security.${key} is not a text`);
    }
    if (typeof fields.support === "string" && !/^\d{4}-\d{2}-\d{2}$/.test(fields.support)) bad(`security.support ${JSON.stringify(fields.support)} is not a day, as 2031-12-31`);
  }
  return m as unknown as Manifest;
}

// A lock is read as strictly as a manifest. One written before the hash covered the manifest has no `format`.
export function checkLock(value: unknown): Lock | (Omit<Lock, "format"> & { format: 1 }) {
  const bad = (why: string): never => {
    throw new Error(`sky.lock.json: ${why}`);
  };
  if (typeof value !== "object" || value === null || Array.isArray(value)) return bad("it is not an object");
  const l = value as Record<string, unknown>;
  if (l.format !== undefined && l.format !== 2) bad(`format ${JSON.stringify(l.format)} is not one this version reads`);
  if (typeof l.packages !== "object" || l.packages === null || Array.isArray(l.packages)) bad("packages is not an object");
  for (const [name, entry] of Object.entries(l.packages as Record<string, unknown>)) {
    const wrong = packageNameError(name);
    if (wrong) bad(wrong);
    const e = entry as Record<string, unknown> | null;
    if (typeof e !== "object" || e === null) bad(`${name} is not an object`);
    if (typeof e!.version !== "string" || !VERSION.test(e!.version)) bad(`${name} has no major.minor.patch version`);
    if (typeof e!.hash !== "string" || !HASH.test(e!.hash)) bad(`${name} has no hash`);
    if (typeof e!.path !== "string" || e!.path.length > 2048) bad(`${name} has no path`);
  }
  return { format: l.format === 2 ? 2 : 1, packages: l.packages as Lock["packages"] };
}

export type ExportSig = { kind: string; name: string; signature: string };

const STUB = `export pure hello() -> Text {
  "hello"
}
`;

export function createPackage(parent: string, name: string) {
  const wrong = packageNameError(name);
  if (wrong) throw new Error(wrong);
  const dir = join(parent, name);
  if (existsSync(dir) && (!statSync(dir).isDirectory() || readdirSync(dir).length > 0)) throw new Error(`${name} already exists here, and a new package is made in an empty folder`);
  mkdirSync(dir, { recursive: true });
  writeJson(join(dir, "sky.json"), { name, version: "0.1.0" } satisfies Manifest);
  writeFileSync(join(dir, "lib.sky"), STUB);
  return dir;
}

// The files a program is made of, read from a folder or from what a built server carries. A path is relative to
// the folder of the program and uses `/`.
// `at` gives the tree of a folder beside, `../common`, which a program's files on disk can reach and what a built
// server carries cannot: it carries those files under `packages/` instead.
// `bytes` reads a file as it is, for a picture or a font a view imports; a tree without it holds only texts.
export type Tree = { read(path: string): string | null; list(dir: string): string[]; at?(relative: string): Tree; bytes?(path: string): Uint8Array | null };

export function diskTree(root: string): Tree {
  return {
    at: (relative) => diskTree(resolve(root, ...relative.split("/"))),
    read: (path) => {
      const full = join(root, ...path.split("/"));
      if (!existsSync(full) || !statSync(full).isFile()) return null;
      if (statSync(full).size > FILE_BYTES) throw new Error(`${path} is larger than ${FILE_BYTES} bytes`);
      return readFileSync(full, "utf8");
    },
    list: (dir) => {
      const full = join(root, ...dir.split("/"));
      return existsSync(full) && statSync(full).isDirectory() ? readdirSync(full) : [];
    },
    bytes: (path) => {
      const full = join(root, ...path.split("/"));
      if (!existsSync(full) || !statSync(full).isFile()) return null;
      if (statSync(full).size > ASSET_BYTES) throw new Error(`${path} is larger than ${ASSET_BYTES} bytes`);
      return new Uint8Array(readFileSync(full));
    },
  };
}

// The files of a program in memory: its texts, and the files of its views as bytes.
export function mapTree(files: Map<string, string>, blobs: Map<string, Uint8Array> = new Map()): Tree {
  return {
    read: (path) => files.get(path) ?? null,
    bytes: (path) => blobs.get(path) ?? (files.has(path) ? new TextEncoder().encode(files.get(path)!) : null),
    list: (dir) => {
      const prefix = dir ? `${dir}/` : "";
      const names = new Set<string>();
      for (const path of [...files.keys(), ...blobs.keys()]) {
        if (!path.startsWith(prefix)) continue;
        // A file of the folder, or the first part of the path of a folder in it.
        names.add(path.slice(prefix.length).split("/")[0]!);
      }
      return [...names];
    },
  };
}

type File = { name: string; text: string };
type Contents = { manifest: Manifest; files: File[] };

// A package as its folder holds it: the manifest, the `.sky` files it lists or every one beside it, and its
// style. The `.sky` files are read as the compiler reads them, so the hash is the same on every system.
function packageContents(tree: Tree, dir: string, label: string): Contents {
  const at = (name: string) => (dir ? `${dir}/${name}` : name);
  const text = tree.read(at("sky.json"));
  if (text === null) throw new Error(`${label} has no sky.json`);
  if (text.length > MANIFEST_BYTES) throw new Error(`${label}/sky.json is larger than ${MANIFEST_BYTES} bytes`);
  const manifest = checkManifest(parseJson(text, `${label}/sky.json`));
  const names = manifest.files ?? tree.list(dir).filter((name) => !packageFileError(name, CODE)).sort();
  if (names.length === 0) throw new Error(`${label} has no .sky or .skyview file`);
  if (names.length > FILES_MAX) throw new Error(`${label} has more than ${FILES_MAX} files`);
  const lower = new Set<string>();
  for (const name of names) {
    if (lower.has(name.toLowerCase())) throw new Error(`${label} has two files named ${name} in different case, which are one file on macOS and Windows`);
    lower.add(name.toLowerCase());
  }
  const files: File[] = [];
  for (const name of [...names, ...(manifest.style ? [manifest.style] : [])]) {
    const body = tree.read(at(name));
    if (body === null) throw new Error(`${label}/${name} is missing`);
    files.push({ name, text: name.endsWith(".css") ? body : readSource(body) });
  }
  return { manifest, files };
}

// The hash of a package covers its manifest, in one form whatever the order of its keys, and its files.
export function packageHash(manifest: Manifest, files: File[]): string {
  const hash = createHash("sha256");
  hash.update("skelpy package 2\0");
  hash.update(canonicalManifest(manifest));
  hash.update("\0");
  for (const file of [...files].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))) {
    hash.update(file.name);
    hash.update("\0");
    hash.update(file.text);
    hash.update("\0");
  }
  return hash.digest("hex");
}

function canonicalManifest(manifest: Manifest): string {
  return JSON.stringify({
    name: manifest.name,
    version: manifest.version,
    ...(manifest.files ? { files: manifest.files } : {}),
    ...(manifest.style ? { style: manifest.style } : {}),
    ...(manifest.require && Object.keys(manifest.require).length ? { require: manifest.require } : {}),
    // Written only when it is there, so the hash of a package that has none is what it was.
    ...(manifest.internal && manifest.internal.length ? { internal: manifest.internal } : {}),
  });
}

// The hash a lock without a `format` holds: every `.sky` file of the folder and the style, as they are on disk.
function firstHash(tree: Tree, dir: string): string | null {
  const manifestText = tree.read(`${dir}/sky.json`);
  if (manifestText === null) return null;
  const files: File[] = tree.list(dir).filter((name) => name.endsWith(".sky")).map((name) => ({ name, text: tree.read(`${dir}/${name}`) ?? "" }));
  const style = checkManifest(parseJson(manifestText, `${dir}/sky.json`)).style;
  if (style) files.push({ name: style, text: tree.read(`${dir}/${style}`) ?? "" });
  const hash = createHash("sha256");
  for (const file of files.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))) {
    hash.update(file.name);
    hash.update("\0");
    hash.update(file.text);
    hash.update("\0");
  }
  return hash.digest("hex");
}

// The package a program uses, read from its folder and held to its lock.
function lockedPackage(tree: Tree, lock: ReturnType<typeof checkLock>, name: string, span: Span): Contents {
  const wrong = packageNameError(name);
  if (wrong) fail(span, wrong);
  const pinned = Object.hasOwn(lock.packages, name) ? lock.packages[name] : undefined;
  if (!pinned) fail(span, `${name} is not in sky.lock.json`, `run skelpy add ${name}`);
  const dir = `packages/${name}`;
  if (tree.read(`${dir}/sky.json`) === null) fail(span, `${dir} is missing`, `run skelpy add ${name}`);
  const contents = packageContents(tree, dir, dir);
  if (contents.manifest.name !== name) fail(span, `${dir} holds ${contents.manifest.name}`, `run skelpy add ${name}`);
  if (contents.manifest.version !== pinned.version) fail(span, `${dir} is ${contents.manifest.version} and sky.lock.json says ${pinned.version}`, `run skelpy add ${name}`);
  const hash = lock.format === 2 ? packageHash(contents.manifest, contents.files) : firstHash(tree, dir);
  if (hash !== pinned.hash) fail(span, `${name} does not match the hash in sky.lock.json`, `a file of ${dir} was changed; run skelpy add ${name} to install it again`);
  return contents;
}

// The files of a package, as modules of the program that uses it. Its front is `lib.sky`, or its one file, and is the
// module named as the package, `shop`; each other file is a module of it, `shop.rounding` for `rounding.sky`, which
// the package's own files import as `import rounding`. They come in an order where each is after what it imports.
// Each `.skyview` is a component the package gives, `PriceTag.skyview` used as `use shop.PriceTag`, after the modules.
export function packageUnits(name: string, files: File[], span: Span, folder = `packages/${name}`, internal: string[] = []): Unit[] {
  const sky = files.filter((file) => file.name.endsWith(".sky"));
  const stems = new Map<string, { file: string; items: Item[] }>();
  for (const file of sky) {
    const label = `${folder}/${file.name}`;
    rememberSource(label, file.text);
    const items = parse(file.text, label);
    assertPackage(items);
    stems.set(file.name.slice(0, -4), { file: label, items });
  }
  const front = stems.has("lib") ? "lib" : stems.size <= 1 ? ([...stems.keys()][0] ?? null) : null;
  if (front === null && stems.size > 0) fail(span, `${name} has several files and no lib.sky, which is the front of a package`);
  const pathOf = (stem: string) => (stem === front ? name : `${name}.${stem}`);
  for (const file of internal) {
    const stem = file.slice(0, -4);
    if (!stems.has(stem)) fail(span, `${name} says ${file} is internal, and has no such file`);
    if (stem === front) fail(span, `${file} is the front of ${name}, and a program uses it, so it is not internal`);
  }
  const order: string[] = [];
  const state = new Map<string, "open" | "done">();
  const visit = (stem: string, chain: string[]) => {
    state.set(stem, "open");
    for (const item of stems.get(stem)!.items) {
      if (item.k !== "import") continue;
      const target = item.module;
      if (!stems.has(target)) fail(item.span, `${target}.sky is not a file of ${name}`, "a package imports the files beside its sky.json, by their names");
      if (target === front) fail(item.span, `${target}.sky is the front of ${name}, and its other files do not import it`);
      if (state.get(target) === "open") fail(item.span, `the files of ${name} import each other: ${[...chain.slice(chain.indexOf(target)), target].join(" -> ")}`);
      item.module = pathOf(target);
      if (state.get(target) !== "done") visit(target, [...chain, target]);
    }
    state.set(stem, "done");
    order.push(stem);
  };
  for (const stem of [...stems.keys()].sort()) if (!state.has(stem)) visit(stem, [stem]);
  const modules: Unit[] = order.map((stem) => ({ path: pathOf(stem), items: stems.get(stem)!.items, file: stems.get(stem)!.file, ...(internal.includes(`${stem}.sky`) ? { internal: true } : {}) }));
  const views: Unit[] = [];
  for (const file of files.filter((one) => one.name.endsWith(".skyview"))) {
    const label = `${folder}/${file.name}`;
    rememberSource(label, file.text);
    const items = parseView(file.text, label);
    for (const item of items) {
      if (item.k === "screen") fail(item.span, `${item.name} is a screen, and a package gives components: a screen is a program's`, "<skelpy setup> without screen");
      if (item.k === "asset" || item.k === "sheet" || item.k === "texts" || item.k === "widget") fail(item.span, "a view of a package takes its look from the package's style, which its sky.json names", "remove it, and put its CSS in the package's style");
      if (item.k === "component") item.exported = true;
      if (item.k !== "import") continue;
      // A view of a package imports the package's files by their names, as its modules do, and its other views too.
      if (stems.has(item.module)) item.module = pathOf(item.module);
      else if (files.some((one) => one.name === `${item.module}.skyview`)) item.module = `${name}.${item.module}`;
      else fail(item.span, `${item.module} is not a file of ${name}`, "a package imports the files beside its sky.json, by their names");
    }
    views.push({ path: `${name}.${file.name.slice(0, -".skyview".length)}`, items, file: label, view: true, pkg: name });
  }
  return [...modules, ...views];
}

// The files of a program: its entry, then each module it imports, read from the program's folder. `entry` is the
// name of the entry file, so that no module imports it.
// With `tests`, the test file beside each module, `orders.test.sky` beside `orders.sky`, is read as part of that module,
// so its tests see the module's private names. It holds tests, the pures they use, and imports, and only
// `skelpy test` reads it.
export function programUnits(source: string, dir: string | Tree, entry = "", tests = false): { units: Unit[]; files: Map<string, string>; assets: Map<string, string> } {
  const tree = typeof dir === "string" ? diskTree(dir) : dir;
  const files = new Map<string, string>();
  const entryModule = entry.endsWith(".sky") ? entry.slice(0, -4) : "";
  const withTests = (path: string, items: Item[]): Item[] => {
    const base = path === "" ? entryModule : path.split(".").join("/");
    if (!tests || base === "") return items;
    const file = `${base}.test.sky`;
    const text = tree.read(file);
    if (text === null) return items;
    const body = readSource(text);
    files.set(file, body);
    rememberSource(file, body);
    const added = parse(body, file);
    for (const item of added) {
      if (item.k !== "test" && item.k !== "pure" && item.k !== "import") fail(item.span, `a test file holds tests, the pures they use, and imports, and not ${/^[aeiou]/.test(item.k) ? "an" : "a"} ${item.k}`, `declare it in ${base}.sky`);
    }
    // A test file reads on its own, so it may import what its module imports: the same import is one import.
    const same = (a: Item & { k: "import" }, b: Item & { k: "import" }) => a.module === b.module && a.as === b.as && JSON.stringify(a.names ?? null) === JSON.stringify(b.names ?? null);
    const imported = items.filter((item): item is Item & { k: "import" } => item.k === "import");
    return [...items, ...added.filter((item) => item.k !== "import" || !imported.some((known) => same(known, item)))];
  };
  const parsed = new Map<string, Item[]>([["", withTests("", parse(source))]]);
  const order: string[] = [];
  const state = new Map<string, "open" | "done">();
  const read = (path: string, from: Item & { k: "import" }): Item[] => {
    const known = parsed.get(path);
    if (known) return known;
    const segments = path.split(".");
    const file = `${segments.join("/")}.sky`;
    if (path === entryModule) fail(from.span, `${file} is the program's entry, and a module does not import it`);
    for (const segment of segments) {
      if (DEVICE.test(segment)) fail(from.span, `${segment} is a device on Windows, and not a module name`);
    }
    // The name must be the file's name exactly, so a program reads the same files on every system.
    const folder = segments.slice(0, -1).join("/");
    const present = tree.list(folder);
    const exact = present.includes(`${segments.at(-1)}.sky`);
    const text = exact ? tree.read(file) : null;
    if (text === null) {
      if (present.includes(`${segments.at(-1)}.skyview`)) fail(from.span, `${segments.join("/")}.skyview is a view, and a module does not import one: the data does not depend on how it is shown`, "import the module from the view");
      const near = present.find((name) => name.toLowerCase() === `${segments.at(-1)}.sky`);
      fail(from.span, near ? `${file} is written ${folder ? `${folder}/` : ""}${near} in the folder` : `${file} is not in the program's folder`, near ? "a module's file is named in lower case, as its import" : undefined);
    }
    const body = readSource(text);
    files.set(file, body);
    rememberSource(file, body);
    const items = withTests(path, parse(body, file));
    parsed.set(path, items);
    return items;
  };
  // Depth first, so each module comes after what it imports, and a module met again while it is open is a cycle.
  const visit = (path: string, items: Item[], chain: string[]) => {
    state.set(path, "open");
    for (const item of items) {
      if (item.k !== "import") continue;
      const internal = item.module.split(".").indexOf("internal");
      if (internal >= 0) {
        const owner = item.module.split(".").slice(0, internal).join(".");
        const inside = owner === "" || path === owner || path.startsWith(`${owner}.`);
        if (!inside) fail(item.span, `${item.module} is internal to ${owner.split(".").join("/")}`, `a module under internal/ is imported only from its folder`);
      }
      const seen = state.get(item.module);
      if (seen === "open") {
        const cycle = [...chain.slice(chain.indexOf(item.module)), item.module];
        fail(item.span, `the modules import each other: ${cycle.map((name) => name || "the program").join(" -> ")}`, "move what they share into a module that both import, or join them");
      }
      if (seen === "done") continue;
      visit(item.module, read(item.module, item), [...chain, item.module]);
    }
    state.set(path, "done");
    order.push(path);
  };
  visit("", parsed.get("")!, [""]);
  const views = viewFiles(tree);
  // The views of the program, after the modules they import, which never import them. Views find each other by
  // owner, so a screen and the one it goes back to may each import the other.
  const viewPaths = new Set(views.map((file) => file.slice(0, -".skyview".length).split("/").join(".")));
  const viewUnits: Unit[] = [];
  const iconUnits: Unit[] = [];
  // The address of each file the views import, and its path in the program's folder.
  const assets = new Map<string, string>();
  // The entry is named as its sky.json names it, which a built server, carrying it under another name, keeps.
  const manifest = views.length > 0 ? tree.read("sky.json") : null;
  const main = manifest === null ? undefined : checkManifest(parseJson(manifest, "sky.json"), true).main;
  const entryName = main ? main.slice(0, -".sky".length).split("/").join(".") : entryModule;
  for (const file of views) {
    const body = readSource(tree.read(file)!);
    files.set(file, body);
    rememberSource(file, body);
    const items = parseView(body, file);
    for (const item of items) {
      if (item.k === "texts") readTexts(tree, item, files);
      if (item.k === "asset" || item.k === "sheet" || item.k === "widget") {
        item.address = assetAddress(tree, item.path, item.span, item.k === "sheet" ? item.role : "file");
        assets.set(item.address, item.path);
      }
      if (item.k !== "import") continue;
      // A view imports the program's entry as it imports any module, by its name, which is the module "".
      if (item.module === entryName && entryName !== "") {
        if (!item.names && !item.as) item.as = entryName.split(".").at(-1)!;
        item.module = "";
      }
      if (viewPaths.has(item.module) || state.get(item.module) === "done") continue;
      // An icon is an `.svg` of the program, imported by its file as a view is.
      const svg = `${item.module.split(".").join("/")}.svg`;
      if (/^[A-Z]/.test(item.module.split(".").at(-1)!) && tree.list(svg.slice(0, Math.max(0, svg.lastIndexOf("/")))).includes(svg.slice(svg.lastIndexOf("/") + 1))) {
        const text = tree.read(svg)!;
        files.set(svg, readSource(text));
        rememberSource(svg, readSource(text));
        viewPaths.add(item.module);
        iconUnits.push({ path: item.module, items: [parseIcon(text, svg)], file: svg, view: true });
        continue;
      }
      visit(item.module, read(item.module, item), [item.module]);
    }
    viewUnits.push({ path: file.slice(0, -".skyview".length).split("/").join("."), items, file, view: true });
  }
  return { units: [...order.map((path) => ({ path, items: parsed.get(path)! })), ...iconUnits, ...viewUnits], files, assets };
}

// The texts of each language a view reads: each file a map of keys to texts, named by its language, `it.json`, with
// every key in every file, and each key with the same holes in every language. The first file is the language of a
// window whose own is none of them, and says the order of a key's holes, which `t.key(...)` gives in that order.
// Each file read is kept in `files`, which `dev` watches and `build` carries.
function readTexts(tree: Tree, item: Item & { k: "texts" }, files: Map<string, string>) {
  const languages = new Map<string, { path: string; texts: Map<string, string> }>();
  for (const path of item.paths) {
    if (/^[A-Za-z][A-Za-z0-9+.-]*:/.test(path) || path.startsWith("/") || path.includes("\\") || path.split("/").some((part) => part === "" || part === "." || part === "..")) {
      fail(item.span, `${path} is not a path in the program's folder`, "a path from the program's folder, written with /: i18n/en.json");
    }
    const language = /([^/]+)\.json$/.exec(path)?.[1];
    if (!language || !/^[a-z]{2,3}(-[A-Za-z0-9]{2,8})*$/.test(language)) fail(item.span, `${path} is not named by its language`, "it.json, en.json, pt-BR.json");
    if (languages.has(language.toLowerCase())) fail(item.span, `${language} is given twice`);
    let text: string | null;
    try {
      text = tree.read(path);
    } catch (err) {
      fail(item.span, err instanceof Error ? err.message : String(err));
    }
    if (text === null) fail(item.span, `${path} is not in the program's folder`);
    files.set(path, text);
    // What is wrong in it is the JSON's, and a person's editor shows where: what the engine that read it says differs
    // from one engine to another, so it is not said.
    let data: unknown;
    try {
      data = JSON.parse(text);
    } catch {
      fail(item.span, `${path} is not JSON`);
    }
    if (typeof data !== "object" || data === null || Array.isArray(data)) fail(item.span, `${path} is not a map of keys to texts`, '{ "tables_booked": "{count} tables booked" }');
    const texts = new Map<string, string>();
    for (const [key, value] of Object.entries(data as Record<string, unknown>)) {
      if (!/^[a-z_][a-z0-9_]*$/.test(key)) fail(item.span, `${key} in ${path} is not a key a view reads as t.${key}`, "a key is written in lower case, with _: tables_booked");
      if (typeof value !== "string") fail(item.span, `${key} in ${path} is not a text`);
      texts.set(key, value);
    }
    languages.set(language.toLowerCase(), { path, texts });
  }
  const [first, ...others] = [...languages.values()];
  const holes = new Map<string, string[]>();
  for (const [key, text] of first!.texts) holes.set(key, holesOf(text, key, first!.path, item.span));
  for (const other of others) {
    for (const key of first!.texts.keys()) if (!other.texts.has(key)) fail(item.span, `${key} is in ${first!.path} and not in ${other.path}`);
    for (const key of other.texts.keys()) if (!first!.texts.has(key)) fail(item.span, `${key} is in ${other.path} and not in ${first!.path}`);
    for (const [key, text] of other.texts) {
      const mine = new Set(holesOf(text, key, other.path, item.span));
      const theirs = holes.get(key)!;
      const missing = theirs.find((hole) => !mine.has(hole)) ?? [...mine].find((hole) => !theirs.includes(hole));
      if (missing) fail(item.span, `${key} has the hole {${missing}} in ${theirs.includes(missing) ? first!.path : other.path} and not in ${theirs.includes(missing) ? other.path : first!.path}`);
    }
  }
  const table = new Map<string, Map<string, (string | number)[]>>();
  for (const [language, { texts }] of languages) {
    const parts = new Map<string, (string | number)[]>();
    for (const [key, text] of texts) {
      const order = holes.get(key)!;
      parts.set(key, text.split(/(\{[a-z_][a-z0-9_]*\})/).filter((piece) => piece !== "").map((piece) => (/^\{[a-z_][a-z0-9_]*\}$/.test(piece) ? order.indexOf(piece.slice(1, -1)) : piece)));
    }
    table.set(language, parts);
  }
  item.set = item.paths.join("+");
  item.holes = holes;
  item.table = table;
}

// The holes of a text of a language, each once, in the order it writes them. A brace is a hole's, and nothing else.
function holesOf(text: string, key: string, path: string, span: Span): string[] {
  const out: string[] = [];
  for (const piece of text.split(/(\{[a-z_][a-z0-9_]*\})/)) {
    if (/^\{[a-z_][a-z0-9_]*\}$/.test(piece)) {
      if (!out.includes(piece.slice(1, -1))) out.push(piece.slice(1, -1));
    } else if (/[{}]/.test(piece)) fail(span, `${key} in ${path} has a brace that is not a hole`, "a hole is {name}, in lower case");
  }
  return out;
}

// The address a file a view imports is served at: its name, a hash of its bytes, and its extension,
// `/assets/logo.3f2a9c0b1d4e.svg`, so a browser keeps it until it changes. The path is the program's own, and the
// file is of the kind its import says.
function assetAddress(tree: Tree, path: string, span: Span, role: "file" | "style" | "font"): string {
  if (/^[A-Za-z][A-Za-z0-9+.-]*:/.test(path) || path.startsWith("/") || path.includes("\\") || path.split("/").some((part) => part === "" || part === "." || part === "..")) {
    fail(span, `${path} is not a path in the program's folder`, "a path from the program's folder, written with /: img/logo.svg");
  }
  const ext = /\.[A-Za-z0-9]+$/.exec(path)?.[0]?.toLowerCase() ?? "";
  if (role === "style" && ext !== ".css") fail(span, `style takes a .css file, and ${path} is not one`);
  if (role === "font" && ![".woff2", ".woff", ".ttf", ".otf"].includes(ext)) fail(span, `font takes a .woff2, .woff, .ttf, or .otf file, and ${path} is not one`);
  if (role === "file" && [".sky", ".skyview"].includes(ext)) fail(span, `${path} is the program's code, and not a file a page shows`);
  let bytes: Uint8Array | null;
  try {
    bytes = tree.bytes ? tree.bytes(path) : null;
  } catch (err) {
    fail(span, err instanceof Error ? err.message : String(err));
  }
  if (bytes === null) fail(span, `${path} is not in the program's folder`);
  if (bytes.length > ASSET_BYTES) fail(span, `${path} is larger than ${ASSET_BYTES} bytes`);
  const stem = path.slice(path.lastIndexOf("/") + 1, path.length - ext.length).replace(/[^A-Za-z0-9_-]/g, "-") || "file";
  return `/assets/${stem}.${createHash("sha256").update(bytes).digest("hex").slice(0, 12)}${ext}`;
}

// The `.skyview` files of a program, in the order of their paths. A program with views is a folder with a `sky.json`,
// and its views are every `.skyview` under it but in a folder of packages, of what a build wrote, of another program
// (one with a `sky.json` of its own), or one whose name starts with a dot. A folder of programs of one file each, as
// `examples/` is, has none, since a view there would be every program's.
function viewFiles(tree: Tree): string[] {
  const top = tree.list("");
  if (!top.includes("sky.json")) {
    const loose = top.find((name) => name.endsWith(".skyview"));
    if (loose) fail({ line: 1, col: 1, file: loose }, `${loose} is a view of no program: a program with views is a folder with a sky.json`, 'a sky.json beside it, with "name", "version", and "main": "app.sky"');
    return [];
  }
  const walk = (dir: string): string[] => {
    const out: string[] = [];
    for (const name of [...tree.list(dir)].sort()) {
      const path = dir ? `${dir}/${name}` : name;
      if (name.endsWith(".skyview")) out.push(path);
      else if (!name.startsWith(".") && !(dir === "" && SKIPPED.has(name)) && !name.includes(".")) {
        // A name without a dot that lists something is a folder.
        const inner = tree.list(path);
        if (inner.length > 0 && !inner.includes("sky.json")) out.push(...walk(path));
      }
    }
    return out;
  };
  return walk("");
}
const SKIPPED = new Set(["packages", "dist", "node_modules"]);

// The oldest skelpy a program says it needs, against this one. A program that needs a newer one stops here, before
// anything of it is read as this version would read it.
export function checkSkelpyVersion(tree: Tree, running = runningVersion) {
  const text = tree.read("sky.json");
  if (text === null) return;
  const manifest = checkManifest(parseJson(text, "sky.json"), true);
  if (!manifest.skelpy) return;
  const needed = manifest.skelpy.replace(/^>=/, "");
  const [a, b] = [needed, running].map((version) => version.split(".").map(Number));
  for (let i = 0; i < 3; i++) {
    if (a![i]! > b![i]!) throw new Error(`this program needs skelpy ${needed} or later (sky.json), and this is ${running}`);
    if (a![i]! < b![i]!) return;
  }
}

// The `.sky` file of a program given by its folder, its sky.json, or one of its views: the `main` of its sky.json.
export function entryOf(path: string): string {
  // The manifest or a view of a program names the program of its folder, as agents of the measure gave them.
  if ((basename(path) === "sky.json" || path.endsWith(".skyview")) && existsSync(path) && statSync(path).isFile()) return entryOf(dirname(path));
  if (!existsSync(path) || !statSync(path).isDirectory()) return path;
  const manifestPath = join(path, "sky.json");
  if (!existsSync(manifestPath)) throw new Error(`${path} is a folder without sky.json: give the program's .sky file, or write "main" in its sky.json`);
  const manifest = checkManifest(parseJson(readFileSync(manifestPath, "utf8"), "sky.json"), true);
  if (!manifest.main) throw new Error(`${manifestPath} has no main: write "main": "app.sky", the program's file`);
  checkSkelpyVersion(diskTree(path));
  // Written with `/`, as Skelpy writes every path it makes, so a mistake says `app/app.sky` on every system.
  return join(path, ...manifest.main.split("/")).replaceAll(sep, "/");
}

// A test's `database shop from "shop.sql"` reads its file beside the test's own file, once, when the program loads,
// so the statements a test runs are those of the files the program was checked with.
function readTestDatabases(units: Unit[], tree: Tree, entry: string) {
  const visit = (stmts: Stmt[], file: string) => {
    eachStmt(stmts, (stmt) => {
      if (stmt.k !== "database" || stmt.file === undefined) return;
      const cut = file.lastIndexOf("/");
      const path = cut < 0 ? stmt.file : `${file.slice(0, cut)}/${stmt.file}`;
      if (stmt.file.startsWith("/") || stmt.file.split("/").includes("..")) fail(stmt.span, `${stmt.file} is a path of the program's folder, beside the test's file`);
      const text = tree.read(path);
      if (text === null) fail(stmt.span, `${path} is not there`, `write the statements that make the database in ${path}`);
      stmt.sql = text;
    });
  };
  for (const unit of units) {
    for (const item of unit.items) if (item.k === "test") visit(item.body, item.span.file ?? unit.file ?? entry);
  }
}

export function resolveProgram(source: string, dir: string | Tree, entry = "", tests = false): Program {
  const tree = typeof dir === "string" ? diskTree(dir) : dir;
  checkSkelpyVersion(tree);
  const { units } = programUnits(source, tree, entry, tests);
  readTestDatabases(units, tree, entry);
  // Each package a file uses is read once, as modules of the program, and each `use` is an import of one of them.
  const uses = units.flatMap((unit) => unit.items.filter((item): item is Item & { k: "use" } => item.k === "use"));
  const styles = new Map<string, string>();
  const packages: Unit[] = [];
  if (uses.length > 0) {
    const manifestText = tree.read("sky.json");
    const required = manifestText === null ? {} : (checkManifest(parseJson(manifestText, "sky.json"), true).require ?? {});
    const lockText = tree.read("sky.lock.json");
    const lock = lockText === null ? { format: 2 as const, packages: {} } : checkLock(parseJson(lockText, "sky.lock.json"));
    const local = (pkg: string) => {
      const entry = Object.hasOwn(required, pkg) ? required[pkg] : undefined;
      return typeof entry === "object" ? entry.path : null;
    };
    const requiredByAnother = (pkg: string) =>
      Object.keys(lock.packages).some((other) => {
        const text = other === pkg ? null : tree.read(`packages/${other}/sky.json`);
        if (text === null) return false;
        try {
          return Object.hasOwn(checkManifest(JSON.parse(text)).require ?? {}, pkg);
        } catch {
          return false;
        }
      });
    // The packages read, each once: `open` while its own uses are read, so a cycle among packages is found.
    const read = new Map<string, "open" | "done">();
    const programPaths = new Set(units.map((unit) => unit.path));
    // Each `use` of a file becomes an import of a module of the package. `owner` is who wrote it: the program, whose
    // sky.json says what it requires, or a package, whose manifest does.
    const resolveUses = (items: Item[], owner: { name: string; require: Record<string, string | { path: string }> } | null): Item[] =>
      items.map((item) => {
        if (item.k !== "use") return item;
        // `use shop.rounding` is the module `rounding` of the package `shop`, unless `shop.rounding` is a package.
        const dot = item.package.lastIndexOf(".");
        const whole = Object.hasOwn(lock.packages, item.package) || local(item.package) !== null || dot < 0 || (owner !== null && Object.hasOwn(owner.require, item.package));
        const pkg = whole ? item.package : item.package.slice(0, dot);
        // The program uses what its sky.json requires; what a package requires is that package's, in the lock only. A
        // package in the lock that no other requires was added by the program, as a lock written before sky.json
        // listed it holds it.
        if (owner === null && !Object.hasOwn(required, pkg) && requiredByAnother(pkg)) fail(item.span, `${pkg} is not required by sky.json`, `it is there because another package requires it; run skelpy add ${pkg} to use it`);
        if (owner !== null) {
          // A package uses what its own manifest requires, at a version the program's lock keeps.
          const wanted = Object.hasOwn(owner.require, pkg) ? owner.require[pkg] : undefined;
          if (typeof wanted !== "string") fail(item.span, `${owner.name} uses ${pkg}, which its sky.json does not require`);
          const pinned = Object.hasOwn(lock.packages, pkg) ? lock.packages[pkg] : undefined;
          if (!pinned) fail(item.span, `${owner.name} requires ${pkg} ${wanted}, which sky.lock.json does not hold`, `run skelpy add ${owner.name} again`);
          if (!satisfies(pinned.version, wanted)) fail(item.span, `${owner.name} requires ${pkg} ${wanted}, and the program has ${pinned.version}`, `a package of another major is another package; ask for one that agrees`);
        }
        if (read.get(pkg) === "open") fail(item.span, `the packages use each other: ${owner?.name ?? "the program"} and ${pkg}`);
        if (!read.has(pkg)) loadPackage(pkg, item);
        if (!whole && !packages.some((one) => one.path === item.package)) fail(item.span, `${pkg} has no file ${item.package.slice(dot + 1)}.sky`);
        if (!whole && packages.some((one) => one.path === item.package && one.internal)) fail(item.span, `${item.package} is internal to the package ${pkg}`, `use what ${pkg} gives: use ${pkg}`);
        return { k: "import", module: item.package, ...(item.as ? { as: item.as } : {}), ...(item.names ? { names: item.names } : {}), use: true, span: item.span } as Item;
      });
    const loadPackage = (pkg: string, item: Item & { k: "use" }) => {
      read.set(pkg, "open");
      // A package required by its path is read where it is, and is the program's code as much as its files are:
      // it has no version to keep and no hash to check. A built server carries it under packages/.
      const path = local(pkg);
      let contents: Contents;
      let folder = `packages/${pkg}`;
      if (path !== null && tree.at) {
        contents = packageContents(tree.at(path), "", path);
        folder = path;
      } else if (path !== null) {
        contents = packageContents(tree, folder, folder);
      } else {
        if (lockText === null) fail(item.span, "the program uses a package and has no sky.lock.json", `run skelpy add ${pkg}`);
        contents = lockedPackage(tree, lock, pkg, item.span);
      }
      if (contents.manifest.name !== pkg) fail(item.span, `${folder} holds ${contents.manifest.name}, and sky.json requires it as ${pkg}`);
      const given = packageUnits(pkg, contents.files, item.span, folder, contents.manifest.internal ?? []);
      for (const one of given) if (programPaths.has(one.path)) fail(item.span, `${one.path} is a module of the program and of the package ${pkg}`, "rename the program's folder or file");
      // What the package uses is read before it, so its modules come first, as a module comes after what it imports.
      for (const one of given) one.items = resolveUses(one.items, { name: pkg, require: contents.manifest.require ?? {} });
      packages.push(...given);
      const style = contents.manifest.style ? contents.files.find((file) => file.name === contents.manifest.style) : undefined;
      if (style) styles.set(pkg, style.text);
      // What a program took from a package before 0.4 was named in its log by the name it took it under.
      const front = given.find((one) => one.path === pkg);
      if (front) impliedWas(front, uses);
      read.set(pkg, "done");
    };
    for (const unit of units) unit.items = resolveUses(unit.items, null);
  }
  const prog = compile(source, linkModules([...packages, ...units]), true);
  // The styles of the packages the program uses, as they were when their hash was checked.
  prog.styles = styles;
  return prog;
}

// Whether a version keeps the promise of a requirement: the same major, and not older. A major of 0 promises
// nothing between minors, so there the minor must be the same too.
export function satisfies(version: string, wanted: string): boolean {
  const [a, b, c] = version.split(".").map(Number) as [number, number, number];
  const [x, y, z] = wanted.split(".").map(Number) as [number, number, number];
  if (a !== x) return false;
  if (a === 0 && b !== y) return false;
  return b > y || (b === y && c >= z);
}

// ---- installing

export type Added = { name: string; version: string; hash: string; previous: string | null };

// `skelpy add` takes a folder, a URL, or the name of a package in the registry. A folder is a path that starts
// with `.`, `/`, or a drive, or one that is there; a URL starts with its scheme; anything else is a name.
// A relative folder is read from `from`, the folder the command was run in, which may be below the program's.
export async function addPackageSpec(appDir: string, spec: string, registry = process.env.SKELPY_REGISTRY, from = appDir): Promise<Added> {
  const { contents, source } = await fetchPackage(spec, registry, from);
  return installWithRequired(appDir, contents, source, registry, true, new Set());
}

// Where a package is read from: a folder, a URL, or a name in the registry.
async function fetchPackage(spec: string, registry: string | undefined, from: string): Promise<{ contents: Contents; source: string }> {
  if (/^https?:\/\//i.test(spec)) return fetchUrl(spec);
  const here = resolve(from, spec);
  const local = spec.startsWith(".") || isAbsolute(spec) || /^[A-Za-z]:[\\/]/.test(spec) || (existsSync(here) && statSync(here).isDirectory());
  if (local) return fetchFolder(here);
  if (packageNameError(spec)) throw new Error(`${spec} is not a folder, a URL, or a package name`);
  if (!registry) throw new Error(`${spec} is not a folder here, and no registry is set: set SKELPY_REGISTRY, or give a folder or a URL`);
  if (/^https?:\/\//i.test(registry)) return fetchUrl(`${registry.replace(/\/+$/, "")}/${spec}`);
  return fetchFolder(resolve(registry, spec));
}

function fetchFolder(path: string): { contents: Contents; source: string } {
  if (!existsSync(join(path, "sky.json"))) throw new Error(`no sky.json in ${path}`);
  return { contents: packageContents(diskTree(path), "", path), source: path.replaceAll("\\", "/") };
}

async function fetchUrl(url: string): Promise<{ contents: Contents; source: string }> {
  const root = url.replace(/\/+$/, "");
  fetchable(root);
  const manifest = checkManifest(parseJson(await fetchText(`${root}/sky.json`, MANIFEST_BYTES), `${root}/sky.json`));
  const names = manifest.files ?? ["lib.sky"];
  const files: File[] = [];
  for (const name of new Set([...names, ...(manifest.style ? [manifest.style] : [])])) {
    const text = await fetchText(`${root}/${encodeURIComponent(name)}`, FILE_BYTES);
    files.push({ name, text: name.endsWith(".css") ? text : readSource(text) });
  }
  return { contents: { manifest, files }, source: root };
}

// A package and what it requires, each installed once, what it requires first. A requirement that the lock already
// keeps at a version that agrees is not fetched again; one it does not keep is fetched from the registry by name.
// What a package requires goes in the lock and not in the program's sky.json: the program uses what it asked for.
async function installWithRequired(appDir: string, contents: Contents, source: string, registry: string | undefined, direct: boolean, seen: Set<string>): Promise<Added> {
  const { manifest } = contents;
  if (seen.has(manifest.name)) throw new Error(`the packages require each other: ${[...seen, manifest.name].join(" -> ")}`);
  const chain = new Set([...seen, manifest.name]);
  for (const [dep, wanted] of Object.entries(manifest.require ?? {})) {
    if (typeof wanted !== "string") continue;
    const pinned = lockedVersion(appDir, dep);
    if (pinned && satisfies(pinned, wanted)) continue;
    if (pinned) throw new Error(`${manifest.name} requires ${dep} ${wanted}, and the program has ${pinned}; a package of another major is another package`);
    if (!registry) throw new Error(`${manifest.name} requires ${dep} ${wanted}: add ${dep} first, or set SKELPY_REGISTRY`);
    const fetched = await fetchPackage(dep, registry, appDir);
    if (!satisfies(fetched.contents.manifest.version, wanted)) throw new Error(`${manifest.name} requires ${dep} ${wanted}, and the registry has ${fetched.contents.manifest.version}`);
    await installWithRequired(appDir, fetched.contents, fetched.source, registry, false, chain);
  }
  return installPackage(appDir, contents, source, direct);
}

function lockedVersion(appDir: string, name: string): string | null {
  const lockPath = join(appDir, "sky.lock.json");
  if (!existsSync(lockPath)) return null;
  const lock = checkLock(parseJson(readFileSync(lockPath, "utf8"), "sky.lock.json"));
  return Object.hasOwn(lock.packages, name) ? lock.packages[name]!.version : null;
}

export function addPackage(appDir: string, path: string): Added {
  const sourceDir = resolve(appDir, path);
  const { contents, source } = fetchFolder(sourceDir);
  for (const [dep, wanted] of Object.entries(contents.manifest.require ?? {})) {
    const pinned = lockedVersion(appDir, dep);
    if (!pinned || typeof wanted !== "string" || !satisfies(pinned, wanted)) throw new Error(`${contents.manifest.name} requires ${dep} ${String(wanted)}: add it first, or use skelpy add with a registry`);
  }
  return installPackage(appDir, contents, source, true);
}

export async function addPackageUrl(appDir: string, url: string): Promise<Added> {
  const { contents, source } = await fetchUrl(url);
  return installWithRequired(appDir, contents, source, process.env.SKELPY_REGISTRY, true, new Set());
}

// A package is fetched over https. Plain http is for a registry on this machine, where nobody can change it on the way.
function fetchable(url: string) {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error(`${url} is not a URL`);
  }
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(parsed.hostname);
  if (parsed.protocol !== "https:" && !(parsed.protocol === "http:" && loopback)) throw new Error(`${url}: a package is fetched over https, and http only from this machine`);
}

// How long a file of a package is waited for, and how many redirects a fetch follows.
const FETCH_MS = 60_000;
const REDIRECTS = 20;

// A file from the network, counted in bytes as it arrives and refused past the limit, and read as UTF-8. Each address
// a redirect names is held to what the first is, before it is asked.
async function fetchText(url: string, max: number): Promise<string> {
  fetchable(url);
  let at = url;
  let res: Response | null = null;
  for (let hop = 0; hop <= REDIRECTS; hop++) {
    try {
      res = await fetch(at, { redirect: "manual", signal: AbortSignal.timeout(FETCH_MS) });
    } catch (err) {
      throw new Error(`${url}: ${err instanceof Error ? err.message : String(err)}`);
    }
    const location = res.status >= 300 && res.status < 400 ? res.headers.get("location") : null;
    if (location === null) break;
    let next: string;
    try {
      next = new URL(location, at).href;
    } catch {
      throw new Error(`${location} is not a URL`);
    }
    fetchable(next);
    at = next;
    res = null;
  }
  if (!res) throw new Error(`${url}: more than ${REDIRECTS} redirects`);
  if (!res.ok) throw new Error(`${url}: ${res.status}`);
  if (Number(res.headers.get("content-length") ?? 0) > max) throw new Error(`${url} is larger than ${max} bytes`);
  const chunks: Uint8Array[] = [];
  let size = 0;
  const reader = res.body?.getReader();
  while (reader) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > max) {
      await reader.cancel();
      throw new Error(`${url} is larger than ${max} bytes`);
    }
    chunks.push(value);
  }
  const bytes = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new Error(`${url} is not UTF-8 text`);
  }
}

// Everything is decided before anything is written: the package is read as a program will use it, the lock and the
// manifest are made in memory, and only then the folder, the manifest, and the lock are written, each whole.
function installPackage(appDir: string, incoming: Contents, source: string, direct = true): Added {
  const { manifest, files } = incoming;
  // The package is linked as a program would link it, with what it requires as it is installed, so a mistake in it
  // is found before it is installed.
  linkModules([...requiredUnits(appDir, manifest, new Set([manifest.name])), ...usesAsImports(packageUnits(manifest.name, files, { line: 1, col: 1, file: `packages/${manifest.name}/sky.json` }, `packages/${manifest.name}`, manifest.internal ?? []), manifest)]);
  const hash = packageHash(manifest, files);
  const appManifestPath = join(appDir, "sky.json");
  const lockPath = join(appDir, "sky.lock.json");
  const appManifest = existsSync(appManifestPath) ? checkManifest(parseJson(readFileSync(appManifestPath, "utf8"), "sky.json"), true) : { name: basename(appDir), version: "0.1.0" };
  // A package's own folder is not a program: its manifest is a package's, requires nothing, and its files export.
  if (existsSync(appManifestPath) && appManifest.require === undefined && isPackageManifest(appManifest) && exportsSomething(appDir)) {
    throw new Error(`${appDir} is a package: a package says what it requires in its sky.json, and skelpy add is run in the folder of a program`);
  }
  const lock = existsSync(lockPath) ? currentLock(appDir, checkLock(parseJson(readFileSync(lockPath, "utf8"), "sky.lock.json")), manifest.name) : { format: 2 as const, packages: {} };
  const before = Object.hasOwn(lock.packages, manifest.name) ? lock.packages[manifest.name] : undefined;
  if (before && before.version === manifest.version && before.hash !== hash) {
    throw new Error(`${manifest.name} ${manifest.version} is in sky.lock.json with other files, and a published version does not change: give the new files a new version`);
  }
  // A package that another requires is in the lock, and in the program's sky.json only when the program asked for it.
  const nextManifest = direct ? { ...appManifest, require: { ...(appManifest.require ?? {}), [manifest.name]: manifest.version } } : appManifest;
  // A folder is kept by where it is from the program's folder, so the lock serves every checkout of the program, on
  // any machine; a URL is kept as it is.
  const from = /^https?:\/\//i.test(source) ? source : relative(appDir, source).replaceAll("\\", "/") || ".";
  const nextLock: Lock = { format: 2, packages: { ...lock.packages, [manifest.name]: { version: manifest.version, hash, path: from } } };

  const packagesDir = join(appDir, "packages");
  mkdirSync(packagesDir, { recursive: true });
  // A name that starts with `.` is not a package name, so these folders are never a package.
  const staging = join(packagesDir, `.staging-${randomBytes(6).toString("hex")}`);
  const old = join(packagesDir, `.old-${randomBytes(6).toString("hex")}`);
  const dest = join(packagesDir, manifest.name);
  const kept = [appManifestPath, lockPath].map((path) => (existsSync(path) ? readFileSync(path) : null));
  let moved = false;
  try {
    mkdirSync(staging);
    for (const file of files) writeFileSync(join(staging, file.name), file.text);
    writeJson(join(staging, "sky.json"), JSON.parse(canonicalManifest(manifest)));
    if (existsSync(dest)) {
      renameSync(dest, old);
      moved = true;
    }
    renameSync(staging, dest);
    replaceFile(appManifestPath, json(nextManifest));
    replaceFile(lockPath, json(nextLock));
  } catch (err) {
    // Put back what was there: the folder of the earlier version, the manifest, and the lock.
    if (moved) {
      rmSync(dest, { recursive: true, force: true });
      renameSync(old, dest);
    }
    [appManifestPath, lockPath].forEach((path, i) => {
      const bytes = kept[i];
      if (bytes) replaceFile(path, new Uint8Array(bytes));
      else rmSync(path, { force: true });
    });
    throw err;
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
  rmSync(old, { recursive: true, force: true });
  return { name: manifest.name, version: manifest.version, hash, previous: before?.version ?? versionOf(appManifest.require?.[manifest.name]) };
}

// `skelpy install`: the packages of sky.lock.json put back in packages/, each read from where the lock says it came
// from, or from the registry by its name when that place is gone, and each refused unless its hash is the lock's. A
// folder whose files already match is kept. Every package is read and checked before any folder is written, so
// a checkout either gets every package the lock promises or is left as it was.
export type Installed = { name: string; version: string; done: "kept" | "installed" };

export async function installLocked(appDir: string, registry = process.env.SKELPY_REGISTRY): Promise<Installed[]> {
  const lockPath = join(appDir, "sky.lock.json");
  if (!existsSync(lockPath)) throw new Error(`no sky.lock.json in ${appDir}: skelpy add writes it`);
  const lock = checkLock(parseJson(readFileSync(lockPath, "utf8"), "sky.lock.json"));
  if (lock.format !== 2) throw new Error("sky.lock.json was written before its hashes covered the manifest: run skelpy add for each package once");
  const tree = diskTree(appDir);
  const out: Installed[] = [];
  const fetched: Contents[] = [];
  for (const [name, entry] of Object.entries(lock.packages).sort(([a], [b]) => (a < b ? -1 : 1))) {
    const dir = `packages/${name}`;
    if (tree.read(`${dir}/sky.json`) !== null) {
      try {
        const present = packageContents(tree, dir, dir);
        if (present.manifest.version === entry.version && packageHash(present.manifest, present.files) === entry.hash) {
          out.push({ name, version: entry.version, done: "kept" });
          continue;
        }
      } catch {
        // A folder that cannot be read is put back as the lock says.
      }
    }
    const tried: string[] = [];
    let contents: Contents | null = null;
    for (const source of [entry.path, ...(registry ? [registry] : [])]) {
      const spec = source === entry.path ? source : name;
      try {
        const got = source === entry.path ? (/^https?:\/\//i.test(source) ? await fetchUrl(source) : fetchFolder(resolve(appDir, source))) : await fetchPackage(spec, registry, appDir);
        contents = got.contents;
        break;
      } catch (err) {
        tried.push(`${source === entry.path ? source : `the registry`}: ${err instanceof Error ? err.message : String(err)}`);
      }
    }
    if (!contents) throw new Error(`${name} ${entry.version} could not be read:\n${tried.join("\n")}`);
    if (contents.manifest.name !== name || contents.manifest.version !== entry.version) throw new Error(`${name}: what was read is ${contents.manifest.name} ${contents.manifest.version}, and sky.lock.json holds ${entry.version}`);
    if (packageHash(contents.manifest, contents.files) !== entry.hash) throw new Error(`${name} ${entry.version} does not match the hash in sky.lock.json: its files were changed where it is kept; nothing was installed`);
    fetched.push(contents);
    out.push({ name, version: entry.version, done: "installed" });
  }
  for (const contents of fetched) writePackageFolder(appDir, contents);
  return out;
}

// A package's folder under packages/, written in a folder beside it and then put in place, so a reader never sees
// half of one.
function writePackageFolder(appDir: string, contents: Contents) {
  const packagesDir = join(appDir, "packages");
  mkdirSync(packagesDir, { recursive: true });
  const staging = join(packagesDir, `.staging-${randomBytes(6).toString("hex")}`);
  const old = join(packagesDir, `.old-${randomBytes(6).toString("hex")}`);
  const dest = join(packagesDir, contents.manifest.name);
  let moved = false;
  try {
    mkdirSync(staging);
    for (const file of contents.files) writeFileSync(join(staging, file.name), file.text);
    writeJson(join(staging, "sky.json"), JSON.parse(canonicalManifest(contents.manifest)));
    if (existsSync(dest)) {
      renameSync(dest, old);
      moved = true;
    }
    renameSync(staging, dest);
  } catch (err) {
    // What was there is put back.
    if (moved && !existsSync(dest)) renameSync(old, dest);
    throw err;
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
  rmSync(old, { recursive: true, force: true });
}

// The `use` of a package's files as imports of the modules of what it requires, for a check before it is installed.
function usesAsImports(units: Unit[], manifest: Manifest): Unit[] {
  const required = manifest.require ?? {};
  for (const unit of units) {
    unit.items = unit.items.map((item) => {
      if (item.k !== "use") return item;
      const pkg = Object.hasOwn(required, item.package) ? item.package : item.package.split(".")[0]!;
      if (!Object.hasOwn(required, pkg)) fail(item.span, `${manifest.name} uses ${pkg}, which its sky.json does not require`);
      return { k: "import", module: item.package, ...(item.as ? { as: item.as } : {}), ...(item.names ? { names: item.names } : {}), use: true, span: item.span } as Item;
    });
  }
  return units;
}

// What a package requires, as it is installed in the program, and what that requires, each before what uses it.
// Two packages that require the same one read it once.
function requiredUnits(appDir: string, manifest: Manifest, seen: Set<string>, done = new Set<string>()): Unit[] {
  const out: Unit[] = [];
  for (const dep of Object.keys(manifest.require ?? {})) {
    if (seen.has(dep)) throw new Error(`the packages require each other: ${[...seen, dep].join(" -> ")}`);
    if (done.has(dep)) continue;
    const folder = `packages/${dep}`;
    const contents = packageContents(diskTree(appDir), folder, folder);
    out.push(...requiredUnits(appDir, contents.manifest, new Set([...seen, dep]), done));
    out.push(...usesAsImports(packageUnits(dep, contents.files, { line: 1, col: 1, file: `${folder}/sky.json` }, folder, contents.manifest.internal ?? []), contents.manifest));
    done.add(dep);
  }
  return out;
}

// A lock written before the hash covered the manifest is checked against the folders it describes, then written
// with the new hashes. The package being installed keeps its promise when its folder still matches, and is
// installed as new when it does not, since a folder that does not match was never what the lock promised.
function currentLock(appDir: string, lock: ReturnType<typeof checkLock>, installing: string): Lock {
  if (lock.format === 2) return lock as Lock;
  const tree = diskTree(appDir);
  const packages: Lock["packages"] = {};
  for (const [name, entry] of Object.entries(lock.packages)) {
    const matches = firstHash(tree, `packages/${name}`) === entry.hash;
    if (name === installing && !matches) continue;
    if (!matches) throw new Error(`${name} does not match sky.lock.json: run skelpy add ${name} again first`);
    const contents = packageContents(tree, `packages/${name}`, `packages/${name}`);
    packages[name] = { ...entry, hash: packageHash(contents.manifest, contents.files) };
  }
  return { format: 2, packages };
}

// ---- publishing

// What a package exports, checked as a program would compile it, with the signature of each export.
export function publishPackage(dir: string) {
  const { manifest, files } = packageContents(diskTree(dir), "", basename(dir));
  const units = packageUnits(manifest.name, files, { line: 1, col: 1, file: "sky.json" }, basename(dir), manifest.internal ?? []);
  // What a program gets is what the front exports, and what each module it may `use` exports; an internal module
  // is the package's own, and is not promised. The signatures are read before the units are linked.
  const next: ExportSig[] = [];
  for (const unit of units) {
    if (unit.internal) continue;
    // A component is named by its file, which is its name.
    const prefix = unit.path === manifest.name || unit.view ? "" : `${unit.path.slice(manifest.name.length + 1)}.`;
    for (const sig of signaturesOf(unit.items.map((item) => structuredClone(item)))) next.push({ ...sig, name: `${prefix}${sig.name}` });
  }
  compile("", linkModules(units), true);
  const publishedPath = join(dir, "sky.published.json");
  if (existsSync(publishedPath)) {
    const previous = publishedOf(parseJson(readFileSync(publishedPath, "utf8"), "sky.published.json"));
    const step = versionStep(previous.version, manifest.version);
    const diff = signatureDiff(previous.exports, next);
    if (step === "down" || step === "same") throw new Error(`version ${manifest.version} does not increase ${previous.version}`);
    if (step === "patch" && diff !== "same") throw new Error("a patch cannot change exported signatures");
    if (step === "minor" && diff === "break") throw new Error("a minor version can only add exports");
  }
  writeJson(publishedPath, { version: manifest.version, exports: next });
  return next;
}

// What a package published before, as sky.published.json holds it.
function publishedOf(value: unknown): { version: string; exports: ExportSig[] } {
  const wrong = () => new Error("sky.published.json is not what skelpy publish writes");
  if (typeof value !== "object" || value === null || Array.isArray(value)) throw wrong();
  const { version, exports } = value as Record<string, unknown>;
  if (typeof version !== "string" || !VERSION.test(version) || !Array.isArray(exports)) throw wrong();
  for (const one of exports as unknown[]) {
    const sig = one as Record<string, unknown> | null;
    if (typeof sig !== "object" || sig === null || Array.isArray(sig) || typeof sig.kind !== "string" || typeof sig.name !== "string" || typeof sig.signature !== "string") throw wrong();
  }
  return { version, exports: exports as ExportSig[] };
}

export function signaturesOf(items: Item[]): ExportSig[] {
  return items.flatMap((item) => (isExported(item) ? [{ kind: item.k, name: itemName(item), signature: signatureOf(item) }] : []));
}

// The signature of every kind a package can export: what a program that uses it relies on.
export function signatureOf(item: Item): string {
  switch (item.k) {
    case "pure":
      return `pure ${item.name}(${item.params.map(showParam).join(", ")}) -> ${showType(item.ret)}`;
    case "effect":
      return `effect ${item.name}(${item.params.map(showParam).join(", ")})${item.ret ? ` -> ${showType(item.ret)}` : ""}`;
    case "component":
      return `component ${item.name}(${item.params.map(showParam).join(", ")})`;
    case "record":
      return `record ${item.name} { ${item.fields.map((field) => `${field.personal ? `personal ${field.name} of ${field.personal}` : field.name}: ${showType(field.type)}`).join(", ")} }`;
    case "enum":
      return `enum ${item.name} { ${item.tags.join(", ")} }`;
    case "view":
    case "message":
      return `${item.k} ${item.name}(${item.of}) { ${item.fields.join(", ")} }`;
    default:
      throw new Error(`${item.k} cannot be exported`);
  }
}


// ---- linking

// A pure, an effect, and a component are called by their names, so `as` renames each, and every call of it among
// what the package gives. A type keeps the name its package gave it.
// A program of 0.3 took `base` from `shop` as `base`, or `as unit`, and its log names it so. A stored declaration
// of the package's front is now `shop.base`, and reads what the log holds under the old name.
function impliedWas(front: Unit, uses: (Item & { k: "use" })[]) {
  for (const use of uses) {
    if (use.package !== front.path || !use.names) continue;
    for (const wanted of use.names) {
      const item = front.items.find((one) => (one.k === "effect" || one.k === "record") && one.name === wanted.name);
      if (!item || (item.k !== "effect" && item.k !== "record")) continue;
      item.was = [...(item.was ?? []), { name: wanted.as, span: use.span, implied: true }];
    }
  }
}

// A package declares what it gives a program. State, screens, secrets, flows, gates, and schedules are the program's.
function assertPackage(items: Item[]) {
  for (const item of items) {
    if (item.k === "shared" || item.k === "screen" || item.k === "secret" || item.k === "flow" || item.k === "gate" || item.k === "every") {
      fail(item.span, `a package cannot declare ${item.k}`);
    }
    if (item.k === "old-component" || item.k === "old-screen") {
      fail(item.span, `${item.k === "old-screen" ? "screen" : "component"} ${item.name} is written with the nodes of Skelpy, and a component of a package is a .skyview file beside its sky.json`, `write it as ${item.name}.skyview, and give its look in the package's style`);
    }
    if (isExported(item) && !EXPORTABLE.has(item.k)) fail(item.span, `${item.k} cannot be exported`);
  }
}

function isExported(item: Item): boolean {
  return "exported" in item && item.exported === true;
}

function itemName(item: Item): string {
  return "name" in item ? item.name : "";
}

function signatureDiff(previous: ExportSig[], next: ExportSig[]): "same" | "add" | "break" {
  const prior = new Map(previous.map((item) => [`${item.kind} ${item.name}`, item.signature]));
  const current = new Map(next.map((item) => [`${item.kind} ${item.name}`, item.signature]));
  for (const [name, signature] of prior) {
    if (current.get(name) !== signature) return "break";
  }
  for (const name of current.keys()) if (!prior.has(name)) return "add";
  return "same";
}

function versionStep(previous: string, next: string): "down" | "same" | "patch" | "minor" | "major" {
  const order = compare(next, previous);
  if (order < 0) return "down";
  if (order === 0) return "same";
  const [a, b] = [parts(previous), parts(next)];
  if (a[0] !== b[0]) return "major";
  if (a[1] !== b[1]) return "minor";
  return "patch";
}

function compare(a: string, b: string): number {
  const [aa, bb] = [parts(a), parts(b)];
  for (let i = 0; i < 3; i++) if (aa[i] !== bb[i]) return aa[i]! - bb[i]!;
  return 0;
}

export function majorOf(version: string): number {
  return parts(version)[0] ?? 0;
}

function parts(version: string): number[] {
  return version.split(".").map((part) => Number(part));
}

function parseJson(text: string, what: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    throw new Error(`${what} is not JSON`);
  }
}

function json(value: unknown): Uint8Array {
  return new TextEncoder().encode(`${JSON.stringify(value, null, 2)}\n`);
}

function writeJson(path: string, value: unknown) {
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
}
