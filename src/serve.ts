import { closeSync, existsSync, fsyncSync, ftruncateSync, mkdirSync, openSync, readFileSync, renameSync, statSync, watch, writeFileSync, writeSync } from "fs";
import { basename, dirname, join, resolve } from "path";
import { browserRuntime } from "./browser-runtime.ts";
import { encode, decode } from "./codec.ts";
import { resolveProgram } from "./package.ts";
import { World } from "./runtime.ts";
import { field, vtext, type Value } from "./value.ts";

const LATENCY_MS = 300;
const BAND_BYTES = 256;
const TICK_MS = 250;

export const slowLink = { latencyMs: LATENCY_MS, bandBytes: BAND_BYTES, tickMs: TICK_MS };

export function thinPresence(world: World, value: Value): Value {
  return thin(world, value);
}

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

export function sessionCookie(value: string): string {
  return `skelpy=${encodeURIComponent(value)}; HttpOnly; Secure; SameSite=Lax; Path=/`;
}

export function writeScreens(dir: string, world: World) {
  mkdirSync(dir, { recursive: true });
  for (const name of world.prog.screens.keys()) {
    writeFileSync(resolve(dir, `${name}.bin`), encode(world.screenPayload(name)));
  }
}

export async function bundleRuntime(): Promise<string> {
  const entry = join(import.meta.dir, "client/main.ts");
  if (existsSync(entry)) {
    try {
      const built = await Bun.build({
        entrypoints: [entry],
        target: "browser",
        minify: true,
      });
      if (built.success) return built.outputs[0]!.text();
    } catch {
      // A compiled skelpy has no bundler. The release embeds the client instead.
    }
  }
  if (browserRuntime) return browserRuntime;
  return embeddedRuntime();
}

export type StyleSheet = { href: string; file: string };

export function styleSheets(dir: string): StyleSheet[] {
  const out: StyleSheet[] = [];
  const app = join(dir, "app.css");
  if (existsSync(app)) out.push({ href: "/app.css", file: app });
  const lockPath = join(dir, "sky.lock.json");
  if (!existsSync(lockPath)) return out;
  const lock = JSON.parse(readFileSync(lockPath, "utf8")) as { packages?: Record<string, unknown> };
  for (const name of Object.keys(lock.packages ?? {})) {
    if (!/^[a-z0-9][a-z0-9.-]*$/.test(name)) continue;
    const manifestPath = join(dir, "packages", name, "sky.json");
    if (!existsSync(manifestPath)) continue;
    const manifest = JSON.parse(readFileSync(manifestPath, "utf8")) as { style?: unknown };
    const style = manifest.style;
    if (typeof style !== "string" || style !== basename(style) || !style.endsWith(".css")) continue;
    const file = join(dir, "packages", name, style);
    if (!existsSync(file)) continue;
    out.push({ href: `/styles/${encodeURIComponent(name)}`, file });
  }
  return out;
}

export function pageHtml(sheets: StyleSheet[] = []): string {
  const links = sheets.map((sheet) => `<link rel="stylesheet" href="${sheet.href}">`).join("");
  return `<!doctype html><meta charset="utf-8"><title>skelpy</title>
<style>
@layer skelpy {
  body { font: 16px/1.4 system-ui, sans-serif; margin: 2rem; color: var(--ink, inherit); background: var(--paper, transparent); }
  #app, #app * { box-sizing: border-box; }
  p, button, input { margin: 0; }
  .column, .row, .scroll { display: flex; flex-wrap: wrap; width: 100%; gap: var(--gap, 0px); }
  .column { flex-direction: column; align-items: stretch; }
  .row { align-items: center; }
  .scroll { overflow: auto; max-height: 70vh; touch-action: pan-y; }
  button, input { font: inherit; }
  button { cursor: pointer; text-align: center; border: var(--line, revert-layer); }
  input { width: 100%; }
  table { border-collapse: separate; border-spacing: 0 8px; width: 100%; }
  .layer { position: fixed; inset: 10vh 10vw auto; background: var(--paper, #fff); border: 1px solid #ccc; padding: 1rem; z-index: 2; }
  .hint { color: #a33; }
  #note { color: #666; }
  #app [style*="--ink"] { color: var(--ink); }
  #app [style*="--paper"] { background: var(--paper); }
  #app [style*="--pad"] { padding: var(--pad); }
  #app [style*="--radius"] { border-radius: var(--radius); }
  #app [style*="--size"] { font-size: var(--size); }
  #app [style*="--cap"] { max-width: var(--cap); }
  #app [style*="--grow"] { flex-grow: var(--grow); }
  #app [style*="--line"] { border: var(--line); }
  @media (max-width: 640px) {
    .row { flex-direction: column; }
    tr, td { display: block; }
  }
}
</style>
${links}
<div id="app"></div><p id="note"></p>
<script src="/runtime.js"></script>`;
}

export type ServeOptions = {
  file?: string;
  slow?: boolean;
  at?: bigint | null;
  port?: number;
  embedded?: boolean;
};

export function serveProgram(source: string, opts: ServeOptions = {}) {
  const file = opts.file;
  const world = new World(resolveProgram(source, file ? dirname(resolve(file)) : process.cwd()));
  world.slow = opts.slow ?? false;
  world.at = opts.at ?? null;
  if (file && !opts.embedded) {
    const cut = attachLog(world, `${file}.log`);
    if (cut) console.warn(logCutLine(cut));
  }
  if (world.at !== null) world.folded(world.at);
  return listen(world, source, opts);
}

function embeddedRuntime(): string {
  const path = join(dirname(process.execPath), "runtime.js");
  if (!existsSync(path)) throw new Error(`missing runtime.js next to the server`);
  return readFileSync(path, "utf8");
}

function listen(world: World, source: string, opts: ServeOptions) {
  const sessions = new Map<object, string>();
  let n = 0;
  const runtime = opts.embedded ? embeddedRuntime() : "";
  const lanes = new Map<object, { chunks: Uint8Array[]; readyAt: number }>();

  const server = Bun.serve({
    port: opts.port ?? 4173,
    async fetch(req, srv) {
      const url = new URL(req.url);
      if (url.pathname === "/live") {
        const origin = req.headers.get("origin");
        const host = req.headers.get("host");
        if (!origin || !host || new URL(origin).host !== host) return new Response("origin", { status: 403 });
        const token = cookieToken(req);
        if (!world.admit(req.headers.get("x-forwarded-for") ?? "local", token.value)) return new Response("quota", { status: 429 });
        if (srv.upgrade(req, { data: { token: token.value } })) return undefined;
        return new Response("upgrade failed", { status: 400 });
      }
      if (url.pathname === "/runtime.js") {
        const js = opts.embedded ? runtime : await bundleRuntime();
        return new Response(js, { headers: { "content-type": "text/javascript", "cache-control": "no-store" } });
      }
      const sheets = opts.file ? styleSheets(dirname(resolve(opts.file))) : [];
      const sheet = sheets.find((item) => item.href === url.pathname);
      if (sheet) {
        return new Response(readFileSync(sheet.file), { headers: { "content-type": "text/css", "cache-control": "no-store" } });
      }
      if (url.pathname.startsWith("/screens/")) {
        const name = decodeURIComponent(url.pathname.slice("/screens/".length).replace(/\.bin$/, ""));
        return new Response(encode(world.screenPayload(name)), { headers: { "content-type": "application/octet-stream" } });
      }
      const token = cookieToken(req);
      const headers: Record<string, string> = { "content-type": "text/html", "cache-control": "no-store" };
      if (token.fresh) headers["set-cookie"] = token.header;
      return new Response(pageHtml(sheets), { headers });
    },
    websocket: {
      open(ws) {
        const name = `window-${++n}`;
        sessions.set(ws, name);
        const token = (ws.data as { token?: string } | undefined)?.token;
        if (token) world.bind(name, token);
      },
      close(ws) {
        const name = sessions.get(ws);
        if (name) world.close(name);
        sessions.delete(ws);
        lanes.delete(ws);
        broadcast(true);
      },
      message(ws, data) {
        const name = sessions.get(ws);
        if (!name || typeof data === "string") return;
        const msg = decode(new Uint8Array(data));
        if (msg.t !== "rec") return;
        const kind = text(msg, "k");
        if (!world.tokens.has(name)) world.bind(name, newToken());
        if (kind === "hello") {
          const cursor = int(msg, "seq");
          const base = bool(msg, "base");
          world.arrive(name, cursor);
          send(ws, base && cursor > 0n ? world.reconnect(name, cursor) : world.snapshot(name, true));
          world.markCaughtUp(name);
          flushTells(ws);
          return;
        }
        if (kind === "suspend") {
          world.suspend(name);
          broadcast(false, world.screenName(name));
          return;
        }
        if (kind === "resume") {
          send(ws, world.resume(name));
          broadcast(false, world.screenName(name));
          return;
        }
        if (kind === "go") {
          const args = list(msg, "args");
          const moved = world.go(name, text(msg, "name"), args);
          send(ws, world.snapshot(name, moved));
          return;
        }
        if (kind === "back") {
          world.back(name);
          send(ws, world.snapshot(name, true));
          return;
        }
        if (kind === "scroll") {
          world.setScroll(name, text(msg, "flow"), Number(int(msg, "offset")));
          send(ws, world.snapshot(name, false));
          return;
        }
        if (kind === "call") {
          const effect = text(msg, "name");
          const args = list(msg, "args");
          const id = text(msg, "id") || undefined;
          const fieldName = text(msg, "field");
          const gen = int(msg, "gen");
          const live = fieldName ? { field: fieldName, gen } : undefined;
          const screenBefore = world.sessions.get(name)?.screen;
          void (async () => {
            if (live) world.noteLive(name, fieldName, gen);
            const before = world.log.length;
            const outcome = world.call(effect, name, args, undefined, id, undefined, live, live ? { park: true } : { keep: true });
            if (world.afterCommit) await world.afterCommit();
            const finish = (done: typeof outcome) => {
              if (world.log.length !== before) broadcast(false);
              if (world.sessions.get(name)?.screen !== screenBefore) send(ws, world.snapshot(name, true));
              const failure = done.ok ? "" : (done.failure ?? done.reject ?? "");
              send(ws, rec({
                k: vtext(done.ok ? "ok" : "fail"),
                id: vtext(id ?? ""),
                failure: vtext(failure),
              }));
              flushTells(ws);
            };
            if (outcome.parked && live) {
              await new Promise((resolve) => setTimeout(resolve, world.slow ? 350 : 40));
              finish(world.finishFlight(name, fieldName));
              return;
            }
            if (outcome.waiting) {
              finish(await world.takeWait());
              return;
            }
            finish(outcome);
            if (outcome.ok && !live) {
              setTimeout(() => {
                const before = world.log.length;
                world.unlock();
                if (world.log.length === before) return;
                void world.afterCommit?.().then(() => broadcast(false));
              }, 0);
            }
          })();
          return;
        }
        if (kind === "assign") {
          const fieldName = text(msg, "name");
          const gen = int(msg, "gen");
          if (gen > 0n) world.noteLive(name, fieldName, gen);
          world.setLocal(name, fieldName, fieldValue(msg, "value") ?? { t: "bool", v: false });
          if (world.hasPresence(name, fieldName)) broadcast(false, world.screenName(name));
          else send(ws, world.snapshot(name, false));
        }
      },
    },
  });

  console.log(`skelpy dev${opts.file ? ` ${opts.file}` : ""}${world.slow ? " --slow" : ""}${world.at !== null ? " --at" : ""} on http://localhost:${server.port}`);

  if (world.slow) {
    setInterval(() => {
      const now = Date.now();
      for (const [ws, lane] of lanes) {
        if (now < lane.readyAt) continue;
        let budget = BAND_BYTES;
        const socket = ws as { send(data: Uint8Array): void };
        while (lane.chunks.length && lane.chunks[0]!.length <= budget) {
          const chunk = lane.chunks.shift()!;
          budget -= chunk.length;
          socket.send(chunk);
        }
        if (lane.chunks.length && budget === BAND_BYTES) socket.send(lane.chunks.shift()!);
      }
    }, TICK_MS);
  }

  if (opts.file && !opts.embedded) {
    let reloadTimer: ReturnType<typeof setTimeout> | undefined;
    watch(opts.file, () => {
      clearTimeout(reloadTimer);
      reloadTimer = setTimeout(() => {
        try {
          world.reload(resolveProgram(readFileSync(opts.file!, "utf8"), dirname(resolve(opts.file!))));
          broadcast(true);
          console.log(`reloaded ${opts.file}`);
        } catch (err) {
          console.error(err instanceof Error ? err.message : String(err));
        }
      }, 100);
    });
  }
  void source;
  return server;

  function broadcast(full: boolean, onlyScreen?: string) {
    world.fanout(() => {
      for (const [client, who] of sessions) {
        if (!world.isAwake(who)) continue;
        if (onlyScreen && world.screenName(who) !== onlyScreen) continue;
        send(client as { send(data: Uint8Array): void }, world.snapshot(who, full));
      }
    });
  }

  function flushTells(ws: { send(data: Uint8Array): void }) {
    while (world.tells.length) {
      const tell = world.tells.shift()!;
      send(ws, rec({ k: vtext("tell"), op: vtext(tell.op), arg: vtext(tell.arg), args: { t: "list", xs: tell.args } }));
    }
  }

  function send(ws: { send(data: Uint8Array): void }, value: Value) {
    const bytes = encode(world.slow ? thin(world, value) : value);
    if (!world.slow) {
      ws.send(bytes);
      return;
    }
    const lane = lanes.get(ws) ?? { chunks: [], readyAt: Date.now() + LATENCY_MS };
    lane.chunks.push(bytes);
    lanes.set(ws, lane);
  }
}

function thin(world: World, value: Value): Value {
  if (encode(value).length <= BAND_BYTES || value.t !== "rec") return value;
  const names = new Set<string>();
  for (const screen of world.prog.screens.values()) {
    for (const item of screen.presence) if (item.k === "presence") names.add(item.name);
  }
  const changed = value.f.find((pair) => pair[0] === "changed")?.[1];
  if (changed?.t !== "rec") return value;
  const kept = changed.f.filter(([key]) => !names.has(key));
  if (kept.length === changed.f.length) return value;
  return {
    ...value,
    f: value.f.map((pair) => (pair[0] === "changed" ? ["changed", { ...changed, f: kept }] : pair)),
  };
}

function cookieToken(req: Request): { value: string; fresh: boolean; header: string } {
  const jar = req.headers.get("cookie") ?? "";
  const found = jar.split(";").map((part) => part.trim()).find((part) => part.startsWith("skelpy="));
  if (found) return { value: decodeURIComponent(found.slice("skelpy=".length)), fresh: false, header: "" };
  const value = newToken();
  return { value, fresh: true, header: sessionCookie(value) };
}

function newToken(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function rec(fields: Record<string, Value>): Value {
  return { t: "rec", f: Object.entries(fields).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)) };
}

function text(v: Value, name: string): string {
  const found = field(v, name);
  return found?.t === "text" ? found.s : "";
}

function int(v: Value, name: string): bigint {
  const found = field(v, name);
  return found?.t === "int" ? found.n : 0n;
}

function bool(v: Value, name: string): boolean {
  const found = field(v, name);
  return found?.t === "bool" && found.v;
}

function list(v: Value, name: string): Value[] {
  const found = field(v, name);
  return found?.t === "list" ? found.xs : [];
}

function fieldValue(v: Value, name: string): Value | undefined {
  return field(v, name);
}
