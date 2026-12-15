// Builds what a release publishes into release/, then starts what it built to see that it runs. It runs on Linux,
// macOS, and Windows, with Bun alone.
//
//   bun scripts/release.ts                 the command and the stock server for four systems (the release)
//   bun scripts/release.ts --host          the same for this system only (CI, on every push)
//   bun scripts/release.ts --tag v0.3.0    also checks that the tag is the version, and the changelog has it
//   bun scripts/release.ts --tag v0.3.0 --check   only that check
//
// It replaces dist/ and release/, and writes nothing under src/. The command is compiled from a generated entry
// in dist/ that carries the browser client, with the version and the commit written in. A server is the command of
// its system with the program after it, so the stock server is built by the command just compiled.
import { createHash } from "crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join, resolve } from "path";
import manifest from "../package.json";
import { PROGRAMS } from "./lib/checks.ts";

const root = resolve(import.meta.dir, "..");
process.chdir(root);
const args = process.argv.slice(2);
const value = (flag: string) => (args.includes(flag) ? args[args.indexOf(flag) + 1] : undefined);
const host = args.includes("--host");
const tag = value("--tag");

const step = (what: string) => console.log(`\n== ${what}`);
function stop(why: string): never {
  console.error(`release: ${why}`);
  process.exit(1);
}
function run(cmd: string[], opts: { cwd?: string; env?: Record<string, string> } = {}) {
  const proc = Bun.spawnSync(cmd, { cwd: opts.cwd ?? root, env: { ...process.env, ...opts.env }, stdout: "inherit", stderr: "inherit" });
  if (proc.exitCode !== 0) stop(`${cmd.join(" ")} exited ${proc.exitCode}`);
}
function output(cmd: string[]): string {
  const proc = Bun.spawnSync(cmd, { cwd: root, stdout: "pipe", stderr: "pipe" });
  if (proc.exitCode !== 0) stop(`${cmd.join(" ")} exited ${proc.exitCode}: ${new TextDecoder().decode(proc.stderr)}`);
  return new TextDecoder().decode(proc.stdout).trim();
}

// ---- what is published is what the tag says

step(`version ${manifest.version}`);
if (tag !== undefined) {
  if (tag !== `v${manifest.version}`) stop(`the tag is ${tag} and package.json says ${manifest.version}`);
  const changelog = readFileSync("CHANGELOG.md", "utf8");
  if (!new RegExp(`^## \\[${manifest.version.replaceAll(".", "\\.")}\\] - \\d{4}-\\d{2}-\\d{2}$`, "m").test(changelog)) {
    stop(`CHANGELOG.md has no section "## [${manifest.version}] - <date>"`);
  }
  console.log(`${tag} is the version, and the changelog has it`);
}
if (args.includes("--check")) process.exit(0);

const commit = process.env.GITHUB_SHA?.slice(0, 12) ?? output(["git", "rev-parse", "--short=12", "HEAD"]);

function hostTarget(): string {
  if (process.platform === "win32") return "windows-x64";
  if (process.platform === "darwin") return process.arch === "arm64" ? "darwin-arm64" : "darwin-x64";
  return process.arch === "arm64" ? "linux-arm64" : "linux-x64";
}
const here = hostTarget();
const targets = host ? [here] : ["linux-x64", "windows-x64", "darwin-x64", "darwin-arm64"];
const exe = (target: string) => (target.startsWith("windows") ? ".exe" : "");

rmSync("dist", { recursive: true, force: true });
rmSync("release", { recursive: true, force: true });
mkdirSync("dist", { recursive: true });
mkdirSync("release");

// ---- the command

step("bundle the browser client into the entry of the command");
const { bundleRuntime } = await import("../src/serve/http.ts");
const js = await bundleRuntime();
writeFileSync("dist/runtime.js", js);
// The client is set before the command is loaded, which reads it when it serves a page.
writeFileSync("dist/entry.ts", `(globalThis as { __SKELPY_RUNTIME__?: string }).__SKELPY_RUNTIME__ = ${JSON.stringify(js)};\nawait import("../src/serve/cli.ts");\n`);

step(`compile the command at ${commit}`);
for (const target of targets) {
  run([process.execPath, "build", "dist/entry.ts", "--compile", `--target=bun-${target}`, `--outfile=release/skelpy-${target}${exe(target)}`, "--define", `SKELPY_COMMIT=${JSON.stringify(commit)}`]);
}

// The stock server is built by the command that was just compiled, as a person who downloaded it would build one,
// from the commands of every system that this release has.
step("build the stock server with the command");
const command = resolve("release", `skelpy-${here}${exe(here)}`);
run([command, "build", "examples/stock/stock.sky", "--runtime", "release", ...(host ? ["--host"] : [])]);
for (const target of targets) copyFileSync(`dist/stock-${target}${exe(target)}`, `release/stock-${target}${exe(target)}`);
const stock = resolve("release", `stock-${here}${exe(here)}`);

// ---- what was built runs

step("run what was built");
const said = output([command, "--version"]);
if (!said.includes(manifest.version) || !said.includes(commit)) stop(`the command says "${said}", without ${manifest.version} and ${commit}`);
console.log(said);
// Every program of the repository, as CI runs them from source.
for (const folder of PROGRAMS) run([command, "test", folder]);

const freePort = () => {
  const probe = Bun.serve({ port: 0, fetch: () => new Response("") });
  const port = probe.port;
  probe.stop(true);
  return port;
};

// A server is started and asked for its page and its client, the way a person who downloaded it would.
async function serves(what: string, cmd: string[], cwd: string) {
  const port = freePort();
  const proc = Bun.spawn([...cmd, "--port", String(port)], { cwd, stdout: "pipe", stderr: "pipe" });
  let ok = false;
  try {
    for (let i = 0; i < 100 && !ok; i++) {
      const page = await fetch(`http://localhost:${port}/`).then((res) => res.ok, () => false);
      if (page) ok = (await fetch(`http://localhost:${port}/runtime.js`).then((res) => res.text(), () => "")).length > 1000;
      else await Bun.sleep(200);
    }
  } finally {
    proc.kill();
    await proc.exited;
  }
  if (!ok) stop(`${what} did not serve its page and its client:\n${await new Response(proc.stderr).text()}`);
  console.log(`${what} serves its page and its client`);
}

// The stock server goes alone into a folder, because that is how it is downloaded.
const alone = mkdtempSync(join(tmpdir(), "skelpy-release-"));
try {
  const lone = join(alone, `stock${exe(here)}`);
  copyFileSync(stock, lone);
  await serves("the stock server", [lone], alone);
  run([process.execPath, "scripts/keeps.ts", stock]);
  await serves("the command", [command, "dev", "examples/stock/stock.sky"], root);
} finally {
  rmSync(alone, { recursive: true, force: true });
}

// ---- what a person downloads is checked against what was built here

const files = readdirSync("release").filter((name) => name.startsWith("skelpy-") || name.startsWith("stock-")).sort();
writeFileSync("release/SHA256SUMS", files.map((name) => `${createHash("sha256").update(readFileSync(join("release", name))).digest("hex")}  ${name}\n`).join(""));
for (const name of [...files, "SHA256SUMS"]) console.log(`${name}  ${readFileSync(join("release", name)).length} bytes`);
console.log("\nrelease build ok");
if (!existsSync("release/SHA256SUMS")) stop("no SHA256SUMS");
