// The harvest of the conformance suite, second half: each program `record.ts` wrote down becomes a case of
// `cases/harvest/`, with what the TypeScript build's command says of it: `check --json`, and, when it compiles and
// has tests, `test`. The command is the oracle, so a case says what `skelpy` does, not what a test of the inside
// expected of it. Run again, it makes the folder again from nothing.
//
//   bun conformance/harvest/make.ts /tmp/harvest
import { createHash } from "crypto";
import { mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { dirname, join, resolve } from "path";

type Loaded = { from: string; entry: string; tests: boolean; files: Record<string, string>; blobs: Record<string, string> };

const source = process.argv[2];
if (!source) throw new Error("usage: bun conformance/harvest/make.ts <folder record.ts wrote>");
const root = resolve(import.meta.dir, "../..");
const cli = join(root, "src/serve/cli.ts");
const cases = join(root, "conformance/cases/harvest");

// One case for each program, named by the first test file that loads it. A program whose files name a folder of
// the machine the tests ran on, as a lock that names where a package was installed from, or a folder or a server a
// test made, is left out: it is not the same program on another machine, or in another run, and the cases of the
// tools hold what it is for.
const temp = [tmpdir(), realpathSync(tmpdir())];
// A folder a test made, named after it, or a server it started, on a port of this run.
const machine = /\bskelpy-[a-z]+-[A-Za-z0-9]{6}\b|\b127\.0\.0\.1:\d+/;
let placed = 0;
const programs = new Map<string, Loaded>();
for (const line of readFileSync(join(source, "programs.jsonl"), "utf8").split("\n")) {
  if (!line.trim()) continue;
  const loaded = JSON.parse(line) as Loaded;
  if (Object.values(loaded.files).some((text) => temp.some((dir) => text.includes(dir)) || machine.test(text))) {
    placed++;
    continue;
  }
  const key = createHash("sha256").update(JSON.stringify([loaded.entry, Object.entries(loaded.files).sort(), Object.entries(loaded.blobs).sort()])).digest("hex").slice(0, 12);
  const before = programs.get(key);
  if (!before || loaded.from < before.from) programs.set(key, loaded);
}

// A text as a case writes it: the case's folder as {{dir}}, braces as {{open}}, and lines ending in \n.
const asCase = (text: string, dir: string) => text.replaceAll("\r\n", "\n").replaceAll("{{", "{{open}}").replaceAll(dir, "{{dir}}");
// A text of TOML: JSON's escapes are TOML's.
const toml = (text: string) => JSON.stringify(text);

async function skelpy(dir: string, args: string[]): Promise<{ code: number; stdout: string; stderr: string } | null> {
  const proc = Bun.spawn([process.execPath, cli, ...args], { cwd: dir, stdout: "pipe", stderr: "pipe", env: { ...process.env, NO_COLOR: "1", TZ: "UTC" } });
  const timer = setTimeout(() => proc.kill(), 60_000);
  const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  clearTimeout(timer);
  return proc.signalCode ? null : { code, stdout, stderr };
}

function step(args: string[], out: { code: number; stdout: string; stderr: string }, dir: string): string {
  const lines = [`[[step]]`, `run = ${JSON.stringify(args)}`];
  if (out.code !== 0) lines.push(`exit = ${out.code}`);
  if (out.stdout) lines.push(`stdout = ${toml(asCase(out.stdout, dir))}`);
  if (out.stderr) lines.push(`stderr = ${toml(asCase(out.stderr, dir))}`);
  return lines.join("\n");
}

async function make(key: string, loaded: Loaded): Promise<string | null> {
  const stem = loaded.from.replace(/^test\//, "").replace(/\.test\.ts$/, "");
  const dir = join(cases, stem, key);
  // A program that reads a folder beside its own, a package at `../ui`, is put as deep in the case as it reads
  // above itself, so every file it reads is in the case.
  const depth = Math.max(0, ...[...Object.keys(loaded.files), ...Object.keys(loaded.blobs)].map((path) => /^(?:\.\.\/)*/.exec(path)![0].length / 3));
  const base = "program/".repeat(depth);
  const put = (path: string, data: string | Uint8Array) => {
    const at = join(dir, base, path);
    if (!at.startsWith(dir)) throw new Error(`${path} is outside the case`);
    mkdirSync(dirname(at), { recursive: true });
    writeFileSync(at, data);
  };
  for (const [path, text] of Object.entries(loaded.files)) put(path, text);
  for (const [path, bytes] of Object.entries(loaded.blobs)) if (!(path in loaded.files)) put(path, Buffer.from(bytes, "base64"));
  const entry = `${base}${loaded.entry}`;
  const checked = await skelpy(dir, ["check", entry, "--json"]);
  if (!checked) return `${dir}: check did not end`;
  const steps = [step(["check", entry, "--json"], checked, dir)];
  let about = `a program ${loaded.from} loads: what check says of it`;
  if (checked.code === 0) {
    // What the tools say of a program that compiles, as a person reads it.
    for (const tool of ["map", "surface", "processing", "place"]) {
      const said = await skelpy(dir, [tool, entry]);
      if (said) steps.push(step([tool, entry], said, dir));
    }
    about += ", what map, surface, processing, and place say";
    const tested = await skelpy(dir, ["test", entry]);
    if (tested && !/: no tests\n?$/.test(tested.stdout)) {
      steps.push(step(["test", entry], tested, dir));
      about += ", and what its tests say";
    }
  }
  writeFileSync(join(dir, "case.toml"), `about = ${toml(about)}\n\n${steps.join("\n\n")}\n`);
  return null;
}

rmSync(cases, { recursive: true, force: true });
const queue = [...programs.entries()];
const problems: string[] = [];
await Promise.all(
  Array.from({ length: 8 }, async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const problem = await make(...next);
      if (problem) problems.push(problem);
    }
  }),
);
console.log(`${programs.size} programs made into cases; ${placed} loads named a folder of this machine, and are left out`);
for (const problem of problems) console.log(problem);
