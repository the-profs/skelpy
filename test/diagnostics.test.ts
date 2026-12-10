import { describe, expect, test } from "bun:test";
import { CompileError, CompileErrors } from "../src/errors/errors.ts";
import { renderErrors } from "../src/errors/render.ts";
import { nearest } from "../src/errors/suggest.ts";
import { World } from "../src/runtime/world.ts";
import { load, mistakesOf, programOf, viewProgram } from "./helpers.ts";
import { vint, vtext } from "../src/value/value.ts";

const program = `record Item { id: Id, label: Text, n: Int }
shared items = []
shared count = 0
effect add(text_label: Text) {
  allow anyone
  items[caller] <- Item { id: caller, lable: text_label, n: "one" }
  count <- cnt + 1
}
screen Page { text "{count}" }
`;

function failure(source: string): CompileError {
  try {
    load(source);
  } catch (error) {
    if (error instanceof CompileError) return error;
    throw error;
  }
  throw new Error("the program compiled");
}

describe("a mistake is shown where it is", () => {
  test("every mistake is found in one pass, and the first is what `message` says", () => {
    const error = failure(program);
    expect(error).toBeInstanceOf(CompileErrors);
    const all = (error as CompileErrors).all;
    expect(all.map((item) => item.reason)).toEqual([
      "Item has no field lable",
      "n of Item is Int, found Text",
      "Item needs label",
      "unknown name cnt",
    ]);
    expect(error.message).toBe("6:39: Item has no field lable");
  });

  test("the mark is under the word that is wrong", () => {
    const text = renderErrors(failure(program), "shop.sky", program)!;
    expect(text).toContain("error: Item has no field lable\n --> shop.sky:6:39");
    expect(text).toContain("6 |   items[caller] <- Item { id: caller, lable: text_label, n: \"one\" }");
    expect(text).toContain(`  | ${" ".repeat(38)}^^^^^\n  = help: did you mean \`label\`?`);
    expect(text.endsWith("4 errors")).toBe(true);
  });

  test("a field read names the field, not the whole expression", () => {
    const source = `${program.split("effect")[0]}effect f() {\n  allow anyone\n  let a = Item { id: caller, label: \"a\", n: 1 }\n  count <- a.lable\n}\nscreen Page { text "{count}" }\n`;
    const text = renderErrors(failure(source), "x.sky", source)!;
    expect(text).toContain("^^^^^");
    expect(text).toMatch(/\n {2}\| {14}\^{5}\n/);
  });

  test("one mistake reads without a count, and a place without its line reads as a place", () => {
    const one = `${program.split("effect")[0]}effect f() {\n  allow anyone\n  count <- cnt\n}\nscreen Page { text "{count}" }\n`;
    const error = failure(one);
    expect(renderErrors(error, "x.sky", one)).not.toContain("errors");
    const bare = renderErrors(error, "x.sky", null)!;
    expect(bare).toContain("--> x.sky:");
    expect(bare).not.toContain("|");
  });

  test("what is not a mistake of the program is not rendered", () => {
    expect(renderErrors(new Error("disk full"), "x.sky", "")).toBeNull();
  });
});

describe("the name that was meant", () => {
  test("a slip of the keys finds its word, a swap counts as one slip", () => {
    expect(nearest("lable", ["label", "name"])).toBe("label");
    expect(nearest("cuont", ["count", "total"])).toBe("count");
    expect(nearest("itms", ["items", "count"])).toBe("items");
  });

  test("another word is not offered, and the same word is not offered back", () => {
    expect(nearest("balance", ["label", "count"])).toBeUndefined();
    expect(nearest("label", ["label"])).toBeUndefined();
    expect(nearest("x", ["y"])).toBe("y");
  });
});

describe("a mistake is placed where it is written", () => {
  const all = (source: string) => {
    const error = failure(source);
    return error instanceof CompileErrors ? error.all : [error];
  };

  test("a mistake in a hole of a text is at its place in the file", () => {
    const view = (template: string) => mistakesOf(() => programOf(viewProgram(`<skelpy setup screen home>\n</skelpy>\n\n<template>\n${template}\n</template>\n`)))[0]!;
    const error = view(`  <p>here: {presence.nothing}</p>`);
    expect([error.span.file, error.span.line, error.span.col]).toEqual(["Home.skyview", 5, 22]);
    const preview = view(`  <div>\n    <p>then {preview hal()}</p>\n  </div>`);
    expect([preview.span.line, preview.span.col]).toEqual([6, 14]);
    const inModule = failure(`pure p() -> Text {\n  "here: {nothing}"\n}\n`);
    expect([inModule.span.line, inModule.span.col]).toEqual([2, 11]);
  });

  test("a brace is written \\{, a hole is closed, and a hole is only in a text that is a value", () => {
    expect(failure(`pure p() -> Text { "{n" }`).reason).toContain("is not closed");
    expect(failure(`pure p() -> Text { "n}" }`).reason).toContain("closes nothing");
    const world = new World(load(`shared s = "a \\{b\\} c"`));
    expect(world.read("s")).toEqual(vtext("a {b} c"));
    // A hole in any text that is a value is filled, and checked as any expression.
    expect(failure(`shared n = 0\neffect e() {\n  allow anyone\n  reject "n {zzz}"\n}\n`).reason).toContain("unknown name zzz");
    expect(failure(`test "a {b}" {\n  expect true\n}\n`).reason).toContain("nothing would fill it");
  });

  test("an escape is one the text knows", () => {
    expect(failure(`screen Page { text "a\\qb" }`).reason).toContain("\\q is not an escape");
    expect(() => load(`screen Page { text "a\\tb" }`)).not.toThrow();
  });

  test("a deep expression is refused at its place, without running out of stack", () => {
    const error = failure(`pure f() -> Int { ${Array(5000).fill("1").join(" + ")} }\nscreen Page { text "x" }`);
    expect(error.reason).toContain("nested deeper than 200");
    expect(error.span.line).toBe(1);
    expect(failure(`pure f() -> Int { ${"(".repeat(5000)}1${")".repeat(5000)} }`).reason).toContain("nested deeper than 200");
  });

  test("mistakes in different items are reported together, and an item is marked at its name", () => {
    const errors = all(`pure p() -> Int { q() }\npure r() -> Int { z() }\nscreen Page { text "x" }\n`);
    expect(errors.map((error) => error.message)).toEqual(["1:19: unknown pure q", "2:19: unknown pure z"]);
    const view = failure(`record G { id: Id }\nview V(G) {\n  id\n}\nscreen Page { text "x" }\n`);
    expect([view.span.line, view.span.col]).toEqual([2, 6]);
  });
});

describe("what was missing to write a comparison", () => {
  test("<=, >=, %, and else if", () => {
    const world = new World(load(`
      shared out = ""
      pure grade(n: Int) -> Text {
        if n >= 90 { "a" } else if n >= 70 { "b" } else { "c" }
      }
      effect mark(n: Int) {
        allow anyone
        if n % 2 == 0 and n <= 100 {
          out <- grade(n)
        } else if n > 100 {
          out <- "too high"
        } else {
          out <- "odd"
        }
      }
      screen Page {
        if out == "a" { text "top" } else if out == "b" { text "good" } else { text "{out}" }
      }
    `));
    const read = () => world.read("out");
    world.call("mark", "anna", [vint(92)]);
    expect(read()).toEqual(vtext("a"));
    world.call("mark", "anna", [vint(70)]);
    expect(read()).toEqual(vtext("b"));
    world.call("mark", "anna", [vint(71)]);
    expect(read()).toEqual(vtext("odd"));
    world.call("mark", "anna", [vint(102)]);
    expect(read()).toEqual(vtext("too high"));
    expect(failure(`shared m = 1 eur\npure f() -> Money[eur] { m % 2 }\nscreen Page { text "x" }`).reason).toContain("money cannot be divided");
  });
});

describe("the common words are names", () => {
  test("a field, a parameter, and a binding may be called as a screen's node or a form's word", () => {
    const world = new World(load(`
      record Line {
        id: Id
        text: Text
        key: Text
        limit: Int
        row: Int
      }
      shared lines: List[Line] = []
      pure check(text: Text) -> Bool { text != "" }
      effect add(text: Text, limit: Int, at: Int) {
        allow anyone
        if check(text) and limit >= at {
          lines[caller] <- Line { id: caller, text: text, key: "k", limit: limit, row: at }
        }
      }
      effect show_row(extra: Int) {
        allow anyone
        if lines[caller] is some(row) {
          lines[caller].row <- row.row + extra
        }
      }
      screen Page {
        local text = ""
        column {
          input text check check placeholder "say something"
          text "{text}"
        }
      }
    `));
    world.call("add", "anna", [vtext("hi"), vint(5), vint(3)]);
    world.call("show_row", "anna", [vint(1)]);
    expect(JSON.stringify(world.read("lines"), (_, v) => (typeof v === "bigint" ? Number(v) : v))).toContain('"n":4');
  });

  test("a keyword cannot be bound, and says so", () => {
    expect(failure(`shared rs = []\neffect e(id: Id) {\n  allow anyone\n  if rs[id] is some(record) { reject "x" }\n}\nscreen Page { text "x" }`).reason).toContain("record is a word of the language");
  });
});

describe("the reference says the words of the language", () => {
  test("its keyword list is the lexer's", async () => {
    const { KEYWORDS } = await import("../src/syntax/lexer.ts");
    const reference = await Bun.file(new URL("../docs/reference.md", import.meta.url)).text();
    const section = reference.slice(reference.indexOf("## Keywords"), reference.indexOf("\n\n", reference.indexOf("## Keywords") + 13));
    const listed = [...section.matchAll(/`([a-z_]+)`/g)].map((m) => m[1]);
    expect(listed).toEqual([...KEYWORDS]);
  });
});

describe("small gaps that were closed", () => {
  test("a row is found by its Id, a list by its position, and a shared list never by position", () => {
    const rows = `record R {\n  id: Id\n  n: Int\n}\nshared rs: List[R] = []\nshared ns: List[Int] = []\n`;
    expect(failure(`${rows}pure f(k: Int) -> Bool { rs[k] is some }\nscreen Page { text "x" }`).reason).toContain("read by the id of a row");
    expect(failure(`${rows}pure f(k: Int) -> Bool { ns[k] is some }\nscreen Page { text "x" }`).reason).toContain("is shared, and a position in it moves");
    expect(() => load(`${rows}pure f(xs: List[Int]) -> Bool { xs[0] is some }\nscreen Page { text "x" }`)).not.toThrow();
  });

  test("a screen names the row it found, a record cannot hold itself through another, and a tag before a block is a tag", () => {
    // A window is never sent a collection: it reads rows through a flow.
    expect(() => load(`record R {\n  id: Id\n  n: Int\n}\nshared rs: List[R] = []\nscreen Page {\n  if rs[caller] is some(r) { text "{r.n}" } else { text "none" }\n}\n`)).toThrow(/rs is a collection, and a screen reads its rows through a flow/);
    expect(failure(`record A {\n  id: Id\n  b: B\n}\nrecord B {\n  id: Id\n  a: A\n}\nscreen Page { text "x" }`).reason).toContain("A contains itself: A -> B -> A");
    expect(() => load(`record A {\n  id: Id\n  b: Option[B]\n}\nrecord B {\n  id: Id\n  a: A\n}\nscreen Page { text "x" }`)).not.toThrow();
    expect(() => load(`enum S { Paid Open }\nshared s = Paid\neffect e() {\n  allow anyone\n  if s == Paid {\n  }\n}\nscreen Page { text "x" }`)).not.toThrow();
  });

  test("a program with tests and no screen runs them, and a missing row says so", () => {
    expect(new World(load(`shared n = 0\neffect e() {\n  allow anyone\n  n <- 1\n}\ntest "t" {\n  session anna\n  e() as anna\n  expect n == 1\n}\n`)).runTests()).toEqual([]);
    const failed = new World(load(`record R {\n  id: Id\n  n: Int\n}\nshared rs: List[R] = []\ntest "t" {\n  expect rs[caller].n == 1\n}\n`)).runTests();
    expect(failed).toEqual(["t: expected rs[caller].n == 1, and rs[caller] is not there"]);
  });
});

describe("rule 10: allow comes first, and nothing is allowed by default", () => {
  test("an effect that does not begin with allow does not compile, and one refused by allow changes nothing", () => {
    expect(failure(`shared n = 0\neffect bump() {\n  n <- n + 1\n  allow anyone\n}\nscreen Page { text "x" }`).reason).toContain("must start with allow");
    expect(failure(`shared n = 0\neffect bump() {\n  n <- n + 1\n}\nscreen Page { text "x" }`).reason).toContain("must start with allow");
    const world = new World(load(`shared n = 0\neffect bump() {\n  allow caller == operator\n  n <- n + 1\n}\nscreen Page { text "x" }`));
    world.session("anna");
    const before = world.log.length;
    const refused = world.call("bump", "anna");
    expect(refused.ok).toBe(false);
    expect(world.read("n")).toEqual(vint(0));
    expect(world.log.length).toBe(before);
  });
});
