// The log as its specification says it (docs/spec/log.md), read from the logs of the conformance suite by a reader
// written from the specification alone: the frames and their sums with the salt, the root, the events, the tables of
// SQLite, a checkpoint, and the keys that open a person's values. The bytes of a value are read as their own
// specification says, by the codec, which test/values.test.ts holds to it.
import { Database } from "bun:sqlite";
import { describe, expect, test } from "bun:test";
import { copyFileSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { decode } from "../src/value/codec.ts";
import type { Value } from "../src/value/value.ts";

const root = join(import.meta.dir, "..");
const logs = join(root, "conformance/cases/flows/logs");
const spec = readFileSync(join(root, "docs/spec/log.md"), "utf8");

// A log in SQLite, opened from a copy: a log in write-ahead mode is opened only as a writer on macOS, which makes its
// files beside it, and the logs of the cases are left as they are.
function openLog(path: string): Database {
  const copy = join(mkdtempSync(join(tmpdir(), "skelpy-log-")), "app.sky.log");
  copyFileSync(path, copy);
  return new Database(copy);
}

const TABLE = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(...parts: Uint8Array[]): number {
  let c = 0xffffffff;
  for (const part of parts) for (const byte of part) c = TABLE[(c ^ byte) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

type Rec = Value & { t: "rec" };
const fieldOf = (value: Value, name: string): Value | undefined => (value.t === "rec" ? value.f.find(([key]) => key === name)?.[1] : undefined);
// The names of a record's fields, which the log writes in the order of their names.
const names = (value: Value): string[] => {
  const keys = value.t === "rec" ? value.f.map(([key]) => key) : [];
  expect(keys).toEqual([...keys].sort());
  return keys;
};
const text = (value: Value | undefined): string => (value?.t === "text" ? value.s : "");
const hex = (bytes: Uint8Array) => Buffer.from(bytes).toString("hex");

// A frame at `at`: its value, and whether it sums right with the salt given.
function frameAt(buf: Uint8Array, at: number, salt: Uint8Array): { value: Rec; next: number; bytes: Uint8Array } {
  const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  const length = view.getUint32(at, true);
  const payload = buf.subarray(at + 4, at + 4 + length);
  expect(payload[0]).toBe(7);
  expect(view.getUint32(at + 4 + length, true)).toBe(crc32(salt, buf.subarray(at, at + 4 + length)));
  const value = decode(payload);
  expect(value.t).toBe("rec");
  return { value: value as Rec, next: at + 8 + length, bytes: buf.subarray(at, at + 8 + length) };
}

// The log in the form of the file: the magic, the count, the root, and every frame after it. A log of a format before
// 3 has no salt.
function readFile(buf: Uint8Array, salted = true): { committed: number; root: Rec; frames: Rec[] } {
  expect(hex(buf.subarray(0, 4))).toBe("534b4c33");
  const committed = new DataView(buf.buffer, buf.byteOffset).getUint32(4, true);
  const first = frameAt(buf, 8, new Uint8Array());
  expect(text(fieldOf(first.value, "k"))).toBe("skelpy-log");
  const salt = new Uint8Array(Buffer.from(text(fieldOf(first.value, "salt")), "hex"));
  expect(salt.length).toBe(salted ? 16 : 0);
  const frames: Rec[] = [];
  for (let at = first.next; at < buf.length; ) {
    const found = frameAt(buf, at, salt);
    frames.push(found.value);
    at = found.next;
  }
  return { committed, root: first.value, frames };
}

// The names a table of the specification gives in its first column, under a heading.
function specified(heading: string): string[] {
  const from = spec.indexOf(`\n${heading}\n`);
  const table = spec.slice(from, spec.indexOf("\n\n", spec.indexOf("| --- |", from)));
  return [...table.matchAll(/^\| ([^|]+) \|/gm)].flatMap((m) => [...m[1]!.matchAll(/`([a-zA-Z]+)`/g)].map((n) => n[1]!));
}

function events(frames: Rec[]): Rec[] {
  return frames.filter((frame) => fieldOf(frame, "k") === undefined);
}

function checkEvents(list: Rec[]) {
  const allowed = new Set(specified("## An event"));
  let seq = 0n;
  let time = 0n;
  for (const event of list) {
    for (const name of names(event)) expect(allowed).toContain(name);
    const n = fieldOf(event, "seq") as Value & { t: "int" };
    const at = fieldOf(event, "time") as Value & { t: "int" };
    expect(n.n).toBe(seq + 1n);
    expect(at.n >= time).toBe(true);
    seq = n.n;
    time = at.n;
    expect(fieldOf(event, "args")?.t).toBe("list");
    const writes = fieldOf(event, "writes")!;
    for (const name of names(writes)) {
      const write = fieldOf(writes, name)!;
      if (text(fieldOf(write, "k")) === "rows") {
        const rows = fieldOf(write, "rows") as Value & { t: "list" };
        for (const row of rows.xs) expect(names(row)).toEqual(["after", "before", "id"]);
      } else expect(names(write)).toEqual(["after", "before"]);
    }
    for (const op of (fieldOf(event, "schedule") as Value & { t: "list" }).xs) expect(["after", "stop", "then", "forget", "every"]).toContain(text(fieldOf(op, "op")));
  }
}

function checkRoot(rootValue: Rec, accounts: number) {
  const allowed = new Set(specified("## The root"));
  for (const name of names(rootValue)) expect(allowed).toContain(name);
  expect(fieldOf(rootValue, "format")).toEqual({ t: "int", n: 4n });
  for (const record of (fieldOf(rootValue, "header") as Value & { t: "list" }).xs) expect(names(record)).toEqual(["fields", "hash", "name", "version"]);
  const held = fieldOf(rootValue, "accounts")!;
  for (const token of names(held)) {
    expect(token).toMatch(/^[0-9a-f]{64}$/);
    expect(fieldOf(held, token)?.t).toBe("id");
  }
  expect(names(held).length).toBe(accounts);
  expect(fieldOf(rootValue, "events")).toEqual({ t: "list", xs: [] });
}

// Each person's value of the events, opened with the key its subject names, as the specification seals it.
async function openSealed(list: Rec[], keysFile: string): Promise<number> {
  const db = new Database(keysFile, { readonly: true });
  const keys = new Map((db.query("SELECT subject, key FROM keys").all() as { subject: string; key: string }[]).map((row) => [row.subject, row.key]));
  db.close();
  let opened = 0;
  const visit = async (value: Value) => {
    if (value.t === "locked") {
      const subject = `${hex((value.subject as Value & { t: "id" }).b)}${value.until !== undefined ? `@${value.until}` : ""}`;
      const key = keys.get(subject)!;
      expect(key).toMatch(/^[0-9a-f]{64}$/);
      const sealing = await crypto.subtle.digest("SHA-256", Buffer.concat([Buffer.from("skelpy personal value\0"), Buffer.from(key, "hex")]));
      const aes = await crypto.subtle.importKey("raw", sealing, "AES-GCM", false, ["decrypt"]);
      const box = value.box;
      // WebCrypto takes the sealed bytes with the tag after them.
      const plain = await crypto.subtle.decrypt({ name: "AES-GCM", iv: new Uint8Array(box.subarray(0, 12)), additionalData: Buffer.from(subject), tagLength: 128 }, aes, Buffer.concat([box.subarray(28), box.subarray(12, 28)]));
      expect(decode(new Uint8Array(plain)).t).not.toBe("locked");
      opened++;
      return;
    }
    if (value.t === "rec") for (const [, item] of value.f) await visit(item);
    if (value.t === "list") for (const item of value.xs) await visit(item);
    if (value.t === "some") await visit(value.v);
  };
  for (const event of list) await visit(event);
  return opened;
}

describe("the log, as its specification says it", () => {
  test("the file: its magic, its count, and frames that sum with the salt", async () => {
    const buf = new Uint8Array(readFileSync(join(logs, "file/app.sky.log")));
    const { committed, root: rootValue, frames } = readFile(buf);
    const list = events(frames);
    expect(committed).toBe(list.length);
    checkRoot(rootValue, 0);
    // The people who came after the root are a frame each.
    for (const frame of frames.filter((f) => text(fieldOf(f, "k")) === "account")) expect(names(frame)).toEqual(["id", "k", "next", "token"]);
    checkEvents(list);
    expect(await openSealed(list, join(logs, "file/app.sky.log.keys"))).toBeGreaterThan(0);
  });

  test("SQLite: its tables, and the same frames, which make the file", async () => {
    const db = openLog(join(logs, "sqlite/app.sky.log"));
    const columns = (table: string) => (db.query(`PRAGMA table_info(${table})`).all() as { name: string; type: string }[]).map((c) => `${c.name} ${c.type}`);
    expect(columns("root")).toEqual(["id INTEGER", "frame BLOB", "committed INTEGER"]);
    expect(columns("frames")).toEqual(["n INTEGER", "frame BLOB", "seq INTEGER"]);
    expect(columns("checkpoints")).toEqual(["n INTEGER", "seq INTEGER", "frame BLOB"]);
    const head = db.query("SELECT frame, committed FROM root WHERE id = 1").get() as { frame: Uint8Array; committed: number };
    const rows = db.query("SELECT n, frame, seq FROM frames ORDER BY n").all() as { n: number; frame: Uint8Array; seq: number | null }[];
    db.close();
    expect(rows.map((row) => row.n)).toEqual(rows.map((_, i) => i + 1));
    const count = new Uint8Array(4);
    new DataView(count.buffer).setUint32(0, head.committed, true);
    const { committed, root: rootValue, frames } = readFile(new Uint8Array(Buffer.concat([Buffer.from("SKL3"), count, head.frame, ...rows.map((row) => row.frame)])));
    checkRoot(rootValue, 0);
    const list = events(frames);
    expect(committed).toBe(list.length);
    // `seq` is the number of the event a frame holds, and null for any other frame.
    frames.forEach((frame, i) => expect(rows[i]!.seq).toBe(fieldOf(frame, "k") === undefined ? Number((fieldOf(frame, "seq") as Value & { t: "int" }).n) : null));
    checkEvents(list);
    expect(await openSealed(list, join(logs, "sqlite/app.sky.log.keys"))).toBeGreaterThan(0);
  });

  test("the logs of the formats before this one, as the releases that wrote them left them", () => {
    const allowed = new Set(specified("## The root"));
    for (const [folder, format] of [["format-1-0.1", 1], ["format-1", 1], ["format-2", 2], ["format-3", 3]] as const) {
      const { committed, root: rootValue, frames } = readFile(new Uint8Array(readFileSync(join(logs, folder, "app.sky.log"))), format >= 3);
      for (const name of names(rootValue)) expect({ folder, name, specified: allowed.has(name) }).toEqual({ folder, name, specified: true });
      // A log of format 1 says no format, and only one of format 3 keeps the people's keys in itself.
      expect({ folder, format: fieldOf(rootValue, "format") }).toEqual({ folder, format: format === 1 ? undefined : { t: "int", n: BigInt(format) } });
      expect({ folder, keys: fieldOf(rootValue, "keys") !== undefined }).toEqual({ folder, keys: format === 3 });
      const list = events(frames);
      expect(committed).toBe(list.length);
      expect(list.map((event) => text(fieldOf(event, "name")))).toEqual(["bump", "bump", "bump", "bump", "write", "write"]);
      for (const frame of frames) expect(["account", "key", undefined]).toContain(fieldOf(frame, "k") === undefined ? undefined : text(fieldOf(frame, "k")));
    }
  });

  test("a checkpoint: one frame with no salt, of the fields it lists, of a frame of the log, the last two kept", () => {
    const db = openLog(join(logs, "checkpoint/app.sky.log"));
    const kept = db.query("SELECT n, seq, frame FROM checkpoints ORDER BY n").all() as { n: number; seq: number; frame: Uint8Array }[];
    const last = (db.query("SELECT max(n) AS n FROM frames").get() as { n: number }).n;
    const seqOf = db.query("SELECT seq FROM frames WHERE n = ?");
    expect(kept.length).toBeGreaterThan(0);
    expect(kept.length).toBeLessThanOrEqual(2);
    for (const checkpoint of kept) {
      expect(checkpoint.n).toBeLessThanOrEqual(last);
      expect((seqOf.get(checkpoint.n) as { seq: number }).seq).toBe(checkpoint.seq);
      const { value } = frameAt(checkpoint.frame, 0, new Uint8Array());
      expect(text(fieldOf(value, "k"))).toBe("checkpoint");
      // The log of the cases is of 0.5.0, whose checkpoints also hold `nextOrd`, which the specification says is read
      // as nothing.
      expect(names(value).filter((n) => n !== "k" && n !== "nextOrd").sort()).toEqual(specified("## A checkpoint").sort());
      expect(fieldOf(value, "seq")).toEqual({ t: "int", n: BigInt(checkpoint.seq) });
    }
    db.close();
  });

  test("the keys: their tables, a key of 32 bytes for each subject, and the people a forget is about to delete", () => {
    for (const form of ["file", "sqlite", "checkpoint"]) {
      const db = new Database(join(logs, `${form}/app.sky.log.keys`), { readonly: true });
      const columns = (table: string) => (db.query(`PRAGMA table_info(${table})`).all() as { name: string; type: string; pk: number }[]).map((c) => `${c.name} ${c.type}${c.pk ? " key" : ""}`);
      expect(columns("keys")).toEqual(["subject TEXT key", "key TEXT"]);
      expect(columns("forgets")).toEqual(["subject TEXT key", "seq INTEGER"]);
      for (const row of db.query("SELECT subject, key FROM keys").all() as { subject: string; key: string }[]) {
        expect(row.subject).toMatch(/^[0-9a-f]{32}(@\d+)?$/);
        expect(row.key).toMatch(/^[0-9a-f]{64}$/);
      }
      db.close();
    }
  });
});
