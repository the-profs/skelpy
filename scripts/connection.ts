// The window of a compiled page and its server, in a real browser (docs/design/compiled.md, "The connection"): what
// only a page of a browser does, which crates/skelpy-front/js/connect.js writes. The program of
// scripts/fixtures/connection is built and served by its own server, and each thing below opens a page of it whose
// socket passes through this script: what the page and the server say to each other is read, kept back, lost, or
// made here, and the time of the page is moved by hand, so a thing that happens once in a week of a network happens
// when it is asked for.
//
// The page reads its modules as the sources write them, and each mistake of
// `conformance/compiled/connection-mistakes.js` is made on purpose in `connect.js`: the thing it names must then
// fail, or the things hold that rule no more. Each thing is also done on the page as its server sends it, its modules
// joined and their names written short (crates/skelpy-front/src/link.rs), so what the linker writes does what the
// sources do.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { Browser, BrowserContext, Page, WebSocketRoute } from "playwright";
import { AsyncLocalStorage } from "node:async_hooks";
import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { freePort, loadBrowser, reporter, skelpyCommand } from "./lib/dev.ts";
import { decode, encode, field, rec, vbool, vtext, type Value } from "./lib/values.ts";

const engine = await loadBrowser();
const report = reporter();
const root = join(import.meta.dirname, "..");
const sources = join(root, "crates", "skelpy-front", "js");
const tool = process.env.SKELPY_COMPILED ?? join(root, "target", "release", process.platform === "win32" ? "skelpy-compiled.exe" : "skelpy-compiled");
if (!existsSync(tool)) {
  console.log(`FAIL no ${tool}: cargo build --release -p skelpy-compiled builds it, or SKELPY_COMPILED names another`);
  process.exit(1);
}

// A mistake made on purpose in the source of the connection: a text of it, what takes its place, and the thing that
// says so.
type Mistake = { what: string; from: string; to: string; said: string };
const MISTAKEN = "connect.js";
// How many mistakes are made at a time, each with a server of its own: what one thing writes, no other reads.
const TOGETHER = 4;

// The program built in a copy of its folder, its server, and its screens each as a module that reads the sources.
const work = mkdtempSync(join(tmpdir(), "skelpy-connection-"));
cpSync(join(import.meta.dirname, "fixtures/connection"), work, { recursive: true });
const [command, ...words] = skelpyCommand();
const made = spawnSync(command!, [...words, "build", "app.sky", "--host"], { cwd: work, encoding: "utf8" });
if (made.status !== 0) throw new Error(`the program was not built: ${made.stdout}${made.stderr}`);
const apart = join(work, "apart");
const wrote = spawnSync(tool, ["screens", join(work, "app.sky"), apart, "/sources"], { encoding: "utf8" });
if (wrote.status !== 0) throw new Error(`skelpy-compiled screens failed: ${wrote.stderr || wrote.error}`);
const targets = JSON.parse(readFileSync(join(work, "dist", "targets.json"), "utf8")) as { ok: boolean; outfile: string }[];
// A server of the program, with a log of its own: where it is.
const servers: ChildProcess[] = [];
const serve = async (): Promise<string> => {
  const port = await freePort();
  const data = join(work, `data-${servers.length}`);
  mkdirSync(data);
  const server = spawn(targets.find((target) => target.ok)!.outfile, ["--port", String(port), "--data", data], { stdio: ["ignore", "pipe", "pipe"] });
  servers.push(server);
  await new Promise<void>((done, failed) => {
    let said = "";
    const timer = setTimeout(() => failed(new Error(`the server did not start: ${said}`)), 20_000);
    server.stdout.setEncoding("utf8").on("data", (chunk: string) => {
      said += chunk;
      if (/http:\/\/[\w.]+:\d+/.test(said)) {
        clearTimeout(timer);
        done();
      }
    });
    server.stderr.setEncoding("utf8").on("data", (chunk: string) => (said += chunk));
  });
  return `http://localhost:${port}`;
};
// One doing of a thing: the server it is done on, the mistake it is done with, whether the page reads its modules as
// the server sends them, joined, and not as the sources write them, and the windows it opened.
type Doing = { url: string; mistake: Mistake | null; joined: boolean; wins: Win[] };
const doing = new AsyncLocalStorage<Doing>();
const now = () => doing.getStore()!;

// What a frame holds, read.
const text = (value?: Value) => (value?.t === "text" ? value.s : "");
const items = (value?: Value) => (value?.t === "list" ? value.xs : []);
const kindOf = (value: Value) => text(field(value, "k"));
const list = (xs: Value[]): Value => ({ t: "list", xs });
// A frame with one of its fields written again.
const put = (frame: Value, name: string, value: Value): Value => {
  if (frame.t !== "rec") throw new Error("a frame is no record");
  return { ...frame, f: [...frame.f.filter(([of]) => of !== name), [name, value] as [string, Value]].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)) };
};

// A window of the program: a page whose socket passes through here.
type Said = { by: "page" | "server"; value: Value };
type Win = {
  page: Page;
  context: BrowserContext;
  // Each message that passed, in its order, and how many sockets the page opened, each at which address.
  said: Said[];
  // The messages its page was given, over all its sockets.
  given: number;
  sockets: number;
  opened: string[];
  // The server is not there: a socket that opens is closed at once.
  away: boolean;
  // What the server says is kept back, until it is let go.
  holding: boolean;
  kept: Buffer[];
  // A message of the server that is lost on its way.
  lost: (value: Value) => boolean;
  // The addresses the page asked for, what it wrote in its console, and what went wrong in it.
  asked: string[];
  logged: [string, string][];
  problems: string[];
  // The modules that are kept back as they are asked for, the page's as `front` and a screen's by its name, each let
  // go by what is kept here.
  slow: Set<string>;
  waiting: Map<string, () => void>;
  now: { ws: WebSocketRoute; server: WebSocketRoute } | null;
};
const sent = (win: Win, kind: string) => win.said.filter((one) => one.by === "page" && kindOf(one.value) === kind).map((one) => one.value);
const got = (win: Win, kind: string) => win.said.filter((one) => one.by === "server" && kindOf(one.value) === kind).map((one) => one.value);
// A message as of the server, made here; the socket closed, as a network that fails closes it; and what was kept
// back let go.
const give = (win: Win, bytes: Buffer) => {
  win.given += 1;
  win.now!.ws.send(bytes);
};
const tell = (win: Win, value: Value) => {
  win.said.push({ by: "server", value });
  give(win, Buffer.from(encode(value)));
};
const cut = async (win: Win) => {
  const { ws, server } = win.now!;
  win.now = null;
  await server.close();
  await ws.close();
};
const release = (win: Win) => {
  win.holding = false;
  for (const bytes of win.kept.splice(0)) {
    win.said.push({ by: "server", value: decode(bytes) });
    if (win.now) give(win, bytes);
  }
};

// The messages of its sockets a page has taken, counted on the page: each as it comes, just before the page's own
// code is given it. What that code does at once with a message is done when the count is read from here.
const counted = () => {
  const page = globalThis as { skelpyTook?: number };
  page.skelpyTook = 0;
  globalThis.WebSocket = new Proxy(globalThis.WebSocket, {
    construct(target, args) {
      const socket = new target(...(args as [string]));
      socket.addEventListener("message", () => (page.skelpyTook! += 1));
      return socket;
    },
  });
};

// Asks again until the answer is yes or the time is over: a thing that waits for nothing fails soon, so a mistake is
// said in a moment.
async function until(check: () => boolean | Promise<boolean>, ms = now().mistake ? 1500 : 2500): Promise<boolean> {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((done) => setTimeout(done, 15))) if (await check()) return true;
  return false;
}

const open = async (browser: Browser, path: string, options: { clock?: boolean; before?: (win: Win) => unknown; draws?: boolean } = {}): Promise<Win> => {
  const { url, mistake, joined } = now();
  const context = await browser.newContext({ locale: "en-GB" });
  const page = await context.newPage();
  const win: Win = { page, context, said: [], given: 0, sockets: 0, opened: [], away: false, holding: false, kept: [], lost: () => false, asked: [], logged: [], problems: [], slow: new Set(), waiting: new Map(), now: null };
  page.on("pageerror", (err) => win.problems.push(err.message));
  page.on("console", (msg) => win.logged.push([msg.type(), msg.text()]));
  page.on("request", (request) => win.asked.push(new URL(request.url()).pathname));
  // The module of the page is the connection as its source writes it, and each screen a module that reads the
  // sources, whatever version of it the server names.
  await page.route(/\/front\.[0-9a-f]+\.js$/, async (route) => {
    if (win.slow.has("front")) await new Promise<void>((go) => win.waiting.set("front", go));
    if (joined) return route.continue();
    // The program shows the rows of a flow and a set, so its page gives its session what reads each after what
    // changed of it.
    const starts = "connect(document.getElementById('app'), document.getElementById('skelpy-says'), window.skelpyLive, rowsAfter, entriesAfter)";
    await route.fulfill({ contentType: "text/javascript", body: `import { connect } from '/sources/connect.js'\nimport { entriesAfter, rowsAfter } from '/sources/session.js'\n${starts}\n` });
  });
  // Joined, a screen is the module its server gives, and a version a thing makes up, which no server has, is the
  // module the server gave of that screen before.
  const given = new Map<string, string>();
  await page.route(/\/screens\/\w+\.\w+\.js$/, async (route) => {
    const name = new URL(route.request().url()).pathname.split("/").pop()!.split(".")[0]!;
    if (win.slow.has(name)) await new Promise<void>((go) => win.waiting.set(name, go));
    if (!joined) return route.fulfill({ contentType: "text/javascript", body: readFileSync(join(apart, `${name}.js`), "utf8") });
    const response = await route.fetch();
    if (response.ok()) given.set(name, await response.text());
    else if (given.has(name)) return route.fulfill({ contentType: "text/javascript", body: given.get(name)! });
    await route.fulfill({ response });
  });
  await page.route(/\/sources\/\w+\.js$/, (route) => {
    const name = new URL(route.request().url()).pathname.split("/").pop()!;
    const source = readFileSync(join(sources, name), "utf8");
    return route.fulfill({ contentType: "text/javascript", body: mistake && name === MISTAKEN ? source.replace(mistake.from, () => mistake.to) : source });
  });
  await page.routeWebSocket(/\/live(\?\w*)?$/, (ws) => {
    win.sockets += 1;
    win.opened.push(ws.url());
    if (win.away) return void ws.close();
    const server = ws.connectToServer();
    win.now = { ws, server };
    ws.onMessage((message) => {
      const bytes = Buffer.from(message as Buffer);
      win.said.push({ by: "page", value: decode(bytes) });
      server.send(bytes);
    });
    server.onMessage((message) => {
      const bytes = Buffer.from(message as Buffer);
      if (win.holding) return void win.kept.push(bytes);
      const value = decode(bytes);
      if (win.lost(value)) return;
      win.said.push({ by: "server", value });
      give(win, bytes);
    });
  });
  await page.addInitScript(counted);
  // The time of the page stands still where a thing moves it by hand, and what is left to chance is not.
  if (options.clock) {
    await page.clock.install({ time: new Date("2027-01-01T08:00:00Z") });
    await page.clock.pauseAt(new Date("2027-01-01T09:00:00Z"));
    await page.addInitScript(() => (Math.random = () => 0.5));
  }
  if (options.before) await options.before(win);
  await page.goto(`${url}${path}`, { waitUntil: options.draws === false ? "commit" : "load" });
  // A mistake that leaves the page with no screen is said soon.
  if (options.draws !== false) await page.locator("#app h1, #app h2").first().waitFor({ timeout: mistake ? 2500 : 8000 });
  return win;
};

// The sentences Skelpy says of its own, as a server gives them, in English and in German.
const first = await serve();
const saysFrom = (await (await fetch(first)).text()).match(/data-from="([^"]+)"/)?.[1] ?? "";
const sentencesOf = async (language: string) => (await (await fetch(`${first}${saysFrom}${language}.json`)).json()) as Record<string, string>;
const [english, german] = [await sentencesOf("en"), await sentencesOf("de")];

// What the browser keeps with the address of the page.
const kept = (win: Win) => win.page.evaluate(() => (history.state as { skelpy?: { depth: number; trail: string[]; inside: number } } | null)?.skelpy ?? null);
const where = (win: Win) => win.page.evaluate(() => location.pathname + location.search + location.hash);
const heading = (win: Win) => win.page.locator("#app h1, #app h2").first().textContent();
// The page has taken each message it was given since it was loaded: where a thing is to find that something did not
// happen, this says when it would have, whatever time the browser took.
const taken = (win: Win) => until(async () => (await win.page.evaluate(() => (globalThis as { skelpyTook?: number }).skelpyTook ?? 0)) >= win.given);
// The page has the module at an address, and has drawn what it waited for that module to draw: the page is given it
// again, which is done after what asked for it before, and two frames pass.
const has = (win: Win, address: string) =>
  win.page.evaluate((address) => import(address).then(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())))), address);
const says = (win: Win) => win.page.locator("#skelpy-says").textContent();
// A kite of a name no other thing gives, put on the rack.
let kites = 0;
const add = async (win: Win, name = `kite-${++kites}-${Date.now() % 100000}`) => {
  await win.page.getByLabel("Kite").fill(name);
  await win.page.getByRole("button", { name: "Add" }).click();
  await win.page.locator("li .name", { hasText: name }).waitFor({ timeout: 4000 });
  return name;
};

// Each thing: what it is, and what it found wrong, or nothing.
type Thing = [string, (browser: Browser) => Promise<string | null>];
const window = async (browser: Browser, path: string, options: Parameters<typeof open>[2] = {}) => {
  const win = await open(browser, path, options);
  now().wins.push(win);
  return win;
};

const things: Thing[] = [
  [
    "a page says where it is, what its person reads, and that it is shown",
    async (browser) => {
      const win = await window(browser, "/");
      const hello = sent(win, "hello")[0];
      if (!hello) return "no hello";
      const languages = await win.page.evaluate(() => [...navigator.languages]);
      if (text(field(hello, "path")) !== "/") return `the path is ${text(field(hello, "path"))}`;
      if (items(field(hello, "trail")).length !== 0) return "a page opened fresh says a trail";
      if (JSON.stringify(items(field(hello, "languages")).map(text)) !== JSON.stringify(languages)) return "the languages are not the browser's";
      if (field(hello, "hidden") !== undefined) return "a page that is shown says it is hidden";
      // It has the modules of its screens, says so, and is sent what its screen holds and not what it is drawn with.
      if (JSON.stringify(field(hello, "modules")) !== JSON.stringify(vbool(true))) return "the page does not say it has the modules of its screens";
      // A page that opens fresh has nothing more to say of itself, and says nothing more.
      const more = (hello.t === "rec" ? hello.f : []).map(([name]) => name).filter((name) => !["k", "languages", "modules", "path"].includes(name));
      if (more.length !== 0) return `a page that opens fresh says ${more.join(", ")}, which it has nothing of`;
      const snap = got(win, "snap")[0];
      if (!snap || field(snap, "env") === undefined) return "the page is sent no screen";
      if (field(snap, "ui") !== undefined || field(snap, "pures") !== undefined) return "the page is sent the nodes of a screen it has the module of";
      if (win.sockets !== 1) return `${win.sockets} sockets`;
      if ((await heading(win)) !== "Rack") return "the screen is not drawn";
      const state = await kept(win);
      if (!state || state.depth !== 0 || state.trail.length !== 0 || state.inside !== 0) return "the browser keeps nothing with the address of a page opened fresh";
      return win.problems.length ? win.problems.join("; ") : null;
    },
  ],
  [
    "a page that is hidden as it opens says so",
    async (browser) => {
      const win = await window(browser, "/", { before: (win) => win.page.addInitScript(() => Object.defineProperty(document, "hidden", { get: () => true, configurable: true })) });
      return JSON.stringify(field(sent(win, "hello")[0]!, "hidden")) === JSON.stringify(vbool(true)) ? null : "a page that is hidden says it is shown";
    },
  ],
  [
    "a page says when it is hidden, and when it is shown again",
    async (browser) => {
      const win = await window(browser, "/");
      const show = (hidden: boolean) =>
        win.page.evaluate((hidden) => {
          Object.defineProperty(document, "hidden", { get: () => hidden, configurable: true });
          document.dispatchEvent(new Event("visibilitychange"));
        }, hidden);
      await show(true);
      if (!(await until(() => sent(win, "suspend").length === 1))) return "hidden, it says nothing";
      await show(false);
      if (!(await until(() => sent(win, "resume").length === 1))) return "shown again, it says nothing";
      return sent(win, "suspend").length === 1 ? null : "it says twice that it is hidden";
    },
  ],
  [
    "a call is sent with an id of the window's own, and what it changes is drawn",
    async (browser) => {
      const [one, other] = [await window(browser, "/"), await window(browser, "/")];
      const name = await add(one);
      await add(other);
      if (!(await until(async () => (await other.page.locator("li .name", { hasText: name }).count()) === 1))) return "another window is not drawn what the call changed";
      const [mine, theirs] = [sent(one, "call")[0]!, sent(other, "call")[0]!];
      const id = (call: Value) => text(field(call, "id"));
      if (!/^[0-9a-f]{32}-1$/.test(id(mine))) return `the id of the call is ${id(mine)}`;
      if (id(mine).split("-")[0] === id(theirs).split("-")[0]) return "two windows make their ids from one seed";
      if (text(field(mine, "field")) !== "") return "a call no one typed is named by an input";
      return (await one.page.getByLabel("Kite").inputValue()) === "" ? null : "the form is not cleared as its call commits";
    },
  ],
  [
    "a set of the state that changes is sent as what changed of it, which the page reads",
    async (browser) => {
      const [one, other] = [await window(browser, "/Winds"), await window(browser, "/Winds")];
      if ((await other.page.locator(".blown").textContent()) !== "1") return "the set is not drawn";
      await one.page.getByRole("button", { name: "Blow" }).click();
      if (!(await until(async () => (await other.page.locator(".bora").count()) === 1))) return "another window is not drawn what was put in the set";
      if ((await other.page.locator(".blown").textContent()) !== "2") return "the set is not drawn as it is after";
      // It was sent the wind that blew and not the winds, and read it: it asked for nothing whole.
      const changed = got(other, "patch").map((patch) => field(field(patch, "changed") ?? list([]), "blown"));
      const deltas = changed.filter((value): value is Value => value !== undefined);
      if (deltas.length !== 1 || kindOf(deltas[0]!) !== "delta") return "the set is not sent as what changed of it";
      return sent(other, "hello").length === 1 ? null : "the page asked for its screen whole";
    },
  ],
  [
    "the rows of a flow that change are sent as what changed of them, which the page reads",
    async (browser) => {
      const [one, other] = [await window(browser, "/"), await window(browser, "/")];
      const name = await add(one);
      const drawn = async () => (await other.page.locator("li .name", { hasText: name }).count()) === 1;
      if (!(await until(drawn))) return "another window is not drawn the row that came";
      // It was sent the row that came and not the rows, and read it: it asked for nothing whole.
      const changed = got(other, "patch").map((patch) => field(field(patch, "changed") ?? list([]), "rack"));
      const deltas = changed.filter((value): value is Value => value !== undefined);
      if (deltas.length !== 1 || kindOf(deltas[0]!) !== "delta") return "the rows are not sent as what changed of them";
      return sent(other, "hello").length === 1 ? null : "the page asked for its screen whole";
    },
  ],
  [
    "a call that is refused says why in the page",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByRole("button", { name: "Add" }).click();
      if (!(await until(async () => (await win.page.locator(".refused").count()) === 1))) return "the page does not say why";
      return (await win.page.locator(".refused").textContent()) === "a kite has a name" ? null : "the page says another reason";
    },
  ],
  [
    "a call that fails is said over the page, as a sentence",
    async (browser) => {
      const win = await window(browser, "/");
      const name = await add(win);
      await win.page.getByRole("button", { name: `Lengthen ${name}` }).click();
      if (!(await until(async () => (await says(win)) !== ""))) return "nothing is said";
      if ((await says(win)) !== english.forbidden) return `it says: ${await says(win)}`;
      await win.page.locator("#skelpy-says").click();
      if ((await says(win)) !== "") return "what is said stays when it is pressed";
      // A word this page has no sentence for, as one of a newer server, is said as a call that cannot be done.
      win.lost = (value) => kindOf(value) === "fail";
      await win.page.getByRole("button", { name: `Lengthen ${name}` }).click();
      if (!(await until(() => sent(win, "call").length === 3))) return "the second call is not made";
      const id = field(sent(win, "call")[2]!, "id")!;
      tell(win, rec({ k: vtext("fail"), id, failure: vtext("of_a_newer_server") }));
      if (!(await until(async () => (await says(win)) !== ""))) return "nothing is said of a word that has no sentence";
      return (await says(win)) === english.unavailable ? null : `of a word that has no sentence it says: ${await says(win)}`;
    },
  ],
  [
    "the sentences are asked for a second after the first screen, in the language of the page",
    async (browser) => {
      const win = await window(browser, "/", { clock: true });
      const asked = () => win.asked.filter((path) => path.startsWith("/says/"));
      // A language the page is given before that moment asks for nothing yet.
      tell(win, rec({ k: vtext("patch"), language: vtext("fr") }));
      await win.page.clock.runFor(900);
      await until(() => false, 150);
      if (asked().length !== 0) return "the sentences are asked for before a second passed";
      await win.page.clock.runFor(200);
      if (!(await until(() => asked().length === 1))) return "the sentences are not asked for";
      if (asked()[0] !== `${saysFrom}fr.json`) return `a page in fr asks for ${asked()[0]}`;
      // The language of the page changes: its sentences are asked for again, by the first part of its tag.
      tell(win, rec({ k: vtext("patch"), language: vtext("pt-BR") }));
      if (!(await until(() => asked().length === 2))) return "a page whose language changed keeps its sentences";
      if (asked()[1] !== `${saysFrom}pt.json`) return `a page in pt-BR asks for ${asked()[1]}`;
      if ((await win.page.evaluate(() => document.documentElement.lang)) !== "pt-BR") return "the page does not say its language";
      tell(win, rec({ k: vtext("patch"), language: vtext("DE") }));
      if (!(await until(() => asked().length === 3))) return "a page whose language changed again keeps its sentences";
      if (asked()[2] !== `${saysFrom}de.json`) return `a page in DE asks for ${asked()[2]}`;
      // A language that is no tag is no address: the sentences are those of a page of no language.
      const all = win.asked.length;
      tell(win, rec({ k: vtext("patch"), language: vtext("../../front") }));
      if (!(await until(() => win.asked.length > all))) return "a page of a language that is no tag asks for nothing";
      await until(() => false, 150);
      return win.asked.length === all + 1 && asked()[3] === `${saysFrom}any.json` ? null : `a page of a language that is no tag asks for ${win.asked.slice(all).join(", ")}`;
    },
  ],
  [
    "a sentence said before the sentences came waits for them",
    async (browser) => {
      const win = await window(browser, "/", { clock: true });
      tell(win, rec({ k: vtext("stays") }));
      if (!(await until(async () => (await says(win)) !== ""))) return "nothing is said of a screen that does not open";
      if ((await says(win)) !== english.page) return `it says: ${await says(win)}`;
      const asked = win.asked.filter((path) => path.startsWith("/says/"));
      return asked.join() === `${saysFrom}any.json` ? null : `a page of no language asks for ${asked.join()}`;
    },
  ],
  [
    "a call typed into an input is named by it",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByLabel("Wind").pressSequentially("n");
      if (!(await until(() => sent(win, "call").length === 1))) return "a letter typed calls nothing";
      await win.page.getByLabel("Wind").pressSequentially("e");
      if (!(await until(() => sent(win, "call").length === 2))) return "a second letter calls nothing";
      const named = sent(win, "call").map((call) => text(field(call, "field")));
      if (named[0] !== "input-1") return `the first is named ${named[0]}`;
      if (named[1] !== named[0]) return "a second call of the same input is named otherwise";
      return (await until(async () => (await win.page.locator(".sought").textContent()) === "ne")) ? null : "what was typed last is not what is kept";
    },
  ],
  [
    "what a window set is kept for the page loaded after it, once",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByLabel("Kite").fill("half a näme");
      await until(() => false, 100);
      tell(win, rec({ k: vtext("reload") }));
      if (!(await until(() => sent(win, "hello").length === 2, 6000))) return "the page is not loaded again";
      const again = field(sent(win, "hello")[1]!, "kept");
      if (text(field(again, "draft")) !== "half a näme") return "the page loaded again does not say what the one before had set";
      if (!(await until(async () => (await win.page.getByLabel("Kite").inputValue()) === "half a näme"))) return "what was typed is not shown again";
      await win.page.reload();
      if (!(await until(() => sent(win, "hello").length === 3, 6000))) return "the page is not loaded a third time";
      return field(field(sent(win, "hello")[2]!, "kept"), "draft") === undefined ? null : "what was kept for one page is given to the next too";
    },
  ],
  [
    "a value larger than a window keeps is not set",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByLabel("Kite").fill("short");
      await win.page.getByLabel("Kite").fill("x".repeat(70_000));
      if (!(await until(() => win.logged.some(([kind, said]) => kind === "error" && said.includes("draft is not set"))))) return "nothing is said in the console";
      if ((await win.page.locator(".draft").textContent()) !== "short") return "the page shows the value that was not set";
      await until(() => false, 150);
      return win.sockets === 1 ? null : "the server closed the window";
    },
  ],
  [
    "go writes the address after the one before, and back goes back in the browser too",
    async (browser) => {
      const win = await window(browser, "/?rack=1");
      if ((await where(win)) !== "/?rack=1") return `a page opened with a question is at ${await where(win)}`;
      const name = await add(win);
      await win.page.getByRole("button", { name: `Fly ${name}` }).click();
      if (!(await until(async () => (await heading(win)) === "Flight"))) return "the screen is not drawn";
      const at = await where(win);
      if (!at.startsWith("/Flight/") || at.includes("?")) return `the window is at ${at}`;
      const state = await kept(win);
      if (JSON.stringify(state) !== JSON.stringify({ inside: 0, depth: 1, trail: ["/"] }) && JSON.stringify(state) !== JSON.stringify({ depth: 1, trail: ["/"], inside: 0 })) return `the browser keeps ${JSON.stringify(state)}`;
      if ((await win.page.evaluate(() => document.activeElement?.textContent)) !== "Flight") return "the focus is not on the heading of the screen the window came to";
      await win.page.getByRole("button", { name: "Back" }).click();
      if (!(await until(async () => (await heading(win)) === "Rack"))) return "back draws nothing";
      if (!(await until(async () => (await where(win)) === "/?rack=1"))) return `after back the browser is at ${await where(win)}`;
      await until(() => false, 150);
      if (sent(win, "visit").length !== 0) return "a back of the window's own is asked of the server as a visit";
      await win.page.goForward();
      if (!(await until(() => sent(win, "visit").length === 1))) return "forward asks the server nothing";
      const visit = sent(win, "visit")[0]!;
      if (text(field(visit, "path")) !== at) return `forward asks for ${text(field(visit, "path"))}`;
      if (JSON.stringify(field(visit, "back")) !== JSON.stringify(vbool(false))) return "forward is said as a back";
      if (JSON.stringify(items(field(visit, "trail")).map(text)) !== JSON.stringify(["/"])) return "forward does not say the addresses before";
      return (await until(async () => (await heading(win)) === "Flight")) ? null : "forward draws nothing";
    },
  ],
  [
    "the browser's back asks the server for the screen it comes to",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen is not drawn";
      await win.page.goBack();
      if (!(await until(() => sent(win, "visit").length === 1))) return "back asks the server nothing";
      const visit = sent(win, "visit")[0]!;
      if (text(field(visit, "path")) !== "/" || JSON.stringify(field(visit, "back")) !== JSON.stringify(vbool(true))) return "back is not said as a back to where it comes";
      if (items(field(visit, "trail")).length !== 0) return "back says addresses before the first";
      if (!(await until(async () => (await heading(win)) === "Rack"))) return "back draws nothing";
      // The window is where the browser came to: the next screen is one place further than that.
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen is not drawn again";
      const state = await kept(win);
      if (state?.depth !== 1 || state.trail.join() !== "/") return `after a back of the browser, a screen further keeps ${JSON.stringify(state)}`;
      // A place of the same address, two screens before: it is another place, and the server is asked for it.
      await win.page.getByRole("button", { name: "Rack" }).click();
      if (!(await until(async () => (await kept(win))?.depth === 2))) return "the second screen further is not kept as such";
      await win.page.evaluate(() => history.go(-2));
      if (!(await until(() => sent(win, "visit").length === 2))) return "a move to a place of the same address, further back, asks the server nothing";
      const far = sent(win, "visit")[1]!;
      return text(field(far, "path")) === "/" && JSON.stringify(field(far, "back")) === JSON.stringify(vbool(true)) ? null : "the move further back is not said as a back";
    },
  ],
  [
    "a back the server refuses writes the address left again",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen is not drawn";
      const there = got(win, "snap").at(-1)!;
      // The server's answer to the back is lost, and in its place it says that the window stays where it was.
      win.lost = (value) => kindOf(value) === "snap";
      await win.page.goBack();
      if (!(await until(() => sent(win, "visit").length === 1))) return "back asks the server nothing";
      tell(win, put(there, "nav", vtext("restore")));
      if (!(await until(async () => (await where(win)) === "/Winds"))) return `the browser stays at ${await where(win)}`;
      const state = await kept(win);
      return state?.depth === 1 && state.trail.join() === "/" ? null : `the browser keeps ${JSON.stringify(state)}`;
    },
  ],
  [
    "a link to a part of the page is the same place",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByRole("link", { name: "The tail" }).click();
      if (!(await until(async () => (await kept(win))?.inside === 1))) return `the browser keeps ${JSON.stringify(await kept(win))}`;
      if ((await where(win)) !== "/#tail") return `the page is at ${await where(win)}`;
      await win.page.goBack();
      await until(() => false, 200);
      if (sent(win, "visit").length !== 0) return "a move between the parts of a page is asked of the server";
      if ((await kept(win))?.inside !== 0) return "the address before the part is kept as one after it";
      // A screen further, a part of it, and back: the browser goes back past the part, to where the server is.
      const name = await add(win);
      await win.page.getByRole("button", { name: `Fly ${name}` }).click();
      if (!(await until(async () => (await heading(win)) === "Flight"))) return "the screen is not drawn";
      await win.page.getByRole("link", { name: "The note" }).click();
      if (!(await until(async () => (await kept(win))?.inside === 1))) return `at the part of the second screen the browser keeps ${JSON.stringify(await kept(win))}`;
      await win.page.evaluate(() => (location.hash = "#top"));
      if (!(await until(async () => (await kept(win))?.inside === 2))) return `at a second part the browser keeps ${JSON.stringify(await kept(win))}`;
      await win.page.getByRole("button", { name: "Back" }).click();
      if (!(await until(async () => (await heading(win)) === "Rack"))) return "back draws nothing";
      if (!(await until(async () => (await where(win)) === "/"))) return `after back the browser is at ${await where(win)}`;
      await until(() => false, 150);
      if ((await kept(win))?.depth !== 0) return "back went to the part, and not past it";
      if (sent(win, "visit").length !== 0) return "a back of the window's own is asked of the server as a visit";
      // A screen opened from a part of the page is a place of its own: back comes to the part it was opened from.
      await win.page.getByRole("link", { name: "The tail" }).click();
      if (!(await until(async () => (await kept(win))?.inside === 1))) return "the part is not kept a second time";
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen opened from a part is not drawn";
      if ((await kept(win))?.inside !== 0) return "a screen opened from a part is kept as a part itself";
      await win.page.getByRole("button", { name: "Back" }).click();
      if (!(await until(async () => (await heading(win)) === "Rack"))) return "back from the screen opened from a part draws nothing";
      if (!(await until(async () => (await where(win)) === "/#tail"))) return `back from the screen opened from a part comes to ${await where(win)}`;
      // A browser that says a move to a part only as a change of part: it is the same place too.
      await win.page.evaluate(() => {
        history.pushState(null, "", "/#made");
        dispatchEvent(new HashChangeEvent("hashchange"));
      });
      return (await kept(win))?.inside === 2 ? null : "a part the browser says only as a change of part is not kept";
    },
  ],
  [
    "a back with no address before it in the browser writes the address where it is",
    async (browser) => {
      // The server went back further than the browser has addresses: as a window whose browser lost what it kept.
      const home = got(await window(browser, "/"), "snap")[0]!;
      const win = await window(browser, "/Winds");
      if ((await heading(win)) !== "Winds" || text(field(sent(win, "hello")[0]!, "path")) !== "/Winds") return "a page does not open at the screen of its address";
      const entries = await win.page.evaluate(() => history.length);
      tell(win, put(home, "nav", vtext("back")));
      if (!(await until(async () => (await heading(win)) === "Rack"))) return "back draws nothing";
      if ((await where(win)) !== "/") return `the browser is at ${await where(win)}`;
      if ((await win.page.evaluate(() => history.length)) !== entries) return "an address is written after the one the page opened at";
      return (await kept(win))?.depth === 0 ? null : `the browser keeps ${JSON.stringify(await kept(win))}`;
    },
  ],
  [
    "a page opened on a part of itself comes to it once its screen is drawn",
    async (browser) => {
      const small = (win: Win) => win.page.setViewportSize({ width: 400, height: 120 });
      const sight = (win: Win, part: string) => until(() => win.page.evaluate((part) => document.getElementById(part)!.getBoundingClientRect().top < innerHeight, part));
      const win = await window(browser, "/#tail", { before: small });
      if (!(await sight(win, "tail"))) return "the part is not in sight";
      if ((await where(win)) !== "/#tail") return `the page is at ${await where(win)}`;
      // Once: a screen drawn after leaves the page where its person moved it.
      await win.page.evaluate(() => scrollTo(0, 0));
      tell(win, put(got(win, "snap")[0]!, "view", vtext("0123456789abcdef")));
      if (!(await until(() => win.asked.includes("/screens/Rack.0123456789abcdef.js")))) return "the new version of the screen is not asked for";
      await until(() => false, 200);
      if ((await win.page.evaluate(() => scrollY)) !== 0) return "a screen drawn later comes to the part again";
      // A part whose name the address writes in another way, and one whose name is no such writing.
      if (!(await sight(await window(browser, "/#fil-%C3%A9tir%C3%A9", { before: small }), "fil-étiré"))) return "a part whose name the address writes otherwise is not in sight";
      if (!(await sight(await window(browser, "/#50%25", { before: small }), "50%25"))) return "a part whose name is what the address writes is not in sight";
      return (await sight(await window(browser, "/#100%", { before: small }), "100%")) ? null : "a part whose name is no writing of an address is not in sight";
    },
  ],
  [
    "a page loaded again says the addresses before its own, of which it keeps the last",
    async (browser) => {
      const trail = Array.from({ length: 64 }, (_, at) => `/Winds?${at}`);
      const win = await window(browser, "/", {
        before: (win) => win.page.addInitScript((trail) => history.state?.skelpy || history.replaceState({ other: 7, skelpy: { depth: 64, trail } }, ""), trail),
      });
      const said = items(field(sent(win, "hello")[0]!, "trail")).map(text);
      if (said.join() !== trail.join()) return "the page does not say the addresses the browser kept";
      const first = await kept(win);
      if (first?.depth !== 64 || first.inside !== 0) return `a place kept without its parts is kept as ${JSON.stringify(first)}`;
      if ((await win.page.evaluate(() => (history.state as { other?: number }).other)) !== 7) return "what another wrote beside the address is lost";
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen is not drawn";
      const state = await kept(win);
      if (state?.depth !== 65) return `it is ${state?.depth} places deep`;
      return state.trail.length === 64 && state.trail[63] === "/" && state.trail[0] === trail[1] ? null : "it keeps more addresses than a window says, or not the last";
    },
  ],
  [
    "what the browser kept that is no place of a window is not said",
    async (browser) => {
      for (const skelpy of [{ depth: 2, trail: "oops", inside: 0 }, { depth: "2", trail: [], inside: 0 }, { depth: 2, trail: [7], inside: 0 }]) {
        const win = await window(browser, "/", { before: (win) => win.page.addInitScript((skelpy) => history.state?.skelpy || history.replaceState({ skelpy }, ""), skelpy) });
        const hello = sent(win, "hello")[0]!;
        if (items(field(hello, "trail")).length !== 0) return `the page says a trail of ${JSON.stringify(skelpy)}`;
        if ((await kept(win))?.depth !== 0) return `the page keeps ${JSON.stringify(skelpy)}`;
      }
      return null;
    },
  ],
  [
    "the socket is opened again when it closes, later each time, and the page says again where it is",
    async (browser) => {
      const win = await window(browser, "/", { clock: true });
      const again = async (ms: number, sockets: number) => {
        await win.page.clock.runFor(ms - 2);
        await until(() => false, 60);
        if (win.sockets !== sockets - 1) return `a socket is opened before ${ms} ms`;
        await win.page.clock.runFor(4);
        return (await until(() => win.sockets === sockets, 1500)) ? null : `no socket is opened after ${ms} ms`;
      };
      win.away = true;
      await cut(win);
      await until(() => false, 80);
      // Each wait is twice the one before, from 200 ms up to 5 s, and half of 200 ms of what is left to chance.
      let sockets = 1;
      for (const ms of [300, 500, 900, 1700, 3300, 5100, 5100]) {
        const late = await again(ms, ++sockets);
        if (late) return late;
        await until(() => false, 60);
      }
      win.away = false;
      await win.page.clock.runFor(5104);
      if (!(await until(() => sent(win, "hello").length === 2))) return "the page does not say where it is to the server that is back";
      // A socket that opened starts the waits again.
      win.away = true;
      await cut(win);
      await until(() => false, 80);
      return again(300, sockets + 2);
    },
  ],
  [
    "a socket opened again says the version of the page in its address, as the first did",
    async (browser) => {
      const win = await window(browser, "/", { clock: true });
      await cut(win);
      await win.page.clock.runFor(310);
      if (!(await until(() => win.sockets === 2, 1500))) return "no socket is opened again";
      const [first, second] = win.opened.map((url) => new URL(url).search);
      if (!/^\?[0-9a-f]{16}$/.test(first ?? "")) return `the socket of the page is opened at ${win.opened[0]}`;
      return second === first ? null : `the socket is opened again at ${win.opened[1]}`;
    },
  ],
  [
    "a call made while the server is lost is made when it is back",
    async (browser) => {
      const win = await window(browser, "/", { clock: true });
      win.away = true;
      await cut(win);
      await until(() => false, 80);
      const name = `kite-late-${Date.now() % 100000}`;
      await win.page.getByLabel("Kite").fill(name);
      await win.page.getByRole("button", { name: "Add" }).click();
      win.away = false;
      await win.page.clock.runFor(304);
      if (!(await until(() => sent(win, "hello").length === 2))) return "the page does not open its socket again";
      if (!(await until(async () => (await win.page.locator("li .name", { hasText: name }).count()) === 1))) return "the call is not made";
      // The call is answered to the form that made it, which is cleared as it commits.
      if (!(await until(async () => (await win.page.getByLabel("Kite").inputValue()) === ""))) return "the call made while the server was lost is not answered";
      return win.problems.length ? win.problems.join("; ") : null;
    },
  ],
  [
    "a window says which answers it heard a second after it heard one",
    async (browser) => {
      const win = await window(browser, "/", { clock: true });
      const name = `kite-heard-${Date.now() % 100000}`;
      await win.page.getByLabel("Kite").fill(name);
      await win.page.getByRole("button", { name: "Add" }).click();
      if (!(await until(() => got(win, "ok").length === 1))) return "the call is not answered";
      await win.page.clock.runFor(900);
      await until(() => false, 60);
      if (sent(win, "heard").length !== 0) return "it says so at once";
      await win.page.clock.runFor(200);
      if (!(await until(() => sent(win, "heard").length === 1))) return "it does not say so";
      await win.page.clock.runFor(2000);
      await until(() => false, 60);
      if (sent(win, "heard").length !== 1) return "it says so again";
      // An answer heard after that is said a second after it, in its turn.
      await win.page.getByLabel("Kite").fill(`${name}-2`);
      await win.page.getByRole("button", { name: "Add" }).click();
      if (!(await until(() => got(win, "ok").length === 2))) return "the second call is not answered";
      await win.page.clock.runFor(1100);
      return (await until(() => sent(win, "heard").length === 2)) ? null : "it does not say that it heard a second answer";
    },
  ],
  [
    "a server that asks says where the page is again",
    async (browser) => {
      const win = await window(browser, "/");
      tell(win, rec({ k: vtext("again") }));
      return (await until(() => sent(win, "hello").length === 2)) ? null : "the page says nothing";
    },
  ],
  [
    "a message that does not read is said in the console, and the page goes on",
    async (browser) => {
      const win = await window(browser, "/");
      give(win, Buffer.from([255, 1, 2]));
      if (!(await until(() => win.logged.some(([kind, said]) => kind === "error" && said.includes("did not read"))))) return "nothing is said in the console";
      await add(win);
      return null;
    },
  ],
  [
    "the program says where the focus goes",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByRole("button", { name: "Find" }).click();
      return (await until(() => win.page.evaluate(() => document.activeElement?.closest("label")?.textContent?.trim() === "Wind"))) ? null : "the focus is not on the input of that name";
    },
  ],
  [
    "the program gives the person a file",
    async (browser) => {
      const win = await window(browser, "/", {
        before: (win) =>
          win.page.addInitScript(() => {
            const revoke = URL.revokeObjectURL.bind(URL);
            const made = window as unknown as { revoked: number };
            made.revoked = 0;
            URL.revokeObjectURL = (address) => ((made.revoked += 1), revoke(address));
          }),
      });
      await win.page.getByLabel("Wind").fill("mistral");
      if (!(await until(async () => (await win.page.locator(".sought").textContent()) === "mistral"))) return "the wind is not kept";
      const [file] = await Promise.all([win.page.waitForEvent("download", { timeout: 2500 }).catch(() => null), win.page.getByRole("button", { name: "List" }).click()]);
      if (!file) return "no file is given";
      if (file.suggestedFilename() !== "kites.txt") return `the file is named ${file.suggestedFilename()}`;
      const path = await file.path();
      if (readFileSync(path, "utf8") !== "mistral") return "the file holds another text";
      if ((await win.page.locator("a[download]").count()) !== 0) return "the link of the file stays in the page";
      return (await until(() => win.page.evaluate(() => (window as unknown as { revoked: number }).revoked === 1))) ? null : "the address of the file is kept";
    },
  ],
  [
    "the program says where the window goes",
    async (browser) => {
      const win = await window(browser, "/");
      const name = await add(win);
      await win.page.getByRole("button", { name: `Send up ${name}` }).click();
      if (!(await until(async () => (await heading(win)) === "Flight"))) return "the screen is not drawn";
      if (!(await until(async () => (await win.page.locator(".flown").textContent()) === `${name} on 30 m of line`))) return "the screen is not given what it opens with";
      return (await where(win)).startsWith("/Flight/") ? null : `the window is at ${await where(win)}`;
    },
  ],
  [
    "a screen sent again where the window is keeps what is drawn, and a new version of it is drawn again with the focus where it was",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.getByLabel("Kite").fill("a long name");
      await win.page.evaluate(() => {
        const input = document.querySelector<HTMLInputElement>("#app input")!;
        input.focus();
        input.setSelectionRange(2, 6);
        document.querySelector<HTMLElement>("#app h1")!.dataset.mark = "kept";
      });
      await until(() => false, 100);
      const here = got(win, "snap")[0]!;
      const marked = () => win.page.evaluate(() => document.querySelector<HTMLElement>("#app h1")?.dataset.mark === "kept");
      const modules = () => win.asked.filter((path) => path.startsWith("/screens/Rack.")).length;
      const before = modules();
      tell(win, here);
      await until(() => false, 150);
      if (!(await marked())) return "the same screen at the same place is drawn again";
      if (modules() !== before) return "the module of the screen that is drawn is asked for again";
      tell(win, put(here, "view", vtext("0123456789abcdef")));
      if (!(await until(async () => !(await marked())))) return "a new version of the screen is not drawn";
      if (!win.asked.includes("/screens/Rack.0123456789abcdef.js")) return "the new version is not asked for at its address";
      const focus = await win.page.evaluate(() => {
        const input = document.activeElement as HTMLInputElement | null;
        return input?.closest("label")?.textContent?.trim() === "Kite" ? [input.selectionStart, input.selectionEnd, input.value] : null;
      });
      if (!focus) return "the focus is not on the control of the same value";
      if (JSON.stringify(focus) !== JSON.stringify([2, 6, "a long name"])) return `the control holds ${JSON.stringify(focus)}`;
      // A screen the window came to is drawn anew once: sent again where the window is, it keeps what is drawn too.
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen the window goes to is not drawn";
      await win.page.evaluate(() => (document.querySelector<HTMLElement>("#app h2")!.dataset.mark = "kept"));
      tell(win, got(win, "snap").at(-1)!);
      await until(() => false, 150);
      return (await win.page.evaluate(() => document.querySelector<HTMLElement>("#app h2")?.dataset.mark === "kept")) ? null : "a screen the window came to is drawn again each time it is sent";
    },
  ],
  [
    "each message is taken in its order, also while the module of a screen is on its way",
    async (browser) => {
      const win = await window(browser, "/");
      const name = await add(win);
      win.slow.add("Flight");
      await win.page.getByRole("button", { name: `Fly ${name}` }).click();
      if (!(await until(() => win.waiting.has("Flight")))) return "the module of the screen is not asked for";
      // The screen after it comes while its module does not: a second window's doing is not needed, the server is told here.
      win.now!.server.send(Buffer.from(encode(rec({ k: vtext("go"), name: vtext("Winds"), args: list([]) }))));
      if (!(await until(() => got(win, "snap").length === 3))) return "the server does not send the second screen";
      // The page has taken the second screen, and has its module: one that did not wait for the first screen has
      // drawn the second by now, however long each took.
      if (!(await taken(win))) return "the page does not take what it is given";
      await has(win, `/screens/Winds.${text(field(got(win, "snap")[2]!, "view"))}.js`);
      if ((await heading(win)) === "Winds") return "the screen that came second is drawn before the first";
      win.waiting.get("Flight")!();
      if (!(await until(async () => (await heading(win)) === "Winds"))) return `the window shows ${await heading(win)}`;
      // And the module of the first screen has come, and what waited for it was drawn.
      await has(win, win.asked.find((path) => path.startsWith("/screens/Flight."))!);
      return (await heading(win)) === "Winds" ? null : "the screen that came first is drawn last";
    },
  ],
  [
    "sentences that do not come leave the word, and are asked for again",
    async (browser) => {
      // The first time the network fails, the second an answer comes that is not theirs, the third they come.
      let round = 0;
      const win = await window(browser, "/", {
        clock: true,
        before: (win) =>
          win.page.route(/\/says\//, (route) => {
            round += 1;
            if (round === 1) return route.abort();
            if (round === 2) return route.fulfill({ status: 503, contentType: "application/json", body: '{"page":"of a proxy","unavailable":"of a proxy"}' });
            return route.fallback();
          }),
      });
      for (const said of ["page", "page", english.page]) {
        tell(win, rec({ k: vtext("stays") }));
        if (!(await until(async () => (await says(win)) !== ""))) return "nothing is said";
        if ((await says(win)) !== said) return `it says: ${await says(win)}, and not: ${said}`;
        await win.page.locator("#skelpy-says").click();
      }
      return round === 3 ? null : `the sentences are asked for ${round} times`;
    },
  ],
  [
    "the sentences of a language the page is no more in are not taken",
    async (browser) => {
      // Those of the first language come after those of the second were asked for.
      const late: { go?: () => void } = {};
      const win = await window(browser, "/", {
        clock: true,
        before: (win) =>
          win.page.route(/\/says\/\w+\/pt\.json$/, async (route) => {
            await new Promise<void>((go) => (late.go = go));
            await route.fallback();
          }),
      });
      tell(win, rec({ k: vtext("patch"), language: vtext("pt") }));
      await win.page.clock.runFor(1100);
      if (!(await until(() => late.go !== undefined))) return "the sentences are not asked for";
      tell(win, rec({ k: vtext("patch"), language: vtext("de") }));
      if (!(await until(() => win.asked.includes(`${saysFrom}de.json`)))) return "the sentences of the second language are not asked for";
      await until(() => false, 150);
      late.go!();
      await until(() => false, 150);
      tell(win, rec({ k: vtext("stays") }));
      if (!(await until(async () => (await says(win)) !== ""))) return "nothing is said";
      return (await says(win)) === german.page ? null : `it says: ${await says(win)}`;
    },
  ],
  [
    "a call whose message is more than the server reads fails in the page",
    async (browser) => {
      // The time of the page stands still, so the sentences are not there yet however long the browser takes to
      // write sixty thousand letters: the page asks for them, and says the sentence and not its word.
      const win = await window(browser, "/", { clock: true });
      await win.page.getByLabel("Kite").fill("x".repeat(60_000));
      await until(() => false, 100);
      await win.page.getByRole("button", { name: "Shout" }).click();
      if (!(await until(async () => (await says(win)) !== ""))) return "nothing is said";
      if ((await says(win)) !== english.unavailable) return `it says: ${await says(win)}`;
      if (sent(win, "call").length !== 0) return "the call is sent";
      return win.sockets === 1 && win.problems.length === 0 ? null : `the window is closed, or: ${win.problems.join("; ")}`;
    },
  ],
  [
    "the ids of a window's calls are made of sixteen bytes the browser draws",
    async (browser) => {
      const drawn = () =>
        Object.defineProperty(crypto, "getRandomValues", {
          value: (bytes: Uint8Array) => {
            bytes.forEach((_, at) => (bytes[at] = at));
            return bytes;
          },
        });
      const win = await window(browser, "/", { before: (win) => win.page.addInitScript(drawn) });
      await add(win);
      const id = text(field(sent(win, "call")[0]!, "id"));
      return id === "000102030405060708090a0b0c0d0e0f-1" ? null : `the id of the call is ${id}`;
    },
  ],
  [
    "what a person does is said at once, and not with the next thing the window says",
    async (browser) => {
      // The time of the page stands still: nothing is said because a moment passed.
      const win = await window(browser, "/", { clock: true });
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(() => sent(win, "go").length === 1))) return "where the window goes is not said";
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen is not drawn";
      await win.page.getByLabel("Calm").fill("no");
      if (!(await until(() => sent(win, "assign").length === 1))) return "a value the others see is not said as it is set";
      await win.page.getByRole("button", { name: "Back" }).click();
      return (await until(() => sent(win, "back").length === 1)) ? null : "that the window goes back is not said";
    },
  ],
  [
    "a browser that keeps nothing for a page opens it, and loads it again",
    async (browser) => {
      const keepsNothing = () =>
        Object.defineProperty(window, "sessionStorage", {
          get() {
            throw new DOMException("denied", "SecurityError");
          },
        });
      const win = await window(browser, "/", { before: (win) => win.page.addInitScript(keepsNothing) });
      await win.page.getByLabel("Kite").fill("kept nowhere");
      await until(() => false, 100);
      tell(win, rec({ k: vtext("reload") }));
      if (!(await until(() => sent(win, "hello").length === 2, 6000))) return "the page is not loaded again";
      return field(field(sent(win, "hello")[1]!, "kept"), "draft") === undefined ? null : "the page says what no browser kept";
    },
  ],
  [
    "an address another wrote in the browser's history is asked of the server",
    async (browser) => {
      const win = await window(browser, "/");
      await win.page.evaluate(() => {
        history.pushState({ theirs: true }, "", "/Winds");
        history.pushState({ theirs: true }, "", "/elsewhere");
        history.back();
      });
      if (!(await until(() => sent(win, "visit").length === 1))) return "the server is asked nothing";
      const visit = sent(win, "visit")[0]!;
      if (text(field(visit, "path")) !== "/Winds") return `the server is asked for ${text(field(visit, "path"))}`;
      if ((await where(win)) !== "/Winds") return `the address is written over: ${await where(win)}`;
      return (await until(async () => (await heading(win)) === "Winds")) ? null : "the screen of that address is not drawn";
    },
  ],
  [
    "a screen that takes the place of the one before is written over its address",
    async (browser) => {
      const winds = got(await window(browser, "/Winds"), "snap")[0]!;
      const win = await window(browser, "/");
      const entries = await win.page.evaluate(() => history.length);
      tell(win, put(winds, "nav", vtext("replace")));
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen is not drawn";
      if ((await where(win)) !== "/Winds") return `the browser is at ${await where(win)}`;
      return (await win.page.evaluate(() => history.length)) === entries ? null : "an address is written after the one before";
    },
  ],
  [
    "a place the server says is new is written after the one before, also at the same address",
    async (browser) => {
      const win = await window(browser, "/");
      const entries = await win.page.evaluate(() => history.length);
      tell(win, put(got(win, "snap")[0]!, "nav", vtext("push")));
      if (!(await until(async () => (await kept(win))?.depth === 1))) return `the browser keeps ${JSON.stringify(await kept(win))}`;
      return (await win.page.evaluate(() => history.length)) === entries + 1 ? null : "no address is written after the one before";
    },
  ],
  [
    "a back that comes to another address than the browser kept puts it right",
    async (browser) => {
      const winds = got(await window(browser, "/Winds"), "snap")[0]!;
      const win = await window(browser, "/");
      const name = await add(win);
      await win.page.getByRole("button", { name: `Fly ${name}` }).click();
      if (!(await until(async () => (await heading(win)) === "Flight"))) return "the screen is not drawn";
      tell(win, put(winds, "nav", vtext("back")));
      if (!(await until(async () => (await heading(win)) === "Winds"))) return "the screen the server went back to is not drawn";
      if (!(await until(async () => (await where(win)) === "/Winds"))) return `the browser is at ${await where(win)}`;
      await until(() => false, 150);
      if (sent(win, "visit").length !== 0) return "the back is asked of the server as a visit";
      return (await kept(win))?.depth === 0 ? null : `the browser keeps ${JSON.stringify(await kept(win))}`;
    },
  ],
  [
    "the same screen at another address is drawn anew",
    async (browser) => {
      const win = await window(browser, "/");
      const [one, other] = [await add(win), await add(win)];
      await win.page.getByRole("button", { name: `Fly ${other}` }).click();
      if (!(await until(async () => (await heading(win)) === "Flight"))) return "the screen is not drawn";
      const flight = sent(win, "go")[0]!;
      await win.page.getByRole("button", { name: "Back" }).click();
      if (!(await until(async () => (await heading(win)) === "Rack"))) return "back draws nothing";
      await win.page.getByRole("button", { name: `Fly ${one}` }).click();
      if (!(await until(async () => (await win.page.locator(".flown").textContent())?.startsWith(one) === true))) return "the screen of the first kite is not drawn";
      await win.page.getByLabel("Note").fill("of the first kite");
      // The window goes to the screen of the other kite: the same module, at another address.
      win.now!.server.send(Buffer.from(encode(rec({ k: vtext("go"), name: vtext("Flight"), args: field(flight, "args")! }))));
      if (!(await until(async () => (await win.page.locator(".flown").textContent())?.startsWith(other) === true))) return "the screen of the other kite is not drawn";
      if ((await win.page.getByLabel("Note").inputValue()) !== "") return "what was typed at one address is shown at the other";
      return (await win.page.evaluate(() => document.activeElement?.textContent)) === "Flight" ? null : "the focus is not on the heading of the screen the window came to";
    },
  ],
  [
    "where a person went while the server is lost is asked when it is back",
    async (browser) => {
      const win = await window(browser, "/", { clock: true });
      win.away = true;
      await cut(win);
      await until(() => false, 80);
      await win.page.getByRole("button", { name: "Winds" }).click();
      win.away = false;
      await win.page.clock.runFor(304);
      if (!(await until(() => sent(win, "hello").length === 2))) return "the page does not open its socket again";
      return (await until(async () => (await heading(win)) === "Winds")) ? null : "the window does not go where its person went";
    },
  ],
  [
    "a screen whose module does not come leaves the page taking what comes after",
    async (browser) => {
      const win = await window(browser, "/", { before: (win) => win.page.route(/\/screens\/Winds\./, (route) => route.abort()) });
      await win.page.getByRole("button", { name: "Winds" }).click();
      if (!(await until(() => got(win, "snap").length === 2))) return "the server sends no screen";
      await until(() => false, 150);
      tell(win, rec({ k: vtext("again") }));
      return (await until(() => sent(win, "hello").length === 2)) ? null : "the page takes no message after it";
    },
  ],
  [
    "the window is told which effects still wait to be delivered",
    async (browser) => {
      const win = await window(browser, "/");
      const seeking = () => win.page.locator(".seeking").count();
      if ((await seeking()) !== 0) return "an effect that waits for nothing is shown as waiting";
      tell(win, rec({ k: vtext("patch"), open: list([vtext("seek")]) }));
      if (!(await until(async () => (await seeking()) === 1))) return "an effect whose messages are not all delivered is not shown as waiting";
      tell(win, rec({ k: vtext("patch"), open: list([]) }));
      return (await until(async () => (await seeking()) === 0)) ? null : "an effect whose messages were delivered is shown as waiting still";
    },
  ],
  [
    "a socket that opened before the module of the page came is heard from its start",
    async (browser) => {
      const win = await window(browser, "/", { before: (win) => win.slow.add("front"), draws: false });
      if (!(await until(() => win.waiting.has("front") && win.now !== null, 6000))) return "the page opens no socket before its module is there";
      // The server speaks first, to a page that has no module yet.
      tell(win, rec({ k: vtext("again") }));
      await until(() => false, 200);
      if (sent(win, "hello").length !== 0) return "a page with no module says where it is";
      win.waiting.get("front")!();
      if (!(await until(() => sent(win, "hello").length === 2))) return `the page says where it is ${sent(win, "hello").length} times: once as its socket opened, and once as it was asked`;
      return (await until(async () => (await heading(win)) === "Rack")) ? null : "the screen is not drawn";
    },
  ],
];

let browser: Browser | null = null;
const run = async ([, thing]: Thing, url: string, mistake: Mistake | null = null, joined = false): Promise<string | null> => {
  const held: Doing = { url, mistake, joined, wins: [] };
  try {
    return await doing.run(held, () => thing(browser!));
  } catch (err) {
    return err instanceof Error ? err.message.split("\n")[0]! : String(err);
  } finally {
    for (const win of held.wins) await win.context.close().catch(() => {});
  }
};

try {
  browser = await engine.launch();
  for (const thing of things) {
    const wrong = await run(thing, first);
    report.check(wrong ? `${thing[0]}: ${wrong}` : thing[0], wrong === null);
  }
  // Each thing again on the page as the server sends it: its module joined of the sources, with what no screen
  // reaches left out and each name written short (crates/skelpy-front/src/link.rs), and the module of each screen.
  if (!report.failed) {
    const wrong: string[] = [];
    // On a server of its own: each window is a new person to it, and a server takes so many new people of one
    // address in an hour.
    const again = await serve();
    for (const thing of things) {
      const why = await run(thing, again, null, true);
      if (why !== null) wrong.push(`${thing[0]}: ${why}`);
    }
    report.check(`each of ${things.length} things is so of the page as the server sends it, its modules joined and their names written short`, wrong.length === 0);
    for (const what of wrong) console.log(`  ${what}`);
  }
  // Each mistake is made, and the thing it names is done again: it must say so. Several are made at a time, each on
  // a server of its own, so what the thing of one writes is not what the thing of another reads.
  if (!report.failed) {
    const { mistakes } = (await import(pathToFileURL(join(root, "conformance", "compiled", "connection-mistakes.js")).href)) as { mistakes: Mistake[] };
    const source = readFileSync(join(sources, MISTAKEN), "utf8");
    const unsaid: string[] = [];
    const left = [...mistakes];
    const make = async (url: string) => {
      for (let mistake = left.shift(); mistake; mistake = left.shift()) {
        const thing = things.find(([name]) => name === mistake!.said);
        if (source.split(mistake.from).length !== 2) unsaid.push(`${mistake.what}: its text is in ${MISTAKEN} ${source.split(mistake.from).length - 1} times, and not once`);
        else if (!thing) unsaid.push(`${mistake.what}: no thing is named ${mistake.said}`);
        else if ((await run(thing, url, mistake)) === null) unsaid.push(mistake.what);
      }
    };
    const others = await Promise.all(Array.from({ length: TOGETHER - 1 }, serve));
    await Promise.all([first, ...others].map(make));
    report.check(`each of ${mistakes.length} mistakes made on purpose in the connection is said by the thing it names`, mistakes.length > 0 && unsaid.length === 0);
    for (const what of unsaid) console.log(`  not said: ${what}`);
  }
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? (err.stack ?? err.message) : String(err));
} finally {
  for (const server of servers) server.kill();
  rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
}
process.exit(report.failed ? 1 : 0);
