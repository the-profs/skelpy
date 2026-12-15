// The grammar of docs/spec/grammar.md against the parser: every file of the programs of the conformance suite that the
// parser reads, the grammar takes, and every one it refuses, the grammar refuses or a rule the grammar does not hold
// refuses; every text the grammar writes at random, the parser reads, or refuses by such a rule. The published
// grammars are what the specification makes, and say what it says.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { grammarCore, published, SPEC } from "../scripts/grammar.ts";
import { effective, type Node } from "../scripts/lib/grammar/core.ts";
import { Recognizer } from "../scripts/lib/grammar/earley.ts";
import { programFiles, type Entry } from "../scripts/lib/grammar/files.ts";
import { gbnf, lark, larkTerminals, plain, reached, terminalName, type Form } from "../scripts/lib/grammar/publish.ts";
import { readGrammar, type Written } from "../scripts/lib/grammar/read.ts";
import { rereadGbnf, rereadLark } from "../scripts/lib/grammar/reread.ts";
import { Sampler } from "../scripts/lib/grammar/sample.ts";
import { KEYWORDS } from "../src/syntax/lexer.ts";
import { AGGREGATES, NOT_CURRENCIES, parse, PREC, UNITS, type Item } from "../src/syntax/parser.ts";
import { EVENTS, FORBIDDEN, NAMED, parseIcon, parseView, VOID } from "../src/syntax/view.ts";

const root = join(import.meta.dir, "..");
const spec = readFileSync(SPEC, "utf8");
const core = grammarCore();
const recognizer = new Recognizer(core);

// Each rule the grammar does not hold, as the specification names it, and the mistakes it is refused with.
const RULES: Record<string, RegExp> = {
  "end-tag": /^<\/\S+> closes <\S+>$/,
  once: / says .+ once\b|^\S+ is already set$| is written twice in <| is given twice$/,
  int: / is larger than an Int holds, /,
  depth: / is nested deeper than \d+ levels$/,
  address: / is not an address of (a model|a service): |^an address holds no password|^the address of a service is where its paths start|^a model is named, as its address knows it$|^a key is read from the environment$/,
  character: / is not a character$/,
  link: / is an address of the web, mailto:, or a path, and not |^an animation does not set an address$/,
  "setup-end": /<skelpy setup>|<\/skelpy>/,
};

// The parser's reading of a text: nothing when it parses, else its mistake without its place.
function parsed(entry: Entry, text: string, file: string): { mistake?: string; old?: boolean } {
  try {
    const items = entry === "module" ? parse(text, file) : entry === "view" ? parseView(text, file) : [parseIcon(text, file)];
    return { old: items.some((item) => item.k === "old-screen" || item.k === "old-component") };
  } catch (err) {
    return { mistake: (err as Error).message.replace(/^\S*?:?\d+:\d+: /, "").split("\n")[0]! };
  }
}

function ruleOf(mistake: string): string | undefined {
  return Object.entries(RULES).find(([, pattern]) => pattern.test(mistake))?.[0];
}

describe("the grammar", () => {
  test("is written in the specification, and the published grammars are what it makes", () => {
    for (const [path, text] of published(core)) expect({ path, current: readFileSync(path, "utf8") === text }).toEqual({ path, current: true });
  });

  test("each published grammar holds the rules of the specification, as they are", () => {
    const same = (form: Form, reread: Map<string, Node>, entries: string[]) => {
      for (const name of reached(core, entries)) {
        const body = plain(core.rules.get(name)!)!;
        expect({ rule: name, body: shape(reread.get(form.name(name))!, (n) => n) }).toEqual({ rule: name, body: shape(body, form.name) });
      }
    };
    const files = [...published(core).values()];
    same(gbnf, rereadGbnf(files[0]!), ["module"]);
    same(gbnf, rereadGbnf(files[1]!), ["view"]);
    same(gbnf, rereadGbnf(files[2]!), ["icon"]);
    // In Lark, a rule of characters that names no rule of the language is one terminal, and the rules are the others.
    const terminals = larkTerminals(core);
    const read = rereadLark(files[3]!);
    const name = (rule: string) => (terminals.has(rule) ? terminalName(rule) : lark.name(rule));
    for (const [written, body] of read.rules) {
      const rule = [...core.rules.keys()].find((key) => lark.name(key) === written)!;
      expect({ rule, body: shape(body, (n) => n) }).toEqual({ rule, body: shape(plain(core.rules.get(rule)!)!, name) });
    }
    // The terminals written are the ones the rules name, each with the pattern made from its rule.
    const patterns = new Map([...terminals].map(([rule, pattern]) => [terminalName(rule), pattern]));
    const named = new Set<string>();
    for (const body of read.rules.values()) refsOf(body, (ref) => patterns.has(ref) && named.add(ref));
    expect(named.size).toBeGreaterThan(20);
    expect(read.terminals).toEqual(new Map([...named].sort().map((ref) => [ref, patterns.get(ref)!])));
  });

  test("each terminal of Lark takes what its rule takes, and nothing else", () => {
    const sampler = new Sampler(core, 20261215);
    for (const [rule, pattern] of larkTerminals(core)) {
      // Python and JavaScript read these patterns alike; JavaScript writes a character past U+FFFF in braces.
      const regex = new RegExp(`^(?:${pattern.replace(/\\U([0-9A-F]{8})/g, (_, hex) => `\\u{${hex.replace(/^0+/, "")}}`)})$`, "u");
      for (let i = 0; i < 25; i++) {
        const text = sampler.sample(rule);
        expect({ rule, text, takes: regex.test(text) }).toEqual({ rule, text, takes: true });
        for (const more of ["a", "_", "-", " ", "/", "\n", "\"", "{", "<", "0"]) {
          const longer = text + more;
          expect({ rule, longer, takes: regex.test(longer) }).toEqual({ rule, longer, takes: recognizer.read(rule, longer).ok });
        }
      }
    }
  });

  test("takes every file of the programs of the cases that the parser reads, and only those but by its rules", () => {
    const wrong: string[] = [];
    for (const { path, name, entry } of programFiles(join(root, "conformance/cases"))) {
      const text = readFileSync(path, "utf8");
      const { mistake, old } = parsed(entry, text, name);
      // A screen of nodes in a module is read only so that `check --fix` can move it to a view: it is not Skelpy.
      if (old) continue;
      const read = recognizer.read(entry, text);
      if (mistake === undefined && !read.ok) {
        const before = [...text].slice(0, read.at).join("");
        wrong.push(`${path}:${before.split("\n").length}: the parser reads it, and the grammar stops`);
      }
      if (mistake !== undefined && read.ok && !ruleOf(mistake)) wrong.push(`${path}: the grammar takes it, and the parser says ${mistake}`);
    }
    expect(wrong).toEqual([]);
  }, 120_000);

  test("writes only what the parser reads, or refuses by a rule the grammar does not hold", () => {
    const wrong: string[] = [];
    for (const [entry, file] of [["module", "s.sky"], ["view", "Sample.skyview"], ["icon", "icons/Sample.svg"]] as const) {
      const sampler = new Sampler(core, 20261215);
      for (let i = 0; i < 300; i++) {
        const text = sampler.sample(entry);
        const { mistake } = parsed(entry, text, file);
        if (mistake !== undefined && !ruleOf(mistake)) wrong.push(`${entry}: ${mistake}\n${text}`);
      }
    }
    expect(wrong).toEqual([]);
  }, 120_000);

  test("lists the rules it does not hold, each with the mistakes it is refused with", () => {
    const table = spec.slice(spec.indexOf("## What the grammar does not hold"));
    const named = [...table.matchAll(/^\| `([a-z-]+)` \|/gm)].map((m) => m[1]);
    expect(named.sort()).toEqual(Object.keys(RULES).sort());
  });

  test("says the words of the language, and the other lists, as the lexer and the parser hold them", () => {
    const written = readGrammar(spec);
    const texts = (name: string) => literals(written.get(name)!.body);
    expect(texts("keyword").sort()).toEqual([...KEYWORDS].sort());
    expect(texts("unit").sort()).toEqual([...UNITS].sort());
    expect(texts("aggregate_name").sort()).toEqual([...AGGREGATES].sort());
    expect(texts("event_name").sort()).toEqual([...EVENTS].sort());
    const currency = written.get("currency")!.body as Written & { k: "diff" };
    expect(literals(currency.minus).sort()).toEqual([...NOT_CURRENCIES, ...[...KEYWORDS].filter((k) => /^[a-z]{3}$/.test(k))].sort());
    const entity = literals(written.get("entity")!.body).filter((s) => /^[a-z]+$/.test(s));
    expect(entity.sort()).toEqual(Object.keys(NAMED).sort());
    // A void element is written without its end, and one that runs code or loads a page is not written at all.
    const tag = written.get("html_tag")!.body as Written & { k: "diff" };
    const voids = [...texts("void_tag"), "input"];
    expect(voids.sort()).toEqual([...VOID].filter((t) => !FORBIDDEN.has(t)).sort());
    for (const t of [...FORBIDDEN, ...VOID]) expect(literals(tag.minus)).toContain(t);
    const table = spec.slice(spec.indexOf("How tightly each operator binds"), spec.indexOf("## A view"));
    const binds: Record<string, number> = {};
    for (const m of table.matchAll(/^\| ((?:`[^`]+` ?)+) \| (\d) \|$/gm)) for (const op of m[1]!.matchAll(/`([^`]+)`/g)) binds[op[1]!] = Number(m[2]);
    expect(binds).toEqual({ ...PREC, is: 3, in: 3 });
  });
});

// What the parser reads on a line, as the grammar's `~` says it: on the line where what comes before ends.
describe("what is on a line", () => {
  const first = (source: string) => parse(source)[0]!;
  const body = (source: string) => (first(`effect e() {\n${source}\n}`) as Item & { k: "effect" }).body;

  test("a currency is on the line where its value ends, the last line of a text over lines", () => {
    expect((first('shared p = f(\n1\n) eur') as Item & { k: "shared" }).init.k).toBe("currency");
    expect((first('shared p = "a\nb" eur') as Item & { k: "shared" }).init.k).toBe("currency");
    expect(() => parse("shared p = f(1)\neur")).toThrow();
  });

  test("key after the organisation of an after is the after's", () => {
    const [after] = body("after 0.ms remind() in org key k");
    expect(after).toMatchObject({ k: "after", name: "remind", key: { k: "name", n: "k" }, in: { k: "name", n: "org" } });
  });

  test("a gesture takes a text and arguments on its line only", () => {
    expect(body('tell focus\n"x"').map((stmt) => stmt.k)).toEqual(["tell", "result"]);
    expect(body('tell download "a.csv"(t)')[0]).toMatchObject({ k: "tell", op: "download", arg: "a.csv" });
  });

  test("first and last with their block are a line of their own", () => {
    expect(body("first(xs) { r in r.ok } by turn")[0]).toMatchObject({ k: "result", expr: { k: "map", agg: "first", by: "turn" } });
  });

  test("a comma after a field's purposes that the next field follows is the record's, and keep is on the line of the kind", () => {
    const record = first("record R { a: Text for support, b: Int }") as Item & { k: "record" };
    expect(record.fields.map((field) => [field.name, field.purposes])).toEqual([["a", ["support"]], ["b", undefined]]);
    const kept = first("record R { personal a of b:\n  Text keep 2.years }") as Item & { k: "record" };
    expect(kept.fields[0]!.keep).toBe(2 * 365 * 86_400_000);
  });
});

function literals(w: Written): string[] {
  if (w.k === "lit") return [w.s];
  if (w.k === "alt" || w.k === "seq") return w.items.flatMap(literals);
  if (w.k === "rep" || w.k === "gap") return literals(w.item);
  if (w.k === "diff") return literals(w.base);
  return [];
}

// A part as it reads, the same however it is grouped: sequences and choices in one another made one, and every set as
// the characters it takes.
function refsOf(node: Node, visit: (rule: string) => void): void {
  if (node.k === "ref") visit(node.name);
  else if (node.k === "rep") refsOf(node.item, visit);
  else if (node.k === "seq" || node.k === "alt") for (const item of node.items) refsOf(item, visit);
}

function shape(node: Node, name: (rule: string) => string): unknown {
  switch (node.k) {
    case "ref":
      return { ref: name(node.name) };
    case "class":
      return { set: effective(node.ranges, node.negated) };
    case "lit":
      return { lit: node.s };
    case "rep":
      return { [node.op]: shape(node.item, name) };
    case "seq":
      return { seq: node.items.flatMap((item) => (item.k === "seq" ? (shape(item, name) as { seq: unknown[] }).seq : [shape(item, name)])) };
    case "alt":
      return { alt: node.items.flatMap((item) => (item.k === "alt" ? (shape(item, name) as { alt: unknown[] }).alt : [shape(item, name)])) };
    case "empty":
      return { empty: true };
  }
}
