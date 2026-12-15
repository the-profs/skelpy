import { CompileError, type Span } from "../errors/errors.ts";
import { INT_MAX } from "../value/value.ts";

export type Tok =
  | { k: "id"; s: string; span: Span }
  | { k: "kw"; s: string; span: Span }
  | { k: "num"; n: bigint; span: Span }
  // `parts` is the text and its holes: `"{n} left"` is a hole `n`, at its own place in the file, then ` left`.
  // `end` is the line it ends on, as a text may run over lines.
  | { k: "str"; s: string; parts: StrPart[]; span: Span; end: number }
  | { k: "sym"; s: string; span: Span }
  | { k: "eof"; span: Span };

export type StrPart = { k: "lit"; s: string } | { k: "hole"; src: string; span: Span };

// What a backslash may stand for in a text. Anything else after it is a mistake, not a letter dropped.
const ESCAPES: Record<string, string> = { n: "\n", t: "\t", "\\": "\\", '"': '"', "{": "{", "}": "}" };

export const KEYWORDS: ReadonlySet<string> = new Set([
  "shared", "local", "presence", "secret", "pure", "effect", "view", "message", "screen", "sees", "flow",
  "if", "else", "for", "in", "preview", "tell", "live", "test", "expect", "history", "session", "close",
  "as", "not", "and", "or", "true", "false", "allow", "anyone", "reject", "record", "let", "drop", "export",
  "use", "component", "forgotten", "failure", "enum", "migrate", "personal", "none", "some", "is", "after",
  "stop", "every", "gate", "forget", "declassify", "replica", "go", "back", "pending",
]);

// `key`, `limit`, `sort`, `where`, `locks`, `at`, and `queue` are words only where they stand in a
// form, and names everywhere else, so a record may have a field `key` or `limit`.
// The words of a screen are names everywhere else: `text`, `row`, and `check` are fields and parameters as often
// as they are nodes, so they are read as words only where a node of a screen, or an option of an input, starts.
export const UI_WORDS: ReadonlySet<string> = new Set(["column", "row", "text", "button", "input", "scroll", "table", "cell", "layer", "form"]);


// `file` is the file the text is from when it is not the program's own, so an error in a package names it. `at` is
// where the text starts in that file, for a hole of a string, which is lexed at its own place.
export function lex(source: string, file?: string, at?: Span): Tok[] {
  const out: Tok[] = [];
  let i = 0;
  let line = at?.line ?? 1;
  let col = at?.col ?? 1;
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
      let lit = "";
      const parts: StrPart[] = [];
      while (i < source.length && source[i] !== '"') {
        const c = source[i]!;
        if (c === "\\") {
          const n = source[i + 1] ?? "";
          const meant = ESCAPES[n];
          if (meant === undefined) throw new CompileError(`\\${n} is not an escape: a text knows \\n, \\t, \\\\, \\", \\{, and \\}`, span());
          s += meant;
          lit += meant;
          bump("\\");
          bump(n);
          i += 2;
          continue;
        }
        if (c === "{") {
          // A hole runs to its closing brace, and is lexed again later at this place.
          const open = span();
          bump(c);
          i++;
          const from = span();
          let depth = 1;
          let src = "";
          let quoted = false;
          while (i < source.length && source[i] !== '"') {
            const d = source[i]!;
            // A text inside a hole has its quotes escaped, as in `"{name + \"!\"}"`. Each `\"` is two characters of
            // the file, so it stays two in the hole, a space before an opening quote and after a closing one, and a
            // mistake in the hole is placed at its column in the file.
            if (d === "\\" && source[i + 1] === '"') {
              src += quoted ? '" ' : ' "';
              quoted = !quoted;
              bump(d);
              bump('"');
              i += 2;
              continue;
            }
            if (d === "{") depth++;
            if (d === "}" && --depth === 0) break;
            src += d;
            bump(d);
            i++;
          }
          if (depth > 0) throw new CompileError("a { in a text is not closed", open, "close it with }, or write \\{ for a brace");
          bump("}");
          i++;
          if (lit) parts.push({ k: "lit", s: lit });
          lit = "";
          parts.push({ k: "hole", src, span: from });
          s += `{${src}}`;
          continue;
        }
        if (c === "}") throw new CompileError("a } in a text closes nothing", span(), "write \\} for a brace");
        s += c;
        lit += c;
        bump(c);
        i++;
      }
      if (source[i] !== '"') throw new CompileError("unterminated string", start);
      i++;
      col++;
      if (lit) parts.push({ k: "lit", s: lit });
      out.push({ k: "str", s, parts, span: start, end: line });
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
    if (two === "<-" || two === "->" || two === "==" || two === "!=" || two === "<=" || two === ">=") {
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
