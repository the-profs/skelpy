// Shared by the browser checks: Playwright when it is installed, and a server on a copy of a program, so the log of
// the repository copy is never written.
import { spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const root = join(import.meta.dirname, "../..");

// The browser the check runs in: BROWSER=chromium (the default), firefox, or webkit.
export async function loadBrowser() {
  const name = process.env.BROWSER ?? "chromium";
  if (name !== "chromium" && name !== "firefox" && name !== "webkit") {
    console.log(`FAIL BROWSER is ${name}, and it is chromium, firefox, or webkit`);
    process.exit(1);
  }
  try {
    const engine = (await import("playwright"))[name];
    // CHROME names a browser already on the machine, for a run outside CI.
    const path = process.env.CHROME;
    if (!path) return engine;
    return {
      launch: (options: Parameters<typeof engine.launch>[0] = {}) => engine.launch({ ...options, executablePath: path }),
      launchPersistentContext: (dir: string, options: Parameters<typeof engine.launchPersistentContext>[1] = {}) =>
        engine.launchPersistentContext(dir, { ...options, executablePath: path }),
    } as typeof engine;
  } catch {
    // On a machine without Playwright the check is skipped. In CI a missing install is a failure.
    if (process.env.CI) {
      console.log("FAIL Playwright is not installed");
      process.exit(1);
    }
    console.log("browser check skipped: Playwright is not installed");
    process.exit(0);
  }
}

// The `skelpy` a check runs: the one `SKELPY_BIN` names, or the one `cargo build --release -p skelpy` built. A check in
// a browser measures any build the same way.
export function skelpyCommand(): string[] {
  const bin = process.env.SKELPY_BIN ?? join(root, "target", "release", process.platform === "win32" ? "skelpy.exe" : "skelpy");
  if (!existsSync(bin)) {
    console.log(`FAIL no ${bin}: cargo build --release -p skelpy builds it, or SKELPY_BIN names another`);
    process.exit(1);
  }
  return [bin];
}

// The server a check holds a program on: `skelpy dev`, or, when `SKELPY_SERVES` is `built`, the server `skelpy build`
// makes of the program, which is what a program that is deployed runs, with the page its people get: the compiled
// one, where every screen of it is compiled (docs/design/compiled.md, "With a Skelpy server"). `node
// scripts/browsers.ts` runs each check on both. A check of what only `skelpy dev` does asks `built`.
export const built = process.env.SKELPY_SERVES === "built";

// `logs` is what the server wrote to its log so far.
export type Server = { url: string; dir: string; stop: () => void; logs: () => string };

// A program of many files is copied with its folder; `env` is given to the server on top of this process's.
export async function startServer(program: string, before: (copy: string) => void = () => {}, options: { folder?: boolean; env?: Record<string, string> } = {}): Promise<Server> {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-browser-"));
  const copy = join(dir, basename(program));
  // A program with views is its folder, copied whole.
  if (options.folder || existsSync(join(dirname(join(root, program)), "sky.json"))) cpSync(dirname(join(root, program)), dir, { recursive: true });
  else cpSync(join(root, program), copy);
  before(copy);
  const [command, ...words] = skelpyCommand();
  const env = { ...process.env, ...options.env };
  let run = [command!, ...words, "dev", copy];
  // A built server listens at the port it is given, and keeps its log in the folder it is given: the program's,
  // where `skelpy dev` keeps it, so the operator's commands on the copy find it under both.
  let port = 0;
  if (built) {
    const made = spawnSync(command!, [...words, "build", basename(copy), "--host"], { cwd: dir, encoding: "utf8", env });
    if (made.status !== 0) throw new Error(`${program} was not built: ${made.stdout}${made.stderr}`);
    const targets = JSON.parse(readFileSync(join(dir, "dist", "targets.json"), "utf8")) as { ok: boolean; outfile: string }[];
    port = Number(env.PORT) || (await freePort());
    run = [targets.find((target) => target.ok)!.outfile, "--port", String(port), "--data", dir];
  }
  const server = spawn(run[0]!, run.slice(1), { stdio: ["ignore", "pipe", "pipe"], env });
  let logged = "";
  server.stderr.setEncoding("utf8").on("data", (chunk: string) => (logged += chunk));
  let seen = "";
  const exited = new Promise<number | string>((done) => server.once("close", (code, signal) => done(code ?? signal ?? "")));
  const url = await new Promise<string>((done) => {
    const timer = setTimeout(() => done(""), 15_000);
    server.stdout.setEncoding("utf8").on("data", (chunk: string) => {
      seen += chunk;
      // A built server says every address it listens on; the check opens it as it opens `skelpy dev`.
      const found = port ? (/http:\/\/[\w.]+:\d+/.test(seen) ? `http://localhost:${port}` : undefined) : seen.match(/http:\/\/localhost:\d+/)?.[0];
      if (found) {
        clearTimeout(timer);
        done(found);
      }
    });
    void exited.then(() => {
      clearTimeout(timer);
      done("");
    });
  });
  const end = () => {
    server.kill();
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  };
  if (!url) {
    // What it said on standard error, and how it ended, say why, as a port another process took.
    server.kill();
    const code = await Promise.race([exited, sleep(2_000).then(() => "running")]);
    end();
    throw new Error(`the server did not start (exit ${code}): ${seen}${logged}`);
  }
  return { url, dir, stop: end, logs: () => logged };
}

// Asks again until the answer is yes or the time is over. What a window shows arrives when the network brings it, and
// two things one call changes may be drawn a frame apart, so a check that reads once is a check that fails some days.
export async function until(check: () => Promise<boolean>, ms = 6000): Promise<boolean> {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((done) => setTimeout(done, 40))) if (await check()) return true;
  return false;
}

export function reporter() {
  let failed = false;
  return {
    check(name: string, ok: boolean) {
      console.log(`${ok ? "ok  " : "FAIL"} ${name}`);
      if (!ok) failed = true;
    },
    fail(message: string) {
      console.log(`FAIL ${message}`);
      failed = true;
    },
    get failed() {
      return failed;
    },
  };
}

// A port of this machine that nothing listens on now, for a server the script starts later. It is below the ports
// the systems hand out to whoever asks for any (from 32768 on Linux, 49152 on Windows and macOS), so a server started
// in between, which asks for any, is not given it.
export async function freePort(): Promise<number> {
  for (let tries = 0; tries < 100; tries++) {
    const port = 20_000 + Math.floor(Math.random() * 10_000);
    const free = await new Promise<boolean>((done) => {
      const probe = createServer();
      probe.once("error", () => done(false));
      probe.listen(port, "127.0.0.1", () => probe.close(() => done(true)));
    });
    if (free) return port;
  }
  throw new Error("no port from 20000 to 29999 is free");
}
