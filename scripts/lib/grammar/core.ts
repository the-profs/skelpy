// The grammar made plain from what docs/spec/grammar.md writes: every rule that takes rules made once for each set
// of rules it is given, the space between the parts of a rule of the language written where it goes, and each
// `word - keyword` made into the rules of the characters it takes. The published grammars, the recognizer, and the
// sampler all read this one.
import { readGrammar, type Written, type WrittenRule } from "./read.ts";

export type Node =
  | { k: "lit"; s: string }
  | { k: "class"; ranges: [number, number][]; negated: boolean }
  | { k: "ref"; name: string }
  | { k: "seq"; items: Node[] }
  | { k: "alt"; items: Node[] }
  | { k: "rep"; op: "?" | "*" | "+"; item: Node }
  | { k: "empty" };

// `about` says what each rule is, as the specification writes it, for the comments of the published grammars.
// `lexical` names the rules of characters, `:=` and the rules of each word without texts; `states` each rule that is
// a state of such a word's automaton, with it, so that a published form can write a word as one pattern.
export type Core = { rules: Map<string, Node>; about: Map<string, string>; entries: string[]; lexical: Set<string>; states: Map<string, { dfa: Dfa; state: number }> };

export const ENTRIES = ["module", "view", "icon"];

// What the space between two parts is made of, by its mark, and in `inline(...)`.
// After a `/`, the space starts with a blank, so that a comment is not read with it.
const GAPS = {
  space: { normal: "space", inline: "inline_space", slash: "space_after_slash" },
  line: { normal: "line_space", inline: "line_space", slash: "line_space" },
  newline: { normal: "new_line", inline: "inline_new_line", slash: "new_line_after_slash" },
} as const;

export const MAX_CODE_POINT = 0x10ffff;
type Interval = [number, number];

// The characters, and the pairs of them, that are read as one when nothing comes between them: two characters of
// words, and the first and second characters of `<-`, `->`, `==`, `!=`, `<=`, `>=`, and `//`.
const WORD = 1;
const MARKS = ["<", "-", ">", "=", "!", "/"];
const JOINS: [string, string][] = [["<", "-"], ["-", ">"], ["=", "="], ["!", "="], ["<", "="], [">", "="], ["/", "/"]];

type Arg = { name: string; args: Arg[] } | "nothing";
// A part of a sequence of a rule of the language: the mark before it, how often it comes, and its choices with their
// own marks, when they have them.
type Placed = { mark?: "~" | "/"; op?: "?" | "*" | "+"; node: Work; alts?: { mark?: "~" | "/"; node: Work }[] };
// A part while the grammar is made: the space between parts is said once what is around it is known, and a word
// without texts once every rule is.
type Mark = "~" | "/" | undefined;
type Work =
  | { k: "lit"; s: string }
  | { k: "class"; ranges: [number, number][]; negated: boolean }
  | { k: "ref"; name: string }
  | { k: "seq"; items: Work[] }
  // A choice of a rule whose choices start with marks of their own, `~ currency`, keeps the mark of each.
  | { k: "alt"; items: Work[]; marks?: Mark[] }
  | { k: "rep"; op: "?" | "*" | "+"; item: Work }
  | { k: "empty" }
  | { k: "gap"; mark: keyof typeof GAPS; inline: boolean; prev: Work[]; next: Work[] }
  | { k: "diff"; base: Work; minus: Work };

const NOTHING = Symbol("nothing");
type Lowered = Work | typeof NOTHING;

export function buildCore(markdown: string): Core {
  const written = readGrammar(markdown);
  return new Builder(written).build();
}

class Builder {
  private readonly instances = new Map<string, string>();
  private readonly work = new Map<string, Work>();
  private readonly about = new Map<string, string>();
  private readonly taken = new Set<string>();
  private readonly writtenOf = new Map<string, string>();
  private readonly pending: { name: string; rule: WrittenRule; args: Arg[]; inline: boolean }[] = [];
  // The parts of a rule of the language that must not be nothing, checked once what may be nothing is known.
  private readonly anchors: { node: Work; rule: string }[] = [];

  constructor(private readonly written: Map<string, WrittenRule>) {}

  build(): Core {
    for (const entry of ENTRIES) this.instance(entry, [], false);
    for (const gap of Object.values(GAPS)) for (const name of Object.values(gap)) this.instance(name, [], false);
    while (this.pending.length) {
      const next = this.pending.shift()!;
      const env = new Map<string, Arg>(next.rule.params.map((param, i) => [param, next.args[i]!]));
      const body = this.lower(next.rule.body, env, next.inline && !next.rule.exact, next.rule.exact, next.name);
      if (body === NOTHING) throw new Error(`${next.name} is nothing in every choice`);
      this.work.set(next.name, body);
    }
    const sets = new Sets(this.work);
    for (const { node, rule } of this.anchors) {
      if (sets.nullable(node)) throw new Error(`${rule}: a part that may be nothing is written without ? or *`);
    }
    const rules = new Map<string, Node>();
    const diffs = new Diffs(this.work);
    for (const [name, node] of this.work) {
      // A rule that is a word without texts is the first rule of its automaton.
      if (node.k === "diff") diffs.whole(name, node);
      else rules.set(name, this.finish(node, sets, diffs, this.writtenOf.get(name)!));
    }
    const states = diffs.expand(rules);
    const lexical = new Set<string>([...this.work.keys()].filter((name) => this.written.get(this.writtenOf.get(name)!)!.exact));
    for (const name of states.keys()) lexical.add(name);
    return { rules, about: this.about, entries: ENTRIES, lexical, states };
  }

  // The name of a rule made for these rules, made the first time it is asked for.
  private instance(name: string, args: Arg[], inline: boolean): string {
    const rule = this.written.get(name);
    if (!rule) throw new Error(`no rule ${name}`);
    if (rule.params.length !== args.length) throw new Error(`${name} takes ${rule.params.length} rules, given ${args.length}`);
    const keepInline = inline && !rule.exact;
    const key = `${name}(${args.map(render).join(",")})${keepInline ? "!" : ""}`;
    const known = this.instances.get(key);
    if (known) return known;
    let made = [name, ...args.map((arg) => (arg === "nothing" ? "nothing" : arg.name)), ...(keepInline ? ["inline"] : [])].join("-");
    if (this.taken.has(made)) {
      let n = 2;
      while (this.taken.has(`${made}-${n}`)) n++;
      made = `${made}-${n}`;
    }
    this.taken.add(made);
    this.writtenOf.set(made, name);
    this.instances.set(key, made);
    this.about.set(made, `${args.length ? `${name}(${args.map(render).join(", ")})` : name}${keepInline ? ", inline" : ""}`);
    this.pending.push({ name: made, rule, args, inline: keepInline });
    return made;
  }

  private resolve(w: Written, env: Map<string, Arg>): Arg {
    if (w.k === "nothing") return "nothing";
    if (w.k !== "ref") throw new Error(`a rule is given only rules, and NOTHING: ${JSON.stringify(w)}`);
    const bound = env.get(w.name);
    if (bound !== undefined) {
      if (!w.args.length) return bound;
      if (bound === "nothing") return "nothing";
      if (bound.args.length) throw new Error(`${w.name} is given its rules already`);
      return { name: bound.name, args: w.args.map((arg) => this.resolve(arg, env)) };
    }
    return { name: w.name, args: w.args.map((arg) => this.resolve(arg, env)) };
  }

  private lower(w: Written, env: Map<string, Arg>, inline: boolean, exact: boolean, rule: string): Lowered {
    switch (w.k) {
      case "lit":
        if (w.prefix) throw new Error(`${rule}: "${w.s}"... is written only after -`);
        return w.s === "" ? { k: "empty" } : { k: "lit", s: w.s };
      case "class":
        return { k: "class", ranges: w.ranges, negated: w.negated };
      case "nothing":
        return NOTHING;
      case "ref": {
        const arg = this.resolve(w, env);
        if (arg === "nothing") return NOTHING;
        return { k: "ref", name: this.instance(arg.name, arg.args, inline) };
      }
      case "inline":
        return this.lower(w.of, env, true, exact, rule);
      case "diff": {
        const base = this.lower(w.base, env, inline, true, rule);
        if (base === NOTHING) return NOTHING;
        const minus = this.minus(w.minus, env, rule);
        return { k: "diff", base, minus };
      }
      case "alt": {
        const items: Work[] = [];
        const marks: ("~" | "/" | undefined)[] = [];
        for (const item of w.items) {
          const lowered = this.lower(item, env, inline, exact, rule);
          if (lowered === NOTHING) continue;
          items.push(lowered);
          marks.push(exact ? undefined : leadMark(item));
        }
        if (!items.length) return NOTHING;
        if (items.length === 1) {
          if (marks[0]) throw new Error(`${rule}: a mark starts the one choice left of a choice`);
          return items[0]!;
        }
        return marks.some((mark) => mark) ? { k: "alt", items, marks } : { k: "alt", items };
      }
      case "rep": {
        const item = this.lower(w.item, env, inline, exact, rule);
        if (item === NOTHING) return w.op === "+" ? NOTHING : { k: "empty" };
        return { k: "rep", op: w.op, item };
      }
      case "gap":
        if (exact) throw new Error(`${rule}: ~ and / are written in a rule of the language`);
        return this.lower(w.item, env, inline, exact, rule);
      case "seq":
        return exact ? this.exactSeq(w.items, env, inline, rule) : this.spacedSeq(w.items, env, inline, rule);
    }
  }

  // What `-` takes away: a rule of characters, a text, or every text that starts with one, `"on"...`.
  private minus(w: Written, env: Map<string, Arg>, rule: string): Work {
    if (w.k === "lit" && w.prefix) return { k: "seq", items: [{ k: "lit", s: w.s }, { k: "rep", op: "*", item: { k: "class", ranges: [], negated: true } }] };
    if (w.k === "alt") return { k: "alt", items: w.items.map((item) => this.minus(item, env, rule)) };
    const lowered = this.lower(w, env, false, true, rule);
    if (lowered === NOTHING) throw new Error(`${rule}: - takes away nothing`);
    return lowered;
  }

  private exactSeq(items: Written[], env: Map<string, Arg>, inline: boolean, rule: string): Lowered {
    const out: Work[] = [];
    for (const item of items) {
      const lowered = this.lower(item, env, inline, true, rule);
      if (lowered === NOTHING) return NOTHING;
      if (lowered.k !== "empty") out.push(lowered);
    }
    if (!out.length) return { k: "empty" };
    return out.length === 1 ? out[0]! : { k: "seq", items: out };
  }

  // A sequence of a rule of the language, with the space between its parts. A part that may be left out takes the
  // space before it with it, or, before the first part that is always there, the space after it, so that two spaces
  // never stand side by side.
  private spacedSeq(items: Written[], env: Map<string, Arg>, inline: boolean, rule: string): Lowered {
    const parts: Placed[] = [];
    for (const raw of items) {
      let w = raw;
      let mark: "~" | "/" | undefined;
      if (w.k === "gap") {
        mark = w.mark;
        w = w.item;
      }
      let op: "?" | "*" | "+" | undefined;
      if (w.k === "rep") {
        op = w.op;
        w = w.item;
      }
      // A group whose choices start with their own marks takes the space into each choice.
      let alts: Placed["alts"];
      if (w.k === "alt" && w.items.some((item) => leadMark(item) !== undefined)) {
        alts = [];
        for (const item of w.items) {
          const lowered = this.lower(item, env, inline, false, rule);
          if (lowered !== NOTHING) alts.push({ mark: leadMark(item), node: lowered });
        }
        if (!alts.length) {
          if (op === "?" || op === "*") continue;
          return NOTHING;
        }
      } else if (mark === undefined) mark = leadMark(w);
      const node = alts ? (alts.length === 1 ? alts[0]!.node : { k: "alt" as const, items: alts.map((alt) => alt.node) }) : this.lower(w, env, inline, false, rule);
      if (node === NOTHING) {
        if (op === "?" || op === "*") continue;
        return NOTHING;
      }
      if (node.k === "empty") continue;
      parts.push({ mark, op, node, alts });
    }
    if (!parts.length) return { k: "empty" };
    return this.placed(parts, inline, rule);
  }

  // The parts of a sequence with the space between them. A part that may be left out at the start is two choices,
  // with it and without it, so that the space after it is said for what follows it in each; any other that may be
  // left out takes the space before it with it.
  private placed(parts: Placed[], inline: boolean, rule: string): Work {
    const optional = (part: Placed) => part.op === "?" || part.op === "*";
    if (optional(parts[0]!)) {
      const head = parts[0]!;
      const rest = parts.slice(1);
      const with_ = this.placed([{ ...head, op: head.op === "?" ? undefined : "+" }, ...rest], inline, rule);
      if (!rest.length) return { k: "rep", op: head.op!, item: with_ };
      return { k: "alt", items: [with_, this.placed(rest, inline, rule)] };
    }
    const kind = (mark: "~" | "/" | undefined): keyof typeof GAPS => (mark === "~" ? "line" : mark === "/" ? "newline" : "space");
    const gap = (mark: "~" | "/" | undefined, prev: Work[], next: Work[]): Work => ({ k: "gap", mark: kind(mark), inline, prev, next });
    // The space, then the part: into each of its choices when they have marks of their own.
    const spaced = (part: Placed, prev: Work[], self = false): Work => {
      const before = self ? [...prev, part.node] : prev;
      if (part.alts && part.alts.length > 1) return { k: "alt", items: part.alts.map((alt) => ({ k: "seq", items: [gap(alt.mark ?? part.mark, before, [alt.node]), alt.node] })) };
      return { k: "seq", items: [gap(part.alts?.[0]?.mark ?? part.mark, before, [part.node]), part.node] };
    };
    const out: Work[] = [];
    const anchor = parts[0]!;
    this.anchors.push({ node: anchor.node, rule });
    out.push(anchor.node);
    if (anchor.op === "+") out.push({ k: "rep", op: "*", item: spaced(anchor, [anchor.node]) });
    for (let i = 1; i < parts.length; i++) {
      const part = parts[i]!;
      const prev: Work[] = [];
      for (let j = i - 1; j >= 0; j--) {
        prev.push(parts[j]!.node);
        if (!optional(parts[j]!)) break;
      }
      if (part.op === undefined) {
        this.anchors.push({ node: part.node, rule });
        out.push(spaced(part, prev));
      } else if (part.op === "?") out.push({ k: "rep", op: "?", item: spaced(part, prev) });
      else if (part.op === "*") out.push({ k: "rep", op: "*", item: spaced(part, prev, true) });
      else {
        this.anchors.push({ node: part.node, rule });
        out.push(spaced(part, prev), { k: "rep", op: "*", item: spaced(part, [part.node]) });
      }
    }
    const flat = out.flatMap((node) => (node.k === "seq" ? node.items : [node]));
    return flat.length === 1 ? flat[0]! : { k: "seq", items: flat };
  }

  // The choices of a part that is a choice, or that names a rule of the language that is one.
  private choices(node: Work, inside: ReadonlySet<string>): { items: Work[]; marks: ("~" | "/" | undefined)[] } | undefined {
    const of = (alt: Work & { k: "alt" }) => ({ items: alt.items, marks: alt.marks ?? alt.items.map(() => undefined) });
    if (node.k === "alt") return of(node);
    if (node.k === "ref") {
      const body = this.work.get(node.name);
      if (body?.k !== "alt" || this.written.get(this.writtenOf.get(node.name)!)!.exact) return undefined;
      if (inside.has(node.name)) {
        if (body.marks) throw new Error(`${node.name}: its choices start with marks, and it is named inside one of them`);
        return undefined;
      }
      return of(body);
    }
    return undefined;
  }

  // A part with the space resolved: what may not be nothing, `space`, else what may be.
  // `inside` names the rules whose choices are set here, inside which their own are not set again.
  private finish(node: Work, sets: Sets, diffs: Diffs, rule: string, inside: ReadonlySet<string> = new Set()): Node {
    switch (node.k) {
      case "gap": {
        const last = node.prev.reduce((acc, prev) => acc | sets.last(prev), 0);
        const name = this.instance(GAPS[node.mark][node.inline ? "inline" : last & bit("/") ? "slash" : "normal"], [], false);
        // The rules of space are made now: they are of characters, and hold no space of their own.
        while (this.pending.length) {
          const next = this.pending.shift()!;
          const body = this.lower(next.rule.body, new Map(), false, true, next.name);
          if (body === NOTHING) throw new Error(`${next.name} is nothing`);
          this.work.set(next.name, body);
          sets.add(next.name, body);
        }
        const ref: Node = { k: "ref", name };
        if (node.mark === "newline") return ref;
        const first = node.next.reduce((acc, next) => acc | sets.first(next), 0);
        return joins(last, first) ? ref : { k: "rep", op: "?", item: ref };
      }
      case "diff":
        return { k: "ref", name: diffs.add(rule, node) };
      case "seq": {
        const items: Node[] = [];
        for (let i = 0; i < node.items.length; i++) {
          const item = node.items[i]!;
          const next = node.items[i + 1];
          // The space before a choice whose choices start some with a word and some without is said for each:
          // `else {` needs none, `else if` one.
          const choices = item.k === "gap" && item.mark !== "newline" && next ? this.choices(next, inside) : undefined;
          if (item.k === "gap" && choices) {
            const needs = choices.items.map((choice) => joins(item.prev.reduce((acc, prev) => acc | sets.last(prev), 0), sets.first(choice)));
            const marked = choices.marks.some((mark) => mark !== undefined);
            if ((needs.some((x) => x) && needs.some((x) => !x)) || marked) {
              items.push({ k: "alt", items: choices.items.map((choice, c) => {
                const deeper = within(inside, next!);
                const mark = choices.marks[c];
                const gap = this.finish({ ...item, ...(mark ? { mark: mark === "~" ? "line" as const : "newline" as const } : {}), next: [choice] }, sets, diffs, rule, deeper);
                return { k: "seq", items: [gap, this.finish(choice, sets, diffs, rule, deeper)] };
              }) });
              i++;
              continue;
            }
          }
          // And the space after a choice whose choices end some with a mark and some without: `<` before `-1`.
          const before = item.k === "gap" && item.mark !== "newline" && i > 0 && item.prev.length === 1 && item.prev[0] === node.items[i - 1] ? this.choices(node.items[i - 1]!, inside) : undefined;
          if (item.k === "gap" && before) {
            const first = item.next.reduce((acc, next) => acc | sets.first(next), 0);
            const needs = before.items.map((choice) => joins(sets.last(choice), first));
            if (needs.some((x) => x) && needs.some((x) => !x)) {
              items.pop();
              const deeper = within(inside, node.items[i - 1]!);
              items.push({ k: "alt", items: before.items.map((choice) => ({ k: "seq", items: [this.finish(choice, sets, diffs, rule, deeper), this.finish({ ...item, prev: [choice] }, sets, diffs, rule, deeper)] })) });
              continue;
            }
          }
          items.push(this.finish(item, sets, diffs, rule, inside));
        }
        return items.length === 1 ? items[0]! : { k: "seq", items };
      }
      case "alt":
        return { k: "alt", items: node.items.map((item) => this.finish(item, sets, diffs, rule, inside)) };
      case "rep":
        return { k: "rep", op: node.op, item: this.finish(node.item, sets, diffs, rule, inside) };
      case "ref": {
        const body = this.work.get(node.name);
        if (body?.k === "alt" && body.marks) throw new Error(`${rule}: ${node.name} starts with a mark, and nothing is before it here`);
        return node;
      }
      default:
        return node;
    }
  }
}

function within(inside: ReadonlySet<string>, node: Work): ReadonlySet<string> {
  return node.k === "ref" ? new Set([...inside, node.name]) : inside;
}

function leadMark(w: Written): "~" | "/" | undefined {
  if (w.k === "gap") return w.mark;
  if (w.k === "seq") return leadMark(w.items[0]!);
  return undefined;
}

function render(arg: Arg): string {
  if (arg === "nothing") return "NOTHING";
  return arg.args.length ? `${arg.name}(${arg.args.map(render).join(", ")})` : arg.name;
}

function joins(last: number, first: number): boolean {
  if (last & first & WORD) return true;
  return JOINS.some(([a, b]) => last & bit(a) && first & bit(b));
}

function bit(ch: string): number {
  return 2 << MARKS.indexOf(ch);
}

// The features of the characters of a set that the space cares for: whether one is of a word, and which of the
// marks are in it.
const WORD_RANGES: Interval[] = [[48, 57], [65, 90], [95, 95], [97, 122]];
function features(ranges: Interval[], negated: boolean): number {
  const set = effective(ranges, negated);
  let out = 0;
  if (set.some(([a, b]) => WORD_RANGES.some(([c, d]) => a <= d && c <= b))) out |= WORD;
  for (const mark of MARKS) {
    const cp = mark.codePointAt(0)!;
    if (set.some(([a, b]) => a <= cp && cp <= b)) out |= bit(mark);
  }
  return out;
}

function charFeatures(ch: string): number {
  const cp = ch.codePointAt(0)!;
  return features([[cp, cp]], false);
}

// What may be nothing, and the features of the first and last characters, of every part, worked out together.
class Sets {
  private readonly null = new Map<string, boolean>();
  private readonly firsts = new Map<string, number>();
  private readonly lasts = new Map<string, number>();

  constructor(private readonly rules: Map<string, Work>) {
    this.fix();
  }

  add(name: string, node: Work) {
    this.rules.set(name, node);
    this.fix();
  }

  private fix() {
    for (;;) {
      let changed = false;
      for (const [name, node] of this.rules) {
        const n = this.nullable(node);
        const f = this.first(node);
        const l = this.last(node);
        if (this.null.get(name) !== n || this.firsts.get(name) !== f || this.lasts.get(name) !== l) {
          this.null.set(name, n);
          this.firsts.set(name, f);
          this.lasts.set(name, l);
          changed = true;
        }
      }
      if (!changed) return;
    }
  }

  nullable(node: Work): boolean {
    switch (node.k) {
      case "lit":
      case "class":
        return false;
      case "empty":
      case "gap":
        return true;
      case "ref":
        return this.null.get(node.name) ?? false;
      case "seq":
        return node.items.every((item) => this.nullable(item));
      case "alt":
        return node.items.some((item) => this.nullable(item));
      case "rep":
        return node.op !== "+" || this.nullable(node.item);
      case "diff":
        return this.nullable(node.base);
    }
  }

  first(node: Work): number {
    return this.edge(node, true);
  }

  last(node: Work): number {
    return this.edge(node, false);
  }

  private edge(node: Work, first: boolean): number {
    switch (node.k) {
      case "lit":
        return charFeatures(first ? node.s[0]! : String.fromCodePoint(node.s.codePointAt(node.s.length - 1 - (node.s.length > 1 && /[\udc00-\udfff]/.test(node.s.at(-1)!) ? 1 : 0))!));
      case "class":
        return features(node.ranges, node.negated);
      case "empty":
      case "gap":
        return 0;
      case "ref":
        return (first ? this.firsts : this.lasts).get(node.name) ?? 0;
      case "seq": {
        let out = 0;
        const items = first ? node.items : [...node.items].reverse();
        for (const item of items) {
          out |= this.edge(item, first);
          if (!this.nullable(item)) break;
        }
        return out;
      }
      case "alt":
        return node.items.reduce((acc, item) => acc | this.edge(item, first), 0);
      case "rep":
        return this.edge(node.item, first);
      case "diff":
        return this.edge(node.base, first);
    }
  }
}

// Each `word - keyword`, made into rules: the automaton of `word`, without the texts `keyword` lists.
// One written in a rule that takes rules is the same in each rule made of it, and is made once, named after the rule
// it is written in.
class Diffs {
  private readonly made: { name: string; node: Work & { k: "diff" } }[] = [];
  private readonly keys = new Map<string, string>();
  private readonly counts = new Map<string, number>();

  constructor(private readonly work: Map<string, Work>) {}

  add(rule: string, node: Work & { k: "diff" }): string {
    const key = JSON.stringify(node);
    const known = this.keys.get(key);
    if (known) return known;
    const n = (this.counts.get(rule) ?? 0) + 1;
    this.counts.set(rule, n);
    const name = n === 1 ? `${rule}-word` : `${rule}-word-${n}`;
    this.keys.set(key, name);
    this.made.push({ name, node });
    return name;
  }

  whole(name: string, node: Work & { k: "diff" }) {
    this.made.push({ name, node });
  }

  // The rules of each word, and the automaton each of them is a state of.
  expand(rules: Map<string, Node>): Map<string, { dfa: Dfa; state: number }> {
    const states = new Map<string, { dfa: Dfa; state: number }>();
    for (const { name, node } of this.made) {
      const nfa = new Nfa();
      const start = nfa.state();
      const end = nfa.build(node.base, start, (ref) => this.work.get(ref) ?? fail(`no rule ${ref}`), new Set());
      nfa.accept(end);
      const dfa = minimize(without(determinize(nfa, start), automaton(node.minus, (ref) => this.work.get(ref) ?? fail(`no rule ${ref}`))));
      for (const [state, rule] of emit(name, dfa, rules)) states.set(rule, { dfa, state });
    }
    return states;
  }
}

function fail(message: string): never {
  throw new Error(message);
}

class Nfa {
  edges: { from: number; to: number; ranges: Interval[] | null }[] = [];
  count = 0;
  accepting = new Set<number>();

  state(): number {
    return this.count++;
  }

  accept(state: number) {
    this.accepting.add(state);
  }

  private edge(from: number, to: number, ranges: Interval[] | null) {
    this.edges.push({ from, to, ranges });
  }

  // An automaton set in this one from `from`, started at `state`, or at its start; the state it ends in.
  embed(dfa: Dfa, state: number | null, from: number): number {
    const states = dfa.accepting.map(() => this.state());
    const end = this.state();
    this.edge(from, states[state ?? dfa.start]!, null);
    dfa.moves.forEach((moves, s) => {
      for (const move of moves) this.edge(states[s]!, states[move.to]!, move.ranges);
      if (dfa.accepting[s]) this.edge(states[s]!, end, null);
    });
    return end;
  }

  // The automaton of a part of characters, from `from`; the state it ends in.
  build(node: Work, from: number, rule: Resolve, seen: Set<string>): number {
    switch (node.k) {
      case "lit": {
        let at = from;
        for (const ch of node.s) {
          const next = this.state();
          const cp = ch.codePointAt(0)!;
          this.edge(at, next, [[cp, cp]]);
          at = next;
        }
        return at;
      }
      case "class": {
        const next = this.state();
        this.edge(from, next, effective(node.ranges, node.negated));
        return next;
      }
      case "empty":
        return from;
      case "ref": {
        const target = rule(node.name);
        if ("dfa" in target) return this.embed(target.dfa, target.state, from);
        if (seen.has(node.name)) throw new NotRegular(`${node.name} calls itself, and a word is of characters only`);
        return this.build(target, from, rule, new Set([...seen, node.name]));
      }
      case "seq": {
        let at = from;
        for (const item of node.items) at = this.build(item, at, rule, seen);
        return at;
      }
      case "alt": {
        const end = this.state();
        for (const item of node.items) this.edge(this.build(item, from, rule, seen), end, null);
        return end;
      }
      case "rep": {
        const start = this.state();
        this.edge(from, start, null);
        const end = this.build(node.item, start, rule, seen);
        const out = this.state();
        this.edge(end, out, null);
        if (node.op !== "+") this.edge(start, out, null);
        if (node.op !== "?") this.edge(end, start, null);
        return out;
      }
      case "diff": {
        // A word without texts inside another: its own automaton, set in this one.
        const inner = new Nfa();
        const start = inner.state();
        inner.accept(inner.build(node.base, start, rule, seen));
        return this.embed(minimize(without(determinize(inner, start), automaton(node.minus, rule))), null, from);
      }
      default:
        throw new Error("a word is of characters only");
    }
  }
}

// The ranges a set of characters takes, as the set itself when it is negated.
export function effective(ranges: Interval[], negated: boolean): Interval[] {
  const sorted = [...ranges].sort((a, b) => a[0] - b[0]);
  const merged: Interval[] = [];
  for (const [a, b] of sorted) {
    const last = merged.at(-1);
    if (last && a <= last[1] + 1) last[1] = Math.max(last[1], b);
    else merged.push([a, b]);
  }
  if (!negated) return merged;
  const out: Interval[] = [];
  let at = 0;
  for (const [a, b] of merged) {
    if (a > at) out.push([at, a - 1]);
    at = b + 1;
  }
  if (at <= MAX_CODE_POINT) out.push([at, MAX_CODE_POINT]);
  return out;
}

export type Dfa = { start: number; accepting: boolean[]; moves: { ranges: Interval[]; to: number }[][] };

function determinize(nfa: Nfa, start: number): Dfa {
  const out = new Map<number, typeof nfa.edges>();
  for (const edge of nfa.edges) {
    if (!out.has(edge.from)) out.set(edge.from, []);
    out.get(edge.from)!.push(edge);
  }
  const closure = (states: number[]): number[] => {
    const seen = new Set(states);
    const stack = [...states];
    while (stack.length) {
      const s = stack.pop()!;
      for (const edge of out.get(s) ?? []) if (edge.ranges === null && !seen.has(edge.to)) {
        seen.add(edge.to);
        stack.push(edge.to);
      }
    }
    return [...seen].sort((a, b) => a - b);
  };
  const keys = new Map<string, number>();
  const sets: number[][] = [];
  const dfa: Dfa = { start: 0, accepting: [], moves: [] };
  const id = (set: number[]): number => {
    const key = set.join(",");
    const known = keys.get(key);
    if (known !== undefined) return known;
    const n = sets.length;
    keys.set(key, n);
    sets.push(set);
    dfa.accepting.push(set.some((s) => nfa.accepting.has(s)));
    dfa.moves.push([]);
    return n;
  };
  id(closure([start]));
  for (let n = 0; n < sets.length; n++) {
    const edges = sets[n]!.flatMap((s) => (out.get(s) ?? []).filter((edge) => edge.ranges !== null));
    const cuts = new Set<number>();
    for (const edge of edges) for (const [a, b] of edge.ranges!) {
      cuts.add(a);
      cuts.add(b + 1);
    }
    const points = [...cuts].sort((a, b) => a - b);
    const byTarget = new Map<number, Interval[]>();
    for (let i = 0; i + 1 < points.length; i++) {
      const [a, b] = [points[i]!, points[i + 1]! - 1];
      const targets = edges.filter((edge) => edge.ranges!.some(([x, y]) => x <= a && b <= y)).map((edge) => edge.to);
      if (!targets.length) continue;
      const to = id(closure(targets));
      if (!byTarget.has(to)) byTarget.set(to, []);
      byTarget.get(to)!.push([a, b]);
    }
    dfa.moves[n] = [...byTarget].map(([to, ranges]) => ({ ranges: effective(ranges, false), to }));
  }
  return dfa;
}

type Resolve = (name: string) => Work | { k: "dfa"; dfa: Dfa; state: number };

function automaton(node: Work, rule: Resolve): Dfa {
  const nfa = new Nfa();
  const start = nfa.state();
  nfa.accept(nfa.build(node, start, rule, new Set()));
  return determinize(nfa, start);
}

// What `base` takes and `minus` does not: a state is a state of each, or of `base` alone once `minus` can take
// nothing more.
function without(base: Dfa, minus: Dfa): Dfa {
  const keys = new Map<string, number>();
  const pairs: [number, number][] = [];
  const out: Dfa = { start: 0, accepting: [], moves: [] };
  const id = (b: number, m: number): number => {
    const key = `${b}|${m}`;
    const known = keys.get(key);
    if (known !== undefined) return known;
    const n = pairs.length;
    keys.set(key, n);
    pairs.push([b, m]);
    out.accepting.push(base.accepting[b]! && !(m >= 0 && minus.accepting[m]!));
    out.moves.push([]);
    return n;
  };
  id(base.start, minus.start);
  for (let n = 0; n < pairs.length; n++) {
    const [b, m] = pairs[n]!;
    const theirs = m >= 0 ? minus.moves[m]! : [];
    const byTarget = new Map<number, Interval[]>();
    for (const move of base.moves[b]!) {
      const cuts = new Set<number>();
      for (const [a, z] of move.ranges) {
        cuts.add(a);
        cuts.add(z + 1);
      }
      for (const other of theirs) for (const [a, z] of other.ranges) {
        cuts.add(a);
        cuts.add(z + 1);
      }
      const points = [...cuts].sort((x, y) => x - y);
      for (let i = 0; i + 1 < points.length; i++) {
        const [a, z] = [points[i]!, points[i + 1]! - 1];
        if (!move.ranges.some(([x, y]) => x <= a && z <= y)) continue;
        const other = theirs.find((o) => o.ranges.some(([x, y]) => x <= a && z <= y));
        const to = id(move.to, other ? other.to : -1);
        if (!byTarget.has(to)) byTarget.set(to, []);
        byTarget.get(to)!.push([a, z]);
      }
    }
    out.moves[n] = [...byTarget].map(([to, ranges]) => ({ ranges: effective(ranges, false), to }));
  }
  return out;
}

// The smallest automaton that takes the same texts, with no state that leads nowhere.
function minimize(dfa: Dfa): Dfa {
  const n = dfa.accepting.length;
  // The states from which a text is taken.
  const live = new Set<number>();
  let grew = true;
  for (let s = 0; s < n; s++) if (dfa.accepting[s]) live.add(s);
  while (grew) {
    grew = false;
    for (let s = 0; s < n; s++) if (!live.has(s) && dfa.moves[s]!.some((move) => live.has(move.to))) {
      live.add(s);
      grew = true;
    }
  }
  const moves = dfa.moves.map((list) => list.filter((move) => live.has(move.to)));
  // Moore: states are told apart by whether they take, then by where each character leads.
  let block: number[] = dfa.accepting.map((a) => (a ? 1 : 0));
  for (;;) {
    const keys = new Map<string, number>();
    const next = block.map((b, s) => {
      const cuts = new Set<number>();
      for (const move of moves[s]!) for (const [a, z] of move.ranges) {
        cuts.add(a);
        cuts.add(z + 1);
      }
      const points = [...cuts].sort((x, y) => x - y);
      const sig: string[] = [String(b)];
      for (let i = 0; i + 1 < points.length; i++) {
        const cp = points[i]!;
        const move = moves[s]!.find((m) => m.ranges.some(([a, z]) => a <= cp && cp <= z));
        if (move) sig.push(`${cp}-${points[i + 1]! - 1}>${block[move.to]}`);
      }
      // Ranges that lead to the same block are one, however they were cut.
      const key = normalizeSig(sig);
      if (!keys.has(key)) keys.set(key, keys.size);
      return keys.get(key)!;
    });
    if (new Set(next).size === new Set(block).size) {
      block = next;
      break;
    }
    block = next;
  }
  const order = new Map<number, number>();
  const visit = [dfa.start];
  order.set(block[dfa.start]!, 0);
  const representative = new Map<number, number>([[block[dfa.start]!, dfa.start]]);
  while (visit.length) {
    const s = visit.shift()!;
    for (const move of moves[s]!) {
      const b = block[move.to]!;
      if (!order.has(b)) {
        order.set(b, order.size);
        representative.set(b, move.to);
        visit.push(move.to);
      }
    }
  }
  const out: Dfa = { start: 0, accepting: [], moves: [] };
  for (const [b, index] of order) {
    const s = representative.get(b)!;
    out.accepting[index] = dfa.accepting[s]!;
    const byTarget = new Map<number, Interval[]>();
    for (const move of moves[s]!) {
      const to = order.get(block[move.to]!)!;
      if (!byTarget.has(to)) byTarget.set(to, []);
      byTarget.get(to)!.push(...move.ranges);
    }
    out.moves[index] = [...byTarget].map(([to, ranges]) => ({ ranges: effective(ranges, false), to }));
  }
  return out;
}

function normalizeSig(sig: string[]): string {
  const [head, ...rest] = sig;
  const merged: { a: number; z: number; to: string }[] = [];
  for (const part of rest) {
    const m = /^(\d+)-(\d+)>(.*)$/.exec(part)!;
    const [a, z, to] = [Number(m[1]), Number(m[2]), m[3]!];
    const last = merged.at(-1);
    if (last && last.to === to && last.z + 1 === a) last.z = z;
    else merged.push({ a, z, to });
  }
  return [head, ...merged.map((m) => `${m.a}-${m.z}>${m.to}`)].join(";");
}

// The rules of an automaton: one for each state, the first named as the rule it stands for; each state with its rule.
function emit(name: string, dfa: Dfa, rules: Map<string, Node>): Map<number, string> {
  const made = new Map<number, string>();
  const stateName = (s: number) => (s === 0 ? name : `${name}-${s}`);
  // A state that takes and goes nowhere ends what is read.
  const end = (s: number) => dfa.accepting[s]! && dfa.moves[s]!.length === 0;
  for (let s = 0; s < dfa.accepting.length; s++) {
    if (s !== 0 && end(s)) continue;
    const alts: Node[] = dfa.moves[s]!.map((move) => {
      const cls: Node = { k: "class", ranges: move.ranges, negated: false };
      return end(move.to) ? cls : { k: "seq", items: [cls, { k: "ref", name: stateName(move.to) }] };
    });
    const body: Node = alts.length === 0 ? { k: "empty" } : alts.length === 1 ? alts[0]! : { k: "alt", items: alts };
    rules.set(stateName(s), dfa.accepting[s] && alts.length ? { k: "rep", op: "?", item: body } : body);
    made.set(s, stateName(s));
  }
  return made;
}

// The automaton of a rule of characters that names no rule of the language and does not name itself: null for any
// other. A word without texts is set in it as its own automaton.
export function automatonOf(core: Core, name: string): Dfa | null {
  if (!core.lexical.has(name)) return null;
  const nfa = new Nfa();
  const start = nfa.state();
  try {
    nfa.accept(nfa.build({ k: "ref", name }, start, (ref) => {
      const state = core.states.get(ref);
      if (state) return { k: "dfa", ...state };
      if (!core.lexical.has(ref)) throw new NotRegular();
      return core.rules.get(ref)!;
    }, new Set()));
  } catch (err) {
    if (err instanceof NotRegular) return null;
    throw err;
  }
  return minimize(determinize(nfa, start));
}

class NotRegular extends Error {}
