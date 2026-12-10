// The mistakes of a program as data: for `skelpy check --json` and for an agent through `skelpy mcp`. Each has its
// file, line, column, reason, and, when the compiler can tell, what to try, the same as a person reads them; the name
// of its kind, whose page `skelpy explain` prints; and the edits that mend it, when the compiler is sure of them.
import { CompileError, CompileErrors } from "../errors/errors.ts";
import { fixOf, type Fix } from "../errors/fix.ts";
import { kindOf } from "../errors/kinds.ts";
import { linesOf } from "../errors/render.ts";

export type Diagnostic = { file: string; line: number; col: number; reason: string; help?: string; kind?: string; fix?: Fix };

// Null when the failure is not a mistake in the program, which is a fault of skelpy and is not dressed as one.
// `source` is the text of the program's file, which the edits are checked against.
export function diagnosticsOf(err: unknown, file: string, source: string | null = null): Diagnostic[] | null {
  if (!(err instanceof CompileError)) return null;
  const all = err instanceof CompileErrors ? err.all : [err];
  const lines = source === null ? null : source.split("\n");
  return all.map((item) => {
    const kind = kindOf(item.reason);
    const fix = fixOf(item, (other) => linesOf(other, lines), file);
    return {
      file: item.span.file ?? file,
      line: item.span.line,
      col: item.span.col,
      reason: item.reason,
      ...(item.help ? { help: item.help } : {}),
      ...(kind ? { kind } : {}),
      ...(fix ? { fix } : {}),
    };
  });
}
