// `skelpy check --fix`: the edits the compiler is sure of, made in the program's files, and the program checked
// again, until it compiles or no sure edit is left. Only the program's own files are written, never a package's,
// and each keeps its byte order mark and its line endings.
import { existsSync, readFileSync, writeFileSync } from "fs";
import { basename, dirname, join, resolve } from "path";
import { programUnits, resolveProgram } from "../package/package.ts";
import { readSource } from "../syntax/source.ts";
import { applyEdits, type Edit } from "../errors/fix.ts";
import { diagnosticsOf } from "./diagnostics.ts";

export type Made = { file: string; line: number; col: number; title: string };

// At most so many rounds: a round mends what it can, and the next check may find a mistake that one hid.
const ROUNDS = 10;

export function fixProgram(path: string): { made: Made[]; ok: boolean } {
  const dir = dirname(resolve(path));
  const entry = basename(path);
  const made: Made[] = [];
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
    for (const error of errors) {
      if (!error.fix || !mine.has(error.file)) continue;
      const one = byFile.get(error.file) ?? { edits: [] as Edit[], titles: new Map<Edit, string>() };
      for (const edit of error.fix.edits) {
        one.edits.push(edit);
        one.titles.set(edit, error.fix.title);
      }
      byFile.set(error.file, one);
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
