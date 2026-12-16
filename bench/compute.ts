// What the language costs where it computes: a call that reads every row of a collection and works out a total, a
// count, and a list of each, as a report does, over 10 000 rows and over 100 000. A report reads every row, so ten
// times the rows cost ten times as much, and up to twice that as they outgrow the processor's caches, which differ from
// one machine to another; it exits with 1 when they cost more than `limit` times, which an evaluator whose cost of a
// row grows with the rows passes, as one that reads every row for each row costs a hundred times.
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";
import { vint } from "../src/value/value.ts";

// What its screen shows.
const VIEW = `<p>{app.seen}</p>`;

const source = `
  record Item {
    id: Id
    n: Int
    group: Int
  }
  shared items: List[Item] = []
  export shared seen = 0
  effect add(k: Int) {
    allow anyone
    let id = Id.new()
    items[id] <- Item { id: id, n: k, group: k % 10 }
  }
  effect report(g: Int) -> Int locks items {
    allow anyone
    let total = sum(items) { i in i.n * 2 + i.n % 7 where i.group == g }
    let many = count(items) { i in i.n % 3 == 0 and i.group != g }
    let picked = map(items) { i in i.n where i.n % 1000 == g }
    total + many + sum(picked) { p in p }
  }
`;
const sample = 21;
const limit = 40;

function cost(rows: number): number {
  const world = new World(program(source, VIEW));
  for (let k = 0; k < rows; k++) if (!world.call("add", "anna", [vint(BigInt(k))]).ok) throw new Error("add failed");
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const start = performance.now();
    const outcome = world.call("report", "anna", [vint(BigInt(i % 10))]);
    times.push(performance.now() - start);
    if (!outcome.ok || outcome.result.t !== "int") throw new Error("report failed");
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

const few = cost(10_000);
const many = cost(100_000);
const ratio = many / Math.max(few, 0.05);
console.log(`a report over 10000 rows: ${few.toFixed(2)} ms`);
console.log(`a report over 100000 rows: ${many.toFixed(2)} ms`);
console.log(`ratio: ${ratio.toFixed(2)} for 10 times the rows (limit ${limit})`);
if (ratio > limit) {
  console.error("a row of a report got dearer as the rows grew");
  process.exit(1);
}
