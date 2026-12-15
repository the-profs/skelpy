// The published grammars: GBNF, which llama.cpp reads, one for each kind of file, and Lark, one for all three. Both
// are the rules of the core as they are, so a decoder held by either takes what the recognizer takes.
import { automatonOf, effective, MAX_CODE_POINT, type Core, type Dfa, type Node } from "./core.ts";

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
// dynamic lexer. A rule of characters that names no rule of the language is a terminal of Lark, one pattern that takes
// what its automaton takes, the longest it can, as the space around it in the grammar makes sure is meant; the others
// are rules, of characters where the grammar writes them so. Lark writes out each choice of a rule, and the choices
// and the parts that may be left out in a row multiply: each of them is a rule of its own, named with `_`, which Lark
// leaves out of the trees it makes, and one for each that is written alike.
export function toLark(core: Core): string {
  const terminals = larkTerminals(core);
  const note = [
    "#",
    '# Lark(text, start=["module", "view", "icon"], parser="earley", lexer="dynamic", ambiguity="forest")',
  ].join("\n");
  const form: Form = { ...lark, name: (rule) => (terminals.has(rule) ? terminalName(rule) : lark.name(rule)) };
  const lines: string[] = [];
  const parts = new Map<string, string>();
  for (const name of reachedRules(core, core.entries, terminals)) {
    const body = plain(core.rules.get(name)!);
    if (body === null) throw new Error(`${name} takes only the empty text, which Lark does not write as a rule`);
    const about = core.about.get(name);
    if (about && about !== name) lines.push(`# ${about}`);
    const own: string[] = [];
    const part = (node: Node): Node => {
      const written = write(apart(node, part), form);
      if (!parts.has(written)) {
        parts.set(written, `_${lark.name(name)}_${own.length + 1}`);
        own.push(`${parts.get(written)}: ${written}`);
      }
      return { k: "ref", name: parts.get(written)! };
    };
    lines.push(`${form.name(name)}: ${write(apart(body, part), form)}`, ...own);
  }
  const used = new Set<string>();
  for (const name of reachedRules(core, core.entries, terminals)) visitRefs(core.rules.get(name)!, (ref) => terminals.has(ref) && used.add(ref));
  for (const name of [...used].sort()) lines.push(`${terminalName(name)}: /${terminals.get(name)}/`);
  return `${HEAD("Lark")}\n${note}\n\n${lines.join("\n")}\n`;
}

// A body whose rows hold no choice and no part that may be left out: `part` names a rule of its own for each.
function apart(node: Node, part: (node: Node) => Node): Node {
  const row = (item: Node): Node => (item.k === "alt" || (item.k === "rep" && item.op !== "+") ? part(item) : apart(item, part));
  switch (node.k) {
    case "seq":
      return { k: "seq", items: node.items.map(row) };
    case "alt":
      return { k: "alt", items: node.items.map((item) => apart(item, part)) };
    case "rep":
      return { ...node, item: apart(node.item, part) };
    default:
      return node;
  }
}

export function terminalName(rule: string): string {
  return rule.replaceAll("-", "_").toUpperCase();
}

// The rules of characters that are Lark's terminals, each with its pattern: those whose automaton takes no empty
// text and goes back only to where it is.
export function larkTerminals(core: Core): Map<string, string> {
  const out = new Map<string, string>();
  for (const name of core.lexical) {
    if (core.states.has(name) && !core.rules.has(name)) continue;
    const dfa = automatonOf(core, name);
    if (!dfa || dfa.accepting[dfa.start]) continue;
    const pattern = patternOf(dfa);
    if (pattern !== null) out.set(name, pattern);
  }
  return out;
}

function visitRefs(node: Node, visit: (name: string) => void) {
  if (node.k === "ref") visit(node.name);
  else if (node.k === "seq" || node.k === "alt") for (const item of node.items) visitRefs(item, visit);
  else if (node.k === "rep") visitRefs(node.item, visit);
}

// The rules reached from the entries, not into a terminal.
function reachedRules(core: Core, entries: string[], terminals: Map<string, string>): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const visit = (name: string) => {
    if (seen.has(name) || terminals.has(name)) return;
    seen.add(name);
    out.push(name);
    visitRefs(core.rules.get(name)!, visit);
  };
  for (const entry of entries) visit(entry);
  return out;
}

// A pattern of Python that takes what an automaton takes, the longest it can. Each state is its loops, then one of its
// moves, or the end where it may end; the moves of a state take sets that do not meet, so the pattern is read as the
// automaton is, one way. A loop through other states goes round one of them, its hub, the only one of the loop that
// may end or leave it: the others only go on round it, back to the hub. Null for an automaton of another shape.
export function patternOf(dfa: Dfa): string | null {
  const set = (ranges: [number, number][]) => {
    const { negated, body } = setBody(ranges, false, "]\\^-[/");
    return `[${negated ? "^" : ""}${body}]`;
  };
  const component = strongComponents(dfa);
  const ends = (state: number) => dfa.accepting[state]! && dfa.moves[state]!.length === 0;
  // The way back to `hub` from a state inside its loop, which neither ends nor leaves the loop.
  const back = (state: number, hub: number, seen: Set<number>): string | null => {
    if (seen.has(state) || dfa.accepting[state]) return null;
    const parts: string[] = [];
    let loop = "";
    for (const move of dfa.moves[state]!) {
      if (move.to === state) loop = `${set(move.ranges)}*`;
      else if (move.to === hub) parts.push(set(move.ranges));
      else if (component[move.to] === component[hub]) {
        const rest = back(move.to, hub, new Set([...seen, state]));
        if (rest === null) return null;
        parts.push(`${set(move.ranges)}${rest}`);
      } else return null;
    }
    if (!parts.length) return null;
    return `${loop}${parts.length === 1 ? parts[0]! : `(?:${parts.join("|")})`}`;
  };
  // The hub of each loop through more than one state: its one state that may end, or leave it.
  const members = new Map<number, number[]>();
  component.forEach((c, state) => members.set(c, [...(members.get(c) ?? []), state]));
  const hubs = new Map<number, number>();
  for (const [c, states] of members) {
    if (states.length < 2) continue;
    const ways = states.filter((state) => dfa.accepting[state] || dfa.moves[state]!.some((move) => component[move.to] !== c));
    if (ways.length !== 1) return null;
    hubs.set(c, ways[0]!);
  }
  const made = new Map<number, string | null>();
  const of = (state: number): string | null => {
    if (made.has(state)) return made.get(state)!;
    made.set(state, null);
    // A state of a loop that is not its hub goes round to the hub, and on from there.
    const hub = hubs.get(component[state]!);
    if (hub !== undefined && hub !== state) {
      const round = back(state, hub, new Set());
      const on = round === null ? null : of(hub);
      const pattern = round === null || on === null ? null : `${round}${on}`;
      made.set(state, pattern);
      return pattern;
    }
    const loops: string[] = [];
    const parts: string[] = [];
    for (const move of dfa.moves[state]!) {
      if (move.to === state) loops.push(set(move.ranges));
      else if (component[move.to] === component[state]) {
        const rest = back(move.to, state, new Set([state]));
        if (rest === null) return null;
        loops.push(`${set(move.ranges)}${rest}`);
      } else {
        const rest = ends(move.to) ? "" : of(move.to);
        if (rest === null) return null;
        parts.push(`${set(move.ranges)}${rest}`);
      }
    }
    const loop = loops.length === 0 ? "" : loops.length === 1 && !loops[0]!.includes("[", 1) ? `${loops[0]}*` : `(?:${loops.join("|")})*`;
    const after = parts.length === 0 ? "" : parts.length === 1 && !dfa.accepting[state] ? parts[0]! : `(?:${parts.join("|")})${dfa.accepting[state] ? "?" : ""}`;
    const pattern = `${loop}${after}`;
    made.set(state, pattern);
    return pattern;
  };
  return of(dfa.start);
}

// The strongly connected parts of an automaton, as the number of each state's part (Tarjan).
function strongComponents(dfa: Dfa): number[] {
  const n = dfa.accepting.length;
  const index = new Array<number>(n).fill(-1);
  const low = new Array<number>(n).fill(0);
  const onStack = new Array<boolean>(n).fill(false);
  const part = new Array<number>(n).fill(-1);
  const stack: number[] = [];
  let next = 0;
  let parts = 0;
  const visit = (v: number) => {
    index[v] = low[v] = next++;
    stack.push(v);
    onStack[v] = true;
    for (const move of dfa.moves[v]!) {
      const w = move.to;
      if (index[w] === -1) {
        visit(w);
        low[v] = Math.min(low[v]!, low[w]!);
      } else if (onStack[w]) low[v] = Math.min(low[v]!, index[w]!);
    }
    if (low[v] === index[v]) {
      for (;;) {
        const w = stack.pop()!;
        onStack[w] = false;
        part[w] = parts;
        if (w === v) break;
      }
      parts++;
    }
  };
  for (let v = 0; v < n; v++) if (index[v] === -1) visit(v);
  return part;
}
