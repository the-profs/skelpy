// The mistakes of a program as data: for `skelpy check --json` and for an agent through `skelpy mcp`. Each has its
// file, line, column, reason, and, when the compiler can tell, what to try, the same as a person reads them.
import { CompileError, CompileErrors } from "../errors/errors.ts";

export type Diagnostic = { file: string; line: number; col: number; reason: string; help?: string };

// Null when the failure is not a mistake in the program, which is a fault of skelpy and is not dressed as one.
export function diagnosticsOf(err: unknown, file: string): Diagnostic[] | null {
  if (!(err instanceof CompileError)) return null;
  const all = err instanceof CompileErrors ? err.all : [err];
  return all.map((item) => ({
    file: item.span.file ?? file,
    line: item.span.line,
    col: item.span.col,
    reason: item.reason,
    ...(item.help ? { help: item.help } : {}),
  }));
}
