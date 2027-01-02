// Opens examples/rooms/rooms.sky in a real browser and checks the address of each screen: a move to a room's screen
// shows /Seats/<id>, a reload stays there, `back` and the browser's back and forward go where the window was, a link
// opens the room in another window, and an address the screen does not allow, or that names nothing, opens the
// first screen and says so in the address bar.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("examples/rooms/rooms.sky");
type Page = import("playwright").Page;
const shows = (page: Page, text: string, ms = 3000) => page.getByText(text, { exact: true }).first().waitFor({ timeout: ms }).then(() => true, () => false);
const pathOf = (page: Page) => new URL(page.url()).pathname;
const at = async (page: Page, path: RegExp | string, ms = 3000) => {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    const now = pathOf(page);
    if (typeof path === "string" ? now === path : path.test(now)) return true;
    await page.waitForTimeout(25);
  }
  return false;
};

try {
  const browser = await engine.launch();
  const context = await browser.newContext();
  const watch = (page: Page) => {
    page.on("pageerror", (err) => problems.push(err.message));
    page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
    return page;
  };
  const page = watch(await context.newPage());
  await page.goto(dev.url);
  await page.getByLabel("Title").fill("Reading room");
  await page.getByLabel("Seats").fill("12");
  await page.getByRole("button", { name: "Open" }).click();
  await shows(page, "Reading room: 12 seats");

  await page.getByRole("button", { name: "See Reading room" }).click();
  report.check("a room's screen is at its address", (await shows(page, "Room Reading room")) && (await at(page, /^\/Seats\/[0-9a-f]{32}$/)));
  const room = pathOf(page);
  // Both screens walk the same flow with the same keys: each row is drawn with the nodes of the screen it is on.
  report.check("a row of the screen before is not kept on this one", (await page.getByRole("button", { name: "See Reading room" }).count()) === 0);

  await page.reload();
  report.check("a reload stays on the screen", (await shows(page, "Room Reading room")) && pathOf(page) === room);

  await page.getByRole("button", { name: "Back" }).click();
  report.check("back goes to the screen before, and the address with it", (await shows(page, "Reading room: 12 seats")) && (await at(page, "/")));

  await page.goForward();
  report.check("the browser's forward comes back to the room", (await shows(page, "Room Reading room")) && (await at(page, room)));

  await page.goBack();
  report.check("the browser's back goes to the first screen", (await shows(page, "Reading room: 12 seats")) && (await at(page, "/")));

  const link = watch(await context.newPage());
  await link.goto(`${dev.url}${room}`);
  report.check("a link opens the room in another window", await shows(link, "Room Reading room"));
  await link.getByRole("button", { name: "Back" }).click();
  await link.waitForTimeout(300);
  report.check("back from a link with nothing before it stays", (await shows(link, "Room Reading room")) && pathOf(link) === room);

  const desk = watch(await context.newPage());
  await desk.goto(`${dev.url}/Desk`);
  report.check("a screen the caller may not open opens the first screen, and its address", (await shows(desk, "Reading room: 12 seats")) && (await at(desk, "/")) && (await desk.getByText("The desk").count()) === 0);

  const wrong = watch(await context.newPage());
  await wrong.goto(`${dev.url}/Seats/not-an-id`);
  report.check("an address that names no screen opens the first screen", (await shows(wrong, "Reading room: 12 seats")) && (await at(wrong, "/")));

  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
