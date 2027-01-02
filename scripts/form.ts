// Opens examples/rooms/rooms.sky in a real browser and checks a form: a press sends once, Enter in an input presses the
// form's button, a number is read on the device and not sent when it is not one, the inputs are cleared when the
// call commits and kept when it is refused, and the reason is said in place.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("examples/rooms/rooms.sky");
const shows = (page: import("playwright").Page, text: string, ms = 3000) => page.getByText(text, { exact: true }).first().waitFor({ timeout: ms }).then(() => true, () => false);

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  await page.goto(dev.url);
  const title = page.getByLabel("Title");
  const seats = page.getByLabel("Seats");
  await title.waitFor({ timeout: 3000 });
  report.check("the form is a form to a screen reader", (await page.getByRole("form").count()) === 1);
  report.check("a number starts at what its local says", (await seats.inputValue()) === "1");

  // Pressed three times quickly: one gesture after another while the first call is out is one room.
  await title.fill("Reading room");
  await seats.fill("12");
  const open = page.getByRole("button", { name: "Open" });
  await Promise.all([open.click(), open.click(), open.click()]);
  report.check("the room is opened", await shows(page, "Reading room: 12 seats"));
  report.check("a press sends once while its call is out", await shows(page, "1 opened"));
  report.check("the inputs are cleared when it commits", (await title.inputValue()) === "" && (await seats.inputValue()) === "1");

  // A text that is not a number is said, and nothing is sent.
  await title.fill("Hall");
  await seats.fill("twelve");
  report.check("a seat count that is not a number is said under it", await shows(page, "a whole number"));
  await open.click();
  await page.waitForTimeout(300);
  report.check("nothing is sent for it", await shows(page, "1 opened"));

  // Refused by the effect: the inputs stay, and the reason is said in the form.
  await seats.fill("90");
  await seats.press("Enter");
  report.check("Enter in an input presses the form's button, and the refusal is said in place", await shows(page, "a room has 1 to 40 seats"));
  report.check("what was typed stays when it is refused", (await title.inputValue()) === "Hall" && (await seats.inputValue()) === "90");
  await seats.fill("30");
  await open.click();
  // The reason goes from the form when the press is sent, and the room comes when it commits: each is waited for, as
  // a person sees them, since a browser may paint the room in the frame before the one without the reason. The note
  // under the page says the last refusal too, and is not the form.
  const gone = await page.locator("#app").getByText("a room has 1 to 40 seats", { exact: true }).waitFor({ state: "hidden", timeout: 3000 }).then(() => true, () => false);
  report.check("the next press clears the reason, and opens the room", (await shows(page, "Hall: 30 seats")) && gone);
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
