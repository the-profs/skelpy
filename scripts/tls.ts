// A program behind a proxy that speaks https, which is how it is served anywhere but on a laptop. The window opens `wss`
// on its own, the proxy carries the socket to the server, and the server reads the address of the caller from the proxy
// because it was told to trust it. It needs Playwright with a browser and openssl, and says so and exits with 0 without them.
import { spawnSync } from "child_process";
import { mkdtempSync, readFileSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import type { Page } from "playwright";
import { loadBrowser, reporter, startDev } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const certs = mkdtempSync(join(tmpdir(), "skelpy-tls-"));
const made = spawnSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", join(certs, "key.pem"), "-out", join(certs, "cert.pem"), "-days", "1", "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost"], { stdio: "ignore" });
if (made.status !== 0) {
  console.log("tls check skipped: openssl is not installed");
  rmSync(certs, { recursive: true, force: true });
  process.exit(0);
}

process.env.SKELPY_TRUST_PROXY = "1";
const dev = await startDev("examples/stock/stock.sky");
const upstream = new URL(dev.url);
const problems: string[] = [];
let forwarded = "";

type Relay = { peer: WebSocket; queue: (string | Uint8Array<ArrayBuffer>)[] };
const proxy = Bun.serve<{ headers: Record<string, string>; relay?: Relay }>({
  port: 0,
  tls: { key: readFileSync(join(certs, "key.pem")), cert: readFileSync(join(certs, "cert.pem")) },
  async fetch(req, srv) {
    const url = new URL(req.url);
    const headers: Record<string, string> = {
      host: req.headers.get("host") ?? "",
      origin: req.headers.get("origin") ?? "",
      cookie: req.headers.get("cookie") ?? "",
      "x-forwarded-for": "203.0.113.7",
    };
    if (url.pathname === "/live") {
      return srv.upgrade(req, { data: { headers } }) ? undefined : new Response("upgrade failed", { status: 400 });
    }
    const res = await fetch(`http://${upstream.host}${url.pathname}${url.search}`, { method: req.method, headers, body: req.body, redirect: "manual" });
    // Bun's fetch gives the body as it was before the server compressed it, so it is sent on as that.
    const back = new Headers(res.headers);
    back.delete("content-encoding");
    back.delete("content-length");
    return new Response(res.body, { status: res.status, headers: back });
  },
  websocket: {
    open(ws) {
      const peer = new WebSocket(`ws://${upstream.host}/live`, { headers: ws.data.headers } as never);
      peer.binaryType = "arraybuffer";
      const relay: Relay = { peer, queue: [] };
      ws.data.relay = relay;
      peer.onopen = () => {
        for (const item of relay.queue.splice(0)) peer.send(item);
      };
      peer.onmessage = (ev) => ws.send(ev.data as ArrayBuffer);
      peer.onclose = () => ws.close();
    },
    message(ws, data) {
      const relay = ws.data.relay!;
      const item = typeof data === "string" ? data : new Uint8Array(data);
      if (relay.peer.readyState === WebSocket.OPEN) relay.peer.send(item);
      else relay.queue.push(item);
    },
    close(ws) {
      ws.data.relay?.peer.close();
    },
  },
});

try {
  const browser = await engine.launch();
  const watch = (page: Page) => {
    page.on("pageerror", (err) => problems.push(err.message));
    page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
    page.on("websocket", (socket) => (forwarded = socket.url()));
  };
  const page = await (await browser.newContext({ ignoreHTTPSErrors: true })).newPage();
  watch(page);
  await page.goto(`https://localhost:${proxy.port}/`);
  const left = (n: number) => page.getByText(`${n} left`).waitFor({ timeout: 4000 }).then(() => true, () => false);
  report.check("the page is served over https", page.url().startsWith("https://"));
  report.check("the window connects and shows the state", await left(5));
  report.check("the window opened wss", forwarded.startsWith("wss://"));
  await page.getByRole("button", { name: "buy" }).click();
  report.check("a click goes through the proxy and comes back", await left(4));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  proxy.stop(true);
  dev.stop();
  rmSync(certs, { recursive: true, force: true });
}
process.exit(report.failed ? 1 : 0);
