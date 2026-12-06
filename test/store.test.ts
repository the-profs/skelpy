// Where the log is kept: SQLite for a new log, and the file of 0.3 as it was (docs/design/storage.md).
import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { attachLog, copyLog, readLogBytes, storeOf } from "../src/log/disk.ts";
import { isSqliteFile, writeSqliteLog } from "../src/log/sqlite.ts";
import { load, World } from "../src/runtime/world.ts";
import { vint, vtext } from "../src/value/value.ts";

const made: string[] = [];
const folder = () => {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-store-"));
  made.push(dir);
  return dir;
};
afterEach(() => {
  for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
});

const source = `record Note {\n  id: Id\n  personal text of id: Text\n}\nshared notes: List[Note] = []\nshared n = 0\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\neffect write(personal text of caller: Text) {\n  allow anyone\n  notes[caller] <- Note { id: caller, text: text }\n}\nscreen Page { text "{n}" }\n`;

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

  test("forget leaves what it cleared in no file, the write-ahead log included", () => {
    const path = join(folder(), "app.sky.log");
    const world = new World(load(source));
    attachLog(world, path);
    world.call("write", "anna", [vtext("Anna's secret diagnosis")]);
    world.flush?.();
    expect(raw(path)).toContain("Anna's secret diagnosis");
    expect(world.call("forget", "operator", [world.session("anna")], world.operatorId).ok).toBe(true);
    world.flush?.();
    expect(raw(path)).not.toContain("Anna's secret diagnosis");
    world.closeLog?.();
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
