// A new version takes the place of the running one while a window is open on it (docs/design/updates.md): the window
// connects again to the new version, is sent its screen whole, the new view, and keeps what was typed in it; a
// version whose page changed, a stylesheet added, has the window load the page again, still with what was typed;
// and a version that would lose something of the log is refused, and the window stays with the one that runs.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { Page } from "playwright";
import { spawn, type ChildProcess } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, loadBrowser, reporter, skelpyCommand } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
// The program in a folder, its log beside it; each version is its files written there again, as a person edits them.
const work = mkdtempSync(join(tmpdir(), "skelpy-update-"));
cpSync(join(import.meta.dirname, "fixtures/update"), work, { recursive: true });
const program = join(work, "app.sky");
const original: Record<string, string> = {};
for (const file of ["app.sky", "Home.skyview"]) original[file] = readFileSync(join(work, file), "utf8");
const version = (change: (files: Record<string, string>) => void) => {
  const files = { ...original };
  change(files);
  for (const [file, text] of Object.entries(files)) writeFileSync(join(work, file), text);
};
const port = await freePort();
const servers: ChildProcess[] = [];

// A server of the program, `skelpy dev`, taking over from the one that runs when `takeOver` is set: when it listens,
// nothing; when it stops first, what it said.
const serve = (takeOver: boolean): Promise<string> => {
  const [command, ...words] = skelpyCommand();
  const server = spawn(command!, [...words, "dev", program, "--port", String(port), ...(takeOver ? ["--take-over"] : [])], { stdio: ["ignore", "pipe", "pipe"] });
  servers.push(server);
  let said = "";
  return new Promise((done) => {
    const timer = setTimeout(() => done(`it did not start in time: ${said}`), 20_000);
    server.stdout!.setEncoding("utf8").on("data", (chunk: string) => {
      said += chunk;
      if (/http:\/\/localhost:\d+/.test(said)) {
        clearTimeout(timer);
        done("");
      }
    });
    server.stderr!.setEncoding("utf8").on("data", (chunk: string) => (said += chunk));
    server.once("exit", () => {
      clearTimeout(timer);
      done(said || "it stopped");
    });
  });
};

try {
  version(() => {});
  const started = await serve(false);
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
  const mark = () => page.evaluate(() => ((window as unknown as { marked?: boolean }).marked = true));
  const marked = () => page.evaluate(() => (window as unknown as { marked?: boolean }).marked === true);
  await mark();
  const shows = (selector: string, text: string) => page.locator(selector, { hasText: text }).waitFor({ timeout: 8000 }).then(() => true, () => false);

  // A version that would lose the count is refused, and the window stays as it was.
  version((files) => {
    files["app.sky"] = "// kept is gone\n";
    files["Home.skyview"] = files["Home.skyview"]!.replace("  import app\n", "").replace(/    <p class="kept">.*\n/, "").replace(/    <button.*\n/, "");
  });
  const refused = await serve(true);
  report.check("a version that would lose something of the log is refused before the running one is asked anything", refused.includes("the log holds kept"));
  report.check("and the window stays with the one that runs", await shows("p.kept", "1 kept"));

  // A version with a new view: the window is sent it, where it is, and keeps what was typed.
  version((files) => {
    files["Home.skyview"] = files["Home.skyview"]!.replace("    <h1>Notes</h1>\n", "    <h1>Notes</h1>\n    <p class=\"new\">A new version</p>\n");
  });
  const second = await serve(true);
  if (second) throw new Error(`the second version did not take over: ${second}`);
  report.check("the window is sent the new view without loading the page again", (await shows("p.new", "A new version")) && (await marked()));
  report.check("what was typed stays, in the input and in the server", (await page.getByLabel("Note").inputValue()) === "half a thought" && (await shows("p.said", "half a thought")));
  report.check("and what the old version kept is the new one's", await shows("p.kept", "1 kept"));

  // A version whose page changed, with a stylesheet: the window loads the page again, still with what was typed.
  version((files) => {
    files["Home.skyview"] = files["Home.skyview"]!.replace("    <h1>Notes</h1>\n", "    <h1>Notes</h1>\n    <p class=\"new\">A third version</p>\n").replace("  local draft", "  style \"third.css\"\n  local draft");
  });
  writeFileSync(join(work, "third.css"), "p.new { font-weight: bold; }\n");
  const third = await serve(true);
  if (third) throw new Error(`the third version did not take over: ${third}`);
  report.check("a window whose page changed loads it again", (await shows("p.new", "A third version")) && !(await marked()));
  report.check("and keeps what was typed", (await page.getByLabel("Note").inputValue()) === "half a thought" && (await shows("p.said", "half a thought")));
  report.check("the console stays clean", problems.length === 0);
  for (const problem of problems) console.log(`  ${problem}`);
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  for (const server of servers) server.kill();
  rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
}
process.exit(report.failed ? 1 : 0);
