// The harvest of the conformance suite (conformance/README.md, "Harvested cases"), first half: run as a preload of
// `bun test`, it writes down each program the tests of the TypeScript build load, with every file the loading read,
// so `make.ts` can make each one a case. It wraps the two ways a test loads a program, `resolveProgram` and the
// `load` of one source, and changes nothing of what they do.
//
//   SKELPY_HARVEST=/tmp/harvest bun test --preload ./conformance/harvest/record.ts
import { mock } from "bun:test";
import { appendFileSync } from "fs";
import { join, resolve, sep } from "path";
import * as packages from "../../src/package/package.ts";
import * as world from "../../src/runtime/world.ts";

const CASES = join(resolve(import.meta.dir, ".."), "cases") + sep;
const HARVESTED = join(CASES, "harvest") + sep;
const out = process.env.SKELPY_HARVEST;
if (!out) throw new Error("SKELPY_HARVEST names the folder the harvest is written to");

// What one load read: each text, each file of bytes, the entry, and whether its tests were asked for.
type Loaded = { entry: string; tests: boolean; files: Record<string, string>; blobs: Record<string, string> };

// A tree that remembers what is read from it, under the folder it is of.
function recording(tree: packages.Tree, seen: Loaded, prefix = ""): packages.Tree {
  return {
    read: (path) => {
      const text = tree.read(path);
      if (text !== null) seen.files[prefix + path] = text;
      return text;
    },
    list: (dir) => tree.list(dir),
    ...(tree.bytes
      ? {
          bytes: (path: string) => {
            const bytes = tree.bytes!(path);
            if (bytes !== null) seen.blobs[prefix + path] = Buffer.from(bytes).toString("base64");
            return bytes;
          },
        }
      : {}),
    ...(tree.at ? { at: (rel: string) => recording(tree.at!(rel), seen, `${prefix}${rel}/`) } : {}),
  };
}

function write(seen: Loaded) {
  appendFileSync(`${out}/programs.jsonl`, `${JSON.stringify(seen)}\n`);
}

const realPackages = { ...packages };
mock.module("../../src/package/package.ts", () => ({
  ...realPackages,
  resolveProgram: (source: string, dir: string | packages.Tree, entry = "", tests = false) => {
    // A program of a case of its own, as the records of `scripts/` load them, is one already; a harvested one is made
    // again as it is.
    if (typeof dir === "string" && resolve(dir).startsWith(CASES) && !resolve(dir).startsWith(HARVESTED)) {
      return realPackages.resolveProgram(source, dir, entry, tests);
    }
    const tree = typeof dir === "string" ? realPackages.diskTree(dir) : dir;
    const name = entry || "app.sky";
    const seen: Loaded = { entry: name, tests, files: {}, blobs: {} };
    try {
      return realPackages.resolveProgram(source, recording(tree, seen), entry, tests);
    } finally {
      // The entry is the text the test gave, which need not be what a file of that name holds.
      seen.files[name] = source;
      write(seen);
    }
  },
}));

const realWorld = { ...world };
const one = (source: string, tests: boolean) => write({ entry: "app.sky", tests, files: { "app.sky": source }, blobs: {} });
mock.module("../../src/runtime/world.ts", () => ({
  ...realWorld,
  load: (source: string) => {
    one(source, false);
    return realWorld.load(source);
  },
  runSource: (source: string) => {
    one(source, true);
    return realWorld.runSource(source);
  },
}));
