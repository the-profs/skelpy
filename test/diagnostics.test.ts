import { describe, expect, test } from "bun:test";
import { CompileError, CompileErrors } from "../src/errors/errors.ts";
import { renderErrors } from "../src/errors/render.ts";
import { nearest } from "../src/errors/suggest.ts";
import { load } from "../src/runtime/world.ts";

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
