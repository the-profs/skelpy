// `skelpy test --simulate`: each test of a program run many times, each time with what a server meets between the
// lines of a test, chosen by a seed: messages delayed and delivered in another order, a message delivered twice, the
// clock moving on, and the server stopping and starting again from its log between two commits. After each step,
// every invariant of the program must hold; before each `expect`, the messages that can be delivered are, so a test
// checks what the program ends in and not the order it got there. A seed that breaks a rule is said with the steps
// that led there, and the same seed replays them.
import type { Program } from "../check/program.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import { encode } from "../value/codec.ts";
import { readyHeads } from "./journal/crossing.ts";
import { World } from "./world.ts";
import { seededIds } from "../value/value.ts";

export type Broken = { test: string; seed: number; reason: string; trace: string[] };

// A generator of numbers from a seed, the same on every machine: the steps of a seed are the steps of its replay.
function random(seed: number): () => number {
  let state = (seed * 2654435761) >>> 0 || 1;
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
    const heads = readyHeads(world.outbox, world.time, (job) => job.kind !== "forget");
    if (!heads.length) return false;
    const job = heads[Math.floor(roll() * heads.length)]!;
    const copy = { ...job, args: [...job.args], elseArgs: [...job.elseArgs], thenArgs: [...job.thenArgs] };
    const done = world.step(world.outbox.indexOf(job));
    trace.push(`deliver ${job.name} (${job.key})${done === "done" ? "" : `: ${done}`}`);
    holds(`delivering ${job.name}`);
    if (twice && done === "done") {
      const before = state();
      const seq = world.seq;
      world.outbox.push(copy);
      const again = world.step(world.outbox.indexOf(copy));
      world.outbox = world.outbox.filter((item) => item !== copy);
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

export type Simulated = { test: string; runs: number; broken: Broken | null };

// Each test, `runs` times, from the seed `from`; a test stops at the first seed that breaks it.
export function simulate(prog: Program, runs: number, from = 1): Simulated[] {
  return prog.tests.map((test) => {
    for (let i = 0; i < runs; i++) {
      const broken = simulateTest(prog, test, from + i);
      if (broken) return { test: test.name, runs: i + 1, broken };
    }
    return { test: test.name, runs, broken: null };
  });
}
