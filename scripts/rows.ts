// Opens scripts/fixtures/rows in a real browser, a flow whose each row draws a component with an own value, and checks
// that each row's instance keeps its own: a toggle opened in one row is not opened in another.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/rows/app.sky");

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);
  const add = page.getByRole("button", { name: "add" });
  await add.click();
  await add.click();
  const toggles = page.getByRole("button", { name: "toggle" });
  report.check("each row draws its component", await page.waitForFunction(() => document.querySelectorAll("li button").length === 2, null, { timeout: 3000 }).then(() => true, () => false));
  await toggles.first().click();
  report.check("the row's own value changes", await page.locator("li button[data-open]").first().waitFor({ timeout: 3000 }).then(() => true, () => false));
  await page.waitForTimeout(200);
  report.check("only the row whose toggle was pressed is open", (await page.locator("li button[data-open]").count()) === 1);
  await toggles.nth(1).click();
  report.check("the other row opens on its own", await page.waitForFunction(() => document.querySelectorAll("li button[data-open]").length === 2, null, { timeout: 3000 }).then(() => true, () => false));
  await toggles.first().click();
  report.check("and stays open when the first closes", await page.waitForFunction(() => document.querySelectorAll("li button[data-open]").length === 1, null, { timeout: 3000 }).then(() => true, () => false));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
