// Starts a built stock server alone in a folder, buys once through a socket as a window does, stops it, starts it
// again, and checks that the stock is still one less: a built server keeps its log beside itself.
//
//   bun scripts/keeps.ts release/stock-linux-x64
import { copyFileSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "fs";
import { tmpdir } from "os";
import { basename, join } from "path";
import { decode, encode } from "../src/value/codec.ts";
import { field, rec, vint, vtext, type Value } from "../src/value/value.ts";

const binary = process.argv[2];
if (!binary) throw new Error("usage: bun scripts/keeps.ts <built server>");
const dir = mkdtempSync(join(tmpdir(), "skelpy-keeps-"));
const server = join(dir, basename(binary));
copyFileSync(binary, server);

const freePort = () => {
  const probe = Bun.serve({ port: 0, fetch: () => new Response("") });
  const port = probe.port;
  probe.stop(true);
  return port;
};

async function run<T>(use: (port: number) => Promise<T>): Promise<T> {
  const port = freePort();
  const proc = Bun.spawn([server], { cwd: dir, env: { ...process.env, PORT: String(port) }, stdout: "pipe", stderr: "pipe" });
  try {
    for (let i = 0; i < 50; i++) {
      if (await fetch(`http://localhost:${port}/`).then((res) => res.ok, () => false)) break;
      await Bun.sleep(200);
    }
    return await use(port);
  } finally {
    proc.kill();
    await proc.exited;
  }
}

// The stock a window is shown, after it has bought when `buy` is set.
async function stock(port: number, buy: boolean): Promise<bigint> {
  const page = await fetch(`http://localhost:${port}/`);
  const cookie = page.headers.get("set-cookie")?.split(";")[0] ?? "";
  const socket = new WebSocket(`ws://localhost:${port}/live`, { headers: { origin: `http://localhost:${port}`, cookie } } as never);
  socket.binaryType = "arraybuffer";
  const frames: Value[] = [];
  let wake = () => {};
  socket.onmessage = (ev) => {
    frames.push(decode(new Uint8Array(ev.data as ArrayBuffer)));
    wake();
  };
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = reject;
  });
  const next = async (k: string) => {
    for (;;) {
      const found = frames.findIndex((frame) => field(frame, "k")?.t === "text" && (field(frame, "k") as { s: string }).s === k);
      if (found >= 0) return frames.splice(found, 1)[0]!;
      await new Promise<void>((resolve) => (wake = resolve));
    }
  };
  socket.send(encode(rec({ k: vtext("hello"), seq: vint(0), base: { t: "bool", v: false } })));
  const snap = await next("snap");
  let left = field(field(snap, "env")!, "stock") as { n: bigint };
  if (buy) {
    socket.send(encode(rec({ k: vtext("call"), id: vtext("keeps-1"), name: vtext("buy"), args: { t: "list", xs: [] }, field: vtext(""), gen: vint(0) })));
    const answer = await next("ok");
    if (!answer) throw new Error("buy was not answered");
    left = { n: left.n - 1n };
  }
  socket.close();
  return left.n;
}

try {
  const before = await run((port) => stock(port, true));
  const after = await run((port) => stock(port, false));
  if (after !== before) throw new Error(`the server kept ${after} after a restart, and ${before} was bought down to`);
  if (!readdirSync(dir).some((name) => name.endsWith(".sky.log"))) throw new Error("the server wrote no log beside itself");
  // A stopped server lets go of its lock. On Windows a process is stopped from outside without a signal it can
  // answer, so the lock stays, and it must be one that the next start sees is stale, as the restart above did.
  const lock = join(dir, "stock.sky.log.lock");
  if (existsSync(lock)) {
    const pid = (JSON.parse(readFileSync(lock, "utf8")) as { pid: number }).pid;
    let alive = true;
    try {
      process.kill(pid, 0);
    } catch {
      alive = false;
    }
    if (process.platform !== "win32" || alive) throw new Error("a stopped server left its lock");
  }
  console.log(`ok   a built server keeps its log: ${after} left after a restart`);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
