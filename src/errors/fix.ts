// The edits of a mistake the compiler is sure how to mend, checked against the text of its file. An edit is given
// only when the file holds, at that place, what the compiler expects there; anything else gives no edit, and the
// mistake is mended by hand.
import { CompileError, type Replace } from "./errors.ts";

// Lines and columns count from 1, as a mistake's place does; a column counts the characters of the line. The end is
// the first character after what is replaced: an edit that adds nothing removes the text between. `file` is the file
// of the program an edit is in, when it is not the mistake's own: an import mended where the name is declared.
export type Edit = { line: number; col: number; endLine: number; endCol: number; text: string; file?: string };
export type Fix = { title: string; edits: Edit[] };

const WORD = /[A-Za-z0-9_]/;

// Where `old` stands on the line as a whole word: at the column, or else once after it, and not twice. A sign, as
// the `<` of `List<Order>`, stands where it is, whatever is next to it.
function wordAt(line: string, col: number, old: string): number | null {
  const edge = (at: number, inner: string) => !WORD.test(inner) || !WORD.test(line[at] ?? "");
  const whole = (at: number) => line.startsWith(old, at) && edge(at - 1, old[0]!) && edge(at + old.length, old.at(-1)!);
  if (whole(col - 1)) return col - 1;
  const found: number[] = [];
  for (let at = line.indexOf(old, col - 1); at >= 0; at = line.indexOf(old, at + 1)) if (whole(at)) found.push(at);
  return found.length === 1 ? found[0]! : null;
}

function editOf(replace: Replace, lines: string[] | null, file: string | undefined): { edit: Edit; title: string } | null {
  const line = lines?.[replace.span.line - 1];
  if (!lines || line === undefined) return null;
  if ("line" in replace) {
    // An import or a use that is whole on its line, and nothing else there.
    const rest = line.slice(replace.span.col - 1);
    if (line.slice(0, replace.span.col - 1).trim() !== "" || !/^(import|use)\s/.test(rest)) return null;
    if (rest.includes("{") !== rest.includes("}") || rest.includes("//")) return null;
    const last = replace.span.line === lines.length;
    const edit = last
      ? { line: replace.span.line, col: 1, endLine: replace.span.line, endCol: line.length + 1, text: "" }
      : { line: replace.span.line, col: 1, endLine: replace.span.line + 1, endCol: 1, text: "" };
    return { edit, title: `take away \`${rest.trim()}\`` };
  }
  for (const choice of [{ old: replace.old, text: replace.text }, ...(replace.short ? [replace.short] : [])]) {
    const at = wordAt(line, replace.span.col, choice.old);
    if (at === null) continue;
    return { edit: { line: replace.span.line, col: at + 1, endLine: replace.span.line, endCol: at + 1 + choice.old.length, text: choice.text, ...(file !== undefined ? { file } : {}) }, title: `\`${choice.old}\` to \`${choice.text}\`${file !== undefined ? ` in ${file}` : ""}` };
  }
  return null;
}

// The fix of one mistake, when every edit it asks for holds in its file; null otherwise. `linesOf` gives the lines of
// a file of the program by the name its spans carry, the entry's for none; `entry` is the entry's name.
export function fixOf(error: CompileError, linesOf: (file: string | undefined) => string[] | null, entry: string): Fix | null {
  if (!error.replace?.length) return null;
  const made = error.replace.map((replace) => {
    const file = replace.span.file;
    return editOf(replace, linesOf(file), file === error.span.file ? undefined : file ?? entry);
  });
  if (made.some((item) => item === null)) return null;
  return { title: made.map((item) => item!.title).join(", "), edits: made.map((item) => item!.edit) };
}

// The text with the edits made. Edits that overlap are not both made: the first of them is, and the others wait
// for the next check, which finds again what they mend.
export function applyEdits(text: string, edits: Edit[]): { text: string; made: Edit[] } {
  const lines = text.split("\n");
  const offset = (line: number, col: number) => {
    let at = 0;
    for (let i = 0; i < line - 1; i++) at += lines[i]!.length + 1;
    return at + col - 1;
  };
  const placed = edits.map((edit) => ({ edit, from: offset(edit.line, edit.col), to: offset(edit.endLine, edit.endCol) })).sort((a, b) => a.from - b.from);
  const kept: typeof placed = [];
  for (const item of placed) if (!kept.length || item.from >= kept.at(-1)!.to) kept.push(item);
  let out = text;
  for (const item of [...kept].reverse()) out = out.slice(0, item.from) + item.edit.text + out.slice(item.to);
  return { text: out, made: kept.map((item) => item.edit) };
}
