import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { screenSurface, surfacesOf, surfacesText, surfaceText } from "../src/tools/surface.ts";
import { whyHistory, whyReaches } from "../src/tools/why.ts";
import { diffMaps, mapText, programMap } from "../src/tools/map.ts";
import { field, idKey, show, vint, vtext, type Value } from "../src/value/value.ts";
import { load, programOf } from "./helpers.ts";

// A shop: a screen that reads a shared count, a flow whose rows hold a person's note, a total, a local, presence,
// a component's own value, a text, the state of a call, and a pure the window runs; it may call two effects and
// open another screen.
const shop = {
  "sky.json": `{ "name": "shop", "version": "0.1.0", "main": "shop.sky" }`,
  "shop.sky": `record Order {
  id: Id
  owner: Id
  qty: Int
  personal note of owner: Text
}

view Mine(Order) {
  allow anyone
  id
  qty
  note
}

shared orders: List[Order] = []
export shared stock = 5
shared secret_code = "x"

export flow mine(orders) as Mine limit 10 where owner == caller

export pure left() -> Text { "{stock} left" }

export effect buy(qty: Int, personal note of caller: Text) {
  allow stock >= qty and secret_code != ""
  let id = Id.new()
  orders[id] <- Order { id: id, owner: caller, qty: qty, note: note }
  stock <- stock - qty
}

export effect restock() {
  allow caller == operator
  stock <- stock + 5
}
`,
  "Home.skyview": `<skelpy setup screen home>
  import shop { buy, left, mine, stock }
  texts "i18n/en.json", "i18n/it.json"
  local qty = 1
  local note = ""
  presence typing = false across
</skelpy>

<template>
  <main>
    <h1>{t.title()}</h1>
    <p>{stock} {left()} {count(mine) { o in true }}</p>
    <input s-model="qty" aria-label="qty" />
    <input s-model="note" aria-label="note" />
    <button type="button" @click="buy(qty, note)">buy</button>
    <p s-if="pending buy">waiting</p>
    <p s-if="refusal buy is some(why)">{why}</p>
    <p s-for="o in mine key o.id">{o.qty} {o.note}</p>
    <Star />
    <button type="button" @click="go Detail(1)">detail</button>
  </main>
</template>
`,
  "Star.skyview": `<skelpy setup>
  own lit = false
</skelpy>

<template>
  <button type="button" @click="lit = not lit">{if lit { "on" } else { "off" }}</button>
</template>
`,
  "Detail.skyview": `<skelpy setup screen>
  params(n: Int)
</skelpy>

<template>
  <p>{n}</p>
</template>
`,
  "i18n/en.json": `{ "title": "Shop" }`,
  "i18n/it.json": `{ "title": "Negozio" }`,
};

describe("the surface of a screen", () => {
  const prog = programOf(shop, "shop.sky");

  test("says each name it reads and where it lives, and never what it does not read", () => {
    const surface = screenSurface(prog, "Home")!;
    const where = Object.fromEntries(surface.reads.map((one) => [one.name, one.lives]));
    expect(where).toEqual({ stock: "server", mine: "flow", qty: "window", note: "window", typing: "presence", lit: "device", "t.title": "text", "pending buy": "window state", "refusal buy": "window state", ...Object.fromEntries(surface.reads.filter((one) => one.lives === "total").map((one) => [one.name, "total"])) });
    expect(surface.reads.some((one) => one.lives === "total")).toBe(true);
    // A shared value only an allow compares with never reaches a window.
    expect(surface.reads.some((one) => one.name.includes("secret_code"))).toBe(false);
    const says = Object.fromEntries(surface.reads.map((one) => [one.name, one.says]));
    expect(says.stock).toBe("on the server, of kind Int; the window receives it whole, kept current, changed by buy, restock");
    expect(says.mine).toBe("rows of orders through view Mine: id, qty, note (personal data of owner, to that person only); open to anyone; rows where owner == caller, at most 10, kept current");
    expect(says.typing).toBe("presence, of kind Bool, which the other windows of the person, on every screen, see");
    expect(says.lit).toBe("on the device only, for each Star it shows; the server never receives it");
    expect(says["t.title"]).toBe("a text of the language of the window: en, it");
  });

  test("says what the window runs, what it may call and what that changes, and what it opens", () => {
    const surface = screenSurface(prog, "Home")!;
    expect(surface.address).toBe("/");
    expect(surface.runs).toEqual(["left, run in the window, reading stock"]);
    expect(surface.calls.map((effect) => [effect.name, effect.allow, effect.changes])).toEqual([["buy", 'stock >= qty and secret_code != ""', ["orders (a row)", "stock"]]]);
    expect(surface.opens).toEqual(["Detail"]);
    const detail = screenSurface(prog, "Detail")!;
    expect(detail.address).toBe("/Detail/<n>");
    expect(detail.reads).toEqual([{ name: "n", lives: "address", says: "from the address, of kind Int, which the screen's allow checks again" }]);
    expect(surfaceText(surface)).toContain("Calls\n- buy(qty: Int, personal note of caller: Text), allowed when stock >= qty and secret_code != \"\"\n  changes orders (a row), stock");
  });

  test("of a program with no screen says so", () => {
    expect(surfacesText(surfacesOf(load("shared n = 0\n")))).toBe("the program has no screen, so no window reaches it");
  });

  test("is of every screen, or of one, and a name that is no screen says which there are", () => {
    expect(surfacesOf(prog).map((one) => one.screen)).toEqual(["Home", "Detail"]);
    expect(() => surfacesOf(prog, "Nope")).toThrow("no screen is named Nope; the screens are Home, Detail");
  });
});

describe("why a value is what it is", () => {
  const prog = programOf(shop, "shop.sky");

  test("says through which flow, view, and allow a value reaches a screen", () => {
    expect(whyReaches(prog, "Home", "o.note")).toEqual([
      "o is a row of flow mine: the rows of orders where owner == caller, at most 10, kept current",
      "view Mine shows note, and is open to anyone",
      "note is personal data of owner: only the window of the person owner names receives it, and every other receives it sealed",
      "screen Home is open to anyone",
    ]);
    expect(whyReaches(prog, "Home", "o.owner")).toContain("view Mine does not show owner, so no window receives it");
    expect(whyReaches(prog, "Home", "stock")[0]).toBe("stock: on the server, of kind Int; the window receives it whole, kept current, changed by buy, restock");
    expect(whyReaches(prog, "Home", "qty")[0]).toStartWith("qty: in the window");
    expect(whyReaches(prog, "Home", "secret_code")).toEqual(["Home reads no secret_code, so no window of it receives it"]);
    expect(() => whyReaches(prog, "Nope", "stock")).toThrow("no screen is named Nope");
  });

  test("says which events of the log changed it, who called them, and when, and never a person's value", () => {
    const world = new World(prog);
    const anna = world.session("anna");
    world.call("buy", "anna", [vint(2), vtext("ring at the back")]);
    world.call("buy", "anna", [vint(1), vtext("no onions")]);
    const lines = whyHistory(prog, world.log, "stock");
    expect(lines).toHaveLength(2);
    expect(lines[0]).toMatch(new RegExp(`^#1 \\d{4}-\\d\\d-\\d\\dT[\\d:.]+Z buy, called by ${idKey(anna)}: 5 -> 3$`));
    expect(lines[1]).toEndWith(": 3 -> 2");
    const id = idKey(field(world.read("orders")!.t === "list" ? (world.read("orders") as { xs: Value[] }).xs[0]! : vint(0), "id")!);
    expect(whyHistory(prog, world.log, `orders[${id}].qty`)).toHaveLength(1);
    expect(whyHistory(prog, world.log, `orders[${id}].qty`)[0]).toEndWith(": nothing -> 2");
    expect(whyHistory(prog, world.log, `orders[${id}].note`)[0]).toEndWith("changed it, a person's value, which is not printed");
    expect(whyHistory(prog, world.log, `orders[${id}]`)[0]).toEndWith("changed it, a person's value, which is not printed");
    // A collection asked for whole: each row an event wrote, by its row.
    const orders = whyHistory(prog, world.log, "orders");
    expect(orders).toHaveLength(2);
    expect(orders[0]).toContain(`buy, called by ${idKey(anna)}: orders[`);
    expect(orders[0]).toEndWith("changed it, a person's value, which is not printed");
    // The log as `skelpy why` reads it, without the keys of its people, where a person's value is forgotten.
    const unkeyed = World.reading(prog, world.exportLog());
    expect(whyHistory(prog, unkeyed.log, "orders")[0]).toEndWith("changed it, a person's value, which is not printed");
    expect(whyHistory(prog, unkeyed.log, "orders").join("\n")).not.toContain("forgotten");
    expect(whyHistory(prog, world.log, "secret_code")).toEqual(["no event of the log changed secret_code"]);
    expect(() => whyHistory(prog, world.log, "nothing_here")).toThrow("the program holds no nothing_here");
  });
});

describe("the cause of a patch, under skelpy dev", () => {
  test("says the effect, who called it, and each value the window reads from what it was, and a built server none", () => {
    const cause = (world: World, session: string) => {
      const said = field(world.snapshot(session, false), "cause");
      return said ? show(said) : "none";
    };
    const world = new World(programOf(shop, "shop.sky"));
    world.causes = true;
    world.session("anna");
    world.session("bob");
    expect(world.call("buy", "anna", [vint(2), vtext("ring twice")]).ok).toBe(true);
    expect(cause(world, "anna")).toBe("{ by: you, changes: [{ after: 3, before: 5, name: stock }], effect: buy }");
    // Another window is not told who: only that it was another person.
    expect(cause(world, "bob")).toBe("{ by: another person, changes: [{ after: 3, before: 5, name: stock }], effect: buy }");
    expect(world.call("restock", "operator", [], world.operatorId).ok).toBe(true);
    expect(cause(world, "bob")).toBe("{ by: the operator, changes: [{ after: 8, before: 3, name: stock }], effect: restock }");
    const built = new World(programOf(shop, "shop.sky"));
    built.session("anna");
    built.call("buy", "anna", [vint(1), vtext("x")]);
    expect(cause(built, "anna")).toBe("none");
  });
});

describe("the guarantees of a program", () => {
  test("say where each value can go, in sentences, and a change to them is in the diff", () => {
    const map = programMap(programOf(shop, "shop.sky"));
    expect(map.guarantees).toEqual([
      "Order.id reaches anyone, through flow mine (rows where owner == caller), and no one else",
      "Order.owner reaches no window and no other effect",
      "Order.qty reaches anyone, through flow mine (rows where owner == caller), and no one else",
      "Order.note is personal data of owner, which forget clears; it reaches the person owner names, through flow mine (rows where owner == caller), and no one else",
      "stock reaches the windows of Home, and no other",
      "secret_code reaches no window",
    ]);
    expect(mapText(map)).toContain("\nGuarantees\n- Order.id reaches anyone");
    // A view that shows one more field widens where it goes, and a review sees that line.
    const wider = programMap(programOf({ ...shop, "shop.sky": shop["shop.sky"].replace("  qty\n  note\n}", "  qty\n  note\n  owner\n}") }, "shop.sky"));
    expect(diffMaps(map, wider).filter((line) => line.includes("guarantee"))).toEqual([
      "+ guarantee Order.owner reaches anyone, through flow mine (rows where owner == caller), and no one else",
      "- guarantee Order.owner reaches no window and no other effect",
    ]);
  });
});
