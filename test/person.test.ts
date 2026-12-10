import { describe, expect, test } from "bun:test";
import { join } from "path";
import { readFileSync, writeFileSync } from "fs";
import { World } from "../src/runtime/world.ts";
import { attachLog } from "../src/log/disk.ts";
import { exportPerson } from "../src/tools/person.ts";
import { idKey, vtext } from "../src/value/value.ts";
import { folders, programOf } from "./helpers.ts";

const folder = folders("person");

// A desk: each ticket is a person's, with a note of theirs, and names the agent who answers it, whose answer is the
// agent's own.
const desk = {
  "sky.json": `{ "name": "desk", "version": "0.1.0", "main": "desk.sky" }`,
  "desk.sky": `record Ticket {
  id: Id
  owner: Id
  agent: Id
  personal note of owner: Text
  personal answer of agent: Text
}

shared tickets: List[Ticket] = []
shared opened = 0

effect open(personal note of caller: Text, agent: Id) {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, agent: agent, note: note, answer: "" }
  opened <- opened + 1
}
`,
};

describe("everything held about a person", () => {
  test("is their values, the rows that name them with another's values hidden, and the calls they made", () => {
    const world = new World(programOf(desk, "desk.sky"));
    const anna = world.session("anna");
    const bea = world.session("bea");
    expect(world.call("open", "anna", [vtext("my order is late"), bea]).ok).toBe(true);
    const held = exportPerson(world.prog, world.shared, world.log, anna, false);
    expect(held.person).toBe(idKey(anna));
    expect(held.values).toHaveLength(1);
    expect(held.values[0]!.where).toStartWith("tickets[");
    expect(held.values[0]!.value).toMatchObject({ note: "my order is late", owner: idKey(anna), agent: idKey(bea), answer: "another person's value" });
    expect(held.calls).toEqual([{ seq: "1", time: held.calls[0]!.time, effect: "open", args: { note: "my order is late", agent: idKey(bea) } }]);
    // The agent is named by the ticket, and the note in it is not theirs.
    const agent = exportPerson(world.prog, world.shared, world.log, bea, false);
    expect(agent.values.map((one) => one.value)).toEqual([expect.objectContaining({ answer: "" })]);
    expect(agent.calls).toEqual([]);
  });

  test("is read from the log and its keys, and is forgotten once forget has run", () => {
    const dir = folder();
    for (const [name, text] of Object.entries(desk)) writeFileSync(join(dir, name), text);
    const world = new World(programOf(desk, "desk.sky"));
    attachLog(world, join(dir, "desk.sky.log"));
    const anna = world.session("anna");
    world.call("open", "anna", [vtext("call me"), world.session("bea")]);
    world.flush?.();
    world.closeLog?.();
    const cli = (...args: string[]) => JSON.parse(Bun.spawnSync([process.execPath, join(import.meta.dir, "../src/serve/cli.ts"), ...args], { cwd: dir, stdout: "pipe" }).stdout.toString());
    const before = cli("person", idKey(anna), ".");
    expect(before.values[0].value.note).toBe("call me");
    expect(before.forgotten).toBe(false);
    expect(Bun.spawnSync([process.execPath, join(import.meta.dir, "../src/serve/cli.ts"), "forget", idKey(anna), "."], { cwd: dir }).exitCode).toBe(0);
    const after = cli("person", idKey(anna), ".");
    expect(after.forgotten).toBe(true);
    expect(after.values).toEqual([]);
    expect(JSON.stringify(after)).not.toContain("call me");
    expect(readFileSync(join(dir, "desk.sky.log")).includes(Buffer.from("call me"))).toBe(false);
  });
});
