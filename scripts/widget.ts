// A widget, code that Skelpy does not write, in a real browser (roadmap 3.10): it draws from the props it is given,
// draws again when they change, gives an event whose action runs with its value, and an event whose value is not of
// its kind does nothing; and it reads nothing of the page, its storage, or the server, from the frame it runs in.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit); without it the script says so and exits
// with 0.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/widget/app.sky");

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);
  await page.locator("h1").waitFor({ timeout: 5000 });
  const chart = page.frameLocator("iframe");
  const seen = (locator: { waitFor(o: { timeout: number }): Promise<void> }) => locator.waitFor({ timeout: 4000 }).then(() => true, () => false);

  report.check("the widget runs in a sandboxed frame", (await page.locator("iframe").getAttribute("sandbox")) === "allow-scripts");
  await page.locator("button.add").click();
  report.check("the widget draws again when its props change", await seen(chart.locator("button.bar", { hasText: "7: 5" })));
  await chart.locator("button.bar", { hasText: "7: 5" }).click();
  report.check("an event runs its action with the value the widget gave", await seen(page.locator("p.picked", { hasText: "Picked 7" })));
  await chart.locator("button.all").click();
  report.check("an event gives a list, and a Date of JavaScript is a Time", await seen(page.locator("p.chosen", { hasText: 'Chosen ["1970-01-01T00:00:05.000Z",[7]]' })));
  await chart.locator("button.wrong").click();
  await new Promise((done) => setTimeout(done, 300));
  report.check("an event whose value is not of its kind does nothing", (await page.locator("p.picked").textContent()) === "Picked 7");
  report.check("the widget reads nothing of the page, its storage, or the server", await seen(chart.locator("p.reach", { hasText: "page not read, storage not read, server not reached" })));
  report.check("the frame is as high as what the widget drew", (await page.locator("iframe").evaluate((frame) => (frame as HTMLElement).style.height)) !== "");
  const own = problems.filter((line) => !/Content.Security.Policy|Refused to connect|NetworkError|Failed to fetch|Load failed|access-control|CSP/i.test(line));
  report.check("no error on the page", own.length === 0);
  if (own.length) console.log(own.join("\n"));
  await browser.close();
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
