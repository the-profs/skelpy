// Opens a program of numbers in a real browser and checks that a Float is worked out to the same bits by the window and
// by the server, on each engine; that an input holds a number of its kind, a Float, a Decimal, a u8, and says one that it
// does not hold; and that a Float in an address opens the same screen.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/numbers/app.sky");

// Small and large, around a multiple of a half turn, and drawn at random once: a last digit that differs shows in one.
const levels = ["0", "1", "-1", "0.1", "3.141592653589793", "1.5707963267948966", "22", "-355", "1e-9", "700.5", "12345.678", "1e15", "-0.7853981633974483", "0.30000000000000004", "4.71238898038469", "99.99999", "1e5", "-6.02214076", "0.5772156649015329", "2.718281828459045"];

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);
  const level = page.getByLabel("Level");
  const rate = page.getByLabel("Rate");
  const flags = page.getByLabel("Flags");
  const read = page.getByRole("button", { name: "Read" });
  await level.waitFor({ timeout: 3000 });

  report.check("a Decimal is worked out in the window", (await page.locator("#tax").textContent()) === "EUR 2.31");
  await rate.fill("0.105");
  report.check("and again as it is typed, rounded once", (await page.locator("#tax").textContent()) === "EUR 1.10");
  await flags.fill("64");
  report.check("the bits of a u8 are shifted in the window", (await page.locator("#bits").textContent()) === "129");

  const rows = page.locator("li");
  for (const [at, one] of levels.entries()) {
    await level.fill(one);
    await read.click();
    await rows.nth(at).waitFor({ timeout: 3000 });
  }
  const pairs = await rows.evaluateAll((all) => all.map((row) => [".level", ".server", ".window"].map((part) => row.querySelector(part)?.textContent ?? "")));
  const apart = pairs.filter(([, server, window]) => !server || server !== window);
  report.check(`the window and the server work out the same bits of ${pairs.length} numbers`, pairs.length === levels.length && apart.length === 0);
  for (const [of, server, window] of apart) console.log(`  ${of}\n    server ${server}\n    window ${window}`);
  const sorted = pairs.map(([of]) => Number(of));
  report.check("the rows are sorted by their Float", sorted.every((n, at) => at === 0 || sorted[at - 1] <= n));

  await flags.fill("256");
  report.check("a number its kind does not hold is said by its input", (await flags.getAttribute("aria-invalid")) === "true");
  await read.click();
  await page.waitForTimeout(300);
  report.check("and nothing is sent for it", (await rows.count()) === levels.length);

  await page.getByRole("button", { name: "Open 1e-9", exact: true }).click();
  await page.locator("h1").waitFor({ timeout: 3000 });
  const there = await page.locator("#at").textContent();
  await page.reload();
  await page.locator("h1").waitFor({ timeout: 3000 });
  report.check("a Float in an address opens the same screen again", (await page.locator("#at").textContent()) === there && (await page.locator("h1").textContent()) === "At 1e-9");
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
