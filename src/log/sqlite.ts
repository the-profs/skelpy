// The log kept in SQLite (docs/design/storage.md). It holds the same frames as the file, each with its sum and salt:
// the root in `root`, and every frame after it, events, visitors, and keys, in `frames`, in the order they were
// written. A commit is a transaction, and the commits of one turn share it, as they share one fsync in the file.
// The journal reads the frames back as the bytes of a log, so everything that reads a log reads either.
import { Database } from "bun:sqlite";
import { closeSync, existsSync, openSync, readSync, renameSync, rmSync } from "fs";
import { decode } from "../value/codec.ts";
import { field, type Value } from "../value/value.ts";
import { frameKind, LOG_MAGIC } from "./log.ts";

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

// A log opened to be read. A log in write-ahead mode whose files beside it are gone, as a log a server closed, or a
// copy of it, needs them made again before it is read, and some builds of SQLite, as macOS's, do not make them for a
// connection that only reads: the log is then opened as a writer, which makes them, reads, and removes them as it
// closes. Nothing is written to it either way.
function readingDatabase(path: string): Database {
  let db: Database | null = null;
  try {
    db = new Database(path, { readonly: true });
    once(db, "SELECT 1 FROM sqlite_master LIMIT 1", (statement) => statement.get());
    return db;
  } catch (err) {
    db?.close(true);
    if (!(err instanceof Error) || !/unable to open/i.test(err.message)) throw err;
    return new Database(path, { readwrite: true, create: false });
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
  // `seq` is the number of the event a frame holds, and null for a visitor or a key.
  db.run("CREATE TABLE IF NOT EXISTS frames (n INTEGER PRIMARY KEY, frame BLOB NOT NULL, seq INTEGER)");
  const columns = once(db, "PRAGMA table_info(frames)", (s) => s.all()) as { name: string }[];
  if (!columns.some((column) => column.name === "seq")) {
    // A log of the first SQLite build: its events are numbered once, from their frames.
    db.run("ALTER TABLE frames ADD COLUMN seq INTEGER");
    const rows = once(db, "SELECT n, frame FROM frames", (s) => s.values()) as [number, Uint8Array][];
    once(db, "UPDATE frames SET seq = ? WHERE n = ?", (update) => {
      for (const [n, frame] of rows) {
        const seq = seqOf(frame);
        if (seq !== null) update.run(seq, n);
      }
    });
  }
  db.run("CREATE INDEX IF NOT EXISTS frames_seq ON frames (seq)");
  // A checkpoint is the state after the frame `n`, the event `seq`.
  db.run("CREATE TABLE IF NOT EXISTS checkpoints (n INTEGER PRIMARY KEY, seq INTEGER NOT NULL, frame BLOB NOT NULL)");
}

// The number of the event a frame holds, or null for a frame that is not an event, or one that cannot be read.
function seqOf(frame: Uint8Array): number | null {
  const value = frameValue(frame);
  if (!value || frameKind(value) !== "") return null;
  const seq = field(value, "seq");
  return seq?.t === "int" ? Number(seq.n) : null;
}

// The value a frame holds, read without its sum: the sum is checked when the journal reads the log.
function frameValue(frame: Uint8Array): Value | null {
  try {
    return decode(frame.subarray(4, frame.length - 4));
  } catch {
    return null;
  }
}

// The frames of a log in the file's form: its magic, the events it says were committed, the root, and the rest, or
// only those after the frame `after`.
function asBytes(db: Database, after = 0): Uint8Array | null {
  const root = once(db, "SELECT frame, committed FROM root WHERE id = 1", (s) => s.get()) as { frame: Uint8Array; committed: number } | null;
  if (!root) return null;
  const rows = once(db, "SELECT frame FROM frames WHERE n > ? ORDER BY n", (s) => s.values(after)) as [Uint8Array][];
  // The events the frames before `after` hold are not counted among those the log says were committed here.
  const before = after > 0 ? ((once(db, "SELECT count(*) AS c FROM frames WHERE n <= ? AND seq IS NOT NULL", (s) => s.get(after)) as { c: number }).c) : 0;
  let size = 8 + root.frame.length;
  for (const [frame] of rows) size += frame.length;
  const out = new Uint8Array(size);
  out.set(LOG_MAGIC, 0);
  new DataView(out.buffer).setUint32(4, Math.max(0, root.committed - before), true);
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
  // A checkpoint is of the log as it was, and the log written whole may have cleared what it holds.
  db.run("DELETE FROM checkpoints");
  db.run("INSERT OR REPLACE INTO root (id, frame, committed) VALUES (1, ?, ?)", [root, committed]);
  once(db, "INSERT INTO frames (n, frame, seq) VALUES (?, ?, ?)", (insert) => frames.forEach((frame, i) => insert.run(i + 1, frame, seqOf(frame))));
}

// The log at a path as the bytes the journal reads, whichever form it is kept in; null when there is none.
// A log kept in SQLite, as its bytes: none when the database is not a log, and nothing in them when it is a log that
// nothing has been written to yet, as the log of a server that has had no event.
export function readSqliteLog(path: string): Uint8Array | null {
  const db = readingDatabase(path);
  try {
    if (!db.query("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'root'").get()) return null;
    return asBytes(db) ?? new Uint8Array();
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
  const db = readingDatabase(from);
  try {
    for (const stale of [to, `${to}-wal`, `${to}-shm`]) rmSync(stale, { force: true });
    db.run("VACUUM INTO ?", [to]);
  } finally {
    db.close(true);
  }
}

export type Checkpoint = { n: number; seq: number; frame: Uint8Array };

export type SqliteLog = {
  bytes(): Uint8Array | null;
  // The last checkpoint, and the log in the file's form with only the frames after it.
  checkpoint(): Checkpoint | null;
  bytesAfter(n: number): Uint8Array | null;
  // The frames of the events up to the frame `n`, in order; and the frame of one event.
  eventsUpTo(n: number): Uint8Array[];
  eventFrame(seq: number): Uint8Array | null;
  writeCheckpoint(seq: number, frame: Uint8Array): void;
  // What a forget changes: the events it cleared, the root, and the keys of the people it forgot, in the transaction
  // of the forget's own commit. The checkpoints go, since they hold what was cleared.
  rewriteRows(change: { events: { seq: number; frame: Uint8Array }[]; root: Uint8Array }): void;
  lastFrame(): number;
  write(frame: Uint8Array, seq?: number | null): void;
  setCount(events: number): void;
  store(bytes: Uint8Array): void;
  flush(): void;
  synced(): Promise<void>;
  close(): void;
  copy(to: string): void;
};

// `committed` is called when the commits of a turn are on disk, between turns, where the server's state is the state
// after them: the place for a checkpoint. `durable` is called before anything written is made durable: the keys that
// seal a person's values are on disk first.
export function openSqliteLog(path: string, committed?: () => void, durable?: () => void): SqliteLog {
  const db = new Database(path, { create: true });
  prepare(db);
  let next = ((once(db, "SELECT max(n) AS n FROM frames", (s) => s.get()) as { n: number | null }).n ?? 0) + 1;
  const insert = db.prepare("INSERT INTO frames (n, frame, seq) VALUES (?, ?, ?)");
  const count = db.prepare("UPDATE root SET committed = ? WHERE id = 1");
  let open = false;
  let closed = false;
  let scrub = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let waiters: Array<() => void> = [];
  const begin = () => {
    if (closed) throw new Error(`${path} was closed, and is not written again`);
    if (open) return;
    db.run("BEGIN IMMEDIATE");
    open = true;
    if (!timer) timer = setTimeout(endTurn, 0);
  };
  function endTurn() {
    const wrote = open;
    flush();
    if (wrote && !closed) committed?.();
  }
  // The commits of a turn are one transaction, and it is committed when the turn ends, or when something waits.
  function flush() {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    if (open) {
      durable?.();
      db.run("COMMIT");
      open = false;
      if (scrub) {
        scrub = false;
        db.run("PRAGMA wal_checkpoint(TRUNCATE)");
      }
    }
    const pending = waiters;
    waiters = [];
    for (const done of pending) done();
  }
  return {
    bytes: () => asBytes(db),
    checkpoint: () => (once(db, "SELECT n, seq, frame FROM checkpoints ORDER BY n DESC LIMIT 1", (s) => s.get()) as Checkpoint | null) ?? null,
    bytesAfter: (n) => asBytes(db, n),
    eventsUpTo: (n) => (once(db, "SELECT frame FROM frames WHERE n <= ? AND seq IS NOT NULL ORDER BY n", (s) => s.values(n)) as [Uint8Array][]).map(([frame]) => frame),
    eventFrame: (seq) => (once(db, "SELECT frame FROM frames WHERE seq = ?", (s) => s.get(seq)) as { frame: Uint8Array } | null)?.frame ?? null,
    lastFrame: () => next - 1,
    // A checkpoint follows the commits it is of, which are on disk, in a transaction of its own. The last two are kept.
    writeCheckpoint(seq, frame) {
      flush();
      durable?.();
      db.transaction(() => {
        once(db, "INSERT OR REPLACE INTO checkpoints (n, seq, frame) VALUES (?, ?, ?)", (s) => s.run(next - 1, seq, frame));
        once(db, "DELETE FROM checkpoints WHERE n NOT IN (SELECT n FROM checkpoints ORDER BY n DESC LIMIT 2)", (s) => s.run());
      })();
    },
    rewriteRows(change) {
      begin();
      db.run("SAVEPOINT forget");
      try {
        once(db, "UPDATE frames SET frame = ? WHERE seq = ?", (update) => {
          for (const event of change.events) update.run(event.frame, event.seq);
        });
        once(db, "UPDATE root SET frame = ? WHERE id = 1", (s) => s.run(change.root));
        db.run("DELETE FROM checkpoints");
        db.run("RELEASE forget");
      } catch (err) {
        db.run("ROLLBACK TO forget");
        db.run("RELEASE forget");
        throw err;
      }
      // What was cleared leaves the write-ahead log once the commit is on disk.
      scrub = true;
    },
    write(frame, seq = null) {
      begin();
      insert.run(next++, frame, seq);
    },
    setCount(events) {
      begin();
      count.run(events);
    },
    // The log written whole, as a forget or a log without a root needs: one transaction, then the write-ahead log is
    // emptied, so what was cleared is in no file.
    store(bytes) {
      flush();
      durable?.();
      db.transaction(() => fill(db, bytes))();
      next = ((once(db, "SELECT max(n) AS n FROM frames", (s) => s.get()) as { n: number | null }).n ?? 0) + 1;
      db.run("PRAGMA wal_checkpoint(TRUNCATE)");
    },
    // The turn ends here when something asks the commits to be on disk now.
    flush: endTurn,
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
