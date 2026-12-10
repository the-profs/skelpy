// `reads catalog[product]` (roadmap 3.7): an effect says what it reads of a replica, a copy that may be old, and
// which row; the map says it, and the event keeps the position of the log it read the copy at.
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { field, show, vid, vint, vtext } from "../src/value/value.ts";
import { mapText, programMap } from "../src/tools/map.ts";
import { mistakesOf } from "./helpers.ts";

const shop = (effects: string) => `record Product {
  id: Id
  price: Int
}

record Cart {
  id: Id
  total: Int
}

shared products: List[Product] = []
replica catalog of products = []
shared carts: List[Cart] = []
shared fee = 2
replica quoted of fee = 2

pure listed() -> Int { count(catalog) { p in true } }

effect stock(id: Id, price: Int) {
  allow anyone
  catalog[id] <- Product { id: id, price: price }
}

${effects}

screen Page { text "x" }
`;

const add = `effect add(product: Id) reads catalog[product] {
  allow anyone
  if catalog[product] is some(p) {
    carts[caller] <- Cart { id: caller, total: p.price }
  }
}`;

const messages = (effects: string) => mistakesOf(() => load(shop(effects))).map((mistake) => mistake.message.replace(/^\d+:\d+: /, ""));

describe("an effect says what it reads of a replica", () => {
  test("a row, by a parameter or caller, or a replica whole", () => {
    expect(messages(add)).toEqual([]);
    expect(messages(`effect mine() reads catalog[caller] {\n  allow catalog[caller] is some(p)\n  fee <- 1\n}`)).toEqual([]);
    expect(messages(`effect all() reads catalog reads quoted {\n  allow anyone\n  carts[caller] <- Cart { id: caller, total: count(catalog) { p in true } + quoted }\n}`)).toEqual([]);
    // Said whole, it covers a row too.
    expect(messages(`effect any(product: Id) reads catalog {\n  allow catalog[product] is some(p)\n  fee <- 1\n}`)).toEqual([]);
  });

  test("what it reads and does not say does not compile", () => {
    expect(messages(`effect add(product: Id) {\n  allow anyone\n  if catalog[product] is some(p) {\n    carts[caller] <- Cart { id: caller, total: p.price }\n  }\n}`))
      .toEqual(["effect add reads catalog[product], a copy that may be old, and does not say it"]);
    expect(messages(`effect add(product: Id, other: Id) reads catalog[other] {\n  allow catalog[product] is some(p)\n  fee <- 1\n}`))
      .toContain("effect add reads catalog[product], a copy that may be old, and does not say it");
    // A row said does not cover the whole replica, and a pure that reads one reads it whole.
    expect(messages(`effect all(product: Id) reads catalog[product] {\n  allow anyone\n  fee <- count(catalog) { p in true }\n}`))
      .toEqual(["effect all reads catalog, a copy that may be old, and does not say it"]);
    expect(messages(`effect all() {\n  allow anyone\n  fee <- listed()\n}`))
      .toEqual(["effect all reads catalog, a copy that may be old, and does not say it"]);
  });

  test("what it says is a replica it reads, by a row known before it runs", () => {
    expect(messages(`effect add() locks products reads products {\n  allow anyone\n  fee <- count(products) { p in true }\n}`))
      .toContain("products is not a replica: an effect reads it as it is now");
    expect(messages(`effect add() reads missing {\n  allow anyone\n  fee <- 1\n}`)).toEqual(["unknown shared missing"]);
    expect(messages(`effect add(product: Id) reads catalog {\n  allow anyone\n  fee <- 1\n}`))
      .toEqual(["effect add says it reads catalog, and does not read it"]);
    expect(messages(`effect add(product: Id) reads catalog[fee] {\n  allow anyone\n  fee <- 1\n}`))
      .toContain("reads catalog[...] names its row by caller or a parameter, known before the effect runs");
  });

  test("a replica the effect writes is not said", () => {
    expect(messages(`effect nudge() {\n  allow anyone\n  quoted <- quoted + 1\n}`)).toEqual([]);
  });

  test("the map says it, and a change to it", () => {
    const map = programMap(load(shop(add)));
    expect(map.effects.find((effect) => effect.name === "add")!.copies).toEqual(["catalog[product]"]);
    expect(mapText(map)).toContain("  reads a copy that may be old: catalog[product]");
  });

  test("the event keeps the position of the log it read the copy at", () => {
    const world = new World(load(shop(add)));
    world.session("anna");
    expect(world.call("stock", "anna", [vid(1), vint(7)]).ok).toBe(true);
    expect(world.call("add", "anna", [vid(1)]).ok).toBe(true);
    const [stocked, event] = world.log.slice(-2) as [(typeof world.log)[number], (typeof world.log)[number]];
    const reads = event.reads.t === "list" ? event.reads.xs : [];
    const catalog = reads.find((read) => show(field(read, "name")!) === "catalog");
    // The copy as it was after the last event before this one.
    expect(catalog && field(catalog, "seq")).toEqual(vint(stocked.seq));
    expect(reads.map((read) => field(read, "name"))).toContainEqual(vtext("catalog"));
  });
});
