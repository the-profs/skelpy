// A key for each person (roadmap 4.3): every personal value the log keeps on disk is sealed with its subject's key,
// the keys are kept beside the log and not in it, and `forget` deletes the key, so a copy of the log taken before the
// forget holds nothing of that person either.
import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync, statSync, writeFileSync } from "fs";
import { join } from "path";
import { attachLog, copyLog, keysPath, readLogBytes } from "../src/log/disk.ts";
import { fileKeys, lockPersonal, memoryKeys, unlockPersonal } from "../src/log/keys.ts";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { decode, encode } from "../src/value/codec.ts";
import { idKey, rec, show, vint, vtext, type Value } from "../src/value/value.ts";
import { folders } from "./helpers.ts";

const folder = folders("keys");

const source = `record Note {
  id: Id
  personal text of id: Text
  tag: Text
}

shared notes: List[Note] = []

effect write(personal text of caller: Text) {
  allow anyone
  notes[caller] <- Note { id: caller, text: text, tag: "plain" }
}

effect forget_me() {
  allow anyone
  forget caller
}

screen Page { text "x" }
`;

const raw = (path: string) => [path, `${path}-wal`].filter(existsSync).map((file) => readFileSync(file).toString("latin1")).join("");
const texts = (world: World) => show(world.read("notes") ?? vint(0n));

// A world that reads the log at a path, with the keys beside it or none.
const reader = (path: string, keys = true) => {
  const world = new World(load(source));
  if (keys) world.keys = fileKeys(keysPath(path));
  world.loadLog(readLogBytes(path));
  return world;
};

describe("a person's values in the log", () => {
  test("are sealed with the person's key, which a copy of the log does not take", () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path);
    world.call("write", "anna", [vtext("anna's diary")]);
    world.call("write", "bruno", [vtext("bruno's diary")]);
    world.flush?.();
    expect(raw(path)).not.toContain("diary");
    // What is not personal is kept as it is.
    expect(raw(path)).toContain("plain");
    expect(existsSync(keysPath(path))).toBe(true);
    if (process.platform !== "win32") expect(statSync(keysPath(path)).mode & 0o777).toBe(0o600);
    const copy = join(folder(), "copy.log");
    copyLog(path, copy);
    expect(existsSync(keysPath(copy))).toBe(false);
    // Read without the keys, the copy has no one's values; with them, it has all.
    expect(texts(reader(copy, false))).not.toContain("diary");
    const withKeys = new World(load(source));
    withKeys.keys = fileKeys(keysPath(path));
    withKeys.loadLog(readLogBytes(copy));
    expect(texts(withKeys)).toContain("anna's diary");
    withKeys.keys.close();
    world.closeLog?.();
  });

  test("forget deletes the key, and a copy taken before the forget holds nothing of the person", () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path);
    world.call("write", "anna", [vtext("anna's diary")]);
    world.call("write", "bruno", [vtext("bruno's diary")]);
    world.flush?.();
    const backup = join(folder(), "backup.log");
    copyLog(path, backup);
    expect(world.call("forget_me", "anna").ok).toBe(true);
    world.flush?.();
    world.closeLog?.();
    // The backup put back in place of the log, as `skelpy restore` does: anna is not in it, and bruno still is.
    writeFileSync(path, readFileSync(backup));
    const restored = reader(path);
    expect(texts(restored)).not.toContain("anna's diary");
    expect(texts(restored)).toContain("bruno's diary");
    restored.keys.close();
  });

  test("a checkpoint keeps them sealed too", () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    world.checkpointEvery = 2;
    attachLog(world, path);
    for (let n = 0; n < 6; n++) {
      world.call("write", `p${n}`, [vtext(`diary ${n}`)]);
      world.flush?.();
      world.maybeCheckpoint();
    }
    expect(raw(path)).not.toContain("diary");
    world.closeLog?.();
    const opened = new World(load(source));
    attachLog(opened, path);
    expect(texts(opened)).toContain("diary 5");
    opened.closeLog?.();
  });

  test("a log of format 3, which kept the keys and the values as they are, is written again sealed when it is opened", () => {
    const path = join(folder(), "app.sky.log");
    const old = new World(load(source));
    old.call("write", "anna", [vtext("anna's diary")]);
    // The log as 0.3 wrote it: every value as it is, the format 3, and the keys of the people in its root.
    const root = unlockPersonal(decode(old.exportLog()), old.keys) as Value & { t: "rec" };
    const anna = idKey(old.session("anna"));
    const legacy = { ...root, f: root.f.map(([key, value]) => (key === "format" ? [key, vint(3n)] : [key, value]) as [string, Value]).concat([["keys", rec({ [anna]: vtext(old.keys.get(anna)!) })]]) };
    writeFileSync(path, encode(legacy));
    expect(raw(path)).toContain("anna's diary");
    const world = new World(load(source));
    attachLog(world, path);
    expect(texts(world)).toContain("anna's diary");
    // At once, and not at the next commit: a copy taken now holds nothing as it is.
    expect(raw(path)).not.toContain("anna's diary");
    const kept = fileKeys(keysPath(path));
    expect(kept.get(anna)).toBe(old.keys.get(anna));
    kept.close();
    world.closeLog?.();
    const again = new World(load(source));
    attachLog(again, path);
    expect(texts(again)).toContain("anna's diary");
    again.closeLog?.();
  });

  test("a forget whose keys were not deleted, as when the process stopped between, deletes them when the log opens", () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path);
    world.call("write", "anna", [vtext("anna's diary")]);
    world.call("write", "bruno", [vtext("bruno's diary")]);
    world.flush?.();
    const anna = idKey(world.session("anna"));
    const bruno = idKey(world.session("bruno"));
    const seq = world.seq;
    world.closeLog?.();
    // anna's forget is in the log as the event `seq`; bruno's was to be the next one, which was never written.
    const keys = fileKeys(keysPath(path));
    keys.plan([anna], seq);
    keys.plan([bruno], seq + 1n);
    keys.close();
    const opened = new World(load(source));
    attachLog(opened, path);
    expect(opened.keys.get(anna)).toBeUndefined();
    expect(opened.keys.get(bruno)).toBeDefined();
    expect(opened.keys.planned()).toEqual([]);
    opened.closeLog?.();
  });

  test("a sealed value opens only with its subject's key, and a damaged one is refused", () => {
    const keys = memoryKeys();
    const anna = { t: "id" as const, b: new Uint8Array(16).fill(1) };
    const value: Value = { t: "personal", subject: anna, v: vtext("secret") };
    const sealed = lockPersonal(value, keys);
    expect(sealed.t).toBe("locked");
    expect(unlockPersonal(sealed, keys)).toEqual(value);
    // Moved to another person, it does not open even with the same key: the subject is part of what the seal checks.
    const bruno = { t: "id" as const, b: new Uint8Array(16).fill(2) };
    const same = memoryKeys();
    same.adopt(idKey(bruno), keys.get(idKey(anna))!);
    const moved = { ...(sealed as Value & { t: "locked" }), subject: bruno };
    expect(() => unlockPersonal(moved, same)).toThrow(/does not open/);
    keys.drop([idKey(anna)]);
    expect(unlockPersonal(sealed, keys)).toEqual({ t: "forgotten" });
  });
});
