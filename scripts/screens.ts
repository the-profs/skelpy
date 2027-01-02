// Holds the compiled screens of Skelpy Front to the window of today (docs/design/compiled.md, "The screens"). Each
// program of `examples/` and `projects/` is built, `skelpy build`, and served by `skelpy dev`, and a person does
// things in the window of today. After each thing, a window of today opened at the same place must be the page the
// compiled screen is when it is given the same values: once drawn whole, in a page that held nothing, and once in a
// page that was kept from the thing before and is told what the screen shows now. The values are those the server
// sent the window of today, read from its socket.
//
// What a person does by hand that asks nothing of a server, a button that changes a value the window keeps or a
// text typed into a field, is done after a thing in the window of today that just opened and in the compiled page
// drawn whole, which must be the same page again. What a person does that asks a server is held by the screens side
// by side (compare/pages/check.ts).
//
// Under `SKELPY_SERVES=built` the server is the one the build made, whose page is the compiled one where every screen
// of the program is compiled: the page such a server draws through its connection must then be the page the compiled
// screen is when it is given the same values. What asks nothing of a server, the window's own things and the
// mistakes, is done on `skelpy dev` alone.
//
// The same pages are then drawn from the sources, each screen a module of its own as `skelpy-compiled screens`
// writes it, and each mistake of `conformance/compiled/mistakes.js` is made on purpose in a source: a page must then
// be another than the window of today's, or this script holds that rule no more.
// It needs Playwright (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository, and the
// tool, built (`cargo build --release -p skelpy-compiled`, or SKELPY_COMPILED).
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import type { Server } from "node:http";
import { DatabaseSync } from "node:sqlite";
import { tmpdir } from "node:os";
import { basename, dirname, extname, join, normalize } from "node:path";
import { pathToFileURL } from "node:url";
import type { Browser, BrowserContext, Page } from "playwright";
import { built as onBuilt, loadBrowser, reporter, skelpyCommand, startServer, until } from "./lib/dev.ts";
import { unheld } from "./lib/names.ts";

const root = join(import.meta.dirname, "..");
const report = reporter();

// What a person does in the window of today, and says after each thing, which is when the pages are held together.
// With what is said may go what a hand does then that asks nothing of a server: a button pressed, by its name, or a
// text typed into a field, by its label.
type Hand = { press: string } | { type: [label: string, text: string] };
type Told = (did: string, hands?: Hand[]) => Promise<void>;
type Program = {
  file: string;
  before?: (copy: string) => void;
  env?: Record<string, string>;
  does: (actor: Page, told: Told, url: string) => Promise<void>;
  // The compiled screens no window of this script comes to, each with why.
  unseen?: Record<string, string>;
};

const sees = (page: Page, text: string) => page.getByText(text).first().waitFor({ timeout: 5000 });
const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).first().click();

const programs: Program[] = [
  {
    file: "examples/life/life.sky",
    async does(actor, told) {
      await told("the board as it starts");
      await actor.getByRole("button", { name: "4, 4", exact: true }).click();
      await sees(actor, "6 cells are alive");
      await told("a cell is turned over");
      await press(actor, "Next");
      await sees(actor, "Generation 1");
      await told("a generation later");
    },
  },
  {
    file: "examples/signup/signup.sky",
    async does(actor, told) {
      await told("nobody joined");
      await actor.getByLabel("Email").fill("ada@example.com");
      await actor.getByLabel("Email").press("Enter");
      await sees(actor, "1 joined");
      await told("an address joined");
    },
  },
  {
    file: "examples/stock/stock.sky",
    async does(actor, told) {
      // What is left, and how many there would be, which a pure of the page says before anyone buys.
      await sees(actor, "then 4");
      await told("five are left", [{ press: "details" }]);
      await press(actor, "buy");
      await sees(actor, "then 3");
      await told("one was bought");
    },
  },
  {
    file: "examples/rooms/rooms.sky",
    async does(actor, told) {
      await actor.getByLabel("Title").fill("Reading room");
      await press(actor, "Open");
      await sees(actor, "Reading room: 1 seats");
      await actor.getByLabel("Title").fill("Workshop");
      await press(actor, "Open");
      await sees(actor, "Workshop: 1 seats");
      await press(actor, "See Workshop");
      await sees(actor, "Room Workshop");
      await told("the seats of the second room");
      await press(actor, "Back");
      await press(actor, "See Reading room");
      await sees(actor, "Room Reading room");
      await told("the seats of the first room");
    },
    unseen: { Desk: "it is open to the operator alone, who is no window of `skelpy dev`" },
  },
  {
    file: "examples/register/register.sky",
    async does(actor, told, url) {
      await told("a register of no order");
      await actor.goto(`${url}/Detail`);
      await sees(actor, "detail");
      await told("the detail, opened by its address");
    },
  },
  {
    file: "projects/booking/booking.sky",
    async does(actor, told, url) {
      await told("an evening with no slot");
      command(url, "open_slot", "21:00", "6");
      command(url, "open_slot", "19:00", "4");
      await sees(actor, "19:00: 4 seats");
      await told("the operator opened two slots");
      await actor.getByLabel("Name").fill("Ada");
      await actor.getByLabel("Phone").fill("555 0101");
      await press(actor, "book");
      await sees(actor, "Ada: 2 guests, Confirmed");
      await told("two seats were booked");
      await press(actor, "cancel");
      await sees(actor, "Ada: 2 guests, Cancelled");
      await told("the booking was cancelled");
      await press(actor, "forget me");
      await actor.getByText("Ada: 2 guests").waitFor({ state: "detached" });
      await told("the person was forgotten");
    },
  },
  {
    file: "projects/courses/courses.sky",
    // The registry is the school's database: made here from registry.sql, as its owner would.
    before(copy) {
      const db = new DatabaseSync(join(dirname(copy), "registry.db"));
      db.exec(readFileSync(join(dirname(copy), "registry.sql"), "utf8"));
      db.close();
    },
    env: { COURSES_DB: "registry.db" },
    async does(actor, told, url) {
      await told("no course is open");
      const number = ((await actor.getByText(/^Your number: /).textContent()) ?? "").replace("Your number: ", "").trim();
      const course = command(url, "catalog.open_course", "Spanish A1", number);
      command(url, "seats.add_seats", course, "1");
      await sees(actor, "Spanish A1: 1 seats left");
      await told("the office opened a course, and its teacher sees it");
      await actor.getByLabel("Your name").fill("Ada");
      await press(actor, "enrol");
      await sees(actor, "Ada: Admitted");
      await told("the teacher enrolled, and is in the class");
      await press(actor, "give 8");
      await sees(actor, "marked 8");
      await told("a mark was given");
      await press(actor, "withdraw");
      await sees(actor, "Ada: Withdrawn");
      await told("the place was withdrawn");
    },
  },
  {
    file: "projects/teams/teams.sky",
    async does(actor, told) {
      await told("a person in no company");
      await actor.getByLabel("New company").fill("Acme");
      await press(actor, "make");
      await actor.getByRole("heading", { name: "Acme" }).waitFor({ timeout: 5000 });
      await told("a company was made, which has no project");
      for (const title of ["Rockets", "Lanterns"]) {
        await actor.getByLabel("New project").fill(title);
        await press(actor, "add");
        await sees(actor, title);
      }
      await told("two projects were added");
      await press(actor, "finish");
      await sees(actor, "done");
      await told("the first project is done");
      await press(actor, "your companies");
      await actor.getByRole("heading", { name: "Your companies" }).waitFor({ timeout: 5000 });
      await told("back at the companies, which are one");
      await press(actor, "open");
      await actor.getByRole("heading", { name: "Acme" }).waitFor({ timeout: 5000 });
      await told("the company opened again");
    },
  },
  {
    // The edges of what a page draws, which the programs above do not come to.
    file: "conformance/compiled/page/page.sky",
    async does(actor, told) {
      const first = (label: string) => actor.locator("tr:first-child", { hasText: label }).waitFor({ timeout: 5000 });
      // On an empty shelf the button that names what is sought waits on a jar, and does nothing.
      await told("an empty shelf", [{ press: "name it" }, { press: "upside" }]);
      await press(actor, "stock");
      await sees(actor, "6 left");
      // A lid is lifted in a row of the flow and in one of a list the view writes, which is then turned over: the
      // lid stays with its word. What is sought is named, and then typed.
      await told("six jars were put on it", [{ press: "lid of Plum" }, { press: "lid of plum" }, { press: "best jam" }, { press: "upside" }, { press: "name it" }, { type: ["Find", "a <jar> & its lid"] }, { press: "lid of Plum" }]);
      await press(actor, "turn");
      await first("Onion");
      await told("the shelf is read from its other end");
      await press(actor, "front");
      await first("Plum");
      await told("the last jar was put first");
      await press(actor, "mend");
      await sees(actor, "the prize is a medal");
      await told("what the jars said was taken back, and the prize is another");
      await press(actor, "thin");
      await sees(actor, "3 left");
      // What is typed in a field that binds nothing is an event of its own, which is not a click.
      await told("the jars at the odd places went, and the shelf is a thin one", [{ press: "lid of Lime" }, { type: ["Nudge", "n"] }]);
      await press(actor, "pear");
      await sees(actor, "a thin shelf, in pear");
      await told("the motto is another, which each row and the other side say");
      await press(actor, "forget me");
      await actor.getByText("tastes of Honey").first().waitFor({ state: "detached" });
      await told("the keeper was forgotten");
      await press(actor, "clear");
      await sees(actor, "0 left");
      await told("an empty shelf again, with no heading and no prize");
      await press(actor, "mend");
      await sees(actor, "the prize is a medal");
      await told("a prize on an empty shelf", [{ press: "name it" }]);
      await press(actor, "plain");
      await sees(actor, "Nothing is written here.");
      await told("a screen with no name of its own");
      await press(actor, "pear");
      await actor.getByRole("heading", { name: "Pears" }).waitFor({ timeout: 5000 });
      await told("a heading came, which names the page");
      await press(actor, "shelf");
      await sees(actor, "0 left");
      await press(actor, "labels");
      await actor.getByRole("heading", { name: "Labels" }).waitFor({ timeout: 5000 });
      await told("the labels, a screen named by its title");
      await press(actor, "mend");
      await until(async () => (await actor.title()).endsWith("in quince"), 5000);
      await told("the title says the motto of now");
      // The screen that asks the engine: what the compiler does not take in each place an expression may be, and sums
      // that leave the numbers JavaScript holds, drawn with an empty shelf and with one that is full.
      await press(actor, "shelf");
      await sees(actor, "0 left");
      await press(actor, "stock");
      await sees(actor, "6 left");
      await press(actor, "asked");
      await sees(actor, "9007199254740992 is one more");
      await told("a screen that asks the engine", [{ press: "seek the motto" }, { press: "one more" }, { press: "turn it" }, { press: "lid of PLUM" }, { type: ["Seek", "plum"] }, { press: "turn it" }]);
      await press(actor, "near");
      await sees(actor, "2 is one more");
      await told("a number the page adds to itself", [{ press: "one more" }, { press: "turn it" }]);
      await press(actor, "near");
      await sees(actor, "9007199254740992 is one more");
      await told("a number that is the engine's again");
      await press(actor, "pear");
      await actor.getByText("2 is one more").waitFor({ state: "hidden" });
      await told("a paragraph the engine hides");
      await press(actor, "mend");
      await sees(actor, "the prize is a medal");
      await told("another motto and another prize", [{ press: "seek the motto" }]);
    },
  },
];

// The programs none of whose screens is compiled yet are built too, so that what is left is counted whole.
const others = ["examples/bistro/bistro.sky", "examples/notes/notes.sky"];

// The screens the compiler does not take yet, which are the window's of today. Each goes from this list as the
// compiler takes what it holds (docs/design/compiled.md, "The screens").
const left = ["bistro Home", "notes Page", "rooms Rooms"];

// The server of each program this script started, by its address: the operator of a program is its own command, run
// on the folder the server runs in.
const folders = new Map<string, { copy: string; env: Record<string, string> }>();
function command(url: string, ...args: string[]): string {
  const { copy, env } = folders.get(url)!;
  const [program, ...before] = skelpyCommand();
  const out = spawnSync(program!, [...before, "call", copy, ...args], { encoding: "utf8", env: { ...process.env, ...env } });
  if (out.status !== 0) throw new Error(`${args[0]} failed: ${out.stderr}`);
  return out.stdout.trim().split("\n").at(-1)!;
}

// The tool that writes the screens of a program each as a module that reads the sources.
const tool = process.env.SKELPY_COMPILED ?? join(root, "target", "release", process.platform === "win32" ? "skelpy-compiled.exe" : "skelpy-compiled");

// A program built in a copy of its folder: the folder of what was built, the screens that were compiled, and the
// folder of the same screens as modules apart, which read the sources at `/sources`.
type Built = { dist: string; apart: string; compiled: string[]; all: string[]; clear: () => void };
function built(file: string): Built {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-screens-"));
  cpSync(dirname(join(root, file)), dir, { recursive: true });
  const [program, ...before] = skelpyCommand();
  const made = spawnSync(program!, [...before, "build", basename(file), "--host"], { cwd: dir, encoding: "utf8" });
  if (made.status !== 0) throw new Error(`skelpy build ${file} failed: ${made.stdout}${made.stderr}`);
  const screens = readdirSync(join(dir, "dist", "screens"));
  // What a screen gives the engine, `Home.e.js`, is beside the screen.
  const named = (ending: string) => screens.filter((name) => name.endsWith(ending) && !name.endsWith(".e.js")).map((name) => name.slice(0, -ending.length));
  const apart = join(dir, "dist", "apart");
  mkdirSync(apart);
  const wrote = spawnSync(tool, ["screens", join(dir, basename(file)), apart, "/sources"], { encoding: "utf8" });
  if (wrote.status !== 0) throw new Error(`skelpy-compiled screens ${file} failed: ${wrote.stderr || wrote.error}`);
  return { dist: join(dir, "dist"), apart, compiled: named(".js"), all: named(".bin"), clear: () => rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }) };
}

// What a page shows: its elements with their attributes and what a control holds, its texts, the name of its tab,
// and what the window says over it. A comment and a text of nothing are how a page was made, and are not compared.
const shape = `(() => {
  const walk = (node) => {
    const out = []
    let text = ''
    const said = () => {
      if (text) out.push(text)
      text = ''
    }
    for (const child of node.childNodes) {
      if (child.nodeType === 3) text += child.data
      if (child.nodeType !== 1) continue
      said()
      const attributes = [...child.attributes].map((one) => one.name + '=' + JSON.stringify(one.value)).sort()
      const control = ['input', 'textarea', 'select'].includes(child.localName) ? { holds: child.value, checked: child.checked === true } : {}
      out.push({ tag: child.localName, space: child.namespaceURI, attributes, ...control, children: walk(child) })
    }
    said()
    return out
  }
  return JSON.stringify({ page: walk(document.getElementById('app')), tab: document.title, says: document.getElementById('skelpy-says').textContent }, null, 1)
})()`;

// A window of a page given frames of a socket of today, read with the bytes of a value as the sources say them: a
// screen sent whole is drawn, or told what it shows when the window is at it, and a change is taken. What a hand
// does is given among them, as the text of a `Hand`, and is done in the page as a person does it.
const holds = `
const named = (el) => (el.getAttribute('aria-label') ?? el.textContent).replace(/\\s+/g, ' ').trim()
const done = (app, hand) => {
  if (hand.press !== undefined) {
    const button = [...app.querySelectorAll('button')].find((el) => named(el) === hand.press)
    if (!button) throw new Error('no button is named ' + hand.press)
    button.click()
  } else {
    const field = [...app.querySelectorAll('input, textarea')].find((el) => named(el.labels?.[0] ?? el) === hand.type[0])
    if (!field) throw new Error('no field is labelled ' + hand.type[0])
    field.value = hand.type[1]
    field.dispatchEvent(new Event('input', { bubbles: true }))
  }
}
const holds = (front, screens, to) => {
  let w = null
  let shown = ''
  let stops = []
  // What the window waited for last, which came.
  let came = null
  const opened = () => {
    came = null
    w = front.open(document.getElementById('app'), {}, document.getElementById('skelpy-says'))
    const { x } = w
    w.x = (stop) => {
      x(stop)
      // What waits for the engine is drawn once that came, or stops then.
      if (!stop.halts?.call) stops.push(stop)
    }
  }
  // The engine came, where the screen asked for it. A part that read a value which waited for it was drawn again once
  // that value was there, and did not stop.
  const answered = async () => {
    while (w.comes !== came) {
      const waited = w.comes
      await waited
      came = waited
      stops = stops.filter((stop) => !stop.halts)
    }
  }
  return {
    async given(frames) {
      const app = document.getElementById('app')
      if (!w) opened()
      for (const frame of frames) {
        if (frame[0] === '{') {
          done(app, JSON.parse(frame))
          await answered()
          continue
        }
        const said = decode(Uint8Array.from(atob(frame), (letter) => letter.charCodeAt(0)))
        if (said.k === 'snap') {
          const place = said.path || said.screen
          if (place === shown) w.show(to(said.env))
          else w.screen(await import(screens + said.screen + '.js'), [], to(said.env))
          shown = place
        } else if (said.k === 'patch') {
          for (const name in said.changed) if (said.changed[name]?.k === 'delta') throw new Error('a window that just opened was sent what changed of ' + name + ', and not it whole')
          w.take(to(said.changed))
        }
        await answered()
      }
      return stops.splice(0).map((stop) => stop.message)
    },
    gone() {
      if (w) w.close()
      w = null
    },
  }
}
`;

// What a page of what `skelpy build` wrote is driven by: the values are given to the window as values of the kinds
// the joined module holds.
const driver = `
import * as joined from '/front.js'
import { decode } from '/sources/codec.js'
import * as kinds from '/sources/kinds.js'
${holds}
const to = (v) => {
  if (v === kinds.FORGOTTEN) return joined.FORGOTTEN ?? v
  if (v === kinds.SEALED) return joined.SEALED ?? v
  if (Array.isArray(v)) return v.map(to)
  if (v === null || typeof v !== 'object') return v
  const kind = Object.getPrototypeOf(v)
  const out = Object.create(kind === null ? null : (joined[v.constructor.name] ?? v.constructor).prototype)
  for (const name of Reflect.ownKeys(v)) out[name] = to(v[name])
  return out
}
const built = holds(joined, '/screens/', to)
export const given = (frames) => built.given(frames)
`;

// What a page of the sources is driven by, each screen a module apart. The moments of a program, each the frames a
// window of today was sent, are given one after the other to a window that is kept, and then each to a window of
// its own in a page put back to what it was, which is then given what a hand did: what the page shows after each,
// and what stopped in it.
const sourced = `
import * as front from '/sources/front.js'
import { decode } from '/sources/codec.js'
${holds}
const title = document.title
const shaped = () => ${shape}
export async function replayed(moments) {
  const out = []
  const kept = holds(front, '/apart/', (v) => v)
  for (const { frames } of moments) {
    const stops = await kept.given(frames)
    out.push({ kept: shaped(), stops })
  }
  kept.gone()
  for (const [at, { frames, hands }] of moments.entries()) {
    document.getElementById('app').replaceChildren()
    document.getElementById('skelpy-says').textContent = ''
    document.title = title
    const whole = holds(front, '/apart/', (v) => v)
    out[at].stops.push(...(await whole.given(frames)))
    out[at].whole = shaped()
    out[at].stops.push(...(await whole.given(hands)))
    out[at].handed = shaped()
    whole.gone()
  }
  return out
}
`;

// What a window holds that a page drawn from values does not show (conformance/compiled/window.js), asked of the
// sources in a page.
const things = `
import * as front from '/sources/front.js'
import * as kinds from '/sources/kinds.js'
import * as values from '/sources/values.js'
import { kept } from '/window.js'
export const held = () => kept(front, kinds, values)
`;
const window = readFileSync(join(root, "conformance", "compiled", "window.js"), "utf8");

// A mistake made on purpose in a source of what a page is drawn with: a text of the source, and what takes its place.
type Mistake = { what: string; from: string; to: string };
const sources = join(root, "crates", "skelpy-front", "js");
const MISTAKEN = "front.js";
let mistaken: Mistake | null = null;

// What was built of a program and the sources the drivers read, as a site of this machine. While a mistake is made,
// the source it is made in is sent with it.
function site(made: Built, title: string): Promise<{ server: Server; url: string }> {
  const kinds: Record<string, string> = { ".js": "text/javascript", ".wasm": "application/wasm" };
  const scripts: Record<string, string> = { "/driver.js": driver, "/apart.js": sourced, "/things.js": things, "/window.js": window };
  const server = createServer((request, response) => {
    const asked = new URL(request.url ?? "/", "http://localhost").pathname;
    // The engine is no source: what asks it there is given the one beside what was built.
    const from = asked === "/sources/engine.wasm" ? [made.dist, "/engine.wasm"] : asked.startsWith("/sources/") ? [sources, asked.slice("/sources".length)] : asked.startsWith("/apart/") ? [made.apart, asked.slice("/apart".length)] : [made.dist, asked];
    const path = normalize(join(from[0]!, from[1]!));
    if (scripts[asked]) {
      response.writeHead(200, { "content-type": "text/javascript" });
      response.end(scripts[asked]);
    } else if (path.startsWith(from[0]!) && kinds[extname(path)] && existsSync(path)) {
      response.writeHead(200, { "content-type": kinds[extname(path)], "cache-control": "no-store" });
      const held = readFileSync(path);
      response.end(mistaken && asked === `/sources/${MISTAKEN}` ? held.toString("utf8").replace(mistaken.from, () => mistaken!.to) : held);
    } else {
      response.writeHead(200, { "content-type": "text/html" });
      response.end(`<!doctype html><title>${title}</title><div id="app"></div><p id="skelpy-says" role="alert"></p>`);
    }
  });
  return new Promise((done) =>
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      done({ server, url: `http://127.0.0.1:${typeof address === "object" && address ? address.port : 0}/` });
    }),
  );
}

// What a page shows once it shows the same twice.
async function settled(page: Page): Promise<string> {
  let shown = "";
  const still = async () => {
    const before = shown;
    shown = (await page.evaluate(shape)) as string;
    return shown === before && (await page.locator("#app > *").count()) > 0;
  };
  for (let times = 0; times < 2; ) {
    if (!(await until(still, 8000))) break;
    await page.waitForTimeout(120);
    times = (await still()) ? times + 1 : 0;
  }
  return shown;
}

// A window of today opened where another is: what it shows, the frames its socket was sent by then, and what it
// shows once a person did there what the hands say.
async function today(context: BrowserContext, address: string, problems: string[], hands: Hand[]): Promise<{ shown: string; frames: string[]; handed: string }> {
  const page = await context.newPage();
  const sent: string[] = [];
  page.on("websocket", (socket) => socket.on("framereceived", ({ payload }) => typeof payload !== "string" && sent.push(Buffer.from(payload).toString("base64"))));
  page.on("pageerror", (err) => problems.push(`the window of today: ${err.message}`));
  await page.goto(address);
  const shown = await settled(page);
  const frames = [...sent];
  for (const hand of hands) {
    if ("press" in hand) await page.getByRole("button", { name: hand.press, exact: true }).first().click();
    else await page.getByLabel(hand.type[0], { exact: true }).fill(hand.type[1]);
  }
  const handed = hands.length ? await settled(page) : shown;
  await page.close();
  return { shown, frames, handed };
}

// The frames given to a compiled page: what it shows then, and what stopped in it.
async function compiled(page: Page, frames: string[]): Promise<{ shown: string; stops: string[] }> {
  const stops = (await page.evaluate(async (frames) => (await import("/driver.js" as string)).given(frames), frames)) as string[];
  return { shown: (await page.evaluate(shape)) as string, stops };
}

function apart(want: string, got: string): string {
  const [a, b] = [want.split("\n"), got.split("\n")];
  let at = 0;
  while (at < a.length && a[at] === b[at]) at++;
  const around = (lines: string[]) => lines.slice(Math.max(0, at - 4), at + 6).join("\n");
  return `  from line ${at + 1}, today:\n${around(a)}\n  compiled:\n${around(b)}`;
}

// The moments of a program: after each thing its person did, the frames a window of today was sent and what it
// showed. And the site its compiled pages are read from, which stays until the mistakes are made.
type Moment = { did: string; frames: string[]; shown: string; hands: string[]; handed: string };
type Held = { name: string; url: string; moments: Moment[]; left: string[]; close: () => void };

// The moments given to a page of the sources: nothing when the page shows at each what the window of today showed,
// kept through them and drawn whole, and else what is apart, which a page that throws or does not end is too.
async function replay(pages: BrowserContext, url: string, moments: Moment[]): Promise<string | null> {
  const page = await pages.newPage();
  const errors: string[] = [];
  page.on("pageerror", (err) => errors.push(err.message));
  type Drawn = { kept: string; whole: string; handed: string; stops: string[] }[];
  try {
    await page.goto(url);
    const late = new Promise<null>((done) => setTimeout(() => done(null), 15000));
    const given = moments.map(({ frames, hands }) => ({ frames, hands }));
    const drawn = await Promise.race([page.evaluate(async (given) => (await import("/apart.js" as string)).replayed(given) as Drawn, given), late]);
    if (drawn === null) return "the page does not end";
    if (errors.length) return errors[0]!;
    for (const [at, moment] of moments.entries()) {
      const one = drawn[at]!;
      if (one.stops.length) return `${moment.did}: a part stopped: ${one.stops[0]}`;
      if (one.kept !== moment.shown) return `${moment.did}, the page that was kept\n${apart(moment.shown, one.kept)}`;
      if (one.whole !== moment.shown) return `${moment.did}, the page drawn whole\n${apart(moment.shown, one.whole)}`;
      if (one.handed !== moment.handed) return `${moment.did}, the page after the hands\n${apart(moment.handed, one.handed)}`;
    }
    return null;
  } catch (err) {
    return err instanceof Error ? err.message : String(err);
  } finally {
    // A page that does not end does not close either: it goes with its browser.
    await Promise.race([page.close(), new Promise((done) => setTimeout(done, 2000))]).catch(() => {});
  }
}

// The things a window holds that a page does not show, asked in a page of a site: how many there are, and those
// that are not held, which a page that throws or does not end is too.
async function asked(pages: BrowserContext, url: string): Promise<{ things: number; failed: string[] }> {
  const page = await pages.newPage();
  const errors: string[] = [];
  page.on("pageerror", (err) => errors.push(err.message));
  type Kept = { things: number; failed: string[] };
  try {
    await page.goto(url);
    const late = new Promise<null>((done) => setTimeout(() => done(null), 15000));
    const kept = await Promise.race([page.evaluate(async () => (await import("/things.js" as string)).held() as Kept), late]);
    if (kept === null) return { things: 0, failed: ["the page does not end"] };
    return { things: kept.things, failed: [...kept.failed, ...errors] };
  } catch (err) {
    return { things: 0, failed: [err instanceof Error ? err.message : String(err)] };
  } finally {
    await Promise.race([page.close(), new Promise((done) => setTimeout(done, 2000))]).catch(() => {});
  }
}

async function held(browser: Browser, program: Program): Promise<Held> {
  const name = basename(program.file, ".sky");
  const made = built(program.file);
  const dev = await startServer(program.file, program.before, { folder: true, env: program.env });
  folders.set(dev.url, { copy: join(dev.dir, basename(program.file)), env: program.env ?? {} });
  const title = (await (await fetch(dev.url)).text()).match(/<title>([^<]*)<\/title>/)?.[1] ?? "";
  const { server, url } = await site(made, title);
  const seen = new Set<string>();
  const problems: string[] = [];
  const moments: Moment[] = [];
  const close = () => {
    server.close();
    made.clear();
  };
  try {
    const person = await browser.newContext();
    const actor = await person.newPage();
    actor.on("pageerror", (err) => problems.push(`the window of today: ${err.message}`));
    const pages = await browser.newContext();
    const kept = await pages.newPage();
    for (const page of [kept]) page.on("pageerror", (err) => problems.push(`a compiled page: ${err.message}`));
    await kept.goto(url);
    await actor.goto(dev.url);
    await actor.locator("#app > *").first().waitFor({ state: "attached", timeout: 8000 });
    await program.does(
      actor,
      async (did, hands = []) => {
        const now = await today(person, actor.url(), problems, hands);
        const screen = screenOf(now.frames);
        if (!made.compiled.includes(screen)) return;
        seen.add(screen);
        const moment = { did, ...now, hands: hands.map((hand) => JSON.stringify(hand)) };
        moments.push(moment);
        const whole = await pages.newPage();
        whole.on("pageerror", (err) => problems.push(`a compiled page: ${err.message}`));
        await whole.goto(url);
        const [drawn, told] = [await compiled(whole, now.frames), await compiled(kept, now.frames)];
        const stops = [...drawn.stops, ...told.stops];
        report.check(`${name}, ${did}: ${screen}, compiled and drawn whole, is the page of the window of today`, drawn.shown === now.shown);
        if (drawn.shown !== now.shown) console.log(apart(now.shown, drawn.shown));
        report.check(`${name}, ${did}: and so is the page that was kept and told what changed`, told.shown === now.shown);
        if (told.shown !== now.shown) console.log(apart(now.shown, told.shown));
        if (hands.length) {
          const after = await compiled(whole, moment.hands);
          stops.push(...after.stops);
          const byHand = hands.map((hand) => ("press" in hand ? hand.press : `${hand.type[0]}: ${hand.type[1]}`)).join(", ");
          report.check(`${name}, ${did}: and so is the page drawn whole after what a hand did there (${byHand})`, after.shown === now.handed && now.handed !== "");
          if (after.shown !== now.handed) console.log(apart(now.handed, after.shown));
        }
        await whole.close();
        if (stops.length) report.fail(`${name}, ${did}: a part of ${screen} stopped: ${[...new Set(stops)].join("; ")}`);
      },
      dev.url,
    );
    const unseen = made.compiled.filter((screen) => !seen.has(screen) && !program.unseen?.[screen]);
    report.check(`${name}: each compiled screen a window comes to was drawn beside the window of today`, unseen.length === 0 && seen.size > 0);
    if (unseen.length) console.log(`  never drawn: ${unseen.join(", ")}`);
    const sourced = await replay(pages, url, moments);
    report.check(`${name}: the same pages drawn from the sources, each screen a module apart, are those of the window of today`, sourced === null);
    if (sourced !== null) console.log(`  ${sourced}`);
    if (problems.length) report.fail(`${name}: ${[...new Set(problems)].join("\n")}`);
    // What was written for a browser of this program: the modules `skelpy build` wrote, and the module of the page
    // as its built server sends it.
    written.set(`${name}/front.js`, readFileSync(join(made.dist, "front.js"), "utf8"));
    const asks = join(made.dist, "engine.js");
    if (existsSync(asks)) written.set(`${name}/engine.js`, readFileSync(asks, "utf8"));
    for (const screen of made.compiled) written.set(`${name}/screens/${screen}.js`, readFileSync(join(made.dist, "screens", `${screen}.js`), "utf8"));
    const served = (await (await fetch(dev.url)).text()).match(/<script type="module" src="([^"]+)"/)?.[1];
    if (served) written.set(`${name}/served/front.js`, await (await fetch(new URL(served, dev.url))).text());
    await person.close();
    await pages.close();
  } catch (err) {
    close();
    throw err;
  } finally {
    dev.stop();
  }
  return { name, url, moments, left: made.all.filter((screen) => !made.compiled.includes(screen)).map((screen) => `${name} ${screen}`), close };
}

// The screen a window that opened was sent whole, by the name its frame says.
const { decode } = (await import(pathToFileURL(join(root, "crates", "skelpy-front", "js", "codec.js")).href)) as { decode: (bytes: Uint8Array) => { k?: string; screen?: string } };
function screenOf(frames: string[]): string {
  for (const frame of frames) {
    const said = decode(Buffer.from(frame, "base64"));
    if (said.k === "snap") return said.screen ?? "";
  }
  return "";
}

const engine = await loadBrowser();
const programsHeld: Held[] = [];
// Each module written for a browser, by the program and its place.
const written = new Map<string, string>();
try {
  const browser = await engine.launch();
  const uncompiled: string[] = [];
  for (const program of programs) {
    try {
      const one = await held(browser, program);
      programsHeld.push(one);
      uncompiled.push(...one.left);
    } catch (err) {
      report.fail(`${basename(program.file, ".sky")}: ${err instanceof Error ? (err.stack ?? err.message) : String(err)}`);
    }
  }
  for (const file of others) {
    const made = built(file);
    uncompiled.push(...made.all.filter((screen) => !made.compiled.includes(screen)).map((screen) => `${basename(file, ".sky")} ${screen}`));
    made.clear();
  }
  uncompiled.sort();
  report.check(`the screens the compiler leaves to the window of today are the ${left.length} this script says`, uncompiled.join(", ") === left.join(", "));
  // The linker writes each name of a module's own short, by the words alone: a name it took wrongly is one that
  // nothing holds, which TypeScript, reading the modules as a browser does, says.
  const nameless = unheld(written);
  report.check(`the ${written.size} modules written for a browser, joined and their names written short, say no name that nothing holds`, written.size > 0 && nameless.length === 0);
  for (const line of nameless.slice(0, 12)) console.log(`  ${line}`);
  if (uncompiled.join(", ") !== left.join(", ")) console.log(`  left: ${uncompiled.join(", ")}`);

  if (!onBuilt) {
    // What a page does not show is asked of the window itself.
    const pages = await browser.newContext();
    const site = programsHeld[0]?.url ?? "";
    const kept = await asked(pages, site);
    report.check(`a window holds the ${kept.things} things that a page drawn from values does not show`, kept.things > 0 && kept.failed.length === 0);
    for (const what of kept.failed) console.log(`  not held: ${what}`);

    // Each mistake is made: the window is asked, and then the pages of the programs are drawn again until one is
    // another than today's.
    const { drawn: mistakes } = (await import(pathToFileURL(join(root, "conformance", "compiled", "mistakes.js")).href)) as { drawn: Mistake[] };
    const source = readFileSync(join(sources, MISTAKEN), "utf8");
    const unsaid: string[] = [];
    for (const mistake of mistakes) {
      if (source.split(mistake.from).length !== 2) {
        unsaid.push(`${mistake.what}: its text is in ${MISTAKEN} ${source.split(mistake.from).length - 1} times, and not once`);
        continue;
      }
      mistaken = mistake;
      let said = (await asked(pages, site)).failed.length > 0;
      for (const one of programsHeld) {
        if (said) break;
        said = (await replay(pages, one.url, one.moments)) !== null;
      }
      if (!said) unsaid.push(mistake.what);
    }
    mistaken = null;
    report.check(`each of ${mistakes.length} mistakes made on purpose in what a page is drawn with is said by a page or by the window`, mistakes.length > 0 && unsaid.length === 0);
    for (const what of unsaid) console.log(`  not said: ${what}`);
  }
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? (err.stack ?? err.message) : String(err));
}
for (const one of programsHeld) one.close();
process.exit(report.failed ? 1 : 0);
