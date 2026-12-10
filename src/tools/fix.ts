// `skelpy check --fix`: the edits the compiler is sure of, made in the program's files, and the program checked
// again, until it compiles or no sure edit is left. Only the program's own files are written, never a package's,
// and each keeps its byte order mark and its line endings.
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "fs";
import { basename, dirname, join, resolve } from "path";
import { diskTree, programUnits, resolveProgram } from "../package/package.ts";
import { moveToViews } from "./views.ts";
import { readSource } from "../syntax/source.ts";
import { applyEdits, type Edit } from "../errors/fix.ts";
import { diagnosticsOf } from "./diagnostics.ts";

export type Made = { file: string; line: number; col: number; title: string };

// At most so many rounds: a round mends what it can, and the next check may find a mistake that one hid.
const ROUNDS = 10;

// `notes` says what a screen moved to a view could not keep as it was.
export function fixProgram(path: string): { made: Made[]; ok: boolean; notes: string[] } {
  const dir = dirname(resolve(path));
  const entry = basename(path);
  const made: Made[] = [];
  // The screens of nodes moved first, since a program that has them does not compile, then the sure edits: an import
  // only the screens used, and the program's own mistakes.
  const notes = moveScreens(dir, entry, made);
  const done = rounds(path, dir, entry, made);
  return { ...done, notes };
}

// Screens and components written with nodes are moved to views (docs/design/views.md), and the program becomes a
// folder with a sky.json.
function moveScreens(dir: string, entry: string, made: Made[]): string[] {
  const tree = diskTree(dir);
  const source = readSource(readFileSync(join(dir, entry), "utf8"));
  if (!existsSync(join(dir, "sky.json"))) {
    // The folder becomes the program's, so a program of one file among others is moved to a folder of its own first.
    let mine: Set<string>;
    try {
      mine = new Set(programUnits(source, tree, entry).files.keys());
    } catch {
      mine = new Set([entry]);
    }
    mine.add(entry);
    // A file of tests is its module's: `courses.test.sky` of `courses.sky`.
    const others = readdirSync(dir).filter((name) => name.endsWith(".sky") && !mine.has(name) && !mine.has(name.replace(/\.test\.sky$/, ".sky")));
    if (others.length && moveable(source, tree, entry)) {
      throw new Error(`${entry} shares its folder with ${others.join(", ")}, and its screens become files of its folder: move it to a folder of its own first`);
    }
  }
  const moved = moveToViews(tree, entry, basename(dir));
  for (const [file, text] of moved.files) {
    const full = join(dir, ...file.split("/"));
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, text);
    made.push({ file, line: 1, col: 1, title: file.endsWith(".skyview") ? "a screen or a component written as a view" : file.endsWith(".sky") ? "its screens and components moved to views" : `written for the views` });
  }
  return moved.notes;
}

function moveable(source: string, tree: ReturnType<typeof diskTree>, entry: string): boolean {
  try {
    return programUnits(source, tree, entry).units.some((unit) => unit.items.some((item) => item.k === "old-screen" || item.k === "old-component"));
  } catch {
    return false;
  }
}

function rounds(path: string, dir: string, entry: string, made: Made[]): { made: Made[]; ok: boolean } {
  for (let round = 0; round < ROUNDS; round++) {
    const source = readSource(readFileSync(path, "utf8"));
    let errors;
    try {
      resolveProgram(source, dir, entry);
      return { made, ok: true };
    } catch (err) {
      errors = diagnosticsOf(err, entry, source);
      if (!errors) throw err;
    }
    // The edits of each file of the program: the entry and its modules. A file of a package, also one required by
    // its path inside the program's folder, is not the program's to change.
    const mine = new Set([entry]);
    try {
      for (const file of programUnits(source, dir, entry).files.keys()) mine.add(file);
    } catch {
      // The modules could not all be read; the entry is still the program's.
    }
    const byFile = new Map<string, { edits: Edit[]; titles: Map<Edit, string> }>();
    // An edit is in its mistake's file, or in the file it names, where a name is declared; a fix is made whole or not
    // at all, so one with an edit in a file that is not the program's is left.
    for (const error of errors) {
      if (!error.fix || !error.fix.edits.every((edit) => mine.has(edit.file ?? error.file))) continue;
      for (const edit of error.fix.edits) {
        const file = edit.file ?? error.file;
        const one = byFile.get(file) ?? { edits: [] as Edit[], titles: new Map<Edit, string>() };
        one.edits.push(edit);
        one.titles.set(edit, error.fix.title);
        byFile.set(file, one);
      }
    }
    if (byFile.size === 0) return { made, ok: false };
    let changed = false;
    for (const [file, { edits, titles }] of byFile) {
      const full = join(dir, ...file.split("/"));
      if (!existsSync(full)) continue;
      const raw = readFileSync(full, "utf8");
      const bom = raw.charCodeAt(0) === 0xfeff ? "\uFEFF" : "";
      const crlf = raw.includes("\r\n");
      const done = applyEdits(readSource(raw), edits);
      if (done.made.length === 0) continue;
      const text = crlf ? done.text.replace(/\n/g, "\r\n") : done.text;
      writeFileSync(full, bom + text);
      changed = true;
      // Only what was made is said: an edit that overlapped another waits for the next round.
      for (const edit of done.made) made.push({ file, line: edit.line, col: edit.col, title: titles.get(edit)! });
    }
    if (!changed) return { made, ok: false };
  }
  return { made, ok: false };
}
