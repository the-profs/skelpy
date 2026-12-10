import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load, mistakesOf } from "./helpers.ts";
import { diagnosticsOf } from "../src/tools/diagnostics.ts";
import { applyEdits } from "../src/errors/fix.ts";

const mistake = (run: () => unknown): unknown => {
  try {
    run();
  } catch (err) {
    return err;
  }
  return null;
};
import { field, vid, vint, vtext, show, type Value } from "../src/value/value.ts";

const refused = (source: string, message: RegExp) => expect(() => load(source)).toThrow(message);
const page = `screen Page { text "x" }`;

describe("a line that cannot be carried out is refused where it is written", () => {
  test("a field of a shared record is written, and the rest of the record is kept", () => {
    const w = new World(load(`
      record P { name: Text
        age: Int }
      shared p: P = P { name: "a"
        age: 1 }
      effect rename(to: Text) {
        allow anyone
        p.name <- to
        p.age <- p.age + 1
      }
      ${page}`));
    expect(w.call("rename", "anna", [vtext("b")]).ok).toBe(true);
    expect(show(w.read("p") as Value)).toBe("{ age: 2, name: b }");
  });

  test("a path is written only on shared state, one row or one field deep", () => {
    refused(`shared rows = []\neffect e() {\n allow anyone\n let r = 1\n r.x <- 2\n }\n${page}`, /r is not shared state/);
    refused(`shared rows = []\neffect e() {\n allow anyone\n rows.x <- 2\n }\n${page}`, /rows is a collection and has no fields of its own/);
    refused(`shared n = 1\neffect e(i: Id) {\n allow anyone\n n[i] <- 2\n }\n${page}`, /n is not a collection and has no rows/);
    refused(`record P { a: Int }\nshared p: P = P { a: 1 }\neffect e() {\n allow anyone\n p.a.b <- 2\n }\n${page}`, /a write goes one field deep/);
    refused(`shared rows = []\neffect e(i: Id) {\n allow anyone\n rows[i].a.b <- 2\n }\n${page}`, /a write names a row, or one field of a row/);
  });

  test("a drop names a row of a collection", () => {
    refused(`shared n = 1\neffect e() {\n allow anyone\n drop n\n }\n${page}`, /a drop names a row of a collection/);
    refused(`shared rows = []\neffect e(i: Id) {\n allow anyone\n drop rows[i].x\n }\n${page}`, /a drop names a row of a collection/);
  });

  test("the record that a collection holds has an id, and the row has the key it is written at", () => {
    refused(`record P { name: Text }\nshared ps = []\neffect e(i: Id) {\n allow anyone\n ps[i] <- P { name: "x" }\n }\n${page}`, /P is kept in ps and has no id/);
    refused(`record P { id: Text }\nshared ps = []\neffect e(i: Id) {\n allow anyone\n ps[i] <- P { id: "x" }\n }\n${page}`, /the id of P is Text/);
    refused(`record P { id: Id }\nshared ps = []\neffect e(i: Id, j: Id) {\n allow anyone\n ps[i] <- P { id: j }\n }\n${page}`, /the row written at ps\[i\] has the id j/);
  });

  test("a row written at another key than its id is not written", () => {
    const w = new World(load(`
      record P { id: Id }
      shared ps = []
      effect e(i: Id, j: Id) {
        allow anyone
        let made = P { id: j }
        ps[i] <- made
      }
      ${page}`));
    const outcome = w.call("e", "anna", [vid(1), vid(2)]);
    expect(outcome.ok).toBe(false);
    expect(w.read("ps")).toEqual({ t: "list", xs: [] });
  });

  test("an allow reads and does not call an effect", () => {
    refused(`shared n = 1\neffect f() {\n allow anyone\n n <- 2\n }\neffect e() {\n allow f()\n n <- 1\n }\n${page}`, /f is an effect, and an allow reads and does not call one/);
  });

  test("a line of a test or a screen does not stand in an effect, and the reverse", () => {
    refused(`shared n = 1\neffect e() {\n allow anyone\n session anna\n n <- 1\n }\n${page}`, /session cannot be in an effect/);
    refused(`shared n = 1\neffect e() {\n allow anyone\n close session anna\n }\n${page}`, /close cannot be in an effect/);
  });

  test("effects that call each other in a loop do not compile, and a later call is not a loop", () => {
    const loop = (a: string, b: string) => `shared n = 0\neffect a() {\n allow anyone\n ${a}\n }\neffect b() {\n allow anyone\n ${b}\n }\n${page}`;
    refused(loop("b()", "a()"), /effect b calls a, which calls back: a -> b -> a/);
    refused(`shared n = 0\neffect a() {\n allow anyone\n a()\n }\n${page}`, /effect a calls a, which calls back: a -> a/);
    refused(loop("let x = b()", "a()"), /calls back/);
    expect(() => load(loop("after 5.ms b()", "after 5.ms a()"))).not.toThrow();
    expect(() => load(loop("b()", "n <- 1"))).not.toThrow();
  });
});

describe("= changes what a window keeps, and nothing else", () => {
  const base = (body: string) => `
    shared n = 1
    effect e() {
      allow anyone
      ${body}
    }
    screen Page {
      local open = false
      presence here = false
      text "{n}"
    }`;

  test("an effect changes a local or a presence of the caller's window", () => {
    const w = new World(load(base("open = true\n here = true")));
    w.go("anna", "Page", []);
    expect(w.call("e", "anna", []).ok).toBe(true);
    expect(w.read("n")).toEqual(vint(1));
  });

  test("= does not write shared state", () => {
    refused(base("n = 5"), /n is shared, and `=` does not write shared state/);
  });

  test("a name that the effect made is not changed", () => {
    refused(base("let a = 1\n a = 2"), /a is made in this effect, and a name that is made is not changed/);
    refused(`shared n = 1\neffect e(a: Int) {\n allow anyone\n a = 2\n }\nscreen Page { local open = false\n text "x" }`, /a is made in this effect/);
  });

  test("a name that is nothing is an error, and the nearest local is offered", () => {
    refused(base("opne = true"), /opne is not a local or a presence of any screen/);
    try {
      load(base("opne = true"));
    } catch (error) {
      expect((error as { help?: string }).help).toBe("did you mean `open`?");
    }
  });
});

describe("a call is what it names", () => {
  test("let takes a pure as a value and an effect as a line, and an effect inside an expression does not compile", () => {
    const w = new World(load(`
      shared n = 0
      pure twice(x: Int) -> Int { x * 2 }
      effect two() -> Int {
        allow anyone
        n <- n + 1
        n + 1
      }
      effect viapure() {
        allow anyone
        let x = twice(2)
        n <- x
      }
      effect viaeffect() {
        allow anyone
        let x = two()
        n <- x * 10
      }
      screen Page { text "{n}" }
    `));
    w.session("anna");
    expect(w.call("viapure", "anna", []).ok).toBe(true);
    expect(w.read("n")).toEqual(vint(4));
    expect(w.call("viaeffect", "anna", []).ok).toBe(true);
    expect(w.read("n")).toEqual(vint(60));
    expect(() => load(`shared n = 0\neffect two() -> Int {\n allow anyone\n n + 1\n}\neffect w() {\n allow anyone\n n <- two()\n}\nscreen Page { text "x" }`)).toThrow(/two is an effect, and it is called on a line of its own/);
    expect(() => load(`shared n = 0\neffect two() {\n allow anyone\n n <- 1\n}\npure p() -> Int { two() }\nscreen Page { text "x" }`)).toThrow(/two is an effect/);
  });
});

describe("every name a program runs is one it has", () => {
  const wrong = (src: string) => {
    try {
      load(src);
      return "";
    } catch (err) {
      return String(err);
    }
  };
  const base = `shared stock = 5\neffect buy() {\n allow anyone\n stock <- stock - 1\n}\npure p() -> Int { 1 }\n`;

  test("buttons, inputs, go, after, stop, and every name what exists", () => {
    expect(wrong(`${base}screen Page {\n button "x" -> bye()\n}`)).toContain("unknown effect bye");
    expect(wrong(`${base}screen Page {\n button "x" -> p()\n}`)).toContain("p is a pure, and a button runs an effect");
    expect(wrong(`${base}screen Page {\n button "x" -> go Nowhere()\n}`)).toContain("unknown screen Nowhere");
    expect(wrong(`${base}screen Page {\n local q = ""\n input q -> nope(q)\n}`)).toContain("unknown effect nope");
    expect(wrong(`${base}screen Page {\n button "x" -> stock = 99\n}`)).toContain("stock is shared, and a button does not write shared state");
    expect(wrong(`${base}screen Page {\n local mine = 0\n button "x" -> mnie = 1\n}`)).toContain("mnie is not a local or a presence");
    expect(wrong(`${base}effect e() {\n allow anyone\n after 5.ms nope()\n}\nscreen Page { text "x" }`)).toContain("unknown effect nope");
    expect(wrong(`${base}effect e() {\n allow anyone\n stop nope()\n}\nscreen Page { text "x" }`)).toContain("unknown effect nope");
    expect(wrong(`${base}every 1.min { nope() }\nscreen Page { text "x" }`)).toContain("unknown effect nope");
    expect(wrong(`${base}every 0.ms { buy() }\nscreen Page { text "x" }`)).toContain("more than nothing");
  });

  test("a method is one of a closed list, a flow is read by a screen, and focus names an input", () => {
    expect(wrong(`pure f(a: Text) -> Int { a.size() }\nscreen Page { text "x" }`)).toContain("Text has no method size");
    expect(wrong(`record R {\n id: Id\n}\nview V(R) {\n allow anyone\n id\n}\nshared rs: List[R] = []\nshared n = 0\nflow all(rs) as V limit 5\neffect e() {\n allow anyone\n n <- fold(all, 0) { acc, r in acc + 1 }\n}\nscreen Page sees V { text "x" }`)).toContain("all is a flow, which a screen's template reads");
    expect(wrong(`${base}effect e() {\n allow anyone\n tell focus "serch"\n}\nscreen Page {\n local search = ""\n input search\n}`)).toContain("no screen has an input named serch");
  });
});

describe("a replica may be old, and is never mixed with what it copies", () => {
  const wrong = (src: string) => {
    try {
      load(src);
      return "";
    } catch (err) {
      return String(err);
    }
  };
  const base = `shared price = 5\nreplica listed of price = 5\n`;

  test("every operator, in a pure, a screen, and an effect, and a write back through a pure", () => {
    expect(wrong(`${base}effect e() {\n allow listed - price == 0\n price <- 1\n}\nscreen Page { text "x" }`)).toContain("not combined with it");
    expect(wrong(`${base}effect e() {\n allow listed < price\n price <- 1\n}\nscreen Page { text "x" }`)).toContain("not compared with it");
    expect(wrong(`${base}pure same() -> Bool { listed == price }\nscreen Page { text "x" }`)).toContain("not compared with it");
    expect(wrong(`${base}screen Page {\n if listed == price { text "same" }\n}`)).toContain("not compared with it");
    expect(wrong(`${base}pure p() -> Int { listed }\neffect e() {\n allow anyone\n price <- p()\n}\nscreen Page { text "x" }`)).toContain("not written into price");
  });

  test("a row of a replica is read beside the row an effect writes, with no lock", () => {
    const w = new World(load(`
      record Product {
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
      effect add(product: Id) reads catalog[product] {
        allow anyone
        if catalog[product] is some(p) {
          carts[caller] <- Cart { id: caller, total: p.price }
        }
      }
      screen Page { text "x" }
    `));
    w.session("anna");
    expect(w.call("add", "anna", [vid(1)]).ok).toBe(true);
  });
});

describe("a line carries something out", () => {
  const wrong = (src: string) => {
    try {
      load(src);
      return "";
    } catch (err) {
      return String(err);
    }
  };

  test("a value is the last line of an effect, and nothing in the middle or in a test", () => {
    expect(wrong(`shared n = 0\neffect e() {\n allow anyone\n n == 5\n n <- 1\n}\nscreen Page { text "x" }`)).toContain("does nothing here");
    expect(wrong(`shared n = 0\nscreen Page { text "x" }\ntest "t" {\n n == 100\n}`)).toContain("does nothing in a test");
    const w = new World(load(`shared items: List[Int] = [4]\nshared n = 2\npure twice(x: Int) -> Int { x * 2 }\neffect a() -> Int {\n allow anyone\n 5\n}\neffect b() -> Int {\n allow anyone\n twice(2) + 1\n}\neffect c() -> Text {\n allow anyone\n "x"\n}\nscreen Page { text "x" }`));
    expect(w.call("a", "anna", []).result).toEqual(vint(5));
    expect(w.call("b", "anna", []).result).toEqual(vint(5));
  });

  test("a field is written on a row that is there", () => {
    const w = new World(load(`record A {\n id: Id\n owner: Text\n bal: Int\n}\nshared accts: List[A] = []\neffect set() {\n allow anyone\n accts[caller].bal <- 5\n}\nscreen Page { text "x" }`));
    expect(w.call("set", "anna", []).failure).toBe("unavailable");
    expect((w.read("accts") as { xs: Value[] }).xs).toHaveLength(0);
  });
});

describe("a component is what it is given", () => {
  test("its own loop does not take an argument's name, and it reads nothing of the screen it is not given", () => {
    const source = `
      record R {
        id: Id
        n: Int
      }
      view V(R) {
        allow anyone
        id
        n
      }
      shared rs: List[R] = []
      flow all(rs) as V limit 5
      component Listing(title: Text) {
        for o in all key o.id { text "{title}" }
      }
      screen Page sees V {
        local o = "the title"
        Listing(title: o)
      }
      effect add(n: Int) {
        allow anyone
        let id = Id.new()
        rs[id] <- R { id: id, n: n }
      }
    `;
    const w = new World(load(source));
    w.session("anna");
    w.call("add", "anna", [vint(1)]);
    const ui = JSON.stringify(field(w.snapshot("anna", true), "ui"), (_, v) => (typeof v === "bigint" ? String(v) : v));
    expect(ui).toContain("o'");
    expect(() => load(`shared n = 0\ncomponent Show() {\n text "{secret_local}"\n}\nscreen Page {\n local secret_local = 1\n Show()\n}`)).toThrow(/component Show reads secret_local, which it is not given/);
  });

  test("a button says a text like any other", () => {
    const w = new World(load(`shared total = 7\neffect pay() {\n allow anyone\n total <- 0\n}\nscreen Page {\n button "Pay {total}" -> pay()\n}`));
    w.session("anna");
    const ui = JSON.stringify(field(w.snapshot("anna", true), "ui"), (_, v) => (typeof v === "bigint" ? String(v) : v));
    expect(ui).toContain('"total"');
  });
});

describe("money is in one currency", () => {
  test("a currency is on its amount's line, and a word on the next line is what follows", () => {
    // `let one = 1` and then `one` on its own line was read as 1 ONE, an amount, and the effect gave nothing.
    const world = new World(load(`effect f() -> Int {\n  allow anyone\n  let one = 1\n  one\n}\n`));
    expect(world.call("f", "anna", []).result).toEqual(vint(1));
    expect(show(new World(load(`shared price = 5 eur\n`)).read("price")!)).toBe("EUR 0.05");
  });

  test("a kind in angle brackets, as TypeScript writes it, says it takes brackets", () => {
    // An agent wrote `List<Slot>` and was told only that an `=` was expected.
    expect(wrong(`record Slot {\n  id: Id\n}\nshared slots: List<Slot> = []\n`)).toContain("4:19: a kind takes what it holds in brackets, not in < >");
    try {
      load(`effect f(xs: List<Int>) {\n  allow anyone\n}\n`);
    } catch (err) {
      expect((err as { help?: string }).help).toBe("List[Int]");
    }
    // Each is read past, so all are said at once, each with the fix the agents of the measure mended by hand.
    const source = `record Slot {\n  id: Id\n  tags: List<Text>\n}\nshared slots: List<Slot> = []\nshared n: Option<List<Int>> = none\n`;
    const all = diagnosticsOf(mistake(() => load(source)), "app.sky", source)!;
    expect(all.map((one) => `${one.line}:${one.col} ${one.help}`)).toEqual(["3:13 List[Text]", "5:19 List[Slot]", "6:17 Option[List[Int]]", "6:22 List[Int]"]);
    let text = source;
    for (const one of [...all].reverse()) text = applyEdits(text, one.fix!.edits).text;
    expect(text).toContain("tags: List[Text]");
    expect(text).toContain("shared n: Option[List[Int]] = none");
    expect(() => load(text)).not.toThrow();
  });

  const wrong = (src: string) => {
    try {
      load(src);
      return "";
    } catch (err) {
      return String(err);
    }
  };
  test("Money names its currency, two currencies do not meet, and a field named like a money field is not money", () => {
    expect(wrong(`effect pay(m: Money) {\n allow anyone\n}\nscreen Page { text "x" }`)).toContain("Money names its currency");
    expect(wrong(`effect pay(m: Money[euro]) {\n allow anyone\n}\nscreen Page { text "x" }`)).toContain("euro is not a currency");
    expect(wrong(`shared total = 0 eur\neffect e() {\n allow anyone\n total <- 5 usd\n}\nscreen Page { text "x" }`)).not.toBe("");
    expect(wrong(`record S {\n id: Id\n total: Int\n}\nrecord B {\n id: Id\n total: Money[eur]\n}\nshared half = 0\nshared ss: List[S] = []\neffect e(id: Id) {\n allow anyone\n if ss[id] is some(s) {\n half <- s.total / 2\n }\n}\nscreen Page { text "x" }`)).toBe("");
  });
});

describe("what agents of the measure wrote, said so they mend it at once", () => {
  const said = (src: string) => mistakesOf(() => load(src)).map((one) => `${one.span.line}: ${one.reason} | ${one.help ?? ""}`);

  test("a block after expect reject", () => {
    const src = `shared n = 0\neffect add(k: Int) {\n  allow anyone\n  if k < 1 {\n    reject "too few"\n  }\n  n <- n + k\n}\ntest "few" {\n  expect reject "too few" {\n    add(0)\n  }\n}\n`;
    expect(said(src)).toEqual(['10: expect reject "too few" says how the call on the line before it ended, and takes no block | call it on its own line, then expect reject "too few" on the next']);
  });

  test("a let in a pure", () => {
    expect(said(`pure twice(n: Int) -> Int {\n  let t = n * 2\n  t\n}\n`)[0]).toStartWith("2: a let is a line of an effect or a test, and a pure or a hole of a view is one expression |");
  });

  test("a row read by an Id that may be missing", () => {
    const src = `record Note {\n  id: Id\n  body: Text\n}\nshared notes: List[Note] = []\neffect see(ids: List[Id]) -> Text locks notes {\n  allow anyone\n  if notes[ids[0]] is some(found) {\n    found.body\n  } else {\n    ""\n  }\n}\n`;
    expect(said(src)).toEqual(["8: notes is read by the id of a row, an Id, and this is Option[Id] | it may be missing: name it first, if ids[0] is some(id) { ... rows[id] ... }"]);
  });
});
