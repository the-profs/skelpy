// What the first build reads of each log of the conformance suite, and of the logs of `conformance/spec/logs/`, written
// to conformance/spec/logs.jsonl, which the reader of another build is held to (docs/foundation-roadmap.md, step B5):
// of each, the form it is kept in; its bytes as the journal reads them, the file's magic, the events said committed,
// the root, and each frame after it, by their SHA-256 and length; how many frames read, where they end, and how many
// events were lost; each frame's value with each person's value opened with the keys beside the log, by the SHA-256
// of their bytes one after another; the checkpoints of a log in SQLite; and the subjects of the keys. A log that does
// not read says why.
// `bun scripts/logs.ts` writes it; with `--check`, it writes nothing and exits 1 when it is not current;
// `bun scripts/logs.ts fixtures` makes the logs of `conformance/spec/logs/` again, which are kept as they are made.
import { Database } from "bun:sqlite";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";
import { Glob } from "bun";
import { keysPath, readLogBytes } from "../src/log/disk.ts";
import { fileKeys, memoryKeys, unlockPersonal, type KeyStore } from "../src/log/keys.ts";
import { frame, frameKind, hasMagic, legacyFrames, saltOf, scanFrames, textOf } from "../src/log/log.ts";
import { isSqliteFile, writeSqliteLog } from "../src/log/sqlite.ts";
import { encode } from "../src/value/codec.ts";
import { field, rec, vint, vtext, type Value } from "../src/value/value.ts";

const root = join(import.meta.dir, "..");
export const LOGS = join(root, "conformance/spec/logs.jsonl");
const FIXTURES = join(root, "conformance/spec/logs");

const sha = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");

// The logs read: those of the cases, and the fixtures.
function logs(): string[] {
  const found: string[] = [];
  for (const dir of [join(root, "conformance/cases"), FIXTURES]) {
    if (!existsSync(dir)) continue;
    for (const name of new Glob("**/*.log").scanSync(dir)) found.push(join(dir, name));
  }
  return found.map((path) => relative(root, path).replaceAll("\\", "/")).sort();
}

// A log copied with what is beside it, so that reading it changes nothing of the one kept.
function copied(path: string): { log: string; done: () => void } {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-logs-"));
  const log = join(dir, "app.sky.log");
  for (const suffix of ["", "-wal", ".keys"]) if (existsSync(`${path}${suffix}`)) copyFileSync(`${path}${suffix}`, `${log}${suffix}`);
  return { log, done: () => rmSync(dir, { recursive: true, force: true }) };
}

// The rows a query gives of a database, read and let go of: a statement or a database left open keeps its files open,
// and Windows does not let a file that is open be removed.
function rows(path: string, sql: string): unknown[] {
  const db = new Database(path, { readonly: true });
  try {
    const statement = db.prepare(sql);
    try {
      return statement.all();
    } finally {
      statement.finalize();
    }
  } finally {
    db.close(true);
  }
}

function verdict(path: string): object {
  const { log, done } = copied(join(root, path));
  try {
    const form = isSqliteFile(log) ? "sqlite" : "file";
    // The checkpoints are read before the log, whose reading may write its write-ahead log into it.
    const checkpoints: object[] = [];
    if (form === "sqlite") {
      const table = rows(log, "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'checkpoints'");
      if (table.length) for (const row of rows(log, "SELECT n, seq, frame FROM checkpoints ORDER BY n") as { n: number; seq: number; frame: Uint8Array }[]) checkpoints.push({ n: row.n, seq: row.seq, frame: sha(row.frame) });
    }
    let bytes: Uint8Array;
    try {
      bytes = readLogBytes(log);
    } catch (err) {
      return { form, unread: (err as Error).message };
    }
    let scanned;
    try {
      scanned = hasMagic(bytes) ? scanFrames(bytes) : legacyFrames(bytes);
    } catch (err) {
      return { form, bytes: sha(bytes), length: bytes.length, damage: (err as Error).message };
    }
    // The keys beside the log, and those a log of format 3 kept in itself, as the journal adopts them.
    const keys: KeyStore = existsSync(keysPath(log)) ? fileKeys(keysPath(log)) : memoryKeys();
    try {
      const rootValue = scanned.values[0];
      const inRoot = rootValue ? field(rootValue, "keys") : undefined;
      if (inRoot?.t === "rec") for (const [subject, key] of inRoot.f) if (key.t === "text") keys.adopt(subject, key.s);
      for (const value of scanned.values) if (frameKind(value) === "key") keys.adopt(textOf(value, "subject"), textOf(value, "key"));
      const opened = createHash("sha256");
      for (const value of scanned.values) {
        const valueBytes = encode(unlockPersonal(value, keys));
        opened.update(new Uint8Array(new Uint32Array([valueBytes.length]).buffer));
        opened.update(valueBytes);
      }
      const subjects = existsSync(keysPath(log)) ? (rows(keysPath(log), "SELECT subject FROM keys ORDER BY subject") as { subject: string }[]).map((row) => row.subject) : [];
      return { form, bytes: sha(bytes), length: bytes.length, frames: scanned.values.length, end: scanned.end, lost: scanned.lost, opened: opened.digest("hex"), checkpoints, keys: subjects };
    } finally {
      keys.close();
    }
  } finally {
    done();
  }
}

export function logsRecord(): string {
  return `${logs().map((path) => JSON.stringify({ log: path, ...verdict(path) })).join("\n")}\n`;
}

// An event of the fixtures, whose arguments are as long as asked, so that its frame runs over pages of its own.
function event(seq: number, size: number): Value {
  return rec({ seq: vint(seq), time: vint(1_700_000_000_000 + seq), name: vtext("bump"), args: { t: "list", xs: [vtext("x".repeat(size))] }, next: vint(-1) });
}

// The logs of the fixtures, made from the log of the case of checkpoints: one in SQLite with frames of every size, so
// its tables have pages within pages and rows that run over pages of their own; and one whose last commits are still
// in its write-ahead log, as a server that stopped without closing it leaves it.
function fixtures() {
  const base = readLogBytes(join(root, "conformance/cases/flows/logs/checkpoint/app.sky.log"));
  const scanned = scanFrames(base);
  const salt = saltOf(scanned.values[0]!) ?? null;
  const frames: Uint8Array[] = scanned.values.map((value, i) => frame(encode(value), i === 0 ? null : salt));
  let seq = 5000;
  for (const [size, count] of [[10, 40], [900, 20], [3000, 10], [4100, 10], [9000, 5], [70_000, 2]] as const) {
    for (let n = 0; n < count; n++) frames.push(frame(encode(event(seq++, size + n)), salt));
  }
  const committed = frames.length - 1;
  const total = 8 + frames.reduce((sum, bytes) => sum + bytes.length, 0);
  const whole = new Uint8Array(total);
  whole.set([0x53, 0x4b, 0x4c, 0x33]);
  new DataView(whole.buffer).setUint32(4, committed, true);
  let at = 8;
  for (const bytes of frames) {
    whole.set(bytes, at);
    at += bytes.length;
  }
  const big = join(FIXTURES, "pages.log");
  rmSync(big, { force: true });
  writeSqliteLog(big, whole);
  // The log in write-ahead mode, copied while it is open, with its write-ahead log beside it.
  const dir = mkdtempSync(join(tmpdir(), "skelpy-wal-"));
  try {
    const open = join(dir, "open.log");
    const db = new Database(open, { create: true });
    db.run("PRAGMA journal_mode = WAL");
    db.run("PRAGMA wal_autocheckpoint = 0");
    db.run("CREATE TABLE root (id INTEGER PRIMARY KEY CHECK (id = 1), frame BLOB NOT NULL, committed INTEGER NOT NULL)");
    db.run("CREATE TABLE frames (n INTEGER PRIMARY KEY, frame BLOB NOT NULL, seq INTEGER)");
    db.run("CREATE INDEX frames_seq ON frames (seq)");
    db.run("CREATE TABLE checkpoints (n INTEGER PRIMARY KEY, seq INTEGER NOT NULL, frame BLOB NOT NULL)");
    db.run("INSERT INTO root (id, frame, committed) VALUES (1, ?, 0)", [frames[0]!]);
    const insert = db.prepare("INSERT INTO frames (n, frame, seq) VALUES (?, ?, ?)");
    // Several commits, each a transaction, the root's count moved in each, as a server writes them.
    for (let n = 1; n < 40; n++) {
      db.transaction(() => {
        insert.run(n, frames[n]!, n);
        db.run("UPDATE root SET committed = ? WHERE id = 1", [n]);
      })();
    }
    insert.finalize();
    const wal = join(FIXTURES, "wal.log");
    copyFileSync(open, wal);
    copyFileSync(`${open}-wal`, `${wal}-wal`);
    db.close(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  if (process.argv[2] === "fixtures") {
    fixtures();
  } else {
    const text = logsRecord();
    if (process.argv[2] === "--check") {
      let old = "";
      try {
        old = readFileSync(LOGS, "utf8");
      } catch {
        // Said below.
      }
      if (old !== text) {
        console.error(`${LOGS} is not what the first build reads: run bun scripts/logs.ts`);
        process.exit(1);
      }
    } else writeFileSync(LOGS, text);
  }
}
