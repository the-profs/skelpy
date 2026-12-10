import { CompileError, CompileErrors } from "./errors.ts";
import { fixOf } from "./fix.ts";
import { kindOf } from "./kinds.ts";

// A mistake as a person reads it: where it is, the line, a mark under the word, and what to try.
//
//   error: Item has no field lable
//     --> shop.sky:6:46
//      |
//    6 |   items[caller] <- Item { id: caller, lable: label }
//      |                                       ^^^^^
//      = help: did you mean `label`?
// The text of each file of a package that was read, by the name its spans carry, so that an error in one is shown
// with its own line.
const packageSources = new Map<string, string[]>();

export function rememberSource(file: string, text: string) {
  packageSources.set(file, text.split("\n"));
}

// The lines of the file a mistake is in: the program's own, or a file of a module or a package that was read.
export function linesOf(file: string | undefined, programLines: string[] | null): string[] | null {
  return file ? packageSources.get(file) ?? null : programLines;
}

// Where a person reads the page of a kind of mistake: `skelpy explain` on the command line, the documentation an
// agent asks for through `skelpy mcp`. The fix is made by `skelpy check --fix`, or by the agent from the edits.
export type Pointers = { see: (kind: string) => string; fix: string };
const COMMAND: Pointers = { see: (kind) => `skelpy explain ${kind}`, fix: "skelpy check --fix makes it" };

function one(error: CompileError, programFile: string, programLines: string[] | null, pointers: Pointers): string {
  const file = error.span.file ?? programFile;
  const lines = linesOf(error.span.file, programLines);
  const pad = " ".repeat(String(error.span.line).length);
  const out = [`error: ${error.reason}`, `${pad}--> ${file}:${error.span.line}:${error.span.col}`];
  const text = lines?.[error.span.line - 1];
  if (text !== undefined) {
    const shown = text.replace(/\t/g, " ").trimEnd();
    const word = /^[A-Za-z0-9_]+/.exec(shown.slice(error.span.col - 1))?.[0].length ?? 1;
    out.push(`${pad} |`, `${error.span.line} | ${shown}`, `${pad} | ${" ".repeat(Math.max(0, error.span.col - 1))}${"^".repeat(Math.max(1, word))}`);
    if (error.help) out.push(`${pad} = help: ${error.help}`);
  } else if (error.help) out.push(`${pad} = help: ${error.help}`);
  const fix = fixOf(error, (other) => linesOf(other, programLines), programFile);
  if (fix) out.push(`${pad} = fix: ${fix.title}; ${pointers.fix}`);
  const kind = kindOf(error.reason);
  if (kind) out.push(`${pad} = see: ${pointers.see(kind)}`);
  return out.join("\n");
}

// Null when the failure is not a mistake in the program. `source` is null when the lines of the error are not those of one file.
export function renderErrors(error: unknown, file: string, source: string | null, pointers: Pointers = COMMAND): string | null {
  if (!(error instanceof CompileError)) return null;
  const all = error instanceof CompileErrors ? error.all : [error];
  const lines = source === null ? null : source.split("\n");
  const body = all.map((item) => one(item, file, lines, pointers)).join("\n\n");
  return all.length > 1 ? `${body}\n\n${all.length} errors` : body;
}
