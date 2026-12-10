import { describe, expect, test } from "bun:test";
import { load, mistakesOf, programOf } from "./helpers.ts";

const program = (body: string, head = "") => `
  shared n = 1
  ${head}
  ${body}
  screen Page { text "{n}" }
`;
const refused = (source: string, message: RegExp) => expect(() => load(source)).toThrow(message);

describe("a name means one thing", () => {
  test("caller, operator and clock cannot be made by a program", () => {
    for (const name of ["caller", "operator", "clock"]) {
      refused(program(`effect e(${name}: Id) {\n allow anyone\n n <- 1\n }`), new RegExp(`${name} is .*cannot take its name`));
      refused(program(`effect e() {\n allow anyone\n let ${name} = 3\n n <- 1\n }`), new RegExp(`${name} is .*cannot take its name`));
      refused(program(`pure p(${name}: Int) -> Int { ${name} }`), new RegExp(name));
      refused(`shared ${name} = 1\nscreen Page { text "x" }`, new RegExp(name));
    }
  });

  test("an effect cannot walk into a second row by renaming caller", () => {
    refused(
      `record R { id: Id, v: Int }
       shared rs: List[R] = []
       effect e(other: Id) {
         allow anyone
         rs[caller] <- R { id: caller, v: 1 }
         let caller = other
         rs[caller] <- R { id: caller, v: 2 }
       }
       screen Page { text "x" }`,
      /caller is .*cannot take its name/,
    );
  });

  test("a parameter or a variable does not hide a declared name", () => {
    refused(program("effect e(n: Int) {\n allow anyone\n n <- n + 1\n }"), /n is already a shared/);
    refused(program("effect e() {\n allow anyone\n let n = 5\n n <- 2\n }"), /n is already a shared/);
    refused(program("pure p(x: Int) -> Int { x }\npure q(p: Int) -> Int { p }"), /p is already a pure/);
  });

  test("a variable does not hide one made before it", () => {
    refused(program("effect e(a: Int) {\n allow anyone\n let a = 2\n n <- a\n }"), /a is already made here/);
    refused(program("effect e() {\n allow anyone\n let a = 1\n if true {\n let a = 2\n n <- a\n }\n }"), /a is already made here/);
    refused(program("pure q(total: Int) -> Int { fold([1], 0) { total, x in total + x } }"), /total is already made here/);
  });

  test("two blocks may use one name, and so may two tests of an option", () => {
    expect(() => load(program(`effect e() {
      allow anyone
      if true {
        let a = 1
        n <- a
      } else {
        let a = 2
        n <- a
      }
    }`))).not.toThrow();
    expect(() => load(`
      record R { id: Id, v: Int }
      shared rs: List[R] = []
      effect e(a: Id) {
        allow anyone
        if rs[a] is some(x) { n <- x.v }
        if rs[a] is some(x) { n <- x.v }
      }
      shared n = 0
      screen Page { text "{n}" }
    `)).not.toThrow();
  });

  test("a secret parameter may ask for the secret of its own name", () => {
    expect(() => load(`
      secret db = connect("memory://app")
      shared out = 0
      effect charge(db: secret, total: Int) {
        allow anyone
        out <- total
      }
      screen Page { text "{out}" }
    `)).not.toThrow();
  });

  test("a name is declared once, whatever it names", () => {
    refused(`shared n = 1\nshared n = 2\nscreen Page { text "x" }`, /n is already declared as a shared/);
    refused(program("effect e() {\n allow anyone\n n <- 1\n }\neffect e() {\n allow anyone\n n <- 2\n }"), /e is already declared as a effect/);
    refused(program("pure f() -> Int { 1 }\neffect f() {\n allow anyone\n n <- 1\n }"), /f is already declared as a pure/);
    // A screen is named by its file, so two of one name are two files in two folders.
    const view = (text: string) => `<skelpy setup screen>\n</skelpy>\n\n<template>\n  <p>${text}</p>\n</template>\n`;
    const twins = mistakesOf(() => programOf({ "sky.json": `{ "name": "app", "version": "0.1.0", "main": "app.sky" }`, "app.sky": "shared S = 1\n", "S.skyview": view("a"), "ui/S.skyview": view("b") })).map((one) => one.reason);
    expect(twins).toContain("S is a view of S.skyview too, and a screen or a component has one name in the program");
    expect(twins).toContain("S is a name of the program's entry too");
    refused(program("record n { x: Int }"), /n is already declared as a shared/);
    refused(`enum E { A B }\nrecord A { x: Int }\nshared n = 1\nscreen Page { text "x" }`, /A is already declared as a tag/);
  });

  test("a parameter, a field, or a view field is given once", () => {
    refused(program("effect e(a: Int, a: Int) {\n allow anyone\n n <- a\n }"), /a is given twice as a parameter|a is already made here/);
    refused(`record R { a: Int\n a: Int }\nshared n = 1\nscreen Page { text "x" }`, /a is given twice as a field of R/);
  });

  test("the error says where the first one is", () => {
    try {
      load(`shared n = 1\nshared n = 2\nscreen Page { text "x" }`);
      throw new Error("compiled");
    } catch (error) {
      expect((error as { help?: string }).help).toBe("the first one is on line 1");
    }
  });

  test("a test may not name a session as a declared name, and names its tests once", () => {
    refused(program('test "t" {\n session n\n }'), /n is already a shared/);
    refused(program('test "t" {\n session anna\n }\ntest "t" {\n session anna\n }'), /a test named "t" is already/);
  });
});
