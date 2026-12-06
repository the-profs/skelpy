import { createHash, randomBytes } from "crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from "fs";
import { basename, isAbsolute, join, resolve } from "path";
import { compile } from "../check/compile.ts";
import { linkModules, type Unit } from "../check/modules.ts";
import type { Program } from "../check/program.ts";
import { fail, type Span } from "../errors/errors.ts";
import { rememberSource } from "../errors/render.ts";
import { replaceFile } from "../log/disk.ts";
import type { SType } from "../syntax/expr.ts";
import { EXPORTABLE, parse, type Item } from "../syntax/parser.ts";
import type { Param } from "../syntax/expr.ts";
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
};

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
  return readdirSync(dir).some((name) => name.endsWith(".sky") && /^export\s/m.test(readFileSync(join(dir, name), "utf8")));
}

function isPackageManifest(manifest: Manifest): boolean {
  try {
    checkManifest(manifest, false);
    return true;
  } catch {
    return false;
  }
}

// A file of a package is a `.sky` file beside its manifest, or its one `.css` file. It is not a path, and not a name
// that Windows keeps for a device, such as `con.sky`.
export function packageFileError(name: unknown, ends: string): string | null {
  if (typeof name !== "string" || name === "" || name.length > 128 || name !== basename(name) || name.includes("\\") || name.startsWith(".") || !name.endsWith(ends) || name.includes("\0")) {
    return `${JSON.stringify(name)} is not a file of a package: a name that ends in ${ends} and is not a path`;
  }
  if (DEVICE.test(name.split(".")[0]!.toLowerCase())) return `${name} is not a file of a package: ${name.split(".")[0]} is a device on Windows`;
  return null;
}

// A manifest, from a folder or from the network, is checked whole before any of it is used. A program's
// manifest lists the packages it requires, which `skelpy add` writes; a package's manifest requires nothing,
// because a package that uses another is not supported yet (see the roadmap).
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
    if (!app && Object.keys(m.require as object).length > 0) bad("a package cannot require another yet: a package uses only what it declares");
  }
  if (m.files !== undefined) {
    if (!Array.isArray(m.files) || m.files.length === 0 || m.files.length > FILES_MAX) bad(`files is not a list of 1 to ${FILES_MAX} names`);
    const seen = new Set<string>();
    for (const file of m.files as unknown[]) {
      const wrong = packageFileError(file, ".sky");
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
export type Tree = { read(path: string): string | null; list(dir: string): string[]; at?(relative: string): Tree };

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
  };
}

export function mapTree(files: Map<string, string>): Tree {
  return {
    read: (path) => files.get(path) ?? null,
    list: (dir) => {
      const prefix = dir ? `${dir}/` : "";
      const names = new Set<string>();
      for (const path of files.keys()) {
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
  const names = manifest.files ?? tree.list(dir).filter((name) => name.endsWith(".sky") && !packageFileError(name, ".sky")).sort();
  if (names.length === 0) throw new Error(`${label} has no .sky file`);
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
    files.push({ name, text: name.endsWith(".sky") ? readSource(body) : body });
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
  const front = stems.has("lib") ? "lib" : stems.size === 1 ? [...stems.keys()][0]! : null;
  if (front === null) fail(span, `${name} has several files and no lib.sky, which is the front of a package`);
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
  return order.map((stem) => ({ path: pathOf(stem), items: stems.get(stem)!.items, file: stems.get(stem)!.file, ...(internal.includes(`${stem}.sky`) ? { internal: true } : {}) }));
}

// The files of a program: its entry, then each module it imports, read from the program's folder. `entry` is the
// name of the entry file, so that no module imports it.
// With `tests`, the test file beside each module, `orders.test.sky` beside `orders.sky`, is read as part of that module,
// so its tests see the module's private names. It holds tests, the pures they use, and imports, and only
// `skelpy test` reads it.
export function programUnits(source: string, dir: string | Tree, entry = "", tests = false): { units: Unit[]; files: Map<string, string> } {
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
    return [...items, ...added];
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
  return { units: order.map((path) => ({ path, items: parsed.get(path)! })), files };
}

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

// The `.sky` file of a program given by its folder: the `main` of its sky.json.
export function entryOf(path: string): string {
  if (!existsSync(path) || !statSync(path).isDirectory()) return path;
  const manifestPath = join(path, "sky.json");
  if (!existsSync(manifestPath)) throw new Error(`${path} is a folder without sky.json: give the program's .sky file, or write "main" in its sky.json`);
  const manifest = checkManifest(parseJson(readFileSync(manifestPath, "utf8"), "sky.json"), true);
  if (!manifest.main) throw new Error(`${manifestPath} has no main: write "main": "app.sky", the program's file`);
  checkSkelpyVersion(diskTree(path));
  return join(path, ...manifest.main.split("/"));
}

export function resolveProgram(source: string, dir: string | Tree, entry = "", tests = false): Program {
  const tree = typeof dir === "string" ? diskTree(dir) : dir;
  checkSkelpyVersion(tree);
  const { units } = programUnits(source, tree, entry, tests);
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
    const read = new Set<string>();
    const programPaths = new Set(units.map((unit) => unit.path));
    for (const unit of units) {
      unit.items = unit.items.map((item) => {
        if (item.k !== "use") return item;
        // `use shop.rounding` is the module `rounding` of the package `shop`, unless `shop.rounding` is a package.
        const dot = item.package.lastIndexOf(".");
        const whole = Object.hasOwn(lock.packages, item.package) || local(item.package) !== null || dot < 0;
        const pkg = whole ? item.package : item.package.slice(0, dot);
        if (!read.has(pkg)) {
          read.add(pkg);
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
          packages.push(...given);
          const style = contents.manifest.style ? contents.files.find((file) => file.name === contents.manifest.style) : undefined;
          if (style) styles.set(pkg, style.text);
          // What a program took from a package before 0.4 was named in its log by the name it took it under.
          impliedWas(given.find((one) => one.path === pkg)!, uses);
        }
        if (!whole && !packages.some((one) => one.path === item.package)) fail(item.span, `${pkg} has no file ${item.package.slice(dot + 1)}.sky`);
        if (!whole && packages.some((one) => one.path === item.package && one.internal)) fail(item.span, `${item.package} is internal to the package ${pkg}`, `use what ${pkg} gives: use ${pkg}`);
        return { k: "import", module: item.package, ...(item.as ? { as: item.as } : {}), ...(item.names ? { names: item.names } : {}), use: true, span: item.span } as Item;
      });
    }
  }
  const prog = compile(source, linkModules([...packages, ...units]), true);
  // The styles of the packages the program uses, as they were when their hash was checked.
  prog.styles = styles;
  return prog;
}

// ---- installing

export type Added = { name: string; version: string; hash: string; previous: string | null };

// `skelpy add` takes a folder, a URL, or the name of a package in the registry. A folder is a path that starts
// with `.`, `/`, or a drive, or one that is there; a URL starts with its scheme; anything else is a name.
// A relative folder is read from `from`, the folder the command was run in, which may be below the program's.
export async function addPackageSpec(appDir: string, spec: string, registry = process.env.SKELPY_REGISTRY, from = appDir): Promise<Added> {
  if (/^https?:\/\//i.test(spec)) return addPackageUrl(appDir, spec);
  const here = resolve(from, spec);
  const local = spec.startsWith(".") || isAbsolute(spec) || /^[A-Za-z]:[\\/]/.test(spec) || (existsSync(here) && statSync(here).isDirectory());
  if (local) return addPackage(appDir, here);
  if (packageNameError(spec)) throw new Error(`${spec} is not a folder, a URL, or a package name`);
  if (!registry) throw new Error(`${spec} is not a folder here, and no registry is set: set SKELPY_REGISTRY, or give a folder or a URL`);
  if (/^https?:\/\//i.test(registry)) return addPackageUrl(appDir, `${registry.replace(/\/+$/, "")}/${spec}`);
  return addPackage(appDir, resolve(registry, spec));
}

export function addPackage(appDir: string, path: string): Added {
  const sourceDir = resolve(appDir, path);
  if (!existsSync(join(sourceDir, "sky.json"))) throw new Error(`no sky.json in ${path}`);
  return installPackage(appDir, packageContents(diskTree(sourceDir), "", path), sourceDir.replaceAll("\\", "/"));
}

export async function addPackageUrl(appDir: string, url: string): Promise<Added> {
  const root = url.replace(/\/+$/, "");
  fetchable(root);
  const manifest = checkManifest(parseJson(await fetchText(`${root}/sky.json`, MANIFEST_BYTES), `${root}/sky.json`));
  const names = manifest.files ?? ["lib.sky"];
  const files: File[] = [];
  for (const name of new Set([...names, ...(manifest.style ? [manifest.style] : [])])) {
    const text = await fetchText(`${root}/${encodeURIComponent(name)}`, FILE_BYTES);
    files.push({ name, text: name.endsWith(".sky") ? readSource(text) : text });
  }
  return installPackage(appDir, { manifest, files }, root);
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

// A file from the network, counted in bytes as it arrives and refused past the limit, and read as UTF-8.
async function fetchText(url: string, max: number): Promise<string> {
  const res = await fetch(url);
  fetchable(res.url || url);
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
  let at = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, at);
    at += chunk.length;
  }
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new Error(`${url} is not UTF-8 text`);
  }
}

// Everything is decided before anything is written: the package is read as a program will use it, the lock and the
// manifest are made in memory, and only then the folder, the manifest, and the lock are written, each whole.
function installPackage(appDir: string, incoming: Contents, source: string): Added {
  const { manifest, files } = incoming;
  // The package is linked as a program would link it, so a mistake in it is found before it is installed.
  linkModules(packageUnits(manifest.name, files, { line: 1, col: 1, file: `packages/${manifest.name}/sky.json` }, `packages/${manifest.name}`, manifest.internal ?? []));
  const hash = packageHash(manifest, files);
  const appManifestPath = join(appDir, "sky.json");
  const lockPath = join(appDir, "sky.lock.json");
  const appManifest = existsSync(appManifestPath) ? checkManifest(parseJson(readFileSync(appManifestPath, "utf8"), "sky.json"), true) : { name: basename(appDir), version: "0.1.0" };
  // A package's own folder is not a program: its manifest is a package's, requires nothing, and its files export.
  if (existsSync(appManifestPath) && appManifest.require === undefined && isPackageManifest(appManifest) && exportsSomething(appDir)) {
    throw new Error(`${appDir} is a package, and a package uses no other yet: run skelpy add in the folder of a program`);
  }
  const lock = existsSync(lockPath) ? currentLock(appDir, checkLock(parseJson(readFileSync(lockPath, "utf8"), "sky.lock.json")), manifest.name) : { format: 2 as const, packages: {} };
  const before = Object.hasOwn(lock.packages, manifest.name) ? lock.packages[manifest.name] : undefined;
  if (before && before.version === manifest.version && before.hash !== hash) {
    throw new Error(`${manifest.name} ${manifest.version} is in sky.lock.json with other files, and a published version does not change: give the new files a new version`);
  }
  const nextManifest = { ...appManifest, require: { ...(appManifest.require ?? {}), [manifest.name]: manifest.version } };
  const nextLock: Lock = { format: 2, packages: { ...lock.packages, [manifest.name]: { version: manifest.version, hash, path: source } } };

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
    const prefix = unit.path === manifest.name ? "" : `${unit.path.slice(manifest.name.length + 1)}.`;
    for (const sig of signaturesOf(unit.items.map((item) => structuredClone(item)))) next.push({ ...sig, name: `${prefix}${sig.name}` });
  }
  compile("", linkModules(units), true);
  const publishedPath = join(dir, "sky.published.json");
  if (existsSync(publishedPath)) {
    const previous = parseJson(readFileSync(publishedPath, "utf8"), "sky.published.json") as { version: string; exports: ExportSig[] };
    const step = versionStep(previous.version, manifest.version);
    const diff = signatureDiff(previous.exports, next);
    if (step === "down" || step === "same") throw new Error(`version ${manifest.version} does not increase ${previous.version}`);
    if (step === "patch" && diff !== "same") throw new Error("a patch cannot change exported signatures");
    if (step === "minor" && diff === "break") throw new Error("a minor version can only add exports");
  }
  writeJson(publishedPath, { version: manifest.version, exports: next });
  return next;
}

export function signaturesOf(items: Item[]): ExportSig[] {
  return items.flatMap((item) => (isExported(item) ? [{ kind: item.k, name: itemName(item), signature: signatureOf(item) }] : []));
}

// The signature of every kind a package can export: what a program that uses it relies on.
export function signatureOf(item: Item): string {
  switch (item.k) {
    case "pure":
      return `pure ${item.name}(${item.params.map(paramSig).join(", ")}) -> ${typeSig(item.ret)}`;
    case "effect":
      return `effect ${item.name}(${item.params.map(paramSig).join(", ")})${item.ret ? ` -> ${typeSig(item.ret)}` : ""}`;
    case "component":
      return `component ${item.name}(${item.params.map(paramSig).join(", ")})`;
    case "record":
      return `record ${item.name} { ${item.fields.map((field) => `${field.personal ? `personal ${field.name} of ${field.personal}` : field.name}: ${typeSig(field.type)}`).join(", ")} }`;
    case "enum":
      return `enum ${item.name} { ${item.tags.join(", ")} }`;
    case "view":
    case "message":
      return `${item.k} ${item.name}(${item.of}) { ${item.fields.join(", ")} }`;
    default:
      throw new Error(`${item.k} cannot be exported`);
  }
}

function paramSig(param: Param): string {
  const name = param.personal ? `personal ${param.name} of ${param.personal}` : param.name;
  return `${param.secret ? "secret " : ""}${name}: ${typeSig(param.type)}`;
}

function typeSig(type: SType): string {
  return type.arg ? `${type.name}[${typeSig(type.arg)}]` : type.name;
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
    if (item.k === "shared" || item.k === "screen" || item.k === "secret" || item.k === "flow" || item.k === "gate" || item.k === "every" || item.k === "use") {
      fail(item.span, `a package cannot declare ${item.k}`);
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
