import { createHash } from "crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "fs";
import { basename, join, resolve } from "path";
import { compile } from "../check/compile.ts";
import type { Program } from "../check/program.ts";
import { fail } from "../errors/errors.ts";
import { parse, type Item, type Param } from "../syntax/parser.ts";
import type { SType } from "../syntax/expr.ts";

export type Manifest = {
  name: string;
  version: string;
  require?: Record<string, string>;
  files?: string[];
  style?: string;
};

export type Lock = {
  packages: Record<string, { version: string; hash: string; path: string }>;
};

export type ExportSig = { kind: string; name: string; signature: string };

const STUB = `export pure hello() -> Text {
  "hello"
}
`;

export function createPackage(parent: string, name: string) {
  const dir = join(parent, name);
  mkdirSync(dir, { recursive: true });
  writeJson(join(dir, "sky.json"), { name, version: "0.1.0" } satisfies Manifest);
  writeFileSync(join(dir, "lib.sky"), STUB);
  return dir;
}

export function addPackage(appDir: string, spec: string, registry = process.env.SKELPY_REGISTRY) {
  let sourceDir = resolve(appDir, spec);
  if (!existsSync(join(sourceDir, "sky.json")) && registry && !registry.startsWith("http")) sourceDir = resolve(registry, spec);
  if (!existsSync(join(sourceDir, "sky.json"))) throw new Error(`no sky.json in ${spec}`);
  const manifest = readManifest(sourceDir);
  return installPackage(appDir, manifest, packageFiles(sourceDir), spec);
}

export async function addPackageUrl(appDir: string, spec: string, registry = process.env.SKELPY_REGISTRY) {
  const root = spec.startsWith("http://") || spec.startsWith("https://") ? spec.replace(/\/$/, "") : `${(registry ?? "").replace(/\/$/, "")}/${spec}`;
  const manifestRes = await fetch(`${root}/sky.json`);
  if (!manifestRes.ok) throw new Error(`no sky.json in ${spec}`);
  const manifest = (await manifestRes.json()) as Manifest;
  const names = manifest.files?.length ? manifest.files : ["lib.sky"];
  const files: { name: string; text: string }[] = [];
  for (const name of names) {
    const res = await fetch(`${root}/${name}`);
    if (!res.ok) throw new Error(`missing ${name} in ${spec}`);
    files.push({ name, text: await res.text() });
  }
  if (manifest.style && !files.some((file) => file.name === manifest.style)) {
    if (manifest.style !== basename(manifest.style) || !manifest.style.endsWith(".css")) throw new Error("a package style is a css file in the package");
    const res = await fetch(`${root}/${manifest.style}`);
    if (!res.ok) throw new Error(`missing ${manifest.style} in ${spec}`);
    files.push({ name: manifest.style, text: await res.text() });
  }
  return installPackage(appDir, manifest, files, root);
}

function installPackage(appDir: string, manifest: Manifest, files: { name: string; text: string }[], spec: string) {
  const hash = hashSources(files);
  const dest = join(appDir, "packages", manifest.name);
  mkdirSync(dest, { recursive: true });
  for (const file of files) writeFileSync(join(dest, file.name), file.text);
  writeJson(join(dest, "sky.json"), manifest);
  const appManifest = existsSync(join(appDir, "sky.json"))
    ? readManifest(appDir)
    : { name: basename(appDir), version: "0.1.0", require: {} };
  const require = { ...(appManifest.require ?? {}) };
  const wanted: [string, string][] = [[manifest.name, manifest.version], ...Object.entries(manifest.require ?? {})];
  for (const [name, version] of wanted) {
    const previous = require[name];
    if (previous && major(previous) !== major(version)) {
      throw new Error(`${name} is already required at ${previous}, which is a different major than ${version}`);
    }
    if (!previous || compare(version, previous) >= 0) require[name] = version;
  }
  writeJson(join(appDir, "sky.json"), { ...appManifest, require });
  const lock = existsSync(join(appDir, "sky.lock.json")) ? readLock(appDir) : { packages: {} };
  lock.packages[manifest.name] = { version: manifest.version, hash, path: spec.replaceAll("\\", "/") };
  writeJson(join(appDir, "sky.lock.json"), lock);
  return { name: manifest.name, version: manifest.version, hash };
}

export function publishPackage(dir: string) {
  const manifest = readManifest(dir);
  const next = signaturesOf(skyFiles(dir).map((file) => file.text).join("\n"));
  const publishedPath = join(dir, "sky.published.json");
  if (existsSync(publishedPath)) {
    const previous = JSON.parse(readFileSync(publishedPath, "utf8")) as { version: string; exports: ExportSig[] };
    const step = versionStep(previous.version, manifest.version);
    const diff = signatureDiff(previous.exports, next);
    if (step === "down" || step === "same") throw new Error(`version ${manifest.version} does not increase ${previous.version}`);
    if (step === "patch" && diff !== "same") throw new Error("a patch cannot change exported signatures");
    if (step === "minor" && diff === "break") throw new Error("a minor version can only add exports");
  }
  writeJson(publishedPath, { version: manifest.version, exports: next });
  return next;
}

export function resolveProgram(source: string, dir: string): Program {
  const items = parse(source);
  const uses = items.filter((item): item is Item & { k: "use" } => item.k === "use");
  if (uses.length === 0) return compile(source, items);
  const lock = readLock(dir);
  const linked: Item[] = [];
  for (const use of uses) {
    const pinned = lock.packages[use.package];
    if (!pinned) throw new Error(`${use.package} is not in sky.lock.json`);
    const pkgDir = join(dir, "packages", use.package);
    const files = skyFiles(pkgDir);
    const hash = hashSources(packageFiles(pkgDir));
    if (hash !== pinned.hash) throw new Error(`${use.package} does not match the hash in sky.lock.json`);
    const parsed = files.flatMap((file) => parse(file.text));
    assertPackage(parsed);
    linked.push(...pickExports(parsed, use.names));
  }
  return compile(source, [...linked, ...items.filter((item) => item.k !== "use")]);
}

export function hashSources(files: { name: string; text: string }[]): string {
  const hash = createHash("sha256");
  for (const file of [...files].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))) {
    hash.update(file.name);
    hash.update("\0");
    hash.update(file.text);
    hash.update("\0");
  }
  return hash.digest("hex");
}

export function signaturesOf(source: string): ExportSig[] {
  return parse(source).flatMap((item) => {
    if (!isExported(item)) return [];
    const signature = signatureOf(item);
    return signature ? [{ kind: item.k, name: itemName(item), signature }] : [];
  });
}

function pickExports(items: Item[], names: { name: string; as: string }[]): Item[] {
  const out: Item[] = [];
  for (const wanted of names) {
    const item = items.find((candidate) => isExported(candidate) && itemName(candidate) === wanted.name);
    if (!item) fail({ line: 1, col: 1 }, `${wanted.name} is not exported`);
    out.push(renameItem(item, wanted.as));
  }
  return out;
}

function assertPackage(items: Item[]) {
  for (const item of items) {
    if (item.k === "shared" || item.k === "screen" || item.k === "secret") {
      fail(item.span, `a package cannot declare ${item.k}`);
    }
  }
}

function renameItem(item: Item, name: string): Item {
  if (item.k === "pure" || item.k === "effect" || item.k === "record" || item.k === "view" || item.k === "component") {
    return { ...item, name };
  }
  return item;
}

function isExported(item: Item): boolean {
  return "exported" in item && item.exported === true;
}

function itemName(item: Item): string {
  return "name" in item ? item.name : "";
}

function signatureOf(item: Item): string | null {
  if (item.k === "pure") return `pure ${item.name}(${item.params.map(paramSig).join(", ")}) -> ${typeSig(item.ret)}`;
  if (item.k === "effect") return `effect ${item.name}(${item.params.map(paramSig).join(", ")})`;
  if (item.k === "component") return `component ${item.name}(${item.params.map(paramSig).join(", ")})`;
  if (item.k === "record") return `record ${item.name} { ${item.fields.map((field) => `${field.name}: ${typeSig(field.type)}`).join(", ")} }`;
  if (item.k === "view") return `view ${item.name}(${item.of}) { ${item.fields.join(", ")} }`;
  return null;
}

function paramSig(param: Param): string {
  return `${param.name}: ${typeSig(param.type)}`;
}

function typeSig(type: SType): string {
  return type.arg ? `${type.name}[${typeSig(type.arg)}]` : type.name;
}

function signatureDiff(previous: ExportSig[], next: ExportSig[]): "same" | "add" | "break" {
  const prior = new Map(previous.map((item) => [item.name, item.signature]));
  const current = new Map(next.map((item) => [item.name, item.signature]));
  for (const [name, signature] of prior) {
    if (current.get(name) !== signature) return "break";
  }
  for (const name of current.keys()) if (!prior.has(name)) return "add";
  return previous.length === next.length ? "same" : "add";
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

function major(version: string): number {
  return parts(version)[0] ?? 0;
}

function parts(version: string): number[] {
  return version.split(".").map((part) => Number(part));
}

function skyFiles(dir: string): { name: string; text: string }[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((name) => name.endsWith(".sky"))
    .map((name) => ({ name, text: readFileSync(join(dir, name), "utf8") }));
}

export function packageFiles(dir: string): { name: string; text: string }[] {
  const files = skyFiles(dir);
  if (!existsSync(join(dir, "sky.json"))) return files;
  const style = readManifest(dir).style;
  if (!style) return files;
  if (style !== basename(style) || !style.endsWith(".css")) throw new Error("a package style is a css file in the package");
  return [...files, { name: style, text: readFileSync(join(dir, style), "utf8") }];
}

function readManifest(dir: string): Manifest {
  return JSON.parse(readFileSync(join(dir, "sky.json"), "utf8")) as Manifest;
}

function readLock(dir: string): Lock {
  return JSON.parse(readFileSync(join(dir, "sky.lock.json"), "utf8")) as Lock;
}

function writeJson(path: string, value: unknown) {
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
}

