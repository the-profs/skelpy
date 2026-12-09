// `skelpy map` says who sees each field of each record, and through what (roadmap 4.2): a view, the flows and
// screens that show it, a total, a copy read from a replica, a message.
import { describe, expect, test } from "bun:test";
import { load } from "../src/runtime/world.ts";
import { diffMaps, fieldLine, programMap } from "../src/tools/map.ts";

const shop = (view: string, extra = "") => `record Product {
  id: Id
  price: Int
}

record Order {
  id: Id
  owner: Id
  product: Id
  total: Int
  note: Text
  cost: Int
  personal address of owner: Text
}

shared products: List[Product] = []
replica catalog of products = []
shared orders: List[Order] = []

view ProductCard(Product) {
  allow anyone
  id
  price
}

${view}

message Bill(Order) {
  allow anyone
  id
  total
}

flow open_orders(orders) as OrderRow limit 20 where owner == caller

effect pay(order: Bill) {
  allow caller == clock
}

effect send(id: Id) {
  allow anyone
  if orders[id] is some(o) {
    after 0.ms pay(Bill(o)) key id else undo(id)
  }
}

effect undo(id: Id) {
  allow caller == clock
}

${extra}

screen Shop sees OrderRow {
  text "{sum(open_orders) { o in o.total }}"
  for o in open_orders key o.id {
    text "{o.total}"
  }
}
`;

const row = `view OrderRow(Order) {
  allow anyone
  id
  product
  total
  note to owner
  address
  price = catalog[product].price
}`;

const line = (program: string, field: string) => fieldLine(programMap(load(program)), field);

describe("who sees each field", () => {
  test("through a view, a flow, and a screen, and as a total", () => {
    expect(line(shop(row), "Order.total")).toBe(
      "- Order.total: seen by anyone, as the sum of open_orders on Shop, and not row by row; anyone, through view OrderRow and flow open_orders, rows where owner == caller on Shop; the effect a message Bill goes to, sent by send",
    );
  });

  test("a field only its owner sees, and a person's", () => {
    expect(line(shop(row), "Order.note")).toBe("- Order.note: seen by only the person owner names, through view OrderRow and flow open_orders, rows where owner == caller on Shop");
    expect(line(shop(row), "Order.address")).toBe("- Order.address: personal data of owner; seen by only the person owner names, through view OrderRow and flow open_orders, rows where owner == caller on Shop");
  });

  test("a field no window sees, and one read from a replica", () => {
    expect(line(shop(row), "Order.cost")).toBe("- Order.cost: no window sees it");
    expect(line(shop(row), "Product.price")).toBe("- Product.price: seen by anyone, through view OrderRow as price, a copy read from catalog and flow open_orders, rows where owner == caller on Shop; anyone, through view ProductCard, which no flow shows");
  });

  test("a change to who sees a field is in the diff", () => {
    const before = programMap(load(shop(row)));
    const after = programMap(load(shop(row.replace("  total\n", "  total\n  cost\n"))));
    expect(diffMaps(before, after)).toContain("~ field Order.cost: seen + anyone, through view OrderRow and flow open_orders, rows where owner == caller on Shop");
  });
});
