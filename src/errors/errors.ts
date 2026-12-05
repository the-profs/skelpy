// `file` is set on what was read from a file of a package, and the place is then in that file.
export type Span = { line: number; col: number; file?: string };

export class CompileError extends Error {
  // `reason` is the message without the place. `help` says what to try, when the compiler can tell.
  constructor(readonly reason: string, readonly span: Span, readonly help?: string) {
    super(`${span.file ? `${span.file}:` : ""}${span.line}:${span.col}: ${reason}`);
    this.name = "CompileError";
  }
}

// Several mistakes found in one pass. It reads as the first of them, and the command line shows all.
export class CompileErrors extends CompileError {
  constructor(readonly all: CompileError[]) {
    super(all[0]!.reason, all[0]!.span, all[0]!.help);
  }
}

export function fail(span: Span, message: string, help?: string): never {
  throw new CompileError(message, span, help);
}
