// The measurement that decides where the log is kept (docs/design/storage.md): the file of today against SQLite, with
// the same events. It writes a log of rows with a personal field through the server, then measures each medium on a
// real disk: a commit that waits for its own sync, commits that share one, reading every event back, reading one
// event by its number, and clearing one person's values from the events that hold them.
//
// It prints the figures and decides nothing; the design document records the decision. It exits with 1 only when a
// medium does not give back what was written.
import { Database } from "bun:sqlite";
import { closeSync, fsyncSync, mkdtempSync, openSync, readFileSync, rmSync, writeSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { attachLog, replaceFile } from "../src/log/disk.ts";
import { scanFrames } from "../src/log/log.ts";
import { World } from "../src/runtime/world.ts";
import { program } from "./program.ts";
import { vint, vtext } from "../src/value/value.ts";

// What its screen shows.
const VIEW = `<p>orders</p>`;

const source = `
  record Order {
    id: Id
    owner: Id
    qty: Int
    personal note of owner: Text
  }
  shared orders: List[Order] = []
  effect place(qty: Int, personal note of caller: Text) {
    allow anyone
    let id = Id.new()
    orders[id] <- Order { id: id, owner: caller, qty: qty, note: note }
  }
`;
const events = Number(process.env.EVENTS ?? 32000);
const alone = 100;
const group = 50;
const groups = 4;
const forgets = 20;

const dir = mkdtempSync(join(tmpdir(), "skelpy-store-"));
let failed = false;

// The frames of a real log: what each medium stores.
const logPath = join(dir, "source.sky.log");
{
  const world = new World(program(source, VIEW));
  // The file of 0.3, whose frames are then stored in each medium.
  attachLog(world, logPath, { store: "file" });
  for (let i = 1; i <= events; i++) {
    world.call("place", `p${i % 500}`, [vint(BigInt(i % 9)), vtext(`order ${i}, left at the door`)]);
    if (i % 1000 === 0) await world.afterCommit?.();
  }
  await world.afterCommit?.();
  world.closeLog?.();
}
const whole = new Uint8Array(readFileSync(logPath));
const frames: Uint8Array[] = [];
{
  // Each event's frame as the file holds it, after the root frame.
  let at = 8;
  while (at < whole.length) {
    const length = new DataView(whole.buffer, whole.byteOffset + at, 4).getUint32(0, true);
    frames.push(whole.slice(at, at + 8 + length));
    at += 8 + length;
  }
}
const root = frames.shift()!;
const sample = frames.slice(0, alone + group * groups);

function median(times: number[]): number {
  return [...times].sort((a, b) => a - b)[times.length >> 1]!;
}

// ---- the file
const file = { aloneMs: 0, groupMs: 0, readAllMs: 0, readOneMs: 0, forgetMs: 0, checkMs: 0 };
{
  const path = join(dir, "file.log");
  replaceFile(path, whole);
  const fd = openSync(path, "r+");
  let size = whole.length;
  let start = performance.now();
  for (let i = 0; i < alone; i++) {
    writeSync(fd, sample[i]!, 0, sample[i]!.length, size);
    size += sample[i]!.length;
    fsyncSync(fd);
  }
  file.aloneMs = (performance.now() - start) / alone;
  start = performance.now();
  for (let g = 0; g < groups; g++) {
    for (let i = 0; i < group; i++) {
      const bytes = sample[alone + g * group + i]!;
      writeSync(fd, bytes, 0, bytes.length, size);
      size += bytes.length;
    }
    fsyncSync(fd);
  }
  file.groupMs = (performance.now() - start) / (group * groups);
  closeSync(fd);
  // The frames as bytes, as SQLite gives its rows: decoding them costs the same on both, and is measured by open.ts.
  const split = (bytes: Uint8Array) => {
    const out: Uint8Array[] = [];
    let at = 8;
    while (at < bytes.length) {
      const length = new DataView(bytes.buffer, bytes.byteOffset + at, 4).getUint32(0, true);
      out.push(bytes.subarray(at, at + 8 + length));
      at += 8 + length;
    }
    return out;
  };
  const reads: number[] = [];
  for (let k = 0; k < 5; k++) {
    const t = performance.now();
    const back = split(new Uint8Array(readFileSync(path)));
    reads.push(performance.now() - t);
    if (back.length !== 1 + events + alone + group * groups) failed = true;
  }
  file.readAllMs = median(reads);
  // One event by its number: a file without an index is read from the start.
  const t = performance.now();
  split(new Uint8Array(readFileSync(path)));
  file.readOneMs = performance.now() - t;
  // What the file checks and SQLite does not: the sum of each frame.
  const checked = performance.now();
  scanFrames(new Uint8Array(readFileSync(path)));
  file.checkMs = performance.now() - checked;
  // Clearing a person rewrites the file whole.
  const f = performance.now();
  for (let k = 0; k < 3; k++) replaceFile(path, new Uint8Array(readFileSync(path)));
  file.forgetMs = (performance.now() - f) / 3;
}

// ---- SQLite
const lite = { aloneMs: 0, groupMs: 0, readAllMs: 0, readOneMs: 0, forgetMs: 0 };
{
  const path = join(dir, "log.sqlite");
  const db = new Database(path, { create: true });
  db.run("PRAGMA journal_mode = WAL");
  // FULL syncs the write-ahead log at each commit, so a commit answered is on disk, as the file's fsync makes it.
  db.run("PRAGMA synchronous = FULL");
  db.run("PRAGMA secure_delete = ON");
  db.run("CREATE TABLE root (frame BLOB NOT NULL)");
  db.run("CREATE TABLE events (seq INTEGER PRIMARY KEY, frame BLOB NOT NULL)");
  db.run("INSERT INTO root (frame) VALUES (?)", [root]);
  const insert = db.prepare("INSERT INTO events (seq, frame) VALUES (?, ?)");
  const many = db.transaction((rows: [number, Uint8Array][]) => {
    for (const [seq, bytes] of rows) insert.run(seq, bytes);
  });
  many(frames.map((bytes, i) => [i + 1, bytes] as [number, Uint8Array]));
  let seq = frames.length;
  let start = performance.now();
  for (let i = 0; i < alone; i++) many([[++seq, sample[i]!]]);
  lite.aloneMs = (performance.now() - start) / alone;
  start = performance.now();
  for (let g = 0; g < groups; g++) many(Array.from({ length: group }, (_, i) => [++seq, sample[alone + g * group + i]!] as [number, Uint8Array]));
  lite.groupMs = (performance.now() - start) / (group * groups);
  const all = db.prepare("SELECT frame FROM events ORDER BY seq");
  const reads: number[] = [];
  for (let k = 0; k < 5; k++) {
    const t = performance.now();
    const rows = all.values() as [Uint8Array][];
    let bytes = 0;
    for (const [frame] of rows) bytes += frame.length;
    reads.push(performance.now() - t);
    if (rows.length !== events + alone + group * groups || bytes === 0) failed = true;
  }
  lite.readAllMs = median(reads);
  const one = db.prepare("SELECT frame FROM events WHERE seq = ?");
  const t = performance.now();
  for (let k = 0; k < 100; k++) one.get(1 + ((k * 7919) % events));
  lite.readOneMs = (performance.now() - t) / 100;
  // Clearing a person updates the events that hold them, which the index of marks names.
  const update = db.prepare("UPDATE events SET frame = ? WHERE seq = ?");
  const clear = db.transaction((seqs: number[]) => {
    for (const s of seqs) update.run(frames[s - 1]!, s);
  });
  const f = performance.now();
  for (let k = 0; k < 3; k++) clear(Array.from({ length: forgets }, (_, i) => 1 + ((i * 1601 + k) % events)));
  lite.forgetMs = (performance.now() - f) / 3;
  db.close();
}

rmSync(dir, { recursive: true, force: true });
const row = (name: string, f: number, s: number, unit = "ms") => console.log(`${name.padEnd(44)} file ${f.toFixed(3).padStart(9)} ${unit}   sqlite ${s.toFixed(3).padStart(9)} ${unit}`);
console.log(`${events} events, ${(whole.length / 1e6).toFixed(1)} MB`);
row("a commit that waits for its own sync", file.aloneMs, lite.aloneMs);
row(`a commit that shares a sync with ${group - 1} others`, file.groupMs, lite.groupMs);
row("reading every event back (before decoding)", file.readAllMs, lite.readAllMs);
row("reading one event by its number", file.readOneMs, lite.readOneMs);
row(`clearing a person from ${forgets} events`, file.forgetMs, lite.forgetMs);
console.log(`(the file's frames read, summed, and decoded: ${file.checkMs.toFixed(0)} ms)`);
if (failed) {
  console.error("a medium did not give back what was written");
  process.exit(1);
}
