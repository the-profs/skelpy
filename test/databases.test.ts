// Connections to databases (docs/design/databases.md): a query names the kind of its rows, every row is checked
// against it, and a call that waits for a database is run again once the rows are there.
import { afterAll, describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load, writeMoved } from "./helpers.ts";
import { field, show, vint, vtext, type Value } from "../src/value/value.ts";
import { WriteError, type Row } from "../src/db/driver.ts";

const program = (body: string) => `record Product {\n  id: Int\n  name: Text\n  price: Money[eur]\n  note: Option[Text]\n}\n${body}\nscreen Page { text "shop" }\n`;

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
function laterDriver(tables: Record<string, Row[]>, fail = false) {
  const asked: string[] = [];
  return {
    asked,
    driver: {
      read(sql: string, params: Value[]) {
        asked.push(sql);
        return new Promise<Row[]>((resolve, reject) =>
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

  test("an address whose mode of TLS is none of the six fails the call and says why", async () => {
    process.env.SKELPY_BOGUS_TLS = "postgres://me:pw@127.0.0.1:1/shop?sslmode=bogus";
    try {
      const world = new World(load(source.replace(/secret shop = [^\n]*/, 'secret shop = postgres(env("SKELPY_BOGUS_TLS"))')));
      expect(await world.callAndWait("find", "anna", [vint(1n)])).toEqual({ ok: false, failure: "unavailable" });
      expect(world.logs.at(-1)).toContain("shop: The argument 'sslmode' must be one of: disable, allow, prefer, require, verify-ca, verify-full. Received 'bogus'");
    } finally {
      delete process.env.SKELPY_BOGUS_TLS;
    }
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

// A write to a database is a message: sent once the event is on disk, done once by its key, and recorded by `then`
// or refused to `else`.
describe("a write to a database", () => {
  const source = program(`secret shop = connect("memory://shop")
record Order {
  id: Id
  total: Money[eur]
  state: Text
}
shared orders: List[Order] = []
effect place(shop: secret, total: Money[eur]) -> Id {
  allow anyone
  let order = Id.new()
  orders[order] <- Order { id: order, total: total, state: "placed" }
  after 0.ms shop.exec("insert into sales (id, total) values ($1, $2)", order, total) key order then synced(order) else failed(order)
  order
}
effect bad(shop: secret, n: Int) {
  allow anyone
  after 0.ms shop.exec("insert into sales (id, total) values ($1)", n, n) key n else failed_n(n)
}
effect plain(shop: secret, n: Int) {
  allow anyone
  after 0.ms shop.exec("insert into sales (id, total) values ($1, $2)", n, n) key n else failed_n(n)
}
effect synced(order: Id) {
  allow caller == clock
  orders[order].state <- "synced"
}
effect failed(order: Id) {
  allow caller == clock
  orders[order].state <- "failed"
}
shared refused = 0
effect failed_n(n: Int) {
  allow caller == clock
  refused <- refused + 1
}
effect sales(shop: secret) -> List[Sale] {
  allow anyone
  shop.query[Sale]("select id, total from sales")
}
record Sale {
  id: Id
  total: Money[eur]
}`);
  const eur = (cents: bigint): Value => ({ t: "money", cents, cur: "EUR" });
  const state = (world: World, id: Value) => {
    const rows = world.read("orders");
    const row = rows?.t === "list" ? rows.xs.find((item) => item.t === "rec" && JSON.stringify(item.f.find(([k]) => k === "id")?.[1]) === JSON.stringify(id)) : undefined;
    const value = row?.t === "rec" ? row.f.find(([k]) => k === "state")?.[1] : undefined;
    return value?.t === "text" ? value.s : "";
  };

  test("is sent after the commit, once, and then records it", () => {
    const world = new World(load(source));
    const placed = world.call("place", "anna", [eur(1250n)]);
    expect(placed.ok).toBe(true);
    const id = placed.ok ? placed.result : vint(0n);
    expect(state(world, id)).toBe("synced");
    const sales = world.call("sales", "anna", []);
    expect(sales.ok && sales.result.t === "list" && sales.result.xs.length).toBe(1);
    // The order, then what recorded the write: two events, and nothing left to send.
    expect(world.log.map((event) => event.name)).toEqual(["place", "synced"]);
    expect(world.outbox.size).toBe(0);
  });

  test("a statement the database refuses goes to else, and is not tried again", () => {
    const world = new World(load(source));
    world.call("bad", "anna", [vint(1n)]);
    expect(world.read("refused")).toEqual(vint(1n));
    expect(world.logs.join("\n")).toContain("shop: insert columns do not match values");
    world.advance(3_600_000);
    expect(world.read("refused")).toEqual(vint(1n));
  });

  test("without then, an event says it was done", () => {
    const world = new World(load(source));
    world.call("plain", "anna", [vint(7n)]);
    expect(world.log.map((event) => event.name)).toEqual(["plain", "ack"]);
    // The same key with the same statement and values is the same write, and is not sent again.
    world.call("plain", "anna", [vint(7n)]);
    const sales = world.call("sales", "anna", []);
    expect(sales.ok).toBe(false);
  });

  test("a database that cannot be reached is tried again, longer each time, until it is", async () => {
    const world = new World(load(source));
    let down = 2;
    const statements: string[] = [];
    const keys = new Map<string, string>();
    world.useDriver("shop", {
      read: () => [],
      exec(sql: string, _params: Value[], key: string, hash: string) {
        return new Promise((resolve, reject) =>
          setTimeout(() => {
            if (down-- > 0) return reject(new WriteError("connection refused", true));
            if (keys.has(key)) return resolve(keys.get(key) === hash ? "done" : "conflict");
            keys.set(key, hash);
            statements.push(sql);
            resolve("done");
          }, 2),
        );
      },
    });
    let woken = 0;
    world.wake = () => void woken++;
    const placed = world.call("place", "anna", [eur(500n)]);
    const id = placed.ok ? placed.result : vint(0n);
    for (let i = 0; i < 6 && state(world, id) !== "synced"; i++) {
      await Bun.sleep(10);
      world.advance(60_000);
    }
    expect(state(world, id)).toBe("synced");
    expect(statements.length).toBe(1);
    expect(woken).toBeGreaterThan(0);
    expect(world.logs.filter((line) => line.includes("connection refused")).length).toBe(2);
  });

  test("after a restart, a write the database already did is not done twice, and then still records it", async () => {
    const { mkdtempSync, rmSync } = await import("fs");
    const { join } = await import("path");
    const { tmpdir } = await import("os");
    const { attachLog } = await import("../src/log/disk.ts");
    const dir = mkdtempSync(join(tmpdir(), "skelpy-exec-"));
    const path = join(dir, "app.sky.log");
    const statements: string[] = [];
    const keys = new Map<string, string>();
    const held: { answer?: () => void } = {};
    const driver = (hold: boolean) => ({
      read: () => [],
      exec(sql: string, _params: Value[], key: string, hash: string) {
        // The database commits at once; the answer is held, as when the server stops before it hears it.
        const known = keys.get(key);
        if (known === undefined) {
          keys.set(key, hash);
          statements.push(sql);
        }
        const said = known === undefined || known === hash ? "done" : "conflict";
        return new Promise<"done" | "conflict">((resolve) => (hold ? (held.answer = () => resolve(said)) : resolve(said)));
      },
    });
    try {
      const first = new World(load(source));
      first.useDriver("shop", driver(true));
      attachLog(first, path);
      const placed = first.call("place", "anna", [eur(900n)]);
      const id = placed.ok ? placed.result : vint(0n);
      first.flush?.();
      expect(statements.length).toBe(1);
      first.closeLog?.();
      const second = new World(load(source));
      second.useDriver("shop", driver(false));
      attachLog(second, path);
      for (let i = 0; i < 5 && state(second, id) !== "synced"; i++) await Bun.sleep(5);
      expect(state(second, id)).toBe("synced");
      expect(statements.length).toBe(1);
      second.closeLog?.();
      held.answer?.();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("is a message with a key, a literal, and values a database takes", () => {
    const body = (line: string, params = "shop: secret, n: Int") => program(`secret shop = postgres(env("SHOP_URL"))\nsecret pin = env("PIN")\neffect w(${params}) {\n  allow anyone\n  ${line}\n}\neffect no(n: Int) {\n  allow caller == clock\n}\neffect yes(n: Int) {\n  allow caller == clock\n}`);
    expect(() => load(body(`after 0.ms shop.exec("insert into t (a) values ($1)", n) key n then yes(n) else no(n)`))).not.toThrow();
    expect(() => load(body(`after 0.ms shop.exec("insert into t (a) values ($1)", n) else no(n)`))).toThrow(/names a key, so it is done once/);
    expect(() => load(body(`after 0.ms shop.exec("select a from t", n) key n else no(n)`))).toThrow(/exec writes, and a select is a query/);
    expect(() => load(body(`after 0.ms shop.exec("insert into t (a) values ($1)", [n]) key n else no(n)`))).toThrow(/is not a parameter of a statement/);
    expect(() => load(body(`after 0.ms shop.exec("insert into t (a) values ({n})") key n else no(n)`))).toThrow(/a write is a literal statement/);
    expect(() => load(body(`shop.exec("insert into t (a) values ($1)", n)`))).toThrow(/a write to a database is a message/);
    expect(() => load(body(`after 0.ms yes(n) key n then no(n) else no(n)`))).not.toThrow();
    expect(() => load(body(`after 0.ms yes(n) then no(n)`))).toThrow(/then follows a message that is taken once, so the message names a key/);
    expect(() => load(body(`after 0.ms pin.exec("insert into t (a) values ($1)", n) key n else no(n)`, "pin: secret, n: Int"))).toThrow(/only a connection to a database is written/);
    expect(() => load(body(`shop.query[Product]("select id, name, price, note from p where id = $1", [n])`))).toThrow(/is not a parameter of a statement/);
  });
});

describe.skipIf(!url)("PostgreSQL writes", () => {
  const { postgresDriver } = require("../src/db/postgres.ts") as typeof import("../src/db/postgres.ts");
  const admin = url ? new Bun.SQL(url) : null;
  const schema = `skelpy_write_${process.pid}`;
  // The keys of the writes, which the database keeps after the test, are this run's own.
  const base = BigInt(process.pid) * 1000n + BigInt(Date.now() % 1000);
  afterAll(async () => {
    await admin?.unsafe(`drop schema if exists ${schema} cascade`);
    await admin?.unsafe(`delete from skelpy_done where key in ('shop.exec|i:${base + 1n}', 'shop.exec|i:${base + 2n}')`).catch(() => {});
    await admin?.close();
  });
  const source = `secret shop = postgres(env("SKELPY_TEST_POSTGRES"))
shared done = 0
shared refused = 0
effect send(shop: secret, id: Int, name: Text) {
  allow anyone
  after 0.ms shop.exec("insert into ${schema}.sales (id, name) values ($1, $2)", id, name) key id then recorded(id) else lost(id)
}
effect recorded(id: Int) {
  allow caller == clock
  done <- done + 1
}
effect lost(id: Int) {
  allow caller == clock
  refused <- refused + 1
}
screen Page { text "{done}" }
`;
  const settled = async (w: World, name: string, want: bigint) => {
    for (let i = 0; i < 200 && w.read(name)?.t === "int" && (w.read(name) as { n: bigint }).n < want; i++) await Bun.sleep(5);
    return w.read(name);
  };

  test("a write runs once in a transaction with its key, and a refused one goes to else", async () => {
    await admin!.unsafe(`create schema if not exists ${schema}`);
    await admin!.unsafe(`create table ${schema}.sales (id bigint primary key, name text not null check (name <> ''))`);
    const w = new World(load(source));
    w.useDriver("shop", postgresDriver(url!, { statementMs: 1000 }));
    expect(w.call("send", "anna", [vint(base + 1n), vtext("tea")]).ok).toBe(true);
    expect(await settled(w, "done", 1n)).toEqual(vint(1n));
    // A second world with no memory of the first sends the same write: the database holds its key.
    const again = new World(load(source));
    again.useDriver("shop", postgresDriver(url!, { statementMs: 1000 }));
    expect(again.call("send", "anna", [vint(base + 1n), vtext("tea")]).ok).toBe(true);
    expect(await settled(again, "done", 1n)).toEqual(vint(1n));
    expect((await admin!.unsafe(`select count(*)::int as n from ${schema}.sales`))[0].n).toBe(1);
    // The same key with other values is another intention: it is not run, and goes to else.
    expect(again.call("send", "bruno", [vint(base + 1n), vtext("coffee")]).ok).toBe(true);
    expect(await settled(again, "refused", 1n)).toEqual(vint(1n));
    // A statement the database refuses, here by a check, goes to else and leaves no key.
    expect(w.call("send", "anna", [vint(base + 2n), vtext("")]).ok).toBe(true);
    expect(await settled(w, "refused", 1n)).toEqual(vint(1n));
    expect(w.logs.join("\n")).toContain("23514");
    expect((await admin!.unsafe(`select count(*)::int as n from skelpy_done where key = 'shop.exec|i:${base + 2n}'`))[0].n).toBe(0);
    await w.closeDatabases();
    await again.closeDatabases();
  });
});

describe("a write and forget", () => {
  test("a personal value is not written to a database, where forget could not clear it", () => {
    const source = `secret crm = connect("memory://crm")
effect sign(crm: secret, personal email of caller: Text) {
  allow anyone
  after 0.ms crm.exec("insert into people (id, email) values ($1, $2)", caller, email) key caller else not_sent(caller)
}
effect not_sent(who: Id) {
  allow caller == clock
}
screen Page { text "x" }
`;
    expect(() => load(source)).toThrow(/a personal value is not written to a database/);
    expect(() => load(source.replace(", email) key", ", \"x\") key"))).not.toThrow();
  });
});

// `skelpy check --db`: what a database says of each statement, held against the program.
describe("a statement held against what its database says", () => {
  const { problemsOf, statementsOf } = require("../src/db/check.ts") as typeof import("../src/db/check.ts");
  const source = `enum Mood { Happy, Sad }
record Item {
  id: Int
  name: Text
  price: Money[eur]
  note: Option[Text]
  mood: Mood
  added: Time
}
secret shop = postgres(env("SHOP_URL"))
effect find(shop: secret, id: Int, mood: Mood) -> List[Item] {
  allow anyone
  shop.query[Item]("select id, name, price, note, mood, added from items where id = $1 and mood = $2", id, mood)
}
effect add(shop: secret, id: Int, when: Time) {
  allow anyone
  after 0.ms shop.exec("insert into items (id, added) values ($1, $2)", id, when) key id else no(id)
}
effect no(id: Int) {
  allow caller == clock
}
screen Page { text "x" }
`;
  const prog = load(source);
  const [find, add] = statementsOf(prog);
  const column = (name: string, type: string, nullable: boolean | null = false, labels?: string[]) => ({ name, type, nullable, ...(labels ? { labels } : {}) });
  const right = [column("id", "bigint"), column("name", "text"), column("price", "bigint"), column("note", "text", true), column("mood", "mood", false, ["Happy", "Sad"]), column("added", "timestamp with time zone")];

  test("every statement of the program is found, with the kinds of its values", () => {
    expect(find).toMatchObject({ db: "shop", kind: "Item", write: false, params: [{ k: "int" }, { k: "tag" }] });
    expect(add).toMatchObject({ db: "shop", write: true, params: [{ k: "int" }, { k: "time" }] });
  });

  test("a statement that is what the program reads finds nothing", () => {
    expect(problemsOf(prog, find!, { params: ["bigint", "mood"], columns: right, enums: ["mood"] })).toEqual([]);
  });

  test("each mistake the row check would find when it runs is found before", () => {
    const wrong = [column("id", "numeric"), column("price", "numeric(10,2)"), column("note", "text", true), column("mood", "mood", false, ["Happy", "Sad", "Angry"]), column("added", "timestamp without time zone", true), column("extra", "text")];
    expect(problemsOf(prog, find!, { params: ["text", "mood"], columns: wrong, enums: ["mood"] })).toEqual([
      "$1: a whole number is given where text is asked for",
      "a numeric may hold a fraction; read it as a whole number, ::bigint",
      "no column name, which Item asks for",
      "an amount is read as whole cents; read price as round(price * 100)::bigint, or keep cents in the table",
      "mood may hold 'Angry', which is not a tag of Mood",
      "added is a time without a zone, which is no instant; read it as added at time zone 'UTC', or keep a timestamptz",
      "added may be NULL, and is not an Option of Item; make the field an Option, or the column not null",
      "a column extra, which is not a field of Item",
    ]);
  });

  test("a Time given to a timestamp says how to write it", () => {
    expect(problemsOf(prog, add!, { params: ["bigint", "timestamp with time zone"], columns: [] })).toEqual(["$2: a Time is given as milliseconds; write to_timestamp($2 / 1000.0)"]);
    expect(problemsOf(prog, add!, { params: ["bigint", "bigint", "text"], columns: [] })).toEqual(["the statement asks for 3 values, and is given 2"]);
  });
});

describe.skipIf(!url)("skelpy check --db", () => {
  const admin = url ? new Bun.SQL(url) : null;
  const schema = `skelpy_check_${process.pid}`;
  afterAll(async () => {
    await admin?.unsafe(`drop schema if exists ${schema} cascade`);
    await admin?.close();
  });

  test("asks the database of each statement, and says each mistake where it is written", async () => {
    const { mkdtempSync, rmSync, writeFileSync } = await import("fs");
    const { join } = await import("path");
    const { tmpdir } = await import("os");
    await admin!.unsafe(`create schema ${schema}`);
    await admin!.unsafe(`create table ${schema}.items (id bigint primary key, name text not null, price_cents bigint not null, note text)`);
    const dir = mkdtempSync(join(tmpdir(), "skelpy-check-"));
    const program = (columns: string) => `record Item {\n  id: Int\n  name: Text\n  price: Money[eur]\n  note: Option[Text]\n}\nsecret shop = postgres(env("SKELPY_TEST_POSTGRES"))\neffect all(shop: secret) -> List[Item] {\n  allow anyone\n  shop.query[Item]("select ${columns} from ${schema}.items")\n}\neffect add(shop: secret, id: Int, name: Text) {\n  allow anyone\n  after 0.ms shop.exec("insert into ${schema}.items (id, name, price_cents) values ($1, $2, 0)", id, name) key id else no(id)\n}\neffect no(id: Int) {\n  allow caller == clock\n}\n`;
    const run = (text: string) => {
      const path = join(dir, "app.sky");
      writeFileSync(path, text);
      return Bun.spawnSync(["bun", "src/serve/cli.ts", "check", path, "--db"], { env: { ...process.env, SKELPY_TEST_POSTGRES: url! } });
    };
    try {
      const good = run(program("id, name, price_cents as price, note"));
      expect(good.stdout.toString()).toContain("shop: 2 statements, ok");
      expect(good.exitCode).toBe(0);
      const bad = run(program("id, nam, price_cents as price, note"));
      expect(bad.stderr.toString()).toMatch(/app\.sky:10:\d+: shop: column "nam" does not exist \(42703\)/);
      expect(bad.exitCode).toBe(1);
      const nullable = run(program("id, note as name, price_cents as price, note"));
      expect(nullable.stderr.toString()).toContain("shop: name may be NULL, and is not an Option of Item");
      expect(nullable.exitCode).toBe(1);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

// SQLite: a file on this machine, read and written at once, inside the call.
describe("SQLite", () => {
  const { Database } = require("bun:sqlite") as typeof import("bun:sqlite");
  const { mkdtempSync, rmSync } = require("fs") as typeof import("fs");
  const { join } = require("path") as typeof import("path");
  const { tmpdir } = require("os") as typeof import("os");
  const made: string[] = [];
  afterAll(() => {
    for (const dir of made) rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  });
  const source = `enum Size { Small, Large }
record Item {
  id: Id
  name: Text
  price: Money[eur]
  size: Size
  fresh: Bool
  note: Option[Text]
}
secret shop = sqlite("shop.db")
shared done = 0
shared refused = 0
effect all(shop: secret) -> List[Item] {
  allow anyone
  shop.query[Item]("select id, name, price_cents as price, size, fresh, note from items order by name")
}
effect one_of(shop: secret, id: Id) -> Option[Item] {
  allow anyone
  shop.one[Item]("select id, name, price_cents as price, size, fresh, note from items where id = $1", id)
}
effect add(shop: secret, name: Text, cents: Money[eur]) {
  allow anyone
  let id = Id.new()
  after 0.ms shop.exec("insert into items (id, name, price_cents, size, fresh) values ($1, $2, $3, 'Small', 1)", id, name, cents) key id then added(id) else lost(id)
}
effect again(shop: secret, n: Int) {
  allow anyone
  after 0.ms shop.exec("insert into counts (n) values ($1)", n) key n then added_n(n) else lost_n(n)
}
effect added(id: Id) {
  allow caller == clock
  done <- done + 1
}
effect lost(id: Id) {
  allow caller == clock
  refused <- refused + 1
}
effect added_n(n: Int) {
  allow caller == clock
  done <- done + 1
}
effect lost_n(n: Int) {
  allow caller == clock
  refused <- refused + 1
}
screen Page { text "{done}" }
`;
  const setup = () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-sqlite-"));
    made.push(dir);
    const db = new Database(join(dir, "shop.db"));
    db.run("create table items (id blob primary key, name text not null unique, price_cents integer not null, size text not null, fresh integer not null, note text)");
    db.run("create table counts (n integer primary key)");
    db.run("insert into items values (x'00000000000000000000000000000001', 'tea', 250, 'Small', 1, null), (x'00000000000000000000000000000002', 'coffee', 300, 'Large', 0, 'hot')");
    db.close();
    const world = new World(load(source));
    world.dataDir = dir;
    return { dir, world };
  };

  test("a read answers inside the call, and its rows are read as the record", () => {
    const { world } = setup();
    // Anna is someone already, so her read hands out no identity and leaves nothing in the log.
    world.session("anna");
    const all = world.call("all", "anna", []);
    expect(all.ok).toBe(true);
    const rows = all.ok && all.result.t === "list" ? all.result.xs.map((row) => show(row)) : [];
    expect(rows[0]).toContain("coffee");
    expect(rows[0]).toContain("false");
    expect(rows[1]).toContain("true");
    // An Id is given as its 16 bytes, as the table keeps it.
    const one = world.call("one_of", "anna", [{ t: "id", b: new Uint8Array([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]) }]);
    expect(one.ok && show(one.result)).toContain("tea");
    expect(world.log.length).toBe(0);
    world.closeDatabases();
  });

  test("a statement is one statement, and a read cannot write", () => {
    expect(() => load(source.replace("order by name\")", "order by name; delete from items\")"))).toThrow(/a query is one statement, and a ; starts another/);
    expect(() => load(source.replace("values ($1)\", n)", "values ($1); delete from items\", n)"))).toThrow(/a write is one statement/);
    expect(() => load(source.replace("order by name\")", "where name <> ';' order by name\")"))).not.toThrow();
    const { world } = setup();
    const driver = (require("../src/db/sqlite.ts") as typeof import("../src/db/sqlite.ts")).sqliteDriver(join(made.at(-1)!, "shop.db"));
    expect(() => driver.read("delete from items returning id", [], 10)).toThrow();
    driver.close?.();
    world.closeDatabases();
  });

  test("a write runs once by its key, and a refused one goes to else", () => {
    const { dir, world } = setup();
    expect(world.call("add", "anna", [vtext("cocoa"), { t: "money", cents: 400n, cur: "EUR" }]).ok).toBe(true);
    expect(world.read("done")).toEqual(vint(1n));
    // A name that is there already breaks the table's unique: the database refuses it, for good.
    expect(world.call("add", "anna", [vtext("tea"), { t: "money", cents: 1n, cur: "EUR" }]).ok).toBe(true);
    expect(world.read("refused")).toEqual(vint(1n));
    expect(world.logs.join("\n")).toContain("SQLITE_CONSTRAINT_UNIQUE");
    // Another world, as a server that started again without its memory, sends the same write: it is known by its key.
    world.call("again", "anna", [vint(7n)]);
    const other = new World(load(source));
    other.dataDir = dir;
    other.call("again", "anna", [vint(7n)]);
    expect(other.read("done")).toEqual(vint(1n));
    const db = new Database(join(dir, "shop.db"));
    expect((db.query("select count(*) as n from counts").get() as { n: number }).n).toBe(1);
    expect((db.query("select count(*) as n from items").get() as { n: number }).n).toBe(3);
    db.close();
    world.closeDatabases();
    other.closeDatabases();
  });

  test("a file held by another writer is tried again, and a missing one fails the read", () => {
    const { dir, world } = setup();
    const holder = new Database(join(dir, "shop.db"));
    holder.run("pragma busy_timeout = 0");
    holder.run("begin immediate");
    world.useDriver("shop", (require("../src/db/sqlite.ts") as typeof import("../src/db/sqlite.ts")).sqliteDriver(join(dir, "shop.db"), { busyMs: 10 }));
    world.call("again", "anna", [vint(1n)]);
    expect(world.read("done")).toEqual(vint(0n));
    expect(world.logs.join("\n")).toContain("SQLITE_BUSY");
    holder.run("commit");
    holder.close();
    world.advance(5_000);
    expect(world.read("done")).toEqual(vint(1n));
    world.closeDatabases();
    const lost = new World(load(source));
    lost.dataDir = join(dir, "nowhere");
    expect(lost.call("all", "anna", [])).toEqual({ ok: false, failure: "unavailable" });
    expect(lost.logs.join("\n")).toContain("shop:");
  });

  test("skelpy check --db asks SQLite about each statement", async () => {
    const { dir } = setup();
    const path = join(dir, "app.sky");
    writeMoved(path, source);
    const ok = Bun.spawnSync(["bun", "src/serve/cli.ts", "check", path, "--db"]);
    expect(ok.stdout.toString()).toContain("shop: 4 statements, ok");
    expect(ok.exitCode).toBe(0);
    writeMoved(path, source.replace("price_cents as price", "price_cent as price"));
    const bad = Bun.spawnSync(["bun", "src/serve/cli.ts", "check", path, "--db"]);
    expect(bad.stderr.toString()).toContain("no such column: price_cent");
    expect(bad.exitCode).toBe(1);
  });
});

describe("MySQL's form of a statement", () => {
  const { mysqlForm } = require("../src/db/mysql.ts") as typeof import("../src/db/mysql.ts");
  test("each $n outside quotes is a ?, with its value in the order used", () => {
    expect(mysqlForm("select a from t where a = $2 and b = $1 or c = $2")).toEqual({ text: "select a from t where a = ? and b = ? or c = ?", order: [1, 0, 1] });
    expect(mysqlForm("select '$1', \"$2\", `$3`, 'it\\'s $1' from t where a = $1")).toEqual({ text: "select '$1', \"$2\", `$3`, 'it\\'s $1' from t where a = ?", order: [0] });
  });
});

// Against a real MySQL, when SKELPY_TEST_MYSQL names one: CI starts one.
const mysqlUrl = process.env.SKELPY_TEST_MYSQL;
describe.skipIf(!mysqlUrl)("MySQL", () => {
  const { mysqlDriver } = require("../src/db/mysql.ts") as typeof import("../src/db/mysql.ts");
  const admin = mysqlUrl ? new Bun.SQL(mysqlUrl) : null;
  const suffix = `${process.pid}`;
  const base = BigInt(process.pid) * 1000n + BigInt(Date.now() % 1000);
  afterAll(async () => {
    await admin?.unsafe(`drop table if exists items_${suffix}`);
    await admin?.unsafe(`drop table if exists sales_${suffix}`);
    await admin?.unsafe(`delete from skelpy_done where \`key\` in ('shop.exec|i:${base + 1n}', 'shop.exec|i:${base + 2n}')`).catch(() => {});
    await admin?.close();
  });
  const source = `enum Size { Small, Large }
record Item {
  id: Id
  name: Text
  price: Money[eur]
  size: Size
  fresh: Bool
  added: Time
  note: Option[Text]
  stock: Int
}
secret shop = mysql(env("SKELPY_TEST_MYSQL"))
shared done = 0
shared refused = 0
effect all(shop: secret) -> List[Item] {
  allow anyone
  shop.query[Item]("select id, name, price_cents as price, size, fresh, added, note, stock from items_${suffix} order by name")
}
effect one_of(shop: secret, id: Id) -> Option[Item] {
  allow anyone
  shop.one[Item]("select id, name, price_cents as price, size, fresh, added, note, stock from items_${suffix} where id = $1", id)
}
effect send(shop: secret, id: Int, name: Text) {
  allow anyone
  after 0.ms shop.exec("insert into sales_${suffix} (id, name) values ($1, $2)", id, name) key id then recorded(id) else lost(id)
}
effect recorded(id: Int) {
  allow caller == clock
  done <- done + 1
}
effect lost(id: Int) {
  allow caller == clock
  refused <- refused + 1
}
screen Page { text "{done}" }
`;
  const world = () => {
    const made = new World(load(source));
    made.useDriver("shop", mysqlDriver(mysqlUrl!, { statementMs: 1000 }));
    return made;
  };
  const settled = async (w: World, name: string, want: bigint) => {
    for (let i = 0; i < 200 && (w.read(name) as { n: bigint }).n < want; i++) await Bun.sleep(5);
    return w.read(name);
  };

  test("rows of every column kind come back as the record, and one finds by an Id", async () => {
    await admin!.unsafe(`create table items_${suffix} (id binary(16) primary key, name varchar(50) not null, price_cents bigint not null, size enum('Small', 'Large') not null, fresh boolean not null, added timestamp(3) not null, note text, stock bigint not null)`);
    await admin!.unsafe(`insert into items_${suffix} values (unhex('00000000000000000000000000000001'), 'tea', 250, 'Small', true, '2026-12-06 10:00:00.000', null, 7), (unhex('00000000000000000000000000000002'), 'coffee', 9223372036854775807, 'Large', false, '2026-12-06 11:00:00.000', 'hot', 0)`);
    const w = world();
    const all = await w.callAndWait("all", "anna");
    expect(all.ok).toBe(true);
    const rows = all.ok && all.result.t === "list" ? all.result.xs : [];
    expect(rows.map((row) => show(row))).toEqual([expect.stringContaining("coffee"), expect.stringContaining("tea")]);
    const coffee = rows[0]!;
    expect(field(coffee, "price")).toEqual({ t: "money", cents: 9223372036854775807n, cur: "EUR" });
    expect(field(coffee, "fresh")).toEqual({ t: "bool", v: false });
    expect(field(coffee, "size")).toEqual({ t: "tag", name: "Large" });
    const id: Value = { t: "id", b: new Uint8Array([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]) };
    const one = await w.callAndWait("one_of", "anna", [id]);
    expect(one.ok && show(one.result)).toContain("tea");
    await w.closeDatabases();
  });

  test("a write runs once in a transaction with its key, and a refused one goes to else", async () => {
    await admin!.unsafe(`create table sales_${suffix} (id bigint primary key, name varchar(10) not null)`);
    const w = world();
    expect(w.call("send", "anna", [vint(base + 1n), vtext("tea")]).ok).toBe(true);
    expect(await settled(w, "done", 1n)).toEqual(vint(1n));
    const again = world();
    expect(again.call("send", "anna", [vint(base + 1n), vtext("tea")]).ok).toBe(true);
    expect(await settled(again, "done", 1n)).toEqual(vint(1n));
    expect(Number((await admin!.unsafe(`select count(*) as n from sales_${suffix}`))[0].n)).toBe(1);
    // A name too long for its column is refused by the database, for good, and leaves no key.
    expect(w.call("send", "anna", [vint(base + 2n), vtext("a name far too long")]).ok).toBe(true);
    expect(await settled(w, "refused", 1n)).toEqual(vint(1n));
    expect(w.logs.join("\n")).toContain("1406");
    await w.closeDatabases();
    await again.closeDatabases();
  });

  test("skelpy check --db asks MySQL about each statement", async () => {
    const { mkdtempSync, rmSync } = await import("fs");
    const { join } = await import("path");
    const { tmpdir } = await import("os");
    const dir = mkdtempSync(join(tmpdir(), "skelpy-mysql-"));
    const path = join(dir, "app.sky");
    try {
      writeMoved(path, source);
      const good = Bun.spawnSync(["bun", "src/serve/cli.ts", "check", path, "--db"], { env: { ...process.env } });
      expect(good.stderr.toString()).toBe("");
      expect(good.stdout.toString()).toContain("shop: 3 statements, ok");
      writeMoved(path, source.replace("price_cents as price, size, fresh, added, note, stock from items_" + suffix + " order", "price_cents as price, size, fresh, added, note as stock, nope from items_" + suffix + " order"));
      const bad = Bun.spawnSync(["bun", "src/serve/cli.ts", "check", path, "--db"], { env: { ...process.env } });
      expect(bad.stderr.toString()).toContain("Unknown column 'nope'");
      expect(bad.exitCode).toBe(1);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
