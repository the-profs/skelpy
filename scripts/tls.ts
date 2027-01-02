// A program behind a proxy that speaks https, which is how it is served anywhere but on a laptop. The window opens `wss`
// on its own, the proxy carries the socket to the server, and the server reads the address of the caller from the proxy
// because it was told to trust it. It needs Playwright with a browser and openssl, and says so and exits with 0 without them.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { request } from "node:http";
import { createServer } from "node:https";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "playwright";
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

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
const dev = await startServer("examples/stock/stock.sky");
const upstream = new URL(dev.url);
const problems: string[] = [];
let forwarded = "";

// The proxy carries each request and each socket as they are, bytes and all, and says who called: as a proxy in front of a
// server does.
const caller = "203.0.113.7";
const proxy = createServer({ key: readFileSync(join(certs, "key.pem")), cert: readFileSync(join(certs, "cert.pem")) }, (req, res) => {
  const ahead = request({ host: upstream.hostname, port: upstream.port, method: req.method, path: req.url, headers: { ...req.headers, "x-forwarded-for": caller } }, (back) => {
    res.writeHead(back.statusCode ?? 502, back.headers);
    back.pipe(res);
  });
  ahead.on("error", () => res.destroy());
  req.pipe(ahead);
});
proxy.on("upgrade", (req, socket, head) => {
  const ahead = connect(Number(upstream.port), upstream.hostname, () => {
    const headers = { ...req.headers, "x-forwarded-for": caller };
    const lines = Object.entries(headers).map(([name, value]) => `${name}: ${Array.isArray(value) ? value.join(", ") : value}`);
    ahead.write(`${req.method} ${req.url} HTTP/1.1\r\n${lines.join("\r\n")}\r\n\r\n`);
    if (head.length) ahead.write(head);
    ahead.pipe(socket);
    socket.pipe(ahead);
  });
  ahead.on("error", () => socket.destroy());
  socket.on("error", () => ahead.destroy());
});
await new Promise<void>((done) => proxy.listen(0, "127.0.0.1", done));
const port = (proxy.address() as { port: number }).port;

try {
  const browser = await engine.launch();
  const watch = (page: Page) => {
    page.on("pageerror", (err) => problems.push(err.message));
    page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
    page.on("websocket", (socket) => (forwarded = socket.url()));
  };
  const page = await (await browser.newContext({ ignoreHTTPSErrors: true })).newPage();
  watch(page);
  await page.goto(`https://localhost:${port}/`);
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
  proxy.closeAllConnections();
  proxy.close();
  dev.stop();
  rmSync(certs, { recursive: true, force: true });
}
process.exit(report.failed ? 1 : 0);
