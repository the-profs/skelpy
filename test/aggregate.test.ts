// `mean`, and `where` in a sum, a count, and a mean (roadmap 3.8).
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { evalExpr } from "../src/eval/eval.ts";
import { parse } from "../src/syntax/parser.ts";
import { field, show, vbool, vint } from "../src/value/value.ts";
import { mistakesOf } from "./helpers.ts";

const shop = `record Order {
  id: Id
  total: Int
  paid: Bool
  price: Money[eur]
}

shared orders: List[Order] = []

pure paid_total() -> Int { sum(orders) { o in o.total where o.paid } }
pure paid_count() -> Int { count(orders) { o in true where o.paid } }
pure mean_total() -> Option[Int] { mean(orders) { o in o.total } }
pure mean_paid() -> Option[Int] { mean(orders) { o in o.total where o.paid } }
pure mean_price() -> Option[Money[eur]] { mean(orders) { o in o.price } }
pure shown(x: Option[Int]) -> Int { if x is some(n) { n } else { -1 } }
pure cents(x: Option[Money[eur]]) -> Money[eur] { if x is some(n) { n } else { 0 eur } }

effect place(id: Id, total: Int, paid: Bool) {
  allow anyone
  orders[id] <- Order { id: id, total: total, paid: paid, price: 200 eur }
}

screen Page { text "x" }

test "a where keeps the rows an aggregate reads" {
  expect mean_total() is none
  expect mean_paid() is none
  place(Id.new(), 10, true)
  place(Id.new(), 5, false)
  place(Id.new(), 1, true)
  expect paid_total() == 11
  expect paid_count() == 2
  expect shown(mean_total()) == 5
  expect shown(mean_paid()) == 6
  expect cents(mean_price()) == 200 eur
}
`;

// The value of an expression, read as the body of a pure.
const value = (text: string) => {
  const item = parse(`pure p() -> Int { ${text} }`)[0]!;
  if (item.k !== "pure") throw new Error("not a pure");
  return show(evalExpr(item.body, new Map()));
};

describe("aggregates", () => {
  test("a where, and a mean that is an Option", () => {
    expect(new World(load(shop)).runTests()).toEqual([]);
  });

  test("a mean is to the nearest unit, a half up", () => {
    expect(value("mean([1, 2]) { x in x }")).toBe("some(2)");
    expect(value("mean([1, 2, 2]) { x in x }")).toBe("some(2)");
    expect(value("mean([-1, -2]) { x in x }")).toBe("some(-1)");
    expect(value("mean([-1, -2, -2]) { x in x }")).toBe("some(-2)");
    expect(value("mean([100 eur, 200 eur]) { x in x }")).toBe(value("some(150 eur)"));
    expect(value("mean([1 eur, 2 eur]) { x in x }")).toBe(value("some(2 eur)"));
    expect(value("mean([1, 2, 3]) { x in x where x > 5 }")).toBe("none");
  });

  test("a map keeps the rows its where keeps, as a sum does", () => {
    // An agent of the measure wrote it, and was told to keep the rows with an if, which cannot drop one.
    expect(value("map([1, 2, 3, 4]) { x in x * 10 where x > 2 }")).toBe("[30, 40]");
    expect(value("map([1, 2]) { x in x where x > 5 }")).toBe("[]");
  });

  test("what does not compile", () => {
    const wrong = (line: string) => mistakesOf(() => load(`${shop}\n${line}\n`)).map((m) => m.message.replace(/^\d+:\d+: /, ""));
    expect(wrong("pure p() -> Int { sum(orders) { o in o.total where o.total } }")).toEqual(["expected Bool, found Int"]);
    expect(wrong("pure p() -> Option[Bool] { mean(orders) { o in o.paid } }")).toEqual(["mean is of Int or Money, and this is Bool"]);
    expect(wrong("pure p() -> Option[Order] { first(orders) { o in o.paid where o.paid } }")).toEqual(["first has no where"]);
  });
});

describe("declassify", () => {
  const source = `
    record Customer {
      id: Id
      personal spent of id: Int
      vip: Bool
    }
    shared customers: List[Customer] = []
    shared published = 0
    effect add(personal spent of caller: Int, vip: Bool) {
      allow anyone
      customers[caller] <- Customer { id: caller, spent: spent, vip: vip }
    }
    effect publish() locks customers {
      allow caller == operator
      if declassify(mean(customers) { c in c.spent where c.vip }) is some(m) {
        published <- m
      }
    }
    screen Page { text "x" }
  `;

  test("a mean of many, kept by a where, is published; a row it does not read is not one of them", () => {
    const w = new World(load(source));
    w.declassifyEvery = 0;
    const spent = [10, 20, 30, 40, 50, 0];
    ["a", "b", "c", "d", "e", "f"].forEach((who, i) => w.call("add", who, [vint(BigInt(spent[i]!)), vbool(true)]));
    w.call("add", "g", [vint(1000), vbool(false)]);
    expect(w.call("publish", "operator", [], w.operatorId).ok).toBe(true);
    // 150 over 6 rows, the zero of f among them: a mean moves with every row it reads.
    expect(w.read("published")).toEqual(vint(25));
    expect(w.log.at(-1)!.declassify.t === "rec" && field(w.log.at(-1)!.declassify, "rows")).toEqual(vint(6));
  });

  test("a first or a last is one row, and is not published", () => {
    expect(mistakesOf(() => load(source.replace("mean(customers) { c in c.spent where c.vip }", "first(customers) { c in c.vip }").replace("published <- m", "published <- 1"))).map((m) => m.reason)).toContain("declassify publishes a sum, a count, or a mean");
  });
});
