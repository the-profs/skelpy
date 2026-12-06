// The log kept in SQLite (docs/design/storage.md). It holds the same frames as the file, each with its sum and salt:
// the root in `root`, and every frame after it, events, visitors, and keys, in `frames`, in the order they were
// written. A commit is a transaction, and the commits of one turn share it, as they share one fsync in the file.
// The journal reads the frames back as the bytes of a log, so everything that reads a log reads either.
import { Database } from "bun:sqlite";
import { closeSync, existsSync, openSync, readSync, renameSync, rmSync } from "fs";
import { LOG_MAGIC } from "./log.ts";

const SQLITE_MAGIC = "SQLite format 3\0";

// Whether the file at a path is a SQLite database, by its first bytes.
export function isSqliteFile(path: string): boolean {
  if (!existsSync(path)) return false;
  const fd = openSync(path, "r");
  try {
    const head = new Uint8Array(16);
    const read = readSync(fd, head, 0, 16, 0);
    return read === 16 && new TextDecoder().decode(head) === SQLITE_MAGIC;
  } finally {
    closeSync(fd);
  }
}

// A statement that is run once and let go of. A statement left open keeps the database's files open after `close`,
// and Windows does not let a file that is open be removed or replaced.
function once<T>(db: Database, sql: string, run: (statement: ReturnType<Database["prepare"]>) => T): T {
  const statement = db.prepare(sql);
  try {
    return run(statement);
  } finally {
    statement.finalize();
  }
}

function prepare(db: Database) {
  db.run("PRAGMA journal_mode = WAL");
  // FULL syncs the write-ahead log at each commit, so a commit that is answered is on disk.
  db.run("PRAGMA synchronous = FULL");
  // What a forget clears is overwritten, and not left in a free page.
  db.run("PRAGMA secure_delete = ON");
  db.run("CREATE TABLE IF NOT EXISTS root (id INTEGER PRIMARY KEY CHECK (id = 1), frame BLOB NOT NULL, committed INTEGER NOT NULL)");
  db.run("CREATE TABLE IF NOT EXISTS frames (n INTEGER PRIMARY KEY, frame BLOB NOT NULL)");
}

// The frames of a log in the file's form: its magic, the events it says were committed, the root, and the rest.
function asBytes(db: Database): Uint8Array | null {
  const root = once(db, "SELECT frame, committed FROM root WHERE id = 1", (s) => s.get()) as { frame: Uint8Array; committed: number } | null;
  if (!root) return null;
  const rows = once(db, "SELECT frame FROM frames ORDER BY n", (s) => s.values()) as [Uint8Array][];
  let size = 8 + root.frame.length;
  for (const [frame] of rows) size += frame.length;
  const out = new Uint8Array(size);
  out.set(LOG_MAGIC, 0);
  new DataView(out.buffer).setUint32(4, root.committed, true);
  out.set(root.frame, 8);
  let at = 8 + root.frame.length;
  for (const [frame] of rows) {
    out.set(frame, at);
    at += frame.length;
  }
  return out;
}

// A log in the file's form, cut into its root, the frames after it, and the events it says were committed.
function cut(bytes: Uint8Array): { root: Uint8Array; frames: Uint8Array[]; committed: number } {
  if (bytes.length < 8 || !LOG_MAGIC.every((byte, i) => bytes[i] === byte)) throw new Error("not a log of this format");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const committed = view.getUint32(4, true);
  const frames: Uint8Array[] = [];
  let at = 8;
  while (at + 8 <= bytes.length) {
    const length = view.getUint32(at, true);
    if (at + 8 + length > bytes.length) break;
    frames.push(bytes.slice(at, at + 8 + length));
    at += 8 + length;
  }
  const root = frames.shift();
  if (!root) throw new Error("a log without its first frame");
  return { root, frames, committed };
}

function fill(db: Database, bytes: Uint8Array) {
  const { root, frames, committed } = cut(bytes);
  db.run("DELETE FROM frames");
  db.run("INSERT OR REPLACE INTO root (id, frame, committed) VALUES (1, ?, ?)", [root, committed]);
  once(db, "INSERT INTO frames (n, frame) VALUES (?, ?)", (insert) => frames.forEach((frame, i) => insert.run(i + 1, frame)));
}

// The log at a path as the bytes the journal reads, whichever form it is kept in; null when there is none.
export function readSqliteLog(path: string): Uint8Array | null {
  const db = new Database(path, { readonly: true });
  try {
    return asBytes(db);
  } finally {
    db.close(true);
  }
}

// A log written whole into a new database, which then takes the place of what is at the path. Nothing may hold that
// path: its write-ahead files would be read into the new database.
export function writeSqliteLog(path: string, bytes: Uint8Array) {
  const tmp = `${path}.tmp`;
  for (const leftover of [tmp, `${tmp}-wal`, `${tmp}-shm`]) rmSync(leftover, { force: true });
  try {
    const db = new Database(tmp, { create: true });
    try {
      prepare(db);
      db.transaction(() => fill(db, bytes))();
      // The write-ahead log goes into the database, so the one file holds it all.
      db.run("PRAGMA wal_checkpoint(TRUNCATE)");
      db.run("PRAGMA journal_mode = DELETE");
    } finally {
      db.close(true);
    }
    for (const stale of [`${path}-wal`, `${path}-shm`]) rmSync(stale, { force: true });
    renameSync(tmp, path);
  } catch (err) {
    for (const leftover of [tmp, `${tmp}-wal`, `${tmp}-shm`]) rmSync(leftover, { force: true });
    throw err;
  }
}

// A consistent copy of a log that a server may be writing, taken through SQLite.
export function copySqliteLog(from: string, to: string) {
  const db = new Database(from, { readonly: true });
  try {
    for (const stale of [to, `${to}-wal`, `${to}-shm`]) rmSync(stale, { force: true });
    db.run("VACUUM INTO ?", [to]);
  } finally {
    db.close(true);
  }
}

export type SqliteLog = {
  bytes(): Uint8Array | null;
  write(frame: Uint8Array): void;
  setCount(events: number): void;
  store(bytes: Uint8Array): void;
  flush(): void;
  synced(): Promise<void>;
  close(): void;
  copy(to: string): void;
};

export function openSqliteLog(path: string): SqliteLog {
  const db = new Database(path, { create: true });
  prepare(db);
  let next = ((once(db, "SELECT max(n) AS n FROM frames", (s) => s.get()) as { n: number | null }).n ?? 0) + 1;
  const insert = db.prepare("INSERT INTO frames (n, frame) VALUES (?, ?)");
  const count = db.prepare("UPDATE root SET committed = ? WHERE id = 1");
  let open = false;
  let closed = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let waiters: Array<() => void> = [];
  const begin = () => {
    if (closed) throw new Error(`${path} was closed, and is not written again`);
    if (open) return;
    db.run("BEGIN IMMEDIATE");
    open = true;
    if (!timer) timer = setTimeout(flush, 0);
  };
  // The commits of a turn are one transaction, and it is committed when the turn ends, or when something waits.
  function flush() {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    if (open) {
      db.run("COMMIT");
      open = false;
    }
    const pending = waiters;
    waiters = [];
    for (const done of pending) done();
  }
  return {
    bytes: () => asBytes(db),
    write(frame) {
      begin();
      insert.run(next++, frame);
    },
    setCount(events) {
      begin();
      count.run(events);
    },
    // The log written whole, as a forget or a log without a root needs: one transaction, then the write-ahead log is
    // emptied, so what was cleared is in no file.
    store(bytes) {
      flush();
      db.transaction(() => fill(db, bytes))();
      next = ((once(db, "SELECT max(n) AS n FROM frames", (s) => s.get()) as { n: number | null }).n ?? 0) + 1;
      db.run("PRAGMA wal_checkpoint(TRUNCATE)");
    },
    flush,
    synced() {
      if (!open) return Promise.resolve();
      return new Promise((resolve) => waiters.push(resolve));
    },
    close() {
      if (closed) return;
      flush();
      closed = true;
      insert.finalize();
      count.finalize();
      db.run("PRAGMA wal_checkpoint(TRUNCATE)");
      db.close(true);
    },
    copy(to) {
      flush();
      for (const stale of [to, `${to}-wal`, `${to}-shm`]) rmSync(stale, { force: true });
      db.run("VACUUM INTO ?", [to]);
    },
  };
}
