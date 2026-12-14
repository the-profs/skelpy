// Runs scripts/fixtures/nodes on two nodes of a cluster, each a server with its own log, and a browser window on
// each: a counter added at each node shows in both windows, through the copy each node keeps of the other; a bump
// of every counter from the second window runs each on the node that holds it, and both windows show it.
// It needs Playwright with a browser (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import type { Page } from "playwright";
import { loadBrowser, reporter, startDev, type Dev } from "./lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const base = 21000 + Math.floor(Math.random() * 20000);
const ports = { a: base, b: base + 1 };
const cluster = {
  SKELPY_NODES: `a=http://127.0.0.1:${ports.a},b=http://127.0.0.1:${ports.b}`,
  SKELPY_CLUSTER_KEY: "a key of the cluster, long enough to sign with",
};
const nodes: Dev[] = [];

try {
  for (const node of ["a", "b"] as const) nodes.push(await startDev("scripts/fixtures/nodes/app.sky", () => {}, { env: { ...cluster, SKELPY_NODE: node, PORT: String(ports[node]) } }));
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
  for (const button of await second.getByRole("button", { name: "Bump" }).all()) await button.click();
  report.check("each bump from node b ran on the node of its counter, and node b's window shows both", await shows(second, ["1", "1"]));
  report.check("node a's window shows both bumps", await shows(first, ["1", "1"]));
  report.check(`the counters read ${(await counts(first)).join(", ")} at node a`, (await counts(first)).length === 2);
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
