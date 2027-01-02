// Opens examples/signup/signup.sky in a real browser and checks what an input is: a label that names it, a hint
// that appears when what was typed is refused and goes when it is not, and nothing sent while it is refused.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("examples/signup/signup.sky");

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);

  const input = page.getByLabel("Email");
  await input.waitFor({ timeout: 3000 });
  report.check("the label names the input", (await input.getAttribute("placeholder")) === "you@example.com");
  const hint = page.getByText("An address has an @");
  report.check("nothing is said before anything is typed", !(await hint.isVisible()));

  await input.fill("anna");
  report.check("a refused address says why", await hint.isVisible());
  report.check("the input is marked as refused", (await input.getAttribute("aria-invalid")) === "true");
  report.check("the hint is tied to the input", (await input.getAttribute("aria-describedby")) === (await hint.getAttribute("id")));
  report.check("nothing refused was sent", await page.getByText("0 joined").isVisible());

  // Typed one key at a time, as a person types it: an address is sent once, on Enter, and not at every key.
  await input.fill("");
  await input.pressSequentially("ann@x.it", { delay: 40 });
  report.check("the hint goes when the address is right", !(await hint.isVisible()));
  report.check("the input is no longer marked", (await input.getAttribute("aria-invalid")) !== "true");
  report.check("nothing is sent while it is typed", await page.getByText("0 joined").isVisible());
  await input.press("Enter");
  report.check("an accepted address is sent once, on Enter", await page.getByText("1 joined").waitFor({ timeout: 3000 }).then(() => true, () => false));
  report.check("the input is empty after it was sent", await page.waitForFunction(() => (document.querySelector("input") as HTMLInputElement | null)?.value === "", null, { timeout: 3000 }).then(() => true, () => false));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
