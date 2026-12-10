import { describe, expect, test } from "bun:test";
import { CompileError } from "../src/errors/errors.ts";
import { evalHole } from "../src/eval/eval.ts";
import { elements, load } from "./helpers.ts";
import type { Ui } from "../src/syntax/ui.ts";
import { equal, vtext, type Value } from "../src/value/value.ts";
import { exprValue, valueToExpr } from "../src/wire/wire.ts";
import { mapTree } from "../src/package/package.ts";
import { moveToViews } from "../src/tools/views.ts";

// What a pure computes on a screen is what the client computes from the wire, so what the wire
// carries must evaluate the same as what the server holds.
function sent(body: string, params = "") {
  const prog = load(`pure f(${params}) -> Bool { ${body} }\nscreen Page { text "x" }`);
  const pure = prog.pures.get("f")!;
  return { original: pure.body, carried: valueToExpr(exprValue(pure.body)) };
}

describe("what the wire carries of an expression", () => {
  const cases: Array<[string, string, Array<[string, Value]>]> = [
    ["a method on text", `s.contains("ab")`, [["s", vtext("xaby")]]],
    ["a method that is false", `s.contains("ab")`, [["s", vtext("x")]]],
    ["a conditional", `if s == "a" { true } else { false }`, [["s", vtext("a")]]],
    ["a conditional that takes the other branch", `if s == "a" { true } else { false }`, [["s", vtext("b")]]],
    ["a method inside a condition", `not s.contains("q") and s == "z"`, [["s", vtext("z")]]],
  ];
  for (const [name, body, env] of cases) {
    test(`${name} evaluates the same after it was carried`, () => {
      const { original, carried } = sent(body, "s: Text");
      const scope = new Map(env);
      expect(equal(evalHole(carried, scope, new Map()), evalHole(original, scope, new Map()))).toBe(true);
    });
  }

  test("an amount in a currency is carried", () => {
    const prog = load(`pure f() -> Money[eur] { 5 eur }\nscreen Page { text "x" }`);
    const body = prog.pures.get("f")!.body;
    const carried = valueToExpr(exprValue(body));
    expect(equal(evalHole(carried, new Map(), new Map()), evalHole(body, new Map(), new Map()))).toBe(true);
  });
});

describe("an input says what it is, and what is typed is checked", () => {
  const screen = (input: string, pure = `pure ok(s: Text) -> Bool { s.contains("ab") }`) =>
    `${pure}\nscreen Page {\n local word = ""\n input word ${input}\n}`;

  test("a label comes with the input to the window, in any order with the rest", () => {
    const prog = load(screen(`label "Word" check ok hint "needs ab" placeholder "type"`));
    const label = (ui: Ui[]) => JSON.stringify(elements(ui).find((el) => el.tag === "label"));
    expect(label([...prog.screens.values()][0]!.ui)).toContain('"Word"');
    const other = load(screen(`placeholder "type" check ok hint "needs ab" label "Word"`));
    expect(label([...other.screens.values()][0]!.ui)).toContain('"Word"');
  });

  test("a record may keep a field called label", () => {
    expect(() => load(`record Item { id: Id, label: Text }\nshared items: List[Item] = []\nscreen Page { text "x" }`)).not.toThrow();
  });

  test("a check takes the Text that was typed, or nothing, and is moved to a guard that calls it so", () => {
    const moved = (source: string) => moveToViews(mapTree(new Map([["app.sky", source]])), "app.sky", "app").files.get("Page.skyview")!;
    expect(() => load(screen(`check ok`))).not.toThrow();
    expect(() => load(screen(`check ok`, `pure ok() -> Bool { true }`))).not.toThrow();
    // A guard is a condition, so a check of another kind does not compile there.
    for (const pure of [`pure ok(n: Int) -> Bool { true }`, `pure ok(a: Text, b: Text) -> Bool { true }`]) {
      expect(() => load(screen(`check ok`, pure))).toThrow(CompileError);
    }
    expect(moved(screen(`check ok`))).toContain(`:aria-invalid='word != "" and not ok(word)'`);
    expect(moved(screen(`check ok`, `pure ok() -> Bool { true }`))).toContain(`:aria-invalid='word != "" and not ok()'`);
  });
});
