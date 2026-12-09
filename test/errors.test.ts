// The kinds of mistakes and their pages (docs/errors.md), and the fixes the compiler is sure of.
import { describe, expect, test } from "bun:test";
import { CompileError } from "../src/errors/errors.ts";
import { KINDS, kindOf } from "../src/errors/kinds.ts";
import { load } from "../src/runtime/world.ts";
import { mistakesOf, programOf } from "./helpers.ts";

const pages = await Bun.file(new URL("../docs/errors.md", import.meta.url)).text();
const sections = pages.split(/^(?=## )/m).slice(1).map((part) => ({ code: /^## (\S+)/.exec(part)![1]!, text: part }));
const mistakesIn = (source: string): CompileError[] => mistakesOf(() => load(source));

// A block of views is a program's views: each file after a line `<!-- path -->`, or Home.skyview, in a folder with
// a sky.json and an empty program beside them.
function viewMistakes(block: string): CompileError[] {
  const files: Record<string, string> = { "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }', "app.sky": "" };
  const marked = [...block.matchAll(/^<!-- (\S+) -->\n/gm)];
  if (marked.length === 0) files["Home.skyview"] = block;
  marked.forEach((mark, i) => (files[mark[1]!] = block.slice(mark.index! + mark[0].length, marked[i + 1]?.index ?? block.length)));
  return mistakesOf(() => programOf(files));
}

describe("each kind of mistake has a page, and each page shows its mistake", () => {
  test("the kinds and the pages are the same", () => {
    expect(sections.map((section) => section.code).sort()).toEqual(KINDS.map((kind) => kind.code).sort());
  });
  for (const section of sections) {
    test(section.code, () => {
      const wrong = [...section.text.matchAll(/^```sky wrong\n([\s\S]*?)^```$/gm)].map((block) => block[1]!);
      const right = [...section.text.matchAll(/^```sky\n([\s\S]*?)^```$/gm)].map((block) => block[1]!);
      for (const source of wrong) expect(mistakesIn(source).map((err) => kindOf(err.reason))).toContain(section.code);
      for (const source of right) expect(mistakesIn(source).map((err) => err.message)).toEqual([]);
      const wrongViews = [...section.text.matchAll(/^```skyview wrong\n([\s\S]*?)^```$/gm)].map((block) => block[1]!);
      const rightViews = [...section.text.matchAll(/^```skyview\n([\s\S]*?)^```$/gm)].map((block) => block[1]!);
      for (const block of wrongViews) expect(viewMistakes(block).map((err) => kindOf(err.reason))).toContain(section.code);
      for (const block of rightViews) expect(viewMistakes(block).map((err) => err.message)).toEqual([]);
      expect(wrong.length + right.length + wrongViews.length + rightViews.length + [...section.text.matchAll(/^```sky fragment\n/gm)].length).toBeGreaterThan(0);
    });
  }
});

describe("a fix the compiler is sure of", () => {
  const { fixOf, applyEdits } = require("../src/errors/fix.ts") as typeof import("../src/errors/fix.ts");
  const { diagnosticsOf } = require("../src/tools/diagnostics.ts") as typeof import("../src/tools/diagnostics.ts");
  const program = (body: string) => `shared stock = 5\nshared stack = 1\n\neffect buy() {\n  allow anyone\n  ${body}\n}\n\nscreen Page {\n  text "{stock} {stack}"\n}\n`;
  const fixes = (source: string) => (diagnosticsOf(firstError(source), "app.sky", source) ?? []).map((item) => item.fix ?? null);
  const firstError = (source: string): unknown => {
    try {
      load(source);
    } catch (err) {
      return err;
    }
    throw new Error("it compiled");
  };

  test("a slip of the keys toward one name is an edit, and toward two names that are as near is not", () => {
    const source = program("stock <- stokc - 1");
    const [fix] = fixes(source);
    expect(fix).toEqual({ title: "`stokc` to `stock`", edits: [{ line: 6, col: 12, endLine: 6, endCol: 17, text: "stock" }] });
    expect(applyEdits(source, fix!.edits).text).toBe(program("stock <- stock - 1"));
    // `stuck` is one slip from `stock` and one from `stack`: the help may say one, and no edit is made.
    expect(fixes(program("stock <- stuck - 1"))).toEqual([null]);
  });

  test("a tag, a field, and a record have the edit too", () => {
    const source = `enum State { Open Paid }\nrecord Order {\n  id: Id\n  state: State\n}\nshared orders: List[Order] = []\neffect pay(id: Id) {\n  allow anyone\n  orders[id] <- Ordr { id: id, stat: Payd }\n}\nscreen Page {\n  text "x"\n}\n`;
    const all = (text: string): string[] => {
      try {
        load(text);
        return [];
      } catch (err) {
        return (diagnosticsOf(err, "app.sky", text) ?? []).map((item) => item.fix?.title ?? item.reason);
      }
    };
    let text = source;
    const seen: string[] = [];
    for (let round = 0; round < 5; round++) {
      const left = all(text);
      if (!left.length) break;
      seen.push(...left);
      const errs = (() => {
        try {
          load(text);
        } catch (err) {
          return diagnosticsOf(err, "app.sky", text) ?? [];
        }
        return [];
      })();
      text = applyEdits(text, errs.flatMap((item) => item.fix?.edits ?? [])).text;
    }
    // The field misspelled is also a field missing; the one edit mends both.
    expect(seen).toEqual(["`Payd` to `Paid`", "`Ordr` to `Order`", "`stat` to `state`", "Order needs state"]);
    expect(all(text)).toEqual([]);
  });

  test("an edit is given only where the file holds what the compiler expects", () => {
    const err = firstError(program("stock <- stokc - 1")) as CompileError;
    // The same mistake against another text of the file: the word is not there, so there is no edit.
    expect(fixOf(err, program("stock <- stock - 1").split("\n"))).toBeNull();
    expect(fixOf(err, null)).toBeNull();
  });

  test("edits that overlap are not both made", () => {
    const made = applyEdits("abcdef", [
      { line: 1, col: 2, endLine: 1, endCol: 4, text: "X" },
      { line: 1, col: 3, endLine: 1, endCol: 5, text: "Y" },
      { line: 1, col: 6, endLine: 1, endCol: 7, text: "Z" },
    ]);
    expect(made.text).toBe("aXdeZ");
    expect(made.made.length).toBe(2);
  });
});

describe("skelpy check --fix, --json, and explain", () => {
  const { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } = require("fs") as typeof import("fs");
  const { tmpdir } = require("os") as typeof import("os");
  const { join } = require("path") as typeof import("path");
  const cli = (args: string[], cwd?: string) => {
    const run = Bun.spawnSync(["bun", join(import.meta.dir, "../src/serve/cli.ts"), ...args], { cwd });
    return { out: run.stdout.toString(), err: run.stderr.toString(), code: run.exitCode };
  };
  const app = "﻿import orders\r\nimport billing\r\n\r\nshared stok = 5\r\n\r\neffect buy() {\r\n  allow anyone\r\n  stock <- stok - 1\r\n  orders.plce(2)\r\n}\r\n";
  const orders = "export record Order {\n  id: Id\n  qty: Int\n}\n\nexport shared orders: List[Order] = []\n\nexport effect place(qty: Int) {\n  allow anyone\n  let id = Id.new()\n  orders[id] <- Order { id: id, qtty: qty }\n}\n";

  test("--fix makes every sure edit in the program's files, round after round, and keeps their marks and line ends", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-fix-"));
    try {
      writeFileSync(join(dir, "app.sky"), app);
      writeFileSync(join(dir, "orders.sky"), orders);
      writeFileSync(join(dir, "billing.sky"), "export pure tax() -> Int { 1 }\n");
      const json = JSON.parse(cli(["check", "app.sky", "--json"], dir).out);
      expect(json.errors.map((e: { kind?: string; fix?: { title: string } }) => [e.kind, e.fix?.title])).toEqual([["unknown-name", "`plce` to `place`"], ["unused-import", "take away `import billing`"]]);
      const fixed = cli(["check", "app.sky", "--fix"], dir);
      expect(fixed.out.split("\n").slice(0, 4)).toEqual(["app.sky:2:1: take away `import billing`", "app.sky:9:10: `plce` to `place`", "app.sky:7:3: `stock` to `stok`", "orders.sky:11:33: `qtty` to `qty`"]);
      expect(fixed.out).toContain("app.sky: ok");
      expect(fixed.code).toBe(0);
      const text = readFileSync(join(dir, "app.sky"), "utf8");
      expect(text.startsWith("﻿import orders\r\n\r\nshared stok")).toBe(true);
      expect(text).toContain("  stok <- stok - 1\r\n  orders.place(2)\r\n");
      expect(readFileSync(join(dir, "orders.sky"), "utf8")).toContain("Order { id: id, qty: qty }");
      // What is not sure is left, and said.
      writeFileSync(join(dir, "app.sky"), "shared n = 0\neffect bump() {\n  n <- n + 1\n}\nscreen Page {\n  text \"{n}\"\n}\n");
      const left = cli(["check", "app.sky", "--fix"], dir);
      expect(left.out).toContain("nothing the compiler is sure how to mend");
      expect(left.err).toContain("see: skelpy explain no-allow");
      expect(left.code).toBe(1);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("in a module, a name of the module is offered as the module writes it", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-fix-"));
    try {
      writeFileSync(join(dir, "app.sky"), "import shop\nscreen Page {\n  button \"x\" -> shop.buy()\n}\n");
      writeFileSync(join(dir, "shop.sky"), "export shared n = 0\nexport effect buy() {\n  allow anyone\n  after 1.min admited()\n}\neffect admitted() {\n  allow caller == clock\n  n <- n + 1\n}\n");
      // The program compiles once mended, so its screen is moved to a view.
      expect(cli(["check", "app.sky", "--fix"], dir).out).toBe("shop.sky:4:15: `admited` to `admitted`\nPage.skyview:1:1: a screen or a component written as a view\napp.sky:1:1: its screens and components moved to views\nsky.json:1:1: written for the views\nskelpy.css:1:1: written for the views\napp.sky:1:1: take away `import shop`\napp.sky: ok (1 screen, 2 effects)\n");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a package's file is not changed", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-fix-"));
    try {
      mkdirSync(join(dir, "shop"));
      writeFileSync(join(dir, "shop", "sky.json"), JSON.stringify({ name: "shop", version: "0.1.0" }));
      writeFileSync(join(dir, "shop", "shop.sky"), "export pure base() -> Int { 1 }\nexport pure twice() -> Int { bsae() * 2 }\n");
      writeFileSync(join(dir, "sky.json"), JSON.stringify({ name: "app", version: "0.1.0", require: { shop: { path: "shop" } } }));
      writeFileSync(join(dir, "app.sky"), "use shop\n\nscreen Page {\n  text \"{shop.base()}\"\n}\n");
      const before = readFileSync(join(dir, "shop", "shop.sky"), "utf8");
      const ran = cli(["check", "app.sky", "--fix"], dir);
      expect(ran.err).toContain("unknown pure bsae");
      expect(readFileSync(join(dir, "shop", "shop.sky"), "utf8")).toBe(before);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("explain prints a page, lists them, and names the nearest", () => {
    expect(cli(["explain", "two-rows"]).out).toStartWith("## two-rows");
    const listed = cli(["explain"]).out;
    for (const kind of KINDS) expect(listed).toContain(kind.code);
    const wrong = cli(["explain", "two-row"]);
    expect(wrong.code).toBe(1);
    expect(wrong.err).toContain("did you mean two-rows?");
  });
});
