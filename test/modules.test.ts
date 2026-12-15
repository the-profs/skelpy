// A program in many files: docs/design/modules.md.
import { describe, expect, test } from "bun:test";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "fs";
import { join } from "path";
import { fixProgram } from "../src/tools/fix.ts";
import { tmpdir } from "os";
import { mapTree, programUnits, resolveProgram } from "../src/package/package.ts";
import { World } from "../src/runtime/world.ts";
import { mistakesOf, programOf } from "./helpers.ts";
import { encode } from "../src/value/codec.ts";
import { show, vint } from "../src/value/value.ts";

const program = programOf;

// Every mistake of a program, as `file:line: reason`.
function mistakes(files: Record<string, string>): string[] {
  return mistakesOf(() => programOf(files)).map((one) => `${one.span.file ?? "app.sky"}:${one.span.line}: ${one.reason}`);
}

// A program whose entry is app.sky, with a screen Home written as a view: the lines of its setup, and the root of its
// template, which is on line 6 when the setup has one line.
function home(setup: string, root: string, entry = ""): Record<string, string> {
  return { "sky.json": `{ "name": "app", "version": "0.1.0", "main": "app.sky" }`, "app.sky": entry, "Home.skyview": `<skelpy setup screen home>\n${setup}\n</skelpy>\n\n<template>\n  ${root}\n</template>\n` };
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

export pure label() -> Text { "orders" }
`;

describe("a program in many files", () => {
  test("a screen does not read a collection, even through a pure of another file", () => {
    const found = mistakes({ ...home("  import orders", "<p>{orders.placed()}</p>"), "orders.sky": orders });
    expect(found).toEqual(["Home.skyview:6: orders.placed reads orders.orders, a collection, and a screen reads its rows through a flow"]);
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

  test("a screen's for walks a flow of another module, named with its module", () => {
    const shelf = `export record Book {\n  id: Id\n  title: Text\n}\n\nexport shared books: List[Book] = []\n\nexport view Card(Book) {\n  allow anyone\n  id\n  title\n}\n\nexport flow all(books) as Card limit 50 sort title\n`;
    const app = (flow: string) => `import shelf\n\nscreen Home sees shelf.Card {\n  for book in ${flow} key book.id {\n    text "{book.title}"\n  }\n}\n`;
    expect(mistakes({ "app.sky": app("shelf.all"), "shelf.sky": shelf })).toEqual([]);
    expect(mistakes({ "app.sky": app("shelf.none"), "shelf.sky": shelf })[0]).toContain("app.sky:4:");
  });

  test("a word of the language is not a name, and the mistake says so", () => {
    expect(mistakes({ "app.sky": `shared n = 0\neffect go() {\n  allow anyone\n  n <- n + 1\n}\nscreen Home {\n  text "{n}"\n}\n` })).toEqual(["app.sky:2: go is a word of the language, and not a name"]);
  });

  test("a private declaration is not reached from another file", () => {
    const reached = mistakes({ ...home("  import orders", "<p>{orders.double(2)}</p>"), "orders.sky": orders });
    expect(reached).toEqual(["Home.skyview:6: double is private to orders.sky"]);
    const brought = mistakes({ ...home("  import orders { double }", "<p>{double(2)}</p>"), "orders.sky": orders });
    expect(brought[0]).toBe("Home.skyview:2: double is private to orders.sky");
    expect(mistakes({ "app.sky": `import orders { double }\n\nexport pure twice() -> Int { double(2) }\n`, "orders.sky": orders })[0]).toBe("app.sky:1: double is private to orders.sky");
    // The help writes the export out, as agents of the measure needed it: every run read a private name from a view.
    const help = mistakesOf(() => program({ ...home("  import app { stock }", "<p>{stock}</p>", "shared stock = 5\n") }))[0]!.help;
    expect(help).toBe("write export before it in the program's file, export shared stock: another file reads only what a file exports");
  });

  test("a private name a view imports is one mistake, whose fix exports it in the file that declares it", () => {
    const files = home("  import app { stock, buy }", '<button @click="buy()">Buy {stock}</button>', "shared stock = 5\n\nexport effect buy() {\n  allow anyone\n  stock <- stock - 1\n}\n");
    // The view uses stock, which it could not import: it is not also said to be unused.
    const errors = mistakesOf(() => program(files));
    expect(errors.map((one) => `${one.span.file ?? "app.sky"}:${one.span.line}: ${one.reason}`)).toEqual(["Home.skyview:2: stock is private to the program's file"]);
    const dir = mkdtempSync(join(tmpdir(), "skelpy-export-"));
    for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
    const fixed = fixProgram(join(dir, "app.sky"));
    expect(fixed).toMatchObject({ ok: true, made: [{ file: "app.sky", line: 1, title: "`shared` to `export shared` in app.sky" }] });
    expect(readFileSync(join(dir, "app.sky"), "utf8")).toStartWith("export shared stock = 5\n");
    rmSync(dir, { recursive: true, force: true });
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
    expect(mistakes({ "app.sky": `import orders\n\nshared n = 0\n`, "orders.sky": orders })).toEqual(["app.sky:1: nothing in this file uses orders"]);
    expect(mistakes({ ...home("  import orders", "<p>x</p>"), "orders.sky": orders })).toEqual(["Home.skyview:2: nothing in this file uses orders"]);
    const name = mistakes({ ...home("  import orders { Order, place }", `<button type="button" @click="place(1)">buy</button>`), "orders.sky": orders });
    expect(name).toEqual(["Home.skyview:2: nothing in this file uses Order from orders"]);
    // The program's file, which a view imports by its name, is named as every other message names it.
    expect(mistakes(home("  import app { n, m }", "<p>{n}</p>", "export shared n = 0\nexport shared m = 0\n"))).toEqual(["Home.skyview:2: nothing in this file uses m from the program's file"]);
    expect(mistakes(home("  import app { m }", "<p>x</p>", "export shared m = 0\n"))).toEqual(["Home.skyview:2: nothing in this file uses what it imports from the program's file"]);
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

  test("a screen in a folder is opened by its own name", () => {
    const world = new World(program({
      ...home("  import orders.Detail", `<button type="button" @click="go Detail(caller)">open</button>`),
      "orders/Detail.skyview": `<skelpy setup screen>\n  params(id: Id)\n</skelpy>\n\n<template>\n  <p>order</p>\n</template>\n`,
    }));
    // A window opens on the screen that says home, though the other comes first in the folder.
    expect(world.screen).toBe("Home");
    world.session("anna");
    expect(world.go("anna", "Detail", [world.session("anna")])).toBe(true);
  });

  test("the files of a program are the entry's imports, in the order that each comes after what it imports", () => {
    const { units, files } = programUnits(`import b\nimport a\n\nscreen Home {\n  text "{a.x()} {b.y()}"\n}\n`, mapTree(new Map([["a.sky", `export pure x() -> Int { 1 }\n`], ["b.sky", `import a\n\nexport pure y() -> Int { a.x() }\n`]])), "app.sky");
    expect(units.map((unit) => unit.path)).toEqual(["a", "b", ""]);
    expect([...files.keys()].sort()).toEqual(["a.sky", "b.sky"]);
  });
});

describe("was: what the log knew", () => {
  const one = `record Order {\n  id: Id\n  qty: Int\n}\n\nshared orders: List[Order] = []\nshared placed = 0\n\neffect buy(qty: Int) {\n  allow anyone\n  let id = Id.new()\n  orders[id] <- Order { id: id, qty: qty }\n  placed <- placed + 1\n  after 1.day expire(id)\n}\n\neffect expire(id: Id) {\n  allow caller == clock\n  drop orders[id]\n}\n\nscreen Home {\n  text "{placed}"\n}\n`;

  test("a name renamed in one file reads what the log held under the old one", () => {
    const before = new World(program({ "app.sky": one }));
    before.call("buy", "anna", [vint(2n)]);
    const renamed = one.replace("shared placed = 0", "shared count_placed = 0 was placed").replaceAll("placed <- placed + 1", "count_placed <- count_placed + 1").replace('text "{placed}"', 'text "{count_placed}"');
    const after = new World(program({ "app.sky": renamed }));
    after.loadLog(before.exportLog());
    expect(after.read("count_placed")).toEqual(vint(1n));
    expect(after.call("buy", "bruno", [vint(1n)]).ok).toBe(true);
    expect(after.read("count_placed")).toEqual(vint(2n));
    expect(after.log.map((event) => event.writes.t === "rec" && event.writes.f.some(([name]) => name === "count_placed"))).toEqual([true, true]);
  });

  test("declarations moved to a module keep their rows, their history, and what was scheduled", () => {
    const before = new World(program({ "app.sky": one }));
    before.call("buy", "anna", [vint(2n)]);
    const orders = `export record Order was Order {\n  id: Id\n  qty: Int\n}\n\nexport shared orders: List[Order] = [] was orders\nexport shared placed = 0 was placed\n\nexport effect buy(qty: Int) was buy {\n  allow anyone\n  let id = Id.new()\n  orders[id] <- Order { id: id, qty: qty }\n  placed <- placed + 1\n  after 1.day expire(id)\n}\n\neffect expire(id: Id) was expire {\n  allow caller == clock\n  drop orders[id]\n}\n\nexport pure left() -> Int { placed }\n`;
    const after = new World(program({ "app.sky": `import orders\n\nscreen Home {\n  text "{orders.left()}"\n}\n`, "orders.sky": orders }));
    after.loadLog(before.exportLog());
    expect(after.read("orders.placed")).toEqual(vint(1n));
    const rows = after.read("orders.orders")!;
    expect(rows.t === "list" && rows.xs.length).toBe(1);
    expect(rows.t === "list" && rows.xs[0]!.t === "rec" && rows.xs[0]!.type).toBe("orders.Order");
    expect(after.log[0]!.name).toBe("orders.buy");
    // The job that the old program scheduled runs as the effect it is now.
    after.advance(2 * 86_400_000);
    const left = after.read("orders.orders")!;
    expect(left.t === "list" && left.xs.length).toBe(0);
    expect(after.log.at(-1)!.name).toBe("orders.expire");
  });

  test("a name that was is not a name now, is given once, and is not the declaration's own", () => {
    expect(mistakes({ "app.sky": one.replace("shared placed = 0", "shared placed = 0 was orders") })[0]).toBe("app.sky:7: orders is a name of the program now, and the log would read it as placed");
    expect(mistakes({ "app.sky": one.replace("shared placed = 0", "shared placed = 0 was placed") })[0]).toBe("app.sky:7: placed is its own name, and was names one the log knew before");
    const twice = one.replace("shared placed = 0", "shared placed = 0 was old").replace("effect buy(qty: Int) {", "effect buy(qty: Int) was old {");
    expect(mistakes({ "app.sky": twice })[0]).toBe("app.sky:9: old was already placed");
  });

  test("a running program renamed while it is served keeps its state", () => {
    const world = new World(program({ "app.sky": one }));
    world.call("buy", "anna", [vint(2n)]);
    const renamed = one.replace("shared placed = 0", "shared count_placed = 0 was placed").replaceAll("placed <- placed + 1", "count_placed <- count_placed + 1").replace('text "{placed}"', 'text "{count_placed}"');
    world.reload(program({ "app.sky": renamed }));
    expect(world.read("count_placed")).toEqual(vint(1n));
    expect(world.call("buy", "anna", [vint(1n)]).ok).toBe(true);
    expect(world.read("count_placed")).toEqual(vint(2n));
  });

  test("a gate renamed keeps its identity, and a message it took is not run again", () => {
    process.env.SKELPY_TEST_GATE = "whsec";
    const gate = (name: string, was = "") => `secret hook = env("SKELPY_TEST_GATE")\ngate ${name} secret hook key event: Text${was} {\n  paid(event: Text)\n}\nshared n = 0\neffect paid(event: Text) {\n  allow caller == ${name}\n  n <- n + 1\n}\nscreen Home {\n  text "{n}"\n}\n`;
    const message = (key: string, event: string) => JSON.stringify({ key, call: "paid", args: [event] });
    const sign = (body: string) => require("crypto").createHmac("sha256", "whsec").update(body).digest("hex");
    const send = (world: World, gate: string, key: string, event: string) => world.deliver(gate, message(key, event), sign(message(key, event)));
    const before = new World(program({ "app.sky": gate("stripe") }));
    expect(send(before, "stripe", "evt_1", "a").ok).toBe(true);
    const after = new World(program({ "app.sky": gate("payments", " was stripe") }));
    after.loadLog(before.exportLog());
    expect(after.gateIds.get("payments")).toEqual(before.gateIds.get("stripe"));
    // The same message, sent again to the gate under its new name, is the one it took.
    expect(send(after, "payments", "evt_1", "a").duplicate).toBe(true);
    expect(after.read("n")).toEqual(vint(1n));
    expect(send(after, "payments", "evt_2", "b").ok).toBe(true);
    expect(after.read("n")).toEqual(vint(2n));
  });

  test("a connection renamed keeps its writes in the outbox, under the key the database holds", () => {
    const app = (name: string, was = "") => `secret ${name} = connect("memory://shop")${was}\nshared done = 0\neffect sell(${name}: secret, id: Int) {\n  allow anyone\n  after 1.min ${name}.exec("insert into sales (id) values ($1)", id) key id then sold(id) else lost(id)\n}\neffect sold(id: Int) {\n  allow caller == clock\n  done <- done + 1\n}\neffect lost(id: Int) {\n  allow caller == clock\n}\nscreen Home {\n  text "{done}"\n}\n`;
    const before = new World(program({ "app.sky": app("shop") }));
    before.call("sell", "anna", [vint(7n)]);
    expect(before.outbox.toArray()[0]!.key).toBe("shop.exec|i:7");
    const after = new World(program({ "app.sky": app("store", " was shop") }));
    after.loadLog(before.exportLog());
    expect(after.outbox.toArray()[0]).toMatchObject({ name: "store.exec", key: "shop.exec|i:7", exec: { db: "store" } });
    after.advance(120_000);
    expect(after.read("done")).toEqual(vint(1n));
    // Renamed while it is served, the same holds.
    const live = new World(program({ "app.sky": app("shop") }));
    live.call("sell", "anna", [vint(8n)]);
    live.reload(program({ "app.sky": app("store", " was shop") }));
    live.advance(120_000);
    expect(live.read("done")).toEqual(vint(1n));
  });

  test("an effect renamed does not take again a message it took, and takes the one it had not", () => {
    const { mkdtempSync, rmSync } = require("fs") as typeof import("fs");
    const { join } = require("path") as typeof import("path");
    const { tmpdir } = require("os") as typeof import("os");
    const { attachLog } = require("../src/log/disk.ts") as typeof import("../src/log/disk.ts");
    const app = (name: string, was = "") => `shared m = 0\neffect send(k: Int) {\n  allow anyone\n  after 1.min ${name}(k) key k else undo(k)\n}\neffect ${name}(k: Int)${was} {\n  allow caller == clock\n  m <- m + 1\n}\neffect undo(k: Int) {\n  allow caller == clock\n}\nscreen Home {\n  text "{m}"\n}\n`;
    const served = () => {
      const world = new World(program({ "app.sky": app("take") }));
      world.call("send", "anna", [vint(1n)]);
      world.advance(120_000);
      world.call("send", "anna", [vint(2n)]);
      return world;
    };
    // From the log.
    const before = served();
    expect(before.read("m")).toEqual(vint(1n));
    const after = new World(program({ "app.sky": app("grab", " was take") }));
    after.loadLog(before.exportLog());
    expect(after.outbox.toArray().map((job) => job.key)).toEqual(["grab|i:2"]);
    after.advance(120_000);
    expect(after.read("m")).toEqual(vint(2n));
    // Renamed while it is served.
    const live = served();
    live.reload(program({ "app.sky": app("grab", " was take") }));
    live.advance(120_000);
    expect(live.read("m")).toEqual(vint(2n));
    // From a checkpoint.
    const dir = mkdtempSync(join(tmpdir(), "skelpy-rename-"));
    try {
      const path = join(dir, "app.sky.log");
      const first = new World(program({ "app.sky": app("take") }));
      first.checkpointEvery = 1;
      attachLog(first, path);
      first.call("send", "anna", [vint(1n)]);
      first.advance(120_000);
      first.call("send", "anna", [vint(2n)]);
      first.call("send", "anna", [vint(3n)]);
      first.flush?.();
      first.closeLog?.();
      const second = new World(program({ "app.sky": app("grab", " was take") }));
      attachLog(second, path);
      expect(second.outbox.toArray().map((job) => job.key).sort()).toEqual(["grab|i:2", "grab|i:3"]);
      second.advance(120_000);
      expect(second.read("m")).toEqual(vint(3n));
      second.closeLog?.();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a connection renamed keeps its writes when the log opens from a checkpoint", () => {
    const { mkdtempSync, rmSync } = require("fs") as typeof import("fs");
    const { join } = require("path") as typeof import("path");
    const { tmpdir } = require("os") as typeof import("os");
    const { attachLog } = require("../src/log/disk.ts") as typeof import("../src/log/disk.ts");
    const app = (name: string, was = "") => `secret ${name} = connect("memory://shop")${was}\nshared done = 0\nshared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\neffect sell(${name}: secret, id: Int) {\n  allow anyone\n  after 1.min ${name}.exec("insert into sales (id) values ($1)", id) key id then sold(id) else lost(id)\n}\neffect sold(id: Int) {\n  allow caller == clock\n  done <- done + 1\n}\neffect lost(id: Int) {\n  allow caller == clock\n}\nscreen Home {\n  text "{done}"\n}\n`;
    const dir = mkdtempSync(join(tmpdir(), "skelpy-rename-"));
    try {
      const path = join(dir, "app.sky.log");
      const before = new World(program({ "app.sky": app("shop") }));
      before.checkpointEvery = 2;
      attachLog(before, path);
      before.call("sell", "anna", [vint(9n)]);
      for (let i = 0; i < 4; i++) before.call("bump", "anna", []);
      before.flush?.();
      before.closeLog?.();
      const after = new World(program({ "app.sky": app("store", " was shop") }));
      attachLog(after, path);
      // It opened from a checkpoint, which holds the write.
      expect(after.log.length).toBeLessThan(5);
      expect(after.outbox.toArray()[0]).toMatchObject({ name: "store.exec", key: "shop.exec|i:9", thenName: "sold", exec: { db: "store" } });
      after.advance(120_000);
      expect(after.read("done")).toEqual(vint(1n));
      after.closeLog?.();
    } finally {
      rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    }
  });

  test("a screen renamed while it is served keeps the windows that were on it", () => {
    const app = (name: string, was = "") => ({
      "sky.json": `{ "name": "app", "version": "0.1.0", "main": "app.sky" }`,
      "app.sky": "export shared n = 0\n",
      [`${name}.skyview`]: `<skelpy setup screen home>\n  import app\n${was ? `  was ${was}\n` : ""}</skelpy>\n\n<template>\n  <p>{app.n}</p>\n</template>\n`,
    });
    const world = new World(program(app("Home")));
    world.session("anna");
    expect(world.screenName("anna")).toBe("Home");
    world.reload(program(app("Start", "Home")));
    expect(world.screenName("anna")).toBe("Start");
    expect(mistakes(app("Start", "Start"))[0]).toBe("Start.skyview:3: Start is its own name, and was names one the log knew before");
  });

  test("a renamed record keeps its migrations, which name it as the log knew it", () => {
    const v2 = `record Order {\n  id: Id\n  qty: Int\n  note: Text\n}\n\nmigrate Order 1 -> 2 { Order { id: id, qty: qty, note: "" } }\n\nshared orders: List[Order] = []\n\neffect buy(qty: Int) {\n  allow anyone\n  let id = Id.new()\n  orders[id] <- Order { id: id, qty: qty, note: "x" }\n}\n\nscreen Home {\n  text "shop"\n}\n`;
    const before = new World(program({ "app.sky": v2 }));
    before.call("buy", "anna", [vint(2n)]);
    const renamed = v2.replace("record Order {", "record Line was Order {").replaceAll("Order {", "Line {").replace("migrate Order", "migrate Line").replace("List[Order]", "List[Line]").replace("record Line was Line {", "record Line was Order {");
    const after = new World(program({ "app.sky": renamed }));
    after.loadLog(before.exportLog());
    const rows = after.read("orders")!;
    expect(rows.t === "list" && rows.xs[0]!.t === "rec" && rows.xs[0]!.type).toBe("Line");
  });

  test("a migration written again in another layout still opens the log, and one that says something else does not", () => {
    const v2 = `record Order {\n  id: Id\n  note: Text\n}\n\nmigrate Order 1 -> 2 { Order { id: id, note: "" } }\n\nshared orders: List[Order] = []\n\neffect buy() {\n  allow anyone\n  let id = Id.new()\n  orders[id] <- Order { id: id, note: "x" }\n}\n\nscreen Home {\n  text "shop"\n}\n`;
    const before = new World(program({ "app.sky": v2 }));
    before.call("buy", "anna", []);
    const spaced = new World(program({ "app.sky": v2.replace('{ Order { id: id, note: "" } }', '{\n  Order { id: id,   note: "" }\n}') }));
    expect(() => spaced.loadLog(before.exportLog())).not.toThrow();
    const other = new World(program({ "app.sky": v2.replace('note: "" }', 'note: "old" }') }));
    expect(() => other.loadLog(before.exportLog())).toThrow(/schema header does not match: Order/);
  });
});

describe("the program's manifest", () => {
  const CLI = require("path").join(import.meta.dir, "..", "src", "serve", "cli.ts");
  const run = (args: string[], cwd: string) => {
    const proc = Bun.spawnSync([process.execPath, CLI, ...args], { cwd, stdout: "pipe", stderr: "pipe" });
    return { code: proc.exitCode, out: proc.stdout.toString(), err: proc.stderr.toString() };
  };
  const shop = () => {
    const dir = require("fs").mkdtempSync(require("path").join(require("os").tmpdir(), "skelpy-main-"));
    const write = (name: string, text: string) => {
      require("fs").mkdirSync(require("path").dirname(require("path").join(dir, name)), { recursive: true });
      require("fs").writeFileSync(require("path").join(dir, name), text);
    };
    write("sky.json", JSON.stringify({ name: "shop", version: "1.0.0", main: "shop.sky" }));
    write("Home.skyview", `<skelpy setup screen home>\n  import orders\n</skelpy>\n\n<template>\n  <button type="button" @click="orders.place(1)">buy</button>\n</template>\n`);
    write("shop.sky", `import orders\n\ntest "one order" {\n  orders.place(2)\n  expect orders.total == 1\n}\n`);
    write("orders.sky", `export shared total = 0\n\nexport effect place(qty: Int) {\n  allow anyone\n  total <- total + 1\n}\n`);
    return { dir, write };
  };

  test("a command given the program's folder runs the file that main names", () => {
    const { dir } = shop();
    expect(run(["check", dir], dir).out).toContain("shop.sky: ok");
    const tested = run(["test", dir], dir);
    expect(tested.out).toContain("1 tests in 1 program");
    expect(tested.code).toBe(0);
  });

  test("a program that needs a newer skelpy says so, and a manifest that names no file is refused", () => {
    const { dir, write } = shop();
    write("sky.json", JSON.stringify({ name: "shop", version: "1.0.0", main: "shop.sky", skelpy: ">=99.0.0" }));
    expect(run(["check", dir], dir).err).toContain("this program needs skelpy 99.0.0 or later");
    expect(run(["check", `${dir}/shop.sky`], dir).err).toContain("this program needs skelpy 99.0.0 or later");
    write("sky.json", JSON.stringify({ name: "shop", version: "1.0.0", main: "../shop.sky" }));
    expect(run(["check", dir], dir).err).toContain("is not the path of a .sky file inside the program's folder");
    write("sky.json", JSON.stringify({ name: "shop", version: "1.0.0" }));
    expect(run(["check", dir], dir).err).toContain("has no main");
  });

  test("a test file beside a module tests it, sees its private names, and is not part of the program that runs", () => {
    const { dir, write } = shop();
    write("orders.sky", `export shared total = 0\n\nexport effect place(qty: Int) {\n  allow anyone\n  total <- total + step(qty)\n}\n\npure step(qty: Int) -> Int { 1 }\n`);
    write("orders.test.sky", `test "a step is one" {\n  expect step(5) == 1\n}\n\ntest "two orders" {\n  place(1)\n  place(2)\n  expect total == 2\n}\n`);
    const tested = run(["test", dir], dir);
    expect(tested.out).toContain("3 tests in 1 program");
    expect(tested.code).toBe(0);
    // In a folder of programs, the test file is not a program of its own.
    expect(run(["test", "."], dir).out).toContain("3 tests in 1 program");
    write("orders.test.sky", `effect extra() {\n  allow anyone\n}\n`);
    expect(run(["test", dir], dir).err).toContain("a test file holds tests, the pures they use, and imports, and not an effect");
    expect(run(["check", dir], dir).code).toBe(0);
  });

  test("graph prints each file and what it imports", () => {
    const { dir, write } = shop();
    write("orders.sky", `import money { cents }\n\nexport shared total = 0\n\nexport effect place(qty: Int) {\n  allow anyone\n  total <- total + cents(qty)\n}\n`);
    write("money.sky", `export pure cents(n: Int) -> Int { n }\n`);
    expect(run(["graph", dir], dir).out).toBe("shop.sky\n  import orders\nmoney.sky\norders.sky\n  import money { cents }\nHome.skyview\n  import orders\n");
  });
});

describe("tags of a module", () => {
  test("two files may have tags of one name; a tag is reached as its module's, and shown as its own name", () => {
    const prog = program({
      "app.sky": `import orders { Status }\nimport tickets\n\nshared shown = Open\nshared other = tickets.Open\n\ntest "tags" {\n  expect shown == Open\n  expect other == tickets.Open\n}\n`,
      "orders.sky": `export enum Status { Open, Paid }\n`,
      "tickets.sky": `export enum State { Open, Closed }\n`,
    });
    expect([...prog.tags.keys()].sort()).toEqual(["orders.Open", "orders.Paid", "tickets.Closed", "tickets.Open"]);
    const world = new World(prog);
    expect(world.runTests()).toEqual([]);
    expect(show(world.read("shown")!)).toBe("Open");
  });

  test("an enum brought next to a tag of the same name is refused, and its module reaches it", () => {
    const found = mistakes({ "app.sky": `import orders { Status }\nimport tickets { State }\n\nshared a = Open\n\npure k(s: State) -> Int { 1 }\n`, "orders.sky": `export enum Status { Open, Paid }\n`, "tickets.sky": `export enum State { Open, Closed }\n` });
    expect(found).toContain("app.sky:2: the tag Open of State is already a name of this file");
  });

  test("an enum moved to a module with was keeps the tags the log holds", () => {
    const one = `enum Status { Open, Paid }\n\nshared state = Open\n\neffect pay() {\n  allow anyone\n  state <- Paid\n}\n`;
    const before = new World(program({ "app.sky": one }));
    before.call("pay", "anna", []);
    const after = new World(program({
      ...home("  import orders", "<p>{orders.state}</p>"),
      "orders.sky": `export enum Status was Status { Open, Paid }\n\nexport shared state = Open was state\n\nexport effect pay() was pay {\n  allow anyone\n  state <- Paid\n}\n`,
    }));
    after.loadLog(before.exportLog());
    expect(after.read("orders.state")).toEqual({ t: "tag", name: "orders.Paid" });
  });
});

describe("skelpy move", () => {
  const { moveDeclaration } = require("../src/tools/move.ts") as typeof import("../src/tools/move.ts");
  const one = `// The shop.\n\nrecord Order {\n  id: Id\n  qty: Int\n}\n\nshared orders: List[Order] = []\nexport shared placed = 0\n\n// Places an order.\nexport effect buy(qty: Int) {\n  allow anyone\n  let id = Id.new()\n  orders[id] <- Order { id: id, qty: qty }\n  placed <- placed + 1\n}\n\nexport pure doubled(n: Int) -> Int { n * 2 }\n\ntest "a buy" {\n  session anna\n  buy(2) as anna\n  expect placed == 1\n}\n`;
  // The shop with its screen, which names what the program's file exports through its name.
  const shop = home("  import app", `<main>\n    <p>{app.placed} {app.doubled(app.placed)}</p>\n    <button type="button" @click="app.buy(1)">buy</button>\n  </main>`, one);
  const after = (files: Record<string, string>, from: string, to: string) => {
    const moved = moveDeclaration(mapTree(new Map(Object.entries(files))), "app.sky", from, to);
    return { ...files, ...Object.fromEntries(moved.files) };
  };

  test("moves declarations to a new module, with was, and the program reads its log", () => {
    const before = new World(program(shop));
    before.call("buy", "anna", [vint(2n)]);
    const files = after(shop, "Order,orders,placed,buy", "orders");
    expect(files["orders.sky"]).toContain("export effect buy(qty: Int) was buy {");
    expect(files["orders.sky"]).toContain("shared orders: List[Order] = [] was orders");
    expect(files["orders.sky"]).toContain("// Places an order.\nexport effect buy");
    expect(files["app.sky"]).toStartWith("import orders { placed, buy }\n");
    expect(files["app.sky"]).toContain("// The shop.");
    expect(files["Home.skyview"]).toStartWith("<skelpy setup screen home>\n  import app\n  import orders\n</skelpy>");
    expect(files["Home.skyview"]).toContain(`<p>{orders.placed} {app.doubled(orders.placed)}</p>\n    <button type="button" @click="orders.buy(1)">`);
    const moved = new World(program(files));
    moved.loadLog(before.exportLog());
    expect(moved.read("orders.placed")).toEqual(vint(1n));
    expect(moved.call("orders.buy", "bruno", [vint(1n)]).ok).toBe(true);
    expect(moved.runTests()).toEqual([]);
  });

  test("rewrites the files that name what moved, through its names or through its module", () => {
    const shop = `export pure tax(n: Int) -> Int { n / 5 }\n\nexport pure fee(n: Int) -> Int { 2 }\n`;
    const files = {
      ...home("  import shop\n  import bill", "<p>{shop.tax(10)} {shop.fee(1)} {bill.total(10)}</p>", `import shop\n\ntest "a tax" {\n  expect shop.tax(10) == 2\n}\n`),
      "bill.sky": `import shop { tax }\n\nexport pure total(n: Int) -> Int { n + tax(n) }\n`,
      "shop.sky": shop,
    };
    const next = after(files, "shop.tax", "money");
    expect(next["money.sky"]).toBe("export pure tax(n: Int) -> Int { n / 5 }\n");
    expect(next["bill.sky"]).toBe("import money { tax }\n\nexport pure total(n: Int) -> Int { n + tax(n) }\n");
    expect(next["Home.skyview"]).toContain("<p>{money.tax(10)} {shop.fee(1)} {bill.total(10)}</p>");
    expect(next["Home.skyview"]).toContain("  import money\n");
    // The program's file named only tax of shop, so it imports money in its place.
    expect(next["app.sky"]).toBe(`import money\n\ntest "a tax" {\n  expect money.tax(10) == 2\n}\n`);
    expect(next["shop.sky"]).toBe("export pure fee(n: Int) -> Int { 2 }\n");
    expect(() => program(next)).not.toThrow();
  });

  test("moves into a file that imports the module it leaves whole, naming through that import what it needs there", () => {
    // bill imports shop whole: shop.fee becomes its own fee, and what fee reads of shop, rate, is named shop.rate,
    // not imported by name, where it would hide the module.
    const files = {
      ...home("  import bill", "<p>{bill.total(10)}</p>", `import bill

test "a total" {
  expect bill.total(10) == 12
}
`),
      "bill.sky": `import shop

export pure total(n: Int) -> Int { n + shop.fee(n) + shop.rate() - 1 }
`,
      "shop.sky": `export pure rate() -> Int { 1 }

export pure fee(n: Int) -> Int { rate() * 2 }
`,
    };
    const next = after(files, "shop.fee", "bill");
    expect(next["bill.sky"]).toBe("import shop\n\nexport pure total(n: Int) -> Int { n + fee(n) + shop.rate() - 1 }\n\nexport pure fee(n: Int) -> Int { shop.rate() * 2 }\n");
    expect(next["shop.sky"]).toBe("export pure rate() -> Int { 1 }\n");
    expect(new World(program(next)).runTests()).toEqual([]);
  });

  test("writes nothing when the program would not compile after it, and says why", () => {
    // `buy` writes state that would stay behind, which only the effects of its own module write.
    expect(() => after(shop, "Order,orders,buy", "orders")).toThrow(/would not compile, so nothing was written:\napp\.sky|names placed of the program's own file/);
    const files = { ...home("  import shop", "<p>{shop.rate()}</p>"), "shop.sky": `export pure rate() -> Int { base() }\n\npure base() -> Int { 1 }\n` };
    expect(() => after(files, "shop.rate", "money")).toThrow(/names base, private to shop\.sky; export it, or move it too/);
    expect(() => after(shop, "doubled", "nothing.doubled")).not.toThrow();
    expect(() => after(shop, "Nope", "orders")).toThrow(/app\.sky has no declaration Nope/);
  });
});

describe("then: what follows a message that was taken", () => {
  // A module that holds seats knows nothing of who asks for them: the asker says what follows, both ways.
  const seats = `export shared left = 1\n\nexport effect take(n: Int) {\n  allow caller == clock\n  if left < n {\n    reject "full"\n  }\n  left <- left - n\n}\n`;
  const app = `import seats\n\nshared admitted = 0\nshared waiting = 0\n\neffect ask(who: Text) {\n  allow anyone\n  after 0.ms seats.take(1) key who then taken(who) else wait(who)\n}\n\neffect taken(who: Text) {\n  allow caller == clock\n  admitted <- admitted + 1\n}\n\neffect wait(who: Text) {\n  allow caller == clock\n  waiting <- waiting + 1\n}\n\nscreen Home {\n  text "{seats.left}"\n}\n`;

  test("a message taken runs its then, and one refused its else, and neither module imports the other both ways", () => {
    const world = new World(program({ "app.sky": app, "seats.sky": seats }));
    world.call("ask", "anna", [{ t: "text", s: "anna" }]);
    world.call("ask", "bruno", [{ t: "text", s: "bruno" }]);
    world.deliverCrossings();
    expect(world.read("admitted")).toEqual(vint(1n));
    expect(world.read("waiting")).toEqual(vint(1n));
    expect(world.read("seats.left")).toEqual(vint(0n));
    // The event that took the message sends its then: they are one commit, so a restart between them loses neither.
    const took = world.log.find((event) => event.name === "seats.take")!;
    expect(took.schedule.t === "list" && took.schedule.xs.length).toBe(1);
    expect(world.outbox.size).toBe(0);
  });

  test("a then that was not sent when the server stopped is sent when it starts, once", () => {
    const world = new World(program({ "app.sky": app, "seats.sky": seats }));
    world.autoDeliver = false;
    world.call("ask", "anna", [{ t: "text", s: "anna" }]);
    // The seat is taken; what follows is in the outbox when the server stops.
    const head = world.outbox.toArray()[0]!;
    expect(head.name).toBe("seats.take");
    expect(world.step(world.outbox.toArray()[0]!)).toBe("done");
    expect(world.outbox.toArray().map((job) => [job.kind, job.name, job.key])).toEqual([["then", "taken", "taken|seats.take|t:anna"]]);
    const again = new World(program({ "app.sky": app, "seats.sky": seats }));
    again.loadLog(world.exportLog());
    again.deliverCrossings();
    again.deliverCrossings();
    expect(again.read("admitted")).toEqual(vint(1n));
    expect(again.read("seats.left")).toEqual(vint(0n));
    expect(again.log.filter((event) => event.name === "seats.take").length).toBe(1);
    expect(again.log.filter((event) => event.name === "taken").length).toBe(1);
  });

  test("a then that refuses is said in the server log and not sent again", () => {
    const refusing = app.replace("  admitted <- admitted + 1\n", "  if who == \"anna\" {\n    reject \"no\"\n  }\n  admitted <- admitted + 1\n");
    const world = new World(program({ "app.sky": refusing, "seats.sky": seats }));
    world.call("ask", "anna", [{ t: "text", s: "anna" }]);
    world.deliverCrossings();
    world.advance(7_200_000);
    expect(world.read("seats.left")).toEqual(vint(0n));
    expect(world.read("admitted")).toEqual(vint(0n));
    expect(world.outbox.size).toBe(0);
    expect(world.logs).toContain("taken refused what followed seats.take, and is not sent again");
  });

  test("then names a message that is taken once, so the message has a key", () => {
    expect(mistakes({ "app.sky": app.replace("key who then", "then"), "seats.sky": seats })[0]).toContain("then follows a message that is taken once, so the message names a key");
  });
});

describe("tests of a program in modules", () => {
  const tested = (files: Record<string, string>) => new World(resolveProgram(files["app.sky"]!, mapTree(new Map(Object.entries(files))), "app.sky", true)).runTests();
  const shop = `export enum State { Open Paid }\n\nexport record Order {\n  id: Id\n  state: State\n}\n\nexport shared orders: List[Order] = []\n\nexport effect place() -> Id {\n  allow caller == operator\n  let id = Id.new()\n  orders[id] <- Order { id: id, state: Open }\n  id\n}\n`;

  test("a test calls another module's effect with as, names its tags, and its file repeats the imports it needs", () => {
    const app = "";
    const tests = `import shop\n\ntest "an order is open" {\n  let id = shop.place() as operator\n  expect shop.orders[id].state is shop.Open\n}\n`;
    expect(tested({ "app.sky": app, "app.test.sky": tests, "shop.sky": shop })).toEqual([]);
    const wrong = tests.replace("is shop.Open", "is shop.Paid");
    expect(tested({ "app.sky": app, "app.test.sky": wrong, "shop.sky": shop })[0]).toContain("expected shop.orders[id].state is shop.Paid");
  });

  test("a test gives a connection a database of SQLite, made by the statements beside it, and removes it after", () => {
    const store = `export secret db = sqlite(env("STORE_DB"))\n\nexport record Sale {\n  id: Int\n}\n\nexport effect sell(db: secret, id: Int) {\n  allow anyone\n  after 0.ms db.exec("insert into sales (id) values ($1)", id) key id else lost(id)\n}\n\neffect lost(id: Int) {\n  allow caller == clock\n}\n\nexport effect sales(db: secret) -> List[Sale] {\n  allow caller == operator\n  db.query[Sale]("select id from sales order by id")\n}\n`;
    const app = `import store\n\ntest "two sales" {\n  database store.db from "db/schema.sql"\n  session anna\n  store.sell(1) as anna\n  store.sell(2) as anna\n  let listed = store.sales() as operator\n  expect count(listed) { s in true } == 2\n}\n\ntest "a database of its own for each test" {\n  database store.db "create table sales (id integer primary key)"\n  let listed = store.sales() as operator\n  expect count(listed) { s in true } == 0\n}\n`;
    const files = { "app.sky": app, "store.sky": store, "db/schema.sql": "create table sales (id integer primary key);\n" };
    const before = readdirSync(tmpdir()).filter((name) => name.startsWith("skelpy-test-db-")).length;
    expect(tested(files)).toEqual([]);
    // A `database` inside a block of the test, as `at`, reads its file too: it was left without its statements.
    const later = { ...files, "app.sky": app.replace('  database store.db from "db/schema.sql"\n', '  at 1.min {\n    database store.db from "db/schema.sql"\n  }\n') };
    expect(later["app.sky"]).toContain("  at 1.min {");
    expect(tested(later)).toEqual([]);
    expect(readdirSync(tmpdir()).filter((name) => name.startsWith("skelpy-test-db-")).length).toBe(before);
    expect(() => tested({ ...files, "db/schema.sql": undefined as unknown as string })).toThrow(/db\/schema.sql is not there/);
    const pg = { ...files, "store.sky": store.replace('sqlite(env("STORE_DB"))', 'postgres(env("STORE_DB"))') };
    expect(() => tested(pg)).toThrow(/store.db is a database of postgres, and a test gives a database of SQLite/);
    // Without one, the write waits for an address, and the server log says so once.
    const bare = new World(resolveProgram(files["app.sky"], mapTree(new Map(Object.entries(files))), "app.sky"));
    bare.call("store.sell", "anna", [vint(1n)]);
    expect(bare.logs).toContain("store.db: STORE_DB is not set, so the database is not reached");
    expect(mistakes({ "app.sky": `shared n = 0\neffect e() {\n  allow anyone\n  database n "x"\n}\n` })[0]).toContain("database cannot be in an effect");
  });
});
