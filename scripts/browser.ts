// Opens the stock example in a real browser: two windows, a click in one, the other follows,
// a reload keeps the number, and the console stays clean. It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit),
// which is not a dependency of this repository. Without it the script says so and exits with 0.
import type { Page } from "playwright";
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("examples/stock/stock.sky");

try {
  const browser = await engine.launch();
  const watch = (page: Page, who: string) => {
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => msg.type() === "error" && problems.push(`${who}: ${msg.text()}`));
  };
  // Each context has its own cookie, so the two windows are two people.
  const anna = await (await browser.newContext()).newPage();
  const luigi = await (await browser.newContext()).newPage();
  watch(anna, "anna");
  watch(luigi, "luigi");
  await anna.goto(dev.url);
  await luigi.goto(dev.url);

  const left = (page: Page, n: number) => page.getByText(`${n} left`).waitFor({ timeout: 3000 }).then(() => true, () => false);
  report.check("both windows start at 5", (await left(anna, 5)) && (await left(luigi, 5)));
  await anna.getByRole("button", { name: "buy" }).click();
  report.check("the window that clicked shows 4", await left(anna, 4));
  report.check("the other window follows without a reload", await left(luigi, 4));
  await luigi.getByRole("button", { name: "buy" }).click();
  report.check("a click in the second window reaches the first", await left(anna, 3));
  await luigi.reload();
  report.check("a reload keeps the number", await left(luigi, 3));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
