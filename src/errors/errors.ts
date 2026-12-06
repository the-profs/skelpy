// `file` is set on what was read from a file of a package, and the place is then in that file.
export type Span = { line: number; col: number; file?: string };

// A change the compiler is sure of: the text `old`, at the place or once on its line after it, becomes `text`, or
// else `short` when the file writes the name shorter, as a module writes its own names. It is checked against the
// file before it is given as an edit, so a place that holds something else gives none.
// `{ span, line: true }` takes away the line the place starts, when that line holds an import or a `use` whole.
export type Replace = { span: Span; old: string; text: string; short?: { old: string; text: string } } | { span: Span; line: true };

export class CompileError extends Error {
  // `reason` is the message without the place. `help` says what to try, when the compiler can tell, and `replace`
  // the edit that does it, when it is sure.
  constructor(readonly reason: string, readonly span: Span, readonly help?: string, readonly replace?: Replace[]) {
    super(`${span.file ? `${span.file}:` : ""}${span.line}:${span.col}: ${reason}`);
    this.name = "CompileError";
  }
}

// Several mistakes found in one pass. It reads as the first of them, and the command line shows all.
export class CompileErrors extends CompileError {
  constructor(readonly all: CompileError[]) {
    super(all[0]!.reason, all[0]!.span, all[0]!.help, all[0]!.replace);
  }
}

export function fail(span: Span, message: string, help?: string, replace?: Replace[]): never {
  throw new CompileError(message, span, help, replace);
}
