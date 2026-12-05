import { CompileError, CompileErrors } from "./errors.ts";

// A mistake as a person reads it: where it is, the line, a mark under the word, and what to try.
//
//   error: Item has no field lable
//     --> shop.sky:6:46
//      |
//    6 |   items[caller] <- Item { id: caller, lable: label }
//      |                                       ^^^^^
//      = help: did you mean `label`?
function one(error: CompileError, file: string, lines: string[] | null): string {
  const pad = " ".repeat(String(error.span.line).length);
  const out = [`error: ${error.reason}`, `${pad}--> ${file}:${error.span.line}:${error.span.col}`];
  const text = lines?.[error.span.line - 1];
  if (text !== undefined) {
    const shown = text.replace(/\t/g, " ").trimEnd();
    const word = /^[A-Za-z0-9_]+/.exec(shown.slice(error.span.col - 1))?.[0].length ?? 1;
    out.push(`${pad} |`, `${error.span.line} | ${shown}`, `${pad} | ${" ".repeat(Math.max(0, error.span.col - 1))}${"^".repeat(Math.max(1, word))}`);
    if (error.help) out.push(`${pad} = help: ${error.help}`);
  } else if (error.help) out.push(`${pad} = help: ${error.help}`);
  return out.join("\n");
}

// Null when the failure is not a mistake in the program. `source` is null when the lines of the error are not those of one file.
export function renderErrors(error: unknown, file: string, source: string | null): string | null {
  if (!(error instanceof CompileError)) return null;
  const all = error instanceof CompileErrors ? error.all : [error];
  const lines = source === null ? null : source.split("\n");
  const body = all.map((item) => one(item, file, lines)).join("\n\n");
  return all.length > 1 ? `${body}\n\n${all.length} errors` : body;
}
