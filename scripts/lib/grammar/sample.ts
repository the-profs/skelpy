// Texts the grammar takes, made at random from a seed: what a model held by the grammar could write. The parser is
// given each, and reads it, or refuses it by a rule the grammar says it does not hold.
import { effective, type Core, type Node } from "./core.ts";

// The characters a sample is written with, where a set allows them: those of a program, and one that is not ASCII.
const CHARACTERS = [..."abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 _.,:;-+*/=<>!?()[]{}'\"#@&%\n\té"].map((ch) => ch.codePointAt(0)!);

export class Sampler {
  private readonly height = new Map<string, number>();
  private state: number;

  // `depth` is how many rules deep a sample goes before it takes the shortest way out of each.
  // `size` is how many pieces it writes before it does the same everywhere.
  constructor(private readonly core: Core, seed: number, private readonly depth = 24, private readonly size = 400) {
    this.state = seed >>> 0 || 1;
    this.heights();
  }

  // The least depth of rules a text of each rule needs, so that a sample always ends.
  private heights() {
    for (const name of this.core.rules.keys()) this.height.set(name, Infinity);
    for (let changed = true; changed; ) {
      changed = false;
      for (const [name, node] of this.core.rules) {
        const h = 1 + this.of(node);
        if (h < this.height.get(name)!) {
          this.height.set(name, h);
          changed = true;
        }
      }
    }
  }

  private of(node: Node): number {
    switch (node.k) {
      case "ref":
        return this.height.get(node.name)!;
      case "seq":
        return Math.max(0, ...node.items.map((item) => this.of(item)));
      case "alt":
        return Math.min(...node.items.map((item) => this.of(item)));
      case "rep":
        return node.op === "+" ? this.of(node.item) : 0;
      default:
        return 0;
    }
  }

  // xorshift32: the same seed makes the same samples on every machine.
  private next(): number {
    let x = this.state;
    x ^= x << 13;
    x >>>= 0;
    x ^= x >>> 17;
    x ^= x << 5;
    x >>>= 0;
    this.state = x;
    return x;
  }

  private below(n: number): number {
    return this.next() % n;
  }

  sample(entry: string): string {
    const out: string[] = [];
    this.write({ k: "ref", name: entry }, 0, out);
    return out.join("");
  }

  private write(node: Node, depth: number, out: string[]) {
    const deep = depth > this.depth || out.length > this.size;
    switch (node.k) {
      case "lit":
        out.push(node.s);
        return;
      case "empty":
        return;
      case "class": {
        const set = effective(node.ranges, node.negated);
        const allowed = CHARACTERS.filter((cp) => set.some(([a, b]) => a <= cp && cp <= b));
        out.push(String.fromCodePoint(allowed.length ? allowed[this.below(allowed.length)]! : set[0]![0]));
        return;
      }
      case "ref":
        this.write(this.core.rules.get(node.name)!, depth + 1, out);
        return;
      case "seq":
        for (const item of node.items) this.write(item, depth, out);
        return;
      case "alt": {
        let items = node.items;
        if (deep) {
          const least = Math.min(...items.map((item) => this.of(item)));
          items = items.filter((item) => this.of(item) === least);
        }
        this.write(items[this.below(items.length)]!, depth, out);
        return;
      }
      case "rep": {
        let n = node.op === "+" ? 1 : 0;
        if (!deep) {
          if (node.op === "?") n = this.below(2);
          else while (n < 4 && this.below(2) === 0) n++;
        }
        for (let i = 0; i < n; i++) this.write(node.item, depth, out);
        return;
      }
    }
  }
}
