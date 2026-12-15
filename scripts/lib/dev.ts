// Shared by the browser checks: Playwright when it is installed, and a dev server on a copy of a
// program, so the log of the repository copy is never written.
import { cpSync, existsSync, mkdtempSync, rmSync } from "fs";
import { tmpdir } from "os";
import { basename, dirname, join } from "path";

const root = join(import.meta.dir, "../..");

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
    return { launch: (options: Parameters<typeof engine.launch>[0] = {}) => engine.launch({ ...options, executablePath: path }) } as typeof engine;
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

// The `skelpy` a check runs: the build `SKELPY_BIN` names, as the build in Rust of the foundation roadmap, or the
// TypeScript build of this repository. A check in a browser measures any build the same way.
export function skelpyCommand(): string[] {
  const bin = process.env.SKELPY_BIN;
  return bin ? [bin] : ["bun", join(root, "src/serve/cli.ts")];
}

// `logs` is what the server wrote to its log so far.
export type Dev = { url: string; dir: string; stop: () => void; logs: () => string };

// A program of many files is copied with its folder; `env` is given to the server on top of this process's.
export async function startDev(program: string, before: (copy: string) => void = () => {}, options: { folder?: boolean; env?: Record<string, string> } = {}): Promise<Dev> {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-browser-"));
  const copy = join(dir, basename(program));
  // A program with views is its folder, copied whole.
  if (options.folder || existsSync(join(dirname(join(root, program)), "sky.json"))) cpSync(dirname(join(root, program)), dir, { recursive: true });
  else cpSync(join(root, program), copy);
  before(copy);
  const server = Bun.spawn([...skelpyCommand(), "dev", copy], { stdout: "pipe", stderr: "pipe", env: { ...process.env, ...options.env } });
  let logged = "";
  const read = (async () => {
    const decoder = new TextDecoder();
    for await (const chunk of server.stderr) logged += decoder.decode(chunk);
  })();
  const reader = server.stdout.getReader();
  let seen = "";
  const stop = Date.now() + 15_000;
  let url = "";
  while (Date.now() < stop && !url) {
    const { value, done } = await reader.read();
    if (done) break;
    seen += new TextDecoder().decode(value);
    url = seen.match(/http:\/\/localhost:\d+/)?.[0] ?? "";
  }
  const end = () => {
    server.kill();
    rmSync(dir, { recursive: true, force: true });
  };
  if (!url) {
    // What it said on standard error, and how it ended, say why, as a port another process took.
    server.kill();
    const code = await Promise.race([server.exited, Bun.sleep(2_000).then(() => "running")]);
    await Promise.race([read, Bun.sleep(1_000)]);
    end();
    throw new Error(`the server did not start (exit ${code}): ${seen}${logged}`);
  }
  return { url, dir, stop: end, logs: () => logged };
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
export function freePort(): number {
  for (let tries = 0; tries < 100; tries++) {
    const port = 20_000 + Math.floor(Math.random() * 10_000);
    try {
      Bun.serve({ port, hostname: "127.0.0.1", fetch: () => new Response("") }).stop(true);
      return port;
    } catch {
      // Taken: another.
    }
  }
  throw new Error("no port from 20000 to 29999 is free");
}
