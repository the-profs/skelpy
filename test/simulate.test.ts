// Invariants and `skelpy test --simulate` (roadmap 2.4): the rules of the state, checked after each line of a test,
// and each test run again with what a server meets between its lines, by seed.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { random, simulate, simulateTest } from "../src/runtime/simulate.ts";
import { seededIds, type Value } from "../src/value/value.ts";
import { diffMaps, mapText, programMap } from "../src/tools/map.ts";

// A claim that takes part of a pool by a message, and a release that gives it back. The release of the planted
// version also releases a claim whose part has not been taken yet, and so gives back what it never took:
// a test that runs one line after another, with each message delivered at once, does not see it.
const program = (releaseWhen: string) => `
enum State { Waiting Held Refused Released }

record Pool {
  id: Id
  size: Int
  left: Int
}

record Claim {
  id: Id
  pool: Id
  amount: Int
  state: State
}

shared pools: List[Pool] = []
shared claims: List[Claim] = []

invariant count(pools) { s in s.left < 0 or s.left > s.size } == 0

effect open(size: Int) -> Id {
  allow caller == operator
  let id = Id.new()
  pools[id] <- Pool { id: id, size: size, left: size }
  id
}

effect ask(pool: Id, amount: Int) {
  allow anyone
  claims[caller] <- Claim { id: caller, pool: pool, amount: amount, state: Waiting }
  let attempt = Id.new()
  after 0.ms take(pool, amount, caller) key attempt else refuse(caller)
}

effect take(pool: Id, amount: Int, who: Id) {
  allow caller == clock
  if pools[pool] is some(found) {
    if found.left < amount {
      reject "not enough left"
    }
    pools[pool].left <- found.left - amount
    let grant = Id.new()
    after 0.ms hold(who) key grant else give_back(pool, amount)
  } else {
    reject "no such pool"
  }
}

effect hold(who: Id) {
  allow caller == clock
  if claims[who] is some(held) {
    if held.state != Waiting {
      reject "the claim is gone"
    }
    claims[who].state <- Held
  } else {
    reject "the claim is gone"
  }
}

effect refuse(who: Id) {
  allow caller == clock
  if claims[who] is some(held) {
    claims[who].state <- Refused
  }
}

effect give_back(pool: Id, amount: Int) {
  allow caller == clock
  if pools[pool] is some(found) {
    pools[pool].left <- found.left + amount
  }
}

effect release() {
  allow anyone
  if claims[caller] is some(held) {
    if ${releaseWhen} {
      reject "nothing to release"
    }
    claims[caller].state <- Released
    let returned = Id.new()
    after 0.ms give_back(held.pool, held.amount) key returned else give_back(held.pool, 0)
  }
}

screen Page {
  text "x"
}

test "a person claims and releases" {
  session anna
  let pool = open(4) as operator
  ask(pool, 2) as anna
  expect claims[anna].state is Held
  release() as anna
  expect pools[pool].left == 4
}
`;
// The planted version, and its test as one would write it: claim, then release, and the pool is whole again.
const planted = program("held.state == Released or held.state == Refused").replace("  expect claims[anna].state is Held\n", "");
// The mended version releases only what is held, and its test says that it waits for the hold.
const mended = program("held.state != Held");

// The numbers and the identities of a seed, as docs/spec/seed.md says them and conformance/spec/seeds.json holds them,
// which the runner of the conformance suite makes too, from the specification alone.
describe("the generator of a seed", () => {
  const spec = JSON.parse(readFileSync(join(import.meta.dir, "../conformance/spec/seeds.json"), "utf8")) as {
    numbers: { seed: number; states: number[] }[];
    identities: { seed: number; n: number; hex: string }[];
    cluster: { seed: number; node: string; n: number; hex: string }[];
  };
  const hex = (id: Value) => Buffer.from((id as Value & { t: "id" }).b).toString("hex");

  test("gives the numbers of each seed", () => {
    for (const example of spec.numbers) {
      const next = random(example.seed);
      expect({ seed: example.seed, states: example.states.map(() => next() * 2 ** 32) }).toEqual(example);
    }
  });

  test("hands out the identities of each seed, and of each node of a cluster", () => {
    for (const example of spec.identities) expect(hex(seededIds(example.seed)(example.n))).toBe(example.hex);
    for (const example of spec.cluster) expect(hex(seededIds(example.seed * 31 + example.node.charCodeAt(0))(example.n))).toBe(example.hex);
  });
});

describe("invariants", () => {
  test("hold after each line of a test, and a line that breaks one fails the test", () => {
    const failures = new World(load(`shared stock = 1\ninvariant stock >= 0\neffect buy() {\n  allow anyone\n  stock <- stock - 1\n}\ntest "two" {\n  session anna\n  buy() as anna\n  buy() as anna\n}\n`)).runTests();
    expect(failures).toEqual(["two: invariant stock >= 0 does not hold, after line 10"]);
  });

  test("are in the map, and a change to them is in its diff", () => {
    const map = programMap(load(mended));
    expect(mapText(map)).toContain("Invariants\n- count(pools) { s in s.left < 0 or s.left > s.size } == 0");
    const loose = programMap(load(mended.replace(" or s.left > s.size", "")));
    expect(diffMaps(map, loose)).toEqual(["+ invariant count(pools) { s in s.left < 0 } == 0", "- invariant count(pools) { s in s.left < 0 or s.left > s.size } == 0"]);
  });

  test("read the state only, and are a Bool", () => {
    const base = (rule: string) => `shared stock = 1\n${rule}\neffect buy() {\n  allow anyone\n  stock <- stock - 1\n}\nscreen Page {\n  text "{stock}"\n}\n`;
    expect(() => load(base("invariant stock"))).toThrow(/an invariant is a Bool, found Int/);
    expect(() => load(base("invariant caller == operator"))).toThrow(/unknown name caller/);
    expect(() => load(base("invariant buy() == buy()"))).toThrow(/buy is an effect, and an invariant reads the state and does not change it/);
    // `invariant` is a word only where an item starts.
    expect(() => load(`shared invariant = 1\nscreen Page {\n  text "{invariant}"\n}\n`)).not.toThrow();
  });
});

describe("skelpy test --simulate", () => {
  test("a planted mistake that the tests pass is found by a seed, and the seed replays it", () => {
    const prog = load(planted);
    expect(new World(prog).runTests()).toEqual([]);
    const [result] = simulate(prog, 1000);
    expect(result!.broken).not.toBeNull();
    const broken = result!.broken!;
    expect(broken.reason).toContain("invariant count(pools) { s in s.left < 0 or s.left > s.size } == 0 does not hold");
    // The same seed takes the same steps to the same place.
    expect(simulateTest(prog, prog.tests[0]!, broken.seed)).toEqual(broken);
  });

  test("the program mended holds in every run", () => {
    const prog = load(mended);
    expect(simulate(prog, 1000)).toEqual([{ test: "a person claims and releases", runs: 1000, broken: null }]);
  });

  test("a check of an order that the server does not promise is found", () => {
    // Two people who ask at once have no order between them; this test says Anna comes first without waiting for it.
    const racing = mended.replace(`  ask(pool, 2) as anna
  expect claims[anna].state is Held
  release() as anna
  expect pools[pool].left == 4`, `  session bruno
  ask(pool, 3) as anna
  ask(pool, 3) as bruno
  expect claims[anna].state is Held`);
    expect(new World(load(racing)).runTests()).toEqual([]);
    const [result] = simulate(load(racing), 1000);
    expect(result!.broken?.reason).toContain("expected claims[anna].state is Held");
  });

  test("a stop of the server between two commits keeps what the log holds, and the people of the test", () => {
    const prog = load(mended);
    let world = new World(prog);
    world.autoDeliver = false;
    world.session("anna");
    const pool = world.call("open", "operator", [{ t: "int", n: 4n }], world.operatorId).result!;
    world.call("ask", "anna", [pool, { t: "int", n: 2n }]);
    expect(world.outbox.toArray().map((job) => job.name)).toEqual(["take"]);
    world = world.restarted();
    // The message waits in the outbox read back from the log, and no identity is handed out twice.
    expect(world.outbox.toArray().map((job) => job.name)).toEqual(["take"]);
    expect(world.sessions.get("anna")!.id).not.toEqual(pool);
    world.deliverCrossings();
    world.deliverCrossings();
    expect(world.brokenInvariant()).toBeNull();
  });
});
