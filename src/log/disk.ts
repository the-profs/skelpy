import { closeSync, existsSync, fsyncSync, ftruncateSync, openSync, readFileSync, renameSync, statSync, writeSync } from "fs";
import { dirname } from "path";
import type { World } from "../runtime/world.ts";

export function replaceFile(path: string, bytes: Uint8Array) {
  const tmp = `${path}.tmp`;
  const fd = openSync(tmp, "w");
  try {
    writeSync(fd, bytes);
    fsyncSync(fd);
  } finally {
    closeSync(fd);
  }
  renameSync(tmp, path);
  // A directory fsync makes the rename durable. Windows does not allow it.
  if (process.platform === "win32") return;
  const dir = openSync(dirname(path), "r");
  try {
    fsyncSync(dir);
  } finally {
    closeSync(dir);
  }
}

function keepTail(path: string, cut: Uint8Array) {
  if (cut.length === 0) return;
  const tail = `${path}.tail`;
  const prev = existsSync(tail) ? new Uint8Array(readFileSync(tail)) : new Uint8Array();
  const out = new Uint8Array(prev.length + cut.length);
  out.set(prev, 0);
  out.set(cut, prev.length);
  replaceFile(tail, out);
}

export function logCutLine(cut: { bytes: number; events: number }): string {
  const events = cut.events === 1 ? "lost 1 event" : `lost ${cut.events} events`;
  return `log: trimmed ${cut.bytes} bytes, ${events}`;
}

export type LogWriter = {
  write(bytes: Uint8Array): void;
  setCount(events: number): void;
  adopt(bytes: number): void;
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
  const handle = () => {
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
    close() {
      flush();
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

export function attachLog(world: World, logPath: string): { bytes: number; events: number } | null {
  let cut: { bytes: number; events: number } | null = null;
  if (existsSync(logPath)) {
    const bytes = new Uint8Array(readFileSync(logPath));
    const end = world.loadLog(bytes);
    if (end < bytes.length) {
      keepTail(logPath, bytes.subarray(end));
      trimFile(logPath, end);
    }
    cut = world.logCut;
  }
  const log = openLog(logPath);
  world.store = (bytes) => {
    log.close();
    replaceFile(logPath, bytes);
    log.adopt(bytes.length);
  };
  world.append = (bytes) => log.write(bytes);
  world.count = (events) => log.setCount(events);
  world.flush = () => log.flush();
  world.closeLog = () => log.close();
  world.afterCommit = () => log.synced();
  return cut;
}

export function copyLog(from: string, to: string): number {
  if (!existsSync(from)) throw new Error(`no log at ${from}`);
  const bytes = new Uint8Array(readFileSync(from));
  replaceFile(to, bytes);
  return bytes.length;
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
