// The flows of the conformance suite: a flow is a folder of `cases/flows/` with a program, the files it needs, a log
// among them perhaps, and `flow.toml`, which says what is run, in order, as a case does, without what comes out. This
// writes its `case.toml` beside it, with what the TypeScript build's command gives at each step, run twice in two
// folders: what is the same both times is written as it is, and of an output that differs, each piece that may, an
// `Id`, a time, a port, or a token, is written as its placeholder, but an `Id` or a past time both runs gave, which is
// the log's or the program's. A flow whose output differs in another way is said, and gets no case. Run again, it writes each
// `case.toml` anew.
//
// A step may name `files`, which it writes, so the case says what they hold after it. A flow may say `from`, a folder
// of the repository, an example or a project, whose files are copied into the flow first, so the case runs on them
// as they are in the repository; CI writes the flows again and fails when a case differs from what is committed.
//
//   bun conformance/harvest/flows.ts
import { cpSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join, relative, resolve } from "path";
import { decode, encode } from "../../src/value/codec.ts";
import { freePort } from "../../scripts/lib/dev.ts";
import { textOf, valueOf } from "./text.ts";

type Http = { method?: string; path: string; headers?: Record<string, string>; body?: string; window?: string };
type Step = { run?: string[]; serve?: string[]; http?: Http; window?: string; send?: { window: string; frame: string }; receive?: string; drain?: boolean; close?: string; server?: string; keep?: Record<string, string>; env?: Record<string, string>; cwd?: string; stdin?: string; timeout?: number; files?: string[] };
type Flow = { about: string; from?: string; step: Step[] };
type Output = { code: number; stdout: string; stderr: string; files: Record<string, string>; status?: number; headers?: Record<string, string>; frames?: string[]; closed?: number };

// A window of the server a flow started: its socket, and the frames it was sent that no step has read yet.
type Window = { socket: WebSocket; frames: Uint8Array[]; last: number; closed?: number };

// The cookie the page gives a new person, as a browser gets it before it opens a window.
async function newPerson(server: Server): Promise<string> {
  const page = await fetch(`${server.base}/`);
  await page.text();
  return (page.headers.get("set-cookie") ?? "").split(";")[0]!;
}

// What a step keeps for the steps after it: the first text of each kind, as the runner finds it.
const KINDS: Record<string, RegExp> = {
  id: /[0-9a-f]{32}/,
  int: /-?[0-9]+/,
  code: /[0-9A-Z]{5}-[0-9A-Z]{5}/,
  short: /[0-9A-Z]{4}-[0-9A-Z]{4}/,
  token: /[A-Za-z0-9_-]{20,}/,
};

async function openWindow(server: Server, cookie: string): Promise<Window> {
  const socket = new WebSocket(`${server.base.replace(/^http/, "ws")}/live`, { headers: { origin: server.base, cookie } } as never);
  socket.binaryType = "arraybuffer";
  const window: Window = { socket, frames: [], last: Date.now() };
  socket.onmessage = (ev) => {
    window.frames.push(new Uint8Array(ev.data as ArrayBuffer));
    window.last = Date.now();
  };
  socket.onclose = (ev) => {
    window.closed = ev.code;
    window.last = Date.now();
  };
  await new Promise<void>((resolve, reject) => {
    socket.onopen = () => resolve();
    socket.onerror = () => reject(new Error("the socket did not open"));
  });
  return window;
}

// The frames a window is sent now: those that come before it is quiet for a while, or none in two seconds.
async function framesOf(window: Window): Promise<string[]> {
  const started = Date.now();
  for (;;) {
    await Bun.sleep(50);
    const quiet = Date.now() - window.last;
    if (((window.frames.length || window.closed !== undefined) && quiet > 400) || (!window.frames.length && Date.now() - started > 2000)) break;
  }
  return window.frames.splice(0).map((bytes) => textOf(decode(bytes)));
}

// The headers of an answer a case says: what a client acts on, and what keeps a page safe.
const HEADERS = ["content-type", "allow", "location", "cache-control", "content-security-policy", "x-frame-options", "x-content-type-options", "referrer-policy", "retry-after", "set-cookie"];

const root = resolve(import.meta.dir, "../..");
const cli = join(root, "src/serve/cli.ts");
const flows = join(root, "conformance/cases/flows");

function find(dir: string): string[] {
  if (existsSync(join(dir, "flow.toml"))) return [dir];
  return readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .flatMap((entry) => find(join(dir, entry.name)))
    .sort();
}

const environment = () => Object.fromEntries([...Object.entries(process.env).filter(([key]) => !key.startsWith("SKELPY_")), ["NO_COLOR", "1"], ["TZ", "UTC"]]);

// A server a flow started: it runs until the flow's run ends.
type Server = { proc: Bun.Subprocess; base: string };

async function serve(dir: string, step: Step): Promise<{ server: Server; said: string }> {
  const proc = Bun.spawn([process.execPath, cli, ...step.serve!], { cwd: step.cwd ? join(dir, step.cwd) : dir, stdout: "pipe", stderr: "ignore", env: { ...environment(), ...step.env } });
  const reader = (proc.stdout as ReadableStream<Uint8Array<ArrayBuffer>>).pipeThrough(new TextDecoderStream()).getReader();
  let said = "";
  const until = Date.now() + (step.timeout ?? 60) * 1000;
  for (;;) {
    const line = said.split("\n").find((one) => /https?:\/\/[^\s,]+/.test(one));
    if (line !== undefined) {
      const base = /https?:\/\/[^\s,]+/.exec(line)![0].replace(/\/$/, "");
      // What it says after is read and set aside.
      void (async () => {
        while (!(await reader.read()).done);
      })();
      return { server: { proc, base }, said: said.slice(0, said.indexOf(line) + line.length + 1) };
    }
    if (Date.now() > until) throw new Error(`skelpy ${step.serve!.join(" ")} said no address`);
    const { value, done } = await reader.read();
    if (done) throw new Error(`skelpy ${step.serve!.join(" ")} ended without an address:\n${said}`);
    said += value;
  }
}

async function request(server: Server, http: Http, cookie?: string): Promise<Output & { cookie?: string }> {
  const headers = { ...(http.headers ?? {}), ...(cookie ? { cookie } : {}) };
  const res = await fetch(`${server.base}${http.path}`, { method: http.method ?? "GET", headers, body: http.body, redirect: "manual" });
  const said = Object.fromEntries(HEADERS.flatMap((name) => (res.headers.has(name) ? [[name, res.headers.get(name)!]] : [])));
  const set = res.headers.get("set-cookie");
  return { code: 0, stdout: await res.text(), stderr: "", files: {}, status: res.status, headers: said, ...(set ? { cookie: set.split(";")[0]! } : {}) };
}

async function skelpy(dir: string, step: Step): Promise<Output> {
  const proc = Bun.spawn([process.execPath, cli, ...step.run!], {
    cwd: step.cwd ? join(dir, step.cwd) : dir,
    stdin: step.stdin === undefined ? "ignore" : new TextEncoder().encode(step.stdin),
    stdout: "pipe",
    stderr: "pipe",
    env: { ...environment(), ...step.env },
  });
  const timer = setTimeout(() => proc.kill(), (step.timeout ?? 60) * 1000);
  const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  clearTimeout(timer);
  if (proc.signalCode) throw new Error(`skelpy ${step.run!.join(" ")} did not end`);
  return { code, stdout, stderr, files: {} };
}

// The outputs of a flow's steps, in a copy of its folder made for one run.
async function runOnce(source: string): Promise<Output[]> {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-flow-"));
  const servers = new Map<string, Server>();
  const windows = new Map<string, Window>();
  const cookies = new Map<string, string>();
  const kept: Record<string, string> = {};
  try {
    for (const name of readdirSync(source)) if (name !== "flow.toml" && name !== "case.toml") cpSync(join(source, name), join(dir, name), { recursive: true });
    const flow = Bun.TOML.parse(readFileSync(join(source, "flow.toml"), "utf8")) as Flow;
    const outputs: Output[] = [];
    // The folder of the run, as the case writes it, and the braces a case writes as a placeholder.
    const asCase = (text: string) => text.replaceAll("\r\n", "\n").replaceAll("{{", "{{open}}").replaceAll(dir, "{{dir}}");
    try {
      for (const given of flow.step) {
        // What earlier steps kept, `{{link}}`; a server's address, `{{base}}` or `{{base:b}}`; and a free port, the
        // same for each place that names it, `{{free:b}}`: in the step as it is run.
        const fill = (text: string) => {
          let out = text.replace(/\{\{free:([\w-]+)\}\}/g, (_all, name: string) => (kept[`free:${name}`] ??= String(freePort())));
          for (const [name, one] of servers) {
            out = out.replaceAll(`{{base:${name}}}`, one.base);
            if (name === "main") out = out.replaceAll("{{base}}", one.base);
          }
          return Object.entries(kept).reduce((at, [name, value]) => at.replaceAll(`{{${name}}}`, value), out);
        };
        const server = servers.get(given.server ?? "main");
        const step: Step = JSON.parse(JSON.stringify(given), (_key, value) => (typeof value === "string" ? fill(value) : value));
        let said = "";
        if (step.serve) {
          servers.get(step.server ?? "main")?.proc.kill();
          const started = await serve(dir, step);
          servers.set(step.server ?? "main", started.server);
          said = started.said;
          outputs.push({ code: 0, stdout: asCase(started.said), stderr: "", files: {} });
        } else if (step.window) {
          if (!server) throw new Error("a window with no server: a serve step starts one");
          const cookie = cookies.get(step.window) ?? (await newPerson(server));
          cookies.set(step.window, cookie);
          windows.get(step.window)?.socket.close();
          windows.set(step.window, await openWindow(server, cookie));
          outputs.push({ code: 0, stdout: "", stderr: "", files: {} });
        } else if (step.close) {
          windows.get(step.close)?.socket.close();
          windows.delete(step.close);
          outputs.push({ code: 0, stdout: "", stderr: "", files: {} });
        } else if (step.send || step.receive) {
          const window = windows.get(step.send?.window ?? step.receive!);
          if (!window) throw new Error(`no window is named ${step.send?.window ?? step.receive}`);
          if (step.send) {
            window.last = Date.now();
            window.socket.send(encode(valueOf(step.send.frame)));
          }
          const raw = await framesOf(window);
          // A window that drains what it is sent sets it aside, as what other nodes say comes at no time a flow can say.
          if (step.drain) {
            outputs.push({ code: 0, stdout: "", stderr: "", files: {} });
            continue;
          }
          said = raw.join("\n");
          // A socket the server closed is said once, by the step after which it closed.
          const closed = window.closed;
          window.closed = undefined;
          outputs.push({ code: 0, stdout: "", stderr: "", files: {}, frames: raw.map(asCase), ...(closed !== undefined ? { closed } : {}) });
        } else if (step.http) {
          if (!server) throw new Error("an http step with no server: a serve step starts one");
          const out = await request(server, step.http, step.http.window ? cookies.get(step.http.window) : undefined);
          // A device that joined a person is that person from now on: its window has their cookie.
          if (step.http.window && out.cookie) cookies.set(step.http.window, out.cookie);
          said = out.stdout;
          outputs.push({ code: 0, stdout: asCase(out.stdout), stderr: "", files: {}, status: out.status, headers: Object.fromEntries(Object.entries(out.headers!).map(([name, value]) => [name, asCase(value)])) });
        } else {
          const out = await skelpy(dir, step);
          said = out.stdout;
          const files = Object.fromEntries((step.files ?? []).map((name) => [name, existsSync(join(dir, name)) ? asCase(readFileSync(join(dir, name), "utf8")) : "(not there)"]));
          outputs.push({ code: out.code, stdout: asCase(out.stdout), stderr: asCase(out.stderr), files });
        }
        for (const [name, kind] of Object.entries(given.keep ?? {})) {
          const found = KINDS[kind]?.exec(said);
          if (!found) throw new Error(`nothing of the kind ${kind} to keep as ${name} in:\n${said}`);
          kept[name] = found[0];
        }
      }
    } finally {
      for (const window of windows.values()) window.socket.close();
      for (const one of servers.values()) {
        one.proc.kill();
        await one.proc.exited;
      }
    }
    return outputs;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// What may differ from run to run, as the placeholder that stands for it.
const varying: [RegExp, string][] = [
  [/\b(localhost|127\.0\.0\.1):\d+/g, "$1:{{port}}"],
  [/\b[0-9a-f]{32}\b/g, "{{id}}"],
  [/\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z\b/g, "{{time}}"],
  [/\b[0-9A-Z]{4}-[0-9A-Z]{4}\b/g, "{{short}}"],
  [/\b[0-9A-Z]{5}-[0-9A-Z]{5}\b/g, "{{code}}"],
  [/(?<![A-Za-z0-9_{-])[A-Za-z0-9_-]{20,}(?![A-Za-z0-9_}-])/g, "{{token}}"],
  // An instant as milliseconds since 1970, as a device's last visit.
  [/(?<![0-9])1[0-9]{12}(?![0-9])/g, "{{int}}"],
];
// Each piece that may differ, at its place: the text between the pieces, and each piece with the placeholder of its
// kind, as `varying` writes it in their order.
const pieceOf = new RegExp(varying.map(([pattern]) => `(?:${pattern.source})`).join("|"), "g");
function pieces(text: string): { between: string[]; found: string[] } {
  const between: string[] = [];
  const found: string[] = [];
  let last = 0;
  for (const match of text.matchAll(pieceOf)) {
    between.push(text.slice(last, match.index));
    found.push(match[0]);
    last = match.index + match[0].length;
  }
  between.push(text.slice(last));
  return { between, found };
}
const placeholderOf = (piece: string) => varying.reduce((at, [pattern, placeholder]) => at.replace(new RegExp(pattern.source), placeholder), piece);

// What two runs give the same is what the files of the flow hold, a log's Ids and its times, and is written as it is:
// an Id, which a run makes at random, or a time before the day the flows run. Every other piece is its placeholder,
// as a port two runs happen to share is still one the system chose.
const today = Date.now() - 86_400_000;
function fixed(piece: string): boolean {
  if (/^[0-9a-f]{32}$/.test(piece)) return true;
  return /^\d{4}-\d{2}-\d{2}T/.test(piece) && Date.parse(piece) < today;
}

// What each build writes in a form of its own, which a case does not hold it to: the bytes of a copy of a log, the first
// build's SQLite and the Rust build's store.
const ownForm = (text: string) => text.replace(/\bcopied \d+ bytes\b/g, "copied {{int}} bytes");

// One stream of two runs, as the case expects it, or null when the two differ by more than what may differ.
function settled(first: string, second: string): string | null {
  const [one, two] = [ownForm(first), ownForm(second)];
  if (one === two) return one;
  const a = pieces(one);
  const b = pieces(two);
  if (a.found.length !== b.found.length || a.between.some((text, i) => text !== b.between[i])) return null;
  let out = a.between[0]!;
  for (const [i, piece] of a.found.entries()) {
    const other = b.found[i]!;
    const placeholder = placeholderOf(piece);
    if (placeholder !== placeholderOf(other)) return null;
    out += (piece === other && fixed(piece) ? piece : placeholder) + a.between[i + 1]!;
  }
  return out;
}

const toml = (text: string) => JSON.stringify(text);

const problems: string[] = [];
let made = 0;
for (const source of find(flows)) {
  const name = relative(flows, source).replaceAll("\\", "/");
  const flow = Bun.TOML.parse(readFileSync(join(source, "flow.toml"), "utf8")) as Flow;
  if (flow.from) {
    // The folder of the repository, as it is now: what the flow held of it before is replaced. Its log, what a build
    // wrote, the scripts that try it in a browser, and its pages are not the program.
    for (const name of readdirSync(source)) if (name !== "flow.toml" && name !== "case.toml") rmSync(join(source, name), { recursive: true, force: true });
    const from = join(root, flow.from);
    for (const name of readdirSync(from)) if (!/\.log(\.keys|-wal|-shm)?$|\.ts$|\.md$/.test(name) && name !== "dist" && name !== "security") cpSync(join(from, name), join(source, name), { recursive: true });
  }
  const [first, second] = [await runOnce(source), await runOnce(source)];
  const steps: string[] = [];
  let unsettled = "";
  flow.step.forEach((step, at) => {
    const [a, b] = [first[at]!, second[at]!];
    const stdout = settled(a.stdout, b.stdout);
    const stderr = settled(a.stderr, b.stderr);
    const headers: [string, string][] = [];
    for (const name of Object.keys(a.headers ?? {})) {
      const held = settled(a.headers![name]!, b.headers?.[name] ?? "");
      if (held === null) {
        unsettled ||= `step ${at + 1}: the header ${name} differs each time`;
        return;
      }
      headers.push([name, held]);
    }
    const frames: string[] = [];
    if ((a.frames?.length ?? 0) !== (b.frames?.length ?? 0)) {
      unsettled ||= `step ${at + 1}: the window is sent ${a.frames?.length} frames one time and ${b.frames?.length} the other`;
      return;
    }
    for (const [i, one] of (a.frames ?? []).entries()) {
      const held = settled(one, b.frames![i]!);
      if (held === null) {
        unsettled ||= `step ${at + 1}: frame ${i + 1} differs each time`;
        return;
      }
      frames.push(held);
    }
    if (a.code !== b.code || a.status !== b.status || a.closed !== b.closed || stdout === null || stderr === null) {
      unsettled ||= `step ${at + 1} gives another output each time`;
      return;
    }
    const files: [string, string][] = [];
    for (const name of step.files ?? []) {
      const held = settled(a.files[name]!, b.files[name]!);
      if (held === null || held === "(not there)") {
        unsettled ||= `step ${at + 1}: ${name} ${held === null ? "holds another text each time" : "is not there"}`;
        return;
      }
      files.push([name, held]);
    }
    const lines = ["[[step]]"];
    if (step.run) lines.push(`run = ${JSON.stringify(step.run)}`);
    if (step.serve) lines.push(`serve = ${JSON.stringify(step.serve)}`);
    if (step.server) lines.push(`server = ${toml(step.server)}`);
    if (step.window) lines.push(`window = ${toml(step.window)}`);
    if (step.send) lines.push(`send = { window = ${toml(step.send.window)}, frame = ${toml(step.send.frame)} }`);
    if (step.receive) lines.push(`receive = ${toml(step.receive)}`);
    if (step.close) lines.push(`close = ${toml(step.close)}`);
    if (step.drain) lines.push("drain = true");
    else if (step.send || step.receive) lines.push(`frames = [\n${frames.map((frame) => `  ${toml(frame)},`).join("\n")}\n]`);
    if (a.closed !== undefined) lines.push(`closed = ${a.closed}`);
    if (step.keep) lines.push(`keep = { ${Object.entries(step.keep).map(([name, kind]) => `${name} = ${toml(kind)}`).join(", ")} }`);
    if (step.http) lines.push(`http = { ${Object.entries(step.http).map(([key, value]) => `${key} = ${typeof value === "string" ? toml(value) : `{ ${Object.entries(value).map(([name, v]) => `${toml(name)} = ${toml(String(v))}`).join(", ")} }`}`).join(", ")} }`);
    if (step.cwd !== undefined) lines.push(`cwd = ${toml(step.cwd)}`);
    if (step.env) lines.push(`env = { ${Object.entries(step.env).map(([name, value]) => `${name} = ${toml(value)}`).join(", ")} }`);
    if (step.stdin !== undefined) lines.push(`stdin = ${toml(step.stdin)}`);
    if (step.timeout !== undefined) lines.push(`timeout = ${step.timeout}`);
    if (a.code !== 0) lines.push(`exit = ${a.code}`);
    if (step.http) {
      lines.push(`status = ${a.status}`);
      if (stdout) lines.push(`body = ${toml(stdout)}`);
      if (headers.length) lines.push(`headers = { ${headers.map(([name, value]) => `${toml(name)} = ${toml(value)}`).join(", ")} }`);
    } else if (stdout) lines.push(`stdout = ${toml(stdout)}`);
    if (stderr) lines.push(`stderr = ${toml(stderr)}`);
    if (files.length) lines.push(`files = { ${files.map(([name, text]) => `${toml(name)} = ${toml(text)}`).join(", ")} }`);
    steps.push(lines.join("\n"));
  });
  if (unsettled) {
    problems.push(`${name}: ${unsettled}`);
    continue;
  }
  writeFileSync(join(source, "case.toml"), `about = ${toml(flow.about)}\n\n${steps.join("\n\n")}\n`);
  made++;
}
console.log(`${made} flows written as cases`);
for (const problem of problems) console.log(problem);
if (problems.length) process.exit(1);
