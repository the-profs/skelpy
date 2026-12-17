// The logs of the conformance suite: logs written by the TypeScript build, kept as they are, so every build after it
// is measured on whether it opens them (docs/foundation-roadmap.md, step A3). This writes each one once into a flow of
// `cases/flows/logs/`, with the steps that read it; their cases were written by the script of the flows, which left
// with the harvest. It is not run again in CI: the logs are what a build of this version wrote, and a new log would be
// another one. Run again, it writes them anew.
// The logs of the formats before this one are written by the release that wrote each, checked out beside the
// repository, with `old-log.ts`, and are read with the program as it is written today.
//
//   bun conformance/harvest/logs.ts [name...]
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { join, resolve } from "path";
import { attachLog, type StoreKind } from "../../src/log/disk.ts";
import { World, load } from "../../src/runtime/world.ts";
import { idKey, vtext, type Value } from "../../src/value/value.ts";
import { version } from "../../package.json";

const root = resolve(import.meta.dir, "../..");
const flows = join(root, "conformance/cases/flows/logs");

// A program with what a log keeps: values, rows, a person's values sealed with their key, and calls by people.
const source = `record Note {
  id: Id
  author: Id
  personal text of author: Text
}
shared notes: List[Note] = []
shared count = 0
effect bump() {
  allow anyone
  count <- count + 1
}
effect write(personal text of caller: Text) -> Id {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, author: caller, text: text }
  id
}
`;

const hex = (id: Value) => idKey(id);

// What each flow runs on its log: the history of a value and of rows, a person's values, whether the program reads the
// log whole, a call, a forget, a copy, and a restore.
function flow(dir: string, about: string, anna: string, bruno: string) {
  const steps: string[][] = [
    ["why", "app.sky", "count"],
    ["why", "app.sky", "notes"],
    ["person", anna, "app.sky"],
    ["check", "app.sky", "--log", "app.sky.log"],
    ["call", "bump", "app.sky"],
    ["why", "app.sky", "count"],
    ["forget", anna, "app.sky"],
    ["person", anna, "app.sky"],
    ["person", bruno, "app.sky"],
    ["copy", "app.sky", "copy.log"],
    ["restore", "copy.log", "app.sky"],
    ["why", "app.sky", "count"],
  ];
  writeFileSync(join(dir, "flow.toml"), `about = ${JSON.stringify(about)}\n\n${steps.map((run) => `[[step]]\nrun = ${JSON.stringify(run)}`).join("\n\n")}\n`);
}

// One log: written in the store named, with the calls given, and the steps that read it.
async function write(name: string, store: StoreKind, bumps: number) {
  const dir = join(flows, name);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "app.sky"), source);
  const world = new World(load(source));
  attachLog(world, join(dir, "app.sky.log"), { store });
  const anna = world.session("anna");
  const bruno = world.session("bruno");
  for (let i = 0; i < bumps; i++) world.call("bump", i % 2 ? "bruno" : "anna", []);
  const note = world.call("write", "anna", [vtext("anna's note")]);
  world.call("write", "bruno", [vtext("bruno's note")]);
  if (!note.ok) throw new Error(`write: ${JSON.stringify(note)}`);
  await world.afterCommit?.();
  world.flush?.();
  world.closeLog?.();
  flow(dir, `a log the TypeScript build ${version} wrote in ${store === "file" ? "the file of 0.3" : "SQLite"}, with ${bumps + 2} calls of two people${bumps >= 1000 ? " and a checkpoint" : ""}: why, person, check --log, call, forget, copy, and restore on it`, hex(anna), hex(bruno));
}

// The program as the releases before 0.3 wrote it: a list's kind not said, and a screen, which a program needed then;
// `text` was a word of a screen, so the field is `body`. A program today says the kind, and its screens are views.
const oldSource = source.replace("shared notes: List[Note] = []", "shared notes = []").replaceAll("text", "body") + `screen Page {
  text "{count}"
}
`;

// A log of an old format, written by the release named, at a tag or a commit, with the program as it wrote it; the
// flow reads it with the program as it is written today.
async function writeOld(name: string, ref: string, release: string, format: number, old: string) {
  const dir = join(flows, name);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const checkout = mkdtempSync(join(tmpdir(), "skelpy-release-"));
  const git = (...args: string[]) => {
    const done = Bun.spawnSync(["git", ...args], { cwd: root, stderr: "pipe" });
    if (done.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${done.stderr.toString()}`);
  };
  git("worktree", "add", "--detach", checkout, ref);
  try {
    writeFileSync(join(dir, "app.sky"), old);
    const wrote = Bun.spawnSync([process.execPath, join(import.meta.dir, "old-log.ts"), checkout, dir], { cwd: checkout, stderr: "pipe" });
    if (wrote.exitCode !== 0) throw new Error(`${release} did not write its log: ${wrote.stderr.toString()}`);
  } finally {
    git("worktree", "remove", "--force", checkout);
  }
  const people = JSON.parse(readFileSync(join(dir, "people.json"), "utf8")) as { anna: string; bruno: string };
  rmSync(join(dir, "people.json"));
  writeFileSync(join(dir, "app.sky"), source.replaceAll("text", "body"));
  flow(dir, `a log ${release} wrote, of format ${format}, with 6 calls of two people, read with the program as it is written today: why, person, check --log, call, forget, copy, and restore on it`, people.anna, people.bruno);
}

// Each log, by the name of its flow; the names given, or all of them.
const logs: Record<string, () => Promise<void>> = {
  sqlite: () => write("sqlite", "sqlite", 4),
  file: () => write("file", "file", 4),
  checkpoint: () => write("checkpoint", "sqlite", 1200),
  "format-1-0.1": () => writeOld("format-1-0.1", "v0.1.0", "the TypeScript build 0.1.0", 1, oldSource),
  "format-1": () => writeOld("format-1", "v0.2.0", "the TypeScript build 0.2.0", 1, oldSource),
  // Format 2 was on main between 0.2.0 and 0.3.0, and in no release.
  "format-2": () => writeOld("format-2", "af3fe66", "the TypeScript build of main after 0.2.0", 2, oldSource),
  "format-3": () => writeOld("format-3", "v0.3.0", "the TypeScript build 0.3.0", 3, source.replaceAll("text", "body")),
};
const named = process.argv.slice(2);
for (const name of named) if (!(name in logs)) throw new Error(`no log is named ${name}: ${Object.keys(logs).join(", ")}`);
for (const name of named.length ? named : Object.keys(logs)) await logs[name]!();
console.log("logs written in conformance/cases/flows/logs");
