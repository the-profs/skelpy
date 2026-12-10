// What a call costs in a program that keeps organisations apart, beside the same call in a program that does not.
// The call reads the rows of its organisation, found by the index the server carries, and puts back what it wrote
// among the others; it must not read the rows of every organisation. Both programs hold the same rows, and each
// window is on the screen of the rows; this fails when a call of the program with a tenant is more than `limit`
// times the call of the program without one.
import type { Program } from "../src/check/program.ts";
import { mapTree, resolveProgram } from "../src/package/package.ts";
import { World } from "../src/runtime/world.ts";
import { encode } from "../src/value/codec.ts";
import { vtext, type Value } from "../src/value/value.ts";

const organisations = 100;
const rows = 20000;
const sample = 2000;
const limit = 3;

const records = `
record Item {
  id: Id
  label: Text
}

view Card(Item) {
  allow anyone
  id
  label
}
`;

const kept = `
record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}
${records}
shared orgs: List[Org] = []
shared members: List[Member] = []
shared items: List[Item] = []

tenant Org members Member

flow all_items(items) as Card limit 20 sort label

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  after 0.ms join(caller)
  id
}

effect join(person: Id) {
  allow caller == clock
  let id = Id.new()
  members[id] <- Member { id: id, person: person }
}

effect add(label: Text) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, label: label }
}
`;

const plain = `${records}
shared items: List[Item] = []

flow all_items(items) as Card limit 20 sort label

effect add(label: Text) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, label: label }
}
`;

function program(source: string, outside: boolean): Program {
  const view = (name: string, setup: string, body: string) => `<skelpy setup screen${name === "Start" ? " home" : ""}>\n${setup}</skelpy>\n\n<template>\n  <main>${body}</main>\n</template>\n`;
  const files = new Map([
    ["sky.json", `{ "name": "app", "version": "0.1.0", "main": "app.sky" }`],
    ["app.sky", source],
    ["Items.skyview", view("Items", "", `<p s-for="c in all_items key c.id">{c.label}</p>`)],
  ]);
  if (outside) files.set("Start.skyview", view("Start", "  outside tenant\n", "<p>start</p>"));
  return resolveProgram(source, mapTree(files), "app.sky");
}

// The median of `sample` calls, with every window sent what changed, after `rows` were written.
function cost(source: string, tenant: boolean): number {
  const world = new World(program(source, tenant));
  const ids: Value[] = [];
  for (let o = 0; o < organisations; o++) {
    const name = `p${o}`;
    world.session(name);
    if (tenant) {
      const made = world.call("open_org", name, [vtext(`org ${o}`)]);
      if (!made.ok) throw new Error("open_org failed");
      ids.push(made.result);
    }
  }
  world.advance(1);
  for (let o = 0; o < organisations; o++) {
    const name = `p${o}`;
    if (!world.go(name, "Items", [], true, ids[o])) throw new Error("go failed");
    world.arrive(name, 0n);
    world.snapshot(name, true);
  }
  const call = (i: number) => {
    if (!world.call("add", `p${i % organisations}`, [vtext(`label ${i}`)]).ok) throw new Error("add failed");
  };
  for (let i = 0; i < rows; i++) call(i);
  const times: number[] = [];
  for (let i = 0; i < sample; i++) {
    const start = performance.now();
    call(i);
    world.fanout(() => {
      for (let o = 0; o < organisations; o++) encode(world.snapshot(`p${o}`, false));
    });
    times.push(performance.now() - start);
  }
  return times.sort((a, b) => a - b)[sample >> 1]!;
}

const without = cost(plain, false);
const within = cost(kept, true);
const ratio = within / Math.max(without, 0.05);
console.log(`a call among ${rows} rows, ${organisations} windows, no tenant: ${without.toFixed(3)} ms`);
console.log(`a call among ${rows} rows of ${organisations} organisations, a window in each: ${within.toFixed(3)} ms`);
console.log(`ratio: ${ratio.toFixed(2)} (limit ${limit})`);
if (ratio > limit) {
  console.error("a call in an organisation costs more than the organisation's rows");
  process.exit(1);
}
