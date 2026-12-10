// Commit cost at a short log and at a long one. It exits with 1 when the long log is slower
// by more than `limit` times, which is how a commit that walks the whole log shows up.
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
`;
const short = 200;
const long = 6400;
const sample = 101;
const limit = 4;

const world = new World(program(source, VIEW));

function grow(events: number) {
  while (world.seq < BigInt(events)) world.call("restock", "anna", []);
}

function median(): number {
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const start = performance.now();
    world.call("restock", "anna", []);
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

grow(short);
const early = median();
grow(long);
const late = median();
const ratio = late / Math.max(early, 0.005);

console.log(`commit at ${short} events: ${early.toFixed(3)} ms`);
console.log(`commit at ${long} events: ${late.toFixed(3)} ms`);
console.log(`ratio: ${ratio.toFixed(2)} (limit ${limit})`);
if (ratio > limit) {
  console.error("a commit got slower as the log grew");
  process.exit(1);
}
