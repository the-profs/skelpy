import { describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { attachLog, keysPath, readLogBytes, type StoreKind } from "../src/log/disk.ts";
import { argsHash, frame, LOG_FORMAT } from "../src/log/log.ts";
import { fileKeys } from "../src/log/keys.ts";
import { World } from "../src/runtime/world.ts";
import { load, serveMoved } from "./helpers.ts";

import { decode, encode } from "../src/value/codec.ts";
import { field, idKey, NONE, rec, seededIds, vint, vtext, type Value } from "../src/value/value.ts";

const source = `
  record Note { id: Id, body: Text }
  shared notes = []
  effect write(body: Text) {
    allow anyone
    notes[caller] <- Note { id: caller, body: body }
  }
  effect add(body: Text) {
    allow anyone
    let n = Id.new()
    notes[n] <- Note { id: n, body: body }
  }
  screen Page { text "x" }
`;

function inDir<T>(use: (path: string) => T): T {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-durable-"));
  const path = join(dir, "app.sky.log");
  try {
    return use(path);
  } finally {
    // A file that is open cannot be removed on Windows.
    for (const world of everyone.get(path) ?? []) world.closeLog?.();
    everyone.delete(path);
    opened.delete(path);
    rmSync(dir, { recursive: true, force: true });
  }
}

// Every world that was made on a file, so that the file is let go of before it is removed.
const everyone = new Map<string, World[]>();
function track(path: string, world: World): World {
  everyone.set(path, [...(everyone.get(path) ?? []), world]);
  return world;
}

// A server that is started again is a process that ended, so the file is let go of first.
const opened = new Map<string, World>();
// A world opened on the log at the path. Two worlds compared hand out the same identities when given the same
// seed's: identities are random, and a seed's are the same for the same count.
function open(path: string, store?: StoreKind, ids?: (n: number) => Value): World {
  opened.get(path)?.closeLog?.();
  const world = track(path, new World(load(source), undefined, { ids }));
  attachLog(world, path, { store });
  opened.set(path, world);
  return world;
}

const rows = (world: World): Value[] => {
  const notes = world.read("notes");
  return notes?.t === "list" ? notes.xs : [];
};

// What a log holds on disk, in whichever form: a database's file and its write-ahead log, or the file.
function rawLog(path: string): string {
  const fs = require("fs");
  const parts = [path, `${path}-wal`].filter((p) => fs.existsSync(p)).map((p) => fs.readFileSync(p).toString("latin1"));
  return parts.join("");
}

describe("who someone is, and what was handed out, survive a restart", () => {
  test("a person who came after the first commit is the same person after a restart", () => {
    inDir((path) => {
      const first = open(path);
      first.bind("w1", "token-a");
      first.call("write", "w1", [vtext("a")]);
      const b = first.bind("w2", "token-b");
      first.call("write", "w2", [vtext("b")]);
      first.flush?.();
      const again = open(path);
      expect(again.bind("w3", "token-b")).toEqual(b);
      expect(rows(again).length).toBe(2);
    });
  });

  test("a new person after a restart is not one who was here before", () => {
    inDir((path) => {
      const first = open(path);
      first.bind("w1", "token-a");
      first.call("write", "w1", [vtext("a")]);
      const b = first.bind("w2", "token-b");
      first.call("write", "w2", [vtext("secret of b")]);
      first.flush?.();
      const again = open(path);
      const c = again.bind("w3", "token-c");
      expect(c).not.toEqual(b);
      again.call("write", "w3", [vtext("c")]);
      expect(rows(again).length).toBe(3);
    });
  });

  test("an identity made inside an effect is not made again after a restart", () => {
    inDir((path) => {
      const first = open(path);
      first.bind("w1", "token-a");
      for (const body of ["one", "two", "three"]) first.call("add", "w1", [vtext(body)]);
      first.flush?.();
      const again = open(path);
      again.bind("w2", "token-a");
      again.call("add", "w2", [vtext("four")]);
      expect(rows(again).length).toBe(4);
    });
  });

  test("it holds through several restarts, with people coming between them", () => {
    inDir((path) => {
      let world = open(path);
      const seen = new Set<string>();
      for (let round = 0; round < 4; round++) {
        for (let person = 0; person < 3; person++) {
          const id = world.bind(`w${round}-${person}`, `token-${round}-${person}`);
          expect(seen.has(JSON.stringify(id))).toBe(false);
          seen.add(JSON.stringify(id));
          world.call("write", `w${round}-${person}`, [vtext(`${round}-${person}`)]);
          world.call("add", `w${round}-${person}`, [vtext("extra")]);
        }
        world.flush?.();
        world = open(path);
      }
      expect(rows(world).length).toBe(4 * 3 * 2);
    });
  });

  test("the numbering and the clock go on from the last commit, not from the last time the file was written whole", () => {
    inDir((path) => {
      let world = open(path);
      world.bind("w", "token-a");
      for (let round = 0; round < 3; round++) {
        for (let i = 0; i < 4; i++) world.call("write", "w", [vtext(`${round}-${i}`)]);
        world.flush?.();
        world = open(path);
        world.bind("w", "token-a");
      }
      world.call("write", "w", [vtext("last")]);
      const seqs = world.log.map((event) => event.seq);
      expect(seqs).toEqual(seqs.map((_, i) => BigInt(i + 1)));
      const times = world.log.map((event) => event.time);
      expect(times).toEqual([...times].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0)));
      expect(new Set(times).size).toBe(times.length);
    });
  });

  test("a token is not written down, and a log is no way in", () => {
    inDir((path) => {
      const first = open(path);
      first.bind("w1", "token-in-a-cookie");
      first.call("write", "w1", [vtext("a")]);
      first.bind("w2", "another-token");
      first.call("write", "w2", [vtext("b")]);
      first.flush?.();
      const text = rawLog(path);
      expect(text).not.toContain("token-in-a-cookie");
      expect(text).not.toContain("another-token");
    });
  });

  test("a person at the end of the log, cut short by a crash, costs nothing but their place", () => {
    inDir((path) => {
      // The file of 0.3, whose frames a crash can cut.
      const first = open(path, "file");
      first.bind("w1", "token-a");
      first.call("write", "w1", [vtext("a")]);
      first.bind("w2", "token-b");
      first.flush?.();
      const bytes = new Uint8Array(readFileSync(path));
      const cut = bytes.subarray(0, bytes.length - 5);
      const again = new World(load(source));
      again.loadLog(cut);
      expect(rows(again).length).toBe(1);
      // The person whose frame was cut is a stranger again, which loses nothing: they had done nothing yet.
      expect(again.bind("w3", "token-c")).not.toEqual(again.bind("w4", "token-a"));
    });
  });
});

// A log written before tokens were hashed and before each commit said what was handed out: the tokens are in
// the header as they were, and no event has `next`.
function oldLog(world: World, tokens: Record<string, Value>): Uint8Array {
  const root = decode(world.exportLog()) as { t: "rec"; f: [string, Value][] };
  const bare = (event: Value) => rec(Object.fromEntries((event as { t: "rec"; f: [string, Value][] }).f.filter(([key]) => key !== "next")));
  const events = (field(root, "events") as { t: "list"; xs: Value[] }).xs.map(bare);
  const fields = Object.fromEntries(root.f.map(([key, value]) => [key, key === "accounts" ? rec(tokens) : key === "events" ? { t: "list" as const, xs: events } : value]));
  return encode(rec(fields));
}

describe("a log from before this was kept", () => {
  test("it opens, its tokens are put away, and no identity is handed out twice", () => {
    const world = new World(load(source));
    const a = world.bind("w1", "token-a");
    world.call("write", "w1", [vtext("a")]);
    const b = world.bind("w2", "token-b");
    world.call("write", "w2", [vtext("b")]);
    for (const body of ["one", "two"]) world.call("add", "w1", [vtext(body)]);
    // The header of an old log knew only the first person, and its counter was behind.
    const old = oldLog(world, { "token-a": a });
    const again = new World(load(source));
    again.loadLog(old);
    expect(again.bind("w3", "token-a")).toEqual(a);
    const c = again.bind("w4", "token-c");
    expect(c).not.toEqual(a);
    expect(c).not.toEqual(b);
    again.call("add", "w3", [vtext("three")]);
    again.call("add", "w4", [vtext("four")]);
    expect(rows(again).length).toBe(world.read("notes")!.t === "list" ? (world.read("notes") as { xs: Value[] }).xs.length + 2 : -1);
  });
});

describe("a gate added to a program that has a log", () => {
  const plain = `
    shared n = 0
    effect bump() { allow anyone\n n <- n + 1 }
    screen Page { text "{n}" }
  `;
  const gated = `
    secret stripe_secret = env("STRIPE_SECRET")
    gate stripe secret stripe_secret key event: Text {
      settled()
    }
    effect settled() { allow caller == stripe\n n <- n + 10 }
    shared n = 0
    effect bump() { allow anyone\n n <- n + 1 }
    screen Page { text "{n}" }
  `;

  test("is not a person who was already here", () => {
    inDir((path) => {
      const old = track(path, new World(load(plain)));
      attachLog(old, path);
      const people = ["a", "b", "c"].map((name) => old.bind(`w-${name}`, `token-${name}`));
      old.call("bump", "w-a", []);
      old.flush?.();
      old.closeLog?.();
      const world = track(path, new World(load(gated)));
      attachLog(world, path);
      const gate = world.gateIds.get("stripe")!;
      for (const person of people) expect(person).not.toEqual(gate);
      const fresh = world.bind("w-d", "token-d");
      expect(fresh).not.toEqual(gate);
    });
  });

  test("is the same caller after every restart", () => {
    inDir((path) => {
      const old = track(path, new World(load(plain)));
      attachLog(old, path);
      old.bind("w", "token");
      old.call("bump", "w", []);
      old.flush?.();
      old.closeLog?.();
      let last: World | null = null;
      const open2 = () => {
        last?.closeLog?.();
        const world = track(path, new World(load(gated)));
        attachLog(world, path);
        last = world;
        return world;
      };
      const second = open2();
      const gate = second.gateIds.get("stripe");
      second.bind("w", "token");
      second.call("bump", "w", []);
      second.flush?.();
      const third = open2();
      expect(third.gateIds.get("stripe")).toEqual(gate);
    });
  });
});

// Whatever a restart does, it does not change what the program is: the same calls, with the server stopped and
// started between them at random, leave the same rows, with the same identities, as the same calls without.
describe("a restart is not an event", () => {
  const lcg = (seed: number) => () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 2 ** 32;
  };

  for (let seed = 1; seed <= Number(process.env.SKELPY_SEEDS ?? 25); seed++) {
    test(`random people, calls, and restarts, seed ${seed}`, () => {
      inDir((path) => {
        const roll = lcg(seed);
        const steady = new World(load(source), undefined, { ids: seededIds(seed) });
        let restarted = open(path, undefined, seededIds(seed));
        const people: string[] = [];
        for (let step = 0; step < 80; step++) {
          const pick = roll();
          if (pick < 0.2 || people.length === 0) {
            const token = `token-${people.length}`;
            people.push(token);
            expect(restarted.bind(`w${step}`, token)).toEqual(steady.bind(`w${step}`, token));
          } else if (pick < 0.85) {
            const token = people[Math.floor(roll() * people.length)]!;
            const name = `again-${step}`;
            expect(restarted.bind(name, token)).toEqual(steady.bind(name, token));
            const effect = roll() < 0.5 ? "write" : "add";
            const a = steady.call(effect, name, [vtext(`s${step}`)]);
            const b = restarted.call(effect, name, [vtext(`s${step}`)]);
            expect(b.ok).toBe(a.ok);
          } else {
            restarted.flush?.();
            restarted = open(path, undefined, seededIds(seed));
          }
        }
        expect(restarted.read("notes")).toEqual(steady.read("notes"));
        expect(restarted.log.map((event) => event.seq)).toEqual(steady.log.map((event) => event.seq));
      });
      // Each call waits for its write to reach the disk, and each restart opens the log: about 60 writes and a dozen
      // opens, which take 20 ms here and up to 8 s on the Windows machines of CI. The test is of what is read back,
      // not of the disk's speed.
    }, 30_000);
  }
});

describe("a log that a newer skelpy wrote", () => {
  const rooted = (change: (pairs: [string, Value][]) => [string, Value][]): Uint8Array => {
    const world = new World(load(source));
    world.call("add", "anna", [vtext("kept")]);
    const written = decode(world.exportLog()) as { f: [string, Value][] };
    return encode(rec(Object.fromEntries(change(written.f))));
  };

  test("is not read as a damaged one, and says what to do", () => {
    const written = decode(rooted((pairs) => pairs));
    expect(field(written, "format")).toEqual({ t: "int", n: BigInt(LOG_FORMAT) });
    const raised = (format: bigint) => rooted((pairs) => pairs.map(([key, value]) => [key, key === "format" ? ({ t: "int", n: format } as Value) : value]));
    expect(() => new World(load(source)).loadLog(raised(BigInt(LOG_FORMAT)))).not.toThrow();
    expect(() => new World(load(source)).loadLog(raised(99n))).toThrow(new RegExp(`newer skelpy \\(log format 99, and this one reads up to ${LOG_FORMAT}\\)`));
  });

  test("a log of 0.2.0 has no format and is read", () => {
    const old = rooted((pairs) => pairs.filter(([key]) => key !== "format"));
    expect(() => new World(load(source)).loadLog(old)).not.toThrow();
  });
});

describe("time is the server's clock", () => {
  const program = `
    record Hold {
      id: Id
      made: Time
    }
    shared holds: List[Hold] = []
    shared ticks = 0
    shared expired = 0
    effect hold() {
      allow anyone
      holds[caller] <- Hold { id: caller, made: now }
      after 10.min expire()
    }
    effect expire() {
      allow caller == clock
      expired <- expired + 1
    }
    effect tick() {
      allow caller == clock
      ticks <- ticks + 1
    }
    pure old(h: Hold, t: Time) -> Bool { h.made + 10.min < t }
    every 1.min { tick() }
    screen Page { text "{ticks}" }
  `;

  test("an event has the clock's time, and now is that time", () => {
    let clock = 1_800_000_000_000n;
    const w = new World(load(program));
    w.startClock(() => clock);
    w.session("anna");
    w.call("hold", "anna", []);
    expect(w.log.at(-1)!.time).toBe(clock);
    const held = w.read("holds") as { xs: Value[] };
    expect(held.xs[0]!.t === "rec" && held.xs[0]!.f.find(([key]) => key === "made")![1]).toEqual(vint(clock));
    // The clock may stand still or go back; an event is still later than the one before it.
    w.call("hold", "anna", []);
    expect(w.log.at(-1)!.time).toBe(clock + 1n);
    clock += 60_000n;
    expect(w.nextDue()).toBe(1_800_000_060_000n);
  });

  test("what falls due runs when the clock reaches it, and missed periods run once", () => {
    let clock = 1_800_000_000_000n;
    const w = new World(load(program));
    w.startClock(() => clock);
    w.session("anna");
    w.call("hold", "anna", []);
    clock += 10n * 60_000n + 1n;
    w.tick(clock);
    expect(w.read("expired")).toEqual(vint(1));
    expect(w.read("ticks")).toEqual(vint(10));
    // A server that was down for a day runs the tick it missed once, not 1440 times.
    const day = clock + 86_400_000n;
    w.startClock(() => day);
    w.tick(day);
    expect(w.read("ticks")).toEqual(vint(11));
  });
});

describe("a running server keeps time", () => {
  test("every fires on its own, and the event has the wall time", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-clock-"));
    const file = join(dir, "app.sky");
    const source = `shared ticks = 0\neffect tick() {\n allow caller == clock\n ticks <- ticks + 1\n}\nevery 1.s { tick() }\nscreen Page { text "{ticks}" }\n`;
    await Bun.write(file, source);
    const started = BigInt(Date.now());
    const server = serveMoved(source, { file, port: 0 });
    // The first tick is awaited as it lands in the log, and not for a fixed time, so a slow machine only waits longer.
    const log = `${file}.log`;
    const size = () => (existsSync(log) ? statSync(log).size : 0);
    const empty = size();
    for (let i = 0; i < 200 && size() === empty; i++) await new Promise((resolve) => setTimeout(resolve, 50));
    server.stop(true);
    const again = new World(load(source));
    attachLog(again, `${file}.log`);
    again.closeLog?.();
    const ticks = again.read("ticks");
    expect(ticks?.t === "int" && ticks.n >= 1n).toBe(true);
    expect(again.log[0]!.time >= started).toBe(true);
    expect(again.log[0]!.time <= BigInt(Date.now())).toBe(true);
    rmSync(dir, { recursive: true, force: true });
  });
});

describe("a job that cannot be done holds back only itself", () => {
  test("a message that keeps failing does not hold back the messages of others", () => {
    const w = new World(load(`
      shared credits = 0
      effect send(n: Int) {
        allow anyone
        after 0.ms apply(n) key n else undo(n)
      }
      effect apply(n: Int) {
        allow caller == clock
        if n == 13 {
          reject "unlucky"
        }
        credits <- credits + n
      }
      effect undo(n: Int) {
        allow caller == clock
        if n == 13 {
          reject "still unlucky"
        }
        credits <- credits - 0
      }
      screen Page { text "{credits}" }
    `));
    w.session("mallory");
    w.session("anna");
    w.call("send", "mallory", [vint(13)]);
    w.call("send", "anna", [vint(5)]);
    w.advance(10_000);
    expect(w.read("credits")).toEqual(vint(5));
    expect(w.outbox.toArray().map((job) => job.key)).toEqual(["apply|i:13"]);
    expect(w.logs.some((line) => line.includes("tried again"))).toBe(true);
  });

  test("a job the clock ran and that was refused is done after a restart too", () => {
    const source = `
      shared n = 0
      shared open = true
      effect hold() {
        allow anyone
        after 1.min expire()
      }
      effect shut() {
        allow anyone
        open <- false
      }
      effect expire() {
        allow caller == clock
        if not open {
          reject "closed"
        }
        n <- n + 1
      }
      screen Page { text "{n}" }
    `;
    const w = new World(load(source));
    w.session("anna");
    w.call("hold", "anna", []);
    w.call("shut", "anna", []);
    w.advance(120_000);
    expect(w.pending).toHaveLength(0);
    expect(w.log.at(-1)!.name).toBe("expire");
    const again = new World(load(source));
    again.loadLog(w.exportLog());
    expect(again.pending).toHaveLength(0);
  });
});

describe("forget reaches what was made from a person's value", () => {
  test("the hash of a crossing holds a person's value only under their key, and forget deletes the key", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-hash-"));
    const path = join(dir, "app.sky.log");
    const w = new World(load(`
      record Note {
        id: Id
        personal body of id: Text
      }
      message Copy(Note) {
        allow anyone
        id
        body
      }
      shared notes: List[Note] = []
      shared slips = []
      effect keep(personal body of caller: Text) {
        allow anyone
        notes[caller] <- Note { id: caller, body: body }
        after 0.ms file(caller, Copy(notes[caller])) key caller else file(caller, Copy(notes[caller]))
      }
      effect file(id: Id, copy: Copy) {
        allow caller == clock
        slips[id] <- copy
      }
      effect forget_me() {
        allow anyone
        forget caller
      }
      screen Page { text "x" }
    `));
    attachLog(w, path);
    w.autoDeliver = false;
    w.bind("anna", "t-anna");
    w.flush?.();
    w.call("keep", "anna", [vtext("555-0142")]);
    w.flush?.();
    const op = (w.log.at(-1)!.schedule as { xs: Value[] }).xs[0]!;
    const args = (field(op, "args") as { xs: Value[] }).xs;
    const stored = (field(op, "hash") as { s: string }).s;
    // A hash of the value itself could be found again by guessing it; the stored one is sealed with anna's key, which
    // is kept beside the log and not in it.
    expect(stored).not.toBe(argsHash(args));
    const anna = idKey(w.session("anna"));
    const key = w.keys.get(anna)!;
    expect(rawLog(path).includes(key)).toBe(false);
    expect(rawLog(keysPath(path)).includes(key)).toBe(true);
    expect(rawLog(path).includes("555-0142")).toBe(false);
    w.call("forget_me", "anna");
    w.flush?.();
    expect(rawLog(path).includes("555-0142")).toBe(false);
    expect(w.keys.get(anna)).toBeUndefined();
    expect(rawLog(keysPath(path)).includes(key)).toBe(false);
    w.closeLog?.();
    rmSync(dir, { recursive: true, force: true });
  });
});

describe("skelpy forget", () => {
  test("forgets a person in the log on disk, and refuses what is not an Id", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-forget-"));
    const sky = join(dir, "app.sky");
    const source = `record Member {\n id: Id\n personal name of id: Text\n}\nshared members: List[Member] = []\neffect join(personal name of caller: Text) {\n allow anyone\n members[caller] <- Member { id: caller, name: name }\n}\n`;
    writeFileSync(sky, source);
    const w = new World(load(source));
    attachLog(w, `${sky}.log`);
    const anna = w.bind("anna", "t-anna");
    w.call("join", "anna", [vtext("Anna Private")]);
    w.flush?.();
    w.closeLog?.();
    // The log holds her name sealed with her key, which is beside it.
    expect(rawLog(`${sky}.log`)).not.toContain("Anna Private");
    const key = fileKeys(keysPath(`${sky}.log`));
    const hexKey = key.get(idKey(anna))!;
    key.close();
    expect(rawLog(keysPath(`${sky}.log`))).toContain(hexKey);
    const cli = (...args: string[]) => Bun.spawnSync([process.execPath, join(import.meta.dir, "../src/serve/cli.ts"), ...args], { stdout: "pipe", stderr: "pipe" });
    const hex = Buffer.from((anna as { b: Uint8Array }).b).toString("hex");
    expect(cli("forget", "ab", sky).exitCode).toBe(1);
    const done = cli("forget", hex, sky);
    expect(done.stdout.toString()).toContain("forgotten");
    expect(rawLog(keysPath(`${sky}.log`))).not.toContain(hexKey);
    rmSync(dir, { recursive: true, force: true });
  });
});

describe("skelpy forget and a service that deletes a person", () => {
  test("says forgotten here and names the service until it has said it deleted the person", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-forget-"));
    const sky = join(dir, "app.sky");
    // A service on this machine that does not answer: its delete is tried again, and the person is not forgotten yet.
    const source = `purpose support "Answering"\nrecord Member {\n id: Id\n personal name of id: Text for support\n}\nshared members: List[Member] = []\nsecret crm = http("http://127.0.0.1:9", env("CRM_TOKEN")) forget "/people/{id}"\neffect join(personal name of caller: Text) for support {\n allow anyone\n members[caller] <- Member { id: caller, name: name }\n}\neffect share(personal name of caller: Text) for support {\n allow anyone\n let said = crm.post("/people", name) for support\n}\n`;
    writeFileSync(sky, source);
    const w = new World(load(source));
    attachLog(w, `${sky}.log`);
    const anna = w.bind("anna", "t-anna");
    w.call("join", "anna", [vtext("Anna Private")]);
    w.flush?.();
    w.closeLog?.();
    const hex = Buffer.from((anna as { b: Uint8Array }).b).toString("hex");
    const done = Bun.spawnSync([process.execPath, join(import.meta.dir, "../src/serve/cli.ts"), "forget", hex, sky], { stdout: "pipe", stderr: "pipe", env: { ...process.env, CRM_TOKEN: "t" } });
    expect(done.exitCode).toBe(0);
    expect(done.stdout.toString()).toContain("forgotten here; crm has not yet said it deleted the person, and the server asks again until it does");
    // The delete waits in the log, for the server to send.
    const again = new World(load(source));
    attachLog(again, `${sky}.log`);
    expect(again.erasing(anna)).toEqual(["crm"]);
    expect(again.forgotten(anna)).toBe(false);
    again.closeLog?.();
    rmSync(dir, { recursive: true, force: true });
  }, 30_000);
});

describe("a log has one writer", () => {
  test("a second writer is refused, and a command asks the server that holds the log", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-writer-"));
    const sky = join(dir, "app.sky");
    const source = `shared n = 0\neffect add(k: Int) {\n allow anyone\n n <- n + k\n}\nscreen Page { text "{n}" }\n`;
    writeFileSync(sky, source);
    const server = serveMoved(source, { file: sky, port: 0 });
    try {
      expect(() => attachLog(new World(load(source)), `${sky}.log`)).toThrow(/is open in process/);
      const cli = (...args: string[]) => Bun.spawn([process.execPath, join(import.meta.dir, "../src/serve/cli.ts"), ...args], { stdout: "pipe", stderr: "pipe" });
      const call = cli("call", "add", sky, "100");
      expect(await call.exited).toBe(0);
      expect(await new Response(call.stdout).text()).toContain("ok");
      const copy = cli("copy", sky, join(dir, "backup.log"));
      expect(await copy.exited).toBe(0);
    } finally {
      server.stop(true);
    }
    const again = new World(load(source));
    again.loadLog(readLogBytes(`${sky}.log`));
    expect(again.read("n")).toEqual(vint(100));
    const backup = new World(load(source));
    backup.loadLog(readLogBytes(join(dir, "backup.log")));
    expect(backup.read("n")).toEqual(vint(100));
    rmSync(dir, { recursive: true, force: true });
  });
});

describe("a message that cannot run yet is not one that failed", () => {
  test("a message whose row is held waits, and does not go to its else", () => {
    const w = new World(load(`
      record Acct {
        id: Id
        bal: Int
        undone: Int
      }
      shared accts: List[Acct] = []
      effect open() {
        allow anyone
        accts[caller] <- Acct { id: caller, bal: 0, undone: 0 }
      }
      effect pay(n: Int) {
        allow anyone
        accts[caller].bal <- n
        let k = Id.new()
        after 0.ms credit(caller, n) key k else undo(caller)
      }
      effect credit(who: Id, n: Int) {
        allow caller == clock
        if accts[who] is some(a) {
          accts[who].bal <- a.bal + n
        }
      }
      effect undo(who: Id) {
        allow caller == clock
        if accts[who] is some(a) {
          accts[who].undone <- a.undone + 1
        }
      }
      screen Page { text "x" }
    `));
    w.session("anna");
    w.call("open", "anna", []);
    const kept = w.call("pay", "anna", [vint(5)], undefined, "p1", undefined, undefined, { keep: true });
    // The row is still held by the call that sent the message, as a window's call is until its answer is sent.
    w.deliverCrossings();
    expect(w.log.map((event) => event.name)).toEqual(["open", "pay"]);
    w.unlock(kept.ok ? kept.kept : undefined);
    expect(w.log.map((event) => event.name)).toEqual(["open", "pay", "credit"]);
    const row = (w.read("accts") as { xs: Value[] }).xs[0]!;
    expect(field(row, "bal")).toEqual(vint(10));
    expect(field(row, "undone")).toEqual(vint(0));
  });
});

describe("what a log holds follows the records of the program", () => {
  const v1 = `record Order {\n id: Id\n cents: Int\n}\nshared orders: List[Order] = []\neffect add(n: Int) {\n allow anyone\n orders[caller] <- Order { id: caller, cents: n }\n}\nscreen Page { text "x" }\n`;

  test("a record that changes its fields without a migration is refused when the log is opened", () => {
    const w = new World(load(v1));
    w.call("add", "anna", [vint(5)]);
    const bytes = w.exportLog();
    const changed = v1.replace("cents: Int", "cents: Int\n tier: Int").replace("cents: n }", "cents: n, tier: 0 }");
    expect(() => new World(load(changed)).loadLog(bytes)).toThrow(/record Order adds tier: Int without a migration/);
  });

});

describe("a frame is valid in its place only", () => {
  test("a whole frame typed into a text of a cut record is not taken for one that follows it", () => {
    const source = `shared note = ""\neffect say(t: Text) {\n allow anyone\n note <- t\n}\nscreen Page { text "x" }\n`;
    const dir = mkdtempSync(join(tmpdir(), "skelpy-frame-"));
    const path = join(dir, "app.sky.log");
    const w = new World(load(source));
    attachLog(w, path, { store: "file" });
    w.call("say", "anna", [vtext("first")]);
    w.flush?.();
    const good = new Uint8Array(readFileSync(path));
    // What a person can type: the bytes of a frame that sums right without the salt, which no window knows.
    // Its bytes are all below 128, so they are the same bytes in the log as in the text.
    let fake: Uint8Array = new Uint8Array();
    for (let n = 0; ; n++) {
      fake = frame(encode(rec({ k: vtext("account"), token: vtext(`x${n}`), id: vint(1), next: vint(2) })));
      if (fake.every((byte) => byte < 128)) break;
    }
    w.call("say", "anna", [vtext(`aaaa${Buffer.from(fake).toString("latin1")}bbbb`)]);
    w.flush?.();
    w.closeLog?.();
    const whole = new Uint8Array(readFileSync(path));
    rmSync(dir, { recursive: true, force: true });
    // The last record is cut in the middle of the text, after the bytes of the fake frame.
    const cut = whole.subarray(0, whole.length - 6);
    const again = new World(load(source));
    expect(() => again.loadLog(cut)).not.toThrow();
    expect(again.read("note")).toEqual(vtext("first"));
    expect(good.length).toBeLessThan(cut.length);
  });
});

describe("an operator acts on a server from elsewhere", () => {
  test("skelpy call --remote signs the call, and a stamp made for other arguments or used twice is refused", async () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-remote-"));
    const sky = join(dir, "app.sky");
    const source = `shared n = 0\neffect add(k: Int) {\n allow caller == operator\n n <- n + k\n}\nscreen Page { text "{n}" }\n`;
    writeFileSync(sky, source);
    writeFileSync(join(dir, "sky.operator.json"), JSON.stringify({ keys: [{ id: "op", secret: "s3cret", active: true }] }));
    const server = serveMoved(source, { file: sky, port: 0 });
    try {
      const run = (env: Record<string, string>, ...args: string[]) => Bun.spawn([process.execPath, join(import.meta.dir, "../src/serve/cli.ts"), ...args], { env: { ...process.env, ...env }, stdout: "pipe", stderr: "pipe" });
      const good = run({ SKELPY_OPERATOR_KEY: "s3cret", SKELPY_OPERATOR_KEY_ID: "op" }, "call", "add", sky, "5", "--remote", `http://localhost:${server.port}`);
      expect(await good.exited).toBe(0);
      const wrong = run({ SKELPY_OPERATOR_KEY: "guess", SKELPY_OPERATOR_KEY_ID: "op" }, "call", "add", sky, "5", "--remote", `http://localhost:${server.port}`);
      expect(await wrong.exited).toBe(1);
      const none = run({ SKELPY_OPERATOR_KEY: "" }, "call", "add", sky, "5", "--remote", `http://localhost:${server.port}`);
      expect(await none.exited).toBe(2);
    } finally {
      server.stop(true);
    }
    const again = new World(load(source));
    again.loadLog(readLogBytes(`${sky}.log`));
    expect(again.read("n")).toEqual(vint(5));
    rmSync(dir, { recursive: true, force: true });
  });
});

describe("a call that changes nothing", () => {
  const reads = `
    record Note { id: Id, body: Text }
    shared n = 0
    shared ticks = 0
    shared notes = []
    effect look() -> Int { allow anyone\n n }
    effect same() { allow anyone\n n <- n }
    effect bump() { allow anyone\n n <- n + 1 }
    effect fresh() -> Id { allow anyone\n Id.new() }
    effect me() -> Id { allow anyone\n caller }
    effect peek() { allow caller == clock\n ticks }
    every 1.min { peek() }
    screen Page { text "{n}" }
  `;

  test("appends no event, and writes nothing to the disk", () => {
    inDir((path) => {
      const world = track(path, new World(load(reads)));
      attachLog(world, path);
      world.bind("w", "token");
      expect(world.call("bump", "w", []).ok).toBe(true);
      world.flush?.();
      const size = readLogBytes(path).length;
      for (let i = 0; i < 50; i++) expect(world.call("look", "w", [])).toEqual({ ok: true, result: vint(1n) });
      // A value written as it was is no change either.
      expect(world.call("same", "w", []).ok).toBe(true);
      world.flush?.();
      expect(world.log.length).toBe(1);
      expect(readLogBytes(path).length).toBe(size);
    });
    // Each commit is written to disk before it is answered, and a disk of Windows takes longer to say so.
  }, 30_000);

  test("is answered again by its call id, from memory", () => {
    const world = new World(load(reads));
    const anna = world.session("anna");
    expect(world.call("look", "anna", [], anna, "c-1")).toEqual({ ok: true, result: vint(0n) });
    world.call("bump", "anna", []);
    // The same call id gives the same answer, as a call that committed does.
    expect(world.call("look", "anna", [], anna, "c-1")).toEqual({ ok: true, result: vint(0n) });
    expect(world.call("look", "anna", [], anna, "c-2")).toEqual({ ok: true, result: vint(1n) });
    expect(world.log.length).toBe(1);
  });

  test("still commits when it hands out an identity, so it is never handed out twice", () => {
    inDir((path) => {
      const world = track(path, new World(load(reads)));
      attachLog(world, path);
      const first = world.call("fresh", "anna", []);
      const caller = world.call("me", "bruno", []);
      expect(first.ok && caller.ok).toBe(true);
      // Bruno's identity was handed out by his first call, which commits to keep it.
      expect(world.log.length).toBe(2);
      expect(world.call("me", "bruno", []).ok).toBe(true);
      expect(world.log.length).toBe(2);
      world.flush?.();
      world.closeLog?.();
      const again = track(path, new World(load(reads)));
      attachLog(again, path);
      const given = [first, caller].map((outcome) => (outcome.ok ? outcome.result : NONE));
      const next = again.call("fresh", "carla", []);
      expect(next.ok).toBe(true);
      if (next.ok) for (const id of given) expect(next.result).not.toEqual(id);
    });
    // Each commit is written to disk before it is answered, and a disk of Windows takes longer to say so.
  }, 30_000);

  test("still commits as a job of the clock, which says it ran", () => {
    const world = new World(load(reads));
    world.advance(3 * 60_000);
    expect(world.log.filter((event) => event.name === "peek").length).toBe(3);
  });
});
