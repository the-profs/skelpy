// The published grammars: GBNF, which llama.cpp reads, one for each kind of file, and Lark, one for all three. Both
// are the rules of the core as they are, so a decoder held by either takes what the recognizer takes.
import { effective, MAX_CODE_POINT, type Core, type Node } from "./core.ts";

const HEAD = (form: string) =>
  [
    `# The grammar of Skelpy, as ${form}. Made by scripts/grammar.ts from docs/spec/grammar.md, which is where it is`,
    "# written; do not change this file, change that one. A text this grammar takes parses, but for the rules the",
    "# specification lists as held by the compiler.",
  ].join("\n");

// The rules a rule reaches, in the order they are first named from it.
export function reached(core: Core, entries: string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const visit = (node: Node) => {
    if (node.k === "ref") {
      if (!seen.has(node.name)) {
        seen.add(node.name);
        out.push(node.name);
        visit(core.rules.get(node.name)!);
      }
    } else if (node.k === "seq" || node.k === "alt") node.items.forEach(visit);
    else if (node.k === "rep") visit(node.item);
  };
  for (const entry of entries) visit({ k: "ref", name: entry });
  return out;
}

// A part without the empty: a choice of nothing becomes a part that may be left out.
export function plain(node: Node): Node | null {
  switch (node.k) {
    case "empty":
      return null;
    case "seq": {
      const items = node.items.map(plain).filter((item): item is Node => item !== null);
      return items.length === 0 ? null : items.length === 1 ? items[0]! : { k: "seq", items };
    }
    case "alt": {
      const items = node.items.map(plain);
      const kept = items.filter((item): item is Node => item !== null);
      if (!kept.length) return null;
      const body: Node = kept.length === 1 ? kept[0]! : { k: "alt", items: kept };
      return kept.length < items.length ? { k: "rep", op: "?", item: body } : body;
    }
    case "rep": {
      const item = plain(node.item);
      if (item === null) return null;
      // `(x?)*` is `x*`, and `(x?)?` is `x?`.
      if (item.k === "rep" && item.op === "?") return { k: "rep", op: node.op === "+" ? "*" : node.op, item: item.item };
      return { k: "rep", op: node.op, item };
    }
    default:
      return node;
  }
}

export type Form = {
  name: (rule: string) => string;
  lit: (s: string) => string;
  cls: (ranges: [number, number][], negated: boolean) => string;
};

function write(node: Node, form: Form, inside: "top" | "seq" | "rep" = "top"): string {
  switch (node.k) {
    case "lit":
      return form.lit(node.s);
    case "class":
      return form.cls(node.ranges, node.negated);
    case "ref":
      return form.name(node.name);
    case "seq": {
      const text = node.items.map((item) => write(item, form, "seq")).join(" ");
      return inside === "rep" ? `(${text})` : text;
    }
    case "alt": {
      const text = node.items.map((item) => write(item, form, "top")).join(" | ");
      return inside === "top" ? text : `(${text})`;
    }
    case "rep":
      return `${write(node.item, form, "rep")}${node.op}`;
    case "empty":
      throw new Error("an empty part is written as its absence");
  }
}

function hex(cp: number, width: number): string {
  return cp.toString(16).toUpperCase().padStart(width, "0");
}

// A character in a text or a set, escaped where the form needs it, and every one that is not printable ASCII.
function escapeChar(cp: number, special: string): string {
  const ch = String.fromCodePoint(cp);
  if (special.includes(ch)) return `\\${ch}`;
  if (cp === 10) return "\\n";
  if (cp === 13) return "\\r";
  if (cp === 9) return "\\t";
  if (cp >= 32 && cp < 127) return ch;
  return cp > 0xffff ? `\\U${hex(cp, 8)}` : `\\u${hex(cp, 4)}`;
}

// A set is written as it is, or as what it leaves out when that is shorter.
function setBody(ranges: [number, number][], negated: boolean, special: string): { negated: boolean; body: string } {
  const set = effective(ranges, negated);
  const outside = effective(set, true);
  const useNegated = outside.length < set.length || (set.length && set.at(-1)![1] === MAX_CODE_POINT && outside.length <= set.length);
  const ranged = useNegated ? outside : set;
  const body = ranged
    .map(([a, b]) => (a === b ? escapeChar(a, special) : `${escapeChar(a, special)}-${escapeChar(b, special)}`))
    .join("");
  return { negated: !!useNegated, body };
}

export const gbnf: Form = {
  name: (rule) => rule.replaceAll("_", "-"),
  lit: (s) => `"${[...s].map((ch) => escapeChar(ch.codePointAt(0)!, '"\\')).join("")}"`,
  cls: (ranges, negated) => {
    // llama.cpp has no escape for `^`, so it is written by its number.
    const { negated: not, body } = setBody(ranges, negated, "]\\-[");
    return `[${not ? "^" : ""}${body.replaceAll("^", "\\x5E")}]`;
  },
};

export const lark: Form = {
  name: (rule) => rule.replaceAll("-", "_"),
  lit: (s) => `"${[...s].map((ch) => escapeChar(ch.codePointAt(0)!, '"\\')).join("")}"`,
  cls: (ranges, negated) => {
    const { negated: not, body } = setBody(ranges, negated, "]\\^-[/");
    return `/[${not ? "^" : ""}${body}]/`;
  },
};

function rules(core: Core, entries: string[], form: Form, operator: string): string {
  const names = reached(core, entries);
  const written = new Map<string, string>();
  const lines: string[] = [];
  for (const name of names) {
    const out = form.name(name);
    const other = written.get(out);
    if (other && other !== name) throw new Error(`${name} and ${other} are both written ${out}`);
    written.set(out, name);
    const body = plain(core.rules.get(name)!);
    if (body === null) throw new Error(`${name} takes only the empty text, which ${operator === "::=" ? "GBNF" : "Lark"} does not write as a rule`);
    const about = core.about.get(name);
    if (about && about !== name) lines.push(`# ${about}`);
    lines.push(`${out} ${operator} ${write(body, form)}`);
  }
  return lines.join("\n");
}

// The GBNF of one kind of file: `root` is its rule.
export function toGbnf(core: Core, entry: string): string {
  return `${HEAD(`GBNF, for llama.cpp, of a ${entry === "module" ? ".sky file" : entry === "view" ? ".skyview file" : "file of an icons folder"}`)}\n\nroot ::= ${gbnf.name(entry)}\n\n${rules(core, [entry], gbnf, "::=")}\n`;
}

// The Lark of the three kinds of file: `module`, `view`, and `icon` are its start symbols, read with Earley and the
// dynamic lexer, as every rule is of characters.
export function toLark(core: Core): string {
  const note = [
    "#",
    '# Lark(text, start=["module", "view", "icon"], parser="earley", lexer="dynamic")',
  ].join("\n");
  return `${HEAD("Lark")}\n${note}\n\n${rules(core, core.entries, lark, ":")}\n`;
}
