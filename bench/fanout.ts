// What a commit costs when many people are watching. A commit builds the patch once for sessions that
// see the same thing, so the time to reach 300 windows depends on the windows and not on how many rows
// the collection holds. The same row update is measured with a small and a large collection, and this
// fails when the large one is slower than `limit` times the small one.
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";
import { encode } from "../src/value/codec.ts";
import { vtext } from "../src/value/value.ts";

// What its screen shows.
const VIEW = `<p s-for="c in app.cards key c.id">{c.label} {c.n}</p>`;

const source = `
  record Item {
    id: Id
    label: Text
    n: Int
  }
  view Card(Item) {
    allow anyone
    id
    label
    n
  }
  shared items = []
  export flow cards(items) as Card limit 100
  effect add(label: Text) {
    allow anyone
    items[caller] <- Item { id: caller, label: label, n: 0 }
  }
  effect bump() {
    allow anyone
    if items[caller] is some(held) {
      items[caller].n <- held.n + 1
    }
  }
`;
const sessions = 300;
const small = 500;
const large = 8000;
const sample = 31;
const limit = 4;

function cost(rows: number): { ms: number; bytes: number } {
  const world = new World(program(source, VIEW));
  for (let i = 0; i < rows; i++) if (!world.call("add", `row${i}`, [vtext(`label ${i}`)]).ok) throw new Error("add failed");
  const names = Array.from({ length: sessions }, (_, i) => `window${i}`);
  for (const name of names) {
    world.session(name);
    world.arrive(name, 0n);
    world.snapshot(name, true);
  }
  const times: number[] = [];
  let bytes = 0;
  for (let i = 0; i < sample; i++) {
    const start = performance.now();
    if (!world.call("bump", `row${rows - 1 - i}`).ok) throw new Error("bump failed");
    world.fanout(() => {
      for (const name of names) bytes = encode(world.snapshot(name, false)).length;
    });
    times.push(performance.now() - start);
  }
  return { ms: times.sort((a, b) => a - b)[sample >> 1]!, bytes };
}

const early = cost(small);
const late = cost(large);
const ratio = late.ms / Math.max(early.ms, 0.05);
console.log(`row update to ${sessions} windows, ${small} rows: ${early.ms.toFixed(2)} ms, ${early.bytes} bytes a patch`);
console.log(`row update to ${sessions} windows, ${large} rows: ${late.ms.toFixed(2)} ms, ${late.bytes} bytes a patch`);
console.log(`ratio: ${ratio.toFixed(2)} for ${large / small} times the rows (limit ${limit})`);
if (ratio > limit) {
  console.error("reaching the windows got slower as the collection grew");
  process.exit(1);
}
