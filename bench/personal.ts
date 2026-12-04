// Commit cost with `personal` fields, at a small and at a large state. A program that declares a
// personal field still walks the whole state on each commit, so the cost grows with the state.
// This script puts a number on it and fails when it grows faster than the state does.
// The sizes stay under 636 rows because a commit whose collection encodes above `patchMax`
// (64 KiB) is refused.
import { load, World } from "../src/runtime/world.ts";
import { vtext } from "../src/value/value.ts";

const source = `
  record Customer {
    id: Id
    personal name of id: Text
    city: Text
  }
  shared customers = []
  effect join(personal name of caller: Text) {
    allow anyone
    customers[caller] <- Customer { id: caller, name: name, city: "Rome" }
  }
  screen Page { text "x" }
`;
const small = 50;
const large = 500;
const sample = 21;
const limit = 2 * (large / small);

const world = new World(load(source));
let joined = 0;

function grow(rows: number) {
  while (joined < rows) {
    if (!world.call("join", `user${joined}`, [vtext(`name${joined}`)]).ok) throw new Error("join failed");
    joined++;
  }
}

function median(): number {
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const start = performance.now();
    if (!world.call("join", `user${i}`, [vtext(`again${i}`)]).ok) throw new Error("update failed");
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

grow(small);
const early = median();
grow(large);
const late = median();
const ratio = late / Math.max(early, 0.005);

console.log(`commit with ${small} personal rows: ${early.toFixed(3)} ms`);
console.log(`commit with ${large} personal rows: ${late.toFixed(3)} ms`);
console.log(`ratio: ${ratio.toFixed(2)} for ${large / small} times the rows (limit ${limit})`);
if (ratio > limit) {
  console.error("a commit got slower than the state grew");
  process.exit(1);
}
