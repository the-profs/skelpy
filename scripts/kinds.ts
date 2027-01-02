// Opens a program with kinds of its own in a real browser and checks that the window works with them as the server does:
// a tag that holds values is made in the window, sent, kept in a row, matched on the screen, given to a pure, and looked
// up as the key of a map.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/kinds/app.sky");

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);
  const text = (at: string): Promise<string | null> => page.locator(at).textContent();
  const name = page.getByLabel("Name");
  const rows = page.locator("#all li");
  const press = async (what: string): Promise<void> => {
    await page.getByRole("button", { name: what, exact: true }).click();
    await page.waitForTimeout(300);
  };
  await name.waitFor({ timeout: 3000 });
  report.check("a tag that holds nothing is drawn", (await text("#last")) === "a dot" && (await text("#area")) === "0");

  await name.fill("door");
  await press("Rect");
  report.check("a tag made in the window comes back with what it holds", (await text("#last")) === "2 by 3");
  report.check("and is given to a pure", (await text("#area")) === "6");
  report.check("and finds what a map keeps at it", (await text("#twice")) === "1");
  await name.fill("wheel");
  await press("Circle");
  report.check("another tag is drawn by the case that takes it", (await text("#last")) === "2 around" && (await text("#area")) === "12");
  await name.fill("a point");
  await press("Dot");

  report.check("the rows hold them", (await rows.locator(".area").allTextContents()).join() === "0,6,12");
  report.check("and are matched in the window, one by one", (await rows.locator(".width").allTextContents()).join() === "2" && (await rows.locator(".turned").allTextContents()).join() === "3");
  await press("Turn door");
  report.check("a tag changed in a row is drawn again", (await rows.locator(".width").allTextContents()).join() === "3" && (await rows.locator(".turned").allTextContents()).join() === "2");
  await page.reload();
  await rows.first().waitFor({ timeout: 3000 });
  report.check("and is there when the page is opened again", (await rows.locator(".width").allTextContents()).join() === "3");
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
