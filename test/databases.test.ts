// Connections to databases (docs/design/databases.md): a query names the kind of its rows, every row is checked
// against it, and a call that waits for a database is run again once the rows are there.
import { afterAll, describe, expect, test } from "bun:test";
import { load, World } from "../src/runtime/world.ts";
import { show, vint, vtext, type Value } from "../src/value/value.ts";

const program = (body: string) => `record Product {\n  id: Int\n  name: Text\n  price: Money[eur]\n  note: Option[Text]\n}\n${body}\nscreen Page { text "shop" }\n`;

async function settle(world: World, effect: string, as: string, args: Value[] = []) {
  const first = world.call(effect, as, args);
  return first.ok ? first : ((first as { until?: Promise<typeof first> }).until ? await (first as { until: Promise<typeof first> }).until : first);
}

describe("a query names the kind of its rows", () => {
  const memory = program(`secret shop = connect("memory://shop")\neffect add(shop: secret, id: Int, name: Text, cents: Money[eur]) {\n  allow anyone\n  shop.query("insert into products (id, name, price, note) values ($1, $2, $3, $4)", id, name, cents, none)\n}\neffect wrong(shop: secret, id: Int, cents: Int) {\n  allow anyone\n  shop.query("insert into products (id, name, price, note) values ($1, $2, $3, $4)", id, "x", cents, none)\n}\neffect find(shop: secret, id: Int) -> Option[Product] {\n  allow anyone\n  shop.one[Product]("select id, name, price, note from products where id = $1", id)\n}\neffect all(shop: secret) -> List[Product] {\n  allow anyone\n  shop.query[Product]("select id, name, price, note from products")\n}`);

  test("rows of the memory stand-in are read as the record, and one gives one row or none", () => {
    const world = new World(load(memory));
    world.call("add", "anna", [vint(1n), vtext("tea"), { t: "money", cents: 250n, cur: "EUR" }]);
    const found = world.call("find", "anna", [vint(1n)]);
    expect(found.ok && show(found.result)).toContain("tea");
    const missing = world.call("find", "anna", [vint(9n)]);
    expect(missing.ok && missing.result).toEqual({ t: "none" });
  });

  test("a row that is not what its record says fails the call, and says why", () => {
    const world = new World(load(memory));
    world.call("wrong", "anna", [vint(1n), vint(250n)]);
    expect(world.call("find", "anna", [vint(1n)])).toEqual({ ok: false, failure: "unavailable" });
    expect(world.logs.at(-1)).toContain("price of row 1 of a query of shop is a int, where Money is asked for");
  });

  test("a query of PostgreSQL names its kind, reads, and is a literal", () => {
    const pg = (body: string) => program(`secret shop = postgres(env("SHOP_URL"))\neffect find(shop: secret, id: Int) -> List[Product] {\n  allow anyone\n  ${body}\n}`);
    expect(() => load(pg(`shop.query[Product]("select id, name, price, note from products where id = $1", id)`))).not.toThrow();
    expect(() => load(pg(`shop.query("select 1")`))).toThrow(/names the kind of its rows/);
    expect(() => load(pg(`shop.query[Product]("delete from products")`))).toThrow(/a query reads: it is a select/);
    expect(() => load(program(`secret shop = postgres("postgres://me:pw@db/shop")\neffect f() {\n  allow anyone\n}`))).toThrow(/address is read from the environment/);
    expect(() => load(program(`record Bad {\n  xs: List[Int]\n}\nsecret shop = postgres(env("U"))\neffect f(shop: secret) -> List[Bad] {\n  allow anyone\n  shop.query[Bad]("select xs from t")\n}`))).toThrow(/xs of Bad cannot be a column of a row/);
  });
});

// A driver that answers later, as a database does, and counts what it is asked.
function laterDriver(tables: Record<string, Record<string, unknown>[]>, fail = false) {
  const asked: string[] = [];
  return {
    asked,
    driver: {
      read(sql: string, params: Value[]) {
        asked.push(sql);
        return new Promise<Record<string, unknown>[]>((resolve, reject) =>
          setTimeout(() => {
            if (fail) return reject(new Error("connection refused"));
            const table = /from (\w+)/.exec(sql)?.[1] ?? "";
            const id = params[0]?.t === "int" ? Number(params[0].n) : null;
            resolve((tables[table] ?? []).filter((row) => id === null || row.id === id));
          }, 5),
        );
      },
    },
  };
}

describe("a call that waits for a database", () => {
  const source = program(`record Stock {\n  id: Int\n  left: Int\n}\nsecret shop = postgres(env("SHOP_URL"))\nshared seen = 0\neffect find(shop: secret, id: Int) -> Option[Product] {\n  allow anyone\n  shop.one[Product]("select id, name, price_cents as price, note from products where id = $1", id)\n}\neffect two(shop: secret, id: Int) -> Int {\n  allow anyone\n  let product = shop.one[Product]("select id, name, price_cents as price, note from products where id = $1", id)\n  let stock = shop.one[Stock]("select id, left from stock where id = $1", id)\n  if stock is some(s) { s.left } else { 0 }\n}\neffect note(shop: secret, id: Int) {\n  allow anyone\n  let found = shop.query[Product]("select id, name, price_cents as price, note from products where id = $1", id)\n  after 0.ms record_seen(count(found) { p in p.id > 0 })\n}\neffect record_seen(n: Int) {\n  allow caller == clock\n  seen <- seen + n\n}`);
  const tables = { products: [{ id: 1, name: "tea", price: 250n, note: null }], stock: [{ id: 1, left: 7 }] };

  test("is answered once its rows are there, read as the record", async () => {
    const world = new World(load(source));
    const { driver, asked } = laterDriver(tables);
    world.useDriver("shop", driver);
    const first = world.call("find", "anna", [vint(1n)]);
    expect(first.ok).toBe(false);
    const final = await world.callAndWait("find", "anna", [vint(1n)]);
    expect(final.ok && show(final.result)).toContain("tea");
    expect(asked.length).toBe(2);
  });

  test("with two queries, each is read once, and the call runs again after each", async () => {
    const world = new World(load(source));
    const { driver, asked } = laterDriver(tables);
    world.useDriver("shop", driver);
    const final = await world.callAndWait("two", "anna", [vint(1n)]);
    expect(final.ok && final.result).toEqual(vint(7n));
    expect(asked.length).toBe(2);
  });

  test("what it schedules commits when it ends, and a write follows in another effect", async () => {
    const world = new World(load(source));
    world.useDriver("shop", laterDriver(tables).driver);
    const final = await world.callAndWait("note", "anna", [vint(1n)]);
    expect(final.ok).toBe(true);
    world.advance(1);
    expect(world.read("seen")).toEqual(vint(1n));
  });

  test("a database that cannot be reached fails the call and says so", async () => {
    const world = new World(load(source));
    world.useDriver("shop", laterDriver(tables, true).driver);
    expect(await world.callAndWait("find", "anna", [vint(1n)])).toEqual({ ok: false, failure: "unavailable" });
    expect(world.logs.at(-1)).toContain("shop: connection refused");
  });

  test("a job of the clock that waits for a database stays until it ends, and runs once", async () => {
    const clocked = source.replace("effect find(shop: secret, id: Int) -> Option[Product] {\n  allow anyone", "effect find(shop: secret, id: Int) -> Option[Product] {\n  allow anyone") + "\neffect later() {\n  allow anyone\n  after 0.ms note(1)\n}\n";
    const world = new World(load(clocked));
    const { driver, asked } = laterDriver(tables);
    world.useDriver("shop", driver);
    world.call("later", "anna", []);
    world.advance(1);
    world.advance(1);
    expect(world.pending.length).toBe(1);
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(world.pending.length).toBe(1);
    world.advance(1);
    expect(world.read("seen")).toEqual(vint(1n));
    expect(asked.length).toBe(1);
  });

  test("an effect does not call one that waits, and neither does a message with a key or a gate", () => {
    const calling = source + `\neffect outer(id: Int) {\n  allow anyone\n  find(id)\n}\n`;
    expect(() => load(calling)).toThrow(/find waits for a database, and an effect does not call it/);
  });
});

// Against a real PostgreSQL, when SKELPY_TEST_POSTGRES names one: CI starts one beside the Linux tests.
const url = process.env.SKELPY_TEST_POSTGRES;
describe.skipIf(!url)("PostgreSQL", () => {
  const { postgresDriver } = require("../src/db/postgres.ts") as typeof import("../src/db/postgres.ts");
  const admin = url ? new Bun.SQL(url) : null;
  const schema = `skelpy_test_${process.pid}`;
  afterAll(async () => {
    await admin?.unsafe(`drop schema if exists ${schema} cascade`);
    await admin?.close();
  });
  const source = `enum Size { Small, Large }\nrecord Item {\n  id: Id\n  name: Text\n  price: Money[eur]\n  size: Size\n  added: Time\n  note: Option[Text]\n  stock: Int\n}\nsecret shop = postgres(env("SKELPY_TEST_POSTGRES"))\neffect all(shop: secret) -> List[Item] {\n  allow anyone\n  shop.query[Item]("select id, name, price_cents as price, size, added, note, stock from ${schema}.items order by name")\n}\neffect one_of(shop: secret, id: Id) -> Option[Item] {\n  allow anyone\n  shop.one[Item]("select id, name, price_cents as price, size, added, note, stock from ${schema}.items where id = $1", id)\n}\neffect many(shop: secret) -> List[Item] {\n  allow anyone\n  shop.query[Item]("select gen_random_uuid() as id, 'x' as name, 1::bigint as price, 'Small' as size, now() as added, null as note, n as stock from generate_series(1, 1001) as n")\n}\nscreen Page { text "shop" }\n`;
  const world = () => {
    const made = new World(load(source));
    made.useDriver("shop", postgresDriver(url!, { statementMs: 1000 }));
    return made;
  };

  test("rows of every column kind come back as the record, and one finds by an Id", async () => {
    await admin!.unsafe(`create schema if not exists ${schema}`);
    await admin!.unsafe(`create table ${schema}.items (id uuid primary key, name text not null, price_cents bigint not null, size text not null, added timestamptz not null, note text, stock int not null)`);
    await admin!.unsafe(`insert into ${schema}.items values ('00000000-0000-0000-0000-000000000001', 'tea', 250, 'Small', '2026-12-06T10:00:00Z', null, 7), ('00000000-0000-0000-0000-000000000002', 'coffee', 9223372036854775807, 'Large', '2026-12-06T11:00:00Z', 'hot', 0)`);
    const w = world();
    const all = await w.callAndWait("all", "anna");
    expect(all.ok).toBe(true);
    const rows = all.ok && all.result.t === "list" ? all.result.xs : [];
    expect(rows.map((row) => show(row))).toEqual([
      expect.stringContaining("coffee"),
      expect.stringContaining("tea"),
    ]);
    const coffee = rows[0]!;
    expect(coffee.t === "rec" && coffee.f.find(([k]) => k === "price")?.[1]).toEqual({ t: "money", cents: 9223372036854775807n, cur: "EUR" });
    expect(coffee.t === "rec" && coffee.f.find(([k]) => k === "added")?.[1]).toEqual(vint(BigInt(Date.parse("2026-12-06T11:00:00Z"))));
    expect(coffee.t === "rec" && coffee.f.find(([k]) => k === "size")?.[1]).toEqual({ t: "tag", name: "Large" });
    const id: Value = { t: "id", b: new Uint8Array([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]) };
    const one = await w.callAndWait("one_of", "anna", [id]);
    expect(one.ok && show(one.result)).toContain("tea");
    await w.closeDatabases();
  });

  test("a query that gives more than a thousand rows is refused", async () => {
    const w = world();
    expect(await w.callAndWait("many", "anna")).toEqual({ ok: false, failure: "unavailable" });
    expect(w.logs.at(-1)).toContain("a query gave more than 1000 rows");
    await w.closeDatabases();
  });

  test("calls that wait at once are all answered, from a pool of connections", async () => {
    const w = world();
    const started = performance.now();
    const outcomes = await Promise.all(Array.from({ length: 50 }, () => w.callAndWait("all", "anna")));
    expect(outcomes.every((outcome) => outcome.ok)).toBe(true);
    expect(performance.now() - started).toBeLessThan(5000);
    await w.closeDatabases();
  });
});
