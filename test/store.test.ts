// Where the log is kept: SQLite for a new log, and the file of 0.3 as it was (docs/design/storage.md).
import { describe, expect, test } from "bun:test";
import { folders } from "./helpers.ts";
import { existsSync, readFileSync } from "fs";
import { join } from "path";
import { attachLog, copyLog, keysPath, readLogBytes, storeOf } from "../src/log/disk.ts";
import { fileKeys } from "../src/log/keys.ts";
import { isSqliteFile, writeSqliteLog } from "../src/log/sqlite.ts";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { field, idKey, seededIds, vint, vtext, type Value } from "../src/value/value.ts";

const folder = folders("store");

const source = `record Note {\n  id: Id\n  personal text of id: Text\n}\nshared notes: List[Note] = []\nshared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\neffect write(personal text of caller: Text) {\n  allow anyone\n  notes[caller] <- Note { id: caller, text: text }\n}\n`;

function raw(path: string): string {
  return [path, `${path}-wal`].filter((p) => existsSync(p)).map((p) => readFileSync(p).toString("latin1")).join("");
}

describe("the store of a log", () => {
  test("a new log is SQLite, and gives back every commit after a restart", async () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path);
    for (let i = 0; i < 25; i++) world.call("bump", "anna", []);
    await world.afterCommit?.();
    world.closeLog?.();
    expect(isSqliteFile(path)).toBe(true);
    const again = new World(load(source));
    attachLog(again, path);
    expect(again.read("n")).toEqual(vint(25n));
    expect(again.call("bump", "anna", []).ok).toBe(true);
    again.closeLog?.();
    const third = new World(load(source));
    third.loadLog(readLogBytes(path));
    expect(third.read("n")).toEqual(vint(26n));
  });

  test("a log of 0.3 stays the file it is, and copy and restore move it to SQLite", () => {
    const dir = folder();
    const path = join(dir, "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path, { store: "file" });
    world.call("bump", "anna", []);
    world.flush?.();
    world.closeLog?.();
    expect(storeOf(path)).toBe("file");
    const reopened = new World(load(source));
    attachLog(reopened, path);
    reopened.call("bump", "anna", []);
    reopened.flush?.();
    reopened.closeLog?.();
    expect(storeOf(path)).toBe("file");
    const copy = join(dir, "copy.log");
    copyLog(path, copy);
    expect(isSqliteFile(copy)).toBe(true);
    const fromCopy = new World(load(source));
    fromCopy.loadLog(readLogBytes(copy));
    expect(fromCopy.read("n")).toEqual(vint(2n));
    // What restore does: the copy goes back in place of the log, in SQLite.
    writeSqliteLog(path, readLogBytes(copy));
    expect(storeOf(path)).toBe("sqlite");
    const moved = new World(load(source));
    attachLog(moved, path);
    expect(moved.read("n")).toEqual(vint(2n));
    moved.closeLog?.();
  });

  test("a person's value is in no file as it is, and forget deletes the key that opens it", () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path);
    world.call("write", "anna", [vtext("Anna's secret diagnosis")]);
    world.flush?.();
    // The log holds it sealed, and the keys beside it hold anna's key, which a copy of the log does not take.
    expect(raw(path)).not.toContain("Anna's secret diagnosis");
    const anna = idKey(world.session("anna"));
    const kept = fileKeys(keysPath(path));
    expect(kept.get(anna)).toBeDefined();
    kept.close();
    const copy = join(folder(), "copy.log");
    copyLog(path, copy);
    expect(existsSync(keysPath(copy))).toBe(false);
    expect(world.call("forget", "operator", [world.session("anna")], world.operatorId).ok).toBe(true);
    world.flush?.();
    expect(raw(keysPath(path))).not.toContain(anna);
    world.closeLog?.();
    // The copy taken before the forget, read with the keys there are now, holds nothing of her.
    const restored = new World(load(source));
    restored.keys = fileKeys(keysPath(path));
    restored.loadLog(readLogBytes(copy));
    expect(JSON.stringify(restored.read("notes"), (_, v) => (typeof v === "bigint" ? String(v) : v))).not.toContain("diagnosis");
    restored.keys.close();
    expect(raw(path)).not.toContain("Anna's secret diagnosis");
  });

  test("the commits of a turn that ended without being written are not in the log", () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path);
    world.call("bump", "anna", []);
    world.flush?.();
    world.call("bump", "anna", []);
    // A copy taken now is the log at its last commit, and the turn still open is not in it.
    const copy = join(folder(), "copy.log");
    copyLog(path, copy);
    const seen = new World(load(source));
    seen.loadLog(readLogBytes(copy));
    expect(seen.read("n")).toEqual(vint(1n));
    world.closeLog?.();
  });
});

describe("checkpoints", () => {
  const rich = `record Note {\n  id: Id\n  personal text of id: Text\n}\nshared notes: List[Note] = []\nshared n = 0\nshared expired = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n  after 1.day expire()\n}\neffect expire() {\n  allow caller == clock\n  expired <- expired + 1\n}\neffect write(personal text of caller: Text) {\n  allow anyone\n  notes[caller] <- Note { id: caller, text: text }\n}\n`;
  const lcg = (seed: number) => () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 2 ** 32;
  };
  const open = (path: string, every: number, ids?: (n: number) => Value) => {
    const world = new World(load(rich), undefined, { ids });
    world.checkpointEvery = every;
    attachLog(world, path);
    return world;
  };
  const same = (a: World, b: World) => {
    for (const name of ["notes", "n", "expired"]) expect(a.read(name)).toEqual(b.read(name));
    expect(a.seq).toBe(b.seq);
    expect(a.pending.map((job) => `${job.name}@${job.at}`)).toEqual(b.pending.map((job) => `${job.name}@${job.at}`));
  };

  for (const seed of [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]) {
    test(`a log opened from its checkpoints is the log read whole, seed ${seed}`, () => {
      const path = join(folder(), "app.sky.log");
      const roll = lcg(seed);
      const steady = new World(load(rich), undefined, { ids: seededIds(seed) });
      let world = open(path, 4, seededIds(seed));
      const people: string[] = [];
      for (let step = 0; step < 120; step++) {
        const pick = roll();
        if (pick < 0.15 || people.length === 0) {
          const token = `token-${people.length}`;
          people.push(token);
          expect(world.bind(`w${step}`, token)).toEqual(steady.bind(`w${step}`, token));
        } else if (pick < 0.8) {
          const token = people[Math.floor(roll() * people.length)]!;
          const name = `s${step}`;
          expect(world.bind(name, token)).toEqual(steady.bind(name, token));
          const effect = roll() < 0.5 ? "write" : "bump";
          const args = effect === "write" ? [vtext(`note ${step}`)] : [];
          expect(world.call(effect, name, args).ok).toBe(steady.call(effect, name, args).ok);
        } else if (pick < 0.88) {
          world.advance(86_400_000);
          steady.advance(86_400_000);
        } else if (pick < 0.92) {
          // A person is forgotten: by the rows that hold them in the log, and in the world that never stopped.
          const token = people[Math.floor(roll() * people.length)]!;
          const id = steady.bind(`f${step}`, token);
          expect(world.bind(`f${step}`, token)).toEqual(id);
          expect(world.call("forget", "operator", [id], world.operatorId).ok).toBe(steady.call("forget", "operator", [id], steady.operatorId).ok);
          same(world, steady);
        } else {
          world.flush?.();
          world.closeLog?.();
          world = open(path, 4, seededIds(seed));
          // The clock of a server that starts again is the clock of the machine, which kept going.
          if (steady.time > world.time) world.advance(Number(steady.time - world.time));
          same(world, steady);
        }
      }
      world.flush?.();
      world.closeLog?.();
      // Opened from a checkpoint, and read whole, it is the world that never stopped.
      const fromCheckpoint = open(path, 4, seededIds(seed));
      same(fromCheckpoint, steady);
      // Read whole, with the keys kept beside it: without them, a person's values are not there to read.
      const whole = new World(load(rich), undefined, { ids: seededIds(seed) });
      whole.keys = fileKeys(keysPath(path));
      whole.loadLog(readLogBytes(path));
      same(whole, steady);
      whole.keys.close();
      // It holds in memory only the events after its checkpoint.
      expect(fromCheckpoint.log.length).toBeLessThan(steady.log.length);
      // The history before the checkpoint is read when it is asked for, and is all there.
      expect(new World(load(rich)).loadLog(fromCheckpoint.exportLog())).toBeGreaterThan(0);
      expect(fromCheckpoint.log.map((event) => event.seq)).toEqual(steady.log.map((event) => event.seq));
      fromCheckpoint.closeLog?.();
      // Each commit is written to disk before it is answered, and a disk of Windows takes longer to say so.
    }, 30_000);
  }

  test("a window that comes back from before the checkpoint a server opened from is sent its screen whole", () => {
    const path = join(folder(), "app.sky.log");
    let world = open(path, 3);
    const screen = `${rich}screen Page { text "{n}" }\n`;
    world.closeLog?.();
    const reopen = () => {
      const opened = new World(load(screen));
      opened.checkpointEvery = 3;
      attachLog(opened, path);
      return opened;
    };
    world = reopen();
    for (let i = 0; i < 10; i++) world.call("bump", "bruno", []);
    world.flush?.();
    world.closeLog?.();
    world = reopen();
    expect(world.log.length).toBeLessThan(10);
    const sent = world.reconnect("anna", 1n);
    expect(field(sent, "k")).toEqual(vtext("snap"));
    // From where its events are in memory, it is sent what changed.
    world.call("bump", "bruno", []);
    const patch = world.reconnect("anna", world.seq - 1n);
    expect(field(patch, "k")).toEqual(vtext("patch"));
    world.closeLog?.();
  });

  test("a forget after a checkpoint clears the events before it, and the checkpoints", () => {
    const path = join(folder(), "app.sky.log");
    let world = open(path, 3);
    world.call("write", "anna", [vtext("Anna's diagnosis")]);
    const anna = world.session("anna");
    for (let i = 0; i < 10; i++) world.call("bump", "bruno", []);
    world.flush?.();
    world.closeLog?.();
    world = open(path, 3);
    expect(world.log.length).toBeLessThan(11);
    const held = world.log.length;
    expect(world.call("forget", "operator", [anna], world.operatorId).ok).toBe(true);
    world.flush?.();
    expect(raw(path)).not.toContain("Anna's diagnosis");
    // The forget read and wrote back the event that held her, and not the whole history.
    expect(world.log.length).toBe(held + 1);
    world.closeLog?.();
    const again = open(path, 3);
    expect(again.read("n")).toEqual(vint(10n));
    expect(again.read("notes")).toEqual(world.read("notes"));
    again.closeLog?.();
  });

  test("a checkpoint that cannot be read is passed over, and the log is read whole", () => {
    const path = join(folder(), "app.sky.log");
    const world = open(path, 2);
    for (let i = 0; i < 9; i++) world.call("bump", "anna", []);
    world.flush?.();
    world.closeLog?.();
    const { Database } = require("bun:sqlite");
    const db = new Database(path);
    db.run("UPDATE checkpoints SET frame = X'00010203040506070809'");
    db.close();
    const again = open(path, 2);
    expect(again.read("n")).toEqual(vint(9n));
    expect(again.log.length).toBe(9);
    again.closeLog?.();
  });
});
