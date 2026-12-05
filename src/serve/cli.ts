#!/usr/bin/env bun
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "fs";
import { basename, dirname, join, resolve } from "path";
import { createHmac } from "crypto";
import { addPackageSpec, createPackage, majorOf, mapTree, publishPackage, resolveProgram } from "../package/package.ts";
import { readSource } from "../syntax/source.ts";
import { carriedBy, collectProgram, payload } from "./bundle.ts";
import manifest from "../../package.json";
import { attachLog, copyLog, lockLog, logCutLine, logHolder, replaceFile } from "../log/disk.ts";
import { encode } from "../value/codec.ts";
import { rec, vint, vtext, type Value } from "../value/value.ts";
import { operatorText } from "../runtime/call/admit.ts";
import { World } from "../runtime/world.ts";
import { renderErrors } from "../errors/render.ts";
import { callArgs } from "./args.ts";
import { bundleRuntime, pageHtml, serveProgram, writeScreens } from "./http.ts";

// A built server is this command with a program after it. It serves that program, and is not a command.
const carried = carriedBy(process.execPath);
if (carried) {
  const args = process.argv.slice(2);
  const flag = (name: string) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
  if (args.includes("--version")) {
    console.log(`${carried.name} on skelpy ${carried.version}`);
    process.exit(0);
  }
  // The log is beside the server unless it is told where: `--data <folder>` or `SKELPY_DATA`.
  const data = flag("--data") ?? process.env.SKELPY_DATA ?? dirname(process.execPath);
  mkdirSync(data, { recursive: true });
  serveProgram(carried.files.get("app.sky") ?? "", {
    embedded: true,
    runtime: carried.runtime,
    tree: mapTree(carried.files),
    log: join(data, `${carried.name}.sky.log`),
  });
  // The server runs until it is stopped, and what follows is the command, which this binary is not.
  await new Promise(() => {});
}

// The systems a server is built for, besides this one.
const TARGETS = ["linux-x64", "windows-x64", "darwin-x64", "darwin-arm64"];

const [cmd, file, ...rest] = process.argv.slice(2);

// What a mistake in the program says, as a person reads it. Anything else is not the program's fault and keeps its own message.
// An error in a file of a package names that file and shows its line.
function report(err: unknown, path: string, source: string): never {
  const shown = renderErrors(err, path, source);
  console.error(shown ?? (err instanceof Error ? err.message : String(err)));
  process.exit(1);
}

// A log has one writer. When a server holds it, a command asks that server, and does not open the file behind
// its back; when a command holds it, another one waits for it to finish.
async function askServer(logPath: string, asked: Value): Promise<{ ok: boolean; failure?: string; reject?: string; bytes?: number } | null> {
  const holder = logHolder(logPath);
  if (!holder) return null;
  if (!holder.port || !holder.token) {
    console.error(`${logPath} is open in process ${holder.pid}; try again when it is done`);
    process.exit(1);
  }
  const res = await fetch(`http://127.0.0.1:${holder.port}/operator`, { method: "POST", headers: { "x-skelpy-operator": holder.token }, body: encode(asked) });
  if (!res.ok) {
    console.error(`the server in process ${holder.pid} refused: ${res.status}`);
    process.exit(1);
  }
  return (await res.json()) as { ok: boolean; failure?: string; reject?: string; bytes?: number };
}

function answered(outcome: { ok: boolean; failure?: string; reject?: string }, done: string): never {
  if (!outcome.ok) {
    console.error(outcome.failure ?? outcome.reject ?? "failed");
    process.exit(1);
  }
  console.log(done);
  process.exit(0);
}

function compiled(path: string, source: string): ReturnType<typeof resolveProgram> {
  try {
    return resolveProgram(source, dirname(resolve(path)));
  } catch (err) {
    return report(err, path, source);
  }
}

if (!cmd || ((cmd !== "test" && cmd !== "publish") && !file)) {
  console.log("usage: skelpy dev <file.sky> [--at <iso>] [--slow]\n       skelpy test [file.sky]\n       skelpy build <file.sky> [--host]\n       skelpy package <name>\n       skelpy add <path>\n       skelpy publish\n       skelpy call <effect> <file.sky> [arguments] [--remote <url>]\n       skelpy forget <id-hex> <file.sky>\n       skelpy copy <file.sky> <dest>");
  process.exit(cmd ? 1 : 0);
}

// A copy goes back in place of the log only while nothing holds the log, and only when it is a log of this program.
if (cmd === "restore") {
  const copy = file;
  const sky = rest[0];
  if (!copy || !sky) {
    console.error("usage: skelpy restore <copy> <file.sky>");
    process.exit(1);
  }
  const logPath = `${sky}.log`;
  const holder = logHolder(logPath);
  if (holder) {
    console.error(`${logPath} is open in process ${holder.pid}; stop it first`);
    process.exit(1);
  }
  const release = lockLog(logPath);
  try {
    const bytes = new Uint8Array(readFileSync(copy));
    const check = new World(compiled(sky, readSource(await Bun.file(sky).text())));
    check.loadLog(bytes);
    replaceFile(logPath, bytes);
    console.log(`restored ${check.log.length} events`);
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  } finally {
    release();
  }
  process.exit(0);
}
if (cmd === "copy") {
  const sky = file;
  const dest = rest[0];
  if (!sky || !dest) {
    console.error("usage: skelpy copy <file.sky> <dest>");
    process.exit(1);
  }
  const served = await askServer(`${sky}.log`, rec({ op: vtext("copy"), dest: vtext(resolve(dest)) }));
  if (served) {
    if (!served.ok) {
      console.error(served.failure ?? "failed");
      process.exit(1);
    }
    console.log(`copied ${served.bytes} bytes`);
    process.exit(0);
  }
  try {
    const copied = copyLog(`${sky}.log`, dest);
    console.log(`copied ${copied} bytes`);
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
  process.exit(0);
}
if (cmd === "package") {
  console.log(createPackage(process.cwd(), file!));
  process.exit(0);
}
if (cmd === "add") {
  try {
    const added = await addPackageSpec(process.cwd(), file!);
    const was = added.previous && added.previous !== added.version ? ` (was ${added.previous}${majorOf(added.previous) !== majorOf(added.version) ? ", a new major: read what changed" : ""})` : "";
    console.log(`${added.name} ${added.version}${was} ${added.hash}`);
  } catch (err) {
    console.error(renderErrors(err, file!, null) ?? (err instanceof Error ? err.message : String(err)));
    process.exit(1);
  }
  process.exit(0);
}
if (cmd === "forget") {
  const sky = rest[0];
  if (!file || !sky) {
    console.error("usage: skelpy forget <id-hex> <file.sky>");
    process.exit(1);
  }
  const text = readSource(await Bun.file(sky).text());
  const program = compiled(sky, text);
  const logPath = `${sky}.log`;
  // A person is named by the 32 hex digits of their Id, and nothing near it: a wrong one would forget someone else.
  if (!/^[0-9a-fA-F]{32}$/.test(file)) {
    console.error(`skelpy forget: ${file} is not an Id, which is 32 hex digits`);
    process.exit(1);
  }
  const bytes = new Uint8Array(16);
  for (let i = 0; i < 16; i++) bytes[i] = Number.parseInt(file.slice(i * 2, i * 2 + 2), 16);
  const id: Value = { t: "id", b: bytes };
  const served = await askServer(logPath, rec({ effect: vtext("forget"), args: { t: "list", xs: [id] } }));
  if (served) answered(served, "forgotten");
  const world = new World(program);
  const cut = attachLog(world, logPath);
  world.startClock(() => BigInt(Date.now()));
  if (cut) console.error(logCutLine(cut));
  const outcome = world.call("forget", "operator", [id], world.operatorId);
  world.flush?.();
  answered(outcome, "forgotten");
}
if (cmd === "call") {
  const effect = file!;
  const sky = rest[0];
  if (!sky) {
    console.error("usage: skelpy call <effect> <file.sky> [arguments] [--remote]");
    process.exit(1);
  }
  const text = readSource(await Bun.file(sky).text());
  const program = compiled(sky, text);
  const logPath = `${sky}.log`;
  const decl = program.effects.get(effect);
  if (!decl) {
    console.error(`unknown effect ${effect}`);
    process.exit(1);
  }
  let args: ReturnType<typeof callArgs>;
  try {
    const at = rest.indexOf("--remote");
    args = callArgs(effect, decl.params, rest.slice(1).filter((_, i) => at < 0 || (i + 1 !== at && i + 1 !== at + 1)));
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
  // `--remote <url>` sends the call, signed with the operator's key, to a server that may be on another machine.
  if (rest.includes("--remote")) {
    const url = rest[rest.indexOf("--remote") + 1];
    const secret = process.env.SKELPY_OPERATOR_KEY ?? "";
    if (!url || !/^https?:\/\//.test(url)) {
      console.error("skelpy call --remote takes the address of the server, https://...");
      process.exit(2);
    }
    if (secret === "") {
      console.error("skelpy call --remote signs with SKELPY_OPERATOR_KEY, and it is not set");
      process.exit(2);
    }
    const nonce = crypto.randomUUID();
    const time = BigInt(Date.now());
    const signature = createHmac("sha256", secret).update(operatorText(effect, args, time, nonce)).digest("hex");
    const stamp = rec({ key: vtext(process.env.SKELPY_OPERATOR_KEY_ID ?? "operator"), nonce: vtext(nonce), time: vint(time), signature: vtext(signature) });
    const res = await fetch(new URL("/operator", url), { method: "POST", body: encode(rec({ effect: vtext(effect), args: { t: "list", xs: args }, stamp })) });
    if (!res.ok) {
      console.error(`the server refused: ${res.status}`);
      process.exit(1);
    }
    answered((await res.json()) as { ok: boolean; failure?: string; reject?: string }, "ok");
  }
  const served = await askServer(logPath, rec({ effect: vtext(effect), args: { t: "list", xs: args } }));
  if (served) answered(served, "ok");
  const world = new World(program);
  const cut = attachLog(world, logPath);
  world.startClock(() => BigInt(Date.now()));
  if (cut) console.error(logCutLine(cut));
  const outcome = world.call(effect, "operator", args, world.operatorId);
  world.flush?.();
  answered(outcome, "ok");
}
if (cmd === "publish") {
  publishPackage(file ? resolve(file) : process.cwd());
  console.log("published");
  process.exit(0);
}

if (cmd === "test") {
  const files = file ? [file] : [...new Bun.Glob("examples/**/*.sky").scanSync("."), ...new Bun.Glob("projects/**/*.sky").scanSync(".")];
  let failed = 0;
  for (const path of files) {
    const source = readSource(await Bun.file(path).text());
    const errors = new World(compiled(path, source)).runTests();
    for (const error of errors) {
      failed++;
      console.error(`${path}: ${error}`);
    }
    if (errors.length === 0) console.log(`${path}: ok`);
  }
  process.exit(failed ? 1 : 0);
}

const source = readSource(await Bun.file(file!).text());
const at = rest.includes("--at") ? Date.parse(rest[rest.indexOf("--at") + 1] ?? "") : null;
const slow = rest.includes("--slow");

if (cmd === "build") {
  let files: Map<string, string>;
  try {
    files = collectProgram(file!, source);
  } catch (err) {
    report(err, file!, source);
  }
  const world = new World(compiled(file!, source));
  mkdirSync("dist/screens", { recursive: true });
  writeScreens("dist/screens", world);
  const js = await bundleRuntime();
  await Bun.write("dist/runtime.js", js);
  await Bun.write("dist/index.html", pageHtml());
  await Bun.write("dist/app.sky", source);
  const name = basename(file!).replace(/\.sky$/, "");
  const carried = payload({ name, version: manifest.version, runtime: js, files });
  const runtimes = rest.includes("--runtime") ? rest[rest.indexOf("--runtime") + 1] : undefined;
  const results: { target: string; ok: boolean; outfile: string; why?: string }[] = [];
  for (const target of rest.includes("--host") ? [hostTarget()] : [...new Set([hostTarget(), ...TARGETS])]) {
    const outfile = resolve("dist", `${name}-${target}${target.startsWith("windows") ? ".exe" : ""}`);
    const runtime = await runtimeFor(target, runtimes);
    if (typeof runtime !== "string" || !existsSync(runtime)) {
      results.push({ target, ok: false, outfile, why: runtime.why });
      console.error(`${target}: ${runtime.why}`);
      continue;
    }
    const bytes = new Uint8Array(readFileSync(runtime));
    const out = new Uint8Array(bytes.length + carried.length);
    out.set(bytes, 0);
    out.set(carried, bytes.length);
    writeFileSync(outfile, out);
    if (!target.startsWith("windows")) chmodSync(outfile, 0o755);
    results.push({ target, ok: true, outfile });
  }
  await Bun.write("dist/targets.json", `${JSON.stringify(results, null, 2)}\n`);
  const built = results.filter((item) => item.ok);
  if (built.length === 0) {
    console.error("built nothing");
    process.exit(1);
  }
  console.log(`built ${built.map((item) => basename(item.outfile)).join(", ")} (${world.prog.screens.size} screens)`);
  process.exit(0);
}

try {
  serveProgram(source, { file: file!, slow, at: at && !Number.isNaN(at) ? BigInt(at) : null });
} catch (err) {
  report(err, file!, source);
}

// The command of the system a server is built for, which it carries its program after. This one, when it was
// compiled for that system; one in the folder given by `--runtime`, as a release publishes them; or, from a checkout
// of this repository, one compiled now, which for another system needs the network.
async function runtimeFor(target: string, folder: string | undefined): Promise<string | { why: string }> {
  const exe = target.startsWith("windows") ? ".exe" : "";
  if (folder) {
    const path = resolve(folder, `skelpy-${target}${exe}`);
    return existsSync(path) ? path : { why: `no ${basename(path)} in ${folder}` };
  }
  const compiledCommand = !/^bun(\.exe)?$/.test(basename(process.execPath));
  if (compiledCommand) return target === hostTarget() ? process.execPath : { why: `give --runtime <folder> with skelpy-${target}${exe} to build for it` };
  const outfile = resolve("dist", ".runtime", `skelpy-${target}${exe}`);
  const proc = Bun.spawn([process.execPath, "build", join(import.meta.dir, "cli.ts"), "--compile", `--target=bun-${target}`, `--outfile=${outfile}`], { stdout: "pipe", stderr: "pipe" });
  if ((await proc.exited) !== 0) return { why: (await new Response(proc.stderr).text()).trim() || "did not compile" };
  return outfile;
}

function hostTarget(): string {
  if (process.platform === "win32") return "windows-x64";
  if (process.platform === "darwin") return process.arch === "arm64" ? "darwin-arm64" : "darwin-x64";
  return process.arch === "arm64" ? "linux-arm64" : "linux-x64";
}
