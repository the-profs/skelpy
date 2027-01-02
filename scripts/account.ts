// Opens examples/stock/stock.sky in two browsers, each its own person, and checks /account in a real browser: the
// laptop shows a code, the phone types it and is the same person, the laptop's list shows both devices with this
// one first, and signing out the phone from the list leaves the laptop as it was and the phone a stranger.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { Page } from "playwright";
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("examples/stock/stock.sky", () => {});

try {
  const browser = await engine.launch();
  const open = async (who: string): Promise<Page> => {
    const page = await (await browser.newContext()).newPage();
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => msg.type() === "error" && problems.push(`${who}: ${msg.text()}`));
    await page.goto(dev.url);
    await page.waitForLoadState("networkidle");
    return page;
  };
  const devices = (page: Page) => page.locator("#devices li");

  const laptop = await open("laptop");
  const phone = await open("phone");
  await laptop.goto(new URL("/account", dev.url).toString());
  // The code comes with the answer of the server; a window not yet its person is told to open the app first, and
  // asks again.
  let code = "";
  for (let tries = 0; tries < 10 && !code; tries++) {
    await laptop.getByRole("button", { name: "Show a code" }).click();
    code = await laptop.waitForFunction(() => document.getElementById("code")!.textContent!.trim(), null, { timeout: 1000 }).then((handle) => handle.jsonValue() as Promise<string>, () => "");
  }
  report.check("the laptop shows a code", code.length > 5);
  await laptop.waitForFunction(() => document.querySelectorAll("#devices li").length === 1, null, { timeout: 3000 });
  report.check("the laptop's list holds this device alone", (await devices(laptop).first().textContent())?.startsWith("This device") ?? false);

  await phone.goto(new URL("/account", dev.url).toString());
  await phone.getByLabel("Code from the other device").fill(code);
  await phone.getByRole("button", { name: "Use it" }).click();
  await phone.waitForURL(dev.url, { timeout: 3000 });
  await phone.waitForLoadState("networkidle");

  await laptop.reload();
  await laptop.waitForFunction(() => document.querySelectorAll("#devices li").length === 2, null, { timeout: 3000 }).catch(() => {});
  report.check("the laptop's list shows both devices, this one first", (await devices(laptop).count()) === 2 && ((await devices(laptop).first().textContent()) ?? "").startsWith("This device"));
  const other = devices(laptop).nth(1);
  report.check("the phone is listed as seen", /seen /.test((await other.textContent()) ?? ""));
  await other.getByRole("button", { name: "Sign out" }).click();
  report.check("the laptop says the phone was signed out", await laptop.getByText("That device was signed out.").waitFor({ timeout: 3000 }).then(() => true, () => false));
  await laptop.waitForFunction(() => document.querySelectorAll("#devices li").length === 1, null, { timeout: 3000 }).catch(() => {});
  report.check("the list holds the laptop alone again", (await devices(laptop).count()) === 1);

  // The phone, signed out, is a stranger: its list is its own, of one device.
  await phone.goto(new URL("/account", dev.url).toString());
  await phone.waitForLoadState("networkidle");
  const strangers = await devices(phone).count();
  report.check("the phone is no longer the laptop's person", strangers <= 1);
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
