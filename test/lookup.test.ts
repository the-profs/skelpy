// A field of a view read from a row of a replica (roadmap 3.7): `price = catalog[product].price`. A window is sent
// it beside the row, as an Option, and is sent it again when the copy moves.
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { field, show, vid, vint, vtext, type Value } from "../src/value/value.ts";
import { mapText, programMap } from "../src/tools/map.ts";
import { mistakesOf } from "./helpers.ts";

const shop = (view: string, extra = "") => `record Product {
  id: Id
  title: Text
  price: Int
  personal note of id: Text
}

record Line {
  id: Id
  product: Id
  qty: Int
  owner: Id
}

shared products: List[Product] = []
replica catalog of products = []
shared lines: List[Line] = []

view ProductCard(Product) {
  allow anyone
  id
  title
  price
}

${view}

flow all_lines(lines) as LineRow limit 50
flow all_products(products) as ProductCard limit 50

effect quote(id: Id, title: Text, price: Int) {
  allow anyone
  catalog[id] <- Product { id: id, title: title, price: price, note: "" }
}

effect take(id: Id, product: Id, qty: Int) {
  allow anyone
  lines[id] <- Line { id: id, product: product, qty: qty, owner: caller }
}

${extra}

screen Shop sees LineRow, ProductCard {
  for line in all_lines key line.id {
    if line.price is some(price) {
      text "{line.qty} at {price}"
    } else {
      text "{line.qty}, no price yet"
    }
  }
}
`;

const row = `view LineRow(Line) {
  allow anyone
  id
  product
  qty
  price = catalog[product].price
}`;

const messages = (view: string, extra = "") => mistakesOf(() => load(shop(view, extra))).map((mistake) => mistake.message.replace(/^([^:\s]+:)?\d+:\d+: /, ""));

const rows = (world: World, who: string): Value[] => {
  const env = field(world.snapshot(who, true), "env")!;
  const flow = field(env, "all_lines");
  return flow?.t === "list" ? flow.xs : [];
};

describe("a field of a view read from a replica", () => {
  test("a window is sent it as an Option, and again when the copy moves", () => {
    const world = new World(load(shop(row)));
    world.session("anna");
    expect(world.call("take", "anna", [vid(1), vid(9), vint(2)]).ok).toBe(true);
    expect(show(field(rows(world, "anna")[0]!, "price")!)).toBe("none");
    expect(world.call("quote", "anna", [vid(9), { t: "text", s: "tea" }, vint(7)]).ok).toBe(true);
    const changed = field(world.snapshot("anna", false), "changed");
    expect(changed && field(changed, "all_lines")).toBeDefined();
    expect(show(field(rows(world, "anna")[0]!, "price")!)).toBe("some(7)");
    // What changed it is what wrote the copy.
    expect(world.explain("price", "LineRow")).toEqual(["quote"]);
    // The window holds the view's fields and the copy's, and nothing else of the line.
    expect(rows(world, "anna")[0]!.t === "rec" && (rows(world, "anna")[0] as Value & { t: "rec" }).f.map(([key]) => key).sort()).toEqual(["id", "price", "product", "qty"]);
  });

  test("the map says it", () => {
    expect(mapText(programMap(load(shop(row))))).toContain("price = catalog[product].price, a copy that may be old");
  });

  test("it is read from a replica, by a field the view shows, of what anyone may see", () => {
    expect(messages(row)).toEqual([]);
    expect(messages(row.replace("catalog[product]", "products[product]"))).toEqual(["products is not a replica: a view reads a row of a copy that may be old"]);
    expect(messages(row.replace("  product\n", ""))).toEqual(["product is not in view LineRow, and a row of catalog is found by a field the view shows"]);
    expect(messages(row.replace("[product]", "[qty]"))).toContain("catalog is read by the id of a row, an Id, and qty is Int");
    expect(messages(row.replace(".price", ".note"))).toEqual(["note of Product is not shown to anyone, and LineRow would show it to whoever sees a row"]);
    expect(messages(row.replace(".price", ".weight"))).toEqual(["weight is not a field of Product"]);
    expect(messages(row.replace("price =", "owner ="))).toEqual(["owner is a field of Line, and a field read from a replica takes another name"]);
  });

  test("a flow neither filters nor sorts by it", () => {
    const sorted = `flow by_price(lines) as LineRow limit 50 sort price`;
    expect(messages(row, sorted)).toEqual(["price is read from a copy that may be old, and a flow does not filter or sort by it"]);
    const kept = `flow priced(lines) as LineRow limit 50 where price is some(p)`;
    expect(messages(row, kept)).toContain("price is read from a copy that may be old, and a flow does not filter or sort by it");
  });

  test("a screen does not compare it with what it copies", () => {
    const screen = `screen Compare sees LineRow, ProductCard {
  for line in all_lines key line.id {
    for product in all_products key product.id {
      if line.price is some(price) and price == product.price {
        text "same"
      }
    }
  }
}`;
    expect(messages(row, screen)).toContain("catalog is a replica of products, and it is not compared with it");
    // Nor a row of a flow over the copy with a row of a flow over what it copies.
    const rows = `flow all_copies(catalog) as ProductCard limit 50
screen Both sees ProductCard {
  for copy in all_copies key copy.id {
    for product in all_products key product.id {
      if copy.price == product.price {
        text "same"
      }
    }
  }
}`;
    expect(messages(row, rows)).toContain("catalog is a replica of products, and it is not compared with it");
    // The fields of the line itself are not the copy.
    expect(messages(row, screen.replace("line.price is some(price) and price == product.price", "line.product == product.id"))).toEqual([]);
  });
});

// What a flow's rows are made from includes what its view's `allow` reads, as a copy its view reads is: a window is
// sent the flow again when either changes, though no row of the collection did.
describe("a flow follows what its view's allow reads", () => {
  test("a shared value the allow reads, changed alone, sends the flow again", () => {
    const world = new World(load(`record Post {
  id: Id
  title: Text
}

shared posts: List[Post] = []
shared open_board = false

view PostRow(Post) {
  allow open_board
  id
  title
}

flow all_posts(posts) as PostRow limit 20

effect post(title: Text) {
  allow anyone
  let id = Id.new()
  posts[id] <- Post { id: id, title: title }
}

effect open_up() {
  allow anyone
  open_board <- true
}

screen Board {
  for p in all_posts key p.id {
    text "{p.title}"
  }
}
`));
    world.session("anna");
    world.call("post", "anna", [vtext("first")]);
    world.snapshot("anna", true);
    world.call("open_up", "anna");
    const changed = field(world.snapshot("anna", false), "changed");
    const rows = changed ? field(changed, "all_posts") : undefined;
    expect(rows).toBeDefined();
  });
});

describe("a replica renamed", () => {
  test("says the name it had with was, and keeps the rows the log holds of it", () => {
    const before = `record Product {\n  id: Id\n  title: Text\n}\nshared products: List[Product] = []\nreplica catalog of products = []\neffect quote(id: Id, title: Text) {\n  allow anyone\n  catalog[id] <- Product { id: id, title: title }\n}\n`;
    const world = new World(load(before));
    const id = vid(7);
    expect(world.call("quote", "anna", [id, vtext("tea")]).ok).toBe(true);
    const after = before.replace("replica catalog of products = []", "replica listing of products = [] was catalog").replace("catalog[id]", "listing[id]");
    const renamed = new World(load(after));
    renamed.loadLog(world.exportLog());
    const rows = renamed.read("listing")!;
    expect(rows.t === "list" ? rows.xs.map((row) => show(field(row, "title")!)) : []).toEqual(["tea"]);
  });
});
