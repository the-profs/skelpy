// Organisations kept apart (roadmap 5.1): `tenant Company members Member`. The compiler adds the field each row
// belongs by and refuses what would cross; the server gives a call the rows of its organisation only, puts back what
// it wrote among the others', and lets a window into an organisation its person belongs to.
import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { attachLog } from "../src/log/disk.ts";
import { placeOfPath } from "../src/runtime/session/address.ts";
import { World } from "../src/runtime/world.ts";
import { field, idKey, show, vtext, type Value } from "../src/value/value.ts";
import { mistakesOf, programOf } from "./helpers.ts";

const head = `record Company {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
  name: Text
}

record Project {
  id: Id
  title: Text
}

shared companies: List[Company] = []
shared members: List[Member] = []
shared projects: List[Project] = []
replica company_names of companies = []

tenant Company members Member
`;

const app = `${head}
view CompanyName(Company) {
  allow anyone
  id
  name
}

view Membership(Member) {
  allow anyone
  company
  name
  company_name = company_names[company].name
}

view ProjectRow(Project) {
  allow anyone
  id
  title
}

flow mine(members) as Membership limit 20
flow all_projects(projects) as ProjectRow limit 50 sort title

effect open_company(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  companies[id] <- Company { id: id, name: name }
  after 0.ms first_member(caller, name)
  after 0.ms copy_name(id, name)
  id
}

effect copy_name(id: Id, name: Text) {
  allow caller == clock
  company_names[id] <- Company { id: id, name: name }
}

effect first_member(person: Id, name: Text) {
  allow caller == clock
  let id = Id.new()
  members[id] <- Member { id: id, person: person, name: name }
}

effect add_project(title: Text) -> Id {
  allow anyone
  let id = Id.new()
  projects[id] <- Project { id: id, title: title }
  id
}

effect rename(id: Id, title: Text) {
  allow anyone
  if projects[id] is some(found) {
    projects[id].title <- title
  } else {
    reject "no such project"
  }
}

effect count_projects() -> Int locks projects {
  allow anyone
  count(projects) { p in true }
}

effect sweep(id: Id) across tenants {
  allow caller == operator
  projects[id].title <- "swept"
}
`;

const screens = {
  "Start.skyview": `<skelpy setup screen home>
  outside tenant
</skelpy>

<template>
  <main>
    <h1>Your companies</h1>
    <div class="sky-contents" s-for="m in mine key m.company">
      <button type="button" @click="go Projects() in m.company">open</button>
    </div>
  </main>
</template>
`,
  "Projects.skyview": `<skelpy setup screen>
</skelpy>

<template>
  <main>
    <h1>Projects</h1>
    <div class="sky-contents" s-for="p in all_projects key p.id">
      <p>{p.title}</p>
    </div>
  </main>
</template>
`,
};

const files = (source: string, views: Record<string, string> = screens) => ({ "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }', "app.sky": source, ...views });
const said = (source: string, views?: Record<string, string>) => mistakesOf(() => programOf(files(source, views))).map((one) => one.reason);

describe("what the compiler keeps apart", () => {
  test("a program with a tenant compiles, and each row of an organisation has its field", () => {
    const prog = programOf(files(app));
    expect(prog.tenant?.field).toBe("company");
    expect([...prog.tenant!.scoped.keys()].sort()).toEqual(["members", "projects"]);
    expect([...prog.tenant!.organisations].sort()).toEqual(["companies", "company_names"]);
    expect(prog.records.get("Project")!.fields.some((one) => one.name === "company" && one.implicit)).toBe(true);
  });

  test("the program does not write the field, nor read another organisation's rows outside or across", () => {
    const bad = `${head}
record Note {
  id: Id
  company: Id
}
shared notes: List[Note] = []
shared total = 0

effect bump() {
  allow anyone
  total <- total + 1
}

effect peek() outside tenant {
  allow anyone
  let n = count(projects) { p in true }
}

effect all() across tenants {
  allow anyone
  let n = count(projects) { p in true }
}

effect make(title: Text) {
  allow anyone
  let id = Id.new()
  projects[id] <- Project { id: id, title: title, company: tenant }
}
`;
    expect(said(bad, {})).toContain("Note has a field company, which is the organisation each row belongs to, and the tenant adds it");
    const rest = bad.replace("  company: Id\n", "");
    expect(said(rest, {})).toEqual([
      "effect bump runs inside an organisation, and writes total, which is the whole program's",
      "effect peek runs outside any organisation, and reads projects, whose rows are an organisation's",
      "effect all works across organisations, which only the operator, the clock, or a gate does",
      "company is the organisation the call runs in, which the server fills, and the program does not write",
    ]);
  });

  test("a call between places is a message, and an across message names no organisation to run inside", () => {
    const bad = `${head}
effect inside() {
  allow anyone
}

effect out() outside tenant {
  allow anyone
  inside()
}

effect wide() across tenants {
  allow caller == operator
  after 0.ms inside()
}
`;
    expect(said(bad, {})).toEqual([
      "effect out runs outside any organisation, and inside runs inside one, so it is not called in the same call",
      "effect wide works across organisations, and inside runs inside one, which the message does not name",
    ]);
  });

  test("a test says which organisation a call runs in", () => {
    const bad = `${app}
test "no organisation" {
  let id = add_project("x") as anna
}
`;
    expect(said(bad)).toEqual(["add_project runs inside an organisation, so the test says which"]);
  });

  test("the home screen is outside any organisation, and a go from one into an organisation names it", () => {
    const home = { ...screens, "Start.skyview": screens["Start.skyview"].replace("  outside tenant\n", "") };
    expect(said(app, home)).toContain("screen Start is the home screen, where a window opens at /, in no organisation, so it says so");
    const unnamed = { ...screens, "Start.skyview": screens["Start.skyview"].replace(" in m.company", "") };
    expect(said(app, unnamed)).toEqual(["screen Projects is of an organisation, and screen Start is outside any, so go says which"]);
    const calls = { ...screens, "Start.skyview": screens["Start.skyview"].replace("<h1>Your companies</h1>", "<h1>Your companies</h1>\n    <button type=\"button\" @click=\"add_project('x')\">add</button>") };
    expect(said(app, calls)).toEqual(["screen Start is outside any organisation, and add_project runs inside one"]);
    const reads = { ...screens, "Start.skyview": screens["Start.skyview"].replace("<h1>Your companies</h1>", "<h1 s-if=\"tenant == tenant\">Your companies</h1>") };
    expect(said(app, reads)).toEqual(["screen Start is outside any organisation, so it has no tenant", "screen Start is outside any organisation, so it has no tenant"]);
  });

  test("a program without a tenant has no places", () => {
    expect(said(`effect make() outside tenant {\n  allow anyone\n}\n`, {})).toEqual(["effect make says where it runs among organisations, and the program keeps none apart"]);
  });
});

const rows = (world: World, who: string, flow: string): Value[] => {
  const env = field(world.snapshot(who, true), "env")!;
  const found = field(env, flow);
  return found?.t === "list" ? found.xs : [];
};

describe("what the server keeps apart", () => {
  test("a test of two organisations, a person in each", () => {
    const tests = `${app}
test "two companies are kept apart" {
  let acme = open_company("Acme") as anna
  let globex = open_company("Globex") as bruno
  at 1.ms {
  }
  let a = add_project("Rockets") as anna in acme
  let b = add_project("Lasers") as bruno in globex
  expect count(projects) { p in true } == 2
  expect projects[a].company == acme
  let seen = count_projects() as anna in acme
  expect seen == 1
  rename(b, "Mine") as anna in acme
  expect projects[b].title == "Lasers"
  add_project("Sneaky") as anna in globex
  expect count(projects) { p in true } == 2
}
`;
    expect(new World(programOf(files(tests))).runTests()).toEqual([]);
  });

  test("a window opens an organisation its person belongs to, and sees its rows only", () => {
    const world = new World(programOf(files(app)));
    world.session("anna");
    world.session("bruno");
    const acme = world.call("open_company", "anna", [vtext("Acme")]);
    const globex = world.call("open_company", "bruno", [vtext("Globex")]);
    if (!acme.ok || !globex.ok) throw new Error("not made");
    world.advance(1);
    const acmeId = acme.result;
    // Outside any, a person sees the organisations they belong to, with the name copied for each.
    const listed = rows(world, "anna", "mine");
    expect(listed.map((row) => show(field(row, "company_name")!))).toEqual(['some(Acme)']);
    expect(world.go("bruno", "Projects", [], true, acmeId)).toBe(false);
    expect(world.go("anna", "Projects", [], true, acmeId)).toBe(true);
    expect(world.pathOf("anna")).toBe(`/${idKey(acmeId)}/Projects`);
    expect(placeOfPath(world.prog, world.pathOf("anna"))?.screen.name).toBe("Projects");
    expect(world.visit("bruno", `/${idKey(acmeId)}/Projects`, [])).toBe(false);
    // The window's calls run in its organisation.
    const rockets = world.call("add_project", "anna", [vtext("Rockets")]);
    expect(rockets.ok).toBe(true);
    expect(world.call("add_project", "bruno", [vtext("Lasers")]).ok).toBe(false);
    expect(world.go("bruno", "Projects", [], true, globex.result)).toBe(true);
    expect(world.call("add_project", "bruno", [vtext("Lasers")]).ok).toBe(true);
    expect(rows(world, "anna", "all_projects").map((row) => show(field(row, "title")!))).toEqual(['Rockets']);
    expect(rows(world, "bruno", "all_projects").map((row) => show(field(row, "title")!))).toEqual(['Lasers']);
    // Across them, the operator's effect reads and writes every one.
    expect(world.call("sweep", "operator", [rockets.ok ? rockets.result : vtext("")], world.operatorId).ok).toBe(true);
    expect(rows(world, "anna", "all_projects").map((row) => show(field(row, "title")!))).toEqual(['swept']);
  });

  for (const every of [1000, 1]) {
    test(`a job keeps the organisation of the call that sent it, through a restart${every === 1 ? " from a checkpoint" : ""}`, () => {
      const dir = mkdtempSync(join(tmpdir(), "skelpy-tenant-"));
      const path = join(dir, "app.sky.log");
      const opened: World[] = [];
      const open = () => {
        opened.at(-1)?.closeLog?.();
        const world = new World(programOf(files(app)));
        world.checkpointEvery = every;
        attachLog(world, path);
        opened.push(world);
        return world;
      };
      try {
        const first = open();
        first.session("anna");
        const made = first.call("open_company", "anna", [vtext("Acme")]);
        if (!made.ok) throw new Error("not made");
        first.maybeCheckpoint();
        // An event after the checkpoint, so a restart reads the checkpoint and what follows it.
        first.session("bruno");
        const other = first.call("open_company", "bruno", [vtext("Globex")]);
        if (!other.ok) throw new Error("not made");
        first.flush?.();
        // The first member is written by a job that has not run: it runs after the restart, in Acme.
        const again = open();
        again.advance(1);
        const members = again.read("members");
        expect(members?.t === "list" ? members.xs.map((row) => show(field(row, "company")!)).sort() : []).toEqual([show(made.result), show(other.result)].sort());
      } finally {
        for (const world of opened) world.closeLog?.();
        rmSync(dir, { recursive: true, force: true });
      }
    });
  }
});
