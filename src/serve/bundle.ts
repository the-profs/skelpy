import { createHash } from "crypto";
import { closeSync, fstatSync, openSync, readSync } from "fs";
import { basename, dirname, resolve } from "path";
import { checkManifest, diskTree, mapTree, programUnits, resolveProgram } from "../package/package.ts";
import { decode, encode } from "../value/codec.ts";
import { field, rec, vtext } from "../value/value.ts";

// A built server is the `skelpy` command of its system with the program it serves after it. It needs no source
// tree, no bundler, and nothing beside it but its log: what it serves was checked when it was built.
//
// After the command come the program's files, then a trailer: the length of the files, the hash of them, and a
// word that says a program is there. The command reads its own end when it starts, and serves what it finds.

const MAGIC = new TextEncoder().encode("skelpy program 1");
const TRAILER = 8 + 32 + MAGIC.length;

// `blobs` are the files the views import, by their path, as they are.
export type Carried = { name: string; version: string; runtime: string; files: Map<string, string>; blobs?: Map<string, Uint8Array> };

// What a program is made of, from its folder: its source, its `app.css` and `sky.lock.json` when it has them, and
// the files of each package it uses. It is resolved from these alone before it is carried, so a package that does
// not match its lock is found by `build` and not by the server.
// The program's own file, among the files a built server carries. A module's name starts with a letter, so no module
// is carried under this name.
export const ENTRY = "_program.sky";

// The files the views import are put in `blobs`, as they are.
export function collectProgram(file: string, source: string, blobs: Map<string, Uint8Array> = new Map()): Map<string, string> {
  const tree = diskTree(dirname(resolve(file)));
  const files = new Map<string, string>([[ENTRY, source]]);
  const { units, files: modules, assets } = programUnits(source, tree, basename(file));
  for (const path of assets.values()) blobs.set(path, tree.bytes!(path)!);
  const manifestText = tree.read("sky.json");
  const required = manifestText === null ? {} : (checkManifest(JSON.parse(manifestText), true).require ?? {});
  const requiredPath = (pkg: string): string | null => {
    const entry = Object.hasOwn(required, pkg) ? required[pkg] : undefined;
    return typeof entry === "object" ? entry.path : null;
  };
  for (const [path, text] of modules) files.set(path, text);
  for (const extra of ["app.css", "sky.lock.json", "sky.json"]) {
    const text = tree.read(extra);
    if (text !== null) files.set(extra, text);
  }
  for (const item of units.flatMap((unit) => unit.items)) {
    if (item.k !== "use") continue;
    // `use shop.rounding` is the module `rounding` of `shop`, when `shop.rounding` is no package of its own.
    const whole = tree.read(`packages/${item.package}/sky.json`) !== null || requiredPath(item.package) !== null || !item.package.includes(".");
    const pkg = whole ? item.package : item.package.slice(0, item.package.lastIndexOf("."));
    const dir = `packages/${pkg}`;
    // A package required by its path is carried under packages/, where the built server reads it.
    const path = requiredPath(pkg);
    const from = path !== null ? tree.at!(path) : tree;
    const at = path !== null ? "" : dir;
    for (const name of from.list(at)) {
      const text = from.read(at ? `${at}/${name}` : name);
      if (text !== null) files.set(`${dir}/${name}`, text);
    }
  }
  resolveProgram(source, mapTree(files, blobs), ENTRY);
  return files;
}

export function payload(carried: Carried): Uint8Array {
  const body = encode(
    rec({
      name: vtext(carried.name),
      version: vtext(carried.version),
      runtime: vtext(carried.runtime),
      files: rec(Object.fromEntries([...carried.files].map(([path, text]) => [path, vtext(text)]))),
      blobs: rec(Object.fromEntries([...(carried.blobs ?? [])].map(([path, bytes]) => [path, vtext(Buffer.from(bytes).toString("base64"))]))),
    }),
  );
  const out = new Uint8Array(body.length + TRAILER);
  out.set(body, 0);
  new DataView(out.buffer).setBigUint64(body.length, BigInt(body.length), true);
  out.set(createHash("sha256").update(body).digest(), body.length + 8);
  out.set(MAGIC, body.length + 8 + 32);
  return out;
}

// The program a binary carries, or null for one that carries none, as the `skelpy` command itself.
export function carriedBy(path: string): Carried | null {
  let fd: number;
  try {
    fd = openSync(path, "r");
  } catch {
    return null;
  }
  try {
    const size = fstatSync(fd).size;
    if (size < TRAILER) return null;
    const tail = new Uint8Array(TRAILER);
    readSync(fd, tail, 0, TRAILER, size - TRAILER);
    const magic = tail.subarray(8 + 32);
    if (!magic.every((byte, i) => byte === MAGIC[i])) return null;
    const length = Number(new DataView(tail.buffer).getBigUint64(0, true));
    if (length > size - TRAILER) throw new Error(`${path} says it carries a program, and is too short for it`);
    const body = new Uint8Array(length);
    readSync(fd, body, 0, length, size - TRAILER - length);
    const hash = createHash("sha256").update(body).digest();
    if (!hash.equals(Buffer.from(tail.subarray(8, 8 + 32)))) throw new Error(`the program that ${path} carries is damaged`);
    const value = decode(body);
    const text = (name: string) => {
      const found = field(value, name);
      return found?.t === "text" ? found.s : "";
    };
    const files = new Map<string, string>();
    const listed = field(value, "files");
    if (listed?.t === "rec") for (const [p, t] of listed.f) if (t.t === "text") files.set(p, t.s);
    const blobs = new Map<string, Uint8Array>();
    const carriedBlobs = field(value, "blobs");
    if (carriedBlobs?.t === "rec") for (const [p, t] of carriedBlobs.f) if (t.t === "text") blobs.set(p, new Uint8Array(Buffer.from(t.s, "base64")));
    return { name: text("name"), version: text("version"), runtime: text("runtime"), files, blobs };
  } finally {
    closeSync(fd);
  }
}
