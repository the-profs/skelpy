// Relations (roadmap 5.2, docs/design/relations.md): `relation members of Project in memberships by project` ties a
// person to a row by a row of another collection, and `caller in project.members as Owner` reads it where `allow`
// is read: in an effect, in a view, which decides the rows a window is sent, and in a screen.
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { showExpr } from "../src/syntax/show.ts";
import { mapText, programMap } from "../src/tools/map.ts";
import { surfacesOf } from "../src/tools/surface.ts";
import { whyReaches } from "../src/tools/why.ts";
import { field, show, vint, vtext, type Value } from "../src/value/value.ts";
import { load, mistakesOf, programOf } from "./helpers.ts";

const head = `enum Role { Owner Editor Reader }

record Project {
  id: Id
  name: Text
}

record Membership {
  id: Id
  project: Id
  person: Id
  role: Role
}

record Doc {
  id: Id
  project: Id
  title: Text
}

shared projects: List[Project] = []
shared memberships: List[Membership] = []
shared docs: List[Doc] = []
`;

const rest = `
view DocRow(Doc) {
  allow caller in project.members
  id
  project
  title
}

flow all_docs(docs) as DocRow limit 100 sort title
flow project_docs(docs, p: Id) as DocRow limit 100 where project == p

effect open_project(name: Text) -> Id {
  allow anyone
  let id = Id.new()
  projects[id] <- Project { id: id, name: name }
  let tie = Id.new()
  memberships[tie] <- Membership { id: tie, project: id, person: caller, role: Owner }
  id
}

effect invite(project: Id, person: Id, role: Role) -> Id locks memberships {
  allow caller in project.members as Owner
  let tie = Id.new()
  memberships[tie] <- Membership { id: tie, project: project, person: person, role: role }
  tie
}

effect leave(tie: Id) {
  allow memberships[tie] is some(m) and m.person == caller
  drop memberships[tie]
}

effect write(project: Id, title: Text) -> Id locks memberships {
  allow caller in project.members as (Owner, Editor)
  let id = Id.new()
  docs[id] <- Doc { id: id, project: project, title: title }
  id
}

effect rename(project: Id, name: Text) locks memberships {
  allow projects[project] is some(p) and caller in p.members as Owner
  projects[project].name <- name
}

screen Docs {
  for d in all_docs key d.id {
    text "{d.title}"
  }
}

screen Room(project: Id) {
  allow caller in project.members
  text "room"
}

screen Shelf(project: Id) {
  for d in project_docs(project) key d.id {
    text "{d.title}"
  }
}
`;

const program = `${head}
relation members of Project in memberships by project
${rest}`;

const titles = (world: World, who: string): string[] => {
  const env = field(world.snapshot(who, true), "env")!;
  const rows = field(env, "all_docs");
  return rows?.t === "list" ? rows.xs.map((row: Value) => show(field(row, "title")!)) : [];
};

// Whether the patch of the last commit sends the window a change of the flow.
const sent = (world: World, who: string): boolean => {
  const changed = field(world.snapshot(who, false), "changed");
  return !!changed && field(changed, "all_docs") !== undefined;
};

const said = (source: string) => mistakesOf(() => load(source)).map((mistake) => mistake.reason);

describe("a relation", () => {
  test("an effect lets in whom the relation ties, with the role it asks for", () => {
    const world = new World(load(program));
    const anna = world.session("anna");
    const bruno = world.session("bruno");
    const made = world.call("open_project", "anna", [vtext("Alpha")]);
    if (!made.ok) throw new Error("not made");
    expect(world.call("write", "bruno", [made.result, vtext("not his")]).ok).toBe(false);
    expect(world.call("invite", "bruno", [made.result, bruno, { t: "tag", name: "Owner" }]).ok).toBe(false);
    const tie = world.call("invite", "anna", [made.result, bruno, { t: "tag", name: "Reader" }]);
    expect(tie.ok).toBe(true);
    // A reader is a member, and writes nothing: `as (Owner, Editor)`.
    expect(world.call("write", "bruno", [made.result, vtext("a reader's")]).ok).toBe(false);
    expect(world.call("write", "anna", [made.result, vtext("plan")]).ok).toBe(true);
    expect(world.call("invite", "anna", [made.result, bruno, { t: "tag", name: "Editor" }]).ok).toBe(true);
    expect(world.call("write", "bruno", [made.result, vtext("notes")]).ok).toBe(true);
    expect(anna).not.toEqual(bruno);
  });

  test("a window is sent the rows of the projects its person is a member of, and again when that changes", () => {
    const world = new World(load(program));
    world.session("anna");
    const bruno = world.session("bruno");
    const alpha = world.call("open_project", "anna", [vtext("Alpha")]);
    const beta = world.call("open_project", "bruno", [vtext("Beta")]);
    if (!alpha.ok || !beta.ok) throw new Error("not made");
    world.call("write", "anna", [alpha.result, vtext("a plan")]);
    world.call("write", "bruno", [beta.result, vtext("b notes")]);
    expect(titles(world, "anna")).toEqual(["a plan"]);
    expect(titles(world, "bruno")).toEqual(["b notes"]);
    const tie = world.call("invite", "anna", [alpha.result, bruno, { t: "tag", name: "Reader" }]);
    if (!tie.ok) throw new Error("not invited");
    // The patch of the commit carries the flow, though no doc was written: a membership was.
    expect(sent(world, "bruno")).toBe(true);
    expect(titles(world, "bruno")).toEqual(["a plan", "b notes"]);
    expect(world.call("leave", "bruno", [tie.result]).ok).toBe(true);
    expect(sent(world, "bruno")).toBe(true);
    expect(titles(world, "bruno")).toEqual(["b notes"]);
  });

  test("among many rows, a window follows its person's membership", () => {
    const world = new World(load(program));
    world.session("anna");
    const bruno = world.session("bruno");
    const alpha = world.call("open_project", "anna", [vtext("Alpha")]);
    if (!alpha.ok) throw new Error("not made");
    for (let i = 0; i < 100; i++) world.call("write", "anna", [alpha.result, vtext(`doc ${String(i).padStart(3, "0")}`)]);
    expect(titles(world, "bruno")).toEqual([]);
    const tie = world.call("invite", "anna", [alpha.result, bruno, { t: "tag", name: "Reader" }]);
    if (!tie.ok) throw new Error("not invited");
    expect(titles(world, "bruno")).toHaveLength(100);
    world.call("leave", "bruno", [tie.result]);
    expect(titles(world, "bruno")).toEqual([]);
  });

  test("a window of a project's docs kept past a commit is found again when its person's membership changes", () => {
    const world = new World(load(program));
    world.session("anna");
    const bruno = world.session("bruno");
    const alpha = world.call("open_project", "anna", [vtext("Alpha")]);
    if (!alpha.ok) throw new Error("not made");
    for (let i = 0; i < 100; i++) world.call("write", "anna", [alpha.result, vtext(`doc ${i}`)]);
    // Read as the server sends a commit to its windows, with the windows it keeps.
    const shelf = (who: string) => {
      let rows: Value | undefined;
      world.fanout(() => (rows = field(field(world.snapshot(who, true), "env")!, "project_docs")));
      return rows?.t === "list" ? rows.xs.length : -1;
    };
    expect(world.go("bruno", "Shelf", [alpha.result])).toBe(true);
    expect(shelf("bruno")).toBe(0);
    // A commit that writes nothing of the project's docs, which the window kept past it is found among.
    world.call("open_project", "anna", [vtext("Beta")]);
    expect(shelf("bruno")).toBe(0);
    const tie = world.call("invite", "anna", [alpha.result, bruno, { t: "tag", name: "Reader" }]);
    if (!tie.ok) throw new Error("not invited");
    expect(shelf("bruno")).toBe(100);
    world.call("leave", "bruno", [tie.result]);
    expect(shelf("bruno")).toBe(0);
  });

  test("a screen lets in whom the relation ties", () => {
    const world = new World(load(program));
    world.session("anna");
    world.session("bruno");
    const alpha = world.call("open_project", "anna", [vtext("Alpha")]);
    if (!alpha.ok) throw new Error("not made");
    expect(world.go("anna", "Room", [alpha.result])).toBe(true);
    expect(world.go("bruno", "Room", [alpha.result])).toBe(false);
  });

  test("in a program that keeps organisations apart, a relation's rows are its organisation's", () => {
    const tenant = `record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

shared orgs: List[Org] = []
shared org_members: List[Member] = []

tenant Org members Member

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  let member = Id.new()
  org_members[member] <- Member { id: member, person: caller, org: id }
  id
}
`;
    // Its screens are the plain program's; the effects are what this reads.
    const world = new World(load(`${program.slice(0, program.indexOf("screen Docs"))}\n${tenant}`));
    world.session("anna");
    const bruno = world.session("bruno");
    const org = world.call("open_org", "anna", [vtext("Acme")]);
    if (!org.ok) throw new Error("not made");
    const alpha = world.inTenant(org.result, () => world.call("open_project", "anna", [vtext("Alpha")]));
    if (!alpha.ok) throw new Error("not made");
    expect(world.inTenant(org.result, () => world.call("write", "anna", [alpha.result, vtext("plan")])).ok).toBe(true);
    // The membership is a row of the organisation, with its field.
    const tie = world.shared.get("memberships");
    expect(tie?.t === "list" && tie.xs.every((row) => field(row, "org") !== undefined)).toBe(true);
    expect(world.inTenant(org.result, () => world.call("invite", "anna", [alpha.result, bruno, { t: "tag", name: "Reader" }])).ok).toBe(true);
  });

  test("a window in an organisation reads the relation's rows of that organisation, and none another wrote", () => {
    const source = `${program.slice(0, program.indexOf("screen Docs"))}
record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

shared orgs: List[Org] = []
shared org_members: List[Member] = []

tenant Org members Member

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  let member = Id.new()
  org_members[member] <- Member { id: member, person: caller, org: id }
  id
}

effect add_member(person: Id) {
  allow anyone
  let id = Id.new()
  org_members[id] <- Member { id: id, person: person }
}

effect self_join(project: Id) {
  allow anyone
  let tie = Id.new()
  memberships[tie] <- Membership { id: tie, project: project, person: caller, role: Reader }
}
`;
    const prog = programOf({
      "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
      "app.sky": source,
      "Home.skyview": "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <p>home</p>\n</template>\n",
      "Docs.skyview": '<skelpy setup screen>\n</skelpy>\n\n<template>\n  <p s-for="d in all_docs key d.id">{d.title}</p>\n</template>\n',
    });
    const world = new World(prog);
    world.session("anna");
    const bruno = world.session("bruno");
    const acme = world.call("open_org", "anna", [vtext("Acme")]);
    const other = world.call("open_org", "bruno", [vtext("Other")]);
    if (!acme.ok || !other.ok) throw new Error("not made");
    const alpha = world.inTenant(acme.result, () => world.call("open_project", "anna", [vtext("Alpha")]));
    if (!alpha.ok) throw new Error("not made");
    world.inTenant(acme.result, () => world.call("write", "anna", [alpha.result, vtext("secret plan")]));
    // Bruno belongs to Acme, but not to its project, and writes a membership of it in his own organisation.
    expect(world.inTenant(acme.result, () => world.call("add_member", "anna", [bruno])).ok).toBe(true);
    expect(world.inTenant(other.result, () => world.call("self_join", "bruno", [alpha.result])).ok).toBe(true);
    expect(world.go("bruno", "Docs", [], true, acme.result)).toBe(true);
    expect(JSON.stringify(world.snapshot("bruno", true), (_, v) => (typeof v === "bigint" ? String(v) : v))).not.toContain("secret plan");
    // Nor does an effect in Acme let him in by it.
    expect(world.inTenant(acme.result, () => world.call("write", "bruno", [alpha.result, vtext("mine")])).ok).toBe(false);
  });

  test("it reads as it is written", () => {
    const prog = load(program);
    const allow = (effect: string) => {
      const first = prog.effects.get(effect)!.body[0]!;
      return first.k === "allow" ? showExpr(first.expr) : "";
    };
    expect(showExpr(prog.views.get("DocRow")!.allow!)).toBe("caller in project.members");
    expect(allow("write")).toBe("caller in project.members as (Owner, Editor)");
    expect(allow("rename")).toBe("projects[project] is some(p) and caller in p.members as Owner");
  });

  test("the map, the surface, and why say it", () => {
    const prog = load(program);
    expect(mapText(programMap(prog))).toContain("relation members ties a person to a Project by a row of memberships that names it by project, with its role; it changes as open_project, invite, leave write memberships");
    expect(surfacesOf(prog, "Docs")[0]!.reads[0]!.says).toContain("found again when the rows of memberships that tie the window's person change");
    expect(whyReaches(prog, "Docs", "d.title")).toContain("members is a relation: a row of memberships ties the person to the Project its project names, and the window receives the row again when such a row comes or goes");
  });

  test("what does not compile", () => {
    expect(said(program)).toEqual([]);
    expect(said(program.replace("by project", "by name"))).toContain("Membership names the Project a row ties to by name: Id, which it does not have");
    expect(said(program.replace("in memberships by", "in docs by"))).toContain("Doc says who a row ties by person: Id, which it does not have");
    expect(said(program.replace("as Owner\n", "as Admin\n"))).toContain("Admin is not a role of memberships, which are the tags of Role");
    expect(said(program.replace("caller in project.members as Owner", "caller in project.owners"))).toContain("owners is not a relation");
    expect(said(program.replace("caller in p.members as Owner", "caller in name.members as Owner"))).toContain("project.members reads a Project or its Id, and this is Text");
    expect(said(program.replace("-> Id locks memberships {\n  allow caller in project.members as Owner", "-> Id {\n  allow caller in project.members as Owner"))).toContain("effect invite must lock memberships");
    expect(said(program.replace("caller in project.members\n  id", "\"x\" in project.members\n  id"))).toContain("who is in a relation is a person, an Id, and this is Text");
    expect(said(program.replace("relation members of Project in memberships by project", "relation members of Project in memberships by project across tenants"))).toContain("across tenants is for a program that keeps organisations apart");
    // A row is made with its first ties only when each names it.
    expect(said(program.replace("Membership { id: tie, project: id, person: caller, role: Owner }", "Membership { id: tie, project: tie, person: caller, role: Owner }"))).toContain("effect open_project touches memberships[tie] and projects[id]");
    expect(said(program.replace('text "room"', 'text "{caller in project.members}"'))).toContain("caller in project.members reads the rows of memberships, which a window is not sent");
    const roleless = program.replace("  role: Role\n", "").replace(", role: Owner", "").replace(", role: role", "").replace("as Owner\n", "\n").replace(" as (Owner, Editor)", " as Editor");
    expect(said(roleless)).toContain("the rows of memberships have no role, so as asks for none");
  });
});

// A person's value shown to the people a relation ties to its row: the leads of a group read the names and the
// scores of its entries, which every other window receives sealed.
const shown = `purpose guiding "Guiding a group: the names and the scores of its people, for who leads it"

record Group {
  id: Id
  title: Text
}

record Lead {
  id: Id
  group: Id
  person: Id
}

record Entry {
  id: Id
  group: Id
  member: Id
  personal name of member: Text for guiding
  personal score of member: Int for guiding
  remark: Text
}

shared groups: List[Group] = []
shared leads: List[Lead] = []
shared entries: List[Entry] = []

relation leaders of Group in leads by group

view EntryRow(Entry) for guiding {
  allow caller in group.leaders or member == caller
  id
  name to group.leaders
  score to group.leaders
  remark to group.leaders
}

flow group_entries(entries) as EntryRow limit 50

effect open_group(title: Text) -> Id {
  allow anyone
  let id = Id.new()
  groups[id] <- Group { id: id, title: title }
  let lead = Id.new()
  leads[lead] <- Lead { id: lead, group: id, person: caller }
  id
}

effect add_lead(group: Id, person: Id) -> Id locks leads {
  allow caller in group.leaders
  let lead = Id.new()
  leads[lead] <- Lead { id: lead, group: group, person: person }
  lead
}

effect join(group: Id, name: Text) -> Id for guiding {
  allow anyone
  let id = Id.new()
  entries[id] <- Entry { id: id, group: group, member: caller, name: name, score: 0, remark: "" }
  id
}

effect rate(id: Id, score: Int, remark: Text) for guiding locks leads {
  allow entries[id] is some(e) and caller in e.group.leaders
  entries[id].score <- score
  entries[id].remark <- remark
}

screen Entries {
  for e in group_entries key e.id {
    text "{e.name}"
  }
}
`;

describe("a person's value shown to a relation of its row", () => {
  const seen = (world: World, who: string): string[] => {
    const rows = field(field(world.snapshot(who, true), "env")!, "group_entries");
    return rows?.t === "list" ? rows.xs.map((row: Value) => ["name", "score", "remark"].map((name) => show(field(row, name)!)).join(" | ")) : [];
  };
  const bytes = (world: World, who: string) => JSON.stringify(world.snapshot(who, true), (_, v) => (typeof v === "bigint" ? String(v) : v));

  test("the leads of the group read it, the person whose it is reads their own, and every other window receives it sealed", () => {
    const world = new World(load(shown));
    for (const who of ["lena", "anna", "bruno", "carla", "dario"]) world.session(who);
    const group = world.call("open_group", "lena", [vtext("Evening")]);
    if (!group.ok) throw new Error("not made");
    const anna = world.call("join", "anna", [group.result, vtext("Anna")]);
    const bruno = world.call("join", "bruno", [group.result, vtext("Bruno")]);
    if (!anna.ok || !bruno.ok) throw new Error("not joined");
    expect(world.call("rate", "bruno", [anna.result, vint(2n), vtext("no")]).ok).toBe(false);
    expect(world.call("rate", "lena", [anna.result, vint(8n), vtext("steady")]).ok).toBe(true);
    expect(seen(world, "lena")).toEqual(["Anna | 8 | some(steady)", "Bruno | 0 | some()"]);
    // A member reads their own name and score, and not the remark, which is the leads' alone.
    expect(seen(world, "anna")).toEqual(["Anna | 8 | "]);
    expect(bytes(world, "anna")).not.toContain("steady");
    expect(bytes(world, "bruno")).not.toContain("Anna");
    expect(seen(world, "carla")).toEqual([]);
    // A second lead is sent them when the relation ties them, though no entry changed.
    const dario = world.session("dario");
    expect(world.call("add_lead", "lena", [group.result, dario]).ok).toBe(true);
    expect(seen(world, "dario")).toEqual(["Anna | 8 | some(steady)", "Bruno | 0 | some()"]);
  });

  test("in a program that keeps organisations apart, a lead written in another organisation receives nothing", () => {
    const source = `${shown.slice(0, shown.indexOf("screen Entries"))}
record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

shared orgs: List[Org] = []
shared org_members: List[Member] = []

tenant Org members Member

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  let member = Id.new()
  org_members[member] <- Member { id: member, person: caller, org: id }
  id
}

effect add_member(person: Id) {
  allow anyone
  let id = Id.new()
  org_members[id] <- Member { id: id, person: person }
}

effect self_lead(group: Id) {
  allow anyone
  let lead = Id.new()
  leads[lead] <- Lead { id: lead, group: group, person: caller }
}
`.replace("allow caller in group.leaders or member == caller", "allow anyone");
    const prog = programOf({
      "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
      "app.sky": source,
      "Home.skyview": "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <p>home</p>\n</template>\n",
      "Entries.skyview": '<skelpy setup screen>\n</skelpy>\n\n<template>\n  <p s-for="e in group_entries key e.id">{e.name}</p>\n</template>\n',
    });
    const world = new World(prog);
    world.session("anna");
    const bruno = world.session("bruno");
    const acme = world.call("open_org", "anna", [vtext("Acme")]);
    const other = world.call("open_org", "bruno", [vtext("Other")]);
    if (!acme.ok || !other.ok) throw new Error("not made");
    const group = world.inTenant(acme.result, () => world.call("open_group", "anna", [vtext("Evening")]));
    if (!group.ok) throw new Error("not made");
    world.inTenant(acme.result, () => world.call("join", "anna", [group.result, vtext("Annabel")]));
    world.inTenant(acme.result, () => world.call("add_member", "anna", [bruno]));
    expect(world.inTenant(other.result, () => world.call("self_lead", "bruno", [group.result])).ok).toBe(true);
    expect(world.go("bruno", "Entries", [], true, acme.result)).toBe(true);
    expect(JSON.stringify(world.snapshot("bruno", true), (_, v) => (typeof v === "bigint" ? String(v) : v))).not.toContain("Annabel");
  });

  test("the record of processing and the map name the relation among who receives it", () => {
    const prog = load(shown);
    const text = mapText(programMap(prog));
    expect(text).toContain("Entry.name is personal data of member, kept for guiding, which forget clears; it reaches the people leaders ties to the Group group names, through flow group_entries; the person member names, through flow group_entries, and no one else");
    expect(text).toContain("Entry.remark reaches the people leaders ties to the Group group names, through flow group_entries, and no one else");
    expect(surfacesOf(prog, "Entries")[0]!.reads[0]!.says).toContain("name (personal data of member, to that person and the people leaders ties to the Group group names only)");
    expect(whyReaches(prog, "Entries", "e.name")).toContain("name is personal data of member: only the window of the person member names, and those of the people leaders ties to the Group group names, receive it, and every other receives it sealed");
  });

  test("what does not compile", () => {
    expect(said(shown)).toEqual([]);
    expect(said(shown.replace("personal name of member: Text for guiding", "personal name of member: Text"))).toContain("name is personal data of member, and is shown to the people group.leaders names only for a purpose it is kept for");
    expect(said(shown.replace("name to group.leaders", "name to title.leaders"))).toContain("title is not a field of Entry");
    expect(said(shown.replace("name to group.leaders", "name to remark.leaders"))).toContain("name reaches the people remark.leaders names, and remark is Text, not the Id of a Group");
    expect(said(shown.replace("name to group.leaders", "name to group.owners"))).toContain("owners is not a relation");
    expect(said(shown.replace("name to group.leaders", "name to member"))).toContain("name is personal, and reaches only the window of member already");
    expect(said(`${shown}\nflow by_remark(entries) as EntryRow limit 50 sort remark\n`)).toContain("remark reaches only the window of group.leaders, and which rows a window gets, and their order, would tell the others something of it");
  });
});

// A relation across organisations ties a person of another organisation, a guest, to a row of this one: the guest
// opens a screen, is sent the rows, and calls an effect, each whose allow reads it, and nothing else.
const guests = `record Org {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

record Project {
  id: Id
  title: Text
}

record Share {
  id: Id
  project: Id
  person: Id
}

record Doc {
  id: Id
  project: Id
  title: Text
}

record Note {
  id: Id
  title: Text
}

shared orgs: List[Org] = []
shared members: List[Member] = []
shared projects: List[Project] = []
shared shares: List[Share] = []
shared docs: List[Doc] = []
shared notes: List[Note] = []

tenant Org members Member

relation guests of Project in shares by project across tenants

view ShareRow(Share) {
  allow anyone
  id
  project
  org
}

view DocRow(Doc) {
  allow anyone or caller in project.guests
  id
  project
  title
}

view NoteRow(Note) {
  allow anyone
  id
  title
}

flow shared_with_me(shares) as ShareRow limit 20
flow project_docs(docs, p: Id) as DocRow limit 50 where project == p sort title
flow all_notes(notes) as NoteRow limit 20

effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  let member = Id.new()
  members[member] <- Member { id: member, person: caller, org: id }
  id
}

effect add_project(title: Text) -> Id {
  allow anyone
  let id = Id.new()
  projects[id] <- Project { id: id, title: title }
  id
}

effect share(project: Id, person: Id) -> Id {
  allow anyone
  let id = Id.new()
  shares[id] <- Share { id: id, project: project, person: person }
  id
}

effect write(project: Id, title: Text) -> Id locks shares {
  allow anyone or caller in project.guests
  let id = Id.new()
  docs[id] <- Doc { id: id, project: project, title: title }
  id
}

effect add_note(title: Text) -> Id {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, title: title }
  id
}
`;

const guestScreens = {
  "Start.skyview": `<skelpy setup screen home>
  outside tenant
</skelpy>

<template>
  <main>
    <div class="sky-contents" s-for="s in shared_with_me key s.id">
      <button type="button" @click="go Room(s.project) in s.org">open</button>
    </div>
  </main>
</template>
`,
  "Room.skyview": `<skelpy setup screen>
  params(project: Id)
  allow anyone or caller in project.guests
</skelpy>

<template>
  <main>
    <div class="sky-contents" s-for="d in project_docs(project) key d.id">
      <p>{d.title}</p>
    </div>
    <div class="sky-contents" s-for="n in all_notes key n.id">
      <p>{n.title}</p>
    </div>
    <p>{count(all_notes) { n in true }} notes</p>
  </main>
</template>
`,
  "Notes.skyview": `<skelpy setup screen>
</skelpy>

<template>
  <main>
    <div class="sky-contents" s-for="n in all_notes key n.id">
      <p>{n.title}</p>
    </div>
  </main>
</template>
`,
};

const guestFiles = (source: string) => ({ "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }', "app.sky": source, ...guestScreens });

describe("a guest of another organisation", () => {
  const listed = (world: World, who: string, name: string): string[] => {
    const rows = field(field(world.snapshot(who, true), "env")!, name);
    return rows?.t === "list" ? rows.xs.map((row: Value) => show(field(row, "title") ?? field(row, "project")!)) : [];
  };

  test("opens what is shared with them, is sent its rows and nothing else, and calls what a relation lets them", () => {
    const world = new World(programOf(guestFiles(guests)));
    world.session("anna");
    const bruno = world.session("bruno");
    const acme = world.call("open_org", "anna", [vtext("Acme")]);
    const other = world.call("open_org", "bruno", [vtext("Other")]);
    if (!acme.ok || !other.ok) throw new Error("not made");
    const project = world.inTenant(acme.result, () => world.call("add_project", "anna", [vtext("Plan")]));
    const hidden = world.inTenant(acme.result, () => world.call("add_project", "anna", [vtext("Hidden")]));
    if (!project.ok || !hidden.ok) throw new Error("not made");
    world.inTenant(acme.result, () => world.call("write", "anna", [project.result, vtext("brief")]));
    world.inTenant(acme.result, () => world.call("write", "anna", [hidden.result, vtext("secret")]));
    world.inTenant(acme.result, () => world.call("add_note", "anna", [vtext("members only")]));

    // Before it is shared, bruno is no one in Acme.
    expect(world.go("bruno", "Room", [project.result], true, acme.result)).toBe(false);
    expect(world.inTenant(acme.result, () => world.call("write", "bruno", [project.result, vtext("mine")])).ok).toBe(false);

    expect(world.inTenant(acme.result, () => world.call("share", "anna", [project.result, bruno])).ok).toBe(true);
    // His home lists what is shared with him, in any organisation.
    expect(world.go("bruno", "Start", [])).toBe(true);
    expect(listed(world, "bruno", "shared_with_me")).toHaveLength(1);
    // He opens the room of the project shared with him, and not of another, nor a screen of members.
    expect(world.go("bruno", "Room", [hidden.result], true, acme.result)).toBe(false);
    expect(world.go("bruno", "Notes", [], true, acme.result)).toBe(false);
    expect(world.go("bruno", "Room", [project.result], true, acme.result)).toBe(true);
    expect(listed(world, "bruno", "project_docs")).toEqual(["brief"]);
    // A flow whose view lets in members alone is empty for him, and so is a total of it.
    expect(listed(world, "bruno", "all_notes")).toEqual([]);
    const total = [...world.prog.totals.values()].find((one) => one.screen === "Room")!;
    expect(show(field(field(world.snapshot("bruno", true), "env")!, total.name)!)).toBe("0");
    expect(JSON.stringify(world.snapshot("bruno", true), (_, v) => (typeof v === "bigint" ? String(v) : v))).not.toContain("members only");
    // He writes where the relation lets him, and nowhere else.
    expect(world.inTenant(acme.result, () => world.call("write", "bruno", [project.result, vtext("notes")])).ok).toBe(true);
    expect(world.inTenant(acme.result, () => world.call("write", "bruno", [hidden.result, vtext("no")])).ok).toBe(false);
    expect(world.inTenant(acme.result, () => world.call("add_note", "bruno", [vtext("no")])).ok).toBe(false);
    expect(world.inTenant(acme.result, () => world.call("share", "bruno", [hidden.result, bruno])).ok).toBe(false);
    // Anna, a member, still sees it all.
    expect(world.go("anna", "Room", [project.result], true, acme.result)).toBe(true);
    expect(listed(world, "anna", "project_docs")).toEqual(["brief", "notes"]);
    expect(listed(world, "anna", "all_notes")).toEqual(["members only"]);
    expect(show(field(field(world.snapshot("anna", true), "env")!, total.name)!)).toBe("1");
  });

  test("the map and the surface say what lets a guest in", () => {
    const surface = surfacesOf(programOf(guestFiles(guests)), "Room")[0]!;
    expect(surface.allow).toBe("to a member of the org the window is in, or a person of another org its allow lets in by a relation across them, when anyone or caller in project.guests");
    expect(surface.reads.find((one) => one.name === "all_notes")!.says).toEndWith("; a guest's window is sent none of them");
    expect(mapText(programMap(programOf(guestFiles(guests))))).toContain("a person of another org is let into this one by guests alone: they open the screens Room, are sent the rows of the views DocRow and of no other, and call the effects write, each when its allow holds");
  });

  test("what does not compile", () => {
    const wrong = (source: string) => mistakesOf(() => programOf(guestFiles(source))).map((mistake) => mistake.reason);
    expect(wrong(guests)).toEqual([]);
    expect(wrong(guests.replace("relation guests of Project in shares by project across tenants", "relation guests of Project in orgs by name across tenants"))).toContain("orgs is not kept by an organisation, and a relation across organisations ties a guest to a row of one");
  });
});
