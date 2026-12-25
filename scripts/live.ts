// A program written while `skelpy dev` runs it, in a real browser: a window is sent what its files say now, with what
// it held where it was; a mistake is said over the page until it is mended, while the program before goes on; a
// stylesheet that changes is loaded; and a change that would lose something of the log is refused with why. And what
// the program says of its page: its title, its language, and its texts in the forms the language counts in.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { loadBrowser, reporter, startDev } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startDev("scripts/fixtures/live/app.sky");
const edit = (file: string, from: string, to: string) => {
  const path = join(dev.dir, file);
  const text = readFileSync(path, "utf8");
  if (!text.includes(from)) throw new Error(`${file} does not hold ${from}`);
  writeFileSync(path, text.replace(from, to));
};

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  const served = await (await fetch(dev.url)).text();
  report.check("the page is served with the program's name and its language", served.includes('<html lang="en">') && served.includes("<title>tables</title>"));
  await page.goto(dev.url);
  const until = async (check: () => Promise<boolean>, ms = 6000) => {
    for (const end = Date.now() + ms; Date.now() < end; await page.waitForTimeout(50)) if (await check()) return true;
    return false;
  };
  const shows = (selector: string, want: string) => until(async () => (await page.locator(selector).count()) > 0 && (await page.locator(selector).textContent()) === want);
  const titled = (want: string) => until(async () => (await page.title()) === want);
  report.check("a view titles its page, and a text is in the form its number is counted in", (await shows("#tables", "1 table")) && (await titled("1 table, Bistro")));
  await page.locator("#add").click();
  report.check("the title follows the data", await titled("2 tables, Bistro"));
  await page.locator("#language").selectOption("pl");
  report.check("the page is in the language of its texts, and counts as it does", (await shows("#tables", "2 stoliki")) && (await page.evaluate(() => document.documentElement.lang)) === "pl");
  await page.locator("#other").click();
  report.check("a view that gives no title is titled by its heading", await titled("The other screen"));
  await page.getByRole("button", { name: "Back" }).click();
  await shows("#tables", "2 tables");

  await page.locator("#language").selectOption("pl");
  await page.getByLabel("Note").fill("half a thought");
  await page.locator("#mine").fill("my own");
  const held = async () => (await page.getByLabel("Note").inputValue()) === "half a thought" && (await page.locator("#mine").inputValue()) === "my own" && (await page.locator("#language").inputValue()) === "pl";
  await page.evaluate(() => ((window as { marked?: boolean }).marked = true));
  const marked = () => page.evaluate(() => (window as { marked?: boolean }).marked === true);
  edit("Home.skyview", "<h1>{t.name}</h1>", "<h1>{t.name}, today</h1>");
  report.check("a view that changes is drawn as it is now, with what the window held", (await shows("h1", "Bistro, today")) && (await held()) && (await marked()));

  edit("app.sky", "export effect add()", "export pure twice(n: Int) -> Int { n * 2 }\n\nexport effect add()");
  edit("Home.skyview", "{ add, tables }", "{ add, tables, twice }");
  edit("Home.skyview", "{t.name}, today", "{t.name}, tonight");
  report.check("an import that nothing uses yet does not stop the program, and is said in the terminal", (await shows("h1", "Bistro, tonight")) && dev.logs().includes("nothing in this file uses twice") && (await page.locator("#skelpy-mistake").count()) === 0);
  edit("Home.skyview", "{ add, tables, twice }", "{ add, tables }");
  edit("app.sky", "export pure twice(n: Int) -> Int { n * 2 }\n\n", "");

  edit("app.sky", "tables + 1", "tables + + (");
  report.check("a mistake is said over the page, with its line", await until(async () => ((await page.locator("#skelpy-mistake").textContent({ timeout: 100 }).catch(() => "")) ?? "").includes("app.sky:6:")));
  report.check("and in the terminal", dev.logs().includes("app.sky:6:") && dev.logs().includes("the program before goes on"));
  await page.locator("#add").click({ force: true });
  report.check("the program before goes on", await shows("#tables", "3 stoliki"));
  const later = await (await browser.newContext()).newPage();
  await later.goto(dev.url);
  report.check("a window that opens meanwhile is told too", await later.locator("#skelpy-mistake").waitFor({ timeout: 4000 }).then(() => true, () => false));
  await later.close();
  edit("app.sky", "tables + + (", "tables + 10");
  await until(async () => (await page.locator("#skelpy-mistake").count()) === 0);
  await page.locator("#add").click();
  report.check("once it is mended, the program runs as it is written", (await shows("#tables", "13 stolików")) && (await page.locator("#skelpy-mistake").count()) === 0 && (await held()));

  edit("app.sky", "shared tables = 1", "shared tables: Map[Text, Int] = [:]");
  report.check("a change the log is not read with is refused, and says why", await until(async () => (await page.locator("#skelpy-mistake").count()) === 1));
  edit("app.sky", "shared tables: Map[Text, Int] = [:]", "shared tables = 1");
  report.check("and is gone when what was written is taken back", await until(async () => (await page.locator("#skelpy-mistake").count()) === 0));
  await page.locator("#add").click();
  await shows("#tables", "23 stoliki");
  edit("i18n/pl.json", "{count} stoliki", "{count} stoliki!");
  report.check("a text that changes is said as it is now", await shows("#tables", "23 stoliki!"));
  writeFileSync(join(dev.dir, "app.css"), "h1 { color: rgb(1, 2, 3); }\n");
  // The page loads again meanwhile, and what is asked of the one that goes has no answer.
  const colour = () => page.locator("h1").evaluate((el) => getComputedStyle(el).color).catch(() => "");
  report.check("a stylesheet that comes is loaded, and what was typed stays", (await until(async () => (await colour()) === "rgb(1, 2, 3)")) && (await page.getByLabel("Note").inputValue()) === "half a thought" && !(await marked()));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
