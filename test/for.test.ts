// A bounded `for` in an effect (roadmap 3.6): each item of a list the effect holds, at most a limit of them, sends
// a message or writes the row the effect writes anyway.
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { simulate } from "../src/runtime/simulate.ts";
import { show, vint, type Value } from "../src/value/value.ts";
import { mapText, programMap } from "../src/tools/map.ts";
import { mistakesOf } from "./helpers.ts";

const shop = `record Line {
  id: Id
  product: Id
  qty: Int
}

record Cart {
  id: Id
  lines: List[Line]
}

record Product {
  id: Id
  stock: Int
}

shared carts: List[Cart] = []
shared products: List[Product] = []
shared asked = 0

effect stock_up(id: Id, n: Int) {
  allow caller == operator
  products[id] <- Product { id: id, stock: n }
}

effect add(product: Id, qty: Int) {
  allow anyone
  let line = Line { id: Id.new(), product: product, qty: qty }
  if carts[caller] is some(cart) {
    carts[caller].lines <- cart.lines + [line]
  } else {
    carts[caller] <- Cart { id: caller, lines: [line] }
  }
}

effect checkout() {
  allow anyone
  if carts[caller] is some(cart) {
    for line in cart.lines limit 3 {
      after 0.ms take(line.product, line.qty) key line.id else short(caller)
      asked <- asked + line.qty
    }
  }
}

effect take(product: Id, qty: Int) {
  allow caller == clock
  if products[product] is some(p) {
    if p.stock < qty {
      reject "not enough"
    }
    products[product].stock <- p.stock - qty
  }
}

effect short(who: Id) {
  allow caller == clock
  reject "short"
}

screen Shop {
  text "{asked}"
}
`;

const checkoutTest = `
test "a checkout takes each line" {
  session anna
  let a = Id.new()
  let b = Id.new()
  stock_up(a, 10) as operator
  stock_up(b, 5) as operator
  add(a, 2) as anna
  add(b, 3) as anna
  add(a, 1) as anna
  checkout() as anna
  expect products[a].stock == 7
  expect products[b].stock == 2
  expect asked == 6
}
`;

describe("a for in an effect", () => {
  test("sends a message for each item, each once by its key, and writes the same row each time", () => {
    const prog = load(shop + checkoutTest);
    expect(new World(prog).runTests()).toEqual([]);
    // In any order, delivered twice, across restarts: each line is taken once.
    expect(simulate(prog, 300).map((run) => run.broken?.reason ?? null)).toEqual([null]);
  });

  test("with more items than its limit, fails the call and changes nothing", () => {
    const world = new World(load(shop));
    world.session("anna");
    const product: Value = { t: "id", b: new Uint8Array(16).fill(3) };
    world.call("stock_up", "op", [product, vint(100)], world.operatorId);
    for (let i = 0; i < 4; i++) world.call("add", "anna", [product, vint(1)]);
    const seq = world.seq;
    expect(world.call("checkout", "anna", [])).toMatchObject({ ok: false, failure: "unavailable" });
    expect(world.seq).toBe(seq);
    expect(show(world.read("asked")!)).toBe("0");
  });

  test("says how many it walks, walks a list, and only sends, refuses, asks, and writes the row it writes anyway", () => {
    const reason = (body: string, more = "") => mistakesOf(() => load(shop.replace("effect short(who: Id) {", `${more}effect probe(product: Id) {\n  allow anyone\n${body}\n}\n\neffect short(who: Id) {`)))[0]?.reason;
    // A for over a collection reads all of it, as a sum does.
    expect(reason("  for p in products limit 3 {\n  }")).toBe("effect probe must lock products");
    expect(reason("  for n in 5 limit 3 {\n  }")).toBe("a for walks a list, found Int");
    expect(reason("  if carts[caller] is some(cart) {\n    for line in cart.lines {\n    }\n  }")).toBe("a for in an effect says how many it walks at most");
    expect(reason("  if carts[caller] is some(cart) {\n    for line in cart.lines limit 101 {\n    }\n  }")).toBe("limit 101 of a for is from 1 to 100");
    expect(reason("  if carts[caller] is some(cart) {\n    for line in cart.lines limit 3 {\n      products[line.product].stock <- 0\n    }\n  }")).toBe("a for writes the same row each time, and products at each line is another row");
    expect(reason("  if carts[caller] is some(cart) {\n    for line in cart.lines limit 3 {\n      after 0.ms take(line.product, 1) key product else short(caller)\n    }\n  }")).toBe("a message sent in a for has a key made from line, so each is its own intention");
    expect(reason("  if carts[caller] is some(cart) {\n    for line in cart.lines limit 3 {\n      add(line.product, 1)\n    }\n  }")).toBe("a call of an effect cannot be in a for");
    expect(reason("  if carts[caller] is some(cart) {\n    for line in cart.lines limit 3 {\n      for other in cart.lines limit 3 {\n      }\n    }\n  }")).toBe("a for inside a for");
    expect(mistakesOf(() => load(shop.replace("  qty: Int\n}", "  qty: Int\n  note: Option[Text]\n}").replace("qty: qty }", "qty: qty, note: none }").replace("key line.id", "key line.note")))[0]?.reason).toBe("a crossing key is a Text, an Int, or an Id, found Option[Text]");
    expect(mistakesOf(() => load(`${shop}test "t" {\n  for x in [1] limit 1 {\n  }\n}\n`))[0]?.reason).toBe("for cannot be in a test");
  });

  test("is said by the map, with its list and its limit", () => {
    expect(mapText(programMap(load(shop)))).toContain("schedules: take(line.product, line.qty) after 0 ms once by line.id else short, for each line in cart.lines, at most 3");
  });
});
