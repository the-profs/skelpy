#!/usr/bin/env bun
import { SERVICE_MS } from "../outside/outside.ts";
import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "fs";
import { basename, dirname, isAbsolute, join, resolve } from "path";
import { createHmac } from "crypto";
import { addPackageSpec, checkLock, checkManifest, createPackage, diskTree, installLocked, entryOf, majorOf, mapTree, programUnits, publishPackage, resolveProgram } from "../package/package.ts";
import { showExpr } from "../syntax/show.ts";
import { sbomOf, securityReport, securityText } from "../tools/security.ts";
import { readSource } from "../syntax/source.ts";
import { carriedBy, collectProgram, ENTRY, payload } from "./bundle.ts";
import manifest from "../../package.json";
import { attachLog, copyLog, keysPath, lockLog, logCutLine, logHolder, readLogBytes } from "../log/disk.ts";
import { fileKeys } from "../log/keys.ts";
import { writeSqliteLog } from "../log/sqlite.ts";
import { problemsOf, statementsOf } from "../db/check.ts";
import { diagnosticsOf } from "../tools/diagnostics.ts";
import { diffMaps, fieldLine, mapText, programMap } from "../tools/map.ts";
import { surfacesOf, surfaceText } from "../tools/surface.ts";
import { whyHistory, whyReaches } from "../tools/why.ts";
import { exportPerson } from "../tools/person.ts";
import { processingOf, processingText } from "../tools/processing.ts";
import { serveMcp } from "../tools/mcp.ts";
import { moveDeclaration, MoveError } from "../tools/move.ts";
import { postgresDriver } from "../db/postgres.ts";
import { sqliteDriver } from "../db/sqlite.ts";
import { mysqlDriver } from "../db/mysql.ts";
import { encode } from "../value/codec.ts";
import { rec, setField, vint, vtext, type Value } from "../value/value.ts";
import { operatorText } from "../runtime/call/admit.ts";
import { World } from "../runtime/world.ts";
import { renderErrors } from "../errors/render.ts";
import { nearest } from "../errors/suggest.ts";
import { callArgs, resultText } from "./args.ts";
import { fixProgram } from "../tools/fix.ts";
import { simulate, simulateClusterTest, simulateTest } from "../runtime/simulate.ts";
import { groupDomain, nodeOf, parseNodes } from "../runtime/cluster.ts";
import { placeText } from "../check/place.ts";
import { writeAgents } from "../tools/agents.ts";
import { errorPages, errorsIntro } from "../tools/pages.ts";
import { bundleRuntime, pageHtml, serveProgram, takeOver, writeScreens } from "./http.ts";

// The commit a release was built from, written into the command when it is built (`--define`).
declare const SKELPY_COMMIT: string | undefined;
const COMMIT = typeof SKELPY_COMMIT === "string" ? SKELPY_COMMIT : "source";
const VERSION = `${manifest.version} (${COMMIT})`;

// The systems a server is built for, besides this one.
const TARGETS = ["linux-x64", "windows-x64", "darwin-x64", "darwin-arm64"];

// ---- the arguments

// A mistake in how a command is called. It says the usage and exits 2.
class Usage extends Error {}

type Kind = "switch" | "text" | "instant" | "port" | "url" | "count";
type Flag = { kind: Kind; value?: string; help: string };
type Parsed = { pos: string[]; flags: Map<string, string | true> };
type Command = { args: string; min: number; max: number; help: string; flags: Record<string, Flag>; run(a: Parsed): Promise<void> | void };

function flagValue(name: string, kind: Kind, value: string): string {
  if (kind === "instant" && (!/^\d{4}-\d{2}-\d{2}/.test(value) || Number.isNaN(Date.parse(value)))) throw new Usage(`${name} takes an instant such as 2026-12-05T10:00:00Z, and ${JSON.stringify(value)} is not one`);
  if (kind === "port" && (!/^\d{1,5}$/.test(value) || Number(value) > 65535)) throw new Usage(`${name} takes a port from 0 to 65535, and ${JSON.stringify(value)} is not one`);
  if (kind === "url" && !/^https?:\/\/[^/]/.test(value)) throw new Usage(`${name} takes an address such as https://example.com, and ${JSON.stringify(value)} is not one`);
  if (kind === "count" && (!/^\d{1,9}$/.test(value) || Number(value) < 1)) throw new Usage(`${name} takes a whole number from 1, and ${JSON.stringify(value)} is not one`);
  return value;
}

// Every flag is one the command has, every value is of its kind, and the positions are as many as it takes.
// After `--`, everything is a position, for an argument of `call` that starts with dashes.
function parseArgs(name: string, command: Command, argv: string[]): Parsed {
  const pos: string[] = [];
  const flags = new Map<string, string | true>();
  for (let i = 0; i < argv.length; i++) {
    const token = argv[i]!;
    if (token === "--") {
      pos.push(...argv.slice(i + 1));
      break;
    }
    if (!token.startsWith("--")) {
      pos.push(token);
      continue;
    }
    const eq = token.indexOf("=");
    const flag = eq < 0 ? token : token.slice(0, eq);
    const spec = command.flags[flag];
    if (!spec) {
      const near = nearest(flag, Object.keys(command.flags));
      throw new Usage(`skelpy ${name} has no flag ${flag}${near ? `; did you mean ${near}?` : ""}`);
    }
    if (flags.has(flag)) throw new Usage(`${flag} is given twice`);
    if (spec.kind === "switch") {
      if (eq >= 0) throw new Usage(`${flag} takes no value`);
      flags.set(flag, true);
      continue;
    }
    const value = eq >= 0 ? token.slice(eq + 1) : argv[++i];
    if (value === undefined) throw new Usage(`${flag} takes ${spec.value ?? "a value"}`);
    flags.set(flag, flagValue(flag, spec.kind, value));
  }
  if (pos.length < command.min || pos.length > command.max) throw new Usage(`skelpy ${name} takes ${command.args || "nothing"}`);
  return { pos, flags };
}

function usageOf(name: string, command: Command): string {
  const flags = Object.entries(command.flags).map(([flag, spec]) => `  ${`${flag}${spec.value ? ` ${spec.value}` : ""}`.padEnd(22)} ${spec.help}`);
  return [`usage: skelpy ${name}${command.args ? ` ${command.args}` : ""}`, "", `  ${command.help}`, ...(flags.length ? ["", ...flags] : [])].join("\n");
}

function usage(): string {
  const width = Math.max(...Object.entries(COMMANDS).map(([name, command]) => `${name} ${command.args}`.length));
  return [
    `skelpy ${VERSION}`,
    "",
    "usage: skelpy <command> [arguments]",
    "",
    ...Object.entries(COMMANDS).map(([name, command]) => `  ${`${name} ${command.args}`.padEnd(width)}   ${command.help}`),
    "",
    "skelpy <command> --help says more of one command. skelpy --version says the version.",
  ].join("\n");
}

// ---- what a command reads

// A program, read as the compiler reads it. A file that is not there is said in one line.
async function programText(path: string): Promise<string> {
  if (!existsSync(path) || !statSync(path).isFile()) throw new Error(`no file ${path}`);
  return readSource(await Bun.file(path).text());
}

// What a mistake in the program says, as a person reads it. An error in a file of a package names that file.
function report(err: unknown, path: string, source: string): never {
  const shown = renderErrors(err, path, source);
  if (shown === null) throw err;
  console.error(shown);
  process.exit(1);
}

function compiled(path: string, source: string, tests = false): ReturnType<typeof resolveProgram> {
  try {
    return resolveProgram(source, dirname(resolve(path)), basename(path), tests);
  } catch (err) {
    return report(err, path, source);
  }
}

// A log has one writer. When a server holds it, a command asks that server, and does not open the file behind
// its back; when a command holds it, another one waits for it to finish.
async function askServer(logPath: string, asked: Value): Promise<{ ok: boolean; failure?: string; reject?: string; result?: string; bytes?: number; path?: string } | null> {
  const holder = logHolder(logPath);
  if (!holder) return null;
  if (!holder.port || !holder.token) throw new Error(`${logPath} is open in process ${holder.pid}; try again when it is done`);
  const res = await fetch(`http://127.0.0.1:${holder.port}/operator`, { method: "POST", headers: { "x-skelpy-operator": holder.token }, body: encode(asked) });
  if (!res.ok) throw new Error(`the server in process ${holder.pid} refused: ${res.status}`);
  return (await res.json()) as { ok: boolean; failure?: string; reject?: string; result?: string; bytes?: number; path?: string };
}

function answered(outcome: { ok: boolean; failure?: string; reject?: string; result?: string }, done: string): never {
  if (!outcome.ok) {
    console.error(outcome.failure ?? outcome.reject ?? "failed");
    process.exit(1);
  }
  console.log(done);
  // What the effect gave back, on a line of its own, as the next call takes it.
  if (outcome.result) console.log(outcome.result);
  process.exit(0);
}

// The port a server listens on: `--port`, or `PORT`, or 4173. A value that is not a port is an error, not a default.
function portOf(a: Parsed): number {
  const given = a.flags.get("--port");
  if (typeof given === "string") return Number(given);
  const env = process.env.PORT;
  if (env === undefined || env === "") return 4173;
  return Number(flagValue("PORT", "port", env));
}

// The `.sky` files under a folder that `test` runs: not those of installed packages, of a build, or of hidden folders,
// and not a file that another one imports, which is a module of that program and is tested with it.
function programsUnder(dir: string): string[] {
  const all = filesUnder(dir);
  const imported = new Set<string>();
  for (const path of all) {
    try {
      const { files } = programUnits(readFileSync(path, "utf8"), dirname(path), basename(path));
      for (const module of files.keys()) imported.add(join(dirname(path), ...module.split("/")));
    } catch {
      // A file that does not compile is reported when it is run.
    }
  }
  return all.filter((path) => !imported.has(path));
}

function filesUnder(dir: string): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir).sort()) {
    if (name.startsWith(".") || name === "packages" || name === "node_modules" || name === "dist" || name === "release") continue;
    const path = join(dir, name);
    const stat = statSync(path);
    if (stat.isDirectory()) out.push(...filesUnder(path));
    // A test file is run with the module it tests, and is not a program.
    else if (name.endsWith(".sky") && !name.endsWith(".test.sky")) out.push(path);
  }
  return out;
}

// The folder of the program `add` installs into: the nearest one above that has a `sky.json` of a program, as git
// finds `.git`, or this one.
function programFolder(start: string): string {
  for (let dir = resolve(start); ; dir = dirname(dir)) {
    if (existsSync(join(dir, "sky.json")) && basename(dirname(dir)) !== "packages") return dir;
    if (dirname(dir) === dir) return resolve(start);
  }
}

// Each statement of a program asked of its database. Says each mistake where it is written, and how many there were.
async function checkDatabases(prog: ReturnType<typeof resolveProgram>, file: string): Promise<number> {
  const statements = statementsOf(prog);
  let problems = 0;
  for (const secret of prog.secrets) {
    if (secret.source !== "postgres" && secret.source !== "mysql" && secret.source !== "sqlite") continue;
    const mine = statements.filter((statement) => statement.db === secret.name);
    const address = secret.file ?? process.env[secret.env];
    if (!address) {
      console.error(`${secret.name}: not checked, since ${secret.env} is not set`);
      problems++;
      continue;
    }
    const driver = secret.source === "sqlite" ? sqliteDriver(isAbsolute(address) ? address : join(dirname(resolve(file)), address)) : secret.source === "mysql" ? mysqlDriver(address, { max: 1 }) : postgresDriver(address, { max: 1 });
    let wrong = 0;
    try {
      for (const statement of mine) {
        let found: string[];
        try {
          found = problemsOf(prog, statement, await driver.describe!(statement.sql, statement.write));
        } catch (err) {
          const error = err as { errno?: string; message?: string };
          found = [`${error.message ?? String(err)}${error.errno ? ` (${error.errno})` : ""}`];
        }
        for (const problem of found) console.error(`${statement.at.file ?? file}:${statement.at.line}:${statement.at.col}: ${secret.name}: ${problem}`);
        wrong += found.length;
      }
    } finally {
      await driver.close?.();
    }
    console.log(`${secret.name}: ${mine.length} statement${mine.length === 1 ? "" : "s"}, ${wrong ? `${wrong} mistake${wrong === 1 ? "" : "s"}` : "ok"}`);
    problems += wrong;
  }
  return problems;
}

// ---- the commands

const PORT: Flag = { kind: "port", value: "<port>", help: "the port to listen on; PORT, or 4173" };

const COMMANDS: Record<string, Command> = {
  dev: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "serve a program while it is written, on this machine",
    flags: {
      "--port": PORT,
      "--host": { kind: "text", value: "<address>", help: "the address to listen on: 0.0.0.0 for every one; this machine only when not given" },
      "--slow": { kind: "switch", help: "send as a slow network would" },
      "--at": { kind: "instant", value: "<instant>", help: "show the state as it was at that instant, read only" },
      "--take-over": { kind: "switch", help: "take the place of the server that holds the log, once this version is checked against it" },
    },
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const port = portOf(a);
      const source = await programText(file);
      const at = a.flags.get("--at");
      const host = a.flags.get("--host");
      try {
        const opts = {
          file,
          slow: a.flags.has("--slow"),
          at: typeof at === "string" ? BigInt(Date.parse(at)) : null,
          port,
          hostname: typeof host === "string" ? host : "127.0.0.1",
        };
        if (a.flags.has("--take-over")) await takeOver(source, opts);
        else serveProgram(source, opts);
      } catch (err) {
        report(err, file, source);
      }
      await new Promise(() => {});
    },
  },
  check: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "compile a program and say every mistake, without running it",
    flags: {
      "--db": { kind: "switch", help: "ask each database the program connects to about each of its statements; the address is read from the environment, as the server reads it" },
      "--json": { kind: "switch", help: "print the mistakes as JSON, each with its file, line, column, reason, help, kind, and the edits that mend it when the compiler is sure of them" },
      "--fix": { kind: "switch", help: "make the edits the compiler is sure of in the program's files, say each, and check again" },
      "--log": { kind: "text", value: "<file.log>", help: "read that log, also while a server holds it, and say what of it the program would lose, as a new version is checked before it takes over" },
    },
    async run(a) {
      const file = entryOf(a.pos[0]!);
      if (a.flags.has("--fix")) {
        const fixed = fixProgram(file);
        for (const item of fixed.made) console.log(`${item.file}:${item.line}:${item.col}: ${item.title}`);
        for (const note of fixed.notes) console.log(`note: ${note}`);
        if (fixed.made.length === 0) console.log("nothing the compiler is sure how to mend");
      }
      if (a.flags.has("--json")) {
        const source = await programText(file);
        try {
          resolveProgram(source, dirname(resolve(file)), basename(file));
          console.log(JSON.stringify({ ok: true, errors: [] }));
          process.exit(0);
        } catch (err) {
          const errors = diagnosticsOf(err, file, source);
          if (!errors) throw err;
          console.log(JSON.stringify({ ok: false, errors }));
          process.exit(1);
        }
      }
      const prog = compiled(file, await programText(file));
      const count = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
      console.log(`${file}: ok (${count(prog.screens.size, "screen")}, ${count(prog.effects.size - 1, "effect")})`);
      const log = a.flags.get("--log");
      if (typeof log === "string") {
        if (!existsSync(log)) throw new Usage(`${log} is not there`);
        // Read as a server opens it, without its lock and without running what waits in it: what it refuses, this says.
        try {
          const read = World.reading(prog, readLogBytes(log));
          console.log(`${log}: the program reads it whole (${count(read.log.length, "event")})`);
        } catch (err) {
          for (const line of (err instanceof Error ? err.message : String(err)).split("\n")) console.error(`${log}: ${line}`);
          process.exit(1);
        }
      }
      if (!a.flags.has("--db")) return;
      const problems = await checkDatabases(prog, file);
      process.exit(problems ? 1 : 0);
    },
  },
  security: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "write the program's security report, as the Cyber Resilience Act asks a product's technical documentation, and its software bill of materials in CycloneDX, running its tests and their simulation as evidence",
    flags: {
      "--out": { kind: "text", value: "<folder>", help: "where to write security.md and sbom.cdx.json; security/ beside the program" },
      "--json": { kind: "switch", help: "print the report as JSON, with the bill of materials, and write nothing" },
      "--check": { kind: "switch", help: "write nothing, and exit 1 when the manufacturer has something still to give, or a test fails" },
      "--runs": { kind: "count", value: "<n>", help: "how many times each test runs under the simulation; 1000" },
    },
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const dir = dirname(resolve(file));
      const prog = compiled(file, await programText(file), true);
      const manifestPath = join(dir, "sky.json");
      const manifestJson = existsSync(manifestPath) ? checkManifest(JSON.parse(readFileSync(manifestPath, "utf8")), true) : null;
      const lockPath = join(dir, "sky.lock.json");
      const lock = existsSync(lockPath) ? checkLock(JSON.parse(readFileSync(lockPath, "utf8"))) : null;
      const product = {
        name: manifestJson?.name ?? basename(file).replace(/\.sky$/, ""),
        version: manifestJson?.version ?? "0.0.0",
        skelpy: manifest.version,
        runtime: Bun.version,
        security: manifestJson?.security ?? {},
      };
      // The evidence: each test run once, and then under the simulation, which a report holds as it found it.
      const runs = Number(a.flags.get("--runs") ?? 1000);
      const evidence = {
        tests: prog.tests.map((test) => test.name),
        failures: new World(prog).runTests(),
        runs,
        simulated: simulate(prog, runs),
        invariants: prog.invariants.map((rule) => showExpr(rule.expr)),
      };
      const world = new World(prog);
      const limits = { socketsPerAddress: world.socketsPerAddress, socketsPerPerson: world.socketsPerPerson, newPeoplePerHour: world.addressQuota, callsPerHour: world.callQuota, bytesPerHour: world.byteQuota, jobsWaiting: world.afterQuota };
      const report = securityReport(prog, product, limits, evidence);
      const sbom = sbomOf(prog, product, lock && lock.format === 2 ? lock : null, (path) => (existsSync(join(dir, path)) ? new Uint8Array(readFileSync(join(dir, path))) : null));
      const failing = report.missing.length > 0 || evidence.simulated.some((one) => one.broken);
      if (a.flags.has("--json")) {
        console.log(JSON.stringify({ ...report, sbom }, null, 2));
        process.exit(0);
      }
      if (a.flags.has("--check")) {
        for (const line of report.missing) console.error(`missing: ${line}`);
        for (const one of evidence.simulated) if (one.broken) console.error(`broken: ${one.test}, seed ${one.broken.seed}: ${one.broken.reason}`);
        if (!failing) console.log(`${file}: the security report has all it asks for`);
        process.exit(failing ? 1 : 0);
      }
      const out = typeof a.flags.get("--out") === "string" ? resolve(a.flags.get("--out") as string) : join(dir, "security");
      mkdirSync(out, { recursive: true });
      writeFileSync(join(out, "security.md"), securityText(report));
      writeFileSync(join(out, "sbom.cdx.json"), `${JSON.stringify(sbom, null, 2)}\n`);
      console.log(`wrote ${join(out, "security.md")} and ${join(out, "sbom.cdx.json")}`);
      if (report.missing.length) console.log(`the manufacturer has still to give: ${report.missing.length} thing${report.missing.length === 1 ? "" : "s"}, listed at the end`);
    },
  },
  agents: {
    args: "[folder]",
    min: 0,
    max: 1,
    help: "write into a program's folder what an AI agent needs to write Skelpy: .mcp.json, a section of AGENTS.md, and an Agent Skill, matched to this version",
    flags: { "--check": { kind: "switch", help: "write nothing, and exit 1 if a file is not as this version would write it" } },
    run(a) {
      const folder = resolve(a.pos[0] ?? ".");
      if (!existsSync(folder) || !statSync(folder).isDirectory()) throw new Error(`no folder ${folder}`);
      const check = a.flags.has("--check");
      const done = writeAgents(folder, manifest.version, check);
      for (const one of done) console.log(one.done === "kept" ? `kept: ${one.file}` : `${one.file}: ${one.done}`);
      if (check && done.some((one) => one.done === "stale")) {
        console.error("skelpy agents writes them for this version");
        process.exit(1);
      }
    },
  },
  mcp: {
    args: "[folder]",
    min: 0,
    max: 1,
    help: "serve the language to an AI agent over MCP, on standard input and output: its documentation, and check, test, and map of the programs under the folder",
    flags: {},
    async run(a) {
      const root = resolve(a.pos[0] ?? ".");
      if (!existsSync(root) || !statSync(root).isDirectory()) throw new Error(`no folder ${root}`);
      // Standard output carries the protocol and nothing else: anything a program or skelpy would print goes to
      // standard error.
      console.log = (...items: unknown[]) => console.error(...items);
      await serveMcp(root, manifest.version, Bun.stdin.stream() as unknown as AsyncIterable<Uint8Array>, (line) => process.stdout.write(`${line}\n`));
    },
  },
  move: {
    args: "<from> <to> <file.sky | folder>",
    min: 3,
    max: 3,
    help: "move a declaration to another module, orders.place to billing.place: every file that names it is rewritten, and a stored name gets the was that keeps the log readable",
    flags: {},
    async run(a) {
      const file = entryOf(a.pos[2]!);
      const dir = dirname(resolve(file));
      try {
        const done = moveDeclaration(diskTree(dir), basename(file), a.pos[0]!, a.pos[1]!);
        for (const [path, text] of done.files) {
          const full = join(dir, ...path.split("/"));
          mkdirSync(dirname(full), { recursive: true });
          writeFileSync(full, text);
        }
        for (const line of done.said) console.log(line);
      } catch (err) {
        if (err instanceof MoveError) {
          console.error(err.message);
          process.exit(1);
        }
        throw err;
      }
    },
  },
  explain: {
    args: "[name]",
    min: 0,
    max: 1,
    help: "print the page of a kind of mistake, as check names it: what it means, and the program mended; with no name, the list",
    flags: {},
    run(a) {
      const pages = errorPages();
      const wanted = a.pos[0];
      if (wanted === undefined) {
        console.log(`${errorsIntro()}\n`);
        for (const page of pages) console.log(`${page.code.padEnd(24)} ${page.title}`);
        return;
      }
      const page = pages.find((item) => item.code === wanted);
      if (!page) {
        const near = nearest(wanted, pages.map((item) => item.code));
        throw new Error(`no mistake is named ${wanted}${near ? `; did you mean ${near}?` : ""}; skelpy explain lists them`);
      }
      console.log(page.text);
    },
  },
  map: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "print the rules of a program in its own words: who may call each effect, what it changes and sends, what each screen shows",
    flags: {
      "--json": { kind: "switch", help: "print the map as JSON" },
      "--diff": { kind: "text", value: "<file.sky | folder>", help: "say what changed from that version of the program to this one" },
      "--field": { kind: "text", value: "<Record.field>", help: "say only who sees that field, and through what" },
    },
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const map = programMap(compiled(file, await programText(file)));
      const other = a.flags.get("--diff");
      if (typeof other === "string") {
        const before = entryOf(other);
        const changes = diffMaps(programMap(compiled(before, await programText(before))), map);
        if (a.flags.has("--json")) console.log(JSON.stringify(changes));
        else console.log(changes.length ? changes.join("\n") : "no change to the rules");
        return;
      }
      const field = a.flags.get("--field");
      if (typeof field === "string") {
        const line = fieldLine(map, field);
        if (!line) {
          const near = nearest(field, map.fields.map((item) => item.name));
          throw new Error(`no field is named ${field}${near ? `; did you mean ${near}?` : ""}; a field is written Record.field`);
        }
        console.log(a.flags.has("--json") ? JSON.stringify(map.fields.find((item) => item.name === field)) : line);
        return;
      }
      console.log(a.flags.has("--json") ? JSON.stringify(map, null, 2) : mapText(map));
    },
  },
  surface: {
    args: "<file.sky | folder> [Screen]",
    min: 1,
    max: 2,
    help: "print what a screen receives and may do: each name it reads and where it lives, each effect it may call and what that changes",
    flags: { "--json": { kind: "switch", help: "print the surface as JSON" } },
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const prog = compiled(file, await programText(file));
      const surfaces = surfacesOf(prog, a.pos[1]);
      console.log(a.flags.has("--json") ? JSON.stringify(a.pos[1] ? surfaces[0] : surfaces, null, 2) : surfaces.map(surfaceText).join("\n\n"));
    },
  },
  processing: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "print the record of processing (GDPR article 30): each purpose, the personal data kept for it, who receives it, and how long it is kept",
    flags: { "--json": { kind: "switch", help: "print the record as JSON" } },
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const record = processingOf(compiled(file, await programText(file)));
      console.log(a.flags.has("--json") ? JSON.stringify(record, null, 2) : processingText(record));
    },
  },
  place: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "print where each domain of a program runs on many nodes: what stays together, what is spread by row, and why",
    flags: { "--nodes": { kind: "text", value: "<a,b,c>", help: "the names of the nodes, to say the node of each group" } },
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const prog = compiled(file, await programText(file));
      const given = a.flags.get("--nodes");
      const nodes = typeof given === "string" ? parseNodes(given).map((node) => node.name) : null;
      console.log(placeText(prog, nodes ? (group) => nodeOf(nodes, groupDomain(group)) : undefined));
    },
  },
  why: {
    args: "<file.sky | folder> [Screen] <name>",
    min: 2,
    max: 3,
    help: "say why a value is what it is: with a screen, through which flow, view, and allow it reaches the screen; without, which events of the log changed it, who called them, and when",
    flags: {},
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const prog = compiled(file, await programText(file));
      if (a.pos.length === 3) {
        console.log(whyReaches(prog, a.pos[1]!, a.pos[2]!).join("\n"));
        return;
      }
      const logPath = `${file}.log`;
      if (!existsSync(logPath)) throw new Error(`${logPath} is not there: the program has no events yet`);
      const world = World.reading(prog, readLogBytes(logPath));
      console.log(whyHistory(prog, world.log, a.pos[1]!, world.named).join("\n"));
    },
  },
  graph: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "print the files of a program and what each one imports and uses",
    flags: {},
    async run(a) {
      const file = entryOf(a.pos[0]!);
      const source = await programText(file);
      let units: ReturnType<typeof programUnits>["units"];
      try {
        units = programUnits(source, dirname(resolve(file)), basename(file)).units;
      } catch (err) {
        report(err, file, source);
      }
      // The entry first, then each module in the order it is read, each after what it imports.
      // A view names the program's file by its name, which is the module "" once read.
      const entryName = basename(file).replace(/\.sky$/, "");
      for (const unit of [...units].sort((x, y) => (x.path === "" ? -1 : y.path === "" ? 1 : 0))) {
        console.log(unit.file ?? (unit.path === "" ? basename(file) : `${unit.path.split(".").join("/")}.sky`));
        for (const item of unit.items) {
          if (item.k === "use") console.log(`  use ${item.package} (package)`);
          if (item.k !== "import") continue;
          const module = item.module === "" ? entryName : item.module;
          const as = item.as && item.as !== module.split(".").at(-1) ? ` as ${item.as}` : "";
          console.log(`  ${item.exported ? "export import" : "import"} ${module}${as}${item.names ? ` { ${item.names.map((n) => (n.as === n.name ? n.name : `${n.name} as ${n.as}`)).join(", ")} }` : ""}`);
        }
      }
    },
  },
  test: {
    args: "[file.sky | folder]",
    min: 0,
    max: 1,
    help: "run the tests of a program, or of every program under a folder",
    flags: {
      "--simulate": { kind: "switch", help: "run each test many times, with messages delayed, reordered, and delivered twice, the clock moving, and the server stopping between commits; say the seed that breaks a rule" },
      "--runs": { kind: "count", value: "<n>", help: "how many times each test runs under --simulate; 1000" },
      "--seed": { kind: "count", value: "<seed>", help: "under --simulate, run this seed alone and say each of its steps" },
      "--nodes": { kind: "count", value: "<n>", help: "under --simulate, run each test on n nodes of a cluster, with a network that loses, repeats, and goes silent; 1" },
    },
    async run(a) {
      const target = a.pos[0] ?? ".";
      const simulating = a.flags.has("--simulate");
      if (!simulating && (a.flags.has("--runs") || a.flags.has("--seed") || a.flags.has("--nodes"))) throw new Usage("--runs, --seed, and --nodes are for --simulate");
      if (!existsSync(target)) throw new Error(`no file or folder ${target}`);
      // A folder with a sky.json that names its main is one program; any other folder holds programs.
      const one = statSync(target).isDirectory() && existsSync(join(target, "sky.json")) && entryOf(target);
      const files = one ? [one] : statSync(target).isDirectory() ? programsUnder(target) : [target];
      let failed = 0;
      let tests = 0;
      let programs = 0;
      for (const path of files) {
        const prog = compiled(path, await programText(path), true);
        if (prog.tests.length === 0) {
          console.log(`${path}: no tests`);
          continue;
        }
        programs++;
        tests += prog.tests.length;
        if (simulating) {
          failed += simulated(path, prog, a);
          continue;
        }
        const errors = new World(prog).runTests();
        for (const error of errors) console.error(`${path}: ${error}`);
        failed += errors.length;
        if (errors.length === 0) console.log(`${path}: ok`);
      }
      if (programs === 0) {
        console.error(`no tests in ${target}`);
        process.exit(1);
      }
      console.log(`${tests} tests in ${programs} program${programs === 1 ? "" : "s"}${failed ? `, ${failed} failed` : ""}`);
      process.exit(failed ? 1 : 0);
    },
  },
  build: {
    args: "<file.sky | folder>",
    min: 1,
    max: 1,
    help: "write dist/: the screens, the browser runtime, and a server of the program for each system",
    flags: {
      "--host": { kind: "switch", help: "build the server for this system only" },
      "--runtime": { kind: "text", value: "<folder>", help: "the folder of the skelpy commands for the other systems" },
    },
    async run(a) {
      await build(entryOf(a.pos[0]!), a);
    },
  },
  package: {
    args: "<name>",
    min: 1,
    max: 1,
    help: "make a package in a new folder",
    flags: {},
    run(a) {
      console.log(createPackage(process.cwd(), a.pos[0]!));
    },
  },
  install: {
    args: "",
    min: 0,
    max: 0,
    help: "put back in packages/ every package of sky.lock.json, each checked against its hash, so a checkout need not hold packages/",
    flags: {},
    async run() {
      const done = await installLocked(programFolder(process.cwd()), process.env.SKELPY_REGISTRY);
      for (const one of done) console.log(`${one.name} ${one.version} ${one.done}`);
      if (done.length === 0) console.log("sky.lock.json holds no package");
    },
  },
  add: {
    args: "<folder | url | name>",
    min: 1,
    max: 1,
    help: "install a package into the program of this folder, or of the nearest one above with a sky.json",
    flags: {},
    async run(a) {
      const spec = a.pos[0]!;
      const added = await addPackageSpec(programFolder(process.cwd()), spec, process.env.SKELPY_REGISTRY, process.cwd());
      const was = added.previous && added.previous !== added.version ? ` (was ${added.previous}${majorOf(added.previous) !== majorOf(added.version) ? ", a new major: read what changed" : ""})` : "";
      console.log(`${added.name} ${added.version}${was} ${added.hash}`);
    },
  },
  publish: {
    args: "[folder]",
    min: 0,
    max: 1,
    help: "check a package and write the signatures of what it exports",
    flags: {},
    run(a) {
      const signed = publishPackage(resolve(a.pos[0] ?? "."));
      console.log(`published ${signed.length} exports`);
    },
  },
  call: {
    args: "<effect> <file.sky | folder> [arguments...]",
    min: 2,
    max: Infinity,
    help: "call an effect as the operator, on the log or through the server that holds it",
    flags: {
      "--remote": { kind: "url", value: "<url>", help: "send the call to a server, signed with SKELPY_OPERATOR_KEY" },
      "--in": { kind: "text", value: "<id>", help: "the organisation the call runs in, in a program with a tenant" },
    },
    run: call,
  },
  operator: {
    args: "<link | unlink> <file.sky | folder>",
    min: 2,
    max: 2,
    help: "link prints a code that makes a window the operator, given at /account; unlink makes every window that is the operator a stranger again",
    flags: {},
    async run(a) {
      const what = a.pos[0]!;
      if (what !== "link" && what !== "unlink") throw new Usage(`operator takes link or unlink, and ${JSON.stringify(what)} is neither`);
      await operator(what, entryOf(a.pos[1]!));
    },
  },
  person: {
    args: "<id-hex> <file.sky | folder>",
    min: 2,
    max: 2,
    help: "print as JSON everything the program holds about one person: their values, the rows that name them, and the calls they made",
    flags: {},
    async run(a) {
      const id = idFromHex(a.pos[0]!);
      const sky = entryOf(a.pos[1]!);
      const prog = compiled(sky, await programText(sky));
      const logPath = `${sky}.log`;
      // Read as the server would read it after a restart, with the keys that open the person's values.
      const keys = existsSync(keysPath(logPath)) ? fileKeys(keysPath(logPath)) : undefined;
      const world = existsSync(logPath) ? World.reading(prog, readLogBytes(logPath), keys) : new World(prog);
      const held = exportPerson(prog, world.shared, world.log, id, world.forgotten(id));
      world.keys.close();
      console.log(JSON.stringify(held, null, 2));
    },
  },
  forget: {
    args: "<id-hex> <file.sky | folder>",
    min: 2,
    max: 2,
    help: "clear what is personal of one person, named by the 32 hex digits of their Id",
    flags: {},
    async run(a) {
      await forget(a.pos[0]!, entryOf(a.pos[1]!));
    },
  },
  copy: {
    args: "<file.sky | folder> <dest>",
    min: 2,
    max: 2,
    help: "write the log of a program to another file, or into a folder",
    flags: {},
    async run(a) {
      await copy(entryOf(a.pos[0]!), a.pos[1]!);
    },
  },
  restore: {
    args: "<copy> <file.sky | folder>",
    min: 2,
    max: 2,
    help: "put a copy back as the log of a program, while nothing holds the log",
    flags: {},
    async run(a) {
      await restore(a.pos[0]!, entryOf(a.pos[1]!));
    },
  },
};

// The tests of one program under --simulate: each test so many times, or one seed with its steps. A seed that breaks
// a rule is said with the steps that led there, and the command that replays it.
function simulated(path: string, prog: ReturnType<typeof resolveProgram>, a: Parsed): number {
  const seed = a.flags.get("--seed");
  const nodes = Number(a.flags.get("--nodes") ?? "1");
  if (nodes < 1 || nodes > 26) throw new Usage("--nodes is from 1 to 26");
  const on = nodes > 1 ? ` --nodes ${nodes}` : "";
  let broken = 0;
  if (typeof seed === "string") {
    for (const test of prog.tests) {
      const found = nodes > 1 ? simulateClusterTest(prog, test, Number(seed), nodes) : simulateTest(prog, test, Number(seed));
      if (!found) {
        console.log(`${path}: "${test.name}" holds with seed ${seed}`);
        continue;
      }
      broken++;
      console.error(`${path}: "${test.name}" breaks with seed ${seed}: ${found.reason}\n${found.trace.map((step) => `  ${step}`).join("\n")}`);
    }
    return broken;
  }
  const runs = Number(a.flags.get("--runs") ?? "1000");
  for (const result of simulate(prog, runs, 1, nodes)) {
    if (!result.broken) {
      console.log(`${path}: "${result.test}" holds in ${result.runs} runs`);
      continue;
    }
    broken++;
    const steps = result.broken.trace.slice(-12);
    console.error(`${path}: "${result.test}" breaks with seed ${result.broken.seed}: ${result.broken.reason}\n  the last steps:\n${steps.map((step) => `    ${step}`).join("\n")}\n  replay it: skelpy test ${path} --simulate${on} --seed ${result.broken.seed}`);
  }
  return broken;
}

async function call(a: Parsed) {
  const [effect, given, ...values] = a.pos as [string, string, ...string[]];
  const sky = entryOf(given);
  const program = compiled(sky, await programText(sky));
  const decl = program.effects.get(effect);
  if (!decl) {
    const near = nearest(effect, program.effects.keys());
    throw new Error(`${sky} has no effect ${effect}${near ? `; did you mean ${near}?` : ""}`);
  }
  const args = callArgs(effect, decl.params, values);
  const within = a.flags.get("--in");
  const tenant = typeof within === "string" ? idFromHex(within) : undefined;
  if (tenant && !program.tenant) throw new Usage(`--in names an organisation, and ${sky} keeps none apart`);
  if (program.tenant && !decl.place && !tenant && effect !== "forget") throw new Usage(`${effect} runs inside an organisation, so the call says which: --in <id>`);
  const asked = rec({ effect: vtext(effect), args: { t: "list", xs: args }, ...(tenant ? { in: tenant } : {}) });
  // `--remote <url>` sends the call, signed with the operator's key, to a server that may be on another machine.
  const remote = a.flags.get("--remote");
  if (typeof remote === "string") {
    const secret = process.env.SKELPY_OPERATOR_KEY ?? "";
    if (secret === "") throw new Usage("skelpy call --remote signs with SKELPY_OPERATOR_KEY, and it is not set");
    const nonce = crypto.randomUUID();
    const time = BigInt(Date.now());
    const signature = createHmac("sha256", secret).update(operatorText(effect, args, time, nonce, tenant)).digest("hex");
    const stamp = rec({ key: vtext(process.env.SKELPY_OPERATOR_KEY_ID ?? "operator"), nonce: vtext(nonce), time: vint(time), signature: vtext(signature) });
    const res = await fetch(new URL("/operator", remote), { method: "POST", body: encode(setField(asked, "stamp", stamp)) });
    if (!res.ok) throw new Error(`the server refused: ${res.status}`);
    answered((await res.json()) as { ok: boolean; failure?: string; reject?: string; result?: string }, "ok");
  }
  const logPath = `${sky}.log`;
  const served = await askServer(logPath, asked);
  if (served) answered(served, "ok");
  const world = new World(program);
  world.dataDir = dirname(resolve(logPath));
  const cut = attachLog(world, logPath);
  world.startClock(() => BigInt(Date.now()));
  if (cut) console.error(logCutLine(cut));
  const outcome = await world.inTenant(tenant, () => world.callAndWait(effect, "operator", args, world.operatorId));
  // The writes to a database that the call sent are answered before the command lets go of the connections; one
  // that is not answered in time stays in the outbox, and the server sends it when it starts.
  await world.writesSettled(10_000);
  await world.closeDatabases();
  world.flush?.();
  answered(outcome.ok ? { ok: true, result: resultText(outcome.result) } : { ok: false, failure: outcome.failure, reject: outcome.reject }, "ok");
}

// A person is named by the 32 hex digits of their Id, and nothing near it: a wrong one would be someone else.
function idFromHex(hex: string): Value {
  if (!/^[0-9a-fA-F]{32}$/.test(hex)) throw new Error(`${hex} is not an Id, which is 32 hex digits`);
  const bytes = new Uint8Array(16);
  for (let i = 0; i < 16; i++) bytes[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return { t: "id", b: bytes };
}

async function forget(hex: string, sky: string) {
  const id = idFromHex(hex);
  const program = compiled(sky, await programText(sky));
  const logPath = `${sky}.log`;
  const served = (await askServer(logPath, rec({ effect: vtext("forget"), args: { t: "list", xs: [id] } }))) as (Parameters<typeof answered>[0] & { erasing?: string[] }) | null;
  if (served) answered(served, forgottenText(served.erasing ?? []));
  const world = new World(program);
  const cut = attachLog(world, logPath);
  world.startClock(() => BigInt(Date.now()));
  if (cut) console.error(logCutLine(cut));
  const outcome = world.call("forget", "operator", [id], world.operatorId);
  // A service that deletes a person is asked now; a person is forgotten once each has said it did.
  if (outcome.ok && world.erasing(id).length) {
    world.deliverCrossings();
    await world.writesSettled(SERVICE_MS + 1000);
    world.deliverCrossings();
  }
  world.flush?.();
  answered({ ok: outcome.ok, failure: outcome.failure, reject: outcome.reject }, forgottenText(outcome.ok ? world.erasing(id) : []));
}

// What `forget` says: forgotten, or forgotten here with the services that have not yet deleted the person.
function forgottenText(waiting: string[]): string {
  if (!waiting.length) return "forgotten";
  const one = waiting.length === 1;
  return `forgotten here; ${waiting.join(" and ")} ${one ? "has" : "have"} not yet said ${one ? "it" : "they"} deleted the person, and the server asks again until ${one ? "it does" : "they do"}`;
}

// The operator in a window. A code lives in the server that runs, so `link` asks it; `unlink` asks it too, or, when
// no server runs, signs the operator's windows out of the log itself.
async function operator(what: "link" | "unlink", sky: string) {
  const program = compiled(sky, await programText(sky));
  const logPath = `${sky}.log`;
  const served = (await askServer(logPath, rec({ op: vtext(`operator-${what}`) }))) as unknown as { ok: boolean; code?: string; minutes?: number; gone?: number } | null;
  if (what === "link") {
    if (!served) throw new Error(`no server runs ${sky}: the code is held by the server, so start it first`);
    console.log(`${served.code}\nGive it at /account in the window that is to be the operator, within ${served.minutes} minutes. It works once.`);
    return;
  }
  let gone = served?.gone;
  if (!served) {
    const world = new World(program);
    attachLog(world, logPath);
    gone = world.unlinkOperator();
    world.flush?.();
    world.closeLog?.();
  }
  console.log(gone ? `${gone} window${gone === 1 ? " is" : "s are"} no longer the operator` : "no window was the operator");
}

// A copy is read back by the program before the command says it is done, so a copy that would not load is known now.
async function copy(sky: string, dest: string) {
  const program = compiled(sky, await programText(sky));
  const served = await askServer(`${sky}.log`, rec({ op: vtext("copy"), dest: vtext(resolve(dest)) }));
  if (served && !served.ok) throw new Error(served.failure ?? "the copy failed");
  const copied = served ? { bytes: served.bytes ?? 0, path: served.path ?? dest } : copyLog(`${sky}.log`, dest);
  const check = World.reading(program, readLogBytes(copied.path));
  console.log(`copied ${copied.bytes} bytes, ${check.log.length} events, to ${copied.path}`);
  // The copy holds each person's values sealed; the keys that open them are not in it.
  if (existsSync(keysPath(`${sky}.log`))) console.log(`the keys of its people stay in ${keysPath(`${sky}.log`)}: back that file up apart`);
}

// A copy goes back in place of the log only while nothing holds the log, and only when it is a log of this program.
async function restore(copyPath: string, sky: string) {
  const logPath = `${sky}.log`;
  const holder = logHolder(logPath);
  if (holder) throw new Error(`${logPath} is open in process ${holder.pid}; stop it first`);
  if (!existsSync(copyPath)) throw new Error(`no file ${copyPath}`);
  const program = compiled(sky, await programText(sky));
  const release = lockLog(logPath);
  try {
    const bytes = readLogBytes(copyPath);
    const check = World.reading(program, bytes);
    // The log goes back in SQLite, whatever form the copy is in.
    writeSqliteLog(logPath, bytes);
    console.log(`restored ${check.log.length} events`);
  } finally {
    release();
  }
}

async function build(file: string, a: Parsed) {
  const source = await programText(file);
  let files: Map<string, string>;
  const blobs = new Map<string, Uint8Array>();
  try {
    files = collectProgram(file, source, blobs);
  } catch (err) {
    report(err, file, source);
  }
  const world = new World(compiled(file, source));
  mkdirSync("dist/screens", { recursive: true });
  writeScreens("dist/screens", world);
  const js = await bundleRuntime();
  await Bun.write("dist/runtime.js", js);
  await Bun.write("dist/index.html", pageHtml([], world.prog));
  await Bun.write("dist/app.sky", source);
  const name = basename(file).replace(/\.sky$/, "");
  const carried = payload({ name, version: manifest.version, runtime: js, files, blobs });
  const runtimes = a.flags.get("--runtime");
  const results: { target: string; ok: boolean; outfile: string; why?: string }[] = [];
  for (const target of a.flags.has("--host") ? [hostTarget()] : [...new Set([hostTarget(), ...TARGETS])]) {
    const outfile = resolve("dist", `${name}-${target}${target.startsWith("windows") ? ".exe" : ""}`);
    const runtime = await runtimeFor(target, typeof runtimes === "string" ? runtimes : undefined);
    if (typeof runtime !== "string" || !existsSync(runtime)) {
      results.push({ target, ok: false, outfile, why: typeof runtime === "string" ? `no ${runtime}` : runtime.why });
      console.error(`${target}: ${typeof runtime === "string" ? `no ${runtime}` : runtime.why}`);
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
  if (built.length === 0) throw new Error("built nothing");
  console.log(`built ${built.map((item) => basename(item.outfile)).join(", ")} (${world.prog.screens.size} screen${world.prog.screens.size === 1 ? "" : "s"})`);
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

// ---- a built server

// A built server is this command with a program after it. It serves that program, and is not a command.
const SERVER: Command = {
  args: "",
  min: 0,
  max: 0,
  help: "serve the program this server carries",
  flags: {
    "--data": { kind: "text", value: "<folder>", help: "where the log is; SKELPY_DATA, or beside the server" },
    "--port": PORT,
    "--host": { kind: "text", value: "<address>", help: "the address to listen on; every one when not given" },
    "--take-over": { kind: "switch", help: "take the place of the server that holds the log, once this version is checked against it" },
    "--version": { kind: "switch", help: "say the program and the version of skelpy" },
    "--help": { kind: "switch", help: "say this" },
  },
  run() {},
};

async function serveCarried(carried: NonNullable<ReturnType<typeof carriedBy>>, argv: string[]) {
  const a = parseArgs(carried.name, SERVER, argv);
  if (a.flags.has("--help")) {
    console.log(usageOf(carried.name, SERVER).replace(`skelpy ${carried.name}`, carried.name));
    process.exit(0);
  }
  if (a.flags.has("--version")) {
    console.log(`${carried.name} on skelpy ${carried.version}`);
    process.exit(0);
  }
  const given = a.flags.get("--data");
  const data = typeof given === "string" ? given : process.env.SKELPY_DATA ?? dirname(process.execPath);
  const host = a.flags.get("--host");
  mkdirSync(data, { recursive: true });
  const opts = {
    embedded: true,
    entry: ENTRY,
    runtime: carried.runtime,
    tree: mapTree(carried.files, carried.blobs),
    log: join(data, `${carried.name}.sky.log`),
    port: portOf(a),
    ...(typeof host === "string" ? { hostname: host } : {}),
  };
  try {
    if (a.flags.has("--take-over")) await takeOver(carried.files.get(ENTRY) ?? "", opts);
    else serveProgram(carried.files.get(ENTRY) ?? "", opts);
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
  // The server runs until it is stopped.
  await new Promise(() => {});
}

// ---- the one place that decides how a command ends

// A mistake in the program is shown with its line, a mistake in how the command was called with its usage, a
// failure the command knows of in one line; anything else is a fault of skelpy, shown whole, to be reported.
function failed(err: unknown, name?: string): never {
  if (err instanceof Usage) {
    console.error(`skelpy: ${err.message}`);
    if (name && COMMANDS[name]) console.error(`\n${usageOf(name, COMMANDS[name]!)}`);
    process.exit(2);
  }
  const shown = renderErrors(err, "", null);
  if (shown !== null) {
    console.error(shown);
    process.exit(1);
  }
  const fault = err instanceof TypeError || err instanceof RangeError || err instanceof ReferenceError || !(err instanceof Error);
  if (!fault) {
    const code = (err as { code?: string }).code;
    console.error(`skelpy: ${code === "ENOENT" || code === "EACCES" || code === "EISDIR" || code === "ENOTDIR" ? err.message.replace(/^\w+: /, "") : err.message}`);
    process.exit(1);
  }
  console.error(err instanceof Error ? err.stack ?? err.message : String(err));
  console.error(`\nThis is a fault of skelpy ${VERSION}, not of your program. Please report it at https://github.com/the-profs/skelpy/issues with the lines above.`);
  process.exit(70);
}

async function main(argv: string[]) {
  const carried = carriedBy(process.execPath);
  if (carried) return serveCarried(carried, argv);
  const [name, ...rest] = argv;
  if (name === undefined) {
    console.error(usage());
    process.exit(2);
  }
  if (name === "--help" || name === "-h" || name === "help") {
    console.log(usage());
    process.exit(0);
  }
  if (name === "--version" || name === "-V" || name === "version") {
    console.log(`skelpy ${VERSION}`);
    process.exit(0);
  }
  const command = Object.hasOwn(COMMANDS, name) ? COMMANDS[name] : undefined;
  if (!command) {
    const near = nearest(name, Object.keys(COMMANDS));
    throw new Usage(`${name} is not a command. ${near ? `Did you mean ${near}? ` : ""}skelpy --help lists them`);
  }
  // Help is asked for before `--`; after it every word is an argument.
  const before = rest.includes("--") ? rest.slice(0, rest.indexOf("--")) : rest;
  if (before.includes("--help") || before.includes("-h")) {
    console.log(usageOf(name, command));
    process.exit(0);
  }
  await command.run(parseArgs(name, command, rest));
  process.exit(0);
}

const argv = process.argv.slice(2);
try {
  await main(argv);
} catch (err) {
  failed(err, argv[0]);
}
