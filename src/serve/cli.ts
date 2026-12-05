#!/usr/bin/env bun
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "fs";
import { dirname, resolve } from "path";
import { createHmac } from "crypto";
import { addPackage, addPackageUrl, createPackage, publishPackage, resolveProgram } from "../package/package.ts";
import { attachLog, copyLog, logCutLine } from "../log/disk.ts";
import { World } from "../runtime/world.ts";
import { renderErrors } from "../errors/render.ts";
import { callArgs } from "./args.ts";
import { bundleRuntime, pageHtml, serveProgram, writeScreens } from "./http.ts";

const [cmd, file, ...rest] = process.argv.slice(2);

// What a mistake in the program says, as a person reads it. Anything else is not the program's fault and keeps its own message.
// A program that uses packages has errors whose lines are in other files, so those show the place and not the line.
function report(err: unknown, path: string, source: string): never {
  const shown = renderErrors(err, path, /^\s*use\s/m.test(source) ? null : source);
  console.error(shown ?? (err instanceof Error ? err.message : String(err)));
  process.exit(1);
}

function compiled(path: string, source: string): ReturnType<typeof resolveProgram> {
  try {
    return resolveProgram(source, dirname(resolve(path)));
  } catch (err) {
    return report(err, path, source);
  }
}

if (!cmd || ((cmd !== "test" && cmd !== "publish") && !file)) {
  console.log("usage: skelpy dev <file.sky> [--at <iso>] [--slow]\n       skelpy test [file.sky]\n       skelpy build <file.sky> [--host]\n       skelpy package <name>\n       skelpy add <path>\n       skelpy publish\n       skelpy call <effect> <file.sky> [arguments] [--remote]\n       skelpy forget <id-hex> <file.sky>\n       skelpy copy <file.sky> <dest>");
  process.exit(cmd ? 1 : 0);
}

if (cmd === "copy") {
  const sky = file;
  const dest = rest[0];
  if (!sky || !dest) {
    console.error("usage: skelpy copy <file.sky> <dest>");
    process.exit(1);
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
  const registry = process.env.SKELPY_REGISTRY;
  const spec = file!;
  const remote = spec.startsWith("http://") || spec.startsWith("https://") || registry?.startsWith("http://") || registry?.startsWith("https://");
  const added = remote ? await addPackageUrl(process.cwd(), spec, registry) : addPackage(process.cwd(), spec, registry);
  console.log(`${added.name} ${added.version} ${added.hash}`);
  process.exit(0);
}
if (cmd === "forget") {
  const sky = rest[0];
  if (!file || !sky) {
    console.error("usage: skelpy forget <id-hex> <file.sky>");
    process.exit(1);
  }
  const text = await Bun.file(sky).text();
  const program = compiled(sky, text);
  const world = new World(program);
  const logPath = `${sky}.log`;
  const cut = attachLog(world, logPath);
  world.startClock(() => BigInt(Date.now()));
  if (cut) console.error(logCutLine(cut));
  // A person is named by the 32 hex digits of their Id, and nothing near it: a wrong one would forget someone else.
  if (!/^[0-9a-fA-F]{32}$/.test(file)) {
    console.error(`skelpy forget: ${file} is not an Id, which is 32 hex digits`);
    process.exit(1);
  }
  const bytes = new Uint8Array(16);
  for (let i = 0; i < 16; i++) bytes[i] = Number.parseInt(file.slice(i * 2, i * 2 + 2), 16);
  const outcome = world.call("forget", "operator", [{ t: "id", b: bytes }], world.operatorId);
  world.flush?.();
  if (!outcome.ok) {
    console.error(outcome.failure ?? outcome.reject ?? "failed");
    process.exit(1);
  }
  console.log("forgotten");
  process.exit(0);
}
if (cmd === "call") {
  const effect = file!;
  const sky = rest[0];
  if (!sky) {
    console.error("usage: skelpy call <effect> <file.sky> [arguments] [--remote]");
    process.exit(1);
  }
  const text = await Bun.file(sky).text();
  const program = compiled(sky, text);
  const world = new World(program);
  const logPath = `${sky}.log`;
  const cut = attachLog(world, logPath);
  world.startClock(() => BigInt(Date.now()));
  if (cut) console.error(logCutLine(cut));
  const remote = rest.includes("--remote");
  let stamp: { key: string; nonce: string; time: bigint; signature: string } | undefined;
  if (remote) {
    const secret = process.env.SKELPY_OPERATOR_KEY ?? "";
    const key = process.env.SKELPY_OPERATOR_KEY_ID ?? "operator";
    const nonce = crypto.randomUUID();
    const time = BigInt(Date.now());
    const signature = createHmac("sha256", secret).update(`${effect}.${time}.${nonce}`).digest("hex");
    stamp = { key, nonce, time, signature };
    const keysPath = `${dirname(resolve(sky))}/sky.operator.json`;
    if (existsSync(keysPath)) world.operatorKeys = JSON.parse(readFileSync(keysPath, "utf8")).keys ?? [];
  }
  const decl = program.effects.get(effect);
  if (!decl) {
    console.error(`unknown effect ${effect}`);
    process.exit(1);
  }
  let args: ReturnType<typeof callArgs>;
  try {
    args = callArgs(effect, decl.params, rest.slice(1).filter((word) => word !== "--remote"));
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
  const outcome = world.call(effect, "operator", args, world.operatorId, undefined, stamp);
  world.flush?.();
  if (!outcome.ok) {
    console.error(outcome.failure ?? outcome.reject ?? "failed");
    process.exit(1);
  }
  console.log("ok");
  process.exit(0);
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
    const source = await Bun.file(path).text();
    const errors = new World(compiled(path, source)).runTests();
    for (const error of errors) {
      failed++;
      console.error(`${path}: ${error}`);
    }
    if (errors.length === 0) console.log(`${path}: ok`);
  }
  process.exit(failed ? 1 : 0);
}

const source = await Bun.file(file!).text();
const at = rest.includes("--at") ? Date.parse(rest[rest.indexOf("--at") + 1] ?? "") : null;
const slow = rest.includes("--slow");

if (cmd === "build") {
  const world = new World(compiled(file!, source));
  mkdirSync("dist/screens", { recursive: true });
  writeScreens("dist/screens", world);
  const js = await bundleRuntime();
  await Bun.write("dist/runtime.js", js);
  await Bun.write("dist/index.html", pageHtml());
  await Bun.write("dist/app.sky", source);
  await Bun.write(
    "dist/entry.ts",
    `import { serveProgram } from "../src/serve/http.ts";\nconst source = ${JSON.stringify(source)};\nconst runtime = ${JSON.stringify(js)};\nserveProgram(source, { embedded: true, runtime });\n`,
  );
  const results = await compileTargets(rest.includes("--host"));
  await Bun.write("dist/targets.json", `${JSON.stringify(results, null, 2)}\n`);
  console.log(`built dist/ (${js.length} bytes of runtime, ${world.prog.screens.size} screens)`);
  process.exit(results.some((item) => item.ok) ? 0 : 1);
}

try {
  serveProgram(source, { file: file!, slow, at: at && !Number.isNaN(at) ? BigInt(at) : null });
} catch (err) {
  report(err, file!, source);
}

async function compileTargets(hostOnly: boolean): Promise<{ target: string; ok: boolean; outfile: string }[]> {
  const host = hostTarget();
  const targets = hostOnly ? [host] : [...new Set([host, "bun-windows-x64", "bun-linux-x64", "bun-darwin-x64", "bun-darwin-arm64"])];
  const results: { target: string; ok: boolean; outfile: string }[] = [];
  for (const target of targets) {
    const outfile = resolve("dist", `skelpy-${target}${target.includes("windows") ? ".exe" : ""}`);
    const proc = Bun.spawn([process.execPath, "build", resolve("dist/entry.ts"), "--compile", `--target=${target}`, `--outfile=${outfile}`], {
      stdout: "pipe",
      stderr: "pipe",
    });
    const code = await proc.exited;
    results.push({ target, ok: code === 0, outfile });
    if (code !== 0) {
      const err = await new Response(proc.stderr).text();
      console.error(err.trim() || `${target} did not compile`);
    }
  }
  return results;
}

function hostTarget(): string {
  if (process.platform === "win32") return "bun-windows-x64";
  if (process.platform === "darwin") return process.arch === "arm64" ? "bun-darwin-arm64" : "bun-darwin-x64";
  return process.arch === "arm64" ? "bun-linux-arm64" : "bun-linux-x64";
}
