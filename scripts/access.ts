// What a person who reads with low vision, uses the keyboard, or listens to a screen reader meets on a page, in a real
// browser (roadmap 4.6): under `skelpy dev` the window says a text whose contrast is below WCAG AA and a focus that
// shows nothing, in the server's log, once each, and never what the page showed; and a window that goes to another
// screen puts the focus on its heading, and back on the one it came from when it comes back.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit); without it the script says so and exits
// with 0.
import { built, loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/access/app.sky");

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);
  await page.locator("h1").waitFor({ timeout: 5000 });
  const until = async (check: () => boolean | Promise<boolean>, ms = 4000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await check()) return true;
      await new Promise((done) => setTimeout(done, 50));
    }
    return false;
  };
  // Each line comes after its time.
  const lines = () => dev.logs().split("\n").map((line) => line.slice(line.indexOf(" ") + 1));
  const logs = () => lines().filter((line) => line.startsWith("access: "));

  // What the window says of a page, it says under `skelpy dev`, to who writes the program: the server of a program
  // that is deployed is told nothing of what its pages look like.
  if (built) {
    await page.locator("h1").click();
    await page.keyboard.press("Tab");
    await new Promise((done) => setTimeout(done, 800));
    report.check("a built server is told nothing of what the page looks like", logs().length === 0);
  } else {
    report.check("a faint text is said, with its contrast and what WCAG AA asks", await until(() => logs().some((line) => line.startsWith("access: Home: <p.faint> in main: its text has a contrast of 2.32 to 1") && line.endsWith("WCAG AA asks 4.5 to 1"))));
    report.check("a large text is held to 3 to 1, and a clear one is not said", logs().every((line) => !line.includes("p.large") && !line.includes("p.clear")));
    report.check("a color of any space is read as the browser shows it", (await until(() => logs().some((line) => line.includes("p.light")))) && logs().every((line) => !line.includes("p.dark")));
    report.check("nothing the page shows is in the log", logs().every((line) => !line.includes("Hard to read")));

    // The keyboard reaches the plain button, whose focus shows nothing, and the ringed one, whose focus shows.
    await page.locator("h1").click();
    await page.keyboard.press("Tab");
    report.check("a focus that shows nothing is said", await until(() => logs().some((line) => line.startsWith("access: Home: <button.plain> in main: it looks the same when the keyboard gives it the focus"))));
    await page.keyboard.press("Tab");
    await new Promise((done) => setTimeout(done, 300));
    report.check("a focus that shows is not said", logs().every((line) => !line.includes("button.ringed")));
    const said = logs().length;
    await page.reload();
    await page.locator("h1").waitFor({ timeout: 5000 });
    await new Promise((done) => setTimeout(done, 800));
    report.check("what was said is said once", logs().length === said);
  }

  // Another screen puts the focus on its heading, and the page's start.
  await page.locator("button.plain").click();
  await page.locator("h1", { hasText: "Detail" }).waitFor({ timeout: 5000 });
  report.check("the screen the window comes to has the focus on its heading", await until(() => page.evaluate(() => document.activeElement?.textContent === "Detail")));
  await page.locator("button", { hasText: "Back" }).click();
  await page.locator("h1", { hasText: "Home" }).waitFor({ timeout: 5000 });
  report.check("coming back puts it on the heading of the screen it came back to", await until(() => page.evaluate(() => document.activeElement?.textContent === "Home")));
  report.check("no error on the page", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
