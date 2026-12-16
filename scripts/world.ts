// What the runtime of the TypeScript build does with the programs of the conformance suite, written to
// conformance/spec/world.jsonl, which the runtime of another build is held to (docs/foundation-roadmap.md, step B6):
// of each program that compiles, a world with two windows, `anna`'s and `bruno`'s, asked what a server asks of it
// when its windows send their frames: the calls of effects with arguments made at random from the kinds of their
// parameters, a seed's, the clock moved, a screen opened with arguments of its kinds, `back`, a value a window keeps
// set, a flow scrolled, a window hidden and woken, and one connected again from a place in the log; and, after each,
// what each window is sent, as the server sends it. Each line is one step:
// what was asked, what it answered, and the frames. The last line of a program says its state: each shared value,
// and the events of its log. What is asked is written as its bytes (docs/spec/values.md) in hex; what is answered
// too when it is 64 bytes or fewer, and a longer one as its length and the start of its SHA-256, which
// `bun scripts/world.ts --show <file>` prints whole, with the steps of that program.
// `bun scripts/world.ts` writes it; with `--check`, it writes nothing and exits 1 when it is not current.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { Program } from "../src/check/program.ts";
import { resolveProgram } from "../src/package/package.ts";
import { World } from "../src/runtime/world.ts";
import type { Outcome } from "../src/runtime/call/outcome.ts";
import { typeOf } from "../src/value/kind.ts";
import { encode } from "../src/value/codec.ts";
import { anyValue, rec, seededIds, show, vtext, type Value } from "../src/value/value.ts";
import { bytes, IDS, programs, random, valueOf } from "./eval.ts";

const root = join(import.meta.dir, "..");
export const WORLD = join(root, "conformance/spec/world.jsonl");
const CASES = join(root, "conformance/cases");
// How many steps each program is asked, after its windows open.
const STEPS = 40;
// How far the clock is moved, when it is.
const MOVES = [1_000, 60_000, 3_600_000, 86_400_000];
const WINDOWS = ["anna", "bruno"];

// What a step answered: its bytes, or a long one by its length and hash; with `--show`, the value as a person reads it.
let showing = "";
function answered(value: Value): string {
  if (showing) return show(value);
  const bytes = encode(value);
  return bytes.length <= 64 ? Buffer.from(bytes).toString("hex") : `${bytes.length}:${createHash("sha256").update(bytes).digest("hex").slice(0, 24)}`;
}

// An outcome as a value: what a call gave, or why it did not.
function outcomeValue(outcome: Outcome): Value {
  if (outcome.ok) return rec({ k: vtext("done"), result: outcome.result });
  if (outcome.waiting) return rec({ k: vtext("waiting") });
  if (outcome.reject !== undefined) return rec({ k: vtext("rejected"), reject: vtext(outcome.reject) });
  return rec({ k: vtext("failed"), failure: vtext(outcome.failure ?? "") });
}

// Every identity a value holds, so a call is often given one the state knows.
function idsIn(value: Value, into: Value[]) {
  anyValue(value, (item) => {
    if (item.t === "id" && !into.some((known) => known.t === "id" && Buffer.compare(known.b, item.b) === 0)) into.push(item);
    return false;
  });
}

export function worldRecord(): string {
  // What the worlds say in the server's log is not the record's, and not printed.
  const say = console.error;
  console.error = () => {};
  try {
    return record();
  } finally {
    console.error = say;
  }
}

function record(): string {
  const lines: string[] = [];
  for (const file of programs().filter((file) => !showing || file === showing)) {
    const path = join(CASES, file);
    let prog: Program;
    try {
      prog = resolveProgram(readFileSync(path, "utf8"), dirname(path), basename(path));
    } catch {
      continue;
    }
    let seed = 0;
    for (const ch of file) seed = (Math.imul(seed, 31) + ch.charCodeAt(0)) >>> 0;
    let world: World;
    try {
      // Its identities and the name it sends its messages from are a seed's, as the Rust build names them.
      world = new World(prog, undefined, { ids: seededIds(seed), origin: `w${seed}` });
    } catch (err) {
      lines.push(JSON.stringify({ file, error: err instanceof Error ? err.message : String(err) }));
      continue;
    }
    // Half the programs are run as `skelpy dev` runs them, whose patches say their cause.
    world.causes = seed % 2 === 1;
    const draw = random(seed);
    const ids = [...IDS];
    const step = (asked: Record<string, unknown>, run: () => unknown, frames: () => Value[]) => {
      let gave: unknown;
      try {
        const got = run();
        gave = got === undefined ? null : typeof got === "boolean" ? got : answered(got as Value);
      } catch (err) {
        lines.push(JSON.stringify({ file, ...asked, error: err instanceof Error ? err.message : String(err) }));
        return false;
      }
      const sent = frames();
      for (const frame of sent) idsIn(frame, ids);
      lines.push(JSON.stringify({ file, ...asked, gave, frames: sent.map(answered) }));
      return true;
    };
    // The frames of every window, as the server sends them after a commit: each window's patch, in the order the
    // windows came.
    const patches = () => {
      const out: Value[] = [];
      world.fanout(() => {
        for (const name of WINDOWS) if (world.isAwake(name)) out.push(world.snapshot(name, false));
      });
      return out;
    };
    // The patches of the awake windows on a screen, as the server sends them when who is there changed.
    const onScreen = (screen: string) => {
      const out: Value[] = [];
      world.fanout(() => {
        for (const name of WINDOWS) if (world.isAwake(name) && world.screenName(name) === screen) out.push(world.snapshot(name, false));
      });
      return out;
    };
    const arrived = (who: string) => {
      const screen = world.screenName(who);
      world.presenceMoved(who, screen);
      return onScreen(screen);
    };
    const tells = () => {
      const out: Value[] = [];
      while (world.tells.length) {
        const tell = world.tells.shift()!;
        out.push(rec({ k: vtext("tell"), op: vtext(tell.op), arg: vtext(tell.arg), args: { t: "list", xs: tell.args }, who: vtext(tell.who ?? "") }));
      }
      return out;
    };
    let ok = true;
    for (const name of WINDOWS) {
      ok &&= step({ open: name }, () => world.session(name), () => [world.snapshot(name, true)]);
      if (ok) idsIn(world.session(name), ids);
    }
    const effects = [...prog.effects.values()];
    const screens = [...prog.screens.values()];
    let calls = 0;
    for (let n = 0; ok && n < STEPS; n++) {
      const who = WINDOWS[draw(WINDOWS.length)]!;
      const roll = draw(100);
      if (roll < 55 && effects.length > 0) {
        const effect = effects[draw(effects.length)]!;
        const args = effect.params.map((param) => valueOf(prog, param.type, draw, 0, ids));
        if (args.some((arg) => arg === null)) continue;
        // A call as a window makes it: with an id, which is sometimes one it sent before, and kept until its
        // answer is sent, as the server keeps it.
        const id = `c${draw(4) === 0 && calls > 0 ? draw(calls) + 1 : ++calls}`;
        const before = world.log.length;
        let outcome: Outcome | undefined;
        ok = step(
          { call: effect.name, as: who, args: (args as Value[]).map(bytes), id },
          () => {
            outcome = world.call(effect.name, who, args as Value[], undefined, id, undefined, undefined, { keep: true });
            return outcomeValue(outcome);
          },
          () => {
            const out = world.log.length !== before ? patches() : [];
            out.push(...tells());
            if (outcome?.ok) {
              const held = world.log.length;
              world.unlock(outcome.kept);
              if (world.log.length !== held) out.push(...patches());
            }
            return out;
          },
        );
      } else if (roll < 66) {
        // A move that runs the jobs of `every` a few thousand times at most, as a test moves its clock.
        const runs = (ms: number) => prog.everies.reduce((sum, job) => sum + (job.ms > 0 ? ms / job.ms : 0), 0);
        // A job of `after` may schedule another, as often as each few milliseconds: while one waits, the clock moves a
        // second at most.
        const moves = MOVES.filter((ms) => runs(ms) <= 2_000 && (world.pending.length === 0 || ms <= 1_000));
        if (moves.length === 0) continue;
        const ms = moves[draw(moves.length)]!;
        const before = world.log.length;
        ok = step({ advance: ms }, () => world.advance(ms), () => [...(world.log.length !== before ? patches() : []), ...tells()]);
      } else if (roll < 77 && screens.length > 0) {
        const screen = screens[draw(screens.length)]!;
        const args = screen.params.map((param) => valueOf(prog, param.type, draw, 0, ids));
        if (args.some((arg) => arg === null)) continue;
        const tenant = prog.tenant && draw(2) === 0 ? ids[draw(ids.length)] : undefined;
        let moved = false;
        ok = step(
          { go: screen.name, as: who, args: (args as Value[]).map(bytes), ...(tenant ? { tenant: bytes(tenant) } : {}) },
          () => (moved = world.go(who, screen.name, args as Value[], true, tenant)),
          () => [world.snapshot(who, moved)],
        );
      } else if (roll < 80) {
        ok = step({ back: who }, () => world.back(who), () => [world.snapshot(who, true)]);
      } else if (roll < 88) {
        const kept = [...(prog.windows.get(world.screenName(who))?.entries() ?? [])];
        if (kept.length === 0) continue;
        const [name, window] = kept[draw(kept.length)]!;
        const type = typeOf(window.ty);
        const value = type && valueOf(prog, type, draw, 0, ids);
        if (!value || world.windowValueError(who, name, value)) continue;
        ok = step({ assign: name, as: who, value: bytes(value) }, () => world.setLocal(who, name, value), () =>
          world.hasPresence(who, name) ? patches() : [world.snapshot(who, false)],
        );
      } else if (roll < 93) {
        const flows = [...prog.flows.keys()];
        if (flows.length === 0) continue;
        const flow = flows[draw(flows.length)]!;
        const offset = [0, 1, 50, 100, 1000][draw(5)]!;
        ok = step({ scroll: flow, as: who, offset }, () => world.setScroll(who, flow, offset), () => [world.snapshot(who, false)]);
      } else if (!world.isAwake(who)) {
        // A window that wakes is sent what changed while it slept, and is there again for the others on its screen.
        ok = step({ resume: who }, () => world.resume(who), () => arrived(who));
      } else if (roll < 97) {
        // A window that hides is no longer there for the others on its screen.
        ok = step({ suspend: who }, () => world.suspend(who), () => onScreen(world.screenName(who)));
      } else {
        // A window that connects again, as after its connection dropped, from a place in the log it was sent.
        const cursor = BigInt(draw(Number(world.seq) + 2));
        ok = step(
          { reconnect: who, cursor: Number(cursor) },
          () => {
            const sent = world.reconnect(who, cursor);
            world.markCaughtUp(who);
            return sent;
          },
          () => arrived(who),
        );
      }
    }
    lines.push(
      JSON.stringify({
        file,
        state: Object.fromEntries([...world.shared].map(([name, value]) => [name, answered(value)])),
        events: world.log.map((event) =>
          answered(rec({ seq: { t: "int", n: event.seq }, time: { t: "int", n: event.time }, caller: event.caller, name: vtext(event.name), args: event.args, result: event.result, writes: event.writes, schedule: event.schedule, call: vtext(event.call) })),
        ),
      }),
    );
  }
  return `${lines.join("\n")}\n`;
}

if (import.meta.main) {
  if (process.argv[2] === "--show") {
    showing = process.argv[3] ?? "";
    process.stdout.write(worldRecord());
    process.exit(0);
  }
  const text = worldRecord();
  if (process.argv[2] === "--check") {
    let old = "";
    try {
      old = readFileSync(WORLD, "utf8");
    } catch {
      // Said below.
    }
    if (old !== text) {
      console.error(`${WORLD} is not what the runtime gives: run bun scripts/world.ts`);
      process.exit(1);
    }
  } else writeFileSync(WORLD, text);
}
