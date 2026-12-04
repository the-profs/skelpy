// Opens the stock example in a real browser: two windows, a click in one, the other follows,
// a reload keeps the number, and the console stays clean. It needs Playwright with Chromium,
// which is not a dependency of this repository. Without it the script says so and exits with 0.
import { cpSync, mkdtempSync, rmSync } from "fs";
import { tmpdir } from "os";
import { join } from "path";

let chromium: typeof import("playwright").chromium;
try {
  ({ chromium } = await import("playwright"));
} catch {
  console.log("browser check skipped: Playwright is not installed");
  process.exit(0);
}

const dir = mkdtempSync(join(tmpdir(), "skelpy-browser-"));
cpSync(join(import.meta.dir, "../examples/stock.sky"), join(dir, "stock.sky"));
const server = Bun.spawn(["bun", join(import.meta.dir, "../src/serve/cli.ts"), "dev", join(dir, "stock.sky")], { stdout: "pipe", stderr: "pipe" });

async function address(): Promise<string> {
  const reader = server.stdout.getReader();
  let seen = "";
  const stop = Date.now() + 15_000;
  while (Date.now() < stop) {
    const { value, done } = await reader.read();
    if (done) break;
    seen += new TextDecoder().decode(value);
    const found = seen.match(/http:\/\/localhost:\d+/);
    if (found) return found[0];
  }
  throw new Error(`the server did not start: ${seen}`);
}

const problems: string[] = [];
let failed = false;
function check(name: string, ok: boolean) {
  console.log(`${ok ? "ok  " : "FAIL"} ${name}`);
  if (!ok) failed = true;
}

try {
  const url = await address();
  const browser = await chromium.launch();
  const watch = (page: import("playwright").Page, who: string) => {
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => msg.type() === "error" && problems.push(`${who}: ${msg.text()}`));
  };
  // Each context has its own cookie, so the two windows are two people.
  const anna = await (await browser.newContext()).newPage();
  const luigi = await (await browser.newContext()).newPage();
  watch(anna, "anna");
  watch(luigi, "luigi");
  await anna.goto(url);
  await luigi.goto(url);

  const left = (page: import("playwright").Page, n: number) => page.getByText(`${n} left`).waitFor({ timeout: 3000 }).then(() => true, () => false);
  check("both windows start at 5", (await left(anna, 5)) && (await left(luigi, 5)));
  await anna.getByRole("button", { name: "buy" }).click();
  check("the window that clicked shows 4", await left(anna, 4));
  check("the other window follows without a reload", await left(luigi, 4));
  await luigi.getByRole("button", { name: "buy" }).click();
  check("a click in the second window reaches the first", await left(anna, 3));
  await luigi.reload();
  check("a reload keeps the number", await left(luigi, 3));
  check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  console.log(`FAIL ${err instanceof Error ? err.message : err}`);
  failed = true;
} finally {
  server.kill();
  rmSync(dir, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
