// A program written as views, in a real browser: the page holds the elements of its templates and nothing of
// Skelpy's around them, a form with s-form is cleared when its call commits, each row of a component keeps its own
// value and loses it when it goes, an input bound to an Int says when it does not hold one, an icon is drawn as SVG,
// each window reads the texts of its browser's language, an address that is code is not set, a second window sees
// the rows and not the first one's own values, a row a sort moves keeps the focus, a browser that keeps nothing for
// the page draws it the same, and a refusal, a call on its way, and the loss of the server are names a template
// reads.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit); without it the script says so and exits
// with 0.
import type { Page } from "playwright";
import { decode } from "../src/value/codec.ts";
import { field } from "../src/value/value.ts";
import { loadBrowser, reporter, startDev } from "./lib/dev.ts";

const text = (value: ReturnType<typeof decode>, name: string) => {
  const found = field(value, name);
  return found?.t === "text" ? found.s : "";
};

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const causes: string[] = [];
const dev = await startDev("scripts/fixtures/views/app.sky");

try {
  const browser = await engine.launch();
  const open = async (who: string, locale = "en-US"): Promise<Page> => {
    const page = await (await browser.newContext({ locale })).newPage();
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => {
      if (msg.type() === "error") problems.push(`${who}: ${msg.text()}`);
      if (msg.type() === "info" && msg.text().startsWith("skelpy: ")) causes.push(`${who}: ${msg.text()}`);
    });
    await page.goto(dev.url);
    await page.locator("main.page").waitFor({ timeout: 5000 });
    return page;
  };
  const until = (check: () => Promise<boolean>, ms = 3000) =>
    (async () => {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        if (await check()) return true;
        await new Promise((done) => setTimeout(done, 50));
      }
      return false;
    })();
  const anna = await open("anna");
  const luigi = await open("luigi");

  report.check("the page is the template's elements, with no element of Skelpy's around them", await anna.evaluate(() => document.querySelector("#app > main.page > form > label > input") !== null && document.querySelector("#app > main.page > ul.notes") !== null));

  const add = async (text: string) => {
    await anna.getByLabel("Text").fill(text);
    await anna.getByRole("button", { name: "Add" }).click();
  };
  await anna.getByLabel("Text").fill("  four  ");
  report.check("a derived value is worked out again as what it reads changes", await until(async () => (await anna.locator("p.typed").textContent()) === "4 typed"));
  await add("first");
  report.check("a row comes as an element of the list, with the class it was given", await until(async () => (await anna.locator("ul.notes > li.note").count()) === 1));
  report.check("an s-form is cleared when its call commits", await until(async () => (await anna.getByLabel("Text").inputValue()) === ""));
  await add("second");
  await until(async () => (await anna.locator("ul.notes > li").count()) === 2);
  report.check("the other window follows", await until(async () => (await luigi.locator("ul.notes > li").count()) === 2));
  // Under skelpy dev each patch says why it came, and another window is not told who.
  report.check("a patch says its cause in the console of each window", await until(async () => causes.some((line) => line.startsWith("anna: skelpy: add, called by you")) && causes.some((line) => line.startsWith("luigi: skelpy: add, called by another person"))));

  await anna.getByRole("button", { name: "first", exact: true }).click();
  report.check("an own value belongs to one row", await until(async () => (await anna.locator("li[data-open]").count()) === 1 && (await anna.getByText("1 stars").count()) === 1));
  report.check("another window does not have it", (await luigi.locator("li[data-open]").count()) === 0);
  await anna.getByRole("button", { name: "Star", exact: true }).first().click();
  report.check("an action a component was given is the screen's", await until(async () => (await anna.getByText("2 stars").count()) === 1));
  report.check("a row that stays keeps its own value while the data changes", (await anna.locator("li[data-open]").count()) === 1);

  await anna.getByRole("button", { name: "List" }).click();
  await until(async () => (await anna.locator("ul.notes").count()) === 0);
  await anna.getByRole("button", { name: "List" }).click();
  await until(async () => (await anna.locator("ul.notes").count()) === 1);
  report.check("an instance that goes and comes again starts at its value", (await anna.locator("li[data-open]").count()) === 0);

  await anna.getByLabel("Stars").fill("two");
  report.check("an input bound to an Int says when it does not hold one", await until(async () => (await anna.getByLabel("Stars").getAttribute("aria-invalid")) === "true"));
  report.check("an icon is drawn as SVG, with the class it was given", await anna.evaluate(() => document.querySelector("li svg.icon")?.namespaceURI === "http://www.w3.org/2000/svg" && document.querySelector("li svg.icon path") !== null));
  report.check("an address that is code is not set", (await anna.getByText("elsewhere").getAttribute("href")) === null);
  const marco = await open("marco", "it-IT");
  report.check("a window is given the texts of its browser's language", (await marco.locator("h1").textContent()) === "Appunti" && (await anna.locator("h1").textContent()) === "Notes");
  report.check("a text's hole is filled, and follows the data", await until(async () => (await marco.locator("p.count").textContent()) === "2 appunti"));
  await anna.getByRole("button", { name: "Add" }).click();
  await new Promise((done) => setTimeout(done, 300));
  report.check("a form with an input that does not hold its kind sends nothing", (await anna.getByRole("alert").count()) === 0);
  await anna.getByLabel("Stars").fill("1");
  await anna.getByRole("button", { name: "Add" }).click();
  report.check("a refusal is a name a template reads", await until(async () => (await anna.getByRole("alert").textContent()) === "a note has a text"));
  // A window whose answer to its call of add is held back on the way, while a call of another effect is answered:
  // `pending app.add` holds until add's own answer comes.
  const held: { release?: () => void } = {};
  const nina = await (await browser.newContext()).newPage();
  nina.on("pageerror", (err) => problems.push(`nina: ${err.message}`));
  // A browser that keeps nothing for the page, as in some private windows: the window works the same.
  await nina.addInitScript(() => {
    Storage.prototype.setItem = () => {
      throw new DOMException("the page may keep nothing", "SecurityError");
    };
  });
  await nina.routeWebSocket(/\/live$/, (socket) => {
    const server = socket.connectToServer();
    const adds = new Set<string>();
    socket.onMessage((data) => {
      const sent = decode(new Uint8Array(data as Buffer));
      if (text(sent, "k") === "call" && text(sent, "name").endsWith("add")) adds.add(text(sent, "id"));
      server.send(data);
    });
    server.onMessage((data) => {
      const said = decode(new Uint8Array(data as Buffer));
      if (text(said, "k") === "ok" && adds.has(text(said, "id")) && !held.release) held.release = () => socket.send(data);
      else socket.send(data);
    });
  });
  await nina.goto(dev.url);
  await nina.locator("main.page").waitFor({ timeout: 5000 });
  await nina.getByLabel("Text").fill("third");
  await nina.getByRole("button", { name: "Add" }).click();
  await until(async () => held.release !== undefined);
  await nina.getByRole("button", { name: "Star", exact: true }).first().click();
  await until(async () => (await nina.getByRole("button", { name: "first", exact: true }).count()) === 1 && (await luigi.locator("ul.notes > li").count()) === 3);
  await new Promise((done) => setTimeout(done, 300));
  const busy = await nina.getByRole("button", { name: "Add" }).getAttribute("aria-busy");
  held.release?.();
  report.check("pending of an effect holds while its call is on its way, though a call of another is answered", busy === "true" && (await until(async () => (await nina.getByRole("button", { name: "Add" }).getAttribute("aria-busy")) === "false")));
  // Another window stars the note first in a sorted list, which moves it down: the note after it comes up, and the
  // focus stays on its button.
  const at = async (page: Page) => page.locator("ol.ranked > li").evaluateAll((items) => items.map((item) => item.textContent ?? ""));
  const [top, next] = await at(luigi);
  const rank = luigi.getByRole("button", { name: next!, exact: true });
  await rank.focus();
  await anna.getByRole("button", { name: top!, exact: true }).click();
  const moved = await until(async () => (await at(luigi))[0] === next);
  report.check("a row a sort moves keeps the focus where it was", moved && (await rank.evaluate((el) => el === document.activeElement)));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  dev.stop();
  report.check("a window that loses the server says so, by offline", await until(() => anna.locator("p.offline").isVisible(), 5000));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
