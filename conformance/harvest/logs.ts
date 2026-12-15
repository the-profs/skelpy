// The logs of the conformance suite: logs written by the TypeScript build, kept as they are, so every build after it
// is measured on whether it opens them (docs/foundation-roadmap.md, step A3). This writes each one once into a flow of
// `cases/flows/logs/`, with the steps that read it; `flows.ts` writes their cases. It is not run again in CI: the
// logs are what a build of this version wrote, and a new log would be another one. Run again, it writes them anew.
//
//   bun conformance/harvest/logs.ts
import { mkdirSync, rmSync, writeFileSync } from "fs";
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
  const steps: string[][] = [
    ["why", "app.sky", "count"],
    ["why", "app.sky", "notes"],
    ["person", hex(anna), "app.sky"],
    ["check", "app.sky", "--log", "app.sky.log"],
    ["call", "bump", "app.sky"],
    ["why", "app.sky", "count"],
    ["forget", hex(anna), "app.sky"],
    ["person", hex(anna), "app.sky"],
    ["person", hex(bruno), "app.sky"],
    ["copy", "app.sky", "copy.log"],
    ["restore", "copy.log", "app.sky"],
    ["why", "app.sky", "count"],
  ];
  const about = `a log the TypeScript build ${version} wrote in ${store === "file" ? "the file of 0.3" : "SQLite"}, with ${bumps + 2} calls of two people${bumps >= 1000 ? " and a checkpoint" : ""}: why, person, check --log, call, forget, copy, and restore on it`;
  writeFileSync(join(dir, "flow.toml"), `about = ${JSON.stringify(about)}\n\n${steps.map((run) => `[[step]]\nrun = ${JSON.stringify(run)}`).join("\n\n")}\n`);
}

await write("sqlite", "sqlite", 4);
await write("file", "file", 4);
await write("checkpoint", "sqlite", 1200);
console.log("logs written in conformance/cases/flows/logs");
