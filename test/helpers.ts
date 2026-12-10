// What the tests of the language share: a program of many files, the mistakes a program makes, and folders that
// are removed when each test ends.
import { afterEach } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { basename, dirname, join } from "path";
import type { Program } from "../src/check/program.ts";
import { CompileError, CompileErrors } from "../src/errors/errors.ts";
import { diskTree, mapTree, resolveProgram, type Tree } from "../src/package/package.ts";
import { load as loadOne } from "../src/runtime/world.ts";
import { moveToViews } from "../src/tools/views.ts";
import { innerUis } from "../src/check/walk.ts";
import { serveProgram, type ServeOptions } from "../src/serve/http.ts";
import type { Ui } from "../src/syntax/ui.ts";

// A program of many files, given by name, read from `entry`.
// The entry is `app.sky`, or the one a sky.json among the files names.
// Its screens and components written with the nodes of before 3.9 are moved to views first, as `load` moves them.
export function programOf(files: Record<string, string>, entry = files["sky.json"] ? (JSON.parse(files["sky.json"]) as { main?: string }).main ?? "app.sky" : "app.sky"): Program {
  const all = new Map(Object.entries(files));
  try {
    for (const [path, text] of moveToViews(mapTree(all), entry, "app").files) all.set(path, text);
  } catch {
    // A program that does not read is compiled as it is, and says why.
  }
  return resolveProgram(all.get(entry)!, mapTree(all), entry);
}

// Every mistake that making a program finds, none when it compiles.
export function mistakesOf(make: () => unknown): CompileError[] {
  try {
    make();
    return [];
  } catch (err) {
    if (!(err instanceof CompileError)) throw err;
    return err instanceof CompileErrors ? err.all : [err];
  }
}

// New folders for the tests of a file, each removed when its test ends, and with the files given written into it,
// each in its folder.
// On Windows a process that was just stopped may hold its folder for a moment, so a removal is tried again.
export function folders(prefix: string): (files?: Record<string, string>) => string {
  const made: string[] = [];
  afterEach(() => {
    for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  });
  return (files = {}) => {
    const dir = mkdtempSync(join(tmpdir(), `skelpy-${prefix}-`));
    made.push(dir);
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(dirname(join(dir, name)), { recursive: true });
      writeFileSync(join(dir, name), text);
    }
    return dir;
  };
}

// A program of a document's blocks: the entry, `app.sky`, and the views of a block, each file after a line
// `<!-- path -->`, or the block as Home.skyview, in a folder with a sky.json.
// The entry is named as the views import it, `import bistro { ... }` for `bistro.sky`, and `app.sky` when they do not.
export function viewProgram(block: string, entry = ""): Record<string, string> {
  const name = /^\s*import ([a-z][a-z0-9_]*)\b(?!\.)/m.exec(block)?.[1] ?? "app";
  const files: Record<string, string> = { "sky.json": `{ "name": "app", "version": "0.1.0", "main": "${name}.sky" }`, [`${name}.sky`]: entry };
  const marked = [...block.matchAll(/^<!-- (\S+) -->\n/gm)];
  if (marked.length === 0) files["Home.skyview"] = block;
  marked.forEach((mark, i) => (files[mark[1]!] = block.slice(mark.index! + mark[0].length, marked[i + 1]?.index ?? block.length)));
  return files;
}

// A program of one file as the tests before 3.9 wrote it, its screens and components with the nodes of Skelpy: moved
// to views by the move `skelpy check --fix` makes (tools/views.ts), and compiled as the folder it becomes. A program
// without them is compiled as it is.
export function load(source: string): Program {
  const files = new Map([["app.sky", source]]);
  let moved: ReturnType<typeof moveToViews>;
  try {
    moved = moveToViews(mapTree(files), "app.sky", "app");
  } catch {
    return loadOne(source);
  }
  if (moved.files.size === 0) return loadOne(source);
  return resolveProgram(moved.files.get("app.sky")!, mapTree(moved.files), "app.sky");
}

// Every element of a screen's nodes, through its conditions, rows, and components.
export function elements(ui: Ui[]): (Ui & { k: "el" })[] {
  return ui.flatMap((node) => [...(node.k === "el" ? [node] : []), ...innerUis(node).flatMap(elements)]);
}

// A program of one file as the tests before 3.9 wrote it, written at `file`: its screens moved to views there, as
// `skelpy check --fix` moves them, beside what the folder holds. What the entry is after the move is returned.
export function writeMoved(file: string, source: string): string {
  const entry = basename(file);
  const folder = dirname(file);
  let moved: ReturnType<typeof moveToViews> | null = null;
  try {
    moved = moveToViews(overlay(diskTree(folder), entry, source), entry, entry.replace(/\.sky$/, ""));
  } catch {
    moved = null;
  }
  if (!moved || moved.files.size === 0) {
    writeFileSync(file, source);
    return source;
  }
  for (const [path, text] of moved.files) {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), text);
  }
  return moved.files.get(entry)!;
}

// A server of a program of one file as the tests before 3.9 wrote it, its screens moved to views as `load` moves them.
// One read from its file on disk is moved there, as `writeMoved` moves it, and served from its folder.
export function serveMoved(source: string, opts: ServeOptions = {}): ReturnType<typeof serveProgram> {
  if (opts.tree) return serveProgram(source, opts);
  if (opts.file) return serveProgram(writeMoved(opts.file, source), opts);
  let moved: ReturnType<typeof moveToViews> | null = null;
  try {
    moved = moveToViews(mapTree(new Map([["app.sky", source]])), "app.sky", "app");
  } catch {
    moved = null;
  }
  if (!moved || moved.files.size === 0) return serveProgram(source, opts);
  return serveProgram(moved.files.get("app.sky")!, { ...opts, tree: mapTree(moved.files), entry: "app.sky" });
}

// A folder on disk with its entry read as `source`, which the test may not have written there.
function overlay(tree: Tree, entry: string, source: string): Tree {
  return { ...tree, read: (path) => (path === entry ? source : tree.read(path)) };
}
