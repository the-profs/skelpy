// `skelpy test --simulate`: each test of a program run many times, each time with what a server meets between the
// lines of a test, chosen by a seed: messages delayed and delivered in another order, a message delivered twice, the
// clock moving on, and the server stopping and starting again from its log between two commits. After each step,
// every invariant of the program must hold; before each `expect`, the messages that can be delivered are, so a test
// checks what the program ends in and not the order it got there. A seed that breaks a rule is said with the steps
// that led there, and the same seed replays them.
import type { Program } from "../check/program.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import { mapStmtExprs, walkExpr } from "../check/walk.ts";
import { encode } from "../value/codec.ts";
import { readyHeads } from "./journal/crossing.ts";
import { World } from "./world.ts";
import { SimNetwork } from "./network.ts";
import { seededIds } from "../value/value.ts";

export type Broken = { test: string; seed: number; reason: string; trace: string[] };

// A generator of numbers from a seed, the same on every machine and in every build (docs/spec/seed.md): the steps of a
// seed are the steps of its replay. Its arithmetic is of 32 bits.
export function random(seed: number): () => number {
  let state = Math.imul(seed, 2654435761) >>> 0 || 1;
  return () => {
    state ^= state << 13;
    state >>>= 0;
    state ^= state >>> 17;
    state ^= state << 5;
    state >>>= 0;
    return state / 4294967296;
  };
}

// So many deliveries at most before an expect, for a program whose messages never end.
const SETTLE = 10_000;

class Failure extends Error {}

export function simulateTest(prog: Program, test: Item & { k: "test" }, seed: number): Broken | null {
  const roll = random(seed);
  const trace: string[] = [];
  // The identities of the seed, so a replay hands out the same ones.
  let world = new World(prog, undefined, { ids: seededIds(seed) });
  world.autoDeliver = false;
  const env = world.testEnv();
  const holds = (after: string) => {
    const broken = world.brokenInvariant();
    if (broken) throw new Failure(`${broken}, after ${after}`);
  };
  // The state as bytes, to see that a message delivered again changed none of it.
  const state = () => [...prog.shared.keys()].map((name) => {
    const value = world.read(name);
    return value ? Buffer.from(encode(value)).toString("base64") : "";
  }).join(",");

  // One message that can be delivered now, and sometimes the same one again, which must change nothing.
  const deliverOne = (twice: boolean): boolean => {
    const heads = readyHeads(world.outbox.heads(), world.time, (job) => job.kind !== "forget");
    if (!heads.length) return false;
    const job = heads[Math.floor(roll() * heads.length)]!;
    const copy = { ...job, args: [...job.args], elseArgs: [...job.elseArgs], thenArgs: [...job.thenArgs] };
    const done = world.step(job);
    trace.push(`deliver ${job.name} (${job.key})${done === "done" ? "" : `: ${done}`}`);
    holds(`delivering ${job.name}`);
    if (twice && done === "done") {
      const before = state();
      const seq = world.seq;
      world.outbox.add(copy);
      const again = world.step(copy);
      world.outbox.delete(copy);
      trace.push(`deliver ${job.name} (${job.key}) again: ${again}`);
      if (world.seq !== seq || state() !== before) throw new Failure(`${job.name}, delivered twice by its key ${job.key}, changed the state the second time`);
    }
    return true;
  };

  // What a server meets between two lines: each a chance, chosen by the seed.
  const between = () => {
    const steps = Math.floor(roll() * 4);
    for (let i = 0; i < steps; i++) {
      const pick = roll();
      if (pick < 0.55) deliverOne(roll() < 0.15);
      else if (pick < 0.8) {
        // The clock moves on by up to a second; a test that holds a time says it with `at`.
        const ms = 1 + Math.floor(roll() * 1000);
        world.advance(ms);
        trace.push(`the clock moves on ${ms} ms`);
        holds(`the clock moved on`);
      } else {
        world = world.restarted();
        trace.push("the server stops and starts again from its log");
        holds("the server started again");
      }
    }
  };

  // Before a check, every message that can be delivered is, in an order the seed chooses.
  const settle = () => {
    for (let i = 0; i < SETTLE; i++) if (!deliverOne(roll() < 0.1)) return;
    throw new Failure(`the messages did not end after ${SETTLE} deliveries`);
  };

  const run = (stmt: Stmt): void => {
    // `at 1.day { ... }` moves the clock, and its lines are lines of the test, with what happens between them.
    if (stmt.k === "at") {
      between();
      settle();
      world.advance(stmt.ms);
      trace.push(`line ${stmt.span.line}: the clock moves on ${stmt.ms} ms`);
      holds(`line ${stmt.span.line}`);
      for (const inner of stmt.body) run(inner);
      return;
    }
    if (stmt.k === "expect" || stmt.k === "expectFailure" || stmt.k === "expectReject") {
      // A check reads the answer of the call before it, which a stop of the server does not take away.
      if (stmt.k === "expect") settle();
    } else between();
    trace.push(`line ${stmt.span.line}`);
    world.testLine(stmt, env);
    holds(`line ${stmt.span.line}`);
  };

  try {
    for (const stmt of test.body) run(stmt);
    settle();
    return null;
  } catch (err) {
    const reason = err instanceof Error ? err.message : String(err);
    return { test: test.name, seed, reason, trace };
  } finally {
    // The databases a test made are removed with it; the worlds after a restart share them.
    world.removeTestDatabases();
  }
}

// A test run on several nodes of a cluster (docs/design/domains.md): each line runs at a node the seed chooses, as a
// window of that node makes the call, which reaches the node of its domain; between two lines, the network carries
// messages and copies, loses them, delivers them twice, stops a node and starts it again, and leaves a node without
// answer for a while. Before each `expect` every message and copy arrives, and every invariant holds of what each
// node's windows see.
export function simulateClusterTest(prog: Program, test: Item & { k: "test" }, seed: number, count: number): Broken | null {
  const run = clusterRun(prog, test, seed, count);
  return run.reason === null ? null : { test: test.name, seed, reason: run.reason, trace: run.trace };
}

// A run of a test on a cluster: why it broke, or null, and the steps it took.
export function clusterRun(prog: Program, test: Item & { k: "test" }, seed: number, count: number): { reason: string | null; trace: string[] } {
  const roll = random(seed);
  const names = Array.from({ length: count }, (_, i) => String.fromCharCode(97 + i));
  const net = new SimNetwork(prog, names, roll, (node) => seededIds((Math.imul(seed, 31) + node.charCodeAt(0)) >>> 0));
  const trace = net.trace;
  const env = net.node(names[0]!).testEnv();
  // Where the last line that called ran, and where what it called ran; and the node of each person's window.
  let at = names[0]!;
  let ran = at;
  const windows = new Map<string, string>();
  const holds = (after: string) => {
    for (const name of names) {
      const broken = net.node(name).brokenInvariant(true);
      if (broken) throw new Failure(`${broken} at node ${name}, after ${after}`);
    }
  };
  const between = () => {
    const steps = Math.floor(roll() * 6);
    for (let i = 0; i < steps; i++) {
      if (roll() < 0.15) {
        const ms = 1 + Math.floor(roll() * 1000);
        for (const name of names) net.node(name).advance(ms);
        trace.push(`the clocks move on ${ms} ms`);
      } else net.step();
    }
  };
  const settle = (after: string) => {
    net.settle(SETTLE);
    holds(after);
  };
  const run = (stmt: Stmt): void => {
    if (stmt.k === "at") {
      between();
      settle(`line ${stmt.span.line}`);
      for (const name of names) net.node(name).advance(stmt.ms);
      trace.push(`line ${stmt.span.line}: the clocks move on ${stmt.ms} ms`);
      for (const inner of stmt.body) run(inner);
      return;
    }
    // A check of an answer reads it where the call before it was made, and a check of the state where the call ran,
    // whose log `history` reads. A person's window stays on the node it opened at, chosen by the seed, and a line of
    // no person runs at a node of the seed.
    const person = personOf(stmt);
    const chosen = () => names[Math.floor(roll() * names.length)]!;
    const where = stmt.k === "expect" ? ran : stmt.k === "expectFailure" || stmt.k === "expectReject" ? at : person ? (windows.get(person) ?? chosen()) : chosen();
    if (person && person !== "operator") windows.set(person, where);
    if (stmt.k === "expect") settle(`the lines before line ${stmt.span.line}`);
    else if (stmt.k !== "expectFailure" && stmt.k !== "expectReject") {
      between();
      at = where;
    }
    trace.push(`line ${stmt.span.line} at node ${where}`);
    net.ranOn = null;
    net.node(where).testLine(stmt, env);
    if (stmt.k !== "expect" && stmt.k !== "expectFailure" && stmt.k !== "expectReject") ran = net.ranOn ?? where;
  };
  try {
    for (const stmt of test.body) run(stmt);
    settle("the last line");
    return { reason: null, trace: [...trace] };
  } catch (err) {
    return { reason: err instanceof Error ? err.message : String(err), trace: [...trace] };
  } finally {
    for (const name of names) net.node(name).removeTestDatabases();
  }
}

// The person a test's line is a window of: the session it opens or closes, or the one a call of it is made as.
function personOf(stmt: Stmt): string | null {
  if (stmt.k === "session" || stmt.k === "close") return stmt.name;
  if (stmt.k === "call" && stmt.as) return stmt.as;
  let found: string | null = null;
  mapStmtExprs(stmt, (e) => {
    walkExpr(e, (inner) => {
      if (!found && inner.k === "call" && inner.as) found = inner.as;
    });
    return e;
  });
  return found;
}

export type Simulated = { test: string; runs: number; broken: Broken | null };

// Each test, `runs` times, from the seed `from`, on one server or on `nodes` nodes; a test stops at the first seed
// that breaks it.
export function simulate(prog: Program, runs: number, from = 1, nodes = 1): Simulated[] {
  return prog.tests.map((test) => {
    for (let i = 0; i < runs; i++) {
      const broken = nodes > 1 ? simulateClusterTest(prog, test, from + i, nodes) : simulateTest(prog, test, from + i);
      if (broken) return { test: test.name, runs: i + 1, broken };
    }
    return { test: test.name, runs, broken: null };
  });
}
