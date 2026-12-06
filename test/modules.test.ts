// A program in many files: docs/design/modules.md.
import { describe, expect, test } from "bun:test";
import { CompileErrors, type CompileError } from "../src/errors/errors.ts";
import { mapTree, programUnits, resolveProgram } from "../src/package/package.ts";
import { World } from "../src/runtime/world.ts";
import { encode } from "../src/value/codec.ts";
import { vint } from "../src/value/value.ts";

const program = (files: Record<string, string>, entry = "app.sky") => resolveProgram(files[entry]!, mapTree(new Map(Object.entries(files))), entry);

// Every mistake of a program, as `file:line: reason`.
function mistakes(files: Record<string, string>): string[] {
  try {
    program(files);
    return [];
  } catch (err) {
    const all: CompileError[] = err instanceof CompileErrors ? err.all : [err as CompileError];
    return all.map((one) => `${one.span.file ?? "app.sky"}:${one.span.line}: ${one.reason}`);
  }
}

const orders = `export record Order {
  id: Id
  qty: Int
}

export shared orders: List[Order] = []

export effect place(qty: Int) {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, qty: double(qty) }
}

pure double(n: Int) -> Int { n * 2 }

export pure placed() -> Int { count(orders) { o in o.qty > 0 } }

export screen Detail(id: Id) {
  text "order"
}

export pure label() -> Text { "orders" }
`;

describe("a program in many files", () => {
  test("a screen does not read a collection, even through a pure of another file", () => {
    const found = mistakes({ "app.sky": `import orders\n\nscreen Home {\n  text "{orders.placed()}"\n}\n`, "orders.sky": orders });
    expect(found).toEqual(["app.sky:4: orders.placed reads orders.orders, a collection, and a screen reads its rows through a flow"]);
  });

  test("a module's exports are reached through its name, or brought in by name", () => {
    const prog = program({
      "app.sky": `import orders\nimport orders.lines { Line, total as sum_lines }\n\nscreen Home {\n  text "{orders.label()}"\n  button "buy" -> orders.place(3)\n}\n\npure first(l: Line) -> Int { sum_lines([l]) }\n`,
      "orders.sky": orders,
      "orders/lines.sky": `export record Line {\n  qty: Int\n}\n\nexport pure total(ls: List[Line]) -> Int { sum(ls, 0) { l in l.qty } }\n`,
    });
    expect([...prog.effects.keys()]).toContain("orders.place");
    expect([...prog.shared.keys()]).toEqual(["orders.orders"]);
    expect([...prog.pures.keys()].sort()).toEqual(["first", "orders.double", "orders.label", "orders.lines.total", "orders.placed"]);
    expect([...prog.records.keys()].sort()).toEqual(["orders.Order", "orders.lines.Line"]);
  });

  test("the log names what a module stores by the module, and the program's file by the name alone", () => {
    const world = new World(program({ "app.sky": `import orders\n\nshared visits = 0\n\nscreen Home {\n  text "{visits} {orders.label()}"\n}\n`, "orders.sky": orders }));
    expect(world.call("orders.place", "anna", [vint(2n)]).ok).toBe(true);
    expect(world.log.at(-1)!.name).toBe("orders.place");
    expect(world.read("visits")).toEqual(vint(0n));
    const log = new TextDecoder().decode(world.exportLog());
    expect(log).toContain("orders.orders");
    expect(encode(world.read("orders.orders")!).length).toBeGreaterThan(0);
  });

  test("a private declaration is not reached from another file", () => {
    const reached = mistakes({ "app.sky": `import orders\n\nscreen Home {\n  text "{orders.double(2)}"\n}\n`, "orders.sky": orders });
    expect(reached).toEqual(["app.sky:4: double is private to orders.sky"]);
    const brought = mistakes({ "app.sky": `import orders { double }\n\nscreen Home {\n  text "{double(2)}"\n}\n`, "orders.sky": orders });
    expect(brought[0]).toBe("app.sky:1: double is private to orders.sky");
  });

  test("only a module's own effects write its state", () => {
    const through = mistakes({
      "app.sky": `import orders\n\neffect wipe(id: Id) {\n  allow anyone\n  drop orders.orders[id]\n}\n\nscreen Home {\n  text "x"\n}\n`,
      "orders.sky": orders,
    });
    expect(through.some((line) => line.includes("written only by its own effects"))).toBe(true);
    const named = mistakes({
      "app.sky": `import orders { orders as all, Order }\n\neffect add(id: Id) {\n  allow anyone\n  all[id] <- Order { id: id, qty: 1 }\n}\n\nscreen Home {\n  text "{count(all) { o in o.qty > 0 }}"\n}\n`,
      "orders.sky": orders,
    });
    expect(named).toContain("app.sky:5: all belongs to orders.sky, and only its effects write it");
  });

  test("two files may each have a private name of their own", () => {
    const prog = program({
      "app.sky": `import a\nimport b\n\npure label() -> Text { "x" }\n\nscreen Home {\n  text "{a.one()} {b.one()} {label()}"\n}\n`,
      "a.sky": `pure label() -> Text { "a" }\n\nexport pure one() -> Text { label() }\n`,
      "b.sky": `pure label() -> Text { "b" }\n\nexport pure one() -> Text { label() }\n`,
    });
    expect([...prog.pures.keys()].sort()).toEqual(["a.label", "a.one", "b.label", "b.one", "label"]);
  });

  test("modules that import each other do not compile, and the cycle is named", () => {
    const found = mistakes({ "app.sky": `import a\n\nscreen Home {\n  text "{a.x()}"\n}\n`, "a.sky": `import b\n\nexport pure x() -> Int { b.y() }\n`, "b.sky": `import a\n\nexport pure y() -> Int { a.x() }\n` });
    expect(found).toEqual(["b.sky:1: the modules import each other: a -> b -> a"]);
  });

  test("a module under internal/ is imported only from its folder", () => {
    const files = {
      "billing/invoices.sky": `import billing.internal.tax { rate }\n\nexport pure gross(n: Int) -> Int { n + rate() }\n`,
      "billing/internal/tax.sky": `export pure rate() -> Int { 22 }\n`,
    };
    expect(mistakes({ ...files, "app.sky": `import billing.invoices\n\nscreen Home {\n  text "{invoices.gross(1)}"\n}\n` })).toEqual([]);
    const outside = mistakes({ ...files, "app.sky": `import billing.internal.tax\n\nscreen Home {\n  text "{tax.rate()}"\n}\n` });
    expect(outside).toEqual(["app.sky:1: billing.internal.tax is internal to billing"]);
  });

  test("a front file gives the names of its folder again", () => {
    const prog = program({
      "app.sky": `import billing { Invoice, issue }\n\nscreen Home {\n  text "{issue(2).total}"\n}\n\npure blank() -> Invoice { Invoice { total: 0 } }\n`,
      "billing.sky": `export import billing.invoices { Invoice, issue }\n`,
      "billing/invoices.sky": `export record Invoice {\n  total: Int\n}\n\nexport pure issue(n: Int) -> Invoice { Invoice { total: n } }\n`,
    });
    expect([...prog.records.keys()]).toEqual(["billing.invoices.Invoice"]);
  });

  test("an import or a name that nothing uses does not compile", () => {
    expect(mistakes({ "app.sky": `import orders\n\nscreen Home {\n  text "x"\n}\n`, "orders.sky": orders })).toEqual(["app.sky:1: nothing in this file uses orders"]);
    const name = mistakes({ "app.sky": `import orders { Order, place }\n\nscreen Home {\n  button "buy" -> place(1)\n}\n`, "orders.sky": orders });
    expect(name).toEqual(["app.sky:1: nothing in this file uses Order from orders"]);
  });

  test("names that clash, files that are missing, and the entry imported are refused where they are written", () => {
    expect(mistakes({ "app.sky": `import orders { place }\n\neffect place() {\n  allow anyone\n}\n\nscreen Home {\n  button "go" -> place()\n}\n`, "orders.sky": orders })[0]).toBe("app.sky:1: place is already a name of this file");
    expect(mistakes({ "app.sky": `import nowhere\n\nscreen Home {\n  text "x"\n}\n` })).toEqual(["app.sky:1: nowhere.sky is not in the program's folder"]);
    expect(mistakes({ "app.sky": `import shop\n\nscreen Home {\n  text "{shop.x()}"\n}\n`, "Shop.sky": `export pure x() -> Int { 1 }\n` })).toEqual(["app.sky:1: shop.sky is written Shop.sky in the folder"]);
    expect(mistakes({ "app.sky": `import a\n\nscreen Home {\n  text "{a.x()}"\n}\n`, "a.sky": `import app\n\nexport pure x() -> Int { app.y() }\n` })).toEqual(["a.sky:1: app.sky is the program's entry, and a module does not import it"]);
  });

  test("a name made inside a declaration does not hide one that the file brings in", () => {
    const found = mistakes({ "app.sky": `import orders { label }\n\npure twice(label: Int) -> Int { label * 2 }\n\nscreen Home {\n  text "{label()}"\n}\n`, "orders.sky": orders });
    expect(found[0]).toMatch(/^app\.sky:3: label is already a pure/);
  });

  test("a mistake inside a module is placed in its file", () => {
    const found = mistakes({ "app.sky": `import orders\n\nscreen Home {\n  text "{orders.label()}"\n}\n`, "orders.sky": orders.replace("n * 2", "n * true") });
    expect(found[0]).toMatch(/^orders\.sky:14: cannot \* Int and Bool/);
  });

  test("a screen of a module is opened by its module's name", () => {
    const world = new World(program({ "app.sky": `import orders\n\nscreen Home {\n  button "open" -> go orders.Detail(caller)\n}\n`, "orders.sky": orders }));
    // A window opens on the first screen of the entry, though the module's comes first in what is read.
    expect(world.screen).toBe("Home");
    world.session("anna");
    expect(world.go("anna", "orders.Detail", [world.session("anna")])).toBe(true);
  });

  test("the files of a program are the entry's imports, in the order that each comes after what it imports", () => {
    const { units, files } = programUnits(`import b\nimport a\n\nscreen Home {\n  text "{a.x()} {b.y()}"\n}\n`, mapTree(new Map([["a.sky", `export pure x() -> Int { 1 }\n`], ["b.sky", `import a\n\nexport pure y() -> Int { a.x() }\n`]])), "app.sky");
    expect(units.map((unit) => unit.path)).toEqual(["a", "b", ""]);
    expect([...files.keys()].sort()).toEqual(["a.sky", "b.sky"]);
  });
});
