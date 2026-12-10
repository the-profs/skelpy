// The cost of a commit that sends messages, with few messages waiting and with many. It exits with 1 when the many
// make it slower by more than `limit` times, which is how a commit that reads every waiting message shows up: an
// effect with a `for` sends a message for each item, and the box holds every caller's.
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";

// What its screen shows.
const VIEW = `<p>x</p>`;

const source = `
  record Line {
    id: Id
    qty: Int
  }
  record Cart {
    id: Id
    lines: List[Line]
  }
  shared carts: List[Cart] = []
  effect fill() {
    allow anyone
    let a = Line { id: Id.new(), qty: 1 }
    let b = Line { id: Id.new(), qty: 2 }
    let c = Line { id: Id.new(), qty: 3 }
    let d = Line { id: Id.new(), qty: 4 }
    carts[caller] <- Cart { id: caller, lines: [a, b, c, d, a, b, c, d, a, b] }
  }
  effect checkout() {
    allow anyone
    if carts[caller] is some(cart) {
      for line in cart.lines limit 10 {
        after 1.day take(line.qty) key line.id else short(caller)
      }
    }
  }
  effect take(qty: Int) {
    allow caller == clock
  }
  effect short(who: Id) {
    allow caller == clock
  }
`;
const sample = 101;
const limit = 4;

const world = new World(program(source, VIEW));
world.autoDeliver = false;
let people = 0;

function median(): number {
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const who = `p${people++}`;
    world.call("fill", who, []);
    const start = performance.now();
    world.call("checkout", who, []);
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

const early = median();
while (world.outbox.length < 20000) {
  const who = `p${people++}`;
  world.call("fill", who, []);
  world.call("checkout", who, []);
}
const late = median();
const ratio = late / Math.max(early, 0.005);

console.log(`a checkout of 10 messages with ${sample * 10} waiting: ${early.toFixed(3)} ms`);
console.log(`a checkout of 10 messages with ${world.outbox.length} waiting: ${late.toFixed(3)} ms`);
console.log(`ratio: ${ratio.toFixed(2)} (limit ${limit})`);
if (ratio > limit) {
  console.error("a commit that sends messages got slower as messages waited");
  process.exit(1);
}
