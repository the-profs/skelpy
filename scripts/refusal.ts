// Opens a program whose effects say why they fail in a real browser, in two languages, and checks that a page reads the
// `err` an effect gives, `refusal store(shelf.id)`, and says it in its own words, beside the row it is of; that a form
// keeps what was typed; that what the page has no words for, a `reject` of the same effect or the text another gives as
// its `err`, is said by the window; and that what chooses the language shows the one in use. It needs Playwright with a
// browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer, until } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/shelves/shelves.sky");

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
  const saysNoErr = (row: ReturnType<typeof english.locator>) => row.locator("form [role=alert]").waitFor({ state: "hidden", timeout: 3000 }).then(() => true, () => false);
  const shelf = (page: typeof english, name: string) => page.getByRole("region", { name });
  const store = async (page: typeof english, name: string, boxes: string) => {
    await shelf(page, name).getByRole("textbox").fill(boxes);
    await shelf(page, name).getByRole("textbox").press("Enter");
  };
  const typed = (page: typeof english, name: string) => shelf(page, name).getByRole("textbox").inputValue();

  const language = (page: typeof english) => page.getByRole("combobox", { name: "Language" }).inputValue();
  report.check("what chooses the language shows the one in use", (await language(english)) === "en" && (await language(italian)) === "it");

  for (const name of ["Build a shelf of tea", "Build a shelf of rice"]) await english.getByRole("button", { name }).click();
  report.check("two shelves are built", (await shows(english, "Tea: 0/3")) && (await shows(italian, "Rice: 0/5")) && (await shows(italian, "Tea: 0/3")));
  await store(english, "Tea", "4");
  report.check("the page says the err of an effect, and what it holds", await shows(english, "Only 3 more fit"));
  report.check("what was typed stays", (await typed(english, "Tea")) === "4");
  report.check("another row says nothing of it", (await shelf(english, "Rice").getByRole("alert").count()) === 0);
  report.check("another window was told nothing", (await italian.getByRole("alert").filter({ hasText: /\S/ }).count()) === 0);
  await store(italian, "Tea", "4");
  report.check("a page in another language says it in its own", await shows(italian, "Ce ne stanno solo altre 3"));

  await store(english, "Rice", "2");
  report.check("a call of another row leaves what is said of this one", (await shows(english, "Rice: 2/5")) && (await shows(english, "Only 3 more fit")));
  await store(english, "Rice", "4");
  const saysErr = (name: string) => shelf(english, name).getByText("Only 3 more fit").waitFor({ timeout: 3000 }).then(() => true, () => false);
  report.check("each row says its own", (await saysErr("Rice")) && (await saysErr("Tea")));

  await store(english, "Tea", "3");
  report.check("a call that is taken clears it", (await shows(english, "Tea: 3/3")) && (await saysNoErr(shelf(english, "Tea"))));
  // The row is drawn again by what the store sends, and the form starts again when its call is answered: either may be first.
  report.check("and the form starts again", await until(async () => (await typed(english, "Tea")) === "1", 3000));
  await store(english, "Tea", "1");
  report.check("another err is said with other words", await shows(english, "The shelf is full"));

  // The page reads an `err` of `store`, which a `reject` is not.
  await store(english, "Tea", "0");
  report.check("a reject of the same effect is said by the window", await shows(english, "one box or more"));
  report.check("and the page says no err", await saysNoErr(shelf(english, "Tea")));
  const clear = shelf(english, "Tea").getByRole("button", { name: "Clear" });
  await clear.click();
  report.check("the shelf is cleared", await shows(english, "Tea: 0/3"));
  await clear.click();
  report.check("an err that is a text, which the page does not read, is said by the window", await shows(english, "Tea is empty"));
  await italian.getByRole("combobox", { name: "Language" }).selectOption("en");
  report.check("and another is chosen", await shows(italian, "Shelves"));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
