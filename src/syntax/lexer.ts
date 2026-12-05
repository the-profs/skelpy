import { CompileError, type Span } from "../errors/errors.ts";
import { INT_MAX } from "../value/value.ts";

export type Tok =
  | { k: "id"; s: string; span: Span }
  | { k: "kw"; s: string; span: Span }
  | { k: "num"; n: bigint; span: Span }
  | { k: "str"; s: string; span: Span }
  | { k: "sym"; s: string; span: Span }
  | { k: "eof"; span: Span };

const KEYWORDS = new Set([
  "shared", "local", "presence", "secret", "pure", "effect", "view", "message", "screen", "sees",
  "flow", "limit", "key", "if", "else", "for", "in", "preview", "tell", "live", "test",
  "expect", "history", "session", "close", "as", "not", "and", "or", "true", "false",
  "allow", "anyone", "reject", "record", "let", "drop", "export", "use", "component",
  "pending", "forgotten", "failure", "enum", "migrate", "personal", "none", "some", "is", "where", "sort",
  "after", "stop", "every", "gate", "locks", "at", "queue", "forget", "declassify", "replica",
  "column", "row", "text", "button", "input", "scroll", "table", "cell", "go", "layer",
  "check", "hint", "placeholder", "back",
]);

// `file` is the file the text is from when it is not the program's own, so an error in a package names it.
export function lex(source: string, file?: string): Tok[] {
  const out: Tok[] = [];
  let i = 0;
  let line = 1;
  let col = 1;
  const span = (): Span => (file === undefined ? { line, col } : { line, col, file });
  const bump = (ch: string) => {
    if (ch === "\n") {
      line++;
      col = 1;
    } else col++;
  };
  while (i < source.length) {
    const ch = source[i]!;
    if (ch === " " || ch === "\t" || ch === "\r" || ch === "\n") {
      bump(ch);
      i++;
      continue;
    }
    if (ch === "/" && source[i + 1] === "/") {
      while (i < source.length && source[i] !== "\n") {
        bump(source[i]!);
        i++;
      }
      continue;
    }
    const start = span();
    if (ch === '"') {
      i++;
      col++;
      let s = "";
      while (i < source.length && source[i] !== '"') {
        if (source[i] === "\\") {
          const n = source[i + 1] ?? "";
          s += n === "n" ? "\n" : n;
          bump("\\");
          bump(n);
          i += 2;
          continue;
        }
        s += source[i];
        bump(source[i]!);
        i++;
      }
      if (source[i] !== '"') throw new CompileError("unterminated string", start);
      i++;
      col++;
      out.push({ k: "str", s, span: start });
      continue;
    }
    if (ch >= "0" && ch <= "9") {
      let n = 0n;
      while (i < source.length && source[i]! >= "0" && source[i]! <= "9") {
        n = n * 10n + BigInt(source[i]!);
        bump(source[i]!);
        i++;
      }
      if (n > INT_MAX) throw new CompileError(`${n} is larger than an Int holds, ${INT_MAX}`, start);
      out.push({ k: "num", n, span: start });
      continue;
    }
    if (/[A-Za-z_]/.test(ch)) {
      let s = "";
      while (i < source.length && /[A-Za-z0-9_]/.test(source[i]!)) {
        s += source[i];
        bump(source[i]!);
        i++;
      }
      out.push({ k: KEYWORDS.has(s) ? "kw" : "id", s, span: start });
      continue;
    }
    const two = source.slice(i, i + 2);
    if (two === "<-" || two === "->" || two === "==" || two === "!=") {
      out.push({ k: "sym", s: two, span: start });
      bump(two[0]!);
      bump(two[1]!);
      i += 2;
      continue;
    }
    out.push({ k: "sym", s: ch, span: start });
    bump(ch);
    i++;
  }
  out.push({ k: "eof", span: span() });
  return out;
}
