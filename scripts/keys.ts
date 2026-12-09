// Opens examples/notes/notes.sky in a real browser with thirty notes, and checks what a keyboard does: the window of
// rows moves by the arrows, Page Down, Home, and End, and the dialog keeps the focus inside it, goes with Escape,
// and gives the focus back to the button that opened it.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { readFileSync } from "fs";
import { resolveProgram } from "../src/package/package.ts";
import { attachLog } from "../src/log/disk.ts";
import { World } from "../src/runtime/world.ts";
import { vint, vtext } from "../src/value/value.ts";
import { loadBrowser, reporter, startDev } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startDev("examples/notes/notes.sky", (copy) => {
  const world = new World(resolveProgram(readFileSync(copy, "utf8"), copy.slice(0, copy.lastIndexOf("/"))));
  attachLog(world, `${copy}.log`);
  for (let n = 1; n <= 30; n++) world.call("write", "operator", [vint(BigInt(n)), vtext(`text ${n}`)], world.operatorId);
  world.flush?.();
  world.closeLog?.();
});

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);
  const shows = (text: string) => page.getByText(text, { exact: false }).first().waitFor({ timeout: 3000 }).then(() => true, () => false);

  await page.getByText("note 1:").waitFor({ timeout: 3000 });
  const list = page.getByRole("region");
  await list.focus();
  report.check("the list is reached by the keyboard", await list.evaluate((el) => el === document.activeElement));
  await page.keyboard.press("ArrowDown");
  report.check("the down arrow moves one note", await shows("note 6:"));
  await page.keyboard.press("PageDown");
  report.check("Page Down moves a window", await shows("note 10:"));
  await page.keyboard.press("End");
  report.check("End shows the last note", await shows("note 30:"));
  await page.keyboard.press("Home");
  report.check("Home shows the first note", await shows("note 1:"));

  const about = page.getByRole("button", { name: "about" });
  await about.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog");
  await dialog.waitFor({ timeout: 3000 });
  report.check("the dialog says it is modal", (await dialog.getAttribute("aria-modal")) === "true");
  for (let i = 0; i < 4; i++) await page.keyboard.press("Tab");
  report.check("Tab stays inside the dialog", await dialog.evaluate((el) => el.contains(document.activeElement)));
  await page.keyboard.press("Escape");
  report.check("Escape closes the dialog", await dialog.waitFor({ state: "detached", timeout: 3000 }).then(() => true, () => false));
  report.check("the focus is back on the button that opened it", await about.evaluate((el) => el === document.activeElement));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
