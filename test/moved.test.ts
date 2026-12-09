// Screens and components of nodes moved to views by `skelpy check --fix` (docs/design/views.md).
import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync, writeFileSync } from "fs";
import { join } from "path";
import { fixProgram } from "../src/tools/fix.ts";
import { moveToViews } from "../src/tools/views.ts";
import { mapTree, resolveProgram } from "../src/package/package.ts";
import { folders } from "./helpers.ts";

const folder = folders("moved");

const shop = `import orders

record Item {
  id: Id
  name: Text
  price: Money[eur]
}

view Card(Item) {
  allow anyone
  id
  name
  price
}

shared items: List[Item] = []
shared added = 0

flow all(items) as Card limit 20

pure label(n: Int) -> Text {
  "{n} added"
}

pure short(t: Text) -> Bool {
  t.length() <= 20
}

effect add(name: Text, price: Int) {
  allow anyone
  if name == "" {
    reject "a name"
  }
  let id = Id.new()
  items[id] <- Item { id: id, name: name, price: 100 eur }
  added <- added + 1
}

component Price(amount: Money[eur], on_more: Action) {
  row gap 4 {
    text "{amount}" ink "#333333" size 14
    button "more" -> on_more()
  }
}

screen Home sees Card {
  local name = ""
  local price = 1
  column gap 12 {
    form {
      input name label "Name" check short hint "at most 20" placeholder "a name"
      input price: Int label "Price"
      button "Add" -> add(name, price)
      if refusal add is some(why) {
        text "{why}"
      }
    }
    text "{label(added)}"
    scroll {
      for i in all key i.id {
        Price(i.price, on_more: { go orders.Basket })
      }
    }
    layer {
      text "a & b < {added}"
    }
  }
}
`;

const orders = `export effect order(n: Int) {
  allow anyone
  if n < 0 {
    reject "a number"
  }
}

export screen Basket {
  column {
    text "basket"
    button "back" -> back()
  }
}
`;

describe("screens of nodes moved to views", () => {
  test("each screen and component becomes a view, the module exports what they read, and the program compiles", () => {
    const moved = moveToViews(mapTree(new Map([["shop.sky", shop], ["orders.sky", orders]])), "shop.sky", "shop");
    expect([...moved.files.keys()].sort()).toEqual(["Home.skyview", "Price.skyview", "orders.sky", "orders/Basket.skyview", "shop.sky", "skelpy.css", "sky.json"]);
    const home = moved.files.get("Home.skyview")!;
    expect(home).toContain("<skelpy setup screen home>");
    expect(home).toContain("import shop { add, added, all, label, short }");
    expect(home).toContain("import orders.Basket");
    expect(home).toContain('<form class="sky-form" role="form" s-form @submit="add(name, price)">');
    expect(home).toContain('<button type="submit">Add</button>');
    expect(home).toContain('<div class="sky-scroll" s-scroll="all">');
    expect(home).toContain('<Price :amount="i.price" @more="go Basket" />');
    expect(home).toContain("a &amp; b &lt; {added}");
    expect(home).toContain(`s-if='name != "" and not short(name)'`);
    expect(moved.files.get("Price.skyview")).toContain('<p style="color: #333333; font-size: 14px">{amount}</p>');
    const module = moved.files.get("shop.sky")!;
    expect(module).not.toContain("screen Home");
    expect(module).toContain("export flow all(items)");
    expect(module).toContain("export pure label(n: Int)");
    expect(home).toContain('<dialog class="sky-layer" aria-modal="true" @cancel="back">');
    expect(moved.notes).toEqual([]);
    // The module still imports orders, which only its screen used: check --fix takes the import away after.
    const files = new Map([...moved.files]);
    files.set("shop.sky", files.get("shop.sky")!.replace("import orders\n", ""));
    const prog = resolveProgram(files.get("shop.sky")!, mapTree(files), "shop.sky");
    expect([...prog.screens.keys()].sort()).toEqual(["Basket", "Home"]);
    expect(prog.items.find((item) => item.k === "screen")!.name).toBe("Home");
  });

  test("check --fix moves them, takes away the imports only the screens used, and the program's tests still pass", () => {
    const dir = folder({ "shop.sky": shop, "orders.sky": orders });
    const fixed = fixProgram(join(dir, "shop.sky"));
    expect(fixed.ok).toBe(true);
    expect(fixed.made.map((item) => item.title)).toContain("a screen or a component written as a view");
    expect(existsSync(join(dir, "sky.json"))).toBe(true);
    expect(readFileSync(join(dir, "shop.sky"), "utf8")).not.toContain("import orders");
    // A second time, there is nothing left to move.
    expect(fixProgram(join(dir, "shop.sky")).made).toEqual([]);
  });

  test("a program of one file among others is not moved into their folder", () => {
    const dir = folder({ "shop.sky": shop.replace("import orders\n", "").replace("go orders.Basket", "back()"), "other.sky": "shared n = 0\n" });
    expect(() => fixProgram(join(dir, "shop.sky"))).toThrow("move it to a folder of its own first");
    writeFileSync(join(dir, "other.sky"), "");
  });
});
