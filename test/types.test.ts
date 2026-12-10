import { describe, expect, test } from "bun:test";
import { CompileError } from "../src/errors/errors.ts";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { vint } from "../src/value/value.ts";

// A program with an Item record, a collection of them, and a screen, to which a test adds what it checks.
const head = `
  enum State { Open Done }
  enum Other { Left Right }
  record Item {
    id: Id
    label: Text
    n: Int
    price: Money[eur]
    state: State
  }
  view Card(Item) { allow anyone, id, label, n }
  shared items = []
  shared count = 0
  shared total = 0 eur
  flow cards(items) as Card limit 5
  screen Page sees Card { text "{count}" }
`;
const item = `Item { id: caller, label: "a", n: 1, price: 1 eur, state: Open }`;
const effect = (body: string) => `${head}\n effect f() {\n allow anyone\n ${body}\n }`;

function refuses(source: string, message: RegExp) {
  let error: unknown;
  try {
    load(source);
  } catch (e) {
    error = e;
  }
  expect(error).toBeInstanceOf(CompileError);
  expect((error as CompileError).message).toMatch(message);
}

describe("kinds are checked before a program runs", () => {
  test("a value is written as the kind of what it goes into", () => {
    refuses(effect(`count <- "a"`), /count is Int, found Text/);
    refuses(effect(`total <- 3`), /total is Money\[eur\], found Int/);
    refuses(effect(`items[caller] <- ${item}\n items[caller].n <- "x"`), /items\[\.\.\.\]\.n is Int, found Text/);
    expect(() => load(effect(`count <- count + 1\n total <- total + 2 eur`))).not.toThrow();
  });

  test("a record is written with its fields, each of its kind", () => {
    refuses(effect(`items[caller] <- Item { id: caller, label: "a" }`), /Item needs n, price, state/);
    refuses(effect(`items[caller] <- Item { id: caller, label: 3, n: 1, price: 1 eur, state: Open }`), /label of Item is Text, found Int/);
    refuses(effect(`items[caller] <- Item { id: caller, label: "a", n: 1, price: 1 eur, state: Open, zz: 1 }`), /Item has no field zz/);
    refuses(effect(`items[caller] <- Item { id: caller, label: "a", n: 1, price: 1 usd, state: Open }`), /price of Item is Money\[eur\], found Money\[usd\]/);
    refuses(effect(`items[caller] <- Item { id: caller, label: "a", n: 1, price: 1 eur, state: Left }`), /state of Item is State, found Other/);
    refuses(effect(`items[caller] <- Item { id: caller, id: caller, label: "a", n: 1, price: 1 eur, state: Open }`), /id is given twice/);
    expect(() => load(effect(`items[caller] <- ${item}`))).not.toThrow();
  });

  test("a field that the record does not have is refused", () => {
    refuses(effect(`items[caller] <- ${item}\n let x = items[caller].nope`), /Item has no field nope/);
    refuses(effect(`count <- count.n`), /Int has no field n/);
  });

  test("operators ask for the kinds they work on", () => {
    refuses(effect(`count <- count + "a"`), /cannot \+ Int and Text/);
    refuses(effect(`total <- total + 1`), /cannot \+ Money\[eur\] and Int/);
    refuses(effect(`total <- total + 1 usd`), /cannot add Money\[eur\] and Money\[usd\]/);
    refuses(effect(`if count == "a" { count <- 1 }`), /cannot compare Int with Text/);
    refuses(effect(`if count { count <- 1 }`), /a condition is a Bool, found Int/);
    refuses(effect(`if count and true { count <- 1 }`), /and wants a Bool, found Int/);
    refuses(effect(`if "a" < "b" { count <- 1 }`), /cannot order Text and Text/);
    refuses(effect(`items[caller] <- ${item}\n let held = items[caller]\n count <- held + 1`), /Option\[Item\] may be missing: test it with `is some` first/);
    refuses(effect(`items[caller] <- ${item}\n let held = items[caller]\n if held == held { count <- 1 }`), /an Option is tested with `is some` or `is none`/);
    refuses(effect(`let x = count[caller]`), /Int is not indexed/);
    refuses(effect(`let x = fold(count, 0) { acc, n in acc }`), /expected a List, found Int/);
    refuses(effect(`let x = append([1], "a")`), /a list of Int cannot take Text/);
    refuses(effect(`let x = "a" eur`), /a money suffix follows an Int, found Text/);
    refuses(effect(`count <- -"a"`), /a minus wants an Int or an amount, found Text/);
    refuses(effect(`let x = not 3`), /not wants a Bool, found Int/);
    expect(() => load(effect(`if total < 5 eur and count > 1 { count <- 1 }`))).not.toThrow();
  });

  test("a row that may be missing, and its field, are Options", () => {
    const row = `items[caller] <- ${item}\n`;
    refuses(effect(`${row} count <- items[caller].n + 1`), /Option\[Int\] may be missing/);
    refuses(effect(`${row} items[caller].n <- items[caller].n + 1`), /Option\[Int\] may be missing/);
    refuses(effect(`${row} if items[caller].label == "a" { count <- 1 }`), /an Option is tested with `is some`/);
    refuses(`${head}\n effect g() { allow items[caller].n == 1\n count <- 1 }`, /an Option is tested with `is some`/);
    expect(() => load(effect(`${row} if items[caller] is some(held) { items[caller].n <- held.n + 1 }`))).not.toThrow();
    expect(() => load(`${head}\n effect g() { allow items[caller] is some(held) and held.n == 1\n count <- 1 }`)).not.toThrow();
    // A test says what it expects, and a row that is not there fails the line.
    expect(() => load(`${head}\n test "t" { session a\n expect items[a].n == 1\n expect items[a].state is Open }`)).not.toThrow();
  });

  test("a tag belongs to its enum", () => {
    refuses(effect(`items[caller] <- ${item}\n if items[caller].state is Left { count <- 1 }`), /Left is a tag of Other, and this is State/);
    refuses(effect(`if count is Open { count <- 1 }`), /Int is not a tag/);
    refuses(effect(`if count is some(x) { count <- 1 }`), /`is some` asks of an Option, found Int/);
    refuses(effect(`if Open == Left { count <- 1 }`), /cannot compare State with Other/);
    expect(() => load(effect(`items[caller] <- ${item}\n if items[caller].state is Open { count <- 1 }`))).not.toThrow();
  });

  test("a call has the arguments its effect takes", () => {
    const callee = (call: string) => `${head}\n effect g(a: Int, who: Id) { allow anyone\n count <- a }\n effect f() { allow anyone\n ${call} }`;
    refuses(callee(`g(1)`), /g takes 2 arguments, found 1/);
    refuses(callee(`g("x", caller)`), /a of g is Int, found Text/);
    refuses(callee(`g(1, 2)`), /who of g is Id, found Int/);
    refuses(callee(`ghost(1)`), /unknown effect ghost/);
    refuses(callee(`after 1.s g("x", caller)`), /a of g is Int, found Text/);
    refuses(callee(`after 1.s g(1, caller) key caller else g(1)`), /g takes 2 arguments, found 1/);
    expect(() => load(callee(`g(1, caller)`))).not.toThrow();
  });

  test("a pure takes and returns what it says", () => {
    const pure = (call: string, body = "a + 1") => `${head}\n pure inc(a: Int) -> Int { ${body} }\n effect f() { allow anyone\n count <- ${call} }`;
    refuses(pure(`inc("x")`), /a of inc is Int, found Text/);
    refuses(pure(`inc(1, 2)`), /inc takes 1 argument, found 2/);
    refuses(pure(`inc(1)`, `"text"`), /inc returns Int, found Text/);
    refuses(pure(`nope(1)`), /unknown pure nope/);
    expect(() => load(pure(`inc(1)`))).not.toThrow();
  });

  test("a name is declared, and a type is a known one", () => {
    refuses(effect(`count <- ghost`), /unknown name ghost/);
    refuses(`record Bad { id: Id, x: Strng }\n shared bad = []\n screen Page { text "x" }`, /unknown type Strng/);
    refuses(`${head}\n effect g(a: Strng) { allow anyone\n count <- 1 }`, /unknown type Strng/);
  });

  test("a list and an if hold one kind", () => {
    refuses(effect(`let xs = [1, "a"]`), /a list holds Int, found Text/);
    refuses(effect(`let x = if count > 1 { 1 } else { "a" }`), /the branches of an if are Int and Text/);
    refuses(effect(`let x = fold([1, 2], 0) { acc, n in "a" }`), /a fold starts from Int and goes on with Text/);
    expect(() => load(effect(`let x = fold([1, 2], 0) { acc, n in acc + n }`))).not.toThrow();
  });

  test("two kinds of row do not go into one collection", () => {
    refuses(`${head}\n record Other2 { id: Id }\n effect f() { allow anyone\n items[caller] <- ${item}\n items[caller] <- Other2 { id: caller } }`, /items holds Item and Other2/);
  });

  test("a screen is checked too", () => {
    const screen = (ui: string, extra = "") => `${head.replace(/screen Page[^\n]*\n$/, "")}\n effect g(a: Int) { allow anyone\n count <- a }\n ${extra}\n screen Home sees Card {\n local mine = 1\n ${ui}\n }`;
    refuses(screen(`button "x" -> g("a")`), /a of g is Int, found Text/);
    refuses(screen(`button "x" -> mine = "a"`), /mine is Int, found Text/);
    refuses(screen(`if mine { text "x" }`), /a condition is a Bool, found Int/);
    refuses(screen(`for c in cards key c.id { text "{c.nope}" }`), /Item has no field nope/);
    refuses(screen(`button "x" -> go Detail("a")`, `screen Detail(n: Int) { text "{n}" }`), /n of Detail is Int, found Text/);
    expect(() => load(screen(`for c in cards key c.id { button "x" -> g(c.n) }`))).not.toThrow();
  });

  test("what the program does not say stays open, and is not refused", () => {
    // Nothing says what a `things` row is, so anything may be written and read.
    const open = `shared things = []\n effect f() { allow anyone\n things[caller] <- 5\n let x = things[caller].anything\n }\n screen Page { text "x" }`;
    expect(() => load(open)).not.toThrow();
    expect(() => load(`secret db = connect("memory://x")\n effect f() { allow anyone\n let r = db.query("select 1")\n let n = r.rows + 1 }\n screen Page { text "x" }`)).not.toThrow();
  });
});

describe("what an effect gives, what a message is, and what a migration makes", () => {
  test("an effect says what it gives, and a call has that kind", () => {
    const made = (decl: string, body: string, use = "") => `${head}\n effect make() ${decl} {\n allow anyone\n ${body}\n }\n effect f() {\n allow anyone\n ${use}\n }`;
    refuses(made("-> Id", `let word = "text"\n word`), /make returns Id, found Text/);
    refuses(made("-> Id", `count <- 1`), /make returns Id and gives no result/);
    refuses(made("-> Id", `let id = Id.new()\n id`, `let got = make()\n count <- got`), /count is Int, found Id/);
    refuses(made("-> Strng", `count <- 1`), /unknown type Strng/);
    expect(() => load(made("-> Id", `let id = Id.new()\n id`, `let got = make()\n let again = got`))).not.toThrow();
    expect(() => load(made("", `let id = Id.new()\n id`))).not.toThrow();
    // A result in one branch is a result.
    expect(() => load(made("-> Int", `if count > 1 {\n count\n }`))).not.toThrow();
  });

  test("a message is a row with the fields it lists", () => {
    const sending = (take: string, send: string, extra = "") => `${head}\n message Credit(Item) { allow anyone\n id\n label }\n effect take(c: ${take}) { allow caller == clock\n count <- 1 }\n effect f() {\n allow anyone\n ${extra}\n ${send}\n }`;
    const good = `after 0.ms take(Credit(items[caller])) key "k" else take(Credit(items[caller]))`;
    expect(() => load(sending("Credit", good, `items[caller] <- ${item}`))).not.toThrow();
    refuses(sending("Text", good, `items[caller] <- ${item}`), /c of take is Text, found Credit/);
    refuses(sending("Credit", `after 0.ms take(Credit(count)) key "k" else take(Credit(count))`), /message Credit is made from Item, found Int/);
    refuses(sending("Credit", `let m = Credit(items[caller])\n let x = m.n`), /Credit has no field n/);
    expect(() => load(sending("Credit", `let m = Credit(items[caller])\n let x = m.label`, `items[caller] <- ${item}`))).not.toThrow();
  });

  test("stop, forget, and go are checked like a call", () => {
    const line = (stmt: string, extra = "") => `${head}\n effect g(a: Int) { allow anyone\n count <- a }\n ${extra}\n effect f() { allow anyone\n ${stmt} }`;
    refuses(line(`stop g("x")`), /a of g is Int, found Text/);
    refuses(line(`forget count`), /forget names a person by Id, found Int/);
    refuses(line(`tell go Detail("x")`, `screen Detail(n: Int) { text "{n}" }`), /n of Detail is Int, found Text/);
    expect(() => load(line(`stop g(1)\n forget caller\n tell go Detail(1)`, `screen Detail(n: Int) { text "{n}" }`))).not.toThrow();
  });

  test("the last step of a migration makes the record as it is", () => {
    const box = (body: string) => `record Box { id: Id, n: Int }\n migrate Box 1 -> 2 { ${body} }\n shared boxes = []\n screen Page { text "x" }`;
    expect(() => load(box(`Box { id: id, n: old + 1 }`))).not.toThrow();
    refuses(box(`Box { id: id, n: "x" }`), /n of Box is Int, found Text/);
    refuses(box(`Box { id: id }`), /Box needs n/);
    refuses(box(`5`), /a migration of Box makes Box, found Int/);
    // A step that is not the last makes a shape the program no longer has, so it is not held to the record.
    expect(() => load(`record Box { id: Id, n: Int }\n migrate Box 1 -> 2 { Box { id: id } }\n migrate Box 2 -> 3 { Box { id: id, n: 0 } }\n screen Page { text "x" }`)).not.toThrow();
  });
});

describe("a name bound by `is some` is there where the row is", () => {
  const source = `
    record Order { id: Id, owner: Id, total: Money[eur] }
    shared orders = []
    effect make() {
      allow anyone
      let id = Id.new()
      orders[id] <- Order { id: id, owner: caller, total: 5 eur }
      id
    }
    effect pay(id: Id) {
      allow orders[id] is some(held) and held.owner == caller
      orders[id].total <- 0 eur
    }
    effect pick(id: Id) {
      allow anyone
      let big = if orders[id] is some(line) { line.total } else { 0 eur }
      orders[id].total <- big
    }
    effect twice(id: Id) {
      allow anyone
      if orders[id] is some(line) and line.total > 1 eur {
        orders[id].total <- line.total + line.total
      }
    }
    screen Page { text "x" }
  `;

  test("an allow that names the row is false, not a failure, when there is no row", () => {
    const world = new World(load(source));
    const made = world.call("make", "anna");
    if (!made.ok) throw new Error("make failed");
    const gone = world.call("make", "luigi");
    if (!gone.ok) throw new Error("make failed");
    expect(world.call("pay", "anna", [made.result]).ok).toBe(true);
    const other = world.call("pay", "luigi", [made.result]);
    expect(other.ok).toBe(false);
    expect(!other.ok && other.failure).toBe("forbidden");
    const nothing = world.call("pay", "anna", [{ t: "id", b: new Uint8Array(16).fill(9) }]);
    expect(!nothing.ok && nothing.failure).toBe("forbidden");
  });

  test("an if expression and an if statement see the name, and the right side of an and is not read first", () => {
    const world = new World(load(source));
    const made = world.call("make", "anna");
    if (!made.ok) throw new Error("make failed");
    expect(world.call("twice", "anna", [made.result]).ok).toBe(true);
    expect(world.call("pick", "anna", [made.result]).ok).toBe(true);
    // No row: the and stops at the left side and does not read `row`, so nothing fails.
    expect(world.call("twice", "anna", [{ t: "id", b: new Uint8Array(16).fill(7) }]).ok).toBe(true);
  });

  test("money is ordered inside one currency", () => {
    const world = new World(load(`
      shared price = 5 eur
      shared flag = 0
      effect f() {
        allow anyone
        if price > 3 eur { flag <- 1 }
        if price < 3 eur { flag <- 2 }
      }
      screen Page { text "x" }
    `));
    expect(world.call("f", "anna").ok).toBe(true);
    expect(world.read("flag")).toEqual(vint(1));
  });
});

describe("what a program says about what it holds", () => {
  const typed = `
    record Item { id: Id, label: Text, n: Int }
    shared items: List[Item] = []
    shared count: Int = 0
    screen Page { text "{count}" }
  `;

  test("a collection that says its rows is held to them, though nothing writes into it", () => {
    refuses(`${typed}\n effect f() {\n allow anyone\n if items[caller] is some(held) { count <- held.lable }\n }`, /Item has no field lable/);
    refuses(`${typed}\n effect f() {\n allow anyone\n if items[caller] is some(held) { count <- held.label }\n }`, /count is Int, found Text/);
    expect(() => load(`${typed}\n effect f() {\n allow anyone\n if items[caller] is some(held) { count <- held.n }\n }`)).not.toThrow();
  });

  test("a write of another kind of row is refused against what the collection says", () => {
    refuses(`record Other { id: Id }\n${typed}\n effect f() {\n allow anyone\n items[caller] <- Other { id: caller }\n }`, /items holds Item and Other/);
  });

  test("the first value is of the kind that was said", () => {
    refuses(`shared name: Text = 0\n screen Page { text "x" }`, /name is Text, found Int/);
    refuses(`record Item { id: Id }\n shared items: List[Missing] = []\n screen Page { text "x" }`, /unknown type Missing/);
  });

  test("a test is given the history and the presence it asks of", () => {
    const base = `shared count = 0\n effect bump() {\n allow anyone\n count <- count + 1\n }\n screen Page { text "{count}" }\n`;
    expect(() => load(`${base} test "ok" {\n session anna\n bump() as anna\n expect history.last.name == bump\n expect history.last.who == anna\n expect not history.empty\n expect presence.count == 1\n }`)).not.toThrow();
    refuses(`${base} test "t" { expect history.last.nam == bump }`, /HistoryLast has no field nam/);
    refuses(`${base} test "t" { expect presence.cnt == 1 }`, /Presence has no field cnt/);
    refuses(`${base} test "t" { expect history.empty == 1 }`, /./);
  });
});

describe("a migration is read as far as the program says", () => {
  const order = `record Order { id: Id, owner: Id, total: Money[eur] }\nshared orders: List[Order] = []\nscreen Page { text "x" }\n`;
  const first = `migrate Order 1 -> 2 { Order { id: id, owner: owner, cents: total_cents, n: 1 } }\n`;

  test("a step reads what the step before it wrote", () => {
    expect(() => load(`${order}${first}migrate Order 2 -> 3 { Order { id: id, owner: owner, total: cents eur } }`)).not.toThrow();
    refuses(`${order}${first}migrate Order 2 -> 3 { Order { id: id, owner: owner, total: cnts eur } }`, /unknown name cnts/);
    refuses(`${order}${first}migrate Order 2 -> 3 { Order { id: id, owner: owner, total: (n + "a") eur } }`, /./);
  });

  test("the first step has nothing before it, so what it reads is open", () => {
    expect(() => load(`${order}migrate Order 1 -> 2 { Order { id: id, owner: owner, total: anything eur } }`)).not.toThrow();
  });

  test("a step that is not the last is not held to the record, and its own expressions are checked", () => {
    expect(() => load(`${order}${first}migrate Order 2 -> 3 { Order { id: id, owner: owner, total: cents eur } }`)).not.toThrow();
    refuses(`${order}migrate Order 1 -> 2 { Order { id: id, owner: owner, n: 1 + "a" } }\nmigrate Order 2 -> 3 { Order { id: id, owner: owner, total: 1 eur } }`, /\+/);
    refuses(`${order}migrate Order 1 -> 2 { Order { id: id, owner: owner, n: 1 } }\nmigrate Order 2 -> 3 { Order { id: id, owner: owner, total: n } }`, /total of Order is Money\[eur\], found Int/);
  });
});

describe("what the windows put in presence", () => {
  const screen = (body: string) => `screen Page {\n presence cursor = 0\n local mine = 0\n ${body}\n}`;

  test("presence has the count, and for each thing a window puts there, a list of what the others put", () => {
    expect(() => load(screen(`for item in presence.cursor { text "{item + 1}" }\n text "{presence.count}"`))).not.toThrow();
  });

  test("a name that is not there, and a kind that does not fit, are refused", () => {
    refuses(screen(`for item in presence.cursr { text "x" }`), /presence of Page has no field cursr/);
    refuses(screen(`for item in presence.cursor { text "{item + \\"a\\"}" }`), /\+/);
    refuses(screen(`text "{presence.cursor + 1}"`), /\+|List/);
  });
});
