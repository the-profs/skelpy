// How long a log on disk takes to open. A server reads its whole log when it starts: every event is decoded and
// folded, and the marks of personal values are indexed. This bench writes logs of rows with a personal field on a real
// file, and opens each one again. It exits with 1 when an event costs more than `limit` times as much in the long log
// as in the short one, which is how an opening that is worse than linear shows up, and when a log does not give back
// what was written.
import { mkdtempSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { attachLog } from "../src/log/disk.ts";
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";
import { vint, vtext } from "../src/value/value.ts";

// What its screen shows.
const VIEW = `<p>{app.total}</p>`;

const source = `
  record Order {
    id: Id
    owner: Id
    qty: Int
    personal note of owner: Text
  }
  shared orders: List[Order] = []
  export shared total = 0
  effect place(qty: Int, personal note of caller: Text) {
    allow anyone
    let id = Id.new()
    orders[id] <- Order { id: id, owner: caller, qty: qty, note: note }
    total <- total + qty
  }
`;
const sizes = [8000, 32000];
const opens = 5;
const limit = 2;

const dir = mkdtempSync(join(tmpdir(), "skelpy-bench-"));
const perEvent: number[] = [];
let failed = false;

for (const events of sizes) {
  const path = join(dir, `open-${events}.sky.log`);
  const writer = new World(program(source, VIEW));
  attachLog(writer, path);
  let total = 0n;
  for (let i = 1; i <= events; i++) {
    const qty = BigInt(i % 9);
    total += qty;
    writer.call("place", `p${i % 500}`, [vint(qty), vtext(`order ${i}, left at the door`)]);
    if (i % 1000 === 0) await writer.afterCommit?.();
  }
  await writer.afterCommit?.();
  writer.closeLog?.();

  const times: number[] = [];
  for (let k = 0; k < opens; k++) {
    const world = new World(program(source, VIEW));
    Bun.gc(true);
    const start = performance.now();
    attachLog(world, path);
    times.push(performance.now() - start);
    const kept = world.read("total");
    if (kept?.t !== "int" || kept.n !== total || world.seq !== BigInt(events)) failed = true;
    world.closeLog?.();
  }
  const median = times.sort((a, b) => a - b)[opens >> 1]!;
  const size = Bun.file(path).size;
  perEvent.push(median / events);
  console.log(`${events} events (${(size / 1e6).toFixed(1)} MB) open in ${median.toFixed(0)} ms, ${((median / events) * 1000).toFixed(1)} µs an event`);
}
rmSync(dir, { recursive: true, force: true });

const ratio = perEvent[1]! / perEvent[0]!;
console.log(`an event in the long log costs ${ratio.toFixed(2)} times one in the short log (limit ${limit})`);
if (failed) {
  console.error("a log did not give back what was written");
  process.exit(1);
}
if (ratio > limit) {
  console.error("opening a log got worse than linear in its length");
  process.exit(1);
}
