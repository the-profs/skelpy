// A new version takes the place of the running one while a window is open on it (docs/design/updates.md): the window
// connects again to the new version, is sent its screen whole, the new view, and keeps what was typed in it; a
// version whose page changed, a stylesheet added, has the window load the page again, still with what was typed;
// and a version that would lose something of the log is refused, and the window stays with the one that runs.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { Page } from "playwright";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";
import { serveProgram, takeOver } from "../src/serve/http.ts";
import { loadBrowser, reporter } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const work = mkdtempSync(join(tmpdir(), "skelpy-update-"));
const log = join(work, "update.sky.log");
// Each version in a folder of its own, all on one log, as builds of one program are.
const version = (name: string, change: (files: Record<string, string>) => void) => {
  const dir = join(work, name);
  cpSync(join(import.meta.dir, "fixtures/update"), dir, { recursive: true });
  const files: Record<string, string> = {};
  for (const file of ["app.sky", "Home.skyview"]) files[file] = readFileSync(join(dir, file), "utf8");
  change(files);
  for (const [file, text] of Object.entries(files)) writeFileSync(join(dir, file), text);
  return { file: join(dir, "app.sky"), source: files["app.sky"]! };
};
const servers: ReturnType<typeof serveProgram>[] = [];

try {
  const first = version("first", () => {});
  const old = serveProgram(first.source, { file: first.file, log, port: 0, hostname: "127.0.0.1", replaced: () => {} });
  servers.push(old);
  const port = old.port!;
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
  const losing = version("losing", (files) => {
    files["app.sky"] = "// kept is gone\n";
    files["Home.skyview"] = files["Home.skyview"]!.replace("  import app\n", "").replace(/    <p class="kept">.*\n/, "").replace(/    <button.*\n/, "");
  });
  const refused = await takeOver(losing.source, { file: losing.file, log, port, hostname: "127.0.0.1" }).then(() => "", (err: Error) => err.message);
  report.check("a version that would lose something of the log is refused before the running one is asked anything", refused.includes("the log holds kept"));
  report.check("and the window stays with the one that runs", await shows("p.kept", "1 kept"));

  // A version with a new view: the window is sent it, where it is, and keeps what was typed.
  const second = version("second", (files) => {
    files["Home.skyview"] = files["Home.skyview"]!.replace("    <h1>Notes</h1>\n", "    <h1>Notes</h1>\n    <p class=\"new\">A new version</p>\n");
  });
  servers.push(await takeOver(second.source, { file: second.file, log, port, hostname: "127.0.0.1", replaced: () => {} }));
  report.check("the window is sent the new view without loading the page again", (await shows("p.new", "A new version")) && (await marked()));
  report.check("what was typed stays, in the input and in the server", (await page.getByLabel("Note").inputValue()) === "half a thought" && (await shows("p.said", "half a thought")));
  report.check("and what the old version kept is the new one's", await shows("p.kept", "1 kept"));

  // A version whose page changed, with a stylesheet: the window loads the page again, still with what was typed.
  const third = version("third", (files) => {
    files["Home.skyview"] = files["Home.skyview"]!.replace("    <h1>Notes</h1>\n", "    <h1>Notes</h1>\n    <p class=\"new\">A third version</p>\n").replace("  local draft", "  style \"third.css\"\n  local draft");
  });
  writeFileSync(join(work, "third", "third.css"), "p.new { font-weight: bold; }\n");
  servers.push(await takeOver(third.source, { file: third.file, log, port, hostname: "127.0.0.1", replaced: () => {} }));
  report.check("a window whose page changed loads it again", (await shows("p.new", "A third version")) && !(await marked()));
  report.check("and keeps what was typed", (await page.getByLabel("Note").inputValue()) === "half a thought" && (await shows("p.said", "half a thought")));
  report.check("the console stays clean", problems.length === 0);
  for (const problem of problems) console.log(`  ${problem}`);
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  for (const server of servers) server.stop(true);
  rmSync(work, { recursive: true, force: true });
}
process.exit(report.failed ? 1 : 0);
