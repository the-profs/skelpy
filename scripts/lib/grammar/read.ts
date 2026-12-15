// The grammar of docs/spec/grammar.md as it is written: its rules, read from its blocks of `ebnf`. The notation is
// the one that file says.

// A part of a rule as written. `gap` is the mark before it in a sequence: `~` for the same line, `/` for a later one.
export type Written =
  | { k: "lit"; s: string; prefix?: boolean }
  | { k: "class"; ranges: [number, number][]; negated: boolean }
  | { k: "ref"; name: string; args: Written[] }
  | { k: "nothing" }
  | { k: "inline"; of: Written }
  | { k: "diff"; base: Written; minus: Written }
  | { k: "alt"; items: Written[] }
  | { k: "seq"; items: Written[] }
  | { k: "rep"; op: "?" | "*" | "+"; item: Written }
  | { k: "gap"; mark: "~" | "/"; item: Written };

// `exact` is a rule of characters, `:=`, whose parts follow each other with nothing between them.
export type WrittenRule = { name: string; params: string[]; exact: boolean; body: Written; line: number };

export function readGrammar(markdown: string): Map<string, WrittenRule> {
  const rules = new Map<string, WrittenRule>();
  const lines = markdown.split("\n");
  let inBlock = false;
  let current: { text: string; line: number } | null = null;
  const flush = () => {
    if (!current) return;
    const rule = readRule(current.text, current.line);
    if (rules.has(rule.name)) throw new Error(`grammar.md:${current.line}: ${rule.name} is written twice`);
    rules.set(rule.name, rule);
    current = null;
  };
  lines.forEach((raw, index) => {
    if (raw.startsWith("```")) {
      if (inBlock) flush();
      inBlock = !inBlock && raw.trim() === "```ebnf";
      return;
    }
    if (!inBlock) return;
    const line = stripComment(raw);
    if (!line.trim()) return;
    if (/^\s/.test(line)) {
      if (!current) throw new Error(`grammar.md:${index + 1}: a line that goes on a rule follows one`);
      current.text += ` ${line.trim()}`;
      return;
    }
    flush();
    current = { text: line, line: index + 1 };
  });
  if (inBlock) throw new Error("grammar.md: a block of ebnf is not closed");
  return rules;
}

// A comment starts at a `#` that is not inside a text or a set of characters.
function stripComment(line: string): string {
  let quoted = false;
  let set = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i]!;
    if (ch === "\\" && (quoted || set)) {
      i++;
      continue;
    }
    if (!set && ch === '"') quoted = !quoted;
    else if (!quoted && ch === "[") set = true;
    else if (set && ch === "]") set = false;
    else if (!quoted && !set && ch === "#") return line.slice(0, i);
  }
  return line;
}

// `close` is a `(` written right after what comes before it: after a name, it gives the rule its rules.
type Token = { k: "name" | "lit" | "class" | "sym"; s: string; ranges?: [number, number][]; negated?: boolean; close?: boolean };

function readRule(text: string, line: number): WrittenRule {
  const head = /^([a-z_][a-z0-9_]*)(?:\(([a-z_][a-z0-9_]*(?:,\s*[a-z_][a-z0-9_]*)*)\))?\s*(:=|=)\s*/.exec(text);
  if (!head) throw new Error(`grammar.md:${line}: a rule starts with its name, then = or :=`);
  const tokens = tokenize(text.slice(head[0].length), line);
  const reader = new Reader(tokens, line);
  const body = reader.alternatives();
  reader.end();
  return { name: head[1]!, params: head[2] ? head[2].split(",").map((p) => p.trim()) : [], exact: head[3] === ":=", body, line };
}

function tokenize(text: string, line: number): Token[] {
  const out: Token[] = [];
  let i = 0;
  while (i < text.length) {
    const ch = text[i]!;
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    if (/[A-Za-z_]/.test(ch)) {
      const m = /^[A-Za-z_][A-Za-z0-9_]*/.exec(text.slice(i))!;
      out.push({ k: "name", s: m[0] });
      i += m[0].length;
      continue;
    }
    if (ch === '"') {
      let s = "";
      i++;
      while (i < text.length && text[i] !== '"') {
        if (text[i] === "\\") {
          const [cp, used] = escape(text, i, line);
          s += String.fromCodePoint(cp);
          i += used;
        } else s += text[i++];
      }
      if (text[i] !== '"') throw new Error(`grammar.md:${line}: a text is not closed`);
      i++;
      out.push({ k: "lit", s });
      continue;
    }
    if (ch === "[") {
      i++;
      const negated = text[i] === "^";
      if (negated) i++;
      const chars: number[] = [];
      const ranges: [number, number][] = [];
      let first = true;
      while (i < text.length && (text[i] !== "]" || first)) {
        first = false;
        let cp: number;
        if (text[i] === "\\") {
          const [c, used] = escape(text, i, line);
          cp = c;
          i += used;
        } else cp = text.codePointAt(i++)!;
        if (text[i] === "-" && text[i + 1] !== "]") {
          i++;
          let to: number;
          if (text[i] === "\\") {
            const [c, used] = escape(text, i, line);
            to = c;
            i += used;
          } else to = text.codePointAt(i++)!;
          ranges.push([cp, to]);
        } else chars.push(cp);
      }
      if (text[i] !== "]") throw new Error(`grammar.md:${line}: a set of characters is not closed`);
      i++;
      for (const c of chars) ranges.push([c, c]);
      out.push({ k: "class", s: "", ranges, negated });
      continue;
    }
    if (text.startsWith("...", i)) {
      out.push({ k: "sym", s: "..." });
      i += 3;
      continue;
    }
    if ("()|?*+-~/,".includes(ch)) {
      out.push({ k: "sym", s: ch, close: i > 0 && !/\s/.test(text[i - 1]!) });
      i++;
      continue;
    }
    throw new Error(`grammar.md:${line}: ${ch} is not of the notation`);
  }
  return out;
}

function escape(text: string, i: number, line: number): [number, number] {
  const n = text[i + 1];
  const simple: Record<string, number> = { n: 10, r: 13, t: 9, "\\": 92, '"': 34, "]": 93, "[": 91, "-": 45, "^": 94 };
  if (n !== undefined && n in simple) return [simple[n]!, 2];
  const u = /^\\u\{([0-9A-Fa-f]+)\}/.exec(text.slice(i));
  if (u) return [parseInt(u[1]!, 16), u[0].length];
  throw new Error(`grammar.md:${line}: \\${n} is not an escape of the notation`);
}

class Reader {
  private i = 0;
  constructor(private readonly tokens: Token[], private readonly line: number) {}

  private peek(): Token | undefined {
    return this.tokens[this.i];
  }

  private isSym(s: string): boolean {
    const t = this.peek();
    return t?.k === "sym" && t.s === s;
  }

  private expect(s: string) {
    if (!this.isSym(s)) throw new Error(`grammar.md:${this.line}: expected ${s}`);
    this.i++;
  }

  end() {
    if (this.i < this.tokens.length) throw new Error(`grammar.md:${this.line}: unexpected ${this.tokens[this.i]!.s}`);
  }

  alternatives(): Written {
    const items = [this.sequence()];
    while (this.isSym("|")) {
      this.i++;
      items.push(this.sequence());
    }
    return items.length === 1 ? items[0]! : { k: "alt", items };
  }

  private sequence(): Written {
    const items: Written[] = [];
    for (;;) {
      const t = this.peek();
      if (!t || (t.k === "sym" && (t.s === "|" || t.s === ")" || t.s === ","))) break;
      if (t.k === "sym" && (t.s === "~" || t.s === "/")) {
        this.i++;
        items.push({ k: "gap", mark: t.s, item: this.difference() });
        continue;
      }
      items.push(this.difference());
    }
    if (!items.length) throw new Error(`grammar.md:${this.line}: an empty choice`);
    return items.length === 1 ? items[0]! : { k: "seq", items };
  }

  private difference(): Written {
    const base = this.repeated();
    if (!this.isSym("-")) return base;
    this.i++;
    return { k: "diff", base, minus: this.repeated() };
  }

  private repeated(): Written {
    let item = this.primary();
    while (this.isSym("?") || this.isSym("*") || this.isSym("+")) {
      item = { k: "rep", op: this.peek()!.s as "?" | "*" | "+", item };
      this.i++;
    }
    return item;
  }

  private primary(): Written {
    const t = this.peek();
    if (!t) throw new Error(`grammar.md:${this.line}: a rule ends too soon`);
    this.i++;
    if (t.k === "lit") {
      if (this.isSym("...")) {
        this.i++;
        return { k: "lit", s: t.s, prefix: true };
      }
      return { k: "lit", s: t.s };
    }
    if (t.k === "class") return { k: "class", ranges: t.ranges!, negated: t.negated! };
    if (t.k === "sym" && t.s === "(") {
      const inner = this.alternatives();
      this.expect(")");
      return inner;
    }
    if (t.k === "name") {
      if (t.s === "NOTHING") return { k: "nothing" };
      const args: Written[] = [];
      if (this.isSym("(") && this.peek()!.close) {
        this.i++;
        for (;;) {
          args.push(this.alternatives());
          if (this.isSym(",")) {
            this.i++;
            continue;
          }
          break;
        }
        this.expect(")");
      }
      if (t.s === "inline") {
        if (args.length !== 1) throw new Error(`grammar.md:${this.line}: inline takes one rule`);
        return { k: "inline", of: args[0]! };
      }
      return { k: "ref", name: t.s, args };
    }
    throw new Error(`grammar.md:${this.line}: unexpected ${t.s}`);
  }
}
