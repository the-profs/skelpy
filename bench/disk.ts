// A commit with the disk in it. The other benchmarks run without a log, so none of their figures holds a write or an
// `fsync`. This one attaches a log on a real file and measures a commit that waits for its own `fsync`, and commits
// that are ready together and share one. It exits with 1 when sharing is not cheaper than waiting alone, which is what
// the sharing is for, when the log it wrote does not give back every commit, and when a call that only reads writes
// the log or costs a tenth of a commit that waits for its fsync.
import { mkdtempSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { attachLog } from "../src/log/disk.ts";
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";

// What its screen shows.
const VIEW = `<p>{app.stock}</p>`;

const source = `
  export shared stock = 0
  effect restock() {
    allow anyone
    stock <- stock + 1
  }
  effect look() -> Int {
    allow anyone
    stock
  }
`;
const dir = mkdtempSync(join(tmpdir(), "skelpy-bench-"));
const path = join(dir, "bench.sky.log");
const world = new World(program(source, VIEW));
attachLog(world, path);

const alone = 100;
const group = 50;
const groups = 4;

let start = performance.now();
for (let i = 0; i < alone; i++) {
  world.call("restock", "anna", []);
  await world.afterCommit?.();
}
const waiting = (performance.now() - start) / alone;

start = performance.now();
for (let g = 0; g < groups; g++) {
  for (let i = 0; i < group; i++) world.call("restock", "anna", []);
  await world.afterCommit?.();
}
const sharing = (performance.now() - start) / (group * groups);

const events = world.log.length;
start = performance.now();
for (let i = 0; i < alone; i++) {
  world.call("look", "anna", []);
  await world.afterCommit?.();
}
const reading = (performance.now() - start) / alone;
const wrote = world.log.length - events;

world.closeLog?.();
const again = new World(program(source, VIEW));
attachLog(again, path);
const kept = again.read("stock");
again.closeLog?.();
rmSync(dir, { recursive: true, force: true });

const total = BigInt(alone + group * groups);
console.log(`a commit that waits for its own fsync: ${waiting.toFixed(3)} ms`);
console.log(`a commit that shares one fsync with ${group - 1} others: ${sharing.toFixed(3)} ms`);
console.log(`a call that only reads: ${reading.toFixed(3)} ms, and ${wrote} events`);
console.log(`the log gives back ${kept?.t === "int" ? kept.n : "nothing"} of ${total} commits`);
if (kept?.t !== "int" || kept.n !== total) {
  console.error("the log did not give back every commit");
  process.exit(1);
}
if (sharing > waiting) {
  console.error("commits that share an fsync are slower than commits that wait alone");
  process.exit(1);
}
if (wrote > 0 || reading * 10 > waiting) {
  console.error("a call that only reads wrote the log, or waited as a commit does");
  process.exit(1);
}
