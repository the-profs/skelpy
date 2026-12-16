import type { ServerWebSocket } from "bun";
import manifest from "../../package.json";
import { createHash } from "crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, watch, writeFileSync } from "fs";
import { basename, dirname, join, resolve } from "path";
import { announceLog, attachLog, copyLog, logCutLine, logHolder, readLogBytes } from "../log/disk.ts";
import { checkManifest, diskTree, programUnits, resolveProgram, type Tree } from "../package/package.ts";
import type { Program } from "../check/program.ts";
import { walkItem } from "../check/walk.ts";
import { readSource } from "../syntax/source.ts";
import { World, type GateAway } from "../runtime/world.ts";
import { encode, decode } from "../value/codec.ts";
import { field, NONE, rec, setField, vtext, type Value } from "../value/value.ts";
import { ROUTES } from "../wire/wire.ts";
import { browserRuntime } from "./browser-runtime.ts";
import { GATE_BYTES, newToken, tokenKey } from "../runtime/call/admit.ts";
import { resultText } from "./args.ts";
import { READS, readArgs, readName, readRunning, type Read } from "../tools/operate.ts";
import { ACCOUNT_BYTES, OPERATOR_BYTES, readBody, WINDOW_FRAME_BYTES } from "./body.ts";
import type { LiveCall, Outcome } from "../runtime/call/outcome.ts";
import { CLUSTER_BYTES, clusterOf, clusterRoute, devicesElsewhere, forwardCall, forwardGate, joinAt, misplaced, placedOf, resolveAccount, signOutEverywhere, startSender, type Cluster } from "./cluster.ts";

const LATENCY_MS = 300;
const BAND_BYTES = 256;
const TICK_MS = 250;

export const slowLink = { latencyMs: LATENCY_MS, bandBytes: BAND_BYTES, tickMs: TICK_MS };

// `Secure` keeps the cookie off a connection that is not encrypted. A browser on the same machine is the one
// place that is allowed without it, and WebKit does not take a `Secure` cookie from `http://localhost`, so on
// a loopback name the cookie goes without it and every request would be a stranger.
export function sessionCookie(value: string, secure = true): string {
  return `skelpy=${encodeURIComponent(value)}; HttpOnly;${secure ? " Secure;" : ""} SameSite=Lax; Path=/`;
}

// A cookie is Secure when the request came over https: to this server, or to a proxy that it trusts and that says so
// in `x-forwarded-proto`. A browser does not send a Secure cookie back over plain http, so one set on a plain
// connection would make every request a stranger's.
export function secureRequest(req: Request, trustProxy: boolean): boolean {
  if (new URL(req.url).protocol === "https:") return true;
  return trustProxy && req.headers.get("x-forwarded-proto")?.split(",").at(-1)?.trim().toLowerCase() === "https";
}

export function loopback(host: string | null): boolean {
  const name = (host ?? "").replace(/:\d+$/, "").replace(/^\[|\]$/g, "");
  return name === "localhost" || name === "127.0.0.1" || name === "::1" || name.endsWith(".localhost");
}

export function writeScreens(dir: string, world: World) {
  mkdirSync(dir, { recursive: true });
  for (const name of world.prog.screens.keys()) {
    writeFileSync(resolve(dir, `${name}.bin`), encode(world.screenPayload(name)));
  }
}

export async function bundleRuntime(): Promise<string> {
  const entry = join(import.meta.dir, "../client/main.ts");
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
  const carried = browserRuntime();
  if (carried) return carried;
  return embeddedRuntime();
}

function stampOf(value: Value | undefined): { key: string; nonce: string; time: bigint; signature: string } | null {
  if (value?.t !== "rec") return null;
  const text = (name: string) => {
    const found = field(value, name);
    return found?.t === "text" ? found.s : "";
  };
  const time = field(value, "time");
  if (time?.t !== "int" || !text("key") || !text("nonce") || !text("signature")) return null;
  return { key: text("key"), nonce: text("nonce"), time: time.n, signature: text("signature") };
}

export type StyleSheet = { href: string; text: string };

// What each kind of file a view imports is served as.
const ASSET_TYPES: Record<string, string> = {
  ".css": "text/css; charset=utf-8", ".svg": "image/svg+xml", ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg",
  ".gif": "image/gif", ".webp": "image/webp", ".avif": "image/avif", ".ico": "image/x-icon", ".pdf": "application/pdf",
  ".woff2": "font/woff2", ".woff": "font/woff", ".ttf": "font/ttf", ".otf": "font/otf", ".txt": "text/plain; charset=utf-8",
  ".json": "application/json", ".mp4": "video/mp4", ".webm": "video/webm", ".mp3": "audio/mpeg",
};

// A file of a view is kept by the browser as long as its address, which changes with its bytes. Opened on its own,
// as a picture of SVG may be, it runs nothing: it is a file of the page, and not a page.
// A page of the server, the program's or `/account`: never kept by a cache, never drawn inside another site's frame,
// where a click meant for that site could press a button of this one, and never read as another kind.
const PAGE_HEADERS: Readonly<Record<string, string>> = {
  "content-type": "text/html; charset=utf-8",
  "cache-control": "no-store",
  "content-security-policy": "frame-ancestors 'none'",
  "x-frame-options": "DENY",
  "x-content-type-options": "nosniff",
  "referrer-policy": "same-origin",
};

function assetHeaders(path: string): Record<string, string> {
  return {
    "content-type": ASSET_TYPES[path.slice(path.lastIndexOf(".")).toLowerCase()] ?? "application/octet-stream",
    "cache-control": "public, max-age=31536000, immutable",
    "x-content-type-options": "nosniff",
    "content-security-policy": "default-src 'none'; style-src 'unsafe-inline'; sandbox",
  };
}

// The program's `app.css`, and the style of each package it `use`s, from the files that its hash was checked on.
// The program's own stylesheet, and the style of each package it uses, from what was checked against the lock.
export function styleSheets(tree: Tree, prog: Program): StyleSheet[] {
  const out: StyleSheet[] = [];
  const app = tree.read("app.css");
  if (app !== null) out.push({ href: ROUTES.sheet, text: app });
  for (const [name, text] of prog.styles) out.push({ href: `${ROUTES.styles}/${encodeURIComponent(name)}`, text });
  return out;
}

// The page every window opens: the stylesheets, the program's own and its packages' and then its views', in that
// order, and the fonts its views name, loaded before the text so it does not change its face as the page opens.
export function pageHtml(sheets: StyleSheet[] = [], views: { sheets: string[]; fonts: string[] } = { sheets: [], fonts: [] }): string {
  const fonts = views.fonts.map((href) => `<link rel="preload" href="${href}" as="font" type="${ASSET_TYPES[href.slice(href.lastIndexOf("."))] ?? "font/woff2"}" crossorigin>`).join("");
  const links = [...sheets.map((sheet) => sheet.href), ...views.sheets].map((href) => `<link rel="stylesheet" href="${href}">`).join("");
  return `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>skelpy</title>${fonts}
<style>
@layer skelpy {
  #note { color: #666; }
  body:not(.slow) #note { display: none; }
}
</style>
${links}
<div id="app"></div><p id="note"></p>
<script src="${ROUTES.runtime}"></script>`;
}

// What `/account` shows, for the person who is on this device: a code that makes another device the same person,
// a place to type such a code, and the person's devices, each signed out on its own or all the others at once. It
// is the server's, not the program's.
export function accountPage(): string {
  return `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>This device</title>
<style>
  body { font: 16px/1.5 system-ui, sans-serif; margin: 2rem auto; max-width: 32rem; padding: 0 1rem; color: CanvasText; background: Canvas; }
  h1 { font-size: 1.3rem; } h2 { font-size: 1rem; margin-top: 2rem; }
  button, input { font: inherit; padding: 0.4rem 0.7rem; }
  input { text-transform: uppercase; letter-spacing: 0.1em; width: 14ch; }
  #code { font: 1.6rem/1.2 ui-monospace, monospace; letter-spacing: 0.15em; margin: 0.6rem 0; }
  [role="status"] { min-height: 1.5em; }
</style>
<h1>This device</h1>
<p>You are the same person on every device that has the same code. A code works once, for five minutes.</p>
<h2>Use this person on another device</h2>
<button id="link">Show a code</button>
<p id="code" aria-live="polite"></p>
<h2>Be a person you already are</h2>
<form id="join"><label for="typed">Code from the other device</label><br><input id="typed" autocomplete="off" autocapitalize="characters" spellcheck="false" maxlength="14"> <button>Use it</button></form>
<h2>Your devices</h2>
<p>Each device that is you, with when this server last saw it. Sign out one you do not know, or lost.</p>
<ul id="devices"></ul>
<button id="others">Sign out the other devices</button>
<p role="status" id="note"></p>
<p><a href="/">Back</a></p>
<script>
const note = (text) => (document.getElementById("note").textContent = text);
const post = (path, body) => fetch(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body ?? {}) });
document.getElementById("link").onclick = async () => {
  const res = await post("${ROUTES.account}/link");
  if (res.status === 409) return note("Open the app on this device first, then come back.");
  const { code, minutes } = await res.json();
  document.getElementById("code").textContent = code;
  note("Type it on the other device within " + minutes + " minutes.");
};
document.getElementById("join").onsubmit = async (ev) => {
  ev.preventDefault();
  const res = await post("${ROUTES.account}/join", { code: document.getElementById("typed").value });
  if (res.status === 429) return note("Too many tries. Wait a few minutes.");
  if (!res.ok) return note("That code is not valid. It may have been used, or it ran out.");
  location.href = "/";
};
const when = (ms) => (ms === null ? "not seen since the server started" : "seen " + new Date(ms).toLocaleString());
const list = async () => {
  const { devices } = await (await post("${ROUTES.account}/devices")).json();
  const ul = document.getElementById("devices");
  ul.replaceChildren(...devices.map((d) => {
    const li = document.createElement("li");
    li.append((d.current ? "This device" : "Device " + d.device.slice(0, 4).toUpperCase() + "-" + d.device.slice(4, 8).toUpperCase()) + ", " + when(d.seen) + " ");
    if (!d.current) {
      const out = document.createElement("button");
      out.textContent = "Sign out";
      out.onclick = async () => {
        const { gone } = await (await post("${ROUTES.account}/others", { device: d.device })).json();
        note(gone === 1 ? "That device was signed out." : "That device was signed out already.");
        list();
      };
      li.append(out);
    }
    return li;
  }));
};
list();
document.getElementById("others").onclick = async () => {
  const { gone } = await (await post("${ROUTES.account}/others")).json();
  note(gone === 0 ? "There were no other devices." : gone === 1 ? "One other device was signed out." : gone + " other devices were signed out.");
  list();
};
</script>`;
}

export type ServeOptions = {
  file?: string;
  // The cluster this server is a node of; read from the environment when it is not given, none when null.
  cluster?: Cluster | null;
  // The files of the program, when they are not the folder of `file`: what a built server carries.
  tree?: Tree;
  // Where the log is. `dev` keeps it beside the file; a built server says where.
  log?: string;
  // The operator's keys, `{ "keys": [{ "id", "secret", "active" }] }`, for `skelpy call --remote`. Beside the
  // program for `dev`, beside the log for a built server. They are never in the program a server carries.
  operatorKeys?: string;
  slow?: boolean;
  at?: bigint | null;
  port?: number;
  // The address to listen on: `127.0.0.1` for `dev`, every address when it is not given.
  hostname?: string;
  embedded?: boolean;
  // The name of the program's file among its files, so that no module imports it: `app.sky`.
  entry?: string;
  // The browser client, for a server that has no bundler. Without it an embedded server reads `runtime.js` beside itself.
  runtime?: string;
  // The address of a caller is the address of its socket. Behind a proxy that this server trusts, it is the last
  // address the proxy wrote into `x-forwarded-for`. Also set by `SKELPY_TRUST_PROXY=1`.
  trustProxy?: boolean;
  // What a server does once a new version took its log over; it ends the process when not given.
  replaced?: () => void;
};

// A page may ask only for what its own site serves, so a request that names another origin, or none, is refused.
// An origin that is not a URL is another origin.
export function sameOrigin(origin: string | null, host: string | null): boolean {
  if (!origin || !host) return false;
  try {
    return new URL(origin).host === host;
  } catch {
    return false;
  }
}

// The address that quotas and the limit on wrong codes are kept for. A header that anyone can send says
// nothing about who sent it, so it is read only when a proxy that the operator trusts has written it.
export function addressOf(req: Request, peer: string | null, trustProxy: boolean): string {
  if (trustProxy) {
    const forwarded = req.headers.get("x-forwarded-for")?.split(",").at(-1)?.trim();
    if (forwarded) return forwarded;
  }
  return peer ?? "local";
}

function decoded(text: string): string | null {
  try {
    return decodeURIComponent(text);
  } catch {
    return null;
  }
}

// Whether a screen shows anything of who else is there, found once for each screen of a program.
const presenceShown = new WeakMap<object, boolean>();

export function serveProgram(source: string, opts: ServeOptions = {}) {
  const ready = prepare(source, opts);
  attach(ready);
  return start(ready);
}

// A new version that takes the place of the server that holds the log (docs/design/updates.md): checked against the
// log as it is, given the log by the old one once that one has answered what it was asked, and on the same port. A
// version that would lose something of the log stops before the old one knows of it, and one that cannot open the
// log gives it back, so the old one goes on. With no server holding the log, it starts as any server does.
export async function takeOver(source: string, opts: ServeOptions = {}): Promise<ReturnType<typeof serveProgram>> {
  const ready = prepare(source, opts);
  const holder = ready.logPath ? logHolder(ready.logPath) : null;
  if (!holder || !ready.logPath) {
    attach(ready);
    return start(ready);
  }
  const logPath = ready.logPath;
  if (ready.cluster) throw new Error("a node of a cluster does not take over another's log yet: its nodes are updated one by one, stopped and started");
  if (!holder.control || !holder.token || !holder.port) throw new Error(`${logPath} is held by process ${holder.pid}, which was started by a version of skelpy that does not hand its log over: stop it, and start this one`);
  if ((opts.port ?? 4173) !== holder.port) throw new Error(`the server that holds ${logPath} listens on port ${holder.port}: take over on that port`);
  // What the log holds that this version would lose, said before anything is asked of the old one.
  World.reading(ready.prog, readLogBytes(logPath));
  const ask = async (step: "let-go" | "resume" | "done") => {
    let res: Response;
    try {
      res = await fetch(`http://127.0.0.1:${holder.control}/${step}`, { method: "POST", headers: { "x-skelpy-operator": holder.token! }, signal: AbortSignal.timeout(HAND_OVER_MS) });
    } catch {
      throw new Error(`process ${holder.pid}, which holds ${logPath}, did not answer`);
    }
    if (!res.ok) throw new Error(`process ${holder.pid}, which holds ${logPath}, did not ${step === "let-go" ? "let go of it" : step}: ${await res.text()}`);
  };
  await ask("let-go");
  try {
    attach(ready);
  } catch (err) {
    await ask("resume");
    throw err;
  }
  await ask("done");
  return start(ready);
}

// How long a server that hands its log over waits for its calls to end, and the new one for its answer.
const HAND_OVER_MS = 30_000;

type Ready = { world: World; prog: Program; source: string; opts: ServeOptions; tree: Tree; cluster: Cluster | null; logPath?: string; initial: Map<string, Value> };

// A program made ready to serve: compiled, its world made, and what it reads beside it; its log not opened yet.
function prepare(source: string, opts: ServeOptions): Ready {
  const file = opts.file;
  const tree = opts.tree ?? diskTree(file ? dirname(resolve(file)) : process.cwd());
  const entry = opts.entry ?? (file ? basename(file) : "");
  const prog = resolveProgram(source, tree, entry);
  const cluster = opts.cluster !== undefined ? opts.cluster : clusterOf(process.env);
  const world = new World(prog, undefined, cluster ? { node: placedOf(prog, cluster) } : {});
  // What the program starts with, to tell a value this node holds from one another node holds.
  const initial = new Map([...prog.shared.keys()].map((name) => [name, world.read(name)!] as const));
  world.slow = opts.slow ?? false;
  // A built server is embedded, and says no cause: what a patch says of who called is for the one who writes.
  world.causes = !opts.embedded;
  world.audits = !opts.embedded;
  world.at = opts.at ?? null;
  const logPath = opts.log ?? (file && !opts.embedded ? `${file}.log` : undefined);
  // A path of the program's data, an SQLite file, is read beside its log: beside the program in `dev`, and beside
  // a built server.
  world.dataDir = logPath ? dirname(resolve(logPath)) : file ? dirname(resolve(file)) : process.cwd();
  const keysPath = opts.operatorKeys ?? (file ? join(dirname(resolve(file)), "sky.operator.json") : logPath ? join(dirname(logPath), "sky.operator.json") : undefined);
  if (keysPath && existsSync(keysPath)) world.operatorKeys = (JSON.parse(readFileSync(keysPath, "utf8")) as { keys?: typeof world.operatorKeys }).keys ?? [];
  return { world, prog, source, opts, tree, cluster, ...(logPath ? { logPath } : {}), initial };
}

// The log opened, and a node's rows checked against the list of nodes.
function attach({ world, logPath, initial }: Ready) {
  if (logPath) {
    const cut = attachLog(world, logPath);
    if (cut) console.warn(logCutLine(cut));
  }
  const away = misplaced(world, initial);
  if (away) {
    world.closeLog?.();
    throw new Error(`${away}: a node does not move rows, so give it the list of nodes the log was written with`);
  }
}

function start({ world, source, opts, tree, cluster, logPath }: Ready) {
  if (world.at !== null) world.folded(world.at);
  // A world that is looked at as it was at an instant is not running, so its clock does not start.
  else world.startClock(() => BigInt(Date.now()));
  const server = listen(world, source, { ...opts, tree, cluster }, logPath);
  // A node hands its messages to the nodes of their effects' domains.
  const sender = cluster && world.at === null ? startSender(world, cluster) : null;
  // A server that stops lets go of its log, so the next one may open it.
  const stop = server.stop.bind(server);
  server.stop = ((closeActive?: boolean) => {
    sender?.stop();
    world.closeLog?.();
    void world.closeDatabases();
    return stop(closeActive);
  }) as typeof server.stop;
  return server;
}

function embeddedRuntime(): string {
  const path = join(dirname(process.execPath), "runtime.js");
  if (!existsSync(path)) throw new Error(`missing runtime.js next to the server`);
  return readFileSync(path, "utf8");
}

function listen(world: World, source: string, opts: ServeOptions, logPath?: string) {
  // The route by which `skelpy call`, `forget`, and `copy` act while this server holds the log. It answers on
  // loopback only, to a request that carries the token written in the log's lock, which only its user can read.
  const operatorToken = newToken();
  // Read when asked, so that `dev` serves a style as it is edited.
  const sheets = () => (opts.tree ? styleSheets(opts.tree, world.prog) : []);
  const trustProxy = opts.trustProxy ?? process.env.SKELPY_TRUST_PROXY === "1";
  // Whether a request came over https, and once, for a server reached by a name over plain http, a line that says
  // its cookie cannot be Secure there.
  let warnedPlain = false;
  const secureOf = (req: Request): boolean => {
    const secure = secureRequest(req, trustProxy);
    if (!secure && !warnedPlain && !loopback(req.headers.get("host"))) {
      warnedPlain = true;
      console.warn(`${req.headers.get("host")} is served over plain http, so its session cookie is not Secure. Serve it over https, or behind a proxy that does with SKELPY_TRUST_PROXY=1.`);
    }
    return secure;
  };
  const sessions = new Map<object, string>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let slowLane: ReturnType<typeof setInterval> | undefined;
  let n = 0;
  const runtime = opts.embedded ? (opts.runtime ?? embeddedRuntime()) : "";
  const lanes = new Map<object, { chunks: Uint8Array[]; readyAt: number }>();
  // The calls each window has sent to other nodes, the last of them, which the next one waits for.
  const forwarding = new Map<string, Promise<Outcome>>();

  // The log handed to a new version (docs/design/updates.md): while this server decides, what comes is held, and a
  // call already running ends first. `done` sends what was held to the new one; `resume` lets this one go on.
  let handing: { decided: Promise<"done" | "resume">; decide(how: "done" | "resume"): void; queued: [ServerWebSocket<{ token: string; address: string }>, Buffer | string][] } | null = null;
  let running = 0;

  // What a socket carries from its upgrade: the cookie's token and the address it came from.
  const server = Bun.serve<{ token: string; address: string }>({
    port: opts.port ?? 4173,
    // Each route reads its body by its own limit (`readBody`); this is the largest, a node's copy of its state.
    maxRequestBodySize: CLUSTER_BYTES,
    // `dev` answers this machine only, unless it is told an address; a built server is for a network.
    ...(opts.hostname ? { hostname: opts.hostname } : {}),
    async fetch(req, srv) {
      if (handing && (await handing.decided) === "done") return passOn(req);
      const url = new URL(req.url);
      // What another node of the cluster sends: a message, a copy of its state, or a call of a domain this one holds.
      // The windows here are told what it changed.
      if (opts.cluster && url.pathname.startsWith("/cluster/")) {
        return clusterRoute(world, opts.cluster, req, {
          told: () => void (world.afterCommit?.() ?? Promise.resolve()).then(() => broadcast(false)),
          signedOut: closeSignedOut,
        });
      }
      // A message of another system through a gate: signed with the gate's secret, run once for each key, and answered
      // so its sender knows whether to send it again: 200 when it ran, was taken before, or was refused for good;
      // 403 when it is not signed so; 400 when it does not say what to call; 503 when it may be sent again later.
      if (url.pathname.startsWith(`${ROUTES.gates}/`) && req.method === "POST") {
        const bytes = await readBody(req, GATE_BYTES);
        if (!bytes) return new Response("too large", { status: 413 });
        const gate = decoded(url.pathname.slice(ROUTES.gates.length + 1));
        const before = world.log.length;
        const delivered = await world.ended(world.deliver(gate ?? "", new TextDecoder().decode(bytes), req.headers.get("x-skelpy-signature") ?? ""));
        // On a node of a cluster, a message whose effect's domain another node holds is taken there, once for its key.
        const away = (delivered as { away?: GateAway }).away;
        const outcome = away && opts.cluster ? await forwardGate(world, opts.cluster, away) : delivered;
        if (world.log.length !== before) {
          await world.afterCommit?.();
          broadcast(false);
        }
        const status = outcome.ok || outcome.reject ? 200 : outcome.failure === "forbidden" ? 403 : outcome.failure === "unavailable" ? 400 : 503;
        const said = outcome as { duplicate?: boolean; why?: string };
        return Response.json(
          outcome.ok ? { ok: true, ...(said.duplicate ? { duplicate: true } : { result: resultText(outcome.result) }) } : { ok: false, ...(outcome.reject ? { reject: outcome.reject } : outcome.failure === "forbidden" ? {} : { failure: said.why ?? outcome.failure }) },
          { status, ...(status === 503 ? { headers: { "retry-after": "1" } } : {}) },
        );
      }
      if (url.pathname === ROUTES.live) {
        if (!sameOrigin(req.headers.get("origin"), req.headers.get("host"))) return new Response("origin", { status: 403 });
        const token = cookieToken(req, secureOf(req), () => world.freshToken());
        const address = addressOf(req, srv.requestIP(req)?.address ?? null, trustProxy);
        // On a node of a cluster, a device whose account another node holds is that node's person: asked now, and
        // when that node does not answer, the window waits and comes again.
        if (opts.cluster && !token.fresh && !(await resolveAccount(world, opts.cluster, token.value))) return new Response("the node of this account does not answer", { status: 503 });
        if (!world.admit(address, token.value)) return new Response("quota", { status: 429 });
        // A window whose first request is the socket keeps its identity from the answer to the upgrade.
        if (srv.upgrade(req, { data: { token: token.value, address }, ...(token.fresh ? { headers: { "set-cookie": token.header } } : {}) })) return undefined;
        world.leave(address, token.value);
        return new Response("upgrade failed", { status: 400 });
      }
      if (url.pathname === ROUTES.operator && req.method === "POST") {
        let asked: Value;
        const bytes = await readBody(req, OPERATOR_BYTES);
        if (!bytes) return new Response("too large", { status: 413 });
        try {
          asked = decode(bytes);
        } catch {
          return new Response("bad request", { status: 400 });
        }
        // A call signed with an operator key may come from anywhere; it is checked as it is run. Anything else
        // comes from this machine, with the token in the log's lock.
        const signed = stampOf(field(asked, "stamp"));
        const peer = srv.requestIP(req)?.address ?? "";
        const loopback = peer === "127.0.0.1" || peer === "::1" || peer === "::ffff:127.0.0.1";
        const local = !!logPath && loopback && req.headers.get("x-skelpy-operator") === operatorToken;
        if (!signed && !local) return new Response("forbidden", { status: 403 });
        // A read of an agent (tools/operate.ts): on this machine with the token, and from another with a stamp that
        // signs the read and its arguments, as a call's signs the effect.
        const read = asked.t === "rec" ? field(asked, "read") : undefined;
        if (read !== undefined) {
          const which = read.t === "text" && (READS as readonly string[]).includes(read.s) ? (read.s as Read) : null;
          const words = readArgs(asked);
          if (!which || !words) return Response.json({ ok: false, failure: "a read is one of " + READS.join(", ") + ", with texts for its arguments" }, { status: 400 });
          if (!local && !world.verifyStamp(readName(which), words.map(vtext), signed!)) return new Response("forbidden", { status: 403 });
          try {
            return Response.json({ ok: true, value: readRunning(world, which, words) });
          } catch (err) {
            return Response.json({ ok: false, failure: err instanceof Error ? err.message : String(err) }, { status: 400 });
          }
        }
        const op = asked.t === "rec" ? field(asked, "op") : undefined;
        // What is not a call of an effect, a copy of the log or a code for the operator's window, is asked only from
        // this machine, with the token in the log's lock. A stamp signs an effect and its arguments, and is checked
        // when the effect runs; it signs nothing else, so it opens nothing else.
        if (op !== undefined && !local) return new Response("forbidden", { status: 403 });
        if (op?.t === "text" && op.s === "operator-link") return Response.json({ ok: true, code: world.operatorCode(), minutes: 5 });
        if (op?.t === "text" && op.s === "operator-unlink") {
          const gone = opts.cluster ? await signOutEverywhere(world, opts.cluster, world.operatorId, undefined, undefined, closeSignedOut) : world.unlinkOperator();
          // A window that was the operator is closed now, and comes back as a stranger.
          closeSignedOut([]);
          await world.afterCommit?.();
          return Response.json({ ok: true, gone });
        }
        if (op?.t === "text" && op.s === "copy" && logPath) {
          const dest = field(asked, "dest");
          if (dest?.t !== "text") return new Response("bad request", { status: 400 });
          world.flush?.();
          await world.afterCommit?.();
          try {
            const copied = copyLog(logPath, dest.s);
            return Response.json({ ok: true, bytes: copied.bytes, path: copied.path });
          } catch (err) {
            return Response.json({ ok: false, failure: err instanceof Error ? err.message : String(err) });
          }
        }
        const effect = field(asked, "effect");
        const args = field(asked, "args");
        if (effect?.t !== "text" || args?.t !== "list") return new Response("bad request", { status: 400 });
        const before = world.log.length;
        // The organisation the call runs in, in a program with a tenant, which a stamp signs too.
        const place = field(asked, "in");
        // On a node of a cluster, a call of a domain another node holds runs there: sent on when it came from this
        // machine, and otherwise answered with the node, which a signed call is sent to.
        const node = opts.cluster ? world.inTenant(place?.t === "id" ? place : undefined, () => world.routeOf(effect.s, "operator", args.xs, world.operatorId)) : null;
        if (node && opts.cluster && !local) return Response.json({ ok: false, failure: `elsewhere: ${effect.s} runs on node ${node}` });
        const outcome = node && opts.cluster
          ? await forwardCall(world, opts.cluster, node, effect.s, world.operatorId, args.xs, undefined, place?.t === "id" ? place : null)
          : await world.ended(world.inTenant(place?.t === "id" ? place : undefined, () => world.call(effect.s, "operator", args.xs, world.operatorId, undefined, signed ?? undefined)));
        if (world.log.length !== before) {
          await world.afterCommit?.();
          broadcast(false);
        }
        // A forget says the services that have not yet deleted the person, which the server asks until they do.
        const erasing = outcome.ok && effect.s === "forget" && args.xs[0] ? world.erasing(args.xs[0]) : [];
        return Response.json({ ok: outcome.ok, failure: outcome.failure, reject: outcome.reject, ...(outcome.ok ? { result: resultText(outcome.result) } : {}), ...(erasing.length ? { erasing } : {}) });
      }
      if (url.pathname === ROUTES.account && req.method === "GET") {
        const token = cookieToken(req, secureOf(req), () => world.freshToken());
        const headers: Record<string, string> = { ...PAGE_HEADERS };
        if (token.fresh) headers["set-cookie"] = token.header;
        return new Response(accountPage(), { headers });
      }
      if (url.pathname.startsWith(`${ROUTES.account}/`) && req.method === "POST") {
        const host = req.headers.get("host");
        if (!sameOrigin(req.headers.get("origin"), host)) return new Response("origin", { status: 403 });
        const token = cookieToken(req, secureOf(req), () => world.freshToken());
        const address = addressOf(req, srv.requestIP(req)?.address ?? null, trustProxy);
        if (opts.cluster && !token.fresh && !(await resolveAccount(world, opts.cluster, token.value))) return new Response("the node of this account does not answer", { status: 503 });
        if (url.pathname === `${ROUTES.account}/link`) {
          const code = world.linkCode(token.value);
          return code ? Response.json({ code, minutes: 5 }) : new Response("open the app first", { status: 409 });
        }
        if (url.pathname === `${ROUTES.account}/join`) {
          const body = await readJson(req) as { code?: unknown };
          const code = typeof body.code === "string" ? body.code : "";
          const joined = opts.cluster ? await joinAt(world, opts.cluster, code, address) : world.join(code, address);
          if (joined === "unreachable") return new Response("the node of this code does not answer", { status: 503 });
          if (joined === "busy") return new Response("wait", { status: 429 });
          if (!joined) return new Response("no such code", { status: 404 });
          return new Response("joined", { headers: { "set-cookie": sessionCookie(joined.token, secureOf(req)), "cache-control": "no-store" } });
        }
        if (url.pathname === `${ROUTES.account}/devices`) {
          const person = world.personOf(token.value);
          const others = opts.cluster && person ? await devicesElsewhere(world, opts.cluster, person) : [];
          return Response.json({ devices: world.devices(token.value, others) }, { headers: { "cache-control": "no-store" } });
        }
        if (url.pathname === `${ROUTES.account}/others`) {
          // One device the list names, or every other one.
          const body = await readJson(req) as { device?: unknown };
          const device = typeof body.device === "string" ? body.device : undefined;
          const person = world.personOf(token.value);
          const gone = opts.cluster && person ? await signOutEverywhere(world, opts.cluster, person, tokenKey(token.value), device, closeSignedOut) : world.signOutOthers(token.value, device);
          // A window of a device that was signed out is closed now, and comes back as a stranger.
          closeSignedOut([]);
          return Response.json({ gone });
        }
        return new Response("not found", { status: 404 });
      }
      // What is left is read, the page, its runtime, its look, and its files: a request that would change something
      // here is not one the server knows.
      if (req.method !== "GET" && req.method !== "HEAD") return new Response("not allowed", { status: 405, headers: { allow: "GET, HEAD" } });
      if (url.pathname === ROUTES.runtime) {
        const js = opts.embedded ? runtime : await bundleRuntime();
        return new Response(js, { headers: { "content-type": "text/javascript", "cache-control": "no-store" } });
      }
      // A file a view imports, at an address with the hash of its bytes: served while it still has them.
      if (url.pathname.startsWith(`${ROUTES.assets}/`)) {
        const path = world.prog.assets.get(url.pathname);
        const bytes = path !== undefined && opts.tree?.bytes ? opts.tree.bytes(path) : null;
        if (!bytes || !url.pathname.includes(`.${createHash("sha256").update(bytes).digest("hex").slice(0, 12)}.`)) return new Response("not found", { status: 404 });
        return new Response(bytes as Uint8Array<ArrayBuffer>, { headers: assetHeaders(url.pathname) });
      }
      const sheet = sheets().find((item) => item.href === url.pathname);
      if (sheet) {
        return new Response(sheet.text, { headers: { "content-type": "text/css", "cache-control": "no-store" } });
      }
      if (url.pathname.startsWith(`${ROUTES.screens}/`)) {
        const name = decoded(url.pathname.slice(ROUTES.screens.length + 1).replace(/\.bin$/, ""));
        if (name === null) return new Response("bad request", { status: 400 });
        if (!world.prog.screens.has(name)) return new Response("no such screen", { status: 404 });
        return new Response(encode(world.screenPayload(name)), { headers: { "content-type": "application/octet-stream" } });
      }
      const token = cookieToken(req, secureOf(req), () => world.freshToken());
      const headers: Record<string, string> = { ...PAGE_HEADERS };
      if (token.fresh) headers["set-cookie"] = token.header;
      return new Response(pageHtml(sheets(), world.prog), { headers });
    },
    websocket: {
      // A window sends calls, values it keeps, and where it is, each a few kilobytes at most: a frame larger is not
      // from a window of this program, and closes it before it is read.
      maxPayloadLength: WINDOW_FRAME_BYTES,
      open(ws) {
        const name = `window-${++n}`;
        sessions.set(ws, name);
        const token = (ws.data as { token?: string } | undefined)?.token;
        if (token) {
          world.bind(name, token);
          world.seen(token);
        }
      },
      close(ws) {
        const name = sessions.get(ws);
        const screen = name ? world.screenName(name) : "";
        const committed = name ? world.close(name) : false;
        const held = ws.data as { token?: string; address?: string } | undefined;
        if (held?.token !== undefined && held.address !== undefined) world.leave(held.address, held.token);
        sessions.delete(ws);
        lanes.delete(ws);
        // What its last call committed goes to the windows once it is on disk, and then the windows on its screen see
        // it go.
        const gone = () => {
          if (!name || !showsPresence(screen)) return;
          world.presenceMoved(name, screen);
          broadcast(false, screen);
        };
        if (!committed) return gone();
        void (world.afterCommit?.() ?? Promise.resolve()).then(() => {
          broadcast(false);
          gone();
        });
      },
      message(ws, data) {
        if (handing) {
          handing.queued.push([ws, data]);
          return;
        }
        receive(ws, data);
      },
    },
  });

  function receive(ws: ServerWebSocket<{ token: string; address: string }>, data: Buffer | string) {
    {
      {
        const name = sessions.get(ws);
        if (!name || typeof data === "string") return;
        let msg: Value;
        try {
          msg = decode(new Uint8Array(data));
        } catch {
          // A frame that is not a value is not from a window of this program.
          (ws as { close(code?: number): void }).close(1003);
          return;
        }
        if (msg.t !== "rec") return;
        const kind = text(msg, "k");
        if (!world.tokens.has(name)) world.bind(name, world.freshToken());
        if (kind === "hello") {
          // A page of another version, its runtime or its look, is loaded again by the window, which keeps what it
          // had set for the new page (docs/design/updates.md).
          const pageSaid = text(msg, "page");
          if (pageSaid && pageSaid !== pageVersion()) {
            send(ws, rec({ k: vtext("reload") }));
            return;
          }
          const cursor = int(msg, "seq");
          const base = bool(msg, "base");
          world.arrive(name, cursor);
          const languages = field(msg, "languages");
          if (languages?.t === "list") world.speaks(name, languages.xs.flatMap((one) => (one.t === "text" ? [one.s] : [])));
          // The address the window is at, as after a reload or a link: it opens there if it may, and at the first
          // screen if not, and then has nothing on screen to bring up to date.
          const path = field(msg, "path");
          const opened = path?.t === "text" ? world.visit(name, path.s, trailOf(msg)) : true;
          // What the window had set there, when it opens where it was: it connects again, and its inputs still hold it.
          // A value its screen does not keep, or not of its kind, is left out.
          const kept = field(msg, "kept");
          if (opened && kept?.t === "rec") for (const [local, value] of kept.f) if (!world.windowValueError(name, local, value)) world.setLocal(name, local, value);
          // A window drawn with another version of the program is sent its screen whole, with the new views; one of
          // this version is brought up to date with what changed since it was last sent.
          const drawn = text(msg, "drawn");
          const same = !drawn || drawn === programVersion(world);
          send(ws, base && cursor > 0n && opened && same ? world.reconnect(name, cursor) : versioned(navigated(world.snapshot(name, true), "replace")));
          world.markCaughtUp(name);
          flushTells();
          arrived(name);
          return;
        }
        if (kind === "suspend") {
          world.suspend(name);
          broadcast(false, world.screenName(name));
          return;
        }
        if (kind === "resume") {
          send(ws, world.resume(name));
          // A window that wakes is there again for the others on its screen.
          arrived(name);
          return;
        }
        if (kind === "go") {
          const args = list(msg, "args");
          const from = world.screenName(name);
          const place = world.placeOf(name);
          // The organisation a screen of one opens in, when the window's go names it; the server checks the window's
          // person belongs to it.
          const into = field(msg, "in");
          const moved = world.go(name, text(msg, "name"), args, true, into?.t === "id" ? into : undefined);
          send(ws, moved ? navigated(world.snapshot(name, true), "push") : world.snapshot(name, false));
          movedFrom(name, from, place);
          return;
        }
        if (kind === "visit") {
          // The browser's back or forward, to an address the window was at: checked as a link is.
          const from = world.screenName(name);
          const place = world.placeOf(name);
          const back = bool(msg, "back");
          const opened = world.visit(name, text(msg, "path"), trailOf(msg), back);
          // Refused, the window stays, and the browser is put back where it was: forward again after a back.
          send(ws, navigated(world.snapshot(name, true), opened ? "replace" : back ? "restore" : "replace"));
          movedFrom(name, from, place);
          return;
        }
        if (kind === "back") {
          const from = world.screenName(name);
          const place = world.placeOf(name);
          world.back(name);
          // A back that closed a layer leaves the window where it is; one to the screen before is the browser's too.
          send(ws, navigated(world.snapshot(name, true), world.placeOf(name) === place ? "replace" : "back"));
          movedFrom(name, from, place);
          return;
        }
        if (kind === "audit") {
          world.audit(world.screenName(name), list(msg, "lines").flatMap((line) => (line.t === "text" ? [line.s] : [])));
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
          const screenBefore = world.screenName(name);
          const placeBefore = world.placeOf(name);
          // A call running is counted, so a server that hands its log over lets it end first.
          running++;
          void (async () => {
            if (live) world.noteLive(name, fieldName, gen);
            const before = world.log.length;
            // On a node of a cluster, a call of a domain another node holds runs there, as this person.
            const node = opts.cluster ? world.routeOf(effect, name, args) : null;
            const outcome = node && opts.cluster
              ? await forwardInOrder(node, opts.cluster, effect, name, args, id, live)
              : world.call(effect, name, args, undefined, id, undefined, live, live ? { park: true } : { keep: true });
            // A call that waits behind another is the last waiter now, and is taken before anything else runs: while this
            // one's commit goes to disk, other windows' calls come, and wait too.
            const waited = outcome.ok === false && outcome.waiting && !outcome.until ? world.takeWait() : null;
            if (world.afterCommit) await world.afterCommit();
            const finish = (done: typeof outcome) => {
              if (world.log.length !== before) broadcast(false);
              if (world.placeOf(name) !== placeBefore) {
                send(ws, navigated(world.snapshot(name, true), "push"));
                movedFrom(name, screenBefore, placeBefore);
              }
              const failure = done.ok ? "" : (done.failure ?? done.reject ?? "");
              send(ws, rec({
                k: vtext(done.ok ? "ok" : "fail"),
                id: vtext(id ?? ""),
                failure: vtext(failure),
              }));
              flushTells();
            };
            if (outcome.parked && live) {
              await new Promise((resolve) => setTimeout(resolve, world.slow ? 350 : 40));
              finish(world.finishFlight(name, fieldName));
              return;
            }
            // A call that waits for a database ends later, and is answered then.
            if (outcome.ok === false && outcome.until) {
              const final = await outcome.until;
              if (world.afterCommit) await world.afterCommit();
              finish(final);
              return;
            }
            if (waited) {
              finish(await waited);
              return;
            }
            finish(outcome);
            if (outcome.ok && !live) {
              const kept = outcome.kept;
              setTimeout(() => {
                const before = world.log.length;
                world.unlock(kept);
                if (world.log.length === before) return;
                void world.afterCommit?.().then(() => broadcast(false));
              }, 0);
            }
          })().finally(() => running--);
          return;
        }
        if (kind === "assign") {
          const fieldName = text(msg, "name");
          const value = field(msg, "value") ?? NONE;
          const wrong = world.windowValueError(name, fieldName, value);
          if (wrong) {
            // A window of this program sets only what its screen keeps, so this one is not one of them.
            world.serverLog(`refused a window: ${wrong}`);
            (ws as { close(code?: number): void }).close(1003);
            return;
          }
          const gen = int(msg, "gen");
          if (gen > 0n) world.noteLive(name, fieldName, gen);
          world.setLocal(name, fieldName, value);
          if (world.hasPresence(name, fieldName)) broadcast(false, world.screenName(name));
          else send(ws, world.snapshot(name, false));
        }
      }
    }
  }

  const where = !opts.hostname || opts.hostname === "0.0.0.0" || opts.hostname === "::"
    ? `http://localhost:${server.port} and every address of this machine`
    : opts.hostname === "127.0.0.1" || opts.hostname === "localhost"
      ? `http://localhost:${server.port}, this machine only`
      : `http://${opts.hostname.includes(":") ? `[${opts.hostname}]` : opts.hostname}:${server.port}`;
  console.log(`skelpy dev${opts.file ? ` ${opts.file}` : ""}${world.slow ? " --slow" : ""}${world.at !== null ? " --at" : ""} on ${where}`);

  arm();
  // Work that ended on its own, a write to a database or a job of the clock that waited for one, may have committed:
  // its events go to disk, the windows are told, and the clock is set for what it scheduled.
  let woken = false;
  let wokenAt = world.seq;
  world.wake = () => {
    if (woken) return;
    woken = true;
    queueMicrotask(() => {
      woken = false;
      if (world.seq === wokenAt) return arm();
      wokenAt = world.seq;
      void (world.afterCommit?.() ?? Promise.resolve()).then(() => broadcast(false));
    });
  };
  // Where this server listens, for what it sends on to the new version: its own address, or this machine's when it
  // listens on every one.
  const port = portOf(server);
  const reachAt = !opts.hostname || opts.hostname === "0.0.0.0" || opts.hostname === "::" ? "127.0.0.1" : opts.hostname.includes(":") ? `[${opts.hostname}]` : opts.hostname;
  let passing = 0;
  // What a window was drawn with, which it says when it connects again: the version of the page, its runtime and its
  // look, and of the program's screens.
  let page: { prog: Program; version: string } | null = null;
  const pageVersion = () => {
    if (page?.prog !== world.prog) page = { prog: world.prog, version: digest(`${manifest.version}\0${opts.embedded ? runtime : ""}\0${pageHtml(sheets(), world.prog)}`) };
    return page.version;
  };
  const versioned = (snapshot: Value): Value => (snapshot.t === "rec" ? setField(setField(snapshot, "page", vtext(pageVersion())), "drawn", vtext(programVersion(world))) : snapshot);
  // The loopback port on which a new version asks this server for its log, with the token of the lock.
  const control = logPath && world.at === null
    ? Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: (req) => handOver(req) })
    : null;
  if (logPath) announceLog(logPath, portOf(server), operatorToken, control?.port);

  // The steps of handing the log over, each asked by the new version: `let-go`, once the calls running have ended and
  // the log is on disk, closes it; `resume` opens it again, when the new one could not, and this one goes on; `done`
  // stops listening, sends what was held to the new one, closes the windows so they connect to it, and ends.
  async function handOver(req: Request): Promise<Response> {
    if (req.method !== "POST" || req.headers.get("x-skelpy-operator") !== operatorToken) return new Response("forbidden", { status: 403 });
    const step = new URL(req.url).pathname.slice(1);
    if (step === "let-go") {
      if (handing) return new Response("already handing over", { status: 409 });
      let decide: (how: "done" | "resume") => void = () => {};
      const decided = new Promise<"done" | "resume">((resolve) => (decide = resolve));
      handing = { decided, decide, queued: [] };
      clearTimeout(timer);
      world.clock = null;
      const until = Date.now() + HAND_OVER_MS;
      while (running > 0 && Date.now() < until) await Bun.sleep(5);
      // What a call that just ended let go of may commit on the next turn.
      await Bun.sleep(5);
      if (running > 0) {
        resume();
        return new Response("its calls did not end", { status: 409 });
      }
      await world.afterCommit?.();
      world.flush?.();
      world.closeLog?.();
      // Closed once: a server stopped after it handed the log over does not close it again.
      world.closeLog = null;
      return new Response("ok");
    }
    if (!handing) return new Response("not handing over", { status: 409 });
    if (step === "resume") {
      attachLog(world, logPath!);
      announceLog(logPath!, port, operatorToken, control?.port);
      resume();
      return new Response("ok");
    }
    if (step === "done") {
      const was = handing;
      stopListening(false);
      control?.stop(false);
      was.decide("done");
      // Each window connects again, to the new version, and sends again what it had not been answered.
      for (const ws of sessions.keys()) (ws as { close(code?: number, reason?: string): void }).close(1012, "the server restarts");
      // It ends once what it held has been sent on, and a moment after, so a reply on its way leaves.
      void (async () => {
        await Bun.sleep(200);
        while (passing > 0) await Bun.sleep(20);
        (opts.replaced ?? (() => process.exit(0)))();
      })();
      return new Response("ok");
    }
    return new Response("no such step", { status: 404 });
  }

  // A server that took its log back goes on: its clock, what was held, and the messages its windows sent meanwhile.
  function resume() {
    const was = handing!;
    handing = null;
    world.startClock(() => BigInt(Date.now()));
    arm();
    was.decide("resume");
    for (const [ws, data] of was.queued) receive(ws, data);
  }

  // What came while this server handed its log over, sent to the new one on the same port. A window's socket is
  // told to connect again; it does, to the new one.
  async function passOn(req: Request): Promise<Response> {
    if (req.headers.get("upgrade")?.toLowerCase() === "websocket") return new Response("the server restarts", { status: 503, headers: { "retry-after": "1" } });
    passing++;
    try {
      const url = new URL(req.url);
      const body = req.method === "GET" || req.method === "HEAD" ? undefined : await req.arrayBuffer();
      const until = Date.now() + 5000;
      for (;;) {
        try {
          return await fetch(`http://${reachAt}:${port}${url.pathname}${url.search}`, { method: req.method, headers: req.headers, ...(body ? { body } : {}), redirect: "manual" });
        } catch {
          // The new one listens a moment after this one stopped.
          if (Date.now() > until) return new Response("the server restarts", { status: 503, headers: { "retry-after": "1" } });
          await Bun.sleep(10);
        }
      }
    } finally {
      passing--;
    }
  }
  // A server that stops stops its clock and its slow lane, so nothing it scheduled writes after it let go of the log.
  // On a node of a cluster, the windows of a node gone quiet leave the presence of the windows here.
  const quiet = opts.cluster
    ? setInterval(() => {
        const screens = world.expirePresence();
        if (screens.length === 0) return;
        world.presenceMoved("", ...screens);
        for (const screen of screens) broadcast(false, screen);
      }, 5000)
    : undefined;
  const stopListening = server.stop.bind(server);
  server.stop = ((closeActive?: boolean) => {
    clearTimeout(timer);
    clearInterval(slowLane);
    clearInterval(quiet);
    control?.stop(true);
    world.clock = null;
    world.wake = null;
    return stopListening(closeActive);
  }) as typeof server.stop;

  if (world.slow) {
    slowLane = setInterval(() => {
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
    // Every file of the program is watched: its entry and each module it imports, as they are after each reload.
    const dir = dirname(resolve(opts.file));
    let reloadTimer: ReturnType<typeof setTimeout> | undefined;
    const watchers = new Map<string, ReturnType<typeof watch>>();
    const modules = (text: string) => {
      try {
        // The files its views import too, whose address changes with them.
        const units = programUnits(text, diskTree(dir), basename(opts.file!));
        const own = [...units.files.keys(), ...units.assets.values()].map((path) => join(dir, ...path.split("/")));
        // A package required by its path is the program's code too, and is reloaded when it changes.
        const manifest = join(dir, "sky.json");
        const required = existsSync(manifest) ? (checkManifest(JSON.parse(readFileSync(manifest, "utf8")), true).require ?? {}) : {};
        const local = Object.values(required).flatMap((entry) => {
          if (typeof entry !== "object") return [];
          const folder = resolve(dir, ...entry.path.split("/"));
          return existsSync(folder) ? readdirSync(folder).filter((name) => name.endsWith(".sky") || name === "sky.json").map((name) => join(folder, name)) : [];
        });
        return [...own, ...local];
      } catch {
        return [...watchers.keys()].filter((path) => path !== resolve(opts.file!));
      }
    };
    const follow = (paths: string[]) => {
      const wanted = new Set([resolve(opts.file!), ...paths]);
      for (const [path, watcher] of watchers) {
        if (wanted.has(path)) continue;
        watcher.close();
        watchers.delete(path);
      }
      for (const path of wanted) {
        if (watchers.has(path)) continue;
        try {
          const watcher = watch(path, changed);
          // A watch that ends, because the file or its folder was removed (Windows says EPERM), stops reloading
          // that file and does not take the server down with it.
          watcher.on("error", (err) => {
            watcher.close();
            watchers.delete(path);
            console.error(`${path} is no longer watched: ${err.message}`);
          });
          watchers.set(path, watcher);
        } catch (err) {
          console.error(`${path} is not watched: ${err instanceof Error ? err.message : String(err)}`);
        }
      }
    };
    // What the program's files hold, so a change of none of them reloads nothing: a system may say a file changed
    // when it did not, as macOS says of files written just before they were watched.
    const held = (paths: string[]) => {
      const sum = createHash("sha256");
      for (const path of [...paths].sort()) {
        sum.update(path);
        sum.update(existsSync(path) ? readFileSync(path) : "");
      }
      return sum.digest("hex");
    };
    let loaded = "";
    function changed() {
      clearTimeout(reloadTimer);
      reloadTimer = setTimeout(() => {
        try {
          const text = readSource(readFileSync(opts.file!, "utf8"));
          const paths = modules(text);
          const now = held([resolve(opts.file!), ...paths]);
          if (now === loaded) return;
          loaded = now;
          follow(paths);
          world.reload(resolveProgram(text, dir, basename(opts.file!)));
          broadcast(true);
          console.log(`reloaded ${opts.file}`);
        } catch (err) {
          console.error(err instanceof Error ? err.message : String(err));
        }
      }, 100);
    }
    const first = modules(source);
    loaded = held([resolve(opts.file!), ...first]);
    follow(first);
    // A program with views is its folder: a view written or removed there is a change of the program too.
    let views: ReturnType<typeof watch> | undefined;
    if (existsSync(join(dir, "sky.json"))) {
      try {
        views = watch(dir, { recursive: true }, (_event, name) => {
          if (name && String(name).endsWith(".skyview")) changed();
        });
        views.on("error", () => views?.close());
      } catch (err) {
        console.error(`the views of ${dir} are not watched: ${err instanceof Error ? err.message : String(err)}`);
      }
    }
    // A server that stops stops watching, so its folder can be removed.
    const stopServing = server.stop.bind(server);
    server.stop = ((closeActive?: boolean) => {
      clearTimeout(reloadTimer);
      for (const watcher of watchers.values()) watcher.close();
      watchers.clear();
      views?.close();
      return stopServing(closeActive);
    }) as typeof server.stop;
  }
  void source;
  return server;

  // One timer, set to the earliest thing that is due. It is set again after every change, since a commit may have
  // scheduled something sooner, and when it fires the clock catches up and the windows are told what changed.
  function arm() {
    clearTimeout(timer);
    if (!world.clock) return;
    const due = world.nextDue();
    if (due === null) return;
    const wait = Number(due - BigInt(Date.now()));
    timer = setTimeout(() => {
      const before = world.log.length;
      world.tick(BigInt(Date.now()));
      if (world.log.length !== before) void (world.afterCommit?.() ?? Promise.resolve()).then(() => broadcast(false));
      else arm();
    }, Math.min(Math.max(wait, 0), 2 ** 31 - 1));
    (timer as { unref?: () => void }).unref?.();
  }

  // Whether the windows on a screen show anything of who else is there: a `presence`, or `presence.count`.
  function showsPresence(screen: string): boolean {
    const item = world.prog.screens.get(screen);
    if (!item) return false;
    let shows = presenceShown.get(item);
    if (shows === undefined) {
      shows = item.presence.length > 0;
      if (!shows) walkItem(item, (e) => (shows ||= e.k === "name" && e.n === "presence"));
      presenceShown.set(item, shows);
    }
    return shows;
  }

  // A window arrived: the others on its screen see it in their `presence`.
  function arrived(name: string) {
    const screen = world.screenName(name);
    if (!showsPresence(screen)) return;
    world.presenceMoved(name, screen);
    broadcast(false, screen);
  }

  // A window went from one place to another: the windows it left and the ones it joined see it go and come.
  function movedFrom(name: string, from: string, place: string) {
    if (world.placeOf(name) === place) return;
    const to = world.screenName(name);
    const told = [...new Set([from, to])].filter(showsPresence);
    if (told.length === 0) return;
    world.presenceMoved(name, ...told);
    for (const screen of told) broadcast(false, screen);
  }

  // A call sent to the node of its domain. A window's calls go one after another, each once the one before it is
  // answered, so they run in the order the window made them, as on a server alone; and a call of a live input that
  // the input has since sent a later value for is not sent, as a server alone takes only the last.
  function forwardInOrder(node: string, cluster: Cluster, effect: string, name: string, args: Value[], id: string | undefined, live: LiveCall | undefined): Promise<Outcome> {
    const before = forwarding.get(name);
    const run = (async (): Promise<Outcome> => {
      if (before) await before.catch(() => undefined);
      if (live && world.liveStale(name, live)) return { ok: true, result: NONE };
      return forwardCall(world, cluster, node, effect, world.session(name), args, id, world.tenantOfSession(name));
    })();
    forwarding.set(name, run);
    void run.finally(() => {
      if (forwarding.get(name) === run) forwarding.delete(name);
    });
    return run;
  }

  // The windows of devices that are not their person any more, signed out here or, by the hash of their tokens, on
  // another node: closed, and they come back as strangers.
  function closeSignedOut(keys: string[]) {
    const gone = new Set(keys);
    for (const [client, who] of sessions) {
      const held = world.tokens.get(who);
      if (held && (gone.has(tokenKey(held)) || world.signedOut(held))) (client as { close(): void }).close();
    }
  }

  function broadcast(full: boolean, onlyScreen?: string) {
    arm();
    world.fanout(() => {
      for (const [client, who] of sessions) {
        if (!world.isAwake(who)) continue;
        if (onlyScreen && world.screenName(who) !== onlyScreen) continue;
        send(client as { send(data: Uint8Array): void }, world.snapshot(who, full));
      }
    });
  }

  // A tell goes to the window of the session it was said to, and to no other: a download, a focus, or a move meant
  // for one person never reaches the next window that happens to be flushed. One whose window is gone is dropped.
  function flushTells() {
    while (world.tells.length) {
      const tell = world.tells.shift()!;
      const told = rec({ k: vtext("tell"), op: vtext(tell.op), arg: vtext(tell.arg), args: { t: "list", xs: tell.args } });
      for (const [client, who] of sessions) if (who === tell.who) send(client as { send(data: Uint8Array): void }, told);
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

export function thin(world: World, value: Value): Value {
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

async function readJson(req: Request): Promise<unknown> {
  const bytes = await readBody(req, ACCOUNT_BYTES);
  if (!bytes) return {};
  try {
    return JSON.parse(Buffer.from(bytes).toString("utf8"));
  } catch {
    return {};
  }
}

// The token of a request's cookie, or a new one, made by `fresh`: on a node of a cluster, one whose account is on it.
function cookieToken(req: Request, secure: boolean, fresh: () => string = newToken): { value: string; fresh: boolean; header: string } {
  const jar = req.headers.get("cookie") ?? "";
  const found = jar.split(";").map((part) => part.trim()).find((part) => part.startsWith("skelpy="));
  const value0 = found ? decoded(found.slice("skelpy=".length)) : null;
  if (found && value0) return { value: value0, fresh: false, header: "" };
  const value = fresh();
  return { value, fresh: true, header: sessionCookie(value, secure) };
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

// The port a server listens on. A server of Skelpy listens on TCP, so it always has one.
export function portOf(server: { port?: number }): number {
  if (server.port === undefined) throw new Error("the server is not listening on a port");
  return server.port;
}

// A snapshot with how the window moved, for its browser's history: `push` an address after the one it is at,
// `back` to the one before, `restore` the one it left by a back that was refused, or `replace` the one it is at.
// The version of a program's screens, as a window draws them: what each screen is and runs on the device. Kept for
// each program, so `dev`'s reload makes a new one.
const programVersions = new WeakMap<Program, string>();
function programVersion(world: World): string {
  let version = programVersions.get(world.prog);
  if (!version) {
    const screens = [...world.prog.screens.keys()].sort().map((name) => encode(world.screenPayload(name)));
    version = digest(screens.map((bytes) => Buffer.from(bytes).toString("base64")).join("\0"));
    programVersions.set(world.prog, version);
  }
  return version;
}

function digest(text: string): string {
  return createHash("sha256").update(text).digest("hex").slice(0, 16);
}

function navigated(snapshot: Value, how: "push" | "back" | "restore" | "replace"): Value {
  return snapshot.t === "rec" && field(snapshot, "k")?.t === "text" ? setField(snapshot, "nav", vtext(how)) : snapshot;
}

// The addresses a window was at before the one it is at, as its browser keeps them, for `back`.
function trailOf(v: Value): string[] {
  return list(v, "trail").flatMap((item) => (item.t === "text" ? [item.s] : []));
}
