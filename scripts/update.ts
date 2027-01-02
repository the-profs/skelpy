// A new version takes the place of the running one while a window is open on it (docs/design/updates.md): the window
// connects again to the new version, is sent its screen whole, the new view, and keeps what was typed in it; a
// version whose page changed, a stylesheet added, has the window load the page again, still with what was typed;
// and a version that would lose something of the log is refused, and the window stays with the one that runs.
//
// And the page as a browser keeps it (docs/design/compiled.md, "With a Skelpy server"): a visit again asks whether the
// page changed and is not sent it; a page kept from the version before, which a browser shows without asking when a
// person goes back to it, is loaded again; and so is one that names a module of the page the browser holds no more.
// What a browser asked and what it was answered is heard between the two, and the browsers have a profile each, as
// a person's has: it is where a browser keeps a page from one visit to the next.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { BrowserContext, Page } from "playwright";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, request } from "node:http";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, loadBrowser, reporter, skelpyCommand } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
// Each version a build of the program in a folder of its own, all on one log, as the builds of one program are: a
// version is its files changed from the first, built with `skelpy build --host`, and served from the folder of the log.
const work = mkdtempSync(join(tmpdir(), "skelpy-update-"));
const data = join(work, "data");
mkdirSync(data);
const original: Record<string, string> = {};
for (const file of ["app.sky", "Home.skyview"]) original[file] = readFileSync(join(import.meta.dirname, "fixtures/update", file), "utf8");
let built = 0;
const version = (change: (files: Record<string, string>) => void, extra: Record<string, string> = {}): string => {
  const dir = join(work, `v${++built}`);
  cpSync(join(import.meta.dirname, "fixtures/update"), dir, { recursive: true });
  const files = { ...original };
  change(files);
  for (const [file, text] of Object.entries({ ...files, ...extra })) writeFileSync(join(dir, file), text);
  const [command, ...words] = skelpyCommand();
  const made = spawnSync(command!, [...words, "build", "app.sky", "--host"], { cwd: dir, encoding: "utf8" });
  if (made.status !== 0) throw new Error(`version ${built} was not built: ${made.stdout}${made.stderr}`);
  const targets = JSON.parse(readFileSync(join(dir, "dist", "targets.json"), "utf8")) as { ok: boolean; outfile: string }[];
  return targets.find((target) => target.ok)!.outfile;
};
const port = await freePort();
const servers: ChildProcess[] = [];

// Each time the page was asked for through the door, a port that passes what it is asked to the server and the
// answer back: whether the browser named a page it kept (`If-None-Match`), the status of the answer, and the bytes of
// its body. A browser says in its own way, and not every one in a way that tells them apart, whether a page came
// whole or is the one it kept; what the server answered is the same whoever asked.
type Ask = { named: boolean; status: number; bytes: number };
const asks: Ask[] = [];
const door = createServer((asked, answer) => {
  const passed = request({ host: "127.0.0.1", port, method: asked.method, path: asked.url, headers: asked.headers }, (got) => {
    let bytes = 0;
    got.on("data", (chunk: Buffer) => (bytes += chunk.length));
    got.on("end", () => void (asked.url === "/" && asks.push({ named: asked.headers["if-none-match"] !== undefined, status: got.statusCode ?? 0, bytes })));
    answer.writeHead(got.statusCode ?? 502, got.rawHeaders);
    got.pipe(answer);
  });
  // A version that takes over is not there for a moment: the browser is told nothing, and asks again.
  passed.on("error", () => answer.destroy());
  asked.pipe(passed);
});
// The socket of a window, passed as the bytes it is.
door.on("upgrade", (asked, near, head) => {
  const far = connect(port, "127.0.0.1", () => {
    const lines = asked.rawHeaders.flatMap((part, at) => (at % 2 === 0 ? [`${part}: ${asked.rawHeaders[at + 1]}`] : []));
    far.write(`${asked.method} ${asked.url} HTTP/1.1\r\n${lines.join("\r\n")}\r\n\r\n`);
    far.write(head);
    near.pipe(far);
    far.pipe(near);
  });
  for (const side of [near, far]) {
    side.on("error", () => {
      near.destroy();
      far.destroy();
    });
  }
});
const through = await freePort();
await new Promise<void>((done) => door.listen(through, "127.0.0.1", done));
const profiles: BrowserContext[] = [];

// A version's server, taking over from the one that runs when `takeOver` is set: when it listens, nothing; when it
// stops first, what it said.
const serve = (server: string, takeOver: boolean): Promise<string> => {
  const child = spawn(server, ["--port", String(port), "--data", data, ...(takeOver ? ["--take-over"] : [])], { stdio: ["ignore", "pipe", "pipe"] });
  servers.push(child);
  let said = "";
  return new Promise((done) => {
    const timer = setTimeout(() => done(`it did not start in time: ${said}`), 20_000);
    child.stdout!.setEncoding("utf8").on("data", (chunk: string) => {
      said += chunk;
      if (/http:\/\/[\w.]+:\d+/.test(said)) {
        clearTimeout(timer);
        done("");
      }
    });
    child.stderr!.setEncoding("utf8").on("data", (chunk: string) => (said += chunk));
    child.once("close", () => {
      clearTimeout(timer);
      done(said || "it stopped");
    });
  });
};

try {
  const started = await serve(version(() => {}), false);
  if (started) throw new Error(`the first version did not start: ${started}`);
  const browser = await engine.launch();
  const page: Page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  await page.goto(`http://localhost:${port}/`);
  await page.locator("h1").waitFor({ timeout: 5000 });
  await page.getByRole("button", { name: "Keep" }).click();
  await page.getByLabel("Note").fill("half a thought");
  await page.locator("p.said", { hasText: "half a thought" }).waitFor({ timeout: 5000 });
  // A mark on the page that a page loaded again does not have.
  const mark = (on = page) => on.evaluate(() => ((window as unknown as { marked?: boolean }).marked = true));
  const marked = (on = page) => on.evaluate(() => (window as unknown as { marked?: boolean }).marked === true);
  await mark();
  const shows = (selector: string, text: string, on = page) => on.locator(selector, { hasText: text }).waitFor({ timeout: 8000 }).then(() => true, () => false);

  // A version that would lose the count is refused, and the window stays as it was.
  const losing = version((files) => {
    files["app.sky"] = "// kept is gone\n";
    files["Home.skyview"] = files["Home.skyview"]!.replace("  import app\n", "").replace(/    <p class="kept">.*\n/, "").replace(/    <button.*\n/, "");
  });
  const refused = await serve(losing, true);
  report.check("a version that would lose something of the log is refused before the running one is asked anything", refused.includes("the log holds kept"));
  report.check("and the window stays with the one that runs", await shows("p.kept", "1 kept"));

  // A version with a new view: the window is sent it, where it is, and keeps what was typed.
  const newer = version((files) => {
    files["Home.skyview"] = files["Home.skyview"]!.replace("    <h1>Notes</h1>\n", "    <h1>Notes</h1>\n    <p class=\"new\">A new version</p>\n");
  });
  const second = await serve(newer, true);
  if (second) throw new Error(`the second version did not take over: ${second}`);
  report.check("the window is sent the new view without loading the page again", (await shows("p.new", "A new version")) && (await marked()));
  report.check("what was typed stays, in the input and in the server", (await page.getByLabel("Note").inputValue()) === "half a thought" && (await shows("p.said", "half a thought")));
  report.check("and what the old version kept is the new one's", await shows("p.kept", "1 kept"));

  // A version whose page changed, with a stylesheet: the window loads the page again, still with what was typed.
  const restyled = version((files) => {
    files["Home.skyview"] = files["Home.skyview"]!.replace("    <h1>Notes</h1>\n", "    <h1>Notes</h1>\n    <p class=\"new\">A third version</p>\n").replace("  local draft", "  style \"third.css\"\n  local draft");
  }, { "third.css": "p.new { font-weight: bold; }\n" });
  const third = await serve(restyled, true);
  if (third) throw new Error(`the third version did not take over: ${third}`);
  report.check("a window whose page changed loads it again", (await shows("p.new", "A third version")) && !(await marked()));
  report.check("and keeps what was typed", (await page.getByLabel("Note").inputValue()) === "half a thought" && (await shows("p.said", "half a thought")));

  // The browser kept the page: another visit asks whether it changed, and is told it did not, with no byte of it.
  // Each of two browsers, so what one asks the other does not keep.
  const visitors: Page[] = [];
  for (const name of ["visitor", "later"]) {
    const profile = await engine.launchPersistentContext(join(work, name));
    profiles.push(profile);
    visitors.push(profile.pages()[0] ?? (await profile.newPage()));
  }
  const [visitor, later] = visitors as [Page, Page];
  for (const one of [visitor, later]) one.on("pageerror", (err) => problems.push(err.message));
  // A visit: what the server was asked for the page and answered, each time it was asked, and whether it is drawn.
  // It comes from another page, as a person who comes again does: the address a page is at, loaded from that page, is
  // the page loaded again, which WebKit asks for whole, naming no page it kept.
  const sent = async (on: Page, text: string) => {
    if (on.url() !== "about:blank") await on.goto("about:blank");
    const before = asks.length;
    await on.goto(`http://localhost:${through}/`);
    const drawn = await shows("p.new", text, on);
    const made = asks.slice(before);
    const said = made.map((ask) => `asked ${ask.named ? "naming the page it kept" : "naming no page"}, answered ${ask.status} with ${ask.bytes} bytes`).join(", then ");
    const [only] = made;
    return { drawn, said: said || "not asked", whole: made.length === 1 && only!.status === 200 && only!.bytes > 0, kept: made.length === 1 && only!.named && only!.status === 304 && only!.bytes === 0 };
  };
  const [first, again] = [await sent(visitor, "A third version"), await sent(visitor, "A third version")];
  await sent(later, "A third version");
  report.check(`a first visit is sent the page (${first.said})`, first.whole && first.drawn);
  report.check(`a visit again is not sent the page, which the browser kept (${again.said})`, again.kept && again.drawn);

  for (const one of [visitor, later]) await one.goto("about:blank");
  const slanted = version((files) => {
    files["Home.skyview"] = files["Home.skyview"]!.replace("    <h1>Notes</h1>\n", "    <h1>Notes</h1>\n    <p class=\"new\">A fourth version</p>\n").replace("  local draft", "  style \"fourth.css\"\n  local draft");
  }, { "fourth.css": "p.new { font-style: italic; }\n" });
  const fourth = await serve(slanted, true);
  if (fourth) throw new Error(`the fourth version did not take over: ${fourth}`);
  const slants = (on: Page) => on.evaluate(() => getComputedStyle(document.querySelector("p.new")!).fontStyle === "italic");
  // A visit asks whether the page it kept changed, and it did: it is sent the new page, and loads no other first.
  let loads = 0;
  later.on("request", (asked) => void (asked.isNavigationRequest() && asked.frame() === later.mainFrame() && loads++));
  const fresh = await sent(later, "A fourth version");
  report.check(`a visit after a new version is sent the new page, and not shown the one the browser kept (${fresh.said})`, fresh.whole && fresh.drawn && (await slants(later)) && loads === 1);
  // A page kept from the version before is shown without asking when a person goes back to it: its socket says which
  // version it is, and it is loaded again, so what it shows is the new page, with the stylesheet that page names.
  await visitor.goBack();
  report.check("a page kept from the version before, gone back to, is loaded again", (await shows("p.new", "A fourth version", visitor)) && (await slants(visitor)));

  // The module of the page of another version, which a page the browser kept names when the browser holds the
  // module no more, loads the page again, once for its address.
  const stale = () => visitor.evaluate(() => void import("/front.0000000000000000.js" as string)).catch(() => {});
  await mark(visitor);
  await stale();
  const loaded = await visitor.waitForFunction(() => (window as unknown as { marked?: boolean }).marked !== true, undefined, { timeout: 8000 }).then(() => true, () => false);
  report.check("the module of a page of another version loads the page again", loaded && (await shows("p.new", "A fourth version", visitor)));
  await mark(visitor);
  await stale();
  await new Promise((done) => setTimeout(done, 500));
  report.check("and not a second time, when the page that came is the same", await marked(visitor));
  report.check("the console stays clean", problems.length === 0);
  for (const problem of problems) console.log(`  ${problem}`);
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  for (const profile of profiles) await profile.close().catch(() => {});
  door.closeAllConnections();
  door.close();
  for (const server of servers) server.kill();
  rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
}
process.exit(report.failed ? 1 : 0);
