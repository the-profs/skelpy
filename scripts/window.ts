// What a window does with a person's gestures, in a real browser: a list that is the window of a flow leaves its
// controls their presses, is dragged and wheeled, and gives the wheel to the page at its end; what an effect sets of
// the window alone is shown; a link to a part of the page asks nothing of the server, and back goes past it; a window
// that lost the server comes back as it was, where it was, and goes where the person asked meanwhile; an input tells
// what it does not hold, and the Enter that ends the composing of a word sends nothing; a flow drawn with other
// arguments has other rows; a row that moves is the only one put in the page again; a tab hidden while its
// connection was closed is not there for the others; and a window says which answers it heard.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { Page, WebSocketRoute } from "playwright";
import { loadBrowser, reporter, startServer, until } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/window/app.sky");

try {
  const browser = await engine.launch();
  const context = await browser.newContext({ viewport: { width: 900, height: 700 } });
  // Each socket of the page, which the check may close as a network does, and keep closed; and what the page sent.
  let socket: WebSocketRoute | undefined;
  let down = false;
  const sent: Buffer[] = [];
  const watched = async (): Promise<Page> => {
    const page = await context.newPage();
    page.on("pageerror", (err) => problems.push(err.message));
    page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
    await page.routeWebSocket(/\/live(\?\w*)?$/, (route) => {
      if (down) return void route.close();
      socket = route;
      const server = route.connectToServer();
      route.onMessage((message) => {
        sent.push(typeof message === "string" ? Buffer.from(message) : message);
        server.send(message);
      });
    });
    return page;
  };
  const page = await watched();
  await page.goto(dev.url);
  await page.locator("#fill").click();
  const text = (selector: string) => page.locator(selector).textContent();
  const shows = (selector: string, want: string) => until(async () => (await page.locator(selector).count()) > 0 && (await text(selector)) === want);
  const rows = async () => (await page.locator("#list span").allTextContents()).map((row) => Number(row.replace("row ", ""))).join(",");
  const shown = (want: string) => until(async () => (await rows()) === want);
  await shown("1,2,3,4,5");
  // The message of its own names its kind and its list, `heard` twice; a call that carries the list names it once.
  const heard = () => sent.some((frame) => frame.toString("latin1").split("heard").length > 2);
  report.check("a window says which answers it heard, by themselves a second after the last", await until(async () => heard()));

  await page.locator("#list button").nth(2).click();
  report.check("a control of a row of s-scroll is pressed by the mouse", await shows("#pressed", "row 3"));
  const list = (await page.locator("#list li").first().boundingBox())!;
  const drag = async (from: number, to: number) => {
    await page.mouse.move(list.x + 3, from);
    await page.mouse.down();
    await page.mouse.move(list.x + 3, to, { steps: 6 });
    await page.mouse.up();
  };
  await drag(list.y + list.height * 3.5, list.y + list.height * 0.4);
  report.check("a drag on the rows moves them", await shown("4,5,6,7,8"));
  await page.locator("#list").hover({ position: { x: 3, y: 5 } });
  for (let ticks = 0; ticks < 12 && (await page.evaluate(() => scrollY)) === 0; ticks++) {
    await page.mouse.wheel(0, 120);
    await page.waitForTimeout(80);
  }
  report.check("the wheel moves the rows to the last, and then the page", (await shown("8,9,10,11,12")) && (await until(() => page.evaluate(() => scrollY > 0))));
  await page.evaluate(() => scrollTo(0, 0));

  await page.locator("#clear").click();
  report.check("what an effect sets of the window and nothing else is shown", await until(async () => (await page.locator("#q").inputValue()) === "cleared"));
  await page.locator("#part").click();
  report.check("a link to a part of the page goes there, and what was typed stays", (await until(() => page.evaluate(() => scrollY > 0))) && (await page.locator("#q").inputValue()) === "cleared");
  await page.evaluate(() => scrollTo(0, 0));
  await page.locator("#days").click({ modifiers: ["Shift"] });
  await page.waitForTimeout(200);
  report.check("a link pressed with a key is the browser's, and the window stays", new URL(page.url()).pathname === "/");
  await page.locator("#days").click();
  await shows("h1", "Days");
  await page.locator("#back").click();
  report.check("back comes to the page the link to its part was on", (await shows("h1", "Rows")) && (await until(async () => new URL(page.url()).pathname === "/")));

  // An effect empties a value, the network goes, and comes back.
  await page.locator("#q").fill("hello");
  await page.locator("#q").press("Enter");
  report.check("an input an effect empties is emptied with the focus in it", (await shows("#pressed", "hello")) && (await until(async () => (await page.locator("#q").inputValue()) === "")));
  await page.locator("#list").focus();
  await page.keyboard.press("Home");
  await shown("1,2,3,4,5");
  await page.keyboard.press("PageDown");
  await shown("5,6,7,8,9");
  down = true;
  await socket!.close();
  await shows("#offline", "offline");
  down = false;
  await until(async () => (await page.locator("#offline").count()) === 0, 8000);
  await page.keyboard.press("ArrowDown");
  report.check("a window that lost the server is where it was when it is back", (await shown("6,7,8,9,10")) && (await page.locator("#q").inputValue()) === "");

  const big = page.locator("#big");
  await big.fill("x".repeat(70_000));
  report.check("an input says it holds more than a window keeps, and the socket stays open", (await until(async () => (await big.getAttribute("aria-invalid")) === "true")) && (await page.locator("#offline").count()) === 0);
  await big.fill("less");

  await page.locator("#n").fill("many");
  await page.locator("#n").press("Enter");
  await page.locator("#q").focus();
  await page.waitForTimeout(200);
  report.check("an input that holds no number sends nothing", (await text("#pressed")) === "hello");
  await page.locator("#q").fill("ni");
  await page.locator("#q").evaluate((el) => {
    el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true }));
    el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", keyCode: 229, bubbles: true } as KeyboardEventInit));
  });
  await page.waitForTimeout(200);
  report.check("the Enter that ends the composing of a word sends nothing", (await text("#pressed")) === "hello");

  await page.locator("#list").focus();
  await page.keyboard.press("Home");
  await shown("1,2,3,4,5");
  // Asked with the server lost, and the form's inputs are of the screen it left.
  await page.locator("#reason").fill("done here");
  await page.locator("#leave").click();
  report.check("a form whose effect goes to another screen leaves the window there", (await shows("h1", "Days")) && !(await until(async () => (await page.locator("h1").textContent()) !== "Days", 500)));
  await page.goBack();
  await shows("h1", "Rows");
  down = true;
  await socket!.close();
  await shows("#offline", "offline");
  await page.locator("#days").click();
  down = false;
  report.check("a screen asked for with the server lost opens once it is back", await until(async () => (await text("h1")) === "Days", 8000));

  const items = async (selector: string) => (await page.locator(selector).allTextContents()).join(",").replaceAll(" ", "");
  report.check("a flow drawn with two arguments has the rows of each", (await until(async () => (await items("#odd li")) === "1,3,5,7,9,11")) && (await items("#even li")) === "2,4,6,8,10,12");
  report.check("and drawn in a row, those the row names", (await items("#each > li:nth-child(1) b")) === "1,3,5,7,9,11" && (await items("#each > li:nth-child(2) b")) === "2,4,6,8,10,12");
  const widget = (at: number) => page.frameLocator("#each iframe").nth(at).locator("button");
  for (let at = 0; at < 5; at++) await widget(at).click();
  await page.evaluate(() => {
    const moved: { moved?: number } = window as object;
    moved.moved = 0;
    new MutationObserver((seen) => seen.forEach((one) => (moved.moved! += one.addedNodes.length))).observe(document.querySelector("#each")!, { childList: true });
  });
  await page.locator("#each > li > button").first().click();
  await until(async () => (await items("#each > li > button")) === "2,3,4,5,6");
  report.check("a row that goes keeps the others, and what their widgets hold", (await page.evaluate(() => (window as { moved?: number }).moved)) === 1 && (await widget(0).textContent()) === "1" && (await widget(3).textContent()) === "1");

  // Another tab, hidden while its connection was closed: the browser tells its page so, and the page the server later.
  const beside = await watched();
  await beside.goto(dev.url);
  const here = (want: string, ms?: number) => until(async () => (await beside.locator("#here").textContent()) === want, ms);
  await beside.locator("#here").waitFor();
  const tab = await watched();
  await tab.addInitScript(() => Object.defineProperty(document, "hidden", { get: () => (window as { away?: boolean }).away === true }));
  await tab.goto(dev.url);
  const looked = (away: boolean) => tab.evaluate((is) => {
    (window as { away?: boolean }).away = is;
    document.dispatchEvent(new Event("visibilitychange"));
  }, away);
  const both = await here("2 here");
  down = true;
  await socket!.close();
  await tab.locator("#offline").waitFor();
  await looked(true);
  down = false;
  await until(async () => (await tab.locator("#offline").count()) === 0, 8000);
  report.check("a tab hidden while its connection was closed is not there for the others", both && (await here("1 here")) && !(await here("2 here", 500)));
  await looked(false);
  report.check("and is again once it is looked at", await here("2 here"));

  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
