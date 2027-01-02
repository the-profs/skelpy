// Holds the session of a compiled page to the client's (docs/design/compiled.md, "Alone, and with a Skelpy server"):
// `skelpy-compiled sessions` writes windows, the things each did and the messages it was sent, with what the client's
// session (crates/skelpy-client) wrote and held after each: windows it makes with a seed, which no server is part of
// and which are the same each time, and windows of the programs of `examples/` and `projects/` on servers of its
// own. And deltas, pairs of values, and lengths of texts, with what the client makes of each. `sessions.js`, beside
// it, does each again with the session of a compiled page (crates/skelpy-front/js/session.js), in Node and in a real
// browser, which is to write the same bytes and hold the same values. Between the two, each mistake of
// `session-mistakes.js` is made on purpose and must be said by what is the same each time.
// The browser needs Playwright (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { execFile, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { availableParallelism, tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { pathToFileURL } from "node:url";
import { loadBrowser, reporter } from "./lib/dev.ts";

type Result = { apart: string[]; windows: number; steps: number; deltas: number; pairs: number };
type Mistake = { what: string; from: string; to: string };
type Recorded = { frames: string[]; windows: { made?: boolean }[]; deltas: unknown[]; chains: unknown[]; pairs: unknown[]; sizes: unknown[] };

const root = join(import.meta.dirname, "..");
const report = reporter();

// The command `SKELPY_COMPILED` names, or the one `cargo build --release -p skelpy-compiled` built.
const tool = process.env.SKELPY_COMPILED ?? join(root, "target", "release", process.platform === "win32" ? "skelpy-compiled.exe" : "skelpy-compiled");
if (!existsSync(tool)) {
  console.log(`FAIL no ${tool}: cargo build --release -p skelpy-compiled builds it, or SKELPY_COMPILED names another`);
  process.exit(1);
}
const dir = mkdtempSync(join(tmpdir(), "skelpy-sessions-"));
const copies = mkdtempSync(join(tmpdir(), "skelpy-session-mistakes-"));
const clear = () => {
  for (const folder of [dir, copies]) rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
};

function said(where: string, result: Result) {
  const held = `${result.steps} steps of ${result.windows} windows, ${result.deltas} deltas, and ${result.pairs} pairs of values`;
  const any = result.steps > 0 && result.deltas > 0 && result.pairs > 0;
  report.check(`${where}: ${held}, each as the client's session does it`, any && result.apart.length === 0);
  for (const one of result.apart.slice(0, 8)) console.log(`  ${one.slice(0, 3400)}`);
  if (result.apart.length > 8) console.log(`  and ${result.apart.length - 8} more`);
}

// One mistake, in a process of its own (conformance/compiled/session-mistaken.js, which says why): what is the same
// each time is done again with the session of a folder, and the process says why the mistake is not told, or nothing
// where it is. One that does not end is stopped, and one that holds more than a session has any use for stops itself.
const LONGEST = 60_000;
const MOST = 2048;
function mistaken(folder: string, fixed: string): Promise<string> {
  const runner = join(root, "conformance", "compiled", "session-mistaken.js");
  const given = [runner, pathToFileURL(join(folder, "sessions.js")).href, fixed, String(MOST)];
  return new Promise((done) => {
    execFile(process.execPath, given, { timeout: LONGEST, killSignal: "SIGKILL" }, (stop, out, errors) => {
      if (!stop) done(out);
      else if (errors.includes("holds more than")) done(`the session ${errors.trim()} with it`);
      else if (stop.killed) done(`the session does not end with it in ${LONGEST / 1000} seconds`);
      else done(`the process of the session stops with it: ${errors.trim().split("\n").at(-1) ?? stop.message}`);
    });
  });
}

// Node first, which every machine that runs this has. Then, still in Node, each mistake made on purpose: the folder
// is copied, the mistake is made in the session of the copy, and what no server was part of is done again with it:
// what a server answered is not the same each time, so a mistake only that told would be told one time and not the
// next.
try {
  const seed = process.env.SKELPY_SEED ? [process.env.SKELPY_SEED] : [];
  const made = spawnSync(tool, ["sessions", dir, root, ...seed], { encoding: "utf8" });
  if (made.status !== 0) throw new Error(`skelpy-compiled sessions failed: ${made.stdout}${made.stderr}`);
  console.log(made.stdout.trim().split("\n").at(-1));
  const recorded: Recorded = JSON.parse(readFileSync(join(dir, "sessions.json"), "utf8"));
  const { sessions } = await import(pathToFileURL(join(dir, "sessions.js")).href);
  said("Node", sessions(recorded));
  const { mistakes } = (await import(pathToFileURL(join(root, "conformance", "compiled", "session-mistakes.js")).href)) as {
    mistakes: Mistake[];
  };
  const fixed = { ...recorded, windows: recorded.windows.filter((window) => window.made) };
  const again = join(copies, "again.json");
  writeFileSync(again, JSON.stringify(fixed));
  const source = readFileSync(join(dir, "runtime", "session.js"), "utf8");
  const untold: string[] = mistakes.map(() => "");
  let next = 0;
  const lane = async () => {
    while (next < mistakes.length) {
      const at = next++;
      const mistake = mistakes[at];
      if (source.split(mistake.from).length !== 2) {
        untold[at] = "what it takes the place of is not in session.js exactly once";
        continue;
      }
      const copy = join(copies, String(at));
      cpSync(dir, copy, { recursive: true, filter: (from) => !from.endsWith("sessions.json") });
      writeFileSync(join(copy, "runtime", "session.js"), source.replace(mistake.from, () => mistake.to));
      untold[at] = await mistaken(copy, again);
    }
  };
  await Promise.all(Array.from({ length: Math.min(4, availableParallelism()) }, lane));
  const whole = fixed.windows.length > 0 && mistakes.length > 0 && untold.every((why) => why === "");
  const by = `one of ${fixed.windows.length} windows no server is part of, a delta, or a pair`;
  report.check(`each of ${mistakes.length} mistakes made on purpose is said by ${by}`, whole);
  for (const [at, why] of untold.entries()) if (why) console.log(`  ${mistakes[at].what}: ${why}`);
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
}
if (report.failed) {
  clear();
  process.exit(1);
}

// Then a real browser, where there is one: the folder as a site of this machine, which a page imports the same
// modules from.
const engine = await loadBrowser();
const kinds: Record<string, string> = { ".js": "text/javascript", ".json": "application/json" };
const server = createServer((request, response) => {
  const path = normalize(join(dir, new URL(request.url ?? "/", "http://localhost").pathname));
  const kind = kinds[extname(path)];
  if (path.startsWith(dir) && kind && existsSync(path)) {
    response.writeHead(200, { "content-type": kind });
    response.end(readFileSync(path));
  } else {
    response.writeHead(200, { "content-type": "text/html" });
    response.end("<!doctype html><title>sessions</title>");
  }
});
try {
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const address = server.address();
  const port = typeof address === "object" && address ? address.port : 0;
  const browser = await engine.launch();
  const page = await (await browser.newContext()).newPage();
  await page.goto(`http://127.0.0.1:${port}/`);
  // The page imports what Node imported, by its address: a name the types of this script do not look for.
  const result: Result = await page.evaluate(async (at: string) => {
    const { sessions } = await import(at);
    return sessions(await (await fetch("/sessions.json")).json());
  }, "/sessions.js");
  said(`${process.env.BROWSER ?? "chromium"} ${browser.version()}`, result);
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  server.close();
  clear();
}
process.exit(report.failed ? 1 : 0);
