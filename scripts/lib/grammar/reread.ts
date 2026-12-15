// The published grammars read back, as GBNF and as Lark write them, into the rules they hold, so the tests can see
// that a file says what the specification makes, character for character.
import { effective, type Node } from "./core.ts";

// The rules a published grammar holds, by their names as it writes them.
export function rereadGbnf(text: string): Map<string, Node> {
  return reread(text, "::=", (body, i) => setAt(body, i, "gbnf"));
}

// The rules of the Lark grammar, and its terminals, each with its pattern as it is written.
export function rereadLark(text: string): { rules: Map<string, Node>; terminals: Map<string, string> } {
  const terminals = new Map<string, string>();
  const rest: string[] = [];
  for (const line of text.split("\n")) {
    const terminal = /^([A-Z][A-Z0-9_]*): \/(.*)\/$/.exec(line);
    if (terminal) terminals.set(terminal[1]!, terminal[2]!);
    else rest.push(line);
  }
  const rules = reread(rest.join("\n"), ":", (body, i) => {
    if (body[i] !== "/" || body[i + 1] !== "[") throw new Error(`a pattern of this grammar is one set: ${body.slice(i, i + 20)}`);
    const [node, end] = setAt(body, i + 1, "lark");
    if (body[end] !== "/") throw new Error("a pattern is not closed");
    return [node, end + 1];
  });
  // The rules named with `_` are parts of the rules that name them, put back where they are named.
  const put = (node: Node): Node => {
    switch (node.k) {
      case "ref":
        return node.name.startsWith("_") ? put(rules.get(node.name)!) : node;
      case "seq":
      case "alt":
        return { k: node.k, items: node.items.map(put) };
      case "rep":
        return { ...node, item: put(node.item) };
      default:
        return node;
    }
  };
  const kept = [...rules].filter(([name]) => !name.startsWith("_"));
  return { rules: new Map(kept.map(([name, body]) => [name, put(body)])), terminals };
}

function reread(text: string, operator: string, pattern: (body: string, i: number) => [Node, number]): Map<string, Node> {
  const rules = new Map<string, Node>();
  for (const line of text.split("\n")) {
    if (!line.trim() || line.startsWith("#")) continue;
    // GBNF writes ` ::= ` after a rule's name, and Lark `: `.
    const said = operator === ":" ? ": " : ` ${operator} `;
    const at = line.indexOf(said);
    if (at < 0) throw new Error(`not a rule: ${line.slice(0, 40)}`);
    const name = line.slice(0, at);
    const body = line.slice(at + said.length);
    const reader = new Reader(body, pattern);
    rules.set(name, reader.all());
  }
  return rules;
}

function escaped(text: string, i: number): [number, number] {
  const n = text[i + 1]!;
  const simple: Record<string, number> = { n: 10, r: 13, t: 9 };
  if (n in simple) return [simple[n]!, i + 2];
  if (n === "x") return [parseInt(text.slice(i + 2, i + 4), 16), i + 4];
  if (n === "u") return [parseInt(text.slice(i + 2, i + 6), 16), i + 6];
  if (n === "U") return [parseInt(text.slice(i + 2, i + 10), 16), i + 10];
  return [n.codePointAt(0)!, i + 1 + n.length];
}

// A set at `[`, as GBNF or Python's patterns read it; the place after its `]`.
function setAt(text: string, i: number, form: "gbnf" | "lark"): [Node, number] {
  let at = i + 1;
  const negated = text[at] === "^";
  if (negated) at++;
  const ranges: [number, number][] = [];
  const one = (): number => {
    if (text[at] === "\\") {
      const [cp, next] = escaped(text, at);
      at = next;
      return cp;
    }
    const cp = text.codePointAt(at)!;
    at += String.fromCodePoint(cp).length;
    return cp;
  };
  while (text[at] !== "]") {
    if (at >= text.length) throw new Error(`a set is not closed (${form})`);
    const a = one();
    if (text[at] === "-" && text[at + 1] !== "]") {
      at++;
      ranges.push([a, one()]);
    } else ranges.push([a, a]);
  }
  return [{ k: "class", ranges: effective(ranges, negated), negated: false }, at + 1];
}

class Reader {
  private i = 0;
  constructor(private readonly text: string, private readonly pattern: (body: string, i: number) => [Node, number]) {}

  all(): Node {
    const node = this.alternatives();
    this.space();
    if (this.i < this.text.length) throw new Error(`unexpected ${this.text.slice(this.i, this.i + 20)}`);
    return node;
  }

  private space() {
    while (this.text[this.i] === " ") this.i++;
  }

  private alternatives(): Node {
    const items = [this.sequence()];
    this.space();
    while (this.text[this.i] === "|") {
      this.i++;
      items.push(this.sequence());
      this.space();
    }
    return items.length === 1 ? items[0]! : { k: "alt", items };
  }

  private sequence(): Node {
    const items: Node[] = [];
    for (;;) {
      this.space();
      const ch = this.text[this.i];
      if (ch === undefined || ch === "|" || ch === ")") break;
      items.push(this.repeated());
    }
    return items.length === 1 ? items[0]! : { k: "seq", items };
  }

  private repeated(): Node {
    let node = this.primary();
    while (this.text[this.i] === "?" || this.text[this.i] === "*" || this.text[this.i] === "+") {
      node = { k: "rep", op: this.text[this.i] as "?" | "*" | "+", item: node };
      this.i++;
    }
    return node;
  }

  private primary(): Node {
    const ch = this.text[this.i]!;
    if (ch === "(") {
      this.i++;
      const inner = this.alternatives();
      if (this.text[this.i] !== ")") throw new Error("a group is not closed");
      this.i++;
      return inner;
    }
    if (ch === '"') {
      let s = "";
      this.i++;
      while (this.text[this.i] !== '"') {
        if (this.text[this.i] === "\\") {
          const [cp, next] = escaped(this.text, this.i);
          s += String.fromCodePoint(cp);
          this.i = next;
        } else s += this.text[this.i++];
      }
      this.i++;
      return { k: "lit", s };
    }
    if (ch === "[" || ch === "/") {
      const [node, end] = this.pattern(this.text, this.i);
      this.i = end;
      return node;
    }
    const m = /^[A-Za-z0-9_-]+/.exec(this.text.slice(this.i));
    if (!m) throw new Error(`unexpected ${this.text.slice(this.i, this.i + 20)}`);
    this.i += m[0].length;
    return { k: "ref", name: m[0] };
  }
}
