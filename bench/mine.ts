// What a commit costs when every person watches a window that depends on who they are, such as
// `flow mine(items) where id == caller`. Each session asks its own window, so the cost of one window
// is paid once per session. It must depend on the rows of the person and not on the rows of the
// collection: the same commit is measured with a small and a large collection, and this fails when the
// large one is slower than `limit` times the small one.
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";
import { encode } from "../src/value/codec.ts";
import { vtext } from "../src/value/value.ts";

// What its screen shows.
const VIEW = `<p s-for="c in app.mine key c.id">{c.label} {c.n}</p>`;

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
  export flow mine(items) as Card limit 1 where id == caller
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
const sample = 21;
const limit = 4;

function cost(rows: number): number {
  const world = new World(program(source, VIEW));
  for (let i = 0; i < rows; i++) if (!world.call("add", `row${i}`, [vtext(`label ${i}`)]).ok) throw new Error("add failed");
  const names = Array.from({ length: sessions }, (_, i) => `row${rows - 1 - i}`);
  for (const name of names) {
    world.session(name);
    world.arrive(name, 0n);
    world.snapshot(name, true);
  }
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const start = performance.now();
    if (!world.call("bump", names[i % sessions]!).ok) throw new Error("bump failed");
    world.fanout(() => {
      for (const name of names) encode(world.snapshot(name, false));
    });
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

const early = cost(small);
const late = cost(large);
const ratio = late / Math.max(early, 0.05);
console.log(`commit to ${sessions} personal windows, ${small} rows: ${early.toFixed(2)} ms`);
console.log(`commit to ${sessions} personal windows, ${large} rows: ${late.toFixed(2)} ms`);
console.log(`ratio: ${ratio.toFixed(2)} for ${large / small} times the rows (limit ${limit})`);
if (ratio > limit) {
  console.error("a personal window got slower as the collection grew");
  process.exit(1);
}
