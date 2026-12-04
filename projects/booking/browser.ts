// Two guests in a real browser. Anna books, Luigi is declined, the seats follow in both windows,
// Anna cancels and then asks to be forgotten, and Luigi's window never holds her name or phone.
// Run it with `bun projects/booking/browser.ts`. It needs Playwright with Chromium.
import { spawnSync } from "child_process";
import type { Page } from "playwright";
import { loadChromium, reporter, startDev } from "../../scripts/lib/dev.ts";

const chromium = await loadChromium();
const report = reporter();
const problems: string[] = [];
const cli = new URL("../../src/serve/cli.ts", import.meta.url).pathname;
const dev = await startDev("projects/booking/booking.sky", (copy) => {
  for (const slot of [["19:00", "4"], ["21:00", "6"]]) {
    const out = spawnSync("bun", [cli, "call", "open_slot", copy, ...slot], { encoding: "utf8" });
    if (out.status !== 0) throw new Error(`open_slot failed: ${out.stderr}`);
  }
});

const shows = (page: Page, text: string, ms = 3000) => page.getByText(text).first().waitFor({ timeout: ms }).then(() => true, () => false);
const gone = (page: Page, text: string, ms = 3000) => page.getByText(text).first().waitFor({ state: "detached", timeout: ms }).then(() => true, () => false);

try {
  const browser = await chromium.launch();
  const open = async (who: string) => {
    const page = await (await browser.newContext()).newPage();
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => msg.type() === "error" && problems.push(`${who}: ${msg.text()}`));
    await page.goto(dev.url);
    return page;
  };
  const anna = await open("anna");
  const luigi = await open("luigi");
  const book = async (page: Page, name: string, phone: string, more: number) => {
    await page.locator('input[data-name="name"]').fill(name);
    await page.locator('input[data-name="phone"]').fill(phone);
    for (let i = 0; i < more; i++) await page.getByRole("button", { name: "more" }).click();
    await page.getByRole("button", { name: "book" }).first().click();
  };

  report.check("the inputs say what to type", (await anna.locator('input[data-name="name"]').getAttribute("placeholder")) === "Your name" && (await anna.locator('input[data-name="phone"]').getAttribute("placeholder")) === "Your phone");
  report.check("both windows list the two slots", (await shows(anna, "19:00: 4 seats")) && (await shows(luigi, "21:00: 6 seats")));
  await book(anna, "Anna", "555 0101", 0);
  report.check("Anna is confirmed for two", await shows(anna, "Anna: 2 guests, Confirmed"));
  report.check("Luigi sees the seats go down without a reload", await shows(luigi, "19:00: 2 seats"));
  report.check("Luigi does not see Anna's booking", (await luigi.getByText("Anna").count()) === 0);

  await book(luigi, "Luigi", "555 0102", 1);
  report.check("three guests do not fit in two seats, so Luigi is declined", await shows(luigi, "Luigi: 3 guests, Declined"));
  report.check("the declined request left the seats alone", await shows(anna, "19:00: 2 seats"));

  await anna.getByRole("button", { name: "cancel" }).click();
  report.check("the cancelled seats come back in the other window", await shows(luigi, "19:00: 4 seats"));

  await anna.getByRole("button", { name: "forget me" }).click();
  report.check("Anna's name leaves her own window", await gone(anna, "Anna: 2 guests"));
  await anna.reload();
  report.check("and stays gone after a reload", (await anna.getByText("555 0101").count()) === 0 && (await anna.getByText("Anna:").count()) === 0);
  const page = await luigi.content();
  report.check("Luigi's window never held a phone number that is not his", !page.includes("555 0101"));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
