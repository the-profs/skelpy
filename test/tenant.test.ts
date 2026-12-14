// Organisations kept apart (roadmap 5.1): `tenant Org members Member`. The compiler adds the field each row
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

const head = `record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
  name: Text
}

record Item {
  id: Id
  title: Text
}

shared orgs: List[Org] = []
shared members: List[Member] = []
shared items: List[Item] = []
replica org_names of orgs = []

tenant Org members Member
`;

const app = `${head}
view OrgName(Org) {
  allow anyone
  id
  name
}

view Membership(Member) {
  allow anyone
  org
  name
  org_name = org_names[org].name
}

view ItemRow(Item) {
  allow anyone
  id
  title
}

flow mine(members) as Membership limit 20
flow all_items(items) as ItemRow limit 50 sort title

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  let member = Id.new()
  members[member] <- Member { id: member, person: caller, name: name, org: id }
  after 0.ms copy_name(id, name)
  tell go Items() in id
  id
}

effect copy_name(id: Id, name: Text) {
  allow caller == clock
  org_names[id] <- Org { id: id, name: name }
}

effect first_member(person: Id, name: Text) {
  allow caller == clock
  let id = Id.new()
  members[id] <- Member { id: id, person: person, name: name }
}

effect add_item(title: Text) -> Id {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, title: title }
  id
}

effect rename(id: Id, title: Text) {
  allow anyone
  if items[id] is some(found) {
    items[id].title <- title
  } else {
    reject "no such item"
  }
}

effect count_items() -> Int locks items {
  allow anyone
  count(items) { p in true }
}

effect stamp_all() across tenants locks orgs {
  allow caller == operator
  for o in orgs limit 10 {
    after 0.ms stamp(o.name) in o.id
  }
}

effect stamp(name: Text) {
  allow caller == clock
  let id = Id.new()
  items[id] <- Item { id: id, title: "stamped {name}" }
}

effect close_mine() locks orgs {
  allow anyone
  drop orgs[tenant]
}

effect sweep_org(id: Id) across tenants locks orgs {
  allow caller == operator
  drop orgs[id]
}

effect sweep(id: Id) across tenants {
  allow caller == operator
  items[id].title <- "swept"
}
`;

const screens = {
  "Start.skyview": `<skelpy setup screen home>
  outside tenant
</skelpy>

<template>
  <main>
    <h1>Your orgs</h1>
    <div class="sky-contents" s-for="m in mine key m.org">
      <button type="button" @click="go Items() in m.org">open</button>
    </div>
  </main>
</template>
`,
  "Items.skyview": `<skelpy setup screen>
</skelpy>

<template>
  <main>
    <h1>Items</h1>
    <div class="sky-contents" s-for="p in all_items key p.id">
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
    expect(prog.tenant?.field).toBe("org");
    expect([...prog.tenant!.scoped.keys()].sort()).toEqual(["items", "members"]);
    expect([...prog.tenant!.organisations].sort()).toEqual(["org_names", "orgs"]);
    expect(prog.records.get("Item")!.fields.some((one) => one.name === "org" && one.implicit)).toBe(true);
  });

  test("the program does not write the field, nor read another organisation's rows outside or across", () => {
    const bad = `${head}
record Note {
  id: Id
  org: Id
}
shared notes: List[Note] = []
shared total = 0

effect bump() {
  allow anyone
  total <- total + 1
}

effect peek() outside tenant {
  allow anyone
  let n = count(items) { p in true }
}

effect all() across tenants {
  allow anyone
  let n = count(items) { p in true }
}

effect make(title: Text) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, title: title, org: tenant }
}
`;
    expect(said(bad, {})).toContain("Note has a field org, which is the organisation each row belongs to, and the tenant adds it");
    const rest = bad.replace("  org: Id\n", "");
    expect(said(rest, {})).toEqual([
      "effect bump runs inside an organisation, and writes total, which is the whole program's",
      "effect peek runs outside any organisation, and reads items, whose rows are an organisation's",
      "effect all works across organisations, which only the operator, the clock, or a gate does",
      "org is the organisation the call runs in, which the server fills, and the program does not write",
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

  test("an effect that makes an organisation writes its first rows with it, of that organisation and new", () => {
    const made = (body: string) => said(`${head}
effect make(name: Text, other: Id, person: Id) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
${body}
  id
}
`, {});
    expect(made(`  let m = Id.new()\n  members[m] <- Member { id: m, person: caller, name: name, org: id }`)).toEqual([]);
    expect(made(`  let m = Id.new()\n  members[m] <- Member { id: m, person: caller, name: name, org: other }`)).toEqual(["a row made outside any organisation is of the organisation the effect makes, and org names another"]);
    expect(made(`  members[person] <- Member { id: person, person: caller, name: name, org: id }`)).toEqual(["effect make touches members[person] and orgs[id]"]);
    expect(made(`  let m = Id.new()\n  members[m] <- Member { id: m, person: caller, name: name }`)).toEqual(["Member is made outside any organisation, so it says which organisation it belongs to"]);
  });

  test("a message runs in the organisation of its call, and one sent across them names it", () => {
    const sends = (place: string, line: string) => said(`${head}
effect target() {
  allow caller == clock
}

effect send(org: Id) ${place} {
  allow caller == operator
${line}
}
`, {});
    expect(sends("across tenants", "  after 0.ms target() in org")).toEqual([]);
    expect(sends("across tenants", "  after 0.ms target()")).toEqual(["effect send works across organisations, and target runs inside one, which the message does not name"]);
    expect(sends("", "  after 0.ms target() in org")).toEqual(["effect send runs inside an organisation, and its messages run in its own, so a message names no other"]);
    expect(sends("outside tenant", "  after 0.ms target() in org")).toEqual(["effect send runs outside any organisation, and its messages run in the organisation it makes, so a message names no other"]);
  });

  test("a test says which organisation a call runs in", () => {
    const bad = `${app}
test "no organisation" {
  let id = add_item("x") as anna
}
`;
    expect(said(bad)).toEqual(["add_item runs inside an organisation, so the test says which"]);
  });

  test("the home screen is outside any organisation, and a go from one into an organisation names it", () => {
    const home = { ...screens, "Start.skyview": screens["Start.skyview"].replace("  outside tenant\n", "") };
    expect(said(app, home)).toContain("screen Start is the home screen, where a window opens at /, in no organisation, so it says so");
    const unnamed = { ...screens, "Start.skyview": screens["Start.skyview"].replace(" in m.org", "") };
    expect(said(app, unnamed)).toEqual(["screen Items is of an organisation, and screen Start is outside any, so go says which"]);
    const calls = { ...screens, "Start.skyview": screens["Start.skyview"].replace("<h1>Your orgs</h1>", "<h1>Your orgs</h1>\n    <button type=\"button\" @click=\"add_item('x')\">add</button>") };
    expect(said(app, calls)).toEqual(["screen Start is outside any organisation, and add_item runs inside one"]);
    const unnamedTell = app.replace("  tell go Items() in id\n", "  tell go Items()\n");
    expect(said(unnamedTell)).toEqual(["effect open_org runs outside any organisation, and screen Items is of one, so the go says which"]);
    const reads = { ...screens, "Start.skyview": screens["Start.skyview"].replace("<h1>Your orgs</h1>", "<h1 s-if=\"tenant == tenant\">Your orgs</h1>") };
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
test "two orgs are kept apart" {
  let alpha = open_org("Alpha") as anna
  let beta = open_org("Beta") as bruno
  at 1.ms {
  }
  let a = add_item("first") as anna in alpha
  let b = add_item("second") as bruno in beta
  expect count(items) { p in true } == 2
  expect items[a].org == alpha
  let seen = count_items() as anna in alpha
  expect seen == 1
  rename(b, "renamed") as anna in alpha
  expect items[b].title == "second"
  add_item("third") as anna in beta
  expect count(items) { p in true } == 2
  // The operator sends a message into each organisation, which runs in it.
  stamp_all() as operator
  at 2.ms {
  }
  expect count(items) { p in p.title == "stamped Alpha" and p.org == alpha } == 1
  expect count(items) { p in p.title == "stamped Beta" and p.org == beta } == 1
}
`;
    expect(new World(programOf(files(tests))).runTests()).toEqual([]);
  });

  test("a window opens an organisation its person belongs to, and sees its rows only", () => {
    const world = new World(programOf(files(app)));
    world.session("anna");
    world.session("bruno");
    const alpha = world.call("open_org", "anna", [vtext("Alpha")]);
    const beta = world.call("open_org", "bruno", [vtext("Beta")]);
    if (!alpha.ok || !beta.ok) throw new Error("not made");
    world.advance(1);
    const alphaId = alpha.result;
    // The effect that made the organisation made its maker a member, and moved the window into it.
    expect(world.pathOf("anna")).toBe(`/${idKey(alphaId)}/Items`);
    // Outside any, a person sees the organisations they belong to, with the name copied for each.
    expect(world.go("anna", "Start", [])).toBe(true);
    const listed = rows(world, "anna", "mine");
    expect(listed.map((row) => show(field(row, "org_name")!))).toEqual(['some(Alpha)']);
    expect(world.go("bruno", "Items", [], true, alphaId)).toBe(false);
    expect(world.go("anna", "Items", [], true, alphaId)).toBe(true);
    expect(world.pathOf("anna")).toBe(`/${idKey(alphaId)}/Items`);
    expect(placeOfPath(world.prog, world.pathOf("anna"))?.screen.name).toBe("Items");
    expect(world.visit("bruno", `/${idKey(alphaId)}/Items`, [])).toBe(false);
    // The window's calls run in its organisation.
    const made_first = world.call("add_item", "anna", [vtext("first")]);
    expect(made_first.ok).toBe(true);
    // Bruno's window outside any organisation calls no effect of one.
    expect(world.go("bruno", "Start", [])).toBe(true);
    expect(world.call("add_item", "bruno", [vtext("second")]).ok).toBe(false);
    expect(world.go("bruno", "Items", [], true, beta.result)).toBe(true);
    expect(world.call("add_item", "bruno", [vtext("second")]).ok).toBe(true);
    expect(rows(world, "anna", "all_items").map((row) => show(field(row, "title")!))).toEqual(['first']);
    expect(rows(world, "bruno", "all_items").map((row) => show(field(row, "title")!))).toEqual(['second']);
    // Across them, the operator's effect reads and writes every one.
    expect(world.call("sweep", "operator", [made_first.ok ? made_first.result : vtext("")], world.operatorId).ok).toBe(true);
    expect(rows(world, "anna", "all_items").map((row) => show(field(row, "title")!))).toEqual(['swept']);
  });

  test("a call made in an organisation that waits for the queue runs in it when its turn comes", async () => {
    const world = new World(programOf(files(app)));
    world.session("anna");
    const alpha = world.call("open_org", "anna", [vtext("Alpha")]);
    if (!alpha.ok) throw new Error("not made");
    world.advance(1);
    const item = world.call("add_item", "anna", [vtext("first")]);
    if (!item.ok) throw new Error("not made");
    // Anna's window holds the item's place in the queue with a title it is typing, and the operator's rename of it in
    // Alpha waits behind it.
    expect(world.call("rename", "anna", [item.result, vtext("typed")], undefined, "typed", undefined, { field: "q", gen: 1n }, { park: true }).parked).toBe(true);
    const waiting = world.inTenant(alpha.result, () => world.call("rename", "operator", [item.result, vtext("queued")], world.operatorId));
    expect(waiting.waiting).toBe(true);
    const ended = world.ended(waiting);
    world.finishFlight("anna", "q");
    expect((await ended).ok).toBe(true);
    expect(rows(world, "anna", "all_items").map((row) => show(field(row, "title")!))).toEqual(["queued"]);
  });

  test("an organisation taken away takes its rows, a bounded number at each event of the clock", () => {
    const world = new World(programOf(files(app)));
    world.session("anna");
    world.session("bruno");
    const alpha = world.call("open_org", "anna", [vtext("Alpha")]);
    const beta = world.call("open_org", "bruno", [vtext("Beta")]);
    if (!alpha.ok || !beta.ok) throw new Error("not made");
    world.advance(1);
    for (let i = 0; i < 1200; i++) if (!world.call("add_item", "anna", [vtext(`a${i}`)]).ok) throw new Error("not added");
    expect(world.call("add_item", "bruno", [vtext("kept")]).ok).toBe(true);
    const count = () => {
      const items = world.read("items");
      return items?.t === "list" ? items.xs.length : 0;
    };
    expect(count()).toBe(1201);
    // Anna closes her organisation from inside it; her window leaves it, and the clock clears its rows.
    expect(world.call("close_mine", "anna").ok).toBe(true);
    // Each wake of the clock clears one event's worth, so calls go on between them.
    world.advance(1);
    expect(count()).toBe(703);
    for (let i = 0; i < 5; i++) world.advance(1);
    expect(count()).toBe(1);
    expect(world.log.filter((event) => event.name === "close").length).toBe(3);
    expect(world.screenName("anna")).toBe("Start");
    const members = world.read("members");
    expect(members?.t === "list" ? members.xs.map((row) => show(field(row, "org")!)) : []).toEqual([show(beta.result)]);
    // A call in it is refused, as in an organisation that is not there.
    expect(world.inTenant(alpha.result, () => world.call("add_item", "operator", [vtext("late")], world.operatorId)).ok).toBe(false);
  });

  test("the rows of an organisation taken away are cleared after a restart too", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-tenant-"));
    const path = join(dir, "app.sky.log");
    const opened: World[] = [];
    const open = () => {
      opened.at(-1)?.closeLog?.();
      const world = new World(programOf(files(app)));
      attachLog(world, path);
      opened.push(world);
      return world;
    };
    try {
      const first = open();
      first.session("anna");
      if (!first.call("open_org", "anna", [vtext("Alpha")]).ok) throw new Error("not made");
      for (let i = 0; i < 3; i++) first.call("add_item", "anna", [vtext(`a${i}`)]);
      // The organisation is taken away by the operator, across them, and the server stops before its clock runs.
      const orgs = first.read("orgs");
      const id = orgs?.t === "list" ? field(orgs.xs[0]!, "id")! : vtext("");
      expect(first.call("sweep_org", "operator", [id], first.operatorId).ok).toBe(true);
      first.flush?.();
      const again = open();
      again.advance(1);
      const items = again.read("items");
      expect(items?.t === "list" ? items.xs.length : -1).toBe(0);
    } finally {
      for (const world of opened) world.closeLog?.();
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a migration of an organisation's rows keeps the organisation of each", () => {
    const dir = mkdtempSync(join(tmpdir(), "skelpy-tenant-"));
    const path = join(dir, "app.sky.log");
    const opened: World[] = [];
    const open = (source: string, views = screens) => {
      opened.at(-1)?.closeLog?.();
      const world = new World(programOf(files(source, views)));
      attachLog(world, path);
      opened.push(world);
      return world;
    };
    try {
      const first = open(app);
      first.session("anna");
      const made = first.call("open_org", "anna", [vtext("Alpha")]);
      if (!made.ok) throw new Error("not made");
      expect(first.call("add_item", "anna", [vtext("first")]).ok).toBe(true);
      first.flush?.();
      // The record of an organisation's rows changes, and its migration says nothing of the organisation.
      const renamed = app
        .replace("record Item {\n  id: Id\n  title: Text\n}", "record Item {\n  id: Id\n  label: Text\n}\n\nmigrate Item 1 -> 2 {\n  Item { id: id, label: title }\n}")
        .replaceAll("title: title", "label: title")
        .replaceAll('title: "stamped', 'label: "stamped')
        .replaceAll("p.title", "p.label")
        .replaceAll("items[id].title", "items[id].label")
        .replace("  title\n}", "  label\n}")
        .replace("sort title", "sort label");
      const again = open(renamed, { ...screens, "Items.skyview": screens["Items.skyview"].replace("{p.title}", "{p.label}") });
      const items = again.read("items");
      const row = items?.t === "list" ? items.xs[0]! : vtext("");
      expect(show(field(row, "label")!)).toBe("first");
      expect(show(field(row, "org")!)).toBe(show(made.result));
    } finally {
      for (const world of opened) world.closeLog?.();
      rmSync(dir, { recursive: true, force: true });
    }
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
        const made = first.call("open_org", "anna", [vtext("Alpha")]);
        if (!made.ok) throw new Error("not made");
        first.maybeCheckpoint();
        // An event after the checkpoint, so a restart reads the checkpoint and what follows it.
        first.session("bruno");
        const other = first.call("open_org", "bruno", [vtext("Beta")]);
        if (!other.ok) throw new Error("not made");
        first.flush?.();
        // The first member is written by a job that has not run: it runs after the restart, in Alpha.
        const again = open();
        again.advance(1);
        const members = again.read("members");
        expect(members?.t === "list" ? members.xs.map((row) => show(field(row, "org")!)).sort() : []).toEqual([show(made.result), show(other.result)].sort());
      } finally {
        for (const world of opened) world.closeLog?.();
        rmSync(dir, { recursive: true, force: true });
      }
    });
  }
});
