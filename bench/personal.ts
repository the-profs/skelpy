// Commit cost with `personal` fields, at a small and at a large state. A commit swaps the marks of
// the rows it wrote and reads no other row, so the cost stays nearly flat as the state grows. A
// commit that walks the state is linear in it and scores about 20 here. A drop and a forget are measured too: a forget clears one person
// where the marks are, and a ratio is taken for it too. This fails above `limit`.
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";
import { vtext } from "../src/value/value.ts";

// What its screen shows.
const VIEW = `<p>x</p>`;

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
  effect leave() {
    allow anyone
    drop customers[caller]
  }
  effect leave_for_good() {
    allow anyone
    forget caller
  }
`;
const small = 400;
const large = 8000;
const sample = 21;
const limit = 8;
// A forget copies the log and the list that holds the person, so it keeps a slope that a commit does not.
const forgetLimit = 12;

const world = new World(program(source, VIEW));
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
    // The last rows joined: a scan for the row would read the whole collection to find them.
    if (!world.call("join", `user${joined - 1 - i}`, [vtext(`again${i}`)]).ok) throw new Error("update failed");
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

grow(small);
const early = median();
grow(large);
const late = median();
const ratio = late / Math.max(early, 0.005);

// A row dropped and written again, at a small and a large state. The places of the other rows move up by
// one, and the list says so without a pass over it, so this stays flat. A pass over the list scores about 20.
function dropCost(rows: number): number {
  const many = new World(program(source, VIEW));
  for (let i = 0; i < rows; i++) if (!many.call("join", `user${i}`, [vtext(`name${i}`)]).ok) throw new Error("join failed");
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const who = `user${rows - 1 - i}`;
    const start = performance.now();
    if (!many.call("leave", who, []).ok) throw new Error("drop failed");
    if (!many.call("join", who, [vtext(`back${i}`)]).ok) throw new Error("join failed");
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

// A forget at a small and a large state. A forget that rebuilds every mark, or reads the whole log,
// takes time in proportion to the state and scores about 15 here.
function forgetCost(rows: number): number {
  const many = new World(program(source, VIEW));
  for (let i = 0; i < rows; i++) if (!many.call("join", `user${i}`, [vtext(`name${i}`)]).ok) throw new Error("join failed");
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const start = performance.now();
    if (!many.call("leave_for_good", `user${rows - 1 - i}`, []).ok) throw new Error("forget failed");
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

console.log(`commit with ${small} personal rows: ${early.toFixed(3)} ms`);
console.log(`commit with ${large} personal rows: ${late.toFixed(3)} ms`);
console.log(`ratio: ${ratio.toFixed(2)} for ${large / small} times the rows (limit ${limit})`);

const forgetEarly = forgetCost(small);
const forgetLate = forgetCost(large);
const forgetRatio = forgetLate / Math.max(forgetEarly, 0.05);
console.log(`forget with ${small} personal rows: ${forgetEarly.toFixed(3)} ms`);
console.log(`forget with ${large} personal rows: ${forgetLate.toFixed(3)} ms`);
console.log(`ratio: ${forgetRatio.toFixed(2)} for ${large / small} times the rows (limit ${forgetLimit})`);

const dropEarly = dropCost(small);
const dropLate = dropCost(large);
const dropRatio = dropLate / Math.max(dropEarly, 0.05);
console.log(`drop and join with ${small} personal rows: ${dropEarly.toFixed(3)} ms`);
console.log(`drop and join with ${large} personal rows: ${dropLate.toFixed(3)} ms`);
console.log(`ratio: ${dropRatio.toFixed(2)} for ${large / small} times the rows (limit ${limit})`);

if (ratio > limit) {
  console.error("a commit got slower as the state grew");
  process.exit(1);
}
if (dropRatio > limit) {
  console.error("a drop got slower as the state grew");
  process.exit(1);
}
if (forgetRatio > forgetLimit) {
  console.error("a forget got slower as the state grew");
  process.exit(1);
}
