// Runs scripts/fixtures/nodes on three nodes of a cluster, each a server with its own log, and a browser window on
// two of them, and later the third: a counter added at each node shows in both windows, through the copy each node keeps of the other; a bump
// of every counter from the second window runs each on the node that holds it, and both windows show it; and the
// person of the first window, opened at the second node in the same browser, is the same person there, who bumps
// as theirs the counter they added; and what is typed quickly into an input whose `@input` runs on either node is
// kept whole, its last key last.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { Page } from "playwright";
import { freePort, loadBrowser, reporter, startServer, type Server } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
// Each node's port is one nothing listens on, below the ports the system hands out to whoever asks for any.
const ports = { a: await freePort(), b: 0, c: 0 };
do ports.b = await freePort(); while (ports.b === ports.a);
do ports.c = await freePort(); while (ports.c === ports.a || ports.c === ports.b);
const cluster = {
  SKELPY_NODES: `a=http://127.0.0.1:${ports.a},b=http://127.0.0.1:${ports.b},c=http://127.0.0.1:${ports.c}`,
  SKELPY_CLUSTER_KEY: "a key of the cluster, long enough to sign with",
};
const nodes: Server[] = [];

try {
  for (const node of ["a", "b", "c"] as const) nodes.push(await startServer("scripts/fixtures/nodes/app.sky", () => {}, { env: { ...cluster, SKELPY_NODE: node, PORT: String(ports[node]) } }));
  const browser = await engine.launch();
  const open = async (who: string, url: string): Promise<Page> => {
    const page = await (await browser.newContext()).newPage();
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => msg.type() === "error" && problems.push(`${who}: ${msg.text()}`));
    await page.goto(url);
    await page.waitForLoadState("networkidle");
    return page;
  };
  const counts = (page: Page) => page.locator("li .n").allTextContents();
  const shows = (page: Page, want: string[]) =>
    page
      .waitForFunction((want) => JSON.stringify([...document.querySelectorAll("li .n")].map((one) => one.textContent).sort()) === JSON.stringify(want), want, { timeout: 5000 })
      .then(() => true, () => false);

  const first = await open("a", nodes[0]!.url);
  const second = await open("b", nodes[1]!.url);
  await first.getByRole("button", { name: "Add" }).click();
  await second.getByRole("button", { name: "Add" }).click();
  report.check("the window of node a shows both counters, its own and node b's", await shows(first, ["0", "0"]));
  report.check("the window of node b shows both counters", await shows(second, ["0", "0"]));
  const here = (page: Page, count: number) =>
    page.waitForFunction((count) => document.querySelector(".here")?.textContent === `${count} here`, count, { timeout: 5000 }).then(() => true, () => false);
  report.check("each window counts the other's, on the other node, in its presence", (await here(first, 2)) && (await here(second, 2)));
  for (const button of await second.getByRole("button", { name: "Bump" }).all()) await button.click();
  report.check("each bump from node b ran on the node of its counter, and node b's window shows both", await shows(second, ["1", "1"]));
  report.check("node a's window shows both bumps", await shows(first, ["1", "1"]));
  report.check(`the counters read ${(await counts(first)).join(", ")} at node a`, (await counts(first)).length === 2);
  // The first window's browser at node b: the same cookie, the same person, whose account is on one of the nodes.
  const again = await first.context().newPage();
  again.on("pageerror", (err) => problems.push(`a at b: ${err.message}`));
  await again.goto(nodes[1]!.url);
  await again.waitForLoadState("networkidle");
  for (const button of await again.getByRole("button", { name: "Mine" }).all()) await button.click();
  report.check("the person of node a's window, at node b, bumps as theirs the counter they added", await shows(again, ["1", "11"]));
  report.check("and node a's window shows it", await shows(first, ["1", "11"]));
  // A live input at node b types into each counter, a call at each key, the ones of node a's counter sent there:
  // what was typed last is what both windows show.
  const typed = "abcdefghij";
  // Each counter in turn, the input cleared first, since the inputs share the screen's one local; and the next only
  // once this one's label shows, since an `@input` sends the local as it is when it runs, `s-live` after the key.
  const rows = await second.locator("li").all();
  for (const row of rows) {
    await row.locator("input.label").fill("");
    await row.locator("input.label").pressSequentially(typed, { delay: 5 });
    await row.locator(".shown", { hasText: typed }).waitFor({ timeout: 5000 }).catch(() => {});
  }
  const labels = (page: Page) =>
    page.waitForFunction((typed) => [...document.querySelectorAll(".shown")].every((one) => one.textContent === typed), typed, { timeout: 5000 }).then(() => true, () => false);
  const kept = (await labels(second)) && (await labels(first));
  report.check(`what a live input typed last is kept at the node of each counter, though the keys went over the network: ${(await second.locator(".shown").allTextContents()).join("|")} / ${(await first.locator(".shown").allTextContents()).join("|")}`, kept);
  // A third window, at node c, which holds no counter of its own: it sees both, and the others count it.
  const third = await open("c", nodes[2]!.url);
  report.check("the window of node c shows both counters", await shows(third, ["1", "11"]));
  report.check("node a's window counts the windows of all three nodes, and the calls a node sent are none of them", await here(first, 4));
  const logs = nodes.map((node) => node.logs()).join("\n");
  report.check("no node was refused a call or failed to reach the other", !/did not answer|runs on node/.test(logs));
  report.check("the console stays clean", problems.length === 0);
  for (const problem of problems) console.log(`  ${problem}`);
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  for (const node of nodes) node.stop();
}
process.exit(report.failed ? 1 : 0);
