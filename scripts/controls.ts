// The controls of a page, in a real browser: a checkbox, a radio, and a select hold a value of the window, a Bool or a
// tag of an enum among them, from the first paint, as the person chooses, and as the program sets it; and one whose
// `:checked` or `:value` is the data's goes on showing the data after a person changed it.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/controls/app.sky");

try {
  const browser = await engine.launch();
  const open = async () => {
    const page = await (await browser.newContext()).newPage();
    page.on("pageerror", (err) => problems.push(err.message));
    page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
    await page.goto(dev.url);
    await page.locator("h1").waitFor({ timeout: 5000 });
    return page;
  };
  const anna = await open();
  // What the controls of the form show, each as the page holds it, and what the window holds.
  const shown = () => anna.evaluate(() => {
    const el = (id: string) => document.getElementById(id) as HTMLInputElement;
    const size = ["small", "medium", "large"].filter((id) => el(id).checked).join("+");
    return `${el("ready").checked} ${size} ${el("size").value} ${el("choice").value} ${el("seats").value}, ${el("held").textContent}, ${el("sent").textContent}`;
  });
  const holds = async (name: string, want: string) => {
    for (const end = Date.now() + 4000; Date.now() < end && (await shown()) !== want; ) await anna.waitForTimeout(40);
    const got = await shown();
    report.check(name, got === want);
    if (got !== want) console.log(`  ${got}\n  ${want}`);
  };
  await holds("each control shows its value from the start", "false medium Medium b 2, false Medium b 2 false, nothing");
  await anna.locator("#ready").check();
  await anna.locator("#small").check();
  await anna.locator("#choice").selectOption("a");
  await anna.locator("#turn").check();
  await holds("a checkbox, a radio, and a select are chosen by the person", "true small Small a 2, true Small a 2 true, nothing");
  await anna.locator("#size").selectOption("Large");
  await holds("two controls of one value show the same", "true large Large a 2, true Large a 2 true, nothing");
  await anna.locator("#large").press("ArrowUp");
  await holds("the arrows go from one radio to the next", "true medium Medium a 2, true Medium a 2 true, nothing");
  await anna.locator("#seats").fill("many");
  await anna.locator("#reset").click();
  await holds("what the program sets is shown, also over what was typed", "true large Large b 7, true Large b 7 true, nothing");
  await anna.locator("#send").click();
  await holds("a call is given a Bool and a tag, and clears the controls of its form", "false medium Medium b 2, false Medium b 2 true, true Large b 7");
  await anna.locator("#ready").check();
  await anna.locator("#large").check();
  await anna.locator("#choice").selectOption("a");
  await anna.locator("#seats").fill("9");
  await holds("the form holds what the person chose", "true large Large a 9, true Large a 9 true, true Large b 7");
  await anna.locator("#clear").click();
  await holds("a reset button puts the form back to what it starts with", "false medium Medium b 2, false Medium b 2 true, true Large b 7");

  await anna.locator("#start").click();
  const luigi = await open();
  const data = (page: typeof anna) => page.evaluate(() => {
    const el = (name: string) => document.querySelector(`.${name}`) as HTMLInputElement;
    return `${el("done").checked} ${el("kept").checked} ${el("title").value} ${el("of").value}`;
  });
  const follows = async (page: typeof anna, want: string) => {
    await page.locator("section").waitFor({ timeout: 4000 });
    for (const end = Date.now() + 4000; Date.now() < end; await page.waitForTimeout(40)) if ((await data(page)) === want) return true;
    console.log(`  ${await data(page)}\n  ${want}`);
    return false;
  };
  report.check("a control shows the data from the start", await follows(anna, "false false one Medium"));
  await anna.locator(".done").click();
  report.check("a tick changes the data, for both", (await follows(anna, "true true one Medium")) && (await follows(luigi, "true true one Medium")));
  await luigi.locator(".toggle").click();
  report.check("and the box follows the data after it", await follows(anna, "false false one Medium"));
  await anna.locator(".kept").click();
  report.check("a tick whose call is refused is taken back", await follows(anna, "false false one Medium"));
  await anna.locator(".title").fill("typed");
  await luigi.locator(".rename").click();
  report.check("an input and a select show the data when it changes", await follows(anna, "false false two Small"));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
