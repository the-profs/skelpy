export type Span = { line: number; col: number };

export class CompileError extends Error {
  constructor(message: string, readonly span: Span) {
    super(`${span.line}:${span.col}: ${message}`);
    this.name = "CompileError";
  }
}

export function fail(span: Span, message: string): never {
  throw new CompileError(message, span);
}
