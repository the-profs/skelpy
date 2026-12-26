// Opens a program whose effects say why they fail in a real browser, in two languages, and checks that a page reads the
// `err` an effect gives, `refusal store`, and says it in its own words; that a form keeps what was typed; and that what
// the page has no words for, a `reject` of the same effect or the text another gives as its `err`, is said by the window.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startDev } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startDev("scripts/fixtures/shelves/shelves.sky");

try {
  const browser = await engine.launch();
  const open = async (locale: string) => {
    const page = await (await browser.newContext({ locale })).newPage();
    page.on("pageerror", (err) => problems.push(err.message));
    page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
    await page.goto(dev.url);
    await page.getByRole("heading", { level: 1 }).waitFor({ timeout: 3000 });
    return page;
  };
  const english = await open("en-GB");
  const italian = await open("it-IT");
  const shows = (page: typeof english, text: string) => page.getByText(text, { exact: true }).first().waitFor({ timeout: 3000 }).then(() => true, () => false);
  // A browser may paint what the window says in the frame before the page without the err, so each is waited for.
  const saysNoErr = (page: typeof english) => page.locator("form [role=alert]").first().waitFor({ state: "hidden", timeout: 3000 }).then(() => true, () => false);
  const store = async (page: typeof english, boxes: string) => {
    await page.getByRole("textbox").fill(boxes);
    await page.getByRole("textbox").press("Enter");
  };

  await english.getByRole("button", { name: "Build a shelf" }).click();
  report.check("a shelf is built", (await shows(english, "Tea: 0/3")) && (await shows(italian, "Tea: 0/3")));
  await store(english, "5");
  report.check("the page says the err of an effect, and what it holds", await shows(english, "Only 3 more fit"));
  report.check("what was typed stays", (await english.getByRole("textbox").inputValue()) === "5");
  report.check("another window was told nothing", (await italian.getByRole("alert").filter({ hasText: /\S/ }).count()) === 0);
  await store(italian, "4");
  report.check("a page in another language says it in its own", await shows(italian, "Ce ne stanno solo altre 3"));

  await store(english, "3");
  report.check("a call that is taken clears it", (await shows(english, "Tea: 3/3")) && (await saysNoErr(english)));
  report.check("and the form starts again", (await english.getByRole("textbox").inputValue()) === "1");
  await store(english, "1");
  report.check("another err is said with other words", await shows(english, "The shelf is full"));

  // The page reads an `err` of `store`, which a `reject` is not.
  await store(english, "0");
  report.check("a reject of the same effect is said by the window", await shows(english, "one box or more"));
  report.check("and the page says no err", await saysNoErr(english));
  await english.getByRole("button", { name: "Clear" }).click();
  report.check("the shelf is cleared", await shows(english, "Tea: 0/3"));
  await english.getByRole("button", { name: "Clear" }).click();
  report.check("an err that is a text, which the page does not read, is said by the window", await shows(english, "Tea is empty"));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
