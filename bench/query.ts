// What a call that waits for a database costs the server, beside what the database costs. A driver that answers at
// once, with a promise, isolates the runtime: the call that suspends, the rows checked against their record, and the
// run again. With SKELPY_TEST_POSTGRES set, the same calls are made against that PostgreSQL. It exits with 1 when the
// runtime's part of a call that waits is more than `limit` times the call that does not wait, and when a queue of
// writes four times as long takes more than eight times as long to drain.
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";
import { vint, type Value } from "../src/value/value.ts";
import type { Driver, Row } from "../src/db/driver.ts";

// What its screen shows.
const VIEW = `<p>{app.visits}</p>`;

const source = `
  record Product {
    id: Int
    name: Text
    price: Money[eur]
    note: Option[Text]
  }
  secret shop = postgres(env("SKELPY_TEST_POSTGRES"))
  export shared visits = 0
  effect find(shop: secret, id: Int) -> Option[Product] {
    allow anyone
    shop.one[Product]("select id, name, price_cents as price, note from bench_products where id = $1", id)
  }
  effect visit() {
    allow anyone
    visits <- visits + 1
  }
  effect sell(shop: secret, id: Int) {
    allow anyone
    visits <- visits + 1
    after 0.ms shop.exec("insert into bench_sales (id) values ($1)", id) key id then sold(id) else unsold(id)
  }
  effect sold(id: Int) {
    allow caller == clock
    visits <- visits + 1
  }
  effect unsold(id: Int) {
    allow caller == clock
  }
`;
const calls = 2000;
const limit = 6;

const row: Row = { id: 1n, name: "tea", price: 250n, note: null };
const instant: Driver = {
  read: (_sql: string, _params: Value[]) => Promise.resolve([row]),
  exec: () => Promise.resolve("done" as const),
};

async function timed(run: () => Promise<unknown>): Promise<number> {
  const start = performance.now();
  await run();
  return performance.now() - start;
}

const world = new World(program(source, VIEW));
world.useDriver("shop", instant);
const plain = (await timed(async () => {
  for (let i = 0; i < calls; i++) world.call("visit", "anna", []);
})) / calls;
const waiting = (await timed(async () => {
  for (let i = 0; i < calls; i++) await world.callAndWait("find", "anna", [vint(1n)]);
})) / calls;
const together = await timed(() => Promise.all(Array.from({ length: calls }, () => world.callAndWait("find", "anna", [vint(1n)]))));
// A write to a database: the call that sends it, and the event of then that records it once it is answered.
let next = 0;
const writing = (await timed(async () => {
  for (let i = 0; i < calls; i++) {
    const before = world.seq;
    world.call("sell", "anna", [vint(BigInt(++next))]);
    while (world.seq < before + 2n) await Promise.resolve();
  }
})) / calls;
// Writes that wait in the outbox, as when a database was down: a pass reads the writes the database can take now,
// and not the whole queue, so draining n of them grows as n.
async function drain(n: number): Promise<number> {
  const queue = new World(program(source, VIEW));
  queue.useDriver("shop", { read: () => [], writers: 8, exec: () => new Promise((resolve) => setTimeout(() => resolve("done"), 0)) });
  return timed(async () => {
    for (let i = 0; i < n; i++) queue.call("sell", "anna", [vint(BigInt(i))]);
    while (queue.seq < BigInt(2 * n)) await new Promise((resolve) => setTimeout(resolve, 0));
  });
}
const small = await drain(500);
const large = await drain(2000);
console.log(`a call that commits a write: ${(plain * 1000).toFixed(1)} µs`);
console.log(`500 writes queued at once, sent and recorded: ${small.toFixed(0)} ms; 2000: ${large.toFixed(0)} ms`);
console.log(`a call that sends a write to a database, until then records it, the runtime's part: ${(writing * 1000).toFixed(1)} µs`);
console.log(`a call that waits for one row, the runtime's part: ${(waiting * 1000).toFixed(1)} µs`);
console.log(`${calls} such calls at once: ${together.toFixed(0)} ms`);

// SQLite, a file on this machine: a read and a write each answer inside the call.
{
  const { Database } = await import("bun:sqlite");
  const { mkdtempSync, rmSync } = await import("fs");
  const { join } = await import("path");
  const { tmpdir } = await import("os");
  const dir = mkdtempSync(join(tmpdir(), "skelpy-bench-sqlite-"));
  const db = new Database(join(dir, "shop.db"));
  db.run("pragma journal_mode = wal");
  db.run("create table bench_products (id integer primary key, name text not null, price_cents integer not null, note text)");
  db.run("create table bench_sales (id integer primary key)");
  const insert = db.prepare("insert into bench_products values (?1, ?2, ?3, null)");
  db.transaction(() => {
    for (let n = 1; n <= 1000; n++) insert.run(n, `item ${n}`, n * 10);
  })();
  db.close();
  const local = new World(program(source.replace('postgres(env("SKELPY_TEST_POSTGRES"))', 'sqlite("shop.db")'), VIEW));
  local.dataDir = dir;
  local.session("anna");
  local.call("find", "anna", [vint(1n)]);
  const read = (await timed(async () => {
    for (let i = 0; i < calls; i++) local.call("find", "anna", [vint(BigInt(1 + (i % 1000)))]);
  })) / calls;
  const wrote = (await timed(async () => {
    for (let i = 0; i < 500; i++) local.call("sell", "anna", [vint(BigInt(i + 1))]);
  })) / 500;
  console.log(`SQLite: a call that reads one row: ${(read * 1000).toFixed(1)} µs; a call that writes once by its key, recorded by then: ${(wrote * 1000).toFixed(0)} µs`);
  await local.closeDatabases();
  rmSync(dir, { recursive: true, force: true });
}

const url = process.env.SKELPY_TEST_POSTGRES;
if (url) {
  const { postgresDriver } = await import("../src/db/postgres.ts");
  const admin = new Bun.SQL(url);
  await admin.unsafe("drop table if exists bench_products");
  await admin.unsafe("create table bench_products (id bigint primary key, name text not null, price_cents bigint not null, note text)");
  await admin.unsafe("insert into bench_products select n, 'item ' || n, n * 10, null from generate_series(1, 1000) as n");
  const real = new World(program(source, VIEW));
  real.useDriver("shop", postgresDriver(url));
  await real.callAndWait("find", "anna", [vint(1n)]);
  const one = (await timed(async () => {
    for (let i = 0; i < 500; i++) await real.callAndWait("find", "anna", [vint(BigInt(1 + (i % 1000)))]);
  })) / 500;
  const many = await timed(() => Promise.all(Array.from({ length: 500 }, (_, i) => real.callAndWait("find", "anna", [vint(BigInt(1 + (i % 1000)))]))));
  console.log(`PostgreSQL: a call that reads one row: ${(one * 1000).toFixed(0)} µs; 500 at once: ${many.toFixed(0)} ms`);
  await admin.unsafe("drop table if exists bench_sales");
  await admin.unsafe("create table bench_sales (id bigint primary key)");
  const offset = BigInt(Date.now()) * 1000n;
  const before = real.seq;
  const sent = await timed(async () => {
    for (let i = 0; i < 500; i++) real.call("sell", "anna", [vint(offset + BigInt(i))]);
    while (real.seq < before + 1000n) await Bun.sleep(1);
  });
  console.log(`PostgreSQL: 500 writes, each once by its key and recorded by then: ${sent.toFixed(0)} ms`);
  await admin.unsafe("drop table bench_sales");
  await admin.unsafe(`delete from skelpy_done where key like 'shop.exec|i:%' and done_at > now() - interval '1 hour'`);
  await real.closeDatabases();
  await admin.unsafe("drop table bench_products");
  await admin.close();
}

// Four times the writes take about four times as long; as n² they would take sixteen.
if (large > small * 8) {
  console.error("a queue of writes drains slower than its length grows");
  process.exit(1);
}
if (writing > plain * limit) {
  console.error(`a write to a database costs the runtime more than ${limit} times a call that writes`);
  process.exit(1);
}
if (waiting > plain * limit) {
  console.error(`a call that waits costs the runtime more than ${limit} times a call that writes`);
  process.exit(1);
}
