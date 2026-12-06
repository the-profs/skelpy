// What a call that waits for a database costs the server, beside what the database costs. A driver that answers at
// once, with a promise, isolates the runtime: the call that suspends, the rows checked against their record, and the
// run again. With SKELPY_TEST_POSTGRES set, the same calls are made against that PostgreSQL. It exits with 1 when the
// runtime's part of a call that waits is more than `limit` times the call that does not wait.
import { load, World } from "../src/runtime/world.ts";
import { vint, type Value } from "../src/value/value.ts";
import type { Driver, Row } from "../src/db/driver.ts";

const source = `
  record Product {
    id: Int
    name: Text
    price: Money[eur]
    note: Option[Text]
  }
  secret shop = postgres(env("SKELPY_TEST_POSTGRES"))
  shared visits = 0
  effect find(shop: secret, id: Int) -> Option[Product] {
    allow anyone
    shop.one[Product]("select id, name, price_cents as price, note from bench_products where id = $1", id)
  }
  effect visit() {
    allow anyone
    visits <- visits + 1
  }
  screen Page { text "{visits}" }
`;
const calls = 2000;
const limit = 6;

const row: Row = { id: 1n, name: "tea", price: 250n, note: null };
const instant: Driver = { read: (_sql: string, _params: Value[]) => Promise.resolve([row]) };

async function timed(run: () => Promise<unknown>): Promise<number> {
  const start = performance.now();
  await run();
  return performance.now() - start;
}

const world = new World(load(source));
world.useDriver("shop", instant);
const plain = (await timed(async () => {
  for (let i = 0; i < calls; i++) world.call("visit", "anna", []);
})) / calls;
const waiting = (await timed(async () => {
  for (let i = 0; i < calls; i++) await world.callAndWait("find", "anna", [vint(1n)]);
})) / calls;
const together = await timed(() => Promise.all(Array.from({ length: calls }, () => world.callAndWait("find", "anna", [vint(1n)]))));
console.log(`a call that commits a write: ${(plain * 1000).toFixed(1)} µs`);
console.log(`a call that waits for one row, the runtime's part: ${(waiting * 1000).toFixed(1)} µs`);
console.log(`${calls} such calls at once: ${together.toFixed(0)} ms`);

const url = process.env.SKELPY_TEST_POSTGRES;
if (url) {
  const { postgresDriver } = await import("../src/db/postgres.ts");
  const admin = new Bun.SQL(url);
  await admin.unsafe("drop table if exists bench_products");
  await admin.unsafe("create table bench_products (id bigint primary key, name text not null, price_cents bigint not null, note text)");
  await admin.unsafe("insert into bench_products select n, 'item ' || n, n * 10, null from generate_series(1, 1000) as n");
  const real = new World(load(source));
  real.useDriver("shop", postgresDriver(url));
  await real.callAndWait("find", "anna", [vint(1n)]);
  const one = (await timed(async () => {
    for (let i = 0; i < 500; i++) await real.callAndWait("find", "anna", [vint(BigInt(1 + (i % 1000)))]);
  })) / 500;
  const many = await timed(() => Promise.all(Array.from({ length: 500 }, (_, i) => real.callAndWait("find", "anna", [vint(BigInt(1 + (i % 1000)))]))));
  console.log(`PostgreSQL: a call that reads one row: ${(one * 1000).toFixed(0)} µs; 500 at once: ${many.toFixed(0)} ms`);
  await real.closeDatabases();
  await admin.unsafe("drop table bench_products");
  await admin.close();
}

if (waiting > plain * limit) {
  console.error(`a call that waits costs the runtime more than ${limit} times a call that writes`);
  process.exit(1);
}
