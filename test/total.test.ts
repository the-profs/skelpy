// A total of a flow on a screen (roadmap 3.8): the server works out a sum, a count, or a mean over every row of the
// flow the window may see, and the window receives the one value and none of the rows.
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { field, show, vbool, vid, vint, type Value } from "../src/value/value.ts";
import { mapText, programMap } from "../src/tools/map.ts";
import { mistakesOf } from "./helpers.ts";

const shop = (screen: string, extra = "") => `record Order {
  id: Id
  owner: Id
  total: Int
  paid: Bool
  personal note of owner: Text
}

shared orders: List[Order] = []

view OrderRow(Order) {
  allow anyone
  id
  total
  paid
}

view MyOrder(Order) {
  allow owner == caller
  id
  total
}

flow recent(orders) as OrderRow limit 2
flow mine(orders) as MyOrder limit 2

effect place(id: Id, total: Int, paid: Bool) {
  allow anyone
  orders[id] <- Order { id: id, owner: caller, total: total, paid: paid, note: "" }
}

${extra}

${screen}
`;

const counts = `screen Page sees OrderRow, MyOrder {
  text "{count(recent) { o in true }} orders, {sum(recent) { o in o.total where o.paid }} paid"
  text "{count(mine) { o in true }} mine"
}`;

const messages = (screen: string, extra = "") => mistakesOf(() => load(shop(screen, extra))).map((mistake) => mistake.message.replace(/^([^:\s]+:)?\d+:\d+: /, ""));

const env = (world: World, who: string): Value => field(world.snapshot(who, true), "env")!;
const named = (value: Value, prefix: string) => (value.t === "rec" ? value.f.filter(([key]) => key.startsWith(prefix)).map(([, v]) => show(v)) : []);

describe("a total of a flow on a screen", () => {
  test("it reads every row the window may see, past the limit, and the window gets none of them", () => {
    const world = new World(load(shop(counts)));
    world.session("anna");
    world.session("bob");
    [[10, true], [20, false], [30, true], [40, true], [50, false]].forEach(([total, paid], i) => world.call("place", i < 3 ? "anna" : "bob", [vid(i + 1), vint(BigInt(total as number)), vbool(paid as boolean)]));
    const seen = env(world, "anna");
    expect(named(seen, "recent#")).toEqual(["5", "80"]);
    // Of the flow whose view allows only its owner, the rows that are anna's.
    expect(named(seen, "mine#")).toEqual(["3"]);
    expect(named(env(world, "bob"), "mine#")).toEqual(["2"]);
    expect(seen.t === "rec" && seen.f.some(([key]) => key === "recent" || key === "mine")).toBe(false);
  });

  test("a window is sent it again when a row changes", () => {
    const world = new World(load(shop(counts)));
    world.session("anna");
    world.snapshot("anna", true);
    world.call("place", "anna", [vid(1), vint(7), vbool(true)]);
    const changed = field(world.snapshot("anna", false), "changed")!;
    expect(named(changed, "recent#")).toEqual(["1", "7"]);
  });

  test("the rows still reach a window that walks them, as many as the limit", () => {
    const world = new World(load(shop(`screen Page sees OrderRow {
  text "{count(recent) { o in true }}"
  for o in recent key o.id {
    text "{o.total}"
  }
}`)));
    world.session("anna");
    for (let i = 1; i <= 4; i++) world.call("place", "anna", [vid(i), vint(BigInt(i)), vbool(true)]);
    const seen = env(world, "anna");
    expect(named(seen, "recent#")).toEqual(["4"]);
    const rows = field(seen, "recent");
    expect(rows?.t === "list" && rows.xs.length).toBe(2);
  });

  test("the map says it", () => {
    expect(mapText(programMap(load(shop(counts))))).toContain("the count of recent");
  });

  test("it reads what the view shows, nothing personal, and only the window's own names", () => {
    expect(messages(counts)).toEqual([]);
    expect(messages(`screen Page sees OrderRow {\n  text "{count(recent) { o in o.owner == caller }}"\n}`)).toEqual(["owner is not in view OrderRow, and a count of recent reads what the view shows"]);
    expect(messages(`screen Page sees OrderRow {\n  text "{count(recent) { o in o == o }}"\n}`)).toContain("a count of recent reads the fields of o, and not the whole row");
    expect(messages(`screen Page sees OrderRow {\n  for p in recent key p.id {\n    text "{count(recent) { o in o.total > p.total }}"\n  }\n}`)).toEqual(["a count of recent is worked out on the server for the window, and p is not the window's"]);
    // The views a screen sees are those of the flows it reads.
    expect(messages(`screen Page {\n  text "{count(recent) { o in true }}"\n}`)).toEqual([]);
    // A local of the window is the window's.
    expect(messages(`screen Page sees OrderRow {\n  local least = 10\n  text "{count(recent) { o in o.total >= least }}"\n}`)).toEqual([]);
  });

  test("a personal field is not counted", () => {
    const noted = shop(`screen Page sees Noted {\n  text "{count(notes) { o in o.note == \\"x\\" }}"\n}`, `view Noted(Order) {\n  allow anyone\n  id\n  note\n}\nflow notes(orders) as Noted limit 5`);
    expect(mistakesOf(() => load(noted)).map((m) => m.reason)).toContain("note is personal, and a count of notes would tell the window something of rows that are not its own");
  });

  test("a local it reads moves it", () => {
    const world = new World(load(shop(`screen Page sees OrderRow {\n  local least = 10\n  text "{count(recent) { o in o.total >= least }}"\n}`)));
    world.session("anna");
    for (let i = 1; i <= 4; i++) world.call("place", "anna", [vid(i), vint(BigInt(i * 10)), vbool(true)]);
    expect(named(env(world, "anna"), "recent#")).toEqual(["4"]);
    world.setLocal("anna", "least", vint(25));
    expect(named(env(world, "anna"), "recent#")).toEqual(["2"]);
  });
});
