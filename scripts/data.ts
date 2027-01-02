// Opens a program of days, times of day, lengths of time, zones, a map, and a set in a real browser and checks that the window works
// out the calendar of a zone as the server does, from the table of zones its page is given; that an input holds a day
// and a length of time and says a text that is neither; that both read and write the same JSON; that a map is drawn, and drawn again as it changes; that an
// address holds a day; and that a program that reads no zone is not given the table.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { loadBrowser, reporter, startServer } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("scripts/fixtures/data/app.sky");

// Days around a change of the clocks, of zones on both sides of UTC, of half an hour, and by an offset.
const visits: [string, string][] = [
  ["2026-03-29", "Europe/Rome"],
  ["2026-10-25", "Europe/Rome"],
  ["2026-11-01", "America/New_York"],
  ["2026-04-05", "Australia/Lord_Howe"],
  ["2027-01-31", "Asia/Kolkata"],
  ["2028-02-29", "-03:30"],
  ["1999-12-31", "utc"],
];

try {
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  const asked: string[] = [];
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => msg.type() === "error" && problems.push(msg.text()));
  page.on("request", (req) => asked.push(new URL(req.url()).pathname));
  await page.goto(dev.url);
  const day = page.getByLabel("Day");
  const opens = page.getByLabel("Opens");
  const long = page.getByLabel("Long");
  const zone = page.getByLabel("Zone");
  const visit = page.getByRole("button", { name: "Visit" });
  await day.waitFor({ timeout: 3000 });
  report.check("the page is given the time zones, once", asked.filter((path) => /^\/zones\.[0-9a-f]{12}\.txt$/.test(path)).length === 1);
  report.check("an input of a day holds it", (await day.inputValue()) === "2026-03-29");
  report.check("one of a time of day holds it", (await opens.inputValue()) === "09:30");
  report.check("and one of a length of time its units", (await long.inputValue()) === "1h 30min");
  report.check("a tuple a pure gives is read by its places", (await page.locator("#long").textContent()) === "90 1 h 30 min");
  report.check("a hash is worked out in the window", (await page.locator("#hash").textContent()) === "ba7816bf OSaiBw");

  await day.fill("2026-01-31");
  report.check("a day moves by the calendar in the window", (await page.locator("#next").textContent()) === "2026-02-01 2026-02-28");
  await opens.fill("14:05");
  report.check("a time of day is read as it is given", (await page.locator("#opens").textContent()) === "14:05 14 late 13h 35min");
  await opens.fill("09:30");
  await long.fill("2h");
  report.check("a length of time is read as it is typed", (await page.locator("#long").textContent()) === "120 2 h 0 min");
  await long.fill("2 hours");
  report.check("a text that is none is said by its input", (await long.getAttribute("aria-invalid")) === "true");
  await visit.click();
  await page.waitForTimeout(300);
  report.check("and nothing is sent for it", (await page.locator("#visits li").count()) === 0);
  await long.fill("45min");
  await zone.fill("Mars/Base");
  report.check("a zone that is none is said by its input", (await zone.getAttribute("aria-invalid")) === "true");
  await visit.click();
  await page.waitForTimeout(300);
  report.check("and is not sent either", (await page.locator("#visits li").count()) === 0);

  report.check("a map is drawn in the order of its keys", (await page.locator("#table li").allTextContents()).join() === "cocoa: 400,tea: 250");
  report.check("and read by a key", (await page.locator("#tea").textContent()) === "250");
  const rows = page.locator("#visits li");
  for (const [at, [on, where]] of visits.entries()) {
    await day.fill(on);
    await zone.fill(where);
    await long.fill("45min");
    await visit.click();
    await rows.nth(at).waitFor({ timeout: 3000 });
  }
  const parts = await rows.evaluateAll((all) => all.map((row) => ["day", "hour", "server", "window", "tags", "long"].map((part) => row.querySelector(`.${part}`)?.textContent ?? "")));
  const apart = parts.filter(([, , server, window]) => !server || server !== window);
  report.check(`the window and the server read ${parts.length} days alike in their zones`, parts.length === visits.length && apart.length === 0);
  for (const [of, , server, window] of apart) console.log(`  ${of}\n    server ${server}\n    window ${window}`);
  report.check("half past nine is nine by the clock of each", parts.every(([, hour]) => hour === "9"));
  report.check("a set is counted, and a length of time shown", parts.every(([, , , , tags]) => tags === "2"));
  const json = await rows.evaluateAll((all) => all.map((row) => ["json", "told", "row"].map((part) => row.querySelector(`.${part}`)?.textContent ?? "")));
  report.check("the window and the server write the same JSON, and read it back", json.length === visits.length && json.every(([server, window]) => server !== "" && server === window));
  const told = JSON.parse(json[0]?.[0] ?? "null");
  report.check("which is what JSON is elsewhere", told.long === "PT45M" && JSON.stringify(told.plans) === '["Free",{"Paid":"0.1"},{"Shared":["9007199254740993",null]},{"Shared":[1,"è \\"one\\""]}]');
  report.check("a row is written with the fields that its view shows", json.every(([, , row]) => Object.keys(JSON.parse(row ?? "null")).join() === "day,id,json,long,opens,place,prices,said,tags,where"));
  report.check("the rows are sorted by their day", parts.map(([on]) => on).join() === visits.map(([on]) => on).sort().join());
  report.check("a map that grew is drawn again", (await page.locator("#table li").allTextContents()).includes("Asia/Kolkata: 7"));

  await page.getByRole("button", { name: "Open 2028-02-29" }).click();
  await page.locator("h1").waitFor({ timeout: 3000 });
  await page.reload();
  await page.locator("h1").waitFor({ timeout: 3000 });
  report.check("a day, a time of day, a zone, and a length of time in an address open the same screen again", (await page.locator("h1").textContent()) === "On 2028-02-29" && (await page.locator("#for").textContent()) === "45min" && (await page.locator("#from").textContent()) === "2028-02-29T09:30:00-03:30");

  await page.goto("about:blank");
  dev.stop();
  // The port of the first server is let go of as it ends.
  await page.waitForTimeout(500);
  const plain = await startServer("scripts/fixtures/numbers/app.sky");
  try {
    asked.length = 0;
    await page.goto(plain.url);
    await page.getByLabel("Level").waitFor({ timeout: 3000 });
    report.check("a program that reads no zone is not given them", !asked.some((path) => path.startsWith("/zones.")));
  } finally {
    plain.stop();
  }
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
