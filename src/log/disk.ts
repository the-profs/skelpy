import { closeSync, existsSync, fsyncSync, ftruncateSync, openSync, readFileSync, renameSync, rmSync, statSync, unlinkSync, writeFileSync, writeSync } from "fs";
import { basename, dirname, join, resolve } from "path";
import type { World } from "../runtime/world.ts";
import { checkpointOf, type CheckpointData } from "../runtime/journal/checkpoint.ts";
import { decode, encode } from "../value/codec.ts";
import type { Value } from "../value/value.ts";
import { crc32, eventFrom, frame, hasMagic, readFrame, saltOf, type Event } from "./log.ts";
import { fileKeys, unlockPersonal } from "./keys.ts";
import { copySqliteLog, isSqliteFile, openSqliteLog, readSqliteLog, writeSqliteLog, type SqliteLog } from "./sqlite.ts";

export function replaceFile(path: string, bytes: Uint8Array) {
  const tmp = `${path}.tmp`;
  try {
    const fd = openSync(tmp, "w");
    try {
      writeSync(fd, bytes);
      fsyncSync(fd);
    } finally {
      closeSync(fd);
    }
    renameSync(tmp, path);
  } catch (err) {
    // A file half written is not left beside the one it was to replace.
    if (existsSync(tmp)) unlinkSync(tmp);
    throw err;
  }
  // A directory fsync makes the rename durable. Windows does not allow it.
  if (process.platform === "win32") return;
  const dir = openSync(dirname(path), "r");
  try {
    fsyncSync(dir);
  } finally {
    closeSync(dir);
  }
}

function syncFile(path: string) {
  const fd = openSync(path, "r+");
  try {
    fsyncSync(fd);
  } finally {
    closeSync(fd);
  }
}

// A directory fsync makes a rename durable. Windows does not allow it.
function syncDir(path: string) {
  if (process.platform === "win32") return;
  const dir = openSync(dirname(path), "r");
  try {
    fsyncSync(dir);
  } finally {
    closeSync(dir);
  }
}

export function logCutLine(cut: { bytes: number; events: number }): string {
  const events = cut.events === 1 ? "lost 1 event" : `lost ${cut.events} events`;
  return `log: trimmed ${cut.bytes} bytes, ${events}`;
}

export type LogWriter = {
  write(bytes: Uint8Array): void;
  setCount(events: number): void;
  adopt(bytes: number): void;
  detach(): void;
  close(): void;
  flush(): void;
  synced(): Promise<void>;
  syncs: number;
};

export function openLog(path: string): LogWriter {
  let fd: number | null = null;
  let size = existsSync(path) ? statSync(path).size : 0;
  let dirty = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let waiters: Array<() => void> = [];
  let syncs = 0;
  // A log that was closed is not opened again by a write: its lock may already be another writer's.
  let closed = false;
  const handle = () => {
    if (closed) throw new Error(`${path} was closed, and is not written again`);
    if (fd === null) fd = openSync(path, existsSync(path) ? "r+" : "w+");
    return fd;
  };
  const flush = () => {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    if (fd !== null && dirty) {
      fsyncSync(fd);
      syncs += 1;
    }
    dirty = false;
    const pending = waiters;
    waiters = [];
    for (const done of pending) done();
  };
  const touch = () => {
    dirty = true;
    if (timer) return;
    timer = setTimeout(flush, 0);
  };
  return {
    get syncs() {
      return syncs;
    },
    write(bytes) {
      writeSync(handle(), bytes, 0, bytes.length, size);
      size += bytes.length;
      touch();
    },
    setCount(events) {
      const note = new Uint8Array(4);
      new DataView(note.buffer).setUint32(0, events, true);
      writeSync(handle(), note, 0, 4, 4);
      touch();
    },
    adopt(bytes) {
      if (fd !== null) {
        closeSync(fd);
        fd = null;
      }
      size = bytes;
      dirty = false;
      flush();
    },
    // Lets go of the file while it is replaced whole; the next write opens the new one.
    detach() {
      flush();
      if (fd !== null) {
        closeSync(fd);
        fd = null;
      }
    },
    close() {
      flush();
      closed = true;
      if (fd !== null) {
        closeSync(fd);
        fd = null;
      }
    },
    flush,
    synced() {
      if (!dirty && !timer) return Promise.resolve();
      return new Promise((resolve) => {
        waiters.push(resolve);
        touch();
      });
    },
  };
}

// Where a log is kept: in SQLite, or in the file of 0.3 (docs/design/storage.md). A log that is there is read in the
// form it is in; a new one is made in SQLite, unless `store` says otherwise.
export type StoreKind = "sqlite" | "file";

export function storeOf(logPath: string, wanted: StoreKind = "sqlite"): StoreKind {
  if (!existsSync(logPath) || statSync(logPath).size === 0) return wanted;
  return isSqliteFile(logPath) ? "sqlite" : "file";
}

// The bytes of the log at a path, as the journal reads them, whichever form it is kept in.
export function readLogBytes(logPath: string): Uint8Array {
  if (isSqliteFile(logPath)) {
    const bytes = readSqliteLog(logPath);
    if (!bytes) throw new Error(`${logPath} is a database that holds no log`);
    return bytes;
  }
  return new Uint8Array(readFileSync(logPath));
}

// The keys of a log are kept beside it, in `<log>.keys`, which a copy of the log does not take.
export function keysPath(logPath: string): string {
  return `${logPath}.keys`;
}

export function attachLog(world: World, logPath: string, opts: { store?: StoreKind } = {}): { bytes: number; events: number } | null {
  const cut = storeOf(logPath, opts.store) === "sqlite" ? attachSqlite(world, logPath) : attachFile(world, logPath);
  world.sealLog();
  return cut;
}

// The keys a world made before it had a log are kept with the log's.
function attachKeys(world: World, logPath: string) {
  const keys = fileKeys(keysPath(logPath));
  world.keys.close();
  world.keys = keys;
}

function attachFile(world: World, logPath: string): { bytes: number; events: number } | null {
  const release = lockLog(logPath);
  let cut: { bytes: number; events: number } | null = null;
  try {
    attachKeys(world, logPath);
    if (existsSync(logPath)) {
      const bytes = new Uint8Array(readFileSync(logPath));
      const end = world.loadLog(bytes);
      // A frame cut by a crash was never acknowledged, so it is not a commit, and its bytes are not kept anywhere:
      // a copy of them would hold what `forget` cannot reach.
      if (end < bytes.length) trimFile(logPath, end);
      cut = world.logCut;
    }
  } catch (err) {
    // A log that cannot be read is not held: the lock and the keys go with the failure.
    world.keys.close();
    release();
    throw err;
  }
  const log = openLog(logPath);
  world.store = (bytes) => {
    world.keys.sync();
    log.detach();
    replaceFile(logPath, bytes);
    log.adopt(bytes.length);
  };
  // A frame is written after the keys it was sealed with are on disk: the file has no transaction to hold both.
  world.append = (bytes) => {
    world.keys.sync();
    log.write(bytes);
  };
  world.count = (events) => log.setCount(events);
  world.flush = () => log.flush();
  world.closeLog = () => {
    log.close();
    world.keys.close();
    release();
  };
  world.afterCommit = () => log.synced();
  return cut;
}

function attachSqlite(world: World, logPath: string): { bytes: number; events: number } | null {
  const release = lockLog(logPath);
  let log: SqliteLog | null = null;
  try {
    attachKeys(world, logPath);
    log = openSqliteLog(logPath, () => world.maybeCheckpoint(), () => world.keys.sync());
    if (!fromCheckpoint(world, log)) {
      const bytes = log.bytes();
      if (bytes) world.loadLog(bytes);
    }
  } catch (err) {
    // A log that cannot be read is not held: its database, its keys, and its lock go with the failure.
    log?.close();
    world.keys.close();
    release();
    throw err;
  }
  const opened = log;
  world.store = (bytes) => opened.store(bytes);
  world.rows = (change) => opened.rewriteRows(change);
  // A checkpoint is written when the log has grown by as much as the last one, so a large state is not written again
  // for each thousand small events: opening reads at most about twice the state.
  let grown = 0;
  let lastCheckpoint = 0;
  world.append = (bytes, seq) => {
    grown += bytes.length;
    opened.write(bytes, seq ?? null);
  };
  world.checkpointReady = () => grown >= lastCheckpoint;
  world.count = (events) => opened.setCount(events);
  world.flush = () => opened.flush();
  world.closeLog = () => {
    opened.close();
    world.keys.close();
    release();
  };
  world.afterCommit = () => opened.synced();
  world.checkpoint = (seq, value) => {
    const bytes = frame(encode(value));
    opened.writeCheckpoint(Number(seq), bytes);
    lastCheckpoint = bytes.length;
    grown = 0;
  };
  return world.logCut;
}

// A log opened from its last checkpoint and the frames after it. A checkpoint that cannot be read, or that does not
// fit what the log holds, is passed over, and the log is read whole: a checkpoint is never needed to be right.
function fromCheckpoint(world: World, log: SqliteLog): boolean {
  const checkpoint = log.checkpoint();
  if (!checkpoint) return false;
  let start: CheckpointData;
  try {
    start = checkpointOf(unlockPersonal(unframe(checkpoint.frame), world.keys));
  } catch {
    return false;
  }
  const tail = log.bytesAfter(checkpoint.n);
  if (!tail) return false;
  const salt = saltOf(unframe(tail.subarray(8, 8 + 8 + new DataView(tail.buffer, tail.byteOffset + 8, 4).getUint32(0, true))));
  const read = (bytes: Uint8Array | null): Event | undefined => {
    if (!bytes) return undefined;
    const found = readFrame(bytes, 0, salt);
    if (!found || !found.ok) throw new Error("an event before the checkpoint is damaged");
    return eventFrom(unlockPersonal(found.value, world.keys));
  };
  world.loadCheckpoint(tail, start, {
    read: (seq) => read(log.eventFrame(Number(seq))),
    all: () => log.eventsUpTo(checkpoint.n).map((bytes) => read(bytes)!),
  });
  return true;
}

// The value of a frame whose sum is right, without a salt: the root, and a checkpoint.
function unframe(bytes: Uint8Array): Value {
  const length = new DataView(bytes.buffer, bytes.byteOffset, 4).getUint32(0, true);
  const sum = new DataView(bytes.buffer, bytes.byteOffset + 4 + length, 4).getUint32(0, true);
  if (crc32(bytes.subarray(0, 4 + length)) !== sum) throw new Error("a damaged frame");
  return decode(bytes.subarray(4, 4 + length));
}

// A copy is written as a log beside nothing it could replace: into a folder it takes the log's name, and over a
// file only when that file is a log too, so a slip of the arguments never overwrites a program.
// A copy is kept in SQLite whatever form the log is in, so copying a log of 0.3 and restoring the copy moves it there.
export function copyLog(from: string, to: string): { bytes: number; path: string } {
  if (!existsSync(from)) throw new Error(`no log at ${from}`);
  const sqlite = isSqliteFile(from);
  const bytes = sqlite ? null : new Uint8Array(readFileSync(from));
  if (bytes && !hasMagic(bytes)) throw new Error(`${from} is not a log`);
  const path = existsSync(to) && statSync(to).isDirectory() ? join(to, basename(from)) : to;
  if (resolve(path) === resolve(from)) throw new Error(`${path} is the log itself`);
  // A live log is not replaced behind the back of the server that writes it.
  const holder = logHolder(path);
  if (holder) throw new Error(`${path} is the log that process ${holder.pid} is writing; a copy does not replace it`);
  if (existsSync(path)) {
    const there = new Uint8Array(readFileSync(path).subarray(0, 4));
    if (!statSync(path).isFile() || !(hasMagic(there) || isSqliteFile(path))) throw new Error(`${path} is there and is not a log; a copy does not replace it`);
  }
  if (sqlite) {
    // Through SQLite, so a copy taken while the server writes is the log at one commit.
    const tmp = `${path}.copy`;
    copySqliteLog(from, tmp);
    syncFile(tmp);
    for (const stale of [`${path}-wal`, `${path}-shm`]) rmSync(stale, { force: true });
    renameSync(tmp, path);
    syncDir(path);
  } else {
    writeSqliteLog(path, bytes!);
    syncFile(path);
    syncDir(path);
  }
  return { bytes: statSync(path).size, path };
}

export function trimFile(path: string, end: number) {
  const fd = openSync(path, "r+");
  try {
    ftruncateSync(fd, end);
    fsyncSync(fd);
  } finally {
    closeSync(fd);
  }
}

// A log has one writer. The writer holds `<log>.lock`, made only if it is not there, which says its process and,
// for a server, the loopback port and the token of its operator route. Another process that wants the log finds the
// server there and asks it, and a lock whose process is gone is taken over.
// `control` is the loopback port on which the server hands its log to a new version (docs/design/updates.md).
export type LogHolder = { pid: number; port?: number; token?: string; control?: number };

const held = new Set<string>();
let signals = false;
// A server that is stopped by a signal lets go of its log as one that ends does.
function onSignals() {
  if (signals) return;
  signals = true;
  for (const [signal, code] of [["SIGINT", 130], ["SIGTERM", 143]] as const) {
    process.once(signal, () => process.exit(code));
  }
}
process.on("exit", () => {
  for (const lock of held) {
    try {
      unlinkSync(lock);
    } catch {
      // It is gone already.
    }
  }
});

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return (err as { code?: string }).code === "EPERM";
  }
}

export function logHolder(logPath: string): LogHolder | null {
  const lock = `${logPath}.lock`;
  if (!existsSync(lock)) return null;
  try {
    const holder = JSON.parse(readFileSync(lock, "utf8")) as LogHolder;
    return typeof holder.pid === "number" && alive(holder.pid) && !(holder.pid === process.pid && !held.has(lock)) ? holder : null;
  } catch {
    return null;
  }
}

export function lockLog(logPath: string): () => void {
  const lock = `${logPath}.lock`;
  for (let tries = 0; tries < 2; tries++) {
    try {
      const fd = openSync(lock, "wx", 0o600);
      try {
        writeSync(fd, JSON.stringify({ pid: process.pid }));
      } finally {
        closeSync(fd);
      }
      held.add(lock);
      onSignals();
      return () => {
        if (!held.delete(lock)) return;
        try {
          unlinkSync(lock);
        } catch {
          // It is gone already.
        }
      };
    } catch (err) {
      if ((err as { code?: string }).code !== "EEXIST") throw err;
      const holder = logHolder(logPath);
      if (holder) throw new Error(`${logPath} is open in process ${holder.pid}${held.has(lock) ? " (this one)" : ""}`);
      // The process that held it is gone, so the lock says nothing.
      unlinkSync(lock);
    }
  }
  throw new Error(`could not lock ${logPath}`);
}

// A server says where its operator route is, for the commands that run while it does.
export function announceLog(logPath: string, port: number, token: string, control?: number) {
  writeFileSync(`${logPath}.lock`, JSON.stringify({ pid: process.pid, port, token, ...(control ? { control } : {}) }), { mode: 0o600 });
}
