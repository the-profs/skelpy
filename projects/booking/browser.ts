// Two guests in a real browser. Anna books, Luigi is declined, the seats follow in both windows,
// Anna cancels and then asks to be forgotten, and Luigi's window never holds her name or phone.
// Run it with `bun projects/booking/browser.ts`. It needs Playwright with Chromium.
import { spawnSync } from "child_process";
import type { Page } from "playwright";
import { loadBrowser, reporter, startDev } from "../../scripts/lib/dev.ts";

const engine = await loadBrowser();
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
  const browser = await engine.launch();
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

  // Anna's phone: the same person, by a code made on the laptop and typed on the phone.
  const laptop = await anna.context().newPage();
  await laptop.goto(`${dev.url}/account`);
  await laptop.getByRole("button", { name: "Show a code" }).click();
  const code = await laptop.locator("#code").filter({ hasText: /[0-9A-Z]{5}-[0-9A-Z]{5}/ }).textContent({ timeout: 3000 }).catch(() => "");
  report.check("the laptop shows a code", /^[0-9A-Z]{5}-[0-9A-Z]{5}$/.test(code ?? ""));
  const phone = await (await browser.newContext()).newPage();
  phone.on("pageerror", (err) => problems.push(`phone: ${err.message}`));
  await phone.goto(`${dev.url}/account`);
  await phone.getByLabel("Code from the other device").fill((code ?? "").toLowerCase());
  await phone.getByRole("button", { name: "Use it" }).click();
  report.check("the phone, with the code, is Anna and sees her booking", await shows(phone, "Anna: 2 guests, Confirmed", 5000));
  const stranger = await (await browser.newContext()).newPage();
  await stranger.goto(`${dev.url}/account`);
  await stranger.getByLabel("Code from the other device").fill(code ?? "");
  await stranger.getByRole("button", { name: "Use it" }).click();
  report.check("the same code does not work twice", await stranger.getByText("That code is not valid").waitFor({ timeout: 3000 }).then(() => true, () => false));
  await laptop.getByRole("button", { name: "Sign out the other devices" }).click();
  report.check("the laptop says it signed the phone out", await laptop.getByText("One other device was signed out.").waitFor({ timeout: 3000 }).then(() => true, () => false));
  await phone.goto(dev.url);
  report.check("the phone is a stranger again, and Anna's booking is not there", (await shows(phone, "19:00: 2 seats")) && (await phone.getByText("Anna:").count()) === 0);
  await laptop.close();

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
