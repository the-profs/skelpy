// Whether the grammar takes a text: Earley's recognizer, over the characters, of the rules the grammar is made into.
// It reads the grammar as the published GBNF does, a character at a time, so what it takes is what a decoder held by
// that grammar may write.
import { effective, type Core, type Node } from "./core.ts";

type Terminal = { ascii: Uint8Array; ranges: [number, number][] };

export class Recognizer {
  private readonly ids = new Map<string, number>();
  private readonly lhs: number[] = [];
  private readonly rhs: Int32Array[] = [];
  private readonly byLhs: number[][] = [];
  private readonly terminals: Terminal[] = [];
  private readonly terminalKeys = new Map<string, number>();
  private nullable: boolean[] = [];
  private width = 1;

  constructor(core: Core) {
    for (const name of core.rules.keys()) this.symbol(name);
    for (const [name, node] of core.rules) this.alternatives(this.ids.get(name)!, node);
    this.width = Math.max(...this.rhs.map((r) => r.length)) + 1;
    this.findNullable();
  }

  private symbol(name: string): number {
    let id = this.ids.get(name);
    if (id === undefined) {
      id = this.byLhs.length;
      this.ids.set(name, id);
      this.byLhs.push([]);
    }
    return id;
  }

  private fresh(): number {
    const id = this.byLhs.length;
    this.byLhs.push([]);
    return id;
  }

  private production(lhs: number, rhs: number[]) {
    this.byLhs[lhs]!.push(this.lhs.length);
    this.lhs.push(lhs);
    this.rhs.push(Int32Array.from(rhs));
  }

  private alternatives(lhs: number, node: Node) {
    if (node.k === "alt") for (const item of node.items) this.production(lhs, this.sequence(item));
    else this.production(lhs, this.sequence(node));
  }

  // The symbols of a part, with a text as its characters and a sequence as its parts.
  private sequence(node: Node): number[] {
    switch (node.k) {
      case "lit":
        return [...node.s].map((ch) => this.terminal([[ch.codePointAt(0)!, ch.codePointAt(0)!]], false));
      case "seq":
        return node.items.flatMap((item) => this.sequence(item));
      case "empty":
        return [];
      default:
        return [this.one(node)];
    }
  }

  private one(node: Node): number {
    switch (node.k) {
      case "ref":
        if (!this.ids.has(node.name)) throw new Error(`no rule ${node.name}`);
        return this.ids.get(node.name)!;
      case "class":
        return this.terminal(node.ranges, node.negated);
      case "alt": {
        const id = this.fresh();
        this.alternatives(id, node);
        return id;
      }
      case "rep": {
        const id = this.fresh();
        const item = this.sequence(node.item);
        // Repeated from the left, which Earley reads in a time that grows with the text, not its square.
        if (node.op === "?") {
          this.production(id, []);
          this.production(id, item);
        } else {
          this.production(id, node.op === "*" ? [] : item);
          this.production(id, [id, ...item]);
        }
        return id;
      }
      default: {
        const id = this.fresh();
        this.production(id, this.sequence(node));
        return id;
      }
    }
  }

  private terminal(ranges: [number, number][], negated: boolean): number {
    const set = effective(ranges, negated);
    const key = set.map(([a, b]) => `${a}-${b}`).join(",");
    let t = this.terminalKeys.get(key);
    if (t === undefined) {
      t = this.terminals.length;
      const ascii = new Uint8Array(128);
      for (const [a, b] of set) for (let cp = a; cp <= Math.min(b, 127); cp++) ascii[cp] = 1;
      this.terminals.push({ ascii, ranges: set });
      this.terminalKeys.set(key, t);
    }
    return -1 - t;
  }

  private findNullable() {
    this.nullable = this.byLhs.map(() => false);
    for (let changed = true; changed; ) {
      changed = false;
      for (let p = 0; p < this.lhs.length; p++) {
        if (this.nullable[this.lhs[p]!]) continue;
        if (this.rhs[p]!.every((s) => s >= 0 && this.nullable[s])) {
          this.nullable[this.lhs[p]!] = true;
          changed = true;
        }
      }
    }
  }

  private matches(t: number, cp: number): boolean {
    const terminal = this.terminals[-1 - t]!;
    if (cp < 128) return terminal.ascii[cp] === 1;
    for (const [a, b] of terminal.ranges) if (cp >= a && cp <= b) return true;
    return false;
  }

  // How far the grammar reads `text` from the rule `entry`: the whole of it, or the character where it stops.
  read(entry: string, text: string): { ok: true } | { ok: false; at: number } {
    const start = this.ids.get(entry);
    if (start === undefined) throw new Error(`no rule ${entry}`);
    const chars = [...text].map((ch) => ch.codePointAt(0)!);
    const n = chars.length;
    const W = this.width;
    const SHIFT = 2 ** 22;
    // Each set holds its items as a production, a place in it, and where the item started.
    type Set = { prod: number[]; dot: number[]; origin: number[]; seen: globalThis.Set<number>; waiting: Map<number, number[]> };
    const sets: Set[] = [];
    const made = (): Set => ({ prod: [], dot: [], origin: [], seen: new globalThis.Set(), waiting: new Map() });
    const add = (set: Set, prod: number, dot: number, origin: number) => {
      const key = (prod * W + dot) * SHIFT + origin;
      if (set.seen.has(key)) return;
      set.seen.add(key);
      set.prod.push(prod);
      set.dot.push(dot);
      set.origin.push(origin);
    };
    const predicted = new Int32Array(this.byLhs.length).fill(-1);
    // The rule the grammar starts from, as a production of its own.
    const top = this.lhs.length;
    const topRhs = Int32Array.from([start]);
    const rhsOf = (p: number) => (p === top ? topRhs : this.rhs[p]!);
    const lhsOf = (p: number) => (p === top ? -1 : this.lhs[p]!);
    sets.push(made());
    add(sets[0]!, top, 0, 0);
    let last = 0;
    for (let i = 0; i <= n; i++) {
      const set = sets[i]!;
      if (!set.prod.length) break;
      last = i;
      const scanning: number[] = [];
      for (let k = 0; k < set.prod.length; k++) {
        const prod = set.prod[k]!;
        const dot = set.dot[k]!;
        const origin = set.origin[k]!;
        const rhs = rhsOf(prod);
        if (dot === rhs.length) {
          if (origin === i) continue;
          const from = sets[origin]!;
          const waiting = from.waiting.get(lhsOf(prod));
          if (waiting) for (const w of waiting) add(set, from.prod[w]!, from.dot[w]! + 1, from.origin[w]!);
          continue;
        }
        const next = rhs[dot]!;
        if (next < 0) {
          scanning.push(k);
          continue;
        }
        let list = set.waiting.get(next);
        if (!list) set.waiting.set(next, (list = []));
        list.push(k);
        if (predicted[next] !== i) {
          predicted[next] = i;
          for (const p of this.byLhs[next]!) add(set, p, 0, i);
        }
        if (this.nullable[next]) add(set, prod, dot + 1, origin);
      }
      if (i === n) break;
      const cp = chars[i]!;
      const following = made();
      for (const k of scanning) {
        const prod = set.prod[k]!;
        const dot = set.dot[k]!;
        if (this.matches(rhsOf(prod)[dot]!, cp)) add(following, prod, dot + 1, set.origin[k]!);
      }
      sets.push(following);
    }
    const end = sets[n];
    if (end && last === n) {
      for (let k = 0; k < end.prod.length; k++) if (end.prod[k] === top && end.dot[k] === 1 && end.origin[k] === 0) return { ok: true };
    }
    return { ok: false, at: last };
  }
}
