// Holds the compiled code of Skelpy Front to the evaluator (docs/design/compiled.md): pures compiled to JavaScript,
// those of the conformance suite's programs, of `conformance/compiled/edges.sky`, and of programs made at random, are
// called in Node and in a real browser, and each call gives the bytes the evaluator gives, or is left to it.
// `skelpy-compiled` (conformance/compiled) compiles them and asks the evaluator; `same.js`, beside it, makes the
// calls. Between the two, each mistake of `mistakes.js` is made on purpose and must be said by a call.
//
// And it holds the engine to the evaluator, the module of WebAssembly a page asks what its code does not compute:
// each pure of the same programs, compiled or not, is asked of it as a screen asks an expression (`asked.js`), and
// it is to answer each as the evaluator does, with the same steps. Each mistake of `engine-mistakes.js` is made on
// purpose in what asks it, and must be said.
// The browser needs Playwright (BROWSER=chromium, firefox, or webkit), which is not a dependency of this repository.
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { pathToFileURL } from "node:url";
import { loadBrowser, reporter } from "./lib/dev.ts";

type Result = { calls: number; answered: number; apart: string[] };
type Asked = { calls: number; apart: string[] };
type Mistake = { what: string; from: string; to: string };

const root = join(import.meta.dirname, "..");
const report = reporter();

// The command `SKELPY_COMPILED` names, or the one `cargo build --release -p skelpy-compiled` built.
const tool = process.env.SKELPY_COMPILED ?? join(root, "target", "release", process.platform === "win32" ? "skelpy-compiled.exe" : "skelpy-compiled");
if (!existsSync(tool)) {
  console.log(`FAIL no ${tool}: cargo build --release -p skelpy-compiled builds it, or SKELPY_COMPILED names another`);
  process.exit(1);
}
const dir = mkdtempSync(join(tmpdir(), "skelpy-compiled-"));
const copies = mkdtempSync(join(tmpdir(), "skelpy-mistakes-"));
const clear = () => {
  for (const folder of [dir, copies]) rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
};

function said(where: string, result: Result) {
  report.check(`${where}: ${result.answered} of ${result.calls} calls answered in JavaScript, each as the evaluator answers it`, result.calls > 0 && result.answered > 0 && result.apart.length === 0);
  for (const one of result.apart.slice(0, 20)) console.log(`  ${one.slice(0, 400)}`);
  if (result.apart.length > 20) console.log(`  and ${result.apart.length - 20} more`);
}

// The calls of a folder of modules, in Node: all of them, or until `enough` are apart.
async function calls(folder: string, programs: unknown, enough?: number): Promise<Result> {
  const { same } = await import(pathToFileURL(join(folder, "same.js")).href);
  return same(programs, (module: string) => import(pathToFileURL(join(folder, module)).href), enough);
}

function saidOfEngine(where: string, result: Asked) {
  report.check(`${where}: the engine answers each of ${result.calls} calls as the evaluator does, with its steps`, result.calls > 0 && result.apart.length === 0);
  for (const one of result.apart.slice(0, 20)) console.log(`  ${one.slice(0, 400)}`);
  if (result.apart.length > 20) console.log(`  and ${result.apart.length - 20} more`);
}

// What the engine of a folder answers, in Node: every call, or until `enough` are apart.
async function asks(folder: string, programs: unknown, enough?: number): Promise<Asked> {
  const { asked } = await import(pathToFileURL(join(folder, "asked.js")).href);
  return asked(programs, readFileSync(join(folder, "runtime", "engine.wasm")), enough);
}

// Node first, which every machine that runs this has. Then, still in Node, each mistake made on purpose: the folder
// is copied without its calls, the mistake is made in what the copy computes with, and the same calls are made of
// it, which a module of JavaScript is loaded once for and so needs a folder of its own.
try {
  const made = spawnSync(tool, [dir, join(root, "conformance")], { encoding: "utf8" });
  if (made.status !== 0) throw new Error(`skelpy-compiled failed: ${made.stdout}${made.stderr}`);
  console.log(made.stdout.split("\n").slice(0, 4).join("\n"));
  const programs = JSON.parse(readFileSync(join(dir, "calls.json"), "utf8"));
  said("Node", await calls(dir, programs));
  const { mistakes } = (await import(pathToFileURL(join(root, "conformance", "compiled", "mistakes.js")).href)) as {
    mistakes: Mistake[];
  };
  const values = readFileSync(join(dir, "runtime", "values.js"), "utf8");
  const unsaid: string[] = [];
  for (const [at, mistake] of mistakes.entries()) {
    if (values.split(mistake.from).length !== 2) {
      unsaid.push(`${mistake.what}: what it takes the place of is not in values.js exactly once`);
      continue;
    }
    const copy = join(copies, String(at));
    cpSync(dir, copy, { recursive: true, filter: (from) => !from.endsWith("calls.json") });
    writeFileSync(join(copy, "runtime", "values.js"), values.replace(mistake.from, () => mistake.to));
    if ((await calls(copy, programs, 1)).apart.length === 0) unsaid.push(`${mistake.what}: no call says it`);
  }
  report.check(`each of ${mistakes.length} mistakes made on purpose is said by a call`, mistakes.length > 0 && unsaid.length === 0);
  for (const one of unsaid) console.log(`  ${one}`);

  // The engine, and then each mistake made in what asks it, in a copy of the engine and of that alone.
  const asked = JSON.parse(readFileSync(join(dir, "asked.json"), "utf8"));
  saidOfEngine("Node", await asks(dir, asked));
  const { mistakes: ofEngine } = (await import(pathToFileURL(join(root, "conformance", "compiled", "engine-mistakes.js")).href)) as {
    mistakes: Mistake[];
  };
  const glue = readFileSync(join(dir, "runtime", "engine.js"), "utf8");
  const kept: string[] = [];
  for (const [at, mistake] of ofEngine.entries()) {
    if (glue.split(mistake.from).length !== 2) {
      kept.push(`${mistake.what}: what it takes the place of is not in engine.js exactly once`);
      continue;
    }
    const copy = join(copies, `engine-${at}`);
    cpSync(join(dir, "runtime"), join(copy, "runtime"), { recursive: true });
    cpSync(join(dir, "asked.js"), join(copy, "asked.js"));
    writeFileSync(join(copy, "runtime", "engine.js"), glue.replace(mistake.from, () => mistake.to));
    if ((await asks(copy, asked, 1)).apart.length === 0) kept.push(`${mistake.what}: no call says it`);
  }
  report.check(`each of ${ofEngine.length} mistakes made on purpose in what asks the engine is said by a call`, ofEngine.length > 0 && kept.length === 0);
  for (const one of kept) console.log(`  ${one}`);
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
const kinds: Record<string, string> = { ".js": "text/javascript", ".json": "application/json", ".wasm": "application/wasm" };
const server = createServer((request, response) => {
  const path = normalize(join(dir, new URL(request.url ?? "/", "http://localhost").pathname));
  const kind = kinds[extname(path)];
  if (path.startsWith(dir) && kind && existsSync(path)) {
    response.writeHead(200, { "content-type": kind });
    response.end(readFileSync(path));
  } else {
    response.writeHead(200, { "content-type": "text/html" });
    response.end("<!doctype html><title>compiled</title>");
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
    const { same } = await import(at);
    const programs = await (await fetch("/calls.json")).json();
    return same(programs, (module: string) => import(`/${module}`));
  }, "/same.js");
  said(`${process.env.BROWSER ?? "chromium"} ${browser.version()}`, result);
  const ofEngine: Asked = await page.evaluate(async (at: string) => {
    const { asked } = await import(at);
    const programs = await (await fetch("/asked.json")).json();
    return asked(programs, fetch("/runtime/engine.wasm"));
  }, "/asked.js");
  saidOfEngine(`${process.env.BROWSER ?? "chromium"} ${browser.version()}`, ofEngine);
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  server.close();
  clear();
}
process.exit(report.failed ? 1 : 0);
