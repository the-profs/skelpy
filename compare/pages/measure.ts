// The screens side by side, measured (docs/compare.md): one side of a program, in Chromium, on servers that hold
// nothing, and one line of JSON of what was measured.
//
//   node compare/pages/measure.ts <program> <side>      a side as compare/pages/sides.ts says it
//
// What is measured:
//   - of booking, a click that changes only the page, by the time of two thousand of them;
//   - a change one window makes and the others show: the frames a watching window is sent for it, the time from the
//     click until the others had painted it, and, in changes of their own, the time the main thread of each of them
//     spent on it;
//   - of teams, a screen of a hundred rows painted when its window comes to it, and the time its main thread spent;
//   - a first visit, and a visit by one who came a moment before: what the network carried, how much there is once
//     it is unpacked, the first frames of the socket, and when the first screen was painted, as the browser says it
//     (first-contentful-paint);
//   - the same two visits on a phone's network and processor: 1.6 Mbit/s down, 750 kbit/s up, 150 ms added to each
//     request, and the processor four times slower, which is how Lighthouse tries a page for a phone;
//   - the memory of the process of a tab at its first screen, beside that of a tab that shows nothing.
//
// The time a main thread spent is the browser's own count of it (Performance.getMetrics, the time of its tasks on
// the processor, less that of the commands of these tools), over a span the change is in, less the same span with
// no change: script, style, layout, and paint, whatever the page is written with, and nothing is added to the page
// to count it.
//
// PAGES_VISITS is how many times each visit is made (7), PAGES_PHONE how many on the phone's network (3),
// PAGES_WINDOWS how many windows are open through the changes (8), and PAGES_TRIPS how many changes of each kind are
// timed, and as many again are counted for their work (20), after PAGES_WARM that are neither (5).
import { readFileSync } from "node:fs";
import type { Browser, BrowserContext, CDPSession, Page } from "playwright";
import { loadBrowser } from "../../scripts/lib/dev.ts";
import { numberOf, press, problems, programs, sees, sidesOf } from "./sides.ts";
import type { Program, Side } from "./sides.ts";

const env = (name: string, or: number) => Number(process.env[name] ?? or);
const VISITS = env("PAGES_VISITS", 7);
const PHONE = env("PAGES_PHONE", 3);
const WINDOWS = env("PAGES_WINDOWS", 8);
const TRIPS = env("PAGES_TRIPS", 20);
const WARM = env("PAGES_WARM", 5);
// How long the main threads are counted for a change, which is painted everywhere well within it.
const SPAN = 150;

// A phone's network and processor, as Lighthouse says them.
const phone = { offline: false, latency: 150, downloadThroughput: (1.6 * 1024 * 1024) / 8, uploadThroughput: (750 * 1024) / 8 };
const SLOWER = 4;

// What a page is given before any script of its own runs. It notes when the first screen is drawn and painted, and
// of its socket the frames that came; and it waits for a text, saying when the page showed it and when the browser
// had painted it, by the clock of this machine. A page changes itself as the frame comes, or at the browser's next
// animation frame, which is when a change is painted either way: so a change is painted at the end of the animation
// frame it was made in, or of the one after it. While `quiet` is set nothing is noted, and the page is as it would
// be with none of this: that is when the work of its main thread is counted.
function instrument(): void {
  type Found = { changed: number; painted: number };
  const noted = { paint: 0, drawn: 0, quiet: false, frames: [] as unknown[], look: undefined as ((framed: boolean) => void) | undefined, found: undefined as Promise<Found> | undefined };
  Object.assign(window, { noted });
  new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) if (entry.name === "first-contentful-paint") noted.paint = entry.startTime;
  }).observe({ type: "paint", buffered: true });
  const drawn = new MutationObserver(() => {
    if (!document.querySelector("#app main button")) return;
    noted.drawn = performance.now();
    drawn.disconnect();
  });
  drawn.observe(document, { childList: true, subtree: true });
  // A message a task posts is taken when the task has ended, with all it left to do at once.
  const after = (then: () => void) => {
    const channel = new MessageChannel();
    channel.port1.onmessage = then;
    channel.port2.postMessage(0);
  };
  const Socket = WebSocket;
  window.WebSocket = class extends Socket {
    constructor(url: string | URL, protocols?: string | string[]) {
      super(url, protocols);
      this.addEventListener("message", (event) => {
        if (!noted.quiet) noted.frames.push(event.data);
      });
    }
  };
  const frame = requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (callback) =>
    frame((time) => {
      try {
        callback(time);
      } finally {
        noted.look?.(true);
      }
    });
  Object.assign(window, {
    // The text is looked for without its spaces, which the frameworks do not all leave between two elements.
    shows: (text: string) => document.getElementById("app")!.textContent!.replace(/\s+/g, "").includes(text.replace(/\s+/g, "")),
    awaits: (text: string) => {
      const awaited = text.replace(/\s+/g, "");
      const app = document.getElementById("app")!;
      noted.found = new Promise((found) => {
        const look = (framed: boolean) => {
          const changed = performance.timeOrigin + performance.now();
          if (!app.textContent!.replace(/\s+/g, "").includes(awaited)) return;
          seen.disconnect();
          noted.look = undefined;
          const painted = () => after(() => found({ changed, painted: performance.timeOrigin + performance.now() }));
          if (framed) painted();
          else frame(painted);
        };
        const seen = new MutationObserver(() => look(false));
        seen.observe(app, { childList: true, subtree: true, characterData: true, attributes: true });
        noted.look = look;
      });
    },
    // The bytes of the frames that came since this was last asked.
    framed: () => {
      const sizes = noted.frames.map((data) => (typeof data === "string" ? new TextEncoder().encode(data).length : ((data as ArrayBuffer).byteLength ?? (data as Blob).size)));
      noted.frames = [];
      return sizes;
    },
  });
}
type Found = { changed: number; painted: number };
type Noted = { paint: number; drawn: number; quiet: boolean; found: Promise<Found> };
declare const noted: Noted;
declare const shows: (text: string) => boolean;
declare const awaits: (text: string) => void;
declare const framed: () => number[];

// The middle of some values: of an even number of them, the mean of the two in the middle.
function middle(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const half = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[half]! : (sorted[half - 1]! + sorted[half]!) / 2;
}
const round = (value: number, digits = 1) => Number(value.toFixed(digits));
const now = () => performance.timeOrigin + performance.now();
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

// What a page is waited for, which comes or stops the measure saying what did not.
async function within<T>(ms: number, what: string, coming: Promise<T>): Promise<T> {
  let late: NodeJS.Timeout | undefined;
  const never = new Promise<never>((_, stop) => (late = setTimeout(() => stop(new Error(`${what} did not come in ${ms} ms`)), ms)));
  try {
    return await Promise.race([coming, never]);
  } finally {
    clearTimeout(late);
  }
}

// A window shows a text, its spaces aside, or the measure stops.
const showing = (page: Page, text: string) => page.waitForFunction((awaited) => shows(awaited), text, { timeout: 10_000 });

// One visit: what the network carried for it, by the kind of each thing asked for, the first frames of its socket,
// and when the screen was painted.
type Asked = { kind: string; coding: string; carried: number; unpacked: number; kept: boolean };
type Visit = { asked: Asked[]; frames: number[]; paint: number; drawn: number };

async function visit(context: BrowserContext, url: string, slowed: boolean): Promise<Visit> {
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  await cdp.send("Network.enable");
  if (slowed) {
    await cdp.send("Network.emulateNetworkConditions", phone);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: SLOWER });
  }
  // What was asked for, and of it what has not ended yet: a socket is no request here, and is counted by its frames.
  const asked = new Map<string, Asked>();
  const out = new Set<string>();
  const kept = new Set<string>();
  cdp.on("Network.requestWillBeSent", ({ requestId }) => void out.add(requestId));
  cdp.on("Network.requestServedFromCache", ({ requestId }) => {
    kept.add(requestId);
    const one = asked.get(requestId);
    if (one) one.kept = true;
  });
  cdp.on("Network.responseReceived", ({ requestId, type, response }) => {
    const coding = String(response.headers["content-encoding"] ?? response.headers["Content-Encoding"] ?? "");
    const kind = response.url.endsWith(".wasm") ? "WebAssembly" : type;
    asked.set(requestId, { kind, coding, carried: 0, unpacked: 0, kept: kept.has(requestId) || Boolean(response.fromDiskCache || response.fromPrefetchCache) });
  });
  cdp.on("Network.dataReceived", ({ requestId, dataLength }) => {
    const one = asked.get(requestId);
    if (one) one.unpacked += dataLength;
  });
  cdp.on("Network.loadingFinished", ({ requestId, encodedDataLength }) => {
    out.delete(requestId);
    const one = asked.get(requestId);
    if (one) one.carried = encodedDataLength;
  });
  cdp.on("Network.loadingFailed", ({ requestId, errorText }) => {
    out.delete(requestId);
    problems.push(`${url}: a request failed, ${errorText}`);
  });
  await page.goto(url, { waitUntil: "commit" });
  await page.waitForFunction(() => noted.paint > 0 && noted.drawn > 0, undefined, { timeout: 120_000 });
  const times = await page.evaluate(() => ({ paint: noted.paint, drawn: noted.drawn }));
  // All that was asked for by then ends, so its bytes are counted whole, and the frames of the first screen come.
  await within(60_000, "the end of what the page asked for", (async () => {
    do await wait(100);
    while (out.size > 0);
  })());
  const frames = await page.evaluate(() => framed());
  await cdp.detach();
  await page.close();
  return { asked: [...asked.values()], frames, ...times };
}

// The memory of the process that draws a tab, the only one open in a browser of its own, after its garbage was
// collected: the share of memory that is the process's own (Pss), read where Linux says it. `about:blank` is a tab
// that shows nothing.
async function memory(launch: () => Promise<Browser>, url: string): Promise<number | undefined> {
  const browser = await launch();
  try {
    const page = await (await browser.newContext()).newPage();
    await page.goto(url);
    if (url !== "about:blank") await page.locator("#app main button").first().waitFor();
    await wait(1000);
    const tab = await page.context().newCDPSession(page);
    await tab.send("HeapProfiler.collectGarbage");
    await wait(500);
    const cdp = await browser.newBrowserCDPSession();
    const { processInfo } = await cdp.send("SystemInfo.getProcessInfo");
    const sizes = processInfo
      .filter((one) => one.type === "renderer")
      .map((one) => Number(/^Pss:\s+(\d+) kB/m.exec(readFileSync(`/proc/${one.id}/smaps_rollup`, "utf8"))?.[1] ?? 0));
    return sizes.length ? round(Math.max(...sizes) / 1024) : undefined;
  } catch {
    return undefined;
  } finally {
    await browser.close();
  }
}

async function visits(browser: Browser, side: Side) {
  const measured: Record<string, unknown> = {};
  for (const [name, slowed, times] of [["first", false, VISITS], ["phone", true, PHONE]] as const) {
    const first: Visit[] = [];
    const again: Visit[] = [];
    for (let n = 0; n < times; n++) {
      const context = await browser.newContext();
      await context.addInitScript(instrument);
      first.push(await visit(context, side.url, slowed));
      // What the browser keeps of a visit, it has a moment to keep.
      await wait(1000);
      again.push(await visit(context, side.url, slowed));
      await context.close();
    }
    for (const one of [...first, ...again]) {
      if (one.paint < one.drawn - 1) problems.push(`${side.name}: a paint at ${one.paint} ms, before the screen was drawn at ${one.drawn} ms`);
    }
    const told = (of: Visit[]) => ({
      asked: of[0]!.asked,
      carried: of[0]!.asked.reduce((sum, one) => sum + one.carried, 0),
      unpacked: of[0]!.asked.reduce((sum, one) => sum + one.unpacked, 0),
      frames: of[0]!.frames,
      paint_ms: of.map((one) => round(one.paint)),
      drawn_ms: of.map((one) => round(one.drawn)),
    });
    measured[name] = told(first);
    measured[`${name}_again`] = told(again);
  }
  return measured;
}

// How far the clock of a page is from this machine's, by the answer that came soonest of thirty.
async function ahead(page: Page): Promise<number> {
  let best = { took: Infinity, ahead: 0 };
  for (let n = 0; n < 30; n++) {
    const before = now();
    const theirs = await page.evaluate(() => performance.timeOrigin + performance.now());
    const after = now();
    if (after - before < best.took) best = { took: after - before, ahead: theirs - (before + after) / 2 };
  }
  return best.ahead;
}

// A window whose main thread is counted.
type Meter = { page: Page; cdp: CDPSession };
async function metered(page: Page): Promise<Meter> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable", { timeDomain: "threadTicks" });
  return { page, cdp };
}

// The time the main thread of a window spent so far, in µs: on all its tasks, the commands of these tools aside,
// and of it on script.
async function spent({ cdp }: Meter): Promise<{ task: number; script: number }> {
  const { metrics } = await cdp.send("Performance.getMetrics");
  const of = (name: string) => (metrics.find((one) => one.name === name)?.value ?? 0) * 1e6;
  return { task: of("TaskDuration") - of("DevToolsCommandDuration"), script: of("ScriptDuration") };
}

// Of each change: the frames a watching window was sent; when the others had painted it, the first of them, the
// middle one, and the last, and when the middle one had changed its page, from the click; and, of changes of their
// own, the time the main thread of each of the others spent in a span the change was in, and in one it was not.
type Trips = { frames: number[][]; first_ms: number[]; middle_ms: number[]; last_ms: number[]; changed_ms: number[]; task_us: number[]; script_us: number[]; idle_us: number[] };
const trips = (): Trips => ({ frames: [], first_ms: [], middle_ms: [], last_ms: [], changed_ms: [], task_us: [], script_us: [], idle_us: [] });

// The first window presses the button a change is made with, and says when.
const click = (actor: Page, button: string, nth: number) =>
  actor.evaluate(
    ([name, at]) => {
      const named = [...document.querySelectorAll<HTMLElement>("#app button")].filter((one) => one.textContent!.trim() === name);
      const when = performance.timeOrigin + performance.now();
      named.at(at as number)!.click();
      return when;
    },
    [button, nth] as const,
  );

// A change one window makes and the others show, timed. The others are told the text they will show, the first
// window presses the button, and each of the others says when it showed the text and when it was painted.
async function trip(into: Trips, actor: Page, others: Page[], aheads: Map<Page, number>, text: string, button: string, nth: number): Promise<void> {
  for (const page of others) await page.evaluate((awaited) => (framed(), awaits(awaited)), text);
  const clicked = (await click(actor, button, nth)) - aheads.get(actor)!;
  const shown = await Promise.all(others.map(async (page) => ({ page, ...(await within(10_000, `"${text}" in a window`, page.evaluate(() => noted.found))) })));
  const since = (when: (one: (typeof shown)[number]) => number) => shown.map((one) => when(one) - aheads.get(one.page)! - clicked).sort((a, b) => a - b);
  const painted = since((one) => one.painted);
  into.first_ms.push(round(painted[0]!, 2));
  into.middle_ms.push(round(middle(painted), 2));
  into.last_ms.push(round(painted.at(-1)!, 2));
  into.changed_ms.push(round(middle(since((one) => one.changed)), 2));
  // The frames a watching window was sent for the change, of the first of the others.
  await wait(100);
  into.frames.push(await others[0]!.evaluate(() => framed()));
}

// The time the main threads spent in a span: one a change is made in, by `act`, or one where nothing is.
async function span(meters: Meter[], act?: () => Promise<unknown>): Promise<{ task: number; script: number }[]> {
  const before = await Promise.all(meters.map(spent));
  await act?.();
  await wait(SPAN);
  const after = await Promise.all(meters.map(spent));
  return after.map((one, at) => ({ task: one.task - before[at]!.task, script: one.script - before[at]!.script }));
}

// A change one window makes and the others show, counted: the time the main thread of each of the others spent in a
// span with nothing in it, and in one the change is in. Nothing is noted in a window while it is counted.
async function counted(into: Trips, actor: Page, meters: Meter[], text: string, button: string, nth: number): Promise<void> {
  for (const one of await span(meters)) into.idle_us.push(Math.round(one.task));
  for (const one of await span(meters, () => click(actor, button, nth))) {
    into.task_us.push(Math.round(one.task));
    into.script_us.push(Math.round(one.script));
  }
  for (const { page } of meters) await showing(page, text);
}

const pad = (n: number) => String(n).padStart(3, "0");
const quiet = (pages: Page[], on: boolean) => Promise.all(pages.map((page) => page.evaluate((set) => void (noted.quiet = set), on)));

async function changes(browser: Browser, side: Side, program: Program) {
  const windows: Page[] = [];
  for (let n = 0; n < WINDOWS; n++) {
    const context = await browser.newContext();
    await context.addInitScript(instrument);
    const page = await context.newPage();
    page.on("pageerror", (err) => problems.push(`${side.name}: ${err.message}`));
    await page.goto(side.url);
    await page.locator("#app main button").first().waitFor();
    windows.push(page);
  }
  const [actor, ...others] = windows as [Page, ...Page[]];
  const meters = await Promise.all(others.map(metered));
  const measured: Record<string, unknown> = {};
  const aheads = new Map<Page, number>();
  const clocks = async () => {
    for (const page of windows) aheads.set(page, await ahead(page));
  };
  // The changes of a kind: some that are not measured, then those that are timed, then those whose work is counted.
  // `change(n)` makes the nth of them ready and says the text the others will show and the button that makes it,
  // and `changed(n)` waits for the first window to show it done.
  type Change = { text: string; button: string; nth: number };
  const run = async (into: Trips, times: number, change: (n: number) => Promise<Change>, changed: (n: number) => Promise<unknown>) => {
    let n = 0;
    for (let warm = 0; warm < Math.min(WARM, times); warm++, n++) {
      const { text, button, nth } = await change(n);
      await click(actor, button, nth);
      for (const page of others) await showing(page, text);
      await changed(n);
    }
    for (let timed = 0; timed < times; timed++, n++) {
      const { text, button, nth } = await change(n);
      await trip(into, actor, others, aheads, text, button, nth);
      await changed(n);
    }
    await quiet(windows, true);
    for (let worked = 0; worked < times; worked++, n++) {
      const { text, button, nth } = await change(n);
      await counted(into, actor, meters, text, button, nth);
      await changed(n);
    }
    await quiet(windows, false);
  };

  if (program === "booking") {
    // A slot with seats for every booking of the run, and a second one that does not change.
    await side.operator("open_slot", "19:00", 1_000_000);
    await side.operator("open_slot", "21:00", 6);
    for (const page of windows) await sees(page, "21:00: 6 seats");
    await actor.getByLabel("Name").fill("Ada");
    await actor.getByLabel("Phone").fill("555 0101");
    // A click that changes only the page: the guests of the party, one more and one fewer, two thousand times, after
    // two hundred that are not timed.
    measured.click_us = await actor.evaluate(async (times) => {
      const tick = () => new Promise<void>((done) => {
        const channel = new MessageChannel();
        channel.port1.onmessage = () => done();
        channel.port2.postMessage(0);
      });
      const buttons = [...document.querySelectorAll<HTMLElement>("#app button")];
      const [more, fewer] = ["more", "fewer"].map((name) => buttons.find((one) => one.textContent!.trim() === name)!);
      const guests = () => [...document.querySelectorAll("#app p")].find((one) => /^\d+ guests$/.test(one.textContent!.trim()))!;
      let shows = guests();
      const clicks = async (many: number) => {
        for (let n = 0; n < many; n++) {
          const before = shows.textContent;
          (n % 2 ? fewer : more)!.click();
          // The page changes within the click, or in what the click left to do at once, or a moment after.
          for (let waited = 0; shows.textContent === before; waited++) {
            if (waited === 0) await null;
            else await tick();
            if (!shows.isConnected) shows = guests();
          }
        }
      };
      await clicks(times / 10);
      const start = performance.now();
      await clicks(times);
      return Math.round(((performance.now() - start) / times) * 1000);
    }, 2000);
    await clocks();
    // A booking and its cancelling, in turn: each kind is run for half the changes of the two.
    const [books, cancels] = [trips(), trips()];
    const both = { book: books, cancel: cancels };
    let seats = 1_000_000;
    for (const [phase, times] of [["warm", WARM], ["timed", TRIPS], ["counted", TRIPS]] as const) {
      if (phase === "counted") await quiet(windows, true);
      for (let n = 0; n < times; n++) {
        for (const button of ["book", "cancel"] as const) {
          seats += button === "book" ? -2 : 2;
          const text = `19:00: ${seats} seats`;
          if (phase === "warm") {
            await click(actor, button, 0);
            for (const page of others) await showing(page, text);
          } else if (phase === "timed") await trip(both[button], actor, others, aheads, text, button, 0);
          else await counted(both[button], actor, meters, text, button, 0);
          await sees(actor, button === "book" ? "Ada: 2 guests, Confirmed" : "Ada: 2 guests, Cancelled");
        }
      }
    }
    await quiet(windows, false);
    measured.changes = { "a guest books: the seats of a slot, of two": books, "a guest cancels: the seats of a slot, of two": cancels };
  }

  if (program === "teams") {
    // A company of every window, with projects the first window adds until they are a hundred, which is as many as
    // the screen shows: the changes that add one are the last of them.
    await actor.getByLabel("New company").fill("Lanterns");
    await press(actor, "make");
    await actor.getByRole("heading", { name: "Lanterns" }).waitFor();
    for (const page of others) {
      await actor.getByLabel("Number of a person").fill((await numberOf(page)).replaceAll("-", ""));
      await press(actor, "add member");
      await sees(page, "Lanterns");
      await press(page, "open");
      await page.getByRole("heading", { name: "Lanterns" }).waitFor();
    }
    const added = Math.min(WARM, TRIPS) + 2 * TRIPS;
    const title = (n: number) => `Project ${pad(n)}`;
    for (let n = 1; n <= 100 - added; n++) {
      await actor.getByLabel("New project").fill(title(n * 8));
      await press(actor, "add");
      await actor.getByText(title(n * 8)).waitFor();
    }
    for (const page of others) await sees(page, title((100 - added) * 8));
    await clocks();
    // A project added comes among the others, by its title; one finished is a row that changes where it is.
    const [adds, finishes] = [trips(), trips()];
    await run(
      adds,
      TRIPS,
      async (n) => {
        // Among those that are there, and not where one was added before.
        const named = title(n * 8 + 4);
        await actor.getByLabel("New project").fill(named);
        return { text: named, button: "add", nth: 0 };
      },
      (n) => showing(actor, title(n * 8 + 4)),
    );
    let finished = "";
    await run(
      finishes,
      TRIPS,
      async () => {
        // The button of the first row not finished yet.
        finished = await actor.locator("li", { has: actor.getByRole("button", { name: "finish" }) }).first().locator("span").first().innerText();
        return { text: `${finished}done`, button: "finish", nth: 0 };
      },
      () => showing(actor, `${finished}done`),
    );
    measured.changes = { "a member adds a project: a row more, of a hundred at most": adds, "a member finishes a project: a row changed, of a hundred": finishes };

    // The screen of the hundred projects drawn when its window comes to it: from the click that asks for it until
    // it is painted, and, in visits of their own, the time its main thread spent on it.
    const screen = { painted_ms: [] as number[], task_us: [] as number[], script_us: [] as number[], idle_us: [] as number[] };
    const last = await actor.locator("li span").last().innerText();
    const leave = async () => {
      await press(actor, "your companies");
      await actor.getByRole("heading", { name: "Your companies" }).waitFor();
    };
    const open = () =>
      actor.evaluate(() => {
        const one = [...document.querySelectorAll<HTMLElement>("#app button")].find((button) => button.textContent!.trim() === "open")!;
        one.click();
      });
    for (let n = 0; n < WARM + TRIPS; n++) {
      await leave();
      const came = await within(10_000, "the screen of a hundred rows", actor.evaluate(async (text) => {
        awaits(text);
        const one = [...document.querySelectorAll<HTMLElement>("#app button")].find((button) => button.textContent!.trim() === "open")!;
        const when = performance.timeOrigin + performance.now();
        one.click();
        return (await noted.found).painted - when;
      }, last));
      if (n >= WARM) screen.painted_ms.push(round(came, 2));
    }
    const own = [await metered(actor)];
    await quiet([actor], true);
    for (let n = 0; n < TRIPS; n++) {
      await leave();
      await wait(SPAN);
      // A span with a command of these tools and nothing else in it, and one in which the command opens the screen.
      screen.idle_us.push(Math.round((await span(own, () => actor.evaluate(() => undefined)))[0]!.task));
      const [opened] = await span(own, open);
      screen.task_us.push(Math.round(opened!.task));
      screen.script_us.push(Math.round(opened!.script));
      await showing(actor, last);
    }
    await quiet([actor], false);
    measured.screen = screen;
  }

  if (program === "courses") {
    // A course of the first window's person with seats for every enrolment of the run, and one that does not change.
    const teacher = (await numberOf(actor)).replaceAll("-", "");
    const origami = await side.operator("catalog.open_course", "Origami", teacher);
    await side.operator("seats.add_seats", origami, 1_000_000);
    const kites = await side.operator("catalog.open_course", "Kites", teacher);
    await side.operator("seats.add_seats", kites, 5);
    for (const page of windows) await sees(page, "Kites: 5 seats left");
    await actor.getByLabel("Your name").fill("Ada");
    await clocks();
    // An enrolment and its withdrawal, in turn. A person's screen shows twenty of their places, so there are no more
    // than that: two that are not measured, nine timed, and nine counted.
    const [enrols, withdraws] = [trips(), trips()];
    const pairs = Math.min(TRIPS, 9);
    for (const [phase, times] of [["warm", Math.min(WARM, 2)], ["timed", pairs], ["counted", pairs]] as const) {
      if (phase === "counted") await quiet(windows, true);
      for (let n = 0; n < times; n++) {
        // The second course of the list by its title is Origami, and the place taken last is the last of the person's.
        for (const [button, nth, text, into] of [["enrol", 1, "Origami: 999999 seats left", enrols], ["withdraw", -1, "Origami: 1000000 seats left", withdraws]] as const) {
          if (phase === "warm") {
            await click(actor, button, nth);
            for (const page of others) await showing(page, text);
          } else if (phase === "timed") await trip(into, actor, others, aheads, text, button, nth);
          else await counted(into, actor, meters, text, button, nth);
          await actor.getByText("Ada: Admitted").first().waitFor(button === "enrol" ? undefined : { state: "detached" });
        }
      }
    }
    await quiet(windows, false);
    measured.changes = { "a student enrols: the seats left of a course, of two": enrols, "a student withdraws: the seats left of a course, of two": withdraws };
  }
  for (const page of windows) await page.context().close();
  return measured;
}

const [program, word] = process.argv.slice(2) as [Program, string];
if (!programs.includes(program) || !word) {
  console.error("usage: node compare/pages/measure.ts <booking | teams | courses> <side>");
  process.exit(2);
}
const engine = await loadBrowser();
if (engine.name() !== "chromium") {
  console.error("the screens are measured in Chromium, whose tools say what the network carried");
  process.exit(2);
}
const [side] = sidesOf([word]) as [Side];
const browser = await engine.launch();
const version = `${engine.name()} ${browser.version()}`;
// The changes come first, so a visit after them is to a page that has what the program was given to show.
const changed = await changes(browser, side, program);
const visited = await visits(browser, side);
await browser.close();
// The memory of a tab at its first screen, and of one that shows nothing: the middle of three browsers each.
const sizes = async (url: string) => {
  const found: number[] = [];
  for (let n = 0; n < 3; n++) {
    const size = await memory(() => engine.launch(), url);
    if (size !== undefined) found.push(size);
  }
  return found.length ? middle(found) : undefined;
};
const memory_mb = await sizes(side.url);
const blank_mb = await sizes("about:blank");
if (problems.length) {
  for (const problem of problems) console.error(problem);
  process.exit(1);
}
console.log(JSON.stringify({ program, side: side.name, browser: version, ...visited, memory_mb, blank_mb, ...changed }));
